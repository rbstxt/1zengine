use crate::AudioClip;

/// 波形の一段目で1列が受け持つフレーム数。段はここから2の累乗で粗くなる。
pub const BASE_FRAMES_PER_COLUMN: usize = 64;

/// 1回の問い合わせで返す列数の上限。
pub const MAX_WAVEFORM_COLUMNS: usize = 16_384;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinMax {
    pub min: f32,
    pub max: f32,
}

impl MinMax {
    fn sample(sample: f32) -> Self {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        Self {
            min: sample,
            max: sample,
        }
    }

    fn add_sample(&mut self, sample: f32) {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        self.min = self.min.min(sample);
        self.max = self.max.max(sample);
    }

    fn add_peak(&mut self, peak: Self) {
        self.min = self.min.min(peak.min);
        self.max = self.max.max(peak.max);
    }
}

#[derive(Clone, Debug)]
struct WaveformLevel {
    frames_per_column: usize,
    channels: Vec<Vec<MinMax>>,
}

/// 2の累乗の幅ごとにまとめた最小値と最大値。元の音声は複製しない。
#[derive(Clone, Debug)]
pub struct WaveformPeaks {
    sample_rate: u32,
    frames: usize,
    channels: usize,
    levels: Vec<WaveformLevel>,
}

/// 波形の0段目を少しずつ作る器。完了後に `finish` で段階表へする。
pub struct WaveformPeaksBuilder {
    sample_rate: u32,
    frames: usize,
    channels: usize,
    next_frame: usize,
    base: Vec<Vec<MinMax>>,
    pushed_frames: Vec<usize>,
    pending: Vec<(usize, MinMax)>,
}

