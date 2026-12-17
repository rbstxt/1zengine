use serde::{Deserialize, Serialize};

use ez_core::{EditList, EditOp};

use crate::{AudioClip, AudioError};

/// メモリ不足で止まる前に、変換後の長さを制限する。3分48kHzステレオの4倍弱まで。
const MAX_RENDER_FRAMES: usize = crate::MAX_AUDIO_FRAMES;

/// `EditList` だけを持つ履歴。音声データはここに入れない。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct EditHistory {
    current: EditList,
    undo: Vec<EditList>,
    redo: Vec<EditList>,
}

impl EditHistory {
    pub fn current(&self) -> &EditList {
        &self.current
    }

    pub fn apply(&mut self, op: EditOp) {
        self.undo.push(self.current.clone());
        self.current.ops.push(op);
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.current, previous);
        self.redo.push(current);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.current, next);
        self.undo.push(current);
        true
    }
}

/// 編集を適用した音声を作る。`source` は変えず、作業用に1回だけ複製する。
pub fn render(source: &AudioClip, edits: &EditList) -> Result<AudioClip, AudioError> {
    let mut job = RenderJob::new(source, edits);
    while !job.is_complete() {
        job.step(65_536)?;
    }
    job.finish()
}

/// 少しずつ進められるレンダー。`step` は途中で戻り、続きから再開できる。
pub struct RenderJob {
    edits: EditList,
    clip: AudioClip,
    len: usize,
    next_op: usize,
    state: Option<OpState>,
    clipboard: Vec<Vec<f32>>,
}

impl RenderJob {
    pub fn new(source: &AudioClip, edits: &EditList) -> Self {
        Self::new_owned(source.clone(), edits.clone())
    }

    /// すでに持っている音声と編集を移し、再複製を避ける。
    pub fn new_owned(source: AudioClip, edits: EditList) -> Self {
        Self {
            len: source.frame_count(),
            clip: source,
            edits,
            next_op: 0,
            state: None,
            clipboard: Vec::new(),
        }
    }

    pub fn is_complete(&self) -> bool {
        self.state.is_none() && self.next_op >= self.edits.ops.len()
    }

    pub fn operation_index(&self) -> usize {
        self.next_op
    }

    /// 進んだ割合。実行中の操作では、その操作内の進み具合も入れる。
    pub fn progress_ratio(&self) -> f32 {
        let total = self.edits.ops.len().max(1) as f32;
        let (done, active) = if self.state.is_some() {
            (self.next_op.saturating_sub(1), self.state.as_ref())
        } else {
            (self.next_op, None)
        };
        let active_ratio =
            active.map_or(0.0, |state| state.progress_ratio(self.clip.channel_count()));
        ((done as f32 + active_ratio) / total).clamp(0.0, 1.0)
    }

    /// `budget_frames` を目安に進める。構造の入れ替えも断片ごとに行う。
    pub fn step(&mut self, budget_frames: usize) -> Result<bool, AudioError> {
        if self.is_complete() {
            return Ok(true);
        }
        if budget_frames == 0 {
            return Ok(false);
        }
        let mut remaining = budget_frames;
        while remaining > 0 && !self.is_complete() {
            if self.state.is_none() {
                let op = self.edits.ops[self.next_op].clone();
                self.next_op += 1;
                if matches!(op, EditOp::SwapChannels) {
                    let channels = self.clip.channels_mut();
                    if channels.len() == 2 {
                        channels.swap(0, 1);
                    }
                    remaining = remaining.saturating_sub(1);
                    continue;
                }
                if let Some(state) =
                    OpState::new(&op, self.len, self.clip.channel_count(), &self.clipboard)?
                {
                    self.state = Some(state);
                }
                continue;
            }

            let mut state = self.state.take().expect("state was checked");
            let progress = state.process(
                &mut self.clip,
                &mut self.len,
                &mut self.clipboard,
                remaining,
            )?;
            remaining = remaining.saturating_sub(progress.used);
            if progress.done {
                self.state = None;
            } else {
                self.state = Some(state);
                break;
            }
        }
        Ok(self.is_complete())
    }

    pub fn finish(self) -> Result<AudioClip, AudioError> {
        if self.is_complete() {
            Ok(self.clip)
        } else {
            Err(AudioError::UnfinishedRender)
        }
    }
}

struct Progress {
    used: usize,
    done: bool,
}

fn clamp_range(start: usize, end: usize, len: usize) -> (usize, usize) {
    let start = start.min(len);
    let end = end.min(len);
    if start <= end {
        (start, end)
    } else {
        (start, start)
    }
}

fn checked_len(len: usize) -> Result<usize, AudioError> {
    if len > MAX_RENDER_FRAMES {
        Err(AudioError::InvalidOperation(
            "The edited sound is too long".to_owned(),
        ))
    } else {
        Ok(len)
    }
}

fn db_factor(db: f32) -> Result<f32, AudioError> {
    if !db.is_finite() {
        return Err(AudioError::InvalidOperation(
            "Volume is not a number".to_owned(),
        ));
    }
    Ok(10.0f32.powf(db.clamp(-120.0, 60.0) / 20.0))
}

