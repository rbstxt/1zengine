//! 曲の位置と波形の共通部分。再生は `audio_native` / `audio_web` が受け持つ。

use std::sync::Arc;

use ez_core::Timeline;

#[cfg(not(target_arch = "wasm32"))]
pub use crate::audio_native::AppAudio;
#[cfg(target_arch = "wasm32")]
pub use crate::audio_web::AppAudio;

/// 波形の一段目で1列が受け持つフレーム数。
const BASE_FRAMES_PER_COLUMN: usize = 256;

const AUDIO_CLOCK_CORRECTION_SECONDS: f64 = 0.2;
const AUDIO_CLOCK_RESYNC_SECONDS: f64 = 0.25;
const AUDIO_CLOCK_STARTUP_SECONDS: f64 = 1.0;
const AUDIO_RAW_EPSILON_SECONDS: f64 = 0.0001;

/// 音の測定値を、壁時計で補間しながらならす時計。
pub struct AudioClock {
    position: f64,
    last_wall: f64,
    started_wall: f64,
    last_raw_position: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioClockReading {
    pub position: f64,
    /// 音と映像が大きく離れた。音を現在位置から鳴らし直す合図。
    pub restart_audio: bool,
}

impl AudioClock {
    pub fn new(position: f64, wall_now: f64) -> Self {
        Self {
            position,
            last_wall: wall_now,
            started_wall: wall_now,
            last_raw_position: None,
        }
    }

    pub fn reset(&mut self, position: f64, wall_now: f64) {
        *self = Self::new(position, wall_now);
    }