impl WaveformPeaksBuilder {
    pub fn new(sample_rate: u32, channels: usize, frames: usize) -> Self {
        let channels = channels.clamp(1, 2);
        let columns = frames.div_ceil(BASE_FRAMES_PER_COLUMN);
        Self {
            sample_rate: sample_rate.max(1),
            frames,
            channels,
            next_frame: 0,
            base: (0..channels).map(|_| Vec::with_capacity(columns)).collect(),
            pushed_frames: vec![0; channels],
            pending: vec![(0, MinMax::default()); channels],
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn next_frame(&self) -> usize {
        self.next_frame
    }

    pub fn channel_count(&self) -> usize {
        self.channels
    }

    /// PCMを追加する。列の境界をまたいでもよく、残りは次の呼び出しへ持ち越す。
    pub fn push_frames(&mut self, channel: usize, samples: &[f32]) {
        if channel >= self.channels {
            return;
        }
        self.pushed_frames[channel] = self.pushed_frames[channel].saturating_add(samples.len());
        for &sample in samples {
            let pending = &mut self.pending[channel];
            if pending.0 == 0 {
                pending.1 = MinMax::sample(sample);
            } else {
                pending.1.add_sample(sample);
            }
            pending.0 += 1;
            if pending.0 == BASE_FRAMES_PER_COLUMN {
                let peak = pending.1;
                pending.0 = 0;
                self.base[channel].push(peak);
            }
        }
    }

    pub fn advance_frames(&mut self, frames: usize) {
        self.next_frame = self.next_frame.saturating_add(frames).min(self.frames);
    }

    pub fn is_complete(&self) -> bool {
        self.next_frame >= self.frames
            && self
                .pushed_frames
                .iter()
                .all(|&pushed| pushed >= self.frames)
    }

    pub fn finish(self) -> WaveformPeaks {
        self.finish_base().finish()
    }

    /// 残りを0段目の確定として、粗い段を少しずつ作る器へ渡す。
    pub fn finish_base(mut self) -> WaveformPyramidBuilder {
        for (channel, (count, peak)) in self.pending.iter().enumerate() {
            if *count > 0 {
                self.base[channel].push(*peak);
            }
        }
        WaveformPyramidBuilder::new(self.sample_rate, self.frames, self.channels, self.base)
    }
}

/// 0段目から粗い段を少しずつ作る器。`poll` の予算は1回に作る列数の目安。
pub struct WaveformPyramidBuilder {
    sample_rate: u32,
    frames: usize,
    channels: usize,
    levels: Vec<WaveformLevel>,
    next_width: usize,
    next_channels: Vec<Vec<MinMax>>,
    next_channel: usize,
    next_index: usize,
    total_upper: usize,
    built_upper: usize,
    done: bool,
}

impl WaveformPyramidBuilder {
    fn new(sample_rate: u32, frames: usize, channels: usize, base: Vec<Vec<MinMax>>) -> Self {
        let mut levels = Vec::new();
        if !base.is_empty() {
            levels.push(WaveformLevel {
                frames_per_column: BASE_FRAMES_PER_COLUMN,
                channels: base,
            });
        }
        let mut total_upper = 0usize;
        if let Some(first) = levels.first() {
            let mut lens: Vec<usize> = first.channels.iter().map(Vec::len).collect();
            while lens.iter().any(|&len| len >= 2) {
                for len in &mut lens {
                    *len = len.div_ceil(2);
                    total_upper += *len;
                }
            }
        }
        let mut builder = Self {
            sample_rate,
            frames,
            channels,
            levels,
            next_width: 0,
            next_channels: Vec::new(),
            next_channel: 0,
            next_index: 0,
            total_upper,
            built_upper: 0,
            done: true,
        };
        if builder
            .levels
            .last()
            .is_some_and(|last| last.channels.iter().any(|channel| channel.len() >= 2))
        {
            builder.done = false;
            builder.start_next_level();
        }
        builder
    }

    fn start_next_level(&mut self) {
        let previous = self.levels.last().expect("next level was checked");
        self.next_width = previous.frames_per_column.saturating_mul(2);
        self.next_channels = previous
            .channels
            .iter()
            .map(|channel| Vec::with_capacity(channel.len().div_ceil(2)))
            .collect();
        self.next_channel = 0;
        self.next_index = 0;
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.total_upper == 0 {
            return 1.0;
        }
        (self.built_upper as f32 / self.total_upper as f32).clamp(0.0, 1.0)
    }

    pub fn poll(&mut self, budget: usize) -> bool {
        if self.done {
            return true;
        }
        let mut remaining = budget.max(1);
        while remaining > 0 {
            let Some(previous) = self.levels.last() else {
                self.done = true;
                break;
            };
            if self.next_channel >= previous.channels.len() {
                let level = WaveformLevel {
                    frames_per_column: self.next_width,
                    channels: std::mem::take(&mut self.next_channels),
                };
                self.levels.push(level);
                if !self
                    .levels
                    .last()
                    .is_some_and(|last| last.channels.iter().any(|channel| channel.len() >= 2))
                {
                    self.done = true;
                    break;
                }
                self.start_next_level();
                continue;
            }
            let channel = self.next_channel;
            let index = self.next_index;
            let previous_len = previous.channels[channel].len();
            if index >= previous_len.div_ceil(2) {
                self.next_channel += 1;
                self.next_index = 0;
                continue;
            }
            let first = previous.channels[channel][index * 2];
            let peak = if index * 2 + 1 < previous_len {
                let second = previous.channels[channel][index * 2 + 1];
                MinMax {
                    min: first.min.min(second.min),
                    max: first.max.max(second.max),
                }
            } else {
                first
            };
            self.next_channels[channel].push(peak);
            self.built_upper += 1;
            self.next_index += 1;
            remaining -= 1;
        }
        self.done
    }

    pub fn finish(mut self) -> WaveformPeaks {
        while !self.poll(usize::MAX / 4) {}
        WaveformPeaks {
            sample_rate: self.sample_rate,
            frames: self.frames,
            channels: self.channels,
            levels: std::mem::take(&mut self.levels),
        }
    }
}

/// 長さが変わらない編集で変わった範囲の段階表を、少しずつ作り直す器。
pub struct WaveformRangeUpdate {
    out: WaveformPeaks,
    first_column: usize,
    last_column: usize,
    next_column: usize,
    channel: usize,
    upper_level: usize,
    upper_channel: usize,
    upper_index: usize,
    done: bool,
}

impl WaveformRangeUpdate {
    pub fn new(
        base: &WaveformPeaks,
        clip: &AudioClip,
        start_frame: usize,
        end_frame: usize,
    ) -> Option<Self> {
        if clip.sample_rate() != base.sample_rate
            || clip.channel_count() != base.channels
            || clip.frame_count() != base.frames
            || base.levels.is_empty()
        {
            return None;
        }
        let end = end_frame.min(base.frames);
        let start = start_frame.min(end);
        let first_column = start / BASE_FRAMES_PER_COLUMN;
        let last_column = if start >= end {
            first_column
        } else {
            (end - 1) / BASE_FRAMES_PER_COLUMN
        };
        Some(Self {
            out: base.clone(),
            first_column,
            last_column,
            next_column: first_column,
            channel: 0,
            upper_level: 0,
            upper_channel: 0,
            upper_index: 0,
            done: start >= end,
        })
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.done {
            return 1.0;
        }
        if self.channel >= self.out.channels {
            // 粗い段の作り直し中は、段の進みを目安として0.9寄りに寄せる。
            let total = self.out.levels.len().saturating_sub(1);
            if total == 0 {
                return 1.0;
            }
            let finished = self.upper_level.saturating_sub(1) as f32;
            return (0.9 + 0.1 * finished / total as f32).min(1.0);
        }
        let columns = self.last_column.saturating_sub(self.first_column) + 1;
        let total = columns.saturating_mul(self.out.channels).max(1);
        let current_column = self
            .next_column
            .saturating_sub(self.first_column)
            .min(columns);
        let done = self
            .channel
            .saturating_mul(columns)
            .saturating_add(current_column);
        (done as f32 / total as f32).clamp(0.0, 1.0)
    }

    /// `budget` は1回に進めるフレーム数の目安。列の境界までは必ず進める。
    pub fn poll(&mut self, clip: &AudioClip, budget: usize) -> bool {
        if self.done {
            return true;
        }
        let mut remaining = budget.max(1);
        while remaining > 0 && self.channel < self.out.channels {
            if self.next_column > self.last_column {
                self.channel += 1;
                self.next_column = self.first_column;
                continue;
            }
            let Some(samples) = clip.channel(self.channel) else {
                return true;
            };
            let column = self.next_column;
            let column_start = column * BASE_FRAMES_PER_COLUMN;
            let column_end = (column_start + BASE_FRAMES_PER_COLUMN).min(self.out.frames);
            let mut peak: Option<MinMax> = None;
            for &sample in &samples[column_start..column_end] {
                add_sample(&mut peak, sample);
            }
            if let Some(base) = self
                .out
                .levels
                .first_mut()
                .and_then(|level| level.channels.get_mut(self.channel))
                .and_then(|peaks| peaks.get_mut(column))
            {
                *base = peak.unwrap_or_default();
            }
            remaining = remaining.saturating_sub(column_end - column_start);
            self.next_column += 1;
        }
        if self.channel < self.out.channels {
            return self.done;
        }
        // 粗い段も予算の中で少しずつ。終わるまで段をまとめて作り直さない。
        if self.upper_level == 0 {
            self.upper_level = 1;
            self.upper_channel = 0;
            self.upper_index = self.first_column >> 1;
        }
        while remaining > 0 && self.upper_level < self.out.levels.len() {
            let level = self.upper_level;
            let first = self.first_column >> level;
            let last = self.last_column >> level;
            if self.upper_channel >= self.out.channels {
                self.upper_level += 1;
                self.upper_channel = 0;
                self.upper_index = self.first_column >> self.upper_level;
                continue;
            }
            if self.upper_index > last {
                self.upper_channel += 1;
                self.upper_index = first;
                continue;
            }
            let channel = self.upper_channel;
            let index = self.upper_index;
            let child = index * 2;
            if let Some(first_peak) = self.out.levels[level - 1]
                .channels
                .get(channel)
                .and_then(|peaks| peaks.get(child))
                .copied()
            {
                let peak = self.out.levels[level - 1]
                    .channels
                    .get(channel)
                    .and_then(|peaks| peaks.get(child + 1))
                    .copied()
                    .map_or(first_peak, |second| MinMax {
                        min: first_peak.min.min(second.min),
                        max: first_peak.max.max(second.max),
                    });
                if let Some(target) = self.out.levels[level]
                    .channels
                    .get_mut(channel)
                    .and_then(|peaks| peaks.get_mut(index))
                {
                    *target = peak;
                }
            }
            self.upper_index += 1;
            remaining -= 1;
        }
        if self.upper_level >= self.out.levels.len() {
            self.done = true;
        }
        self.done
    }

    pub fn finish(self) -> WaveformPeaks {
        self.out
    }
}

/// 任意の範囲を指定した列数でまとめた波形。
#[derive(Clone, Debug, PartialEq)]
pub struct WaveformWindow {
    pub start_frame: usize,
    pub end_frame: usize,
    /// 列ごとの最小値と最大値。外側はチャンネル。
    pub channels: Vec<Vec<MinMax>>,
}

impl WaveformPeaks {
    pub fn from_clip(clip: &AudioClip) -> Self {
        let frames = clip.frame_count();
        let mut builder =
            WaveformPeaksBuilder::new(clip.sample_rate(), clip.channel_count(), frames);
        for (channel, samples) in clip.channels().iter().enumerate() {
            builder.push_frames(channel, samples);
        }
        builder.advance_frames(frames);
        builder.finish()
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn channel_count(&self) -> usize {
        self.channels
    }

    /// 長さが変わらない編集のあと、変わった範囲に重なる列だけを作り直す。
    /// 音声の長さかチャンネルが違うときは `None`。
    pub fn updated_range(
        &self,
        clip: &AudioClip,
        start_frame: usize,
        end_frame: usize,
    ) -> Option<Self> {
        let mut update = WaveformRangeUpdate::new(self, clip, start_frame, end_frame)?;
        while !update.poll(clip, usize::MAX / 4) {}
        Some(update.finish())
    }

    /// 元のPCMが手元にないときの近似。列の端は粗い段へ丸めるので、処理中の表示用に使う。
    pub fn min_max_approx(
        &self,
        start_frame: usize,
        end_frame: usize,
        columns: usize,
    ) -> Option<WaveformWindow> {
        let end = end_frame.min(self.frames);
        let start = start_frame.min(end);
        let columns = columns.min(MAX_WAVEFORM_COLUMNS);
        let mut channels = vec![Vec::new(); self.channels];
        if columns == 0 || end <= start {
            return Some(WaveformWindow {
                start_frame: start,
                end_frame: end,
                channels,
            });
        }
        let span = end - start;
        for column in 0..columns {
            let column_start = start + proportional(span, column, columns);
            let mut column_end = start + proportional(span, column + 1, columns);
            if column_end <= column_start {
                column_end = (column_start + 1).min(end);
            }
            for (channel, out) in channels.iter_mut().enumerate() {
                out.push(self.range_peak_approx(channel, column_start, column_end));
            }
        }
        Some(WaveformWindow {
            start_frame: start,
            end_frame: end,
            channels,
        })
    }

    /// `start_frame..end_frame` を `columns` 列でまとめる。端の不足分だけ元のPCMを見るので、
    /// 結果は総当たりと一致し、粗い中段には段階表を使う。
    pub fn min_max(
        &self,
        clip: &AudioClip,
        start_frame: usize,
        end_frame: usize,
        columns: usize,
    ) -> Option<WaveformWindow> {
        if clip.sample_rate() != self.sample_rate
            || clip.channel_count() != self.channels
            || clip.frame_count() != self.frames
        {
            return None;
        }
        let end = end_frame.min(self.frames);
        let start = start_frame.min(end);
        let columns = columns.min(MAX_WAVEFORM_COLUMNS);
        let mut channels = vec![Vec::new(); self.channels];
        if columns == 0 || end <= start {
            return Some(WaveformWindow {
                start_frame: start,
                end_frame: end,
                channels,
            });
        }

        let span = end - start;
        for column in 0..columns {
            let column_start = start + proportional(span, column, columns);
            let mut column_end = start + proportional(span, column + 1, columns);
            if column_end <= column_start {
                column_end = (column_start + 1).min(end);
            }
            for (channel, out) in channels.iter_mut().enumerate() {
                let samples = clip.channel(channel)?;
                out.push(self.range_peak(channel, samples, column_start, column_end));
            }
        }
        Some(WaveformWindow {
            start_frame: start,
            end_frame: end,
            channels,
        })
    }

    fn range_peak(
        &self,
        channel_index: usize,
        samples: &[f32],
        start: usize,
        end: usize,
    ) -> MinMax {
        let mut pos = start.min(end).min(samples.len());
        let end = end.min(samples.len());
        if pos >= end {
            return MinMax::default();
        }
        let mut peak: Option<MinMax> = None;
        while pos < end {
            if !pos.is_multiple_of(BASE_FRAMES_PER_COLUMN) {
                let next = ((pos / BASE_FRAMES_PER_COLUMN) + 1) * BASE_FRAMES_PER_COLUMN;
                let scan_end = next.min(end);
                for &sample in &samples[pos..scan_end] {
                    add_sample(&mut peak, sample);
                }
                pos = scan_end;
                continue;
            }

            let remaining = end - pos;
            if remaining < BASE_FRAMES_PER_COLUMN {
                for &sample in &samples[pos..end] {
                    add_sample(&mut peak, sample);
                }
                break;
            }
            if let Some((level, width)) = self.aligned_level(pos, remaining) {
                let index = pos / width;
                if let Some(level_peak) = self
                    .levels
                    .get(level)
                    .and_then(|level| level.channels.get(channel_index))
                    .and_then(|channel| channel.get(index))
                {
                    add_peak(&mut peak, *level_peak);
                    pos += width;
                    continue;
                }
            }
            let scan_end = (pos + BASE_FRAMES_PER_COLUMN).min(end);
            for &sample in &samples[pos..scan_end] {
                add_sample(&mut peak, sample);
            }
            pos = scan_end;
        }
        peak.unwrap_or_default()
    }

    fn range_peak_approx(&self, channel_index: usize, start: usize, end: usize) -> MinMax {
        let mut pos = start.min(end).min(self.frames);
        let end = end.min(self.frames);
        let mut peak: Option<MinMax> = None;
        while pos < end {
            let remaining = end - pos;
            if let Some((level, width)) = self.aligned_level(pos, remaining)
                && pos.is_multiple_of(BASE_FRAMES_PER_COLUMN)
            {
                let index = pos / width;
                if let Some(level_peak) = self
                    .levels
                    .get(level)
                    .and_then(|level| level.channels.get(channel_index))
                    .and_then(|channel| channel.get(index))
                {
                    add_peak(&mut peak, *level_peak);
                    pos += width;
                    continue;
                }
            }
            let next = ((pos / BASE_FRAMES_PER_COLUMN) + 1) * BASE_FRAMES_PER_COLUMN;
            if let Some(base_peak) = self
                .levels
                .first()
                .and_then(|level| level.channels.get(channel_index))
                .and_then(|channel| channel.get(pos / BASE_FRAMES_PER_COLUMN))
            {
                add_peak(&mut peak, *base_peak);
            }
            pos = next.min(end);
        }
        peak.unwrap_or_default()
    }

    fn aligned_level(&self, pos: usize, remaining: usize) -> Option<(usize, usize)> {
        if self.levels.is_empty()
            || !pos.is_multiple_of(BASE_FRAMES_PER_COLUMN)
            || remaining < BASE_FRAMES_PER_COLUMN
        {
            return None;
        }
        let block = pos / BASE_FRAMES_PER_COLUMN;
        let length_level = (remaining / BASE_FRAMES_PER_COLUMN).ilog2() as usize;
        let alignment_level = if block == 0 {
            usize::MAX
        } else {
            block.trailing_zeros() as usize
        };
        let level = length_level.min(alignment_level).min(self.levels.len() - 1);
        Some((level, BASE_FRAMES_PER_COLUMN << level))
    }
}

fn add_sample(peak: &mut Option<MinMax>, sample: f32) {
    match peak {
        Some(peak) => peak.add_sample(sample),
        None => *peak = Some(MinMax::sample(sample)),
    }
}

fn add_peak(peak: &mut Option<MinMax>, value: MinMax) {
    match peak {
        Some(peak) => peak.add_peak(value),
        None => *peak = Some(value),
    }
}

fn proportional(span: usize, index: usize, columns: usize) -> usize {
    ((span as u128 * index as u128) / columns as u128) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(frames: usize) -> AudioClip {
        let left = (0..frames)
            .map(|frame| ((frame * 37 % 101) as f32 - 50.0) / 51.0)
            .collect();
        let right = (0..frames)
            .map(|frame| ((frame * 19 % 89) as f32 - 44.0) / 45.0)
            .collect();
        AudioClip::new(48_000, vec![left, right]).unwrap()
    }

    fn brute(samples: &[f32], start: usize, end: usize) -> MinMax {
        let mut out = MinMax::sample(samples[start]);
        for &sample in &samples[start + 1..end] {
            out.add_sample(sample);
        }
        out
    }

    #[test]
    fn waveform_matches_bruteforce() {
        let clip = clip(1_037);
        let peaks = WaveformPeaks::from_clip(&clip);
        for (start, end, columns) in [(0, 1_037, 37), (13, 977, 31), (300, 310, 10), (64, 128, 1)] {
            let window = peaks.min_max(&clip, start, end, columns).unwrap();
            let span = end - start;
            for (channel, window_channel) in window.channels.iter().enumerate() {
                let samples = clip.channel(channel).unwrap();
                for (column, actual) in window_channel.iter().enumerate() {
                    let column_start = start + proportional(span, column, columns);
                    let mut column_end = start + proportional(span, column + 1, columns);
                    if column_end <= column_start {
                        column_end = (column_start + 1).min(end);
                    }
                    assert_eq!(
                        *actual,
                        brute(samples, column_start, column_end),
                        "channel {channel} column {column} range {start}..{end}"
                    );
                }
            }
        }
    }

    #[test]
    fn incremental_builder_matches_whole_clip_builder() {
        let clip = clip(300);
        let whole = WaveformPeaks::from_clip(&clip);
        let mut builder = WaveformPeaksBuilder::new(48_000, 2, 300);
        for channel in 0..2 {
            let samples = clip.channel(channel).unwrap();
            builder.push_frames(channel, &samples[..70]);
            builder.push_frames(channel, &samples[70..]);
        }
        builder.advance_frames(300);
        assert!(builder.is_complete());
        let incremental = builder.finish();
        assert_eq!(whole.levels[0].channels, incremental.levels[0].channels);
    }

    #[test]
    fn updated_range_matches_a_full_rebuild() {
        let original = clip(1_037);
        let mut edited = original.clone();
        for channel in edited.channels_mut() {
            for sample in &mut channel[100..500] {
                *sample *= -0.5;
            }
        }
        let old_peaks = WaveformPeaks::from_clip(&original);
        let updated = old_peaks.updated_range(&edited, 100, 500).unwrap();
        let rebuilt = WaveformPeaks::from_clip(&edited);
        for (updated_level, rebuilt_level) in updated.levels.iter().zip(&rebuilt.levels) {
            assert_eq!(updated_level.channels, rebuilt_level.channels);
        }
    }

    #[test]
    fn pyramid_builder_in_small_steps_matches_whole_clip() {
        let clip = clip(1_037);
        let whole = WaveformPeaks::from_clip(&clip);
        let mut builder =
            WaveformPeaksBuilder::new(clip.sample_rate(), clip.channel_count(), clip.frame_count());
        for (channel, samples) in clip.channels().iter().enumerate() {
            builder.push_frames(channel, samples);
        }
        builder.advance_frames(clip.frame_count());
        let mut pyramid = builder.finish_base();
        while !pyramid.poll(3) {}
        let incremental = pyramid.finish();
        assert_eq!(whole.levels.len(), incremental.levels.len());
        for (whole_level, incremental_level) in whole.levels.iter().zip(&incremental.levels) {
            assert_eq!(
                whole_level.frames_per_column,
                incremental_level.frames_per_column
            );
            assert_eq!(whole_level.channels, incremental_level.channels);
        }
    }

    #[test]
    fn range_update_in_small_steps_matches_a_full_rebuild() {
        let original = clip(1_037);
        let mut edited = original.clone();
        for channel in edited.channels_mut() {
            for sample in &mut channel[100..500] {
                *sample *= -0.5;
            }
        }
        let old_peaks = WaveformPeaks::from_clip(&original);
        let mut update =
            WaveformRangeUpdate::new(&old_peaks, &edited, 100, 500).expect("range update");
        while !update.poll(&edited, 7) {}
        let updated = update.finish();
        let rebuilt = WaveformPeaks::from_clip(&edited);
        for (updated_level, rebuilt_level) in updated.levels.iter().zip(&rebuilt.levels) {
            assert_eq!(updated_level.channels, rebuilt_level.channels);
        }
    }

    #[test]
    fn waveform_columns_have_a_limit() {
        let clip = clip(300);
        let peaks = WaveformPeaks::from_clip(&clip);
        let window = peaks
            .min_max(&clip, 0, 300, MAX_WAVEFORM_COLUMNS + 1)
            .unwrap();
        assert_eq!(window.channels[0].len(), MAX_WAVEFORM_COLUMNS);
    }
}