fn clean_sample(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

enum OpState {
    Process(ProcessState),
    Normalize(NormalizeState),
    Reverse(ReverseState),
    Speed(SpeedState),
    Structural(StructuralState),
}

impl OpState {
    fn new(
        op: &EditOp,
        len: usize,
        channels: usize,
        clipboard: &[Vec<f32>],
    ) -> Result<Option<Self>, AudioError> {
        match *op {
            EditOp::Silence { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                Ok((start < end)
                    .then(|| Self::Process(ProcessState::new(ProcessKind::Silence, start, end))))
            }
            EditOp::Gain { start, end, db } => {
                let (start, end) = clamp_range(start, end, len);
                let factor = db_factor(db)?;
                Ok((start < end && factor != 1.0).then(|| {
                    Self::Process(ProcessState::new(ProcessKind::Gain(factor), start, end))
                }))
            }
            EditOp::FadeIn { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                Ok((start < end)
                    .then(|| Self::Process(ProcessState::new(ProcessKind::FadeIn, start, end))))
            }
            EditOp::FadeOut { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                Ok((start < end)
                    .then(|| Self::Process(ProcessState::new(ProcessKind::FadeOut, start, end))))
            }
            EditOp::Normalize { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                Ok((start < end).then(|| Self::Normalize(NormalizeState::new(start, end))))
            }
            EditOp::Reverse { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                Ok((end - start >= 2).then_some(Self::Reverse(ReverseState {
                    start,
                    end,
                    channel: 0,
                    offset: 0,
                })))
            }
            EditOp::ChannelGain {
                start,
                end,
                left_db,
                right_db,
            } => {
                let (start, end) = clamp_range(start, end, len);
                let left = db_factor(left_db)?;
                let right = db_factor(right_db)?;
                Ok((start < end).then(|| {
                    Self::Process(ProcessState::new(
                        ProcessKind::ChannelGain { left, right },
                        start,
                        end,
                    ))
                }))
            }
            EditOp::Speed { start, end, factor } => {
                let (start, end) = clamp_range(start, end, len);
                if start == end || factor == 1.0 {
                    return Ok(None);
                }
                if !factor.is_finite() || factor <= 0.0 {
                    return Err(AudioError::InvalidOperation(
                        "Speed must be greater than zero".to_owned(),
                    ));
                }
                let range_len = end - start;
                let scaled = range_len as f64 / f64::from(factor);
                if !scaled.is_finite() || scaled > MAX_RENDER_FRAMES as f64 {
                    return Err(AudioError::InvalidOperation(
                        "The sound is too long after changing speed".to_owned(),
                    ));
                }
                let new_len = (scaled.floor() as usize).max(1);
                checked_len(len - range_len + new_len)?;
                Ok(Some(Self::Speed(SpeedState {
                    start,
                    end,
                    new_len,
                    channel: 0,
                    output: Vec::with_capacity(new_len),
                    written: 0,
                    resampler: PlaybackRateResampler::new(f64::from(factor), new_len),
                })))
            }
            EditOp::Trim { .. }
            | EditOp::Delete { .. }
            | EditOp::InsertSilence { .. }
            | EditOp::InsertCopy { .. }
            | EditOp::Copy { .. }
            | EditOp::Paste { .. } => {
                Ok(StructuralState::new(op, len, channels, clipboard)?.map(Self::Structural))
            }
            EditOp::SwapChannels => unreachable!(),
        }
    }

    fn progress_ratio(&self, channels: usize) -> f32 {
        match self {
            Self::Process(state) => state.progress_ratio(channels),
            Self::Normalize(state) => state.progress_ratio(channels),
            Self::Reverse(state) => state.progress_ratio(channels),
            Self::Speed(state) => state.progress_ratio(channels),
            Self::Structural(state) => state.progress_ratio(),
        }
    }

    fn process(
        &mut self,
        clip: &mut AudioClip,
        len: &mut usize,
        clipboard: &mut Vec<Vec<f32>>,
        budget: usize,
    ) -> Result<Progress, AudioError> {
        match self {
            Self::Process(state) => Ok(state.process(clip, budget)),
            Self::Normalize(state) => Ok(state.process(clip, budget)),
            Self::Reverse(state) => Ok(state.process(clip, budget)),
            Self::Speed(state) => Ok(state.process(clip, len, budget)),
            Self::Structural(state) => state.process(clip, len, clipboard, budget),
        }
    }
}

#[derive(Clone, Copy)]
enum StructuralKind {
    Trim { start: usize, end: usize },
    Delete { start: usize, end: usize },
    InsertSilence { at: usize, len: usize },
    InsertCopy { start: usize, end: usize, at: usize },
    Copy { start: usize, end: usize },
    Paste { at: usize },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StructuralPhase {
    Start,
    Capture,
    Resize,
    Move,
    Write,
    Done,
}

/// 構造の入れ替えを、チャンネルとフレームの断片に分けて行う状態。
struct StructuralState {
    kind: StructuralKind,
    channel: usize,
    phase: StructuralPhase,
    pos: usize,
    payload: Vec<f32>,
    old_len: usize,
    new_len: usize,
    work_done: usize,
    work_total: usize,
}

impl StructuralState {
    fn new(
        op: &EditOp,
        len: usize,
        channels: usize,
        clipboard: &[Vec<f32>],
    ) -> Result<Option<Self>, AudioError> {
        let (kind, new_len, per_channel_work) = match *op {
            EditOp::Trim { start, end } => {
                if start >= end || start >= len {
                    return Ok(None);
                }
                let end = end.min(len);
                let kept = end - start;
                let moving = if start == 0 { 0 } else { kept };
                (StructuralKind::Trim { start, end }, kept, moving)
            }
            EditOp::Delete { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                if start >= end {
                    return Ok(None);
                }
                let moving = len - end;
                (
                    StructuralKind::Delete { start, end },
                    len - (end - start),
                    moving,
                )
            }
            EditOp::InsertSilence { at, len: count } => {
                if count == 0 {
                    return Ok(None);
                }
                let at = at.min(len);
                let new_len = checked_len(len.checked_add(count).ok_or_else(|| {
                    AudioError::InvalidOperation("The edited sound is too long".to_owned())
                })?)?;
                let tail = len - at;
                (
                    StructuralKind::InsertSilence { at, len: count },
                    new_len,
                    count.saturating_mul(2).saturating_add(tail),
                )
            }
            EditOp::InsertCopy { start, end, at } => {
                let (start, end) = clamp_range(start, end, len);
                let count = end - start;
                if count == 0 {
                    return Ok(None);
                }
                let at = at.min(len);
                let new_len = checked_len(len.checked_add(count).ok_or_else(|| {
                    AudioError::InvalidOperation("The edited sound is too long".to_owned())
                })?)?;
                let tail = len - at;
                (
                    StructuralKind::InsertCopy { start, end, at },
                    new_len,
                    count.saturating_mul(3).saturating_add(tail),
                )
            }
            EditOp::Copy { start, end } => {
                let (start, end) = clamp_range(start, end, len);
                let count = end - start;
                if count == 0 {
                    return Ok(None);
                }
                (StructuralKind::Copy { start, end }, len, count)
            }
            EditOp::Paste { at } => {
                let count = clipboard.first().map_or(0, Vec::len);
                if count == 0
                    || clipboard.len() != channels
                    || clipboard.iter().any(|channel| channel.len() != count)
                {
                    return Ok(None);
                }
                let at = at.min(len);
                let new_len = checked_len(len.checked_add(count).ok_or_else(|| {
                    AudioError::InvalidOperation("The edited sound is too long".to_owned())
                })?)?;
                let tail = len - at;
                (
                    StructuralKind::Paste { at },
                    new_len,
                    count.saturating_mul(2).saturating_add(tail),
                )
            }
            _ => return Ok(None),
        };
        Ok(Some(Self {
            kind,
            channel: 0,
            phase: StructuralPhase::Start,
            pos: 0,
            payload: Vec::new(),
            old_len: len,
            new_len,
            work_done: 0,
            work_total: per_channel_work.saturating_mul(channels.max(1)).max(1),
        }))
    }

    fn progress_ratio(&self) -> f32 {
        (self.work_done as f32 / self.work_total.max(1) as f32).clamp(0.0, 1.0)
    }

    fn copy_count(&self) -> usize {
        match self.kind {
            StructuralKind::InsertSilence { len, .. } => len,
            StructuralKind::InsertCopy { start, end, .. } | StructuralKind::Copy { start, end } => {
                end - start
            }
            StructuralKind::Paste { .. } => self.new_len - self.old_len,
            _ => 0,
        }
    }

    fn prepare_channel(&mut self, clipboard: &mut Vec<Vec<f32>>, channels: usize) {
        self.pos = 0;
        self.payload.clear();
        self.phase = match self.kind {
            StructuralKind::Copy { .. } => {
                if self.channel == 0 {
                    *clipboard = (0..channels)
                        .map(|_| Vec::with_capacity(self.copy_count()))
                        .collect();
                }
                StructuralPhase::Capture
            }
            StructuralKind::InsertCopy { .. } => {
                self.payload = Vec::with_capacity(self.copy_count());
                StructuralPhase::Capture
            }
            StructuralKind::InsertSilence { .. } | StructuralKind::Paste { .. } => {
                StructuralPhase::Resize
            }
            StructuralKind::Trim { .. } | StructuralKind::Delete { .. } => StructuralPhase::Move,
        };
    }

    fn advance_channel(&mut self) {
        self.channel += 1;
        self.phase = StructuralPhase::Start;
        self.pos = 0;
    }

    fn add_work(&mut self, frames: usize) {
        self.work_done = self.work_done.saturating_add(frames);
    }

    fn process_resize(
        &mut self,
        clip: &mut AudioClip,
        count: usize,
        budget: usize,
        used: &mut usize,
    ) {
        let channel = &mut clip.channels_mut()[self.channel];
        if self.pos == 0 {
            channel.reserve(count);
        }
        let amount = (count - self.pos).min(budget - *used);
        let target_len = channel.len() + amount;
        channel.resize(target_len, 0.0);
        self.pos += amount;
        self.add_work(amount);
        *used += amount;
        if self.pos >= count {
            self.pos = 0;
            self.phase = StructuralPhase::Move;
        }
    }

    fn process_move_tail(
        &mut self,
        clip: &mut AudioClip,
        at: usize,
        count: usize,
        budget: usize,
        used: &mut usize,
    ) {
        let tail = self.old_len - at;
        if self.pos >= tail {
            self.pos = 0;
            self.phase = StructuralPhase::Write;
            return;
        }
        let amount = (tail - self.pos).min(budget - *used);
        let source_end = self.old_len - self.pos;
        let source_start = source_end - amount;
        let dest = source_start + count;
        clip.channels_mut()[self.channel].copy_within(source_start..source_end, dest);
        self.pos += amount;
        self.add_work(amount);
        *used += amount;
    }

    fn process(
        &mut self,
        clip: &mut AudioClip,
        len: &mut usize,
        clipboard: &mut Vec<Vec<f32>>,
        budget: usize,
    ) -> Result<Progress, AudioError> {
        let mut used = 0usize;
        let channels = clip.channel_count();
        while used < budget {
            if self.channel >= channels {
                *len = self.new_len;
                return Ok(Progress { used, done: true });
            }
            if self.phase == StructuralPhase::Start {
                self.prepare_channel(clipboard, channels);
                continue;
            }
            if self.phase == StructuralPhase::Done {
                self.advance_channel();
                continue;
            }

            match self.kind {
                StructuralKind::Trim { start, end } => {
                    let move_len = end - start;
                    let (source, dest, move_len) = if start == 0 {
                        (0, 0, 0)
                    } else {
                        (start, 0, move_len)
                    };
                    if self.pos >= move_len {
                        clip.channels_mut()[self.channel].truncate(self.new_len);
                        self.phase = StructuralPhase::Done;
                        continue;
                    }
                    let amount = (move_len - self.pos).min(budget - used);
                    let source_start = source + self.pos;
                    let dest_start = dest + self.pos;
                    clip.channels_mut()[self.channel]
                        .copy_within(source_start..source_start + amount, dest_start);
                    self.pos += amount;
                    self.add_work(amount);
                    used += amount;
                }
                StructuralKind::Delete { start, end } => {
                    let move_len = self.old_len - end;
                    if self.pos >= move_len {
                        clip.channels_mut()[self.channel].truncate(self.new_len);
                        self.phase = StructuralPhase::Done;
                        continue;
                    }
                    let amount = (move_len - self.pos).min(budget - used);
                    let source_start = end + self.pos;
                    let dest_start = start + self.pos;
                    clip.channels_mut()[self.channel]
                        .copy_within(source_start..source_start + amount, dest_start);
                    self.pos += amount;
                    self.add_work(amount);
                    used += amount;
                }
                StructuralKind::Copy { start, .. } => {
                    let count = self.copy_count();
                    if self.pos >= count {
                        self.phase = StructuralPhase::Done;
                        continue;
                    }
                    let amount = (count - self.pos).min(budget - used);
                    let from = start + self.pos;
                    clipboard[self.channel]
                        .extend_from_slice(&clip.channels()[self.channel][from..from + amount]);
                    self.pos += amount;
                    self.add_work(amount);
                    used += amount;
                }
                StructuralKind::InsertSilence { at, len: count } => match self.phase {
                    StructuralPhase::Resize => {
                        self.process_resize(clip, count, budget, &mut used);
                    }
                    StructuralPhase::Move => {
                        self.process_move_tail(clip, at, count, budget, &mut used);
                    }
                    StructuralPhase::Write => {
                        if self.pos >= count {
                            self.phase = StructuralPhase::Done;
                            continue;
                        }
                        let amount = (count - self.pos).min(budget - used);
                        let from = at + self.pos;
                        clip.channels_mut()[self.channel][from..from + amount].fill(0.0);
                        self.pos += amount;
                        self.add_work(amount);
                        used += amount;
                    }
                    _ => {
                        return Err(AudioError::InvalidOperation(
                            "Invalid structural state".to_owned(),
                        ));
                    }
                },
                StructuralKind::InsertCopy { start, end, at } => match self.phase {
                    StructuralPhase::Capture => {
                        let count = end - start;
                        if self.pos >= count {
                            self.pos = 0;
                            self.phase = StructuralPhase::Resize;
                            continue;
                        }
                        let amount = (count - self.pos).min(budget - used);
                        let from = start + self.pos;
                        self.payload
                            .extend_from_slice(&clip.channels()[self.channel][from..from + amount]);
                        self.pos += amount;
                        self.add_work(amount);
                        used += amount;
                    }
                    StructuralPhase::Resize => {
                        self.process_resize(clip, end - start, budget, &mut used);
                    }
                    StructuralPhase::Move => {
                        self.process_move_tail(clip, at, end - start, budget, &mut used);
                    }
                    StructuralPhase::Write => {
                        let count = self.payload.len();
                        if self.pos >= count {
                            self.phase = StructuralPhase::Done;
                            continue;
                        }
                        let amount = (count - self.pos).min(budget - used);
                        let from = at + self.pos;
                        clip.channels_mut()[self.channel][from..from + amount]
                            .copy_from_slice(&self.payload[self.pos..self.pos + amount]);
                        self.pos += amount;
                        self.add_work(amount);
                        used += amount;
                    }
                    _ => {
                        return Err(AudioError::InvalidOperation(
                            "Invalid structural state".to_owned(),
                        ));
                    }
                },
                StructuralKind::Paste { at } => match self.phase {
                    StructuralPhase::Resize => {
                        self.process_resize(clip, self.copy_count(), budget, &mut used);
                    }
                    StructuralPhase::Move => {
                        self.process_move_tail(clip, at, self.copy_count(), budget, &mut used);
                    }
                    StructuralPhase::Write => {
                        let count = self.copy_count();
                        if self.pos >= count {
                            self.phase = StructuralPhase::Done;
                            continue;
                        }
                        let amount = (count - self.pos).min(budget - used);
                        let from = at + self.pos;
                        let source = &clipboard[self.channel][self.pos..self.pos + amount];
                        clip.channels_mut()[self.channel][from..from + amount]
                            .copy_from_slice(source);
                        self.pos += amount;
                        self.add_work(amount);
                        used += amount;
                    }
                    _ => {
                        return Err(AudioError::InvalidOperation(
                            "Invalid structural state".to_owned(),
                        ));
                    }
                },
            }
        }
        Ok(Progress { used, done: false })
    }
}

#[derive(Clone, Copy)]
enum ProcessKind {
    Silence,
    Gain(f32),
    FadeIn,
    FadeOut,
    Normalize(f32),
    ChannelGain { left: f32, right: f32 },
}

struct ProcessState {
    kind: ProcessKind,
    start: usize,
    end: usize,
    channel: usize,
    pos: usize,
}

impl ProcessState {
    fn progress_ratio(&self, channels: usize) -> f32 {
        let frames = self.end.saturating_sub(self.start);
        let total = frames.saturating_mul(channels.max(1)).max(1);
        let done = self
            .channel
            .saturating_mul(frames)
            .saturating_add(self.pos.saturating_sub(self.start));
        (done as f32 / total as f32).clamp(0.0, 1.0)
    }

    fn new(kind: ProcessKind, start: usize, end: usize) -> Self {
        Self {
            kind,
            start,
            end,
            channel: 0,
            pos: start,
        }
    }

    fn process(&mut self, clip: &mut AudioClip, budget: usize) -> Progress {
        let mut used = 0usize;
        let channels = clip.channel_count();
        while used < budget && self.channel < channels {
            if self.pos >= self.end {
                self.channel += 1;
                self.pos = self.start;
                continue;
            }
            let amount = (self.end - self.pos).min(budget - used);
            let start = self.pos;
            let end = start + amount;
            let samples = &mut clip.channels_mut()[self.channel][start..end];
            match self.kind {
                ProcessKind::Silence => samples.fill(0.0),
                ProcessKind::Gain(factor) | ProcessKind::Normalize(factor) => {
                    for sample in samples {
                        *sample = clean_sample(*sample * factor);
                    }
                }
                ProcessKind::FadeIn => {
                    let len = self.end - self.start;
                    for (offset, sample) in samples.iter_mut().enumerate() {
                        let position = start + offset - self.start;
                        *sample = clean_sample(*sample * fade_in_factor(len, position));
                    }
                }
                ProcessKind::FadeOut => {
                    let len = self.end - self.start;
                    for (offset, sample) in samples.iter_mut().enumerate() {
                        let position = start + offset - self.start;
                        *sample = clean_sample(*sample * fade_out_factor(len, position));
                    }
                }
                ProcessKind::ChannelGain { left, right } => {
                    let factor = if channels == 1 || self.channel == 0 {
                        left
                    } else {
                        right
                    };
                    for sample in samples {
                        *sample = clean_sample(*sample * factor);
                    }
                }
            }
            self.pos = end;
            used += amount;
        }
        Progress {
            used,
            done: self.channel >= channels,
        }
    }
}

fn fade_in_factor(len: usize, position: usize) -> f32 {
    if len <= 1 {
        0.0
    } else {
        position as f32 / (len - 1) as f32
    }
}

fn fade_out_factor(len: usize, position: usize) -> f32 {
    if len <= 1 {
        1.0
    } else {
        (len - 1 - position) as f32 / (len - 1) as f32
    }
}

struct NormalizeScanState {
    start: usize,
    end: usize,
    channel: usize,
    pos: usize,
    peak: f32,
}

struct NormalizeState {
    scan: NormalizeScanState,
    apply: Option<ProcessState>,
}

impl NormalizeState {
    fn progress_ratio(&self, channels: usize) -> f32 {
        let frames = self.scan.end.saturating_sub(self.scan.start);
        let total = frames.saturating_mul(channels.max(1)).max(1);
        let scanned = self
            .scan
            .channel
            .saturating_mul(frames)
            .saturating_add(self.scan.pos.saturating_sub(self.scan.start));
        let scan_ratio = scanned as f32 / total as f32;
        let apply_ratio = self
            .apply
            .as_ref()
            .map_or(0.0, |apply| apply.progress_ratio(channels));
        ((scan_ratio + apply_ratio) * 0.5).clamp(0.0, 1.0)
    }

    fn new(start: usize, end: usize) -> Self {
        Self {
            scan: NormalizeScanState {
                start,
                end,
                channel: 0,
                pos: start,
                peak: 0.0,
            },
            apply: None,
        }
    }

    fn process(&mut self, clip: &mut AudioClip, budget: usize) -> Progress {
        let mut used = 0usize;
        if self.apply.is_none() {
            used = self.scan.scan(clip, budget);
            if self.scan.channel < clip.channel_count() {
                return Progress { used, done: false };
            }
            let scale = if self.scan.peak > 0.0 && self.scan.peak.is_finite() {
                1.0 / self.scan.peak
            } else {
                1.0
            };
            if scale == 1.0 {
                return Progress { used, done: true };
            }
            self.apply = Some(ProcessState::new(
                ProcessKind::Normalize(scale),
                self.scan.start,
                self.scan.end,
            ));
        }
        if used < budget {
            let Some(apply) = &mut self.apply else {
                unreachable!();
            };
            let applied = apply.process(clip, budget - used);
            used += applied.used;
            return Progress {
                used,
                done: applied.done,
            };
        }
        Progress { used, done: false }
    }
}

impl NormalizeScanState {
    fn scan(&mut self, clip: &AudioClip, budget: usize) -> usize {
        let mut used = 0usize;
        let channels = clip.channel_count();
        while used < budget && self.channel < channels {
            if self.pos >= self.end {
                self.channel += 1;
                self.pos = self.start;
                continue;
            }
            let amount = (self.end - self.pos).min(budget - used);
            let end = self.pos + amount;
            for &sample in &clip.channels()[self.channel][self.pos..end] {
                let sample = clean_sample(sample).abs();
                if sample > self.peak {
                    self.peak = sample;
                }
            }
            self.pos = end;
            used += amount;
        }
        used
    }
}

struct ReverseState {
    start: usize,
    end: usize,
    channel: usize,
    offset: usize,
}

impl ReverseState {
    fn progress_ratio(&self, channels: usize) -> f32 {
        let pairs = (self.end - self.start) / 2;
        let total = pairs.saturating_mul(channels.max(1)).max(1);
        let done = self
            .channel
            .saturating_mul(pairs)
            .saturating_add(self.offset);
        (done as f32 / total as f32).clamp(0.0, 1.0)
    }

    fn process(&mut self, clip: &mut AudioClip, budget: usize) -> Progress {
        let mut used = 0usize;
        let channels = clip.channel_count();
        let pairs = (self.end - self.start) / 2;
        while used < budget && self.channel < channels {
            if self.offset >= pairs {
                self.channel += 1;
                self.offset = 0;
                continue;
            }
            let amount = (pairs - self.offset).min(budget - used);
            let samples = &mut clip.channels_mut()[self.channel];
            for _ in 0..amount {
                let first = self.start + self.offset;
                let last = self.end - 1 - self.offset;
                samples.swap(first, last);
                self.offset += 1;
            }
            used += amount;
        }
        Progress {
            used,
            done: self.channel >= channels,
        }
    }
}

/// WebAudioの再生レートに近い線形補間。係数表を作らず、1出力2回程度の読み出しで済む。
struct PlaybackRateResampler {
    step: f64,
    output_len: usize,
}

impl PlaybackRateResampler {
    fn new(step: f64, output_len: usize) -> Self {
        Self { step, output_len }
    }

    fn write(&self, input: &[f32], out: &mut Vec<f32>, frames: usize) {
        if input.is_empty() || out.len() >= self.output_len {
            return;
        }
        let end = out.len().saturating_add(frames).min(self.output_len);
        out.reserve(end.saturating_sub(out.len()));
        if self.step == 1.0 && self.output_len == input.len() {
            out.extend_from_slice(&input[out.len()..end]);
            return;
        }
        while out.len() < end {
            let position = out.len() as f64 * self.step;
            let index = position.floor() as usize;
            let fraction = (position - index as f64) as f32;
            let Some(&sample) = input.get(index) else {
                out.push(0.0);
                continue;
            };
            let value = if let Some(&next) = input.get(index + 1) {
                sample + (next - sample) * fraction
            } else if index > 0 {
                let previous = input[index - 1];
                sample + (sample - previous) * fraction
            } else {
                sample
            };
            out.push(if value.is_finite() { value } else { 0.0 });
        }
    }
}

struct SpeedState {
    start: usize,
    end: usize,
    new_len: usize,
    channel: usize,
    output: Vec<f32>,
    written: usize,
    resampler: PlaybackRateResampler,
}

impl SpeedState {
    fn progress_ratio(&self, channels: usize) -> f32 {
        let total = self.new_len.saturating_mul(channels.max(1)).max(1);
        let done = self
            .channel
            .saturating_mul(self.new_len)
            .saturating_add(self.written);
        (done as f32 / total as f32).clamp(0.0, 1.0)
    }

    fn process(&mut self, clip: &mut AudioClip, len: &mut usize, budget: usize) -> Progress {
        let mut used = 0usize;
        while used < budget {
            if self.channel >= clip.channel_count() {
                *len = *len - (self.end - self.start) + self.new_len;
                return Progress { used, done: true };
            }
            if self.written < self.new_len {
                let amount = (self.new_len - self.written).min(budget - used);
                let before = self.output.len();
                let input = &clip.channels()[self.channel][self.start..self.end];
                self.resampler.write(input, &mut self.output, amount);
                self.written = self.output.len();
                used += self.written - before;
            }
            if self.written == self.new_len {
                let output = std::mem::take(&mut self.output);
                clip.channels_mut()[self.channel].splice(self.start..self.end, output);
                self.channel += 1;
                if self.channel < clip.channel_count() {
                    self.output = Vec::with_capacity(self.new_len);
                    self.written = 0;
                }
            }
            if used == 0 {
                break;
            }
        }
        Progress { used, done: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo() -> AudioClip {
        AudioClip::new(
            48_000,
            vec![vec![0.1, 0.2, 0.3, 0.4], vec![-0.1, -0.2, -0.3, -0.4]],
        )
        .unwrap()
    }

    fn edit(op: EditOp) -> EditList {
        EditList { ops: vec![op] }
    }

    #[test]
    fn delete_and_insert_copy_keep_channels_separate() {
        let source = stereo();
        let edits = EditList {
            ops: vec![
                EditOp::Delete { start: 1, end: 2 },
                EditOp::InsertCopy {
                    start: 0,
                    end: 2,
                    at: 3,
                },
            ],
        };
        let out = render(&source, &edits).unwrap();
        assert_eq!(out.channel(0), Some(&[0.1, 0.3, 0.4, 0.1, 0.3][..]));
        assert_eq!(out.channel(1), Some(&[-0.1, -0.3, -0.4, -0.1, -0.3][..]));
    }

    #[test]
    fn gain_fade_and_normalize_boundaries() {
        let source = AudioClip::new(48_000, vec![vec![1.0, 1.0, 1.0]]).unwrap();
        let out = render(
            &source,
            &edit(EditOp::Gain {
                start: 0,
                end: 3,
                db: 6.0,
            }),
        )
        .unwrap();
        assert!((out.channel(0).unwrap()[0] - 10.0f32.powf(0.3)).abs() < 1e-6);

        let out = render(&source, &edit(EditOp::FadeIn { start: 0, end: 3 })).unwrap();
        assert_eq!(out.channel(0), Some(&[0.0, 0.5, 1.0][..]));
        let out = render(&source, &edit(EditOp::FadeOut { start: 0, end: 3 })).unwrap();
        assert_eq!(out.channel(0), Some(&[1.0, 0.5, 0.0][..]));

        let quiet = AudioClip::new(48_000, vec![vec![0.1, -0.5, 0.25]]).unwrap();
        let out = render(&quiet, &edit(EditOp::Normalize { start: 0, end: 3 })).unwrap();
        assert_eq!(out.channel(0), Some(&[0.2, -1.0, 0.5][..]));
    }

    #[test]
    fn reverse_swap_and_channel_gain_do_not_mix() {
        let source = stereo();
        let edits = EditList {
            ops: vec![
                EditOp::Reverse { start: 0, end: 4 },
                EditOp::SwapChannels,
                EditOp::ChannelGain {
                    start: 0,
                    end: 4,
                    left_db: 6.0,
                    right_db: -6.0,
                },
            ],
        };
        let out = render(&source, &edits).unwrap();
        let up = 10.0f32.powf(6.0 / 20.0);
        let down = 10.0f32.powf(-6.0 / 20.0);
        for frame in 0..4 {
            let left_expected = [-0.4, -0.3, -0.2, -0.1][frame] * up;
            let right_expected = [0.4, 0.3, 0.2, 0.1][frame] * down;
            assert!((out.channel(0).unwrap()[frame] - left_expected).abs() < 1e-6);
            assert!((out.channel(1).unwrap()[frame] - right_expected).abs() < 1e-6);
        }
    }

    #[test]
    fn speed_changes_length_and_pitch_by_resampling() {
        let samples = (0..20).map(|frame| frame as f32 / 20.0).collect();
        let source = AudioClip::new(48_000, vec![samples]).unwrap();
        let fast = render(
            &source,
            &edit(EditOp::Speed {
                start: 0,
                end: 20,
                factor: 2.0,
            }),
        )
        .unwrap();
        assert_eq!(fast.frame_count(), 10);
        for output in 2..8 {
            let expected = output as f32 * 2.0 / 20.0;
            assert!(
                (fast.channel(0).unwrap()[output] - expected).abs() < 0.005,
                "fast output {output}"
            );
        }

        let slow = render(
            &source,
            &edit(EditOp::Speed {
                start: 0,
                end: 20,
                factor: 0.5,
            }),
        )
        .unwrap();
        assert_eq!(slow.frame_count(), 40);
        for output in 10..30 {
            let expected = output as f32 * 0.5 / 20.0;
            assert!(
                (slow.channel(0).unwrap()[output] - expected).abs() < 0.005,
                "slow output {output}"
            );
        }
    }

    #[test]
    fn fractional_speed_uses_linear_interpolation() {
        let source = AudioClip::new(48_000, vec![vec![0.0, 1.0, 0.0, -1.0]]).unwrap();
        let out = render(
            &source,
            &edit(EditOp::Speed {
                start: 0,
                end: 4,
                factor: 0.5,
            }),
        )
        .unwrap();
        assert_eq!(
            out.channel(0),
            Some(&[0.0, 0.5, 1.0, 0.5, 0.0, -0.5, -1.0, -1.5][..])
        );
    }

    #[test]
    fn incremental_speed_render_matches_render() {
        let samples = (0..200).map(|frame| (frame as f32 * 0.17).sin()).collect();
        let source = AudioClip::new(48_000, vec![samples]).unwrap();
        let edits = edit(EditOp::Speed {
            start: 10,
            end: 190,
            factor: 1.3,
        });
        let whole = render(&source, &edits).unwrap();
        let mut job = RenderJob::new(&source, &edits);
        while !job.step(1).unwrap() {}
        assert_eq!(job.finish().unwrap(), whole);
    }

    #[test]
    fn copy_paste_reproduces_audio_before_delete() {
        let source = stereo();
        let edits = EditList {
            ops: vec![
                EditOp::Copy { start: 0, end: 2 },
                EditOp::Delete { start: 0, end: 2 },
                EditOp::Paste { at: 2 },
            ],
        };
        let out = render(&source, &edits).unwrap();
        assert_eq!(out.channel(0), Some(&[0.3, 0.4, 0.1, 0.2][..]));
        assert_eq!(out.channel(1), Some(&[-0.3, -0.4, -0.1, -0.2][..]));
        let mut job = RenderJob::new(&source, &edits);
        while !job.step(1).unwrap() {}
        assert_eq!(job.finish().unwrap(), out);
    }

    #[test]
    fn copy_delete_paste_replaces_a_selection() {
        let source = stereo();
        let edits = EditList {
            ops: vec![
                EditOp::Copy { start: 0, end: 2 },
                EditOp::Delete { start: 1, end: 3 },
                EditOp::Paste { at: 1 },
            ],
        };
        let out = render(&source, &edits).unwrap();
        assert_eq!(out.channel(0), Some(&[0.1, 0.1, 0.2, 0.4][..]));
        assert_eq!(out.channel(1), Some(&[-0.1, -0.1, -0.2, -0.4][..]));
    }

    #[test]
    fn empty_or_reversed_trim_is_a_noop() {
        let source = stereo();
        for range in [(2, 1), (4, 99), (2, 2)] {
            let out = render(
                &source,
                &edit(EditOp::Trim {
                    start: range.0,
                    end: range.1,
                }),
            )
            .unwrap();
            assert_eq!(out, source);
        }
    }

    #[test]
    fn gain_db_is_clamped() {
        let source = AudioClip::new(48_000, vec![vec![0.1]]).unwrap();
        let out = render(
            &source,
            &edit(EditOp::Gain {
                start: 0,
                end: 1,
                db: 1_000.0,
            }),
        )
        .unwrap();
        assert!((out.channel(0).unwrap()[0] - 100.0).abs() < 1e-4);
    }

    #[test]
    fn structural_operations_consume_step_budget() {
        let source = AudioClip::with_len(48_000, 1, 10).unwrap();
        let edits = EditList {
            ops: vec![
                EditOp::InsertSilence { at: 0, len: 10 },
                EditOp::InsertSilence { at: 0, len: 10 },
            ],
        };
        let mut job = RenderJob::new(&source, &edits);
        assert!(!job.step(20).unwrap());
        assert_eq!(job.operation_index(), 1);
        assert!(!job.step(30).unwrap());
        assert!(job.step(30).unwrap());
        assert_eq!(job.finish().unwrap().frame_count(), 30);
    }

    #[test]
    fn incremental_render_matches_render() {
        let source = stereo();
        let edits = EditList {
            ops: vec![
                EditOp::Silence { start: 1, end: 2 },
                EditOp::FadeOut { start: 0, end: 4 },
                EditOp::Normalize { start: 0, end: 4 },
            ],
        };
        let whole = render(&source, &edits).unwrap();
        let mut job = RenderJob::new(&source, &edits);
        while !job.step(1).unwrap() {}
        assert_eq!(job.finish().unwrap(), whole);
    }

    #[test]
    fn trim_and_insert_silence_keep_channel_order() {
        let source = stereo();
        let edits = EditList {
            ops: vec![
                EditOp::Trim { start: 1, end: 3 },
                EditOp::InsertSilence { at: 1, len: 2 },
            ],
        };
        let out = render(&source, &edits).unwrap();
        assert_eq!(out.channel(0), Some(&[0.2, 0.0, 0.0, 0.3][..]));
        assert_eq!(out.channel(1), Some(&[-0.2, 0.0, 0.0, -0.3][..]));
        assert_eq!(source.frame_count(), 4);
    }

    #[test]
    fn empty_clip_accepts_empty_operations() {
        let source = AudioClip::empty(48_000, 2).unwrap();
        let edits = EditList {
            ops: vec![
                EditOp::Trim { start: 0, end: 100 },
                EditOp::Silence { start: 0, end: 100 },
                EditOp::Normalize { start: 0, end: 100 },
                EditOp::Reverse { start: 0, end: 100 },
            ],
        };
        let out = render(&source, &edits).unwrap();
        assert_eq!(out.frame_count(), 0);
        assert_eq!(out.channel_count(), 2);
    }

    #[test]
    fn invalid_numbers_and_ranges_do_not_panic() {
        let source = stereo();
        assert!(
            render(
                &source,
                &edit(EditOp::Gain {
                    start: 0,
                    end: 999,
                    db: f32::NAN,
                }),
            )
            .is_err()
        );
        assert!(
            render(
                &source,
                &edit(EditOp::Speed {
                    start: 99,
                    end: 1,
                    factor: 0.0,
                }),
            )
            .is_ok()
        );
        let out = render(&source, &edit(EditOp::Silence { start: 2, end: 999 })).unwrap();
        assert_eq!(out.channel(0), Some(&[0.1, 0.2, 0.0, 0.0][..]));
    }

    #[test]
    fn history_keeps_only_edit_lists() {
        let mut history = EditHistory::default();
        history.apply(EditOp::Silence { start: 0, end: 1 });
        history.apply(EditOp::Reverse { start: 0, end: 2 });
        assert_eq!(history.current().ops.len(), 2);
        assert!(history.undo());
        assert_eq!(history.current().ops.len(), 1);
        assert!(history.redo());
        assert_eq!(history.current().ops.len(), 2);
    }
}