    /// `raw_position` は遅延を引く前の音の位置。同じ値が続くときは壁時計だけで進める。
    pub fn update(
        &mut self,
        wall_now: f64,
        raw_position: Option<f64>,
        latency: f64,
    ) -> AudioClockReading {
        let elapsed = if wall_now.is_finite() {
            (wall_now - self.last_wall).max(0.0)
        } else {
            0.0
        };
        if wall_now.is_finite() {
            self.last_wall = wall_now;
        }
        let previous = self.position;
        let mut position = previous + elapsed;
        let mut restart_audio = false;

        if let Some(raw) = raw_position.filter(|raw| raw.is_finite()) {
            let latency = if latency.is_finite() {
                latency.max(0.0)
            } else {
                0.0
            };
            let corrected = raw - latency;
            let fresh = self
                .last_raw_position
                .is_none_or(|last| (raw - last).abs() > AUDIO_RAW_EPSILON_SECONDS);
            self.last_raw_position = Some(raw);
            if fresh {
                let error = corrected - position;
                let started = wall_now - self.started_wall >= AUDIO_CLOCK_STARTUP_SECONDS;
                if started && error.abs() >= AUDIO_CLOCK_RESYNC_SECONDS {
                    restart_audio = true;
                } else {
                    let correction = if elapsed > 0.0 {
                        1.0 - (-elapsed / AUDIO_CLOCK_CORRECTION_SECONDS).exp()
                    } else {
                        1.0
                    };
                    position += error * correction;
                }
            }
        }

        // 再生中の映像は戻らない。シークでは `reset` で明示的に戻す。
        position = position.max(previous);
        self.position = position;
        AudioClockReading {
            position,
            restart_audio,
        }
    }
}

#[derive(Clone, Debug)]
struct WaveformLevel {
    frames_per_column: usize,
    channels: Vec<Vec<(f32, f32)>>,
}

/// 最小と最大を段階別に持つ波形。0段目がいちばん細かい。
#[derive(Clone, Debug)]
pub struct WaveformPeaks {
    duration_seconds: f64,
    sample_rate: u32,
    levels: Vec<WaveformLevel>,
}

/// 波形の0段目を少しずつ作る器。完了後に `finish` で段階表へする。
pub struct WaveformPeaksBuilder {
    sample_rate: u32,
    frames: usize,
    next_frame: usize,
    columns: usize,
    channel_count: usize,
    levels: Vec<WaveformLevel>,
}

impl WaveformPeaksBuilder {
    pub fn new(sample_rate: u32, channels: usize, frames: usize) -> Self {
        let columns = frames.div_ceil(BASE_FRAMES_PER_COLUMN);
        let channel_count = channels.min(2);
        Self {
            sample_rate: sample_rate.max(1),
            frames,
            next_frame: 0,
            columns,
            channel_count,
            levels: vec![WaveformLevel {
                frames_per_column: BASE_FRAMES_PER_COLUMN,
                channels: (0..channel_count)
                    .map(|_| Vec::with_capacity(columns))
                    .collect(),
            }],
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn next_frame(&self) -> usize {
        self.next_frame
    }

    pub fn channel_count(&self) -> usize {
        self.channel_count
    }

    fn append_peak(&mut self, level: usize, channel: usize, peak: (f32, f32)) {
        while self.levels.len() <= level {
            let frames_per_column = self.levels.last().map_or(BASE_FRAMES_PER_COLUMN, |level| {
                level.frames_per_column.saturating_mul(2)
            });
            self.levels.push(WaveformLevel {
                frames_per_column,
                channels: vec![Vec::new(); self.channel_count],
            });
        }
        let merged = {
            let peaks = &mut self.levels[level].channels[channel];
            peaks.push(peak);
            if peaks.len().is_multiple_of(2) {
                let first = peaks[peaks.len() - 2];
                let second = peaks[peaks.len() - 1];
                Some((first.0.min(second.0), first.1.max(second.1)))
            } else {
                None
            }
        };
        if let Some(merged) = merged {
            self.append_peak(level + 1, channel, merged);
        }
    }

    fn push_column(&mut self, channel: usize, min: f32, max: f32) {
        if channel < self.channel_count {
            self.append_peak(0, channel, (min, max));
        }
    }

    /// 列の境界に合ったPCMを追加する。長さが256の倍数でなくても最後の列にする。
    pub fn push_frames(&mut self, channel: usize, samples: &[f32]) {
        for column in samples.chunks(BASE_FRAMES_PER_COLUMN) {
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            for &sample in column {
                let sample = sample.clamp(-1.0, 1.0);
                min = min.min(sample);
                max = max.max(sample);
            }
            self.push_column(channel, min, max);
        }
    }

    pub fn advance_frames(&mut self, frames: usize) {
        self.next_frame = (self.next_frame + frames).min(self.frames);
    }

    pub fn is_complete(&self) -> bool {
        self.next_frame >= self.frames
            && self.levels[0]
                .channels
                .iter()
                .all(|channel| channel.len() == self.columns)
    }

    pub fn finish(mut self) -> Arc<WaveformPeaks> {
        // 各段の最後に残った奇数列を、一段ずつ上へ送る。
        let mut level = 0;
        while level < self.levels.len() {
            let max_len = self.levels[level]
                .channels
                .iter()
                .map(Vec::len)
                .max()
                .unwrap_or(0);
            if max_len <= 1 {
                break;
            }
            for channel in 0..self.channel_count {
                let odd_peak = {
                    let peaks = &self.levels[level].channels[channel];
                    if !peaks.len().is_multiple_of(2) {
                        peaks.last().copied()
                    } else {
                        None
                    }
                };
                if let Some(peak) = odd_peak {
                    self.append_peak(level + 1, channel, peak);
                }
            }
            level += 1;
        }
        Arc::new(WaveformPeaks {
            duration_seconds: self.frames as f64 / f64::from(self.sample_rate),
            sample_rate: self.sample_rate,
            levels: self.levels,
        })
    }
}

/// 画面に出す範囲だけを切り出した波形。
pub struct WaveformSlice<'a> {
    /// 最初の列の開始位置（作品時間の秒）。
    pub start_seconds: f64,
    /// 1列の幅（秒）。
    pub seconds_per_column: f64,
    /// 1列ごとの最小と最大。チャンネルは1つか2つ。
    pub channels: Vec<&'a [(f32, f32)]>,
}

impl WaveformPeaks {
    /// インターリーブしたPCMから作る。`channels` は1か2を想定するが、多いときは最初の2つだけを使う。
    pub fn from_interleaved(sample_rate: u32, channels: u16, samples: &[f32]) -> Arc<Self> {
        let stride = usize::from(channels.max(1));
        let channels = stride.min(2);
        let frames = samples.len() / stride;
        Self::build(sample_rate, channels, frames, |channel, frame| {
            samples[frame * stride + channel]
        })
    }

    /// チャンネルごとのPCMから作る。2チャンネルより多いときは最初の2つだけを使う。
    pub fn from_channels(sample_rate: u32, channels: &[&[f32]]) -> Arc<Self> {
        let count = channels.len().min(2);
        let frames = if count == 0 {
            0
        } else {
            channels[..count]
                .iter()
                .map(|channel| channel.len())
                .min()
                .unwrap_or(0)
        };
        Self::build(sample_rate, count, frames, |channel, frame| {
            channels[channel][frame]
        })
    }

