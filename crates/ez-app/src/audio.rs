//! 曲の位置と波形の共通部分。再生は `audio_native` / `audio_web` が受け持つ。

use std::sync::Arc;

use ez_core::Timeline;

#[cfg(not(target_arch = "wasm32"))]
pub use crate::audio_native::AppAudio;
#[cfg(target_arch = "wasm32")]
pub use crate::audio_web::AppAudio;

/// 波形の一段目で1列が受け持つフレーム数。
const BASE_FRAMES_PER_COLUMN: usize = 256;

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
        let mut level_channels = Vec::with_capacity(channels);
        for channel in 0..channels {
            let mut peaks = Vec::with_capacity(columns);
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
                peaks.push((min, max));
            }
            level_channels.push(peaks);
        }

        let mut levels = Vec::new();
        let mut current = WaveformLevel {
            frames_per_column: BASE_FRAMES_PER_COLUMN,
            channels: level_channels,
        };
        loop {
            let len = current.channels.first().map_or(0, Vec::len);
            if len <= 1 {
                levels.push(current);
                break;
            }
            let next = WaveformLevel {
                frames_per_column: current.frames_per_column.saturating_mul(2),
                channels: current
                    .channels
                    .iter()
                    .map(|channel| {
                        channel
                            .chunks(2)
                            .map(|pair| {
                                let min =
                                    pair.iter().map(|peak| peak.0).fold(f32::INFINITY, f32::min);
                                let max = pair
                                    .iter()
                                    .map(|peak| peak.1)
                                    .fold(f32::NEG_INFINITY, f32::max);
                                (min, max)
                            })
                            .collect()
                    })
                    .collect(),
            };
            levels.push(current);
            current = next;
        }

        Arc::new(Self {
            duration_seconds,
            sample_rate,
            levels,
        })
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
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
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