    fn build(
        sample_rate: u32,
        channels: usize,
        frames: usize,
        sample_at: impl Fn(usize, usize) -> f32,
    ) -> Arc<Self> {
        let sample_rate = sample_rate.max(1);
        let duration_seconds = frames as f64 / f64::from(sample_rate);
        if frames == 0 || channels == 0 {
            return Arc::new(Self {
                duration_seconds,
                sample_rate,
                levels: Vec::new(),
            });
        }

        let columns = frames.div_ceil(BASE_FRAMES_PER_COLUMN);
        let mut builder = WaveformPeaksBuilder::new(sample_rate, channels, frames);
        for channel in 0..channels.min(2) {
            for column in 0..columns {
                let start = column * BASE_FRAMES_PER_COLUMN;
                let end = (start + BASE_FRAMES_PER_COLUMN).min(frames);
                let mut min = f32::INFINITY;
                let mut max = f32::NEG_INFINITY;
                for frame in start..end {
                    let sample = sample_at(channel, frame).clamp(-1.0, 1.0);
                    min = min.min(sample);
                    max = max.max(sample);
                }
                builder.push_column(channel, min, max);
            }
        }
        builder.advance_frames(frames);
        builder.finish()
    }

    pub fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }

    /// `start_seconds..end_seconds` に重なる部分を、画面幅 `max_columns` に合う段から返す。
    /// 戻り値はコピーせず、選んだ段の列を直接指す。
    pub fn slice(
        &self,
        start_seconds: f64,
        end_seconds: f64,
        max_columns: usize,
    ) -> Option<WaveformSlice<'_>> {
        if max_columns == 0
            || self.levels.is_empty()
            || !start_seconds.is_finite()
            || !end_seconds.is_finite()
            || end_seconds <= start_seconds
        {
            return None;
        }
        let overlap_start = start_seconds.max(0.0);
        let overlap_end = end_seconds.min(self.duration_seconds);
        if overlap_end <= overlap_start {
            return None;
        }

        let visible_span = end_seconds - start_seconds;
        let wanted_seconds_per_column = visible_span / max_columns as f64;
        let sample_rate = self.sample_rate();
        let mut chosen = self.levels.last()?;
        for level in &self.levels {
            let seconds_per_column = level.frames_per_column as f64 / f64::from(sample_rate);
            if seconds_per_column >= wanted_seconds_per_column {
                chosen = level;
                break;
            }
        }

        let seconds_per_column = chosen.frames_per_column as f64 / f64::from(sample_rate);
        if seconds_per_column <= 0.0 {
            return None;
        }
        let first = (overlap_start / seconds_per_column).floor().max(0.0) as usize;
        let len = chosen.channels.first().map_or(0, Vec::len);
        let last = (overlap_end / seconds_per_column).ceil() as usize;
        let last = last.min(len).max(first + 1);
        if first >= len || last <= first {
            return None;
        }
        let channels = chosen
            .channels
            .iter()
            .map(|channel| &channel[first..last])
            .collect();
        Some(WaveformSlice {
            start_seconds: first as f64 * seconds_per_column,
            seconds_per_column,
            channels,
        })
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

/// 曲は作品時間の0秒で始まる。`Timeline::offset` は0拍目までの前置きなので、
/// 作品時間から引かず、音の位置は作品時間と同じにする。
pub fn sound_position_at(project_seconds: f64, sound_duration: f64) -> Option<f64> {
    if project_seconds.is_finite()
        && sound_duration.is_finite()
        && (0.0..sound_duration).contains(&project_seconds)
    {
        Some(project_seconds)
    } else {
        None
    }
}

/// タイムライン上で、音の開始位置にあたる拍。前置きがあると負になる。
pub fn sound_start_beat(timeline: &Timeline) -> f64 {
    timeline.seconds_to_beat(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ez_core::Timeline;

    fn timeline(bpm: f64, offset: f64, end: f64) -> Timeline {
        Timeline {
            bpm,
            offset,
            end,
            music: None,
            sync: Vec::new(),
            sections: Vec::new(),
            lyrics: Vec::new(),
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    #[test]
    fn prelude_keeps_sound_position_in_project_seconds() {
        let timeline = timeline(120.0, 4.0, 16.0);
        // 4秒の前置きでは、作品時間2秒は-4拍。音は2秒の位置にある。
        let seconds = timeline.beat_to_seconds(-4.0);
        assert_close(seconds, 2.0);
        assert_close(sound_position_at(seconds, 10.0).unwrap(), 2.0);
        assert_close(sound_start_beat(&timeline), -8.0);
    }

    #[test]
    fn seek_in_the_middle_uses_the_same_position_in_the_sound() {
        let timeline = timeline(172.0, 4.0, 64.0);
        let seconds = timeline.beat_to_seconds(16.0);
        assert_close(sound_position_at(seconds, 30.0).unwrap(), seconds);
    }

    #[test]
    fn positions_past_the_sound_end_have_no_sound_clock() {
        let timeline = timeline(120.0, 1.0, 16.0);
        let end_seconds = timeline.beat_to_seconds(timeline.end);
        assert!(end_seconds > 4.0);
        assert!(sound_position_at(4.0, 4.0).is_none());
        assert!(sound_position_at(end_seconds, 4.0).is_none());
    }

    #[test]
    fn stalled_audio_clock_uses_the_wall_clock() {
        let mut clock = AudioClock::new(4.0, 10.0);
        let first = clock.update(10.016, Some(4.06), 0.05);
        let before = first.position;
        let reading = clock.update(11.016, Some(4.06), 0.05);
        assert_close(reading.position - before, 1.0);
        assert!(!reading.restart_audio);
    }

    #[test]
    fn absent_audio_clock_uses_the_wall_clock() {
        let mut clock = AudioClock::new(2.0, 5.0);
        let first = clock.update(5.016, None, 0.0);
        let reading = clock.update(6.016, None, 0.0);
        assert_close(reading.position - first.position, 1.0);
        assert!(!reading.restart_audio);
    }

    #[test]
    fn latency_increase_does_not_move_the_clock_back() {
        let mut clock = AudioClock::new(0.0, 0.0);
        let mut raw = 0.05;
        let mut previous = 0.0;
        for frame in 0..=100 {
            let now = frame as f64 * 0.016;
            if frame > 0 {
                raw += 0.016;
            }
            let latency = if frame < 25 { 0.05 } else { 0.15 };
            let reading = clock.update(now, Some(raw), latency);
            assert!(reading.position + 1e-9 >= previous);
            assert!(!reading.restart_audio);
            previous = reading.position;
        }
        assert!(previous > 1.2);
    }

    #[test]
    fn latency_decrease_is_absorbed_gradually() {
        let mut clock = AudioClock::new(0.0, 0.0);
        let mut raw = 0.15;
        let mut before = 0.0;
        let mut jumped = 0.0;
        for frame in 0..=31 {
            let now = frame as f64 * 0.016;
            if frame > 0 {
                raw += 0.016;
            }
            let latency = if frame <= 30 { 0.15 } else { 0.05 };
            let reading = clock.update(now, Some(raw), latency);
            if frame == 30 {
                before = reading.position;
            }
            if frame == 31 {
                jumped = reading.position - before;
            }
        }
        assert!(jumped > 0.0);
        assert!(jumped < 0.08, "jumped {jumped}");
    }

    #[test]
    fn large_audio_drift_asks_for_a_restart_without_a_time_jump() {
        let mut clock = AudioClock::new(0.0, 0.0);
        let mut raw = 0.02;
        let mut position = 0.0;
        for frame in 0..=80 {
            let now = frame as f64 * 0.016;
            if frame > 0 {
                raw += 0.016;
            }
            position = clock.update(now, Some(raw), 0.02).position;
        }
        let now = 81.0 * 0.016;
        raw += 0.516;
        let ahead = clock.update(now, Some(raw), 0.02);
        assert!(ahead.restart_audio);
        assert!(ahead.position - position < 0.08);
        assert!(ahead.position >= position);
    }

    #[test]
    fn large_audio_delay_requests_a_restart_without_rewinding() {
        let mut clock = AudioClock::new(0.0, 0.0);
        let mut raw = 0.02;
        let mut position = 0.0;
        for frame in 0..=80 {
            let now = frame as f64 * 0.016;
            if frame > 0 {
                raw += 0.016;
            }
            position = clock.update(now, Some(raw), 0.02).position;
        }
        raw -= 0.484;
        let behind = clock.update(81.0 * 0.016, Some(raw), 0.02);
        assert!(behind.restart_audio);
        assert!(behind.position >= position);
    }

    #[test]
    fn waveform_odd_columns_are_carried_to_upper_levels() {
        let frames = BASE_FRAMES_PER_COLUMN * 5 + 1;
        let mut samples = vec![0.0; frames];
        samples[0] = -0.5;
        samples[BASE_FRAMES_PER_COLUMN * 4] = 0.75;
        let peaks = WaveformPeaks::from_interleaved(1, 1, &samples);
        let slice = peaks.slice(0.0, frames as f64, 1).unwrap();
        assert_eq!(slice.channels[0].len(), 1);
        assert_close(f64::from(slice.channels[0][0].0), -0.5);
        assert_close(f64::from(slice.channels[0][0].1), 0.75);
    }

    #[test]
    fn waveform_levels_keep_min_and_max() {
        let samples = [0.0, 0.5, -0.25, 1.0, 0.2, -0.8, 0.1, 0.0];
        let peaks = WaveformPeaks::from_interleaved(8, 1, &samples);
        let slice = peaks.slice(0.0, 1.0, 1).unwrap();
        assert_eq!(slice.channels.len(), 1);
        let min = slice.channels[0]
            .iter()
            .map(|peak| peak.0)
            .fold(f32::INFINITY, f32::min);
        let max = slice.channels[0]
            .iter()
            .map(|peak| peak.1)
            .fold(f32::NEG_INFINITY, f32::max);
        assert_close(f64::from(min), -0.8);
        assert_close(f64::from(max), 1.0);
    }
}
