//! 「音」タブ。原本を残したまま編集記録だけを文書へ積み、表示と試し聞きには適用結果を使う。

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use egui::{
    Align2, Color32, CursorIcon, Key, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, pos2, vec2,
};
use ez_audio::{AudioClip, EditList, EditOp, WaveformPeaks, WaveformWindow};
#[cfg(target_arch = "wasm32")]
use ez_audio::{RenderJob, WaveformPeaksBuilder, WaveformPyramidBuilder, WaveformRangeUpdate};
use ez_core::{Project, Sound, Timeline};
#[cfg(not(target_arch = "wasm32"))]
use rw_native_audio::AudioBackend;
use rw_theme::Theme;

use crate::{
    archive::Assets,
    document::{Document, Edit},
    panels::{Panel, PanelContext},
    sound_icons::{SoundIcon, SoundIcons},
    text,
};

const LIST_WIDTH: f32 = 224.0;
const LIST_ROW_H: f32 = 54.0;
const INFO_H: f32 = 20.0;
const RULER_H: f32 = 22.0;
const BEAT_RULER_H: f32 = 16.0;
const MIN_FRAMES_PER_PIXEL: f64 = 0.02;
#[cfg(target_arch = "wasm32")]
const PEAK_CHUNK_FRAMES: usize = 32_768;
#[cfg(target_arch = "wasm32")]
const RENDER_CHUNK_FRAMES: usize = 32_768;
#[cfg(target_arch = "wasm32")]
const WEB_WORK_BUDGET_MS: f64 = 4.0;
#[cfg(target_arch = "wasm32")]
const WEB_WORK_MAX_CHUNKS: usize = 32;
#[cfg(target_arch = "wasm32")]
const WEB_BYTE_COPY_CHUNK: usize = 262_144;

#[cfg(target_arch = "wasm32")]
fn web_performance_now() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

#[cfg(target_arch = "wasm32")]
fn web_work_done(started_ms: f64, chunks: usize) -> bool {
    chunks >= WEB_WORK_MAX_CHUNKS || web_performance_now() - started_ms >= WEB_WORK_BUDGET_MS
}

fn blend_over(background: Color32, foreground: Color32, opacity: f32) -> Color32 {
    let blend = |a, b| (f32::from(a) * (1.0 - opacity) + f32::from(b) * opacity).round() as u8;
    Color32::from_rgb(
        blend(background.r(), foreground.r()),
        blend(background.g(), foreground.g()),
        blend(background.b(), foreground.b()),
    )
}

fn frame_seconds(frame: usize, sample_rate: u32) -> f64 {
    frame as f64 / f64::from(sample_rate.max(1))
}

fn seconds_frame(seconds: f64, sample_rate: u32, len: usize) -> usize {
    if !seconds.is_finite() {
        return 0;
    }
    (seconds * f64::from(sample_rate.max(1)))
        .round()
        .clamp(0.0, len as f64) as usize
}

fn is_sound_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".wav") || lower.ends_with(".mp3")
}

fn unique_name(base: &str, used: impl Fn(&str) -> bool) -> String {
    let base = if base.trim().is_empty() {
        "Sound"
    } else {
        base.trim()
    };
    if !used(base) {
        return base.to_owned();
    }
    for number in 2..10_000 {
        let candidate = format!("{base}{number}");
        if !used(&candidate) {
            return candidate;
        }
    }
    format!("{base}_{}", usize::MAX)
}

fn sound_file_used(project: &Project, file: &str, except_sound: Option<usize>) -> bool {
    project
        .sounds
        .iter()
        .enumerate()
        .any(|(index, sound)| Some(index) != except_sound && sound.file == file)
        || project.costumes.iter().any(|costume| costume.file == file)
}

/// 編集記録全体を入れ替える。記録だけなので、音声データは履歴に入らない。
struct SoundEditsEdit {
    index: usize,
    value: EditList,
}

impl Edit for SoundEditsEdit {
    fn apply(&mut self, project: &mut Project) {
        if let Some(sound) = project.sounds.get_mut(self.index) {
            std::mem::swap(&mut sound.edits, &mut self.value);
        }
    }

    fn revert(&mut self, project: &mut Project) {
        self.apply(project);
    }

    fn affects_stage(&self) -> bool {
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct SoundRenameEdit {
    index: usize,
    value: String,
}

impl Edit for SoundRenameEdit {
    fn apply(&mut self, project: &mut Project) {
        if let Some(sound) = project.sounds.get_mut(self.index) {
            std::mem::swap(&mut sound.name, &mut self.value);
        }
    }

    fn revert(&mut self, project: &mut Project) {
        self.apply(project);
    }

    fn affects_stage(&self) -> bool {
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct SoundMusicEdit {
    value: Option<usize>,
}

impl Edit for SoundMusicEdit {
    fn apply(&mut self, project: &mut Project) {
        std::mem::swap(&mut project.timeline.music, &mut self.value);
    }

    fn revert(&mut self, project: &mut Project) {
        self.apply(project);
    }

    fn affects_stage(&self) -> bool {
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct SoundInsertEdit {
    index: usize,
    sound: Sound,
    asset: Option<(String, Arc<[u8]>, bool)>,
}

impl Edit for SoundInsertEdit {
    fn apply(&mut self, project: &mut Project) {
        let index = self.index.min(project.sounds.len());
        project.sounds.insert(index, self.sound.clone());
        if let Some(music) = project.timeline.music
            && index <= music
        {
            project.timeline.music = Some(music + 1);
        }
    }

    fn revert(&mut self, project: &mut Project) {
        let index = self.index.min(project.sounds.len().saturating_sub(1));
        if index < project.sounds.len() {
            project.sounds.remove(index);
        }
        if let Some(music) = project.timeline.music
            && music > index
        {
            project.timeline.music = Some(music - 1);
        }
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        if let Some((name, bytes, _)) = &self.asset {
            assets.insert(name.clone(), bytes.clone());
        }
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        if let Some((name, _, remove_on_revert)) = &self.asset
            && *remove_on_revert
        {
            assets.remove(name);
        }
    }

    fn affects_stage(&self) -> bool {
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct SoundDeleteEdit {
    index: usize,
    sound: Sound,
    file: String,
    bytes: Option<Arc<[u8]>>,
    remove_asset: bool,
    music_before: Option<usize>,
}

impl SoundDeleteEdit {
    fn new(project: &Project, assets: &Assets, index: usize) -> Option<Self> {
        let sound = project.sounds.get(index)?.clone();
        Some(Self {
            index,
            file: sound.file.clone(),
            bytes: assets.get(&sound.file).cloned(),
            sound,
            remove_asset: false,
            music_before: project.timeline.music,
        })
    }
}

impl Edit for SoundDeleteEdit {
    fn apply(&mut self, project: &mut Project) {
        self.remove_asset = !sound_file_used(project, &self.file, Some(self.index));
        if self.index < project.sounds.len() {
            project.sounds.remove(self.index);
        }
        match project.timeline.music {
            Some(music) if music == self.index => project.timeline.music = None,
            Some(music) if music > self.index => project.timeline.music = Some(music - 1),
            _ => {}
        }
    }

    fn revert(&mut self, project: &mut Project) {
        let index = self.index.min(project.sounds.len());
        project.sounds.insert(index, self.sound.clone());
        project.timeline.music = self.music_before;
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        if self.remove_asset {
            assets.remove(&self.file);
        }
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        if self.remove_asset
            && let Some(bytes) = &self.bytes
        {
            assets.insert(self.file.clone(), bytes.clone());
        }
    }

    fn affects_stage(&self) -> bool {
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone)]
struct ReadySound {
    clip: Arc<AudioClip>,
    peaks: Arc<WaveformPeaks>,
}

/// 完了した編集結果。 undo/redo で使う直前分だけを残し、PCMはArcで共有する。
#[derive(Clone)]
struct RenderSnapshot {
    edits: EditList,
    ready: ReadySound,
}

const MAX_RENDER_SNAPSHOTS: usize = 2;

struct RenderPlan {
    base_clip: Arc<AudioClip>,
    base_peaks: Arc<WaveformPeaks>,
    base_edits: EditList,
    ops: EditList,
}

fn edit_prefix_len(prefix: &EditList, target: &EditList) -> Option<usize> {
    (prefix.ops.len() <= target.ops.len()
        && prefix.ops.iter().zip(&target.ops).all(|(a, b)| a == b))
    .then_some(prefix.ops.len())
}

fn touch_snapshot(entry: &mut SoundEntry, edits: &EditList) -> Option<ReadySound> {
    let index = entry
        .snapshots
        .iter()
        .position(|snapshot| snapshot.edits == *edits)?;
    let snapshot = entry.snapshots.remove(index);
    let ready = snapshot.ready.clone();
    entry.snapshots.push(snapshot);
    Some(ready)
}

fn remember_snapshot(entry: &mut SoundEntry, edits: &EditList, ready: ReadySound) {
    if edits.is_empty() {
        return;
    }
    if let Some(snapshot) = entry
        .snapshots
        .iter_mut()
        .find(|snapshot| snapshot.edits == *edits)
    {
        snapshot.ready = ready;
    } else {
        entry.snapshots.push(RenderSnapshot {
            edits: edits.clone(),
            ready,
        });
    }
    while entry.snapshots.len() > MAX_RENDER_SNAPSHOTS {
        entry.snapshots.remove(0);
    }
}

fn render_plan(source: &ReadySound, snapshots: &[RenderSnapshot], target: &EditList) -> RenderPlan {
    let mut base_clip = source.clip.clone();
    let mut base_peaks = source.peaks.clone();
    let mut base_edit_count = 0;
    let mut base_edits = EditList::new();
    for snapshot in snapshots {
        let Some(len) = edit_prefix_len(&snapshot.edits, target) else {
            continue;
        };
        if len >= base_edit_count {
            base_clip = snapshot.ready.clip.clone();
            base_peaks = snapshot.ready.peaks.clone();
            base_edit_count = len;
            base_edits = snapshot.edits.clone();
        }
    }
    RenderPlan {
        base_clip,
        base_peaks,
        base_edits,
        ops: EditList {
            ops: target.ops[base_edit_count..].to_vec(),
        },
    }
}

fn retain_base_snapshot(entry: &mut SoundEntry, base_edits: &EditList) {
    if base_edits.is_empty() {
        // 履歴をさかのぼって別枝を作ったときも、直前の結果だけは undo 用に残す。
        if entry.snapshots.len() > 1 {
            let keep = entry.snapshots.len() - 1;
            entry.snapshots.drain(..keep);
        }
    } else {
        entry
            .snapshots
            .retain(|snapshot| snapshot.edits == *base_edits);
    }
}

fn same_length_edit_range(ops: &EditList, len: usize) -> Option<(usize, usize)> {
    let mut range: Option<(usize, usize)> = None;
    let mut add_range = |start: usize, end: usize| {
        let start = start.min(len);
        let end = end.min(len);
        if start < end {
            range = Some(match range {
                Some((old_start, old_end)) => (old_start.min(start), old_end.max(end)),
                None => (start, end),
            });
        }
    };
    for op in &ops.ops {
        match *op {
            EditOp::Trim { .. }
            | EditOp::Delete { .. }
            | EditOp::InsertSilence { .. }
            | EditOp::InsertCopy { .. }
            | EditOp::Paste { .. }
            | EditOp::Speed { .. } => return None,
            EditOp::Copy { .. } => {}
            EditOp::SwapChannels => add_range(0, len),
            EditOp::Silence { start, end }
            | EditOp::Gain { start, end, .. }
            | EditOp::FadeIn { start, end }
            | EditOp::FadeOut { start, end }
            | EditOp::Normalize { start, end }
            | EditOp::Reverse { start, end }
            | EditOp::ChannelGain { start, end, .. } => add_range(start, end),
        }
    }
    range
}

fn peaks_after_render(
    base_peaks: &WaveformPeaks,
    ops: &EditList,
    clip: &AudioClip,
) -> WaveformPeaks {
    if let Some((start, end)) = same_length_edit_range(ops, clip.frame_count())
        && let Some(peaks) = base_peaks.updated_range(clip, start, end)
    {
        return peaks;
    }
    WaveformPeaks::from_clip(clip)
}

/// 画面に出す音。確定済みならPCMを持ち、処理中の表示だけなら段階表を持つ。
#[derive(Clone)]
enum DisplaySound {
    Ready(ReadySound),
    Peaks(Arc<WaveformPeaks>),
}

impl DisplaySound {
    fn frame_count(&self) -> usize {
        match self {
            Self::Ready(ready) => ready.clip.frame_count(),
            Self::Peaks(peaks) => peaks.frames(),
        }
    }

    fn sample_rate(&self) -> u32 {
        match self {
            Self::Ready(ready) => ready.clip.sample_rate(),
            Self::Peaks(peaks) => peaks.sample_rate(),
        }
    }

    fn channel_count(&self) -> usize {
        match self {
            Self::Ready(ready) => ready.clip.channel_count(),
            Self::Peaks(peaks) => peaks.channel_count(),
        }
    }

    fn duration_seconds(&self) -> f64 {
        frame_seconds(self.frame_count(), self.sample_rate())
    }

    fn clip(&self) -> Option<&AudioClip> {
        match self {
            Self::Ready(ready) => Some(ready.clip.as_ref()),
            Self::Peaks(_) => None,
        }
    }

    fn waveform_window(&self, start: usize, end: usize, columns: usize) -> Option<WaveformWindow> {
        match self {
            Self::Ready(ready) => {
                let span = end.saturating_sub(start);
                if span <= columns.saturating_mul(ez_audio::BASE_FRAMES_PER_COLUMN) {
                    ready.peaks.min_max(&ready.clip, start, end, columns)
                } else {
                    // 1列が段階表の幅以上なら、端の誤差は1px未満に収まる。
                    ready.peaks.min_max_approx(start, end, columns)
                }
            }
            Self::Peaks(peaks) => peaks.min_max_approx(start, end, columns),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
enum SourceState {
    #[default]
    Idle,
    Loading,
    Ready(ReadySound),
    Failed(String),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
enum RenderState {
    #[default]
    Idle,
    Loading,
    Ready(ReadySound),
    Failed(String),
}

#[cfg(not(target_arch = "wasm32"))]
enum SoundEvent {
    Source {
        index: usize,
        generation: u64,
        file: String,
        result: Result<ReadySound, String>,
    },
    Render {
        index: usize,
        generation: u64,
        file: String,
        edits: EditList,
        result: Result<ReadySound, String>,
    },
}

#[cfg(target_arch = "wasm32")]
struct PeakBuild {
    base: Option<WaveformPeaksBuilder>,
    pyramid: Option<WaveformPyramidBuilder>,
    next_frame: usize,
    frames: usize,
}

#[cfg(target_arch = "wasm32")]
impl PeakBuild {
    fn new(clip: &AudioClip) -> Self {
        Self {
            base: Some(WaveformPeaksBuilder::new(
                clip.sample_rate(),
                clip.channel_count(),
                clip.frame_count(),
            )),
            pyramid: None,
            next_frame: 0,
            frames: clip.frame_count(),
        }
    }

    fn progress_ratio(&self) -> f32 {
        if let Some(pyramid) = &self.pyramid {
            return 0.85 + 0.15 * pyramid.progress_ratio();
        }
        if self.frames == 0 {
            return 0.85;
        }
        0.85 * (self.next_frame as f32 / self.frames as f32)
    }

    fn poll(&mut self, clip: &AudioClip) -> bool {
        let started_ms = web_performance_now();
        let mut chunks = 0;
        if self.pyramid.is_none() {
            let Some(builder) = self.base.as_mut() else {
                return true;
            };
            loop {
                let start = self.next_frame;
                let len = (clip.frame_count() - start).min(PEAK_CHUNK_FRAMES);
                if len == 0 {
                    break;
                }
                let end = start + len;
                for channel in 0..clip.channel_count() {
                    if let Some(samples) = clip.channel(channel) {
                        builder.push_frames(channel, &samples[start..end]);
                    }
                }
                builder.advance_frames(len);
                self.next_frame = end;
                chunks += 1;
                if builder.is_complete() || web_work_done(started_ms, chunks) {
                    break;
                }
            }
            if !builder.is_complete() {
                return false;
            }
            let builder = self.base.take().expect("base builder was checked");
            self.pyramid = Some(builder.finish_base());
        }
        match self.pyramid.as_mut() {
            Some(pyramid) => loop {
                let complete = pyramid.poll(16_384);
                chunks += 1;
                if complete || web_work_done(started_ms, chunks) {
                    return complete;
                }
            },
            None => true,
        }
    }

    fn finish(self) -> WaveformPeaks {
        if let Some(pyramid) = self.pyramid {
            pyramid.finish()
        } else if let Some(base) = self.base {
            base.finish()
        } else {
            WaveformPeaksBuilder::new(1, 1, 0).finish()
        }
    }
}

#[cfg(target_arch = "wasm32")]
struct WebExtract {
    sample_rate: u32,
    frames: usize,
    next_frame: usize,
    channels: Vec<Vec<f32>>,
}

#[cfg(target_arch = "wasm32")]
impl WebExtract {
    fn new(buffer: &web_sys::AudioBuffer) -> Self {
        let frames = buffer.length() as usize;
        let channels = buffer.number_of_channels().clamp(1, 2) as usize;
        Self {
            sample_rate: buffer.sample_rate() as u32,
            frames,
            next_frame: 0,
            channels: (0..channels).map(|_| Vec::with_capacity(frames)).collect(),
        }
    }

    fn poll(&mut self, buffer: &web_sys::AudioBuffer) -> Result<bool, wasm_bindgen::JsValue> {
        let started_ms = web_performance_now();
        let mut chunks = 0;
        loop {
            let start = self.next_frame;
            let len = (self.frames - start).min(PEAK_CHUNK_FRAMES);
            if len == 0 {
                return Ok(true);
            }
            let end = start + len;
            for (index, channel) in self.channels.iter_mut().enumerate() {
                if channel.len() < end {
                    channel.resize(end, 0.0);
                }
                buffer.copy_from_channel_with_start_in_channel(
                    &mut channel[start..end],
                    index as i32,
                    start as u32,
                )?;
            }
            self.next_frame += len;
            chunks += 1;
            if self.next_frame >= self.frames || web_work_done(started_ms, chunks) {
                return Ok(self.next_frame >= self.frames);
            }
        }
    }

    fn finish(self) -> Result<AudioClip, String> {
        AudioClip::new_presuming_finite(self.sample_rate, self.channels)
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
type WebDecodeOutcome =
    std::rc::Rc<std::cell::RefCell<Option<Result<web_sys::AudioBuffer, String>>>>;

#[cfg(target_arch = "wasm32")]
struct WebDecodeCopy {
    bytes: Arc<[u8]>,
    extension: Option<String>,
    target: js_sys::Uint8Array,
    next: usize,
    repaint: egui::Context,
}

#[cfg(target_arch = "wasm32")]
enum WebSource {
    Idle,
    Copying(WebDecodeCopy),
    Decoding(WebDecodeOutcome),
    Extracting {
        buffer: web_sys::AudioBuffer,
        extract: WebExtract,
    },
    Peaks {
        clip: AudioClip,
        build: PeakBuild,
    },
    Ready(ReadySound),
    Failed(String),
}

#[cfg(target_arch = "wasm32")]
impl Default for WebSource {
    fn default() -> Self {
        Self::Idle
    }
}

#[cfg(target_arch = "wasm32")]
struct ClipCopy {
    source: Arc<AudioClip>,
    sample_rate: u32,
    frames: usize,
    next_frame: usize,
    channels: Vec<Vec<f32>>,
}

#[cfg(target_arch = "wasm32")]
impl ClipCopy {
    fn new(source: Arc<AudioClip>) -> Self {
        let frames = source.frame_count();
        Self {
            sample_rate: source.sample_rate(),
            frames,
            next_frame: 0,
            channels: (0..source.channel_count())
                .map(|_| Vec::with_capacity(frames))
                .collect(),
            source,
        }
    }

    fn poll(&mut self) -> bool {
        let started_ms = web_performance_now();
        let mut chunks = 0;
        loop {
            let start = self.next_frame;
            let len = (self.frames - start).min(RENDER_CHUNK_FRAMES);
            if len == 0 {
                return true;
            }
            let end = start + len;
            for (target, source) in self.channels.iter_mut().zip(
                self.source
                    .channels()
                    .iter()
                    .map(|channel| channel.as_slice()),
            ) {
                target.extend_from_slice(&source[start..end]);
            }
            self.next_frame = end;
            chunks += 1;
            if self.next_frame >= self.frames || web_work_done(started_ms, chunks) {
                return self.next_frame >= self.frames;
            }
        }
    }

    fn finish(self) -> Result<AudioClip, String> {
        AudioClip::new_presuming_finite(self.sample_rate, self.channels)
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
fn poll_render_job(job: &mut RenderJob) -> Result<bool, ez_audio::AudioError> {
    let started_ms = web_performance_now();
    let mut chunks = 0;
    loop {
        if job.step(RENDER_CHUNK_FRAMES)? {
            return Ok(true);
        }
        chunks += 1;
        if web_work_done(started_ms, chunks) {
            return Ok(false);
        }
    }
}

#[cfg(target_arch = "wasm32")]
enum WebRender {
    Idle,
    Copying {
        copy: ClipCopy,
        plan: RenderPlan,
    },
    Rendering {
        job: RenderJob,
        plan: RenderPlan,
    },
    PeakUpdate {
        clip: AudioClip,
        update: WaveformRangeUpdate,
    },
    Peaks {
        clip: AudioClip,
        build: PeakBuild,
    },
    Ready(ReadySound),
    Failed(String),
}

#[cfg(target_arch = "wasm32")]
impl Default for WebRender {
    fn default() -> Self {
        Self::Idle
    }
}

struct SoundEntry {
    generation: u64,
    file: String,
    render_key: Option<EditList>,
    last_waveform: Option<Arc<WaveformPeaks>>,
    #[cfg(not(target_arch = "wasm32"))]
    render_progress: Option<Arc<AtomicU8>>,
    snapshots: Vec<RenderSnapshot>,
    #[cfg(not(target_arch = "wasm32"))]
    source: SourceState,
    #[cfg(not(target_arch = "wasm32"))]
    render: RenderState,
    #[cfg(target_arch = "wasm32")]
    source: WebSource,
    #[cfg(target_arch = "wasm32")]
    render: WebRender,
}

impl SoundEntry {
    fn new(generation: u64, file: String) -> Self {
        Self {
            generation,
            file,
            render_key: None,
            last_waveform: None,
            #[cfg(not(target_arch = "wasm32"))]
            render_progress: None,
            snapshots: Vec::new(),
            source: Default::default(),
            render: Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragMode {
    Select,
    StartEdge,
    EndEdge,
}

#[derive(Clone, Debug)]
struct Clipboard {
    sound: usize,
    file: String,
    start: usize,
    end: usize,
    op_index: usize,
    edits: EditList,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SoundAction {
    Add,
    Select(usize),
    Duplicate(usize),
    Delete(usize),
    SelectAll,
    Rename(usize),
    ToggleMusic(usize),
    PlaySelection,
    PlayCursor,
    StopPreview,
    Cut,
    Copy,
    CopyToNew,
    Paste,
    DeleteRange,
    Trim,
    Silence,
    InsertSilence,
    Gain,
    FadeIn,
    FadeOut,
    Normalize,
    Reverse,
    SwapChannels,
    ChannelGain,
    Speed,
    Faster,
    Slower,
    Louder,
    Softer,
}

struct ViewState {
    start: f64,
    frames_per_pixel: f64,
    sound: Option<(usize, u64, String)>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            start: 0.0,
            frames_per_pixel: 128.0,
            sound: None,
        }
    }
}

impl ViewState {
    fn fit(&mut self, len: usize, width: f32) {
        self.frames_per_pixel =
            (len.max(1) as f64 / f64::from(width.max(1.0))).max(MIN_FRAMES_PER_PIXEL);
        self.start = 0.0;
    }

    fn clamp(&mut self, len: usize, width: f32) {
        let width = f64::from(width.max(1.0));
        let len = len.max(1) as f64;
        let max_fpp = (len / width).max(MIN_FRAMES_PER_PIXEL);
        self.frames_per_pixel = self.frames_per_pixel.clamp(MIN_FRAMES_PER_PIXEL, max_fpp);
        let visible = width * self.frames_per_pixel;
        let max_start = (len - visible).max(0.0);
        self.start = self.start.clamp(0.0, max_start);
    }
}

pub struct SoundPanel {
    selected: Option<usize>,
    entries: BTreeMap<usize, SoundEntry>,
    cursor: usize,
    selection: Option<(usize, usize)>,
    drag: Option<DragMode>,
    drag_anchor: usize,
    view: ViewState,
    snap_beat: bool,
    show_beat_ruler: bool,
    loop_preview: bool,
    more_open: bool,
    clipboard: Option<Clipboard>,
    rename_index: Option<usize>,
    rename_text: String,
    pending_delete: Option<usize>,
    insert_silence_seconds: f64,
    gain_db: f64,
    left_gain_db: f64,
    right_gain_db: f64,
    speed_factor: f64,
    status: Option<String>,
    preview_sound: Option<usize>,
    preview_file: Option<String>,
    preview_name: Option<String>,
    preview_edits: EditList,
    inbox: SoundInbox,
    icons: SoundIcons,
    #[cfg(not(target_arch = "wasm32"))]
    event_tx: Option<std::sync::mpsc::Sender<SoundEvent>>,
    #[cfg(not(target_arch = "wasm32"))]
    event_rx: Option<std::sync::mpsc::Receiver<SoundEvent>>,
    preview: PreviewPlayer,
}

impl Default for SoundPanel {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        Self {
            selected: None,
            entries: BTreeMap::new(),
            cursor: 0,
            selection: None,
            drag: None,
            drag_anchor: 0,
            view: ViewState::default(),
            snap_beat: false,
            show_beat_ruler: false,
            loop_preview: false,
            more_open: false,
            clipboard: None,
            rename_index: None,
            rename_text: String::new(),
            pending_delete: None,
            insert_silence_seconds: 1.0,
            gain_db: 0.0,
            left_gain_db: 0.0,
            right_gain_db: 0.0,
            speed_factor: 1.25,
            status: None,
            preview_sound: None,
            preview_file: None,
            preview_name: None,
            preview_edits: EditList::new(),
            inbox: SoundInbox::default(),
            icons: SoundIcons::default(),
            #[cfg(not(target_arch = "wasm32"))]
            event_tx: Some(event_tx),
            #[cfg(not(target_arch = "wasm32"))]
            event_rx: Some(event_rx),
            preview: PreviewPlayer::default(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_ready(bytes: &[u8], extension: Option<&str>) -> Result<ReadySound, String> {
    let clip = crate::audio_fallback::decode_clip(bytes, extension)?;
    let peaks = WaveformPeaks::from_clip(&clip);
    Ok(ReadySound {
        clip: Arc::new(clip),
        peaks: Arc::new(peaks),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn render_ready(plan: RenderPlan, progress: &AtomicU8) -> Result<ReadySound, String> {
    let mut job = ez_audio::RenderJob::new(&plan.base_clip, &plan.ops);
    while !job.step(65_536).map_err(|error| error.to_string())? {
        progress.store((job.progress_ratio() * 70.0) as u8, Ordering::Relaxed);
    }
    let clip = job.finish().map_err(|error| error.to_string())?;
    progress.store(80, Ordering::Relaxed);
    let peaks = peaks_after_render(&plan.base_peaks, &plan.ops, &clip);
    progress.store(100, Ordering::Relaxed);
    Ok(ReadySound {
        clip: Arc::new(clip),
        peaks: Arc::new(peaks),
    })
}

#[cfg(target_arch = "wasm32")]
fn decode_context() -> Result<web_sys::AudioContext, wasm_bindgen::JsValue> {
    use std::cell::RefCell;

    thread_local! {
        static CONTEXT: RefCell<Option<web_sys::AudioContext>> = const { RefCell::new(None) };
    }
    CONTEXT.with(|stored| {
        if stored.borrow().is_none() {
            *stored.borrow_mut() = Some(web_sys::AudioContext::new()?);
        }
        Ok(stored
            .borrow()
            .as_ref()
            .expect("AudioContext inserted just before")
            .clone())
    })
}

#[cfg(target_arch = "wasm32")]
impl WebDecodeCopy {
    fn new(bytes: Arc<[u8]>, extension: Option<&str>, repaint: egui::Context) -> Self {
        Self {
            target: js_sys::Uint8Array::new_with_length(bytes.len().min(u32::MAX as usize) as u32),
            extension: extension.map(str::to_owned),
            next: 0,
            bytes,
            repaint,
        }
    }

    fn poll(&mut self) -> Result<Option<WebDecodeOutcome>, String> {
        let started_ms = web_performance_now();
        let mut chunks = 0;
        while self.next < self.bytes.len() {
            let end = (self.next + WEB_BYTE_COPY_CHUNK).min(self.bytes.len());
            self.target
                .subarray(self.next as u32, end as u32)
                .copy_from(&self.bytes[self.next..end]);
            self.next = end;
            chunks += 1;
            if self.next < self.bytes.len() && web_work_done(started_ms, chunks) {
                return Ok(None);
            }
        }
        begin_web_decode(
            &self.target,
            self.bytes.clone(),
            self.extension.as_deref(),
            self.repaint.clone(),
        )
        .map(Some)
    }
}

#[cfg(target_arch = "wasm32")]
fn begin_web_decode(
    array: &js_sys::Uint8Array,
    bytes: Arc<[u8]>,
    extension: Option<&str>,
    repaint: egui::Context,
) -> Result<WebDecodeOutcome, String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let context = decode_context()
        .map_err(|error| format!("Could not create the audio environment: {error:?}"))?;
    let promise = context
        .decode_audio_data(&array.buffer())
        .map_err(|error| format!("Could not start decoding the sound: {error:?}"))?;
    let outcome = std::rc::Rc::new(std::cell::RefCell::new(None));
    let pending = std::rc::Rc::clone(&outcome);
    let fallback_context = context.clone();
    let fallback_bytes = bytes.clone();
    let extension = extension.map(str::to_owned);
    wasm_bindgen_futures::spawn_local(async move {
        let decoded = match JsFuture::from(promise).await {
            Ok(value) => value
                .dyn_into::<web_sys::AudioBuffer>()
                .map_err(|value| format!("The decoded sound is invalid: {value:?}")),
            Err(error) => match crate::audio_fallback::decode_legacy_buffer(
                &fallback_context,
                &fallback_bytes,
                extension.as_deref(),
            ) {
                Ok(buffer) => Ok(buffer),
                Err(fallback) => Err(format!("Could not decode the sound: {error:?}. {fallback}")),
            },
        };
        *pending.borrow_mut() = Some(decoded);
        repaint.request_repaint();
    });
    Ok(outcome)
}

#[cfg(target_arch = "wasm32")]
fn start_web_decode(
    bytes: Arc<[u8]>,
    extension: Option<&str>,
    repaint: egui::Context,
) -> Result<WebSource, String> {
    Ok(WebSource::Copying(WebDecodeCopy::new(
        bytes, extension, repaint,
    )))
}

#[cfg(target_arch = "wasm32")]
fn web_render_progress(render: &WebRender) -> Option<usize> {
    match render {
        WebRender::Copying { copy, .. } => {
            Some((copy.next_frame * 30 / copy.frames.max(1)).min(29))
        }
        WebRender::Rendering { job, .. } => Some(30 + (job.progress_ratio() * 45.0) as usize),
        WebRender::PeakUpdate { update, .. } => {
            Some(80 + (update.progress_ratio() * 19.0) as usize)
        }
        WebRender::Peaks { build, .. } => Some((build.progress_ratio() * 100.0) as usize),
        _ => None,
    }
}

impl SoundPanel {
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_native_events(&mut self, project: &Project) {
        let mut events = Vec::new();
        if let Some(rx) = &self.event_rx {
            while let Ok(event) = rx.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                SoundEvent::Source {
                    index,
                    generation,
                    file,
                    result,
                } => {
                    let valid = project
                        .sounds
                        .get(index)
                        .is_some_and(|sound| sound.file == file);
                    let Some(entry) = self.entries.get_mut(&index) else {
                        continue;
                    };
                    if !valid || entry.generation != generation || entry.file != file {
                        continue;
                    }
                    entry.source = match result {
                        Ok(ready) => SourceState::Ready(ready),
                        Err(error) => SourceState::Failed(error),
                    };
                }
                SoundEvent::Render {
                    index,
                    generation,
                    file,
                    edits,
                    result,
                } => {
                    let valid = project
                        .sounds
                        .get(index)
                        .is_some_and(|sound| sound.file == file && sound.edits == edits);
                    let Some(entry) = self.entries.get_mut(&index) else {
                        continue;
                    };
                    if !valid
                        || entry.generation != generation
                        || entry.file != file
                        || entry.render_key.as_ref() != Some(&edits)
                    {
                        continue;
                    }
                    entry.render_progress = None;
                    match result {
                        Ok(ready) => {
                            entry.last_waveform = Some(ready.peaks.clone());
                            remember_snapshot(entry, &edits, ready.clone());
                            entry.render = RenderState::Ready(ready);
                        }
                        Err(error) => entry.render = RenderState::Failed(error),
                    }
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_native(
        &mut self,
        project: &Project,
        assets: &Assets,
        generation: u64,
        repaint: &egui::Context,
    ) {
        self.entries
            .retain(|index, _| *index < project.sounds.len());
        for (index, sound) in project.sounds.iter().enumerate() {
            let entry = self
                .entries
                .entry(index)
                .or_insert_with(|| SoundEntry::new(generation, sound.file.clone()));
            if entry.generation != generation || entry.file != sound.file {
                *entry = SoundEntry::new(generation, sound.file.clone());
            }
            if matches!(entry.source, SourceState::Idle) {
                let Some(bytes) = assets.get(&sound.file).cloned() else {
                    entry.source = SourceState::Failed(format!("Missing asset: {}", sound.file));
                    continue;
                };
                let Some(tx) = self.event_tx.clone() else {
                    continue;
                };
                let extension = sound
                    .file
                    .rsplit('.')
                    .next()
                    .filter(|extension| *extension != sound.file)
                    .map(str::to_owned);
                let file = sound.file.clone();
                let repaint = repaint.clone();
                entry.source = SourceState::Loading;
                std::thread::spawn(move || {
                    let result = decode_ready(&bytes, extension.as_deref());
                    let _ = tx.send(SoundEvent::Source {
                        index,
                        generation,
                        file,
                        result,
                    });
                    repaint.request_repaint();
                });
            }

            if sound.edits.is_empty() {
                entry.render_key = None;
                entry.render = RenderState::Idle;
                entry.last_waveform = None;
                continue;
            }
            if entry.render_key.as_ref() != Some(&sound.edits) {
                entry.render_key = Some(sound.edits.clone());
                entry.render = touch_snapshot(entry, &sound.edits)
                    .map_or(RenderState::Idle, RenderState::Ready);
                if let RenderState::Ready(ready) = &entry.render {
                    entry.last_waveform = Some(ready.peaks.clone());
                }
            }
            if !matches!(entry.render, RenderState::Idle) {
                continue;
            }
            let Some(source) = (match &entry.source {
                SourceState::Ready(ready) => Some(ready.clone()),
                _ => None,
            }) else {
                continue;
            };
            let Some(tx) = self.event_tx.clone() else {
                continue;
            };
            let edits = sound.edits.clone();
            let plan = render_plan(&source, &entry.snapshots, &edits);
            let base_edits = plan.base_edits.clone();
            retain_base_snapshot(entry, &base_edits);
            let file = sound.file.clone();
            let repaint = repaint.clone();
            entry.render = RenderState::Loading;
            let progress = Arc::new(AtomicU8::new(0));
            entry.render_progress = Some(progress.clone());
            std::thread::spawn(move || {
                let result = render_ready(plan, &progress);
                let _ = tx.send(SoundEvent::Render {
                    index,
                    generation,
                    file,
                    edits,
                    result,
                });
                repaint.request_repaint();
            });
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn poll_web_entry(entry: &mut SoundEntry) -> bool {
        let mut working = false;
        let source = std::mem::replace(&mut entry.source, WebSource::Idle);
        entry.source = match source {
            WebSource::Copying(mut copy) => match copy.poll() {
                Ok(Some(outcome)) => {
                    working = true;
                    WebSource::Decoding(outcome)
                }
                Ok(None) => {
                    working = true;
                    WebSource::Copying(copy)
                }
                Err(error) => WebSource::Failed(error),
            },
            WebSource::Decoding(outcome) => {
                let result = outcome.borrow_mut().take();
                match result {
                    None => {
                        working = true;
                        WebSource::Decoding(outcome)
                    }
                    Some(Err(error)) => WebSource::Failed(error),
                    Some(Ok(buffer)) => {
                        let extract = WebExtract::new(&buffer);
                        working = true;
                        WebSource::Extracting { buffer, extract }
                    }
                }
            }
            WebSource::Extracting {
                buffer,
                mut extract,
            } => match extract.poll(&buffer) {
                Ok(true) => {
                    working = true;
                    match extract.finish() {
                        Ok(clip) => {
                            let build = PeakBuild::new(&clip);
                            WebSource::Peaks { clip, build }
                        }
                        Err(error) => WebSource::Failed(error),
                    }
                }
                Ok(false) => {
                    working = true;
                    WebSource::Extracting { buffer, extract }
                }
                Err(error) => WebSource::Failed(format!("Could not read the sound: {error:?}")),
            },
            WebSource::Peaks { clip, mut build } => {
                if build.poll(&clip) {
                    let peaks = build.finish();
                    WebSource::Ready(ReadySound {
                        clip: Arc::new(clip),
                        peaks: Arc::new(peaks),
                    })
                } else {
                    working = true;
                    WebSource::Peaks { clip, build }
                }
            }
            state => state,
        };

        if matches!(entry.render, WebRender::Idle) {
            return working;
        }
        let render = std::mem::replace(&mut entry.render, WebRender::Idle);
        entry.render = match render {
            WebRender::Copying { mut copy, plan } => {
                working = true;
                if copy.poll() {
                    match copy.finish() {
                        Ok(clip) => {
                            let job = RenderJob::new_owned(clip, plan.ops.clone());
                            WebRender::Rendering { job, plan }
                        }
                        Err(error) => WebRender::Failed(error),
                    }
                } else {
                    WebRender::Copying { copy, plan }
                }
            }
            WebRender::Rendering { mut job, plan } => match poll_render_job(&mut job) {
                Ok(false) => {
                    working = true;
                    WebRender::Rendering { job, plan }
                }
                Ok(true) => match job.finish() {
                    Ok(clip) => {
                        if let Some((start, end)) =
                            same_length_edit_range(&plan.ops, clip.frame_count())
                            && let Some(update) =
                                WaveformRangeUpdate::new(&plan.base_peaks, &clip, start, end)
                        {
                            working = true;
                            WebRender::PeakUpdate { clip, update }
                        } else {
                            let build = PeakBuild::new(&clip);
                            working = true;
                            WebRender::Peaks { clip, build }
                        }
                    }
                    Err(error) => WebRender::Failed(error.to_string()),
                },
                Err(error) => WebRender::Failed(error.to_string()),
            },
            WebRender::PeakUpdate { clip, mut update } => {
                let started_ms = web_performance_now();
                let mut chunks = 0;
                let mut complete = update.poll(&clip, PEAK_CHUNK_FRAMES);
                while !complete {
                    chunks += 1;
                    if web_work_done(started_ms, chunks) {
                        break;
                    }
                    complete = update.poll(&clip, PEAK_CHUNK_FRAMES);
                }
                if complete {
                    let ready = ReadySound {
                        clip: Arc::new(clip),
                        peaks: Arc::new(update.finish()),
                    };
                    entry.last_waveform = Some(ready.peaks.clone());
                    if let Some(edits) = entry.render_key.clone() {
                        remember_snapshot(entry, &edits, ready.clone());
                    }
                    WebRender::Ready(ready)
                } else {
                    working = true;
                    WebRender::PeakUpdate { clip, update }
                }
            }
            WebRender::Peaks { clip, mut build } => {
                if build.poll(&clip) {
                    let peaks = build.finish();
                    let ready = ReadySound {
                        clip: Arc::new(clip),
                        peaks: Arc::new(peaks),
                    };
                    entry.last_waveform = Some(ready.peaks.clone());
                    if let Some(edits) = entry.render_key.clone() {
                        remember_snapshot(entry, &edits, ready.clone());
                    }
                    WebRender::Ready(ready)
                } else {
                    working = true;
                    WebRender::Peaks { clip, build }
                }
            }
            state => state,
        };
        working
    }

    #[cfg(target_arch = "wasm32")]
    fn ensure_web(
        &mut self,
        project: &Project,
        assets: &Assets,
        generation: u64,
        repaint: &egui::Context,
    ) {
        self.entries
            .retain(|index, _| *index < project.sounds.len());
        let mut working = false;
        for (index, sound) in project.sounds.iter().enumerate() {
            let entry = self
                .entries
                .entry(index)
                .or_insert_with(|| SoundEntry::new(generation, sound.file.clone()));
            if entry.generation != generation || entry.file != sound.file {
                *entry = SoundEntry::new(generation, sound.file.clone());
            }
            if matches!(entry.source, WebSource::Idle) {
                match assets.get(&sound.file).cloned() {
                    Some(bytes) => match start_web_decode(
                        bytes,
                        sound.file.rsplit('.').next(),
                        repaint.clone(),
                    ) {
                        Ok(source) => entry.source = source,
                        Err(error) => entry.source = WebSource::Failed(error),
                    },
                    None => {
                        entry.source = WebSource::Failed(format!("Missing asset: {}", sound.file));
                    }
                }
            }

            if sound.edits.is_empty() {
                entry.render_key = None;
                entry.render = WebRender::Idle;
                entry.last_waveform = None;
            } else {
                if entry.render_key.as_ref() != Some(&sound.edits) {
                    entry.render_key = Some(sound.edits.clone());
                    entry.render = touch_snapshot(entry, &sound.edits)
                        .map_or(WebRender::Idle, WebRender::Ready);
                    if let WebRender::Ready(ready) = &entry.render {
                        entry.last_waveform = Some(ready.peaks.clone());
                    }
                }
                if matches!(entry.render, WebRender::Idle)
                    && let WebSource::Ready(source) = &entry.source
                    && let Some(edits) = entry.render_key.clone()
                {
                    let source = source.clone();
                    let plan = render_plan(&source, &entry.snapshots, &edits);
                    let base_edits = plan.base_edits.clone();
                    let copy = ClipCopy::new(plan.base_clip.clone());
                    retain_base_snapshot(entry, &base_edits);
                    entry.render = WebRender::Copying { copy, plan };
                }
            }
            working |= Self::poll_web_entry(entry);
        }
        if working {
            repaint.request_repaint();
        }
    }

    fn ensure_cache(&mut self, ctx: &mut PanelContext, egui_ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.poll_native_events(ctx.document.project());
            self.ensure_native(
                ctx.document.project(),
                ctx.document.assets(),
                ctx.document_generation,
                egui_ctx,
            );
        }
        #[cfg(target_arch = "wasm32")]
        {
            let interacting = egui_ctx.input(|input| {
                input.pointer.any_down()
                    || input.smooth_scroll_delta != egui::Vec2::ZERO
                    || input.zoom_delta() != 1.0
            });
            if !interacting {
                self.ensure_web(
                    ctx.document.project(),
                    ctx.document.assets(),
                    ctx.document_generation,
                    egui_ctx,
                );
            }
        }
    }

    fn display_for(&self, index: usize, sound: &Sound) -> Option<DisplaySound> {
        let entry = self.entries.get(&index)?;
        let source = match &entry.source {
            #[cfg(not(target_arch = "wasm32"))]
            SourceState::Ready(ready) => Some(ready.clone()),
            #[cfg(target_arch = "wasm32")]
            WebSource::Ready(ready) => Some(ready.clone()),
            _ => None,
        };
        if sound.edits.is_empty() {
            return source.map(DisplaySound::Ready);
        }
        let rendered = match &entry.render {
            #[cfg(not(target_arch = "wasm32"))]
            RenderState::Ready(ready) => Some(ready.clone()),
            #[cfg(target_arch = "wasm32")]
            WebRender::Ready(ready) => Some(ready.clone()),
            _ => None,
        };
        if let Some(ready) = rendered {
            return Some(DisplaySound::Ready(ready));
        }
        if let Some(peaks) = &entry.last_waveform {
            return Some(DisplaySound::Peaks(peaks.clone()));
        }
        source.map(DisplaySound::Ready)
    }

    /// 現在の編集を全部適用した音。処理中や古い表示用の音は返さない。
    fn current_ready_for(&self, index: usize, sound: &Sound) -> Option<ReadySound> {
        let entry = self.entries.get(&index)?;
        if sound.edits.is_empty() {
            return match &entry.source {
                #[cfg(not(target_arch = "wasm32"))]
                SourceState::Ready(ready) => Some(ready.clone()),
                #[cfg(target_arch = "wasm32")]
                WebSource::Ready(ready) => Some(ready.clone()),
                _ => None,
            };
        }
        match &entry.render {
            #[cfg(not(target_arch = "wasm32"))]
            RenderState::Ready(ready) => Some(ready.clone()),
            #[cfg(target_arch = "wasm32")]
            WebRender::Ready(ready) => Some(ready.clone()),
            _ => None,
        }
    }

    fn cache_message(&self, index: usize, sound: &Sound) -> Option<String> {
        let entry = self.entries.get(&index)?;
        if !sound.edits.is_empty() {
            match &entry.render {
                #[cfg(not(target_arch = "wasm32"))]
                RenderState::Loading => {
                    return Some(match &entry.render_progress {
                        Some(progress) => format!(
                            "Applying edits… {}%",
                            progress.load(Ordering::Relaxed).min(99)
                        ),
                        None => "Applying edits".to_owned(),
                    });
                }
                #[cfg(target_arch = "wasm32")]
                render @ (WebRender::Copying { .. }
                | WebRender::Rendering { .. }
                | WebRender::PeakUpdate { .. }
                | WebRender::Peaks { .. }) => {
                    return Some(match web_render_progress(render) {
                        Some(percent) => format!("Applying edits… {percent}%"),
                        None => "Applying edits".to_owned(),
                    });
                }
                #[cfg(not(target_arch = "wasm32"))]
                RenderState::Failed(error) => return Some(error.clone()),
                #[cfg(target_arch = "wasm32")]
                WebRender::Failed(error) => return Some(error.clone()),
                _ => {}
            }
        }
        match &entry.source {
            #[cfg(not(target_arch = "wasm32"))]
            SourceState::Loading => Some("Loading sound".to_owned()),
            #[cfg(not(target_arch = "wasm32"))]
            SourceState::Failed(error) => Some(error.clone()),
            #[cfg(target_arch = "wasm32")]
            WebSource::Copying(_)
            | WebSource::Decoding(_)
            | WebSource::Extracting { .. }
            | WebSource::Peaks { .. } => Some("Loading sound".to_owned()),
            #[cfg(target_arch = "wasm32")]
            WebSource::Failed(error) => Some(error.clone()),
            _ => None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PreviewPlayer {
    engine: Option<rw_native_audio::NativeAudioEngine>,
    voice: Option<rw_native_audio::VoiceId>,
    clip: Option<Arc<AudioClip>>,
    start: f64,
    end: f64,
    base: f64,
    looping: bool,
    playing: bool,
    volume: f32,
    muted: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for PreviewPlayer {
    fn default() -> Self {
        Self {
            engine: None,
            voice: None,
            clip: None,
            start: 0.0,
            end: 0.0,
            base: 0.0,
            looping: false,
            playing: false,
            volume: 100.0,
            muted: false,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn interleaved_sound(
    clip: &AudioClip,
    start_frame: usize,
    end_frame: usize,
) -> rw_native_audio::DecodedSound {
    let channels = clip.channel_count();
    let frames = end_frame.saturating_sub(start_frame);
    let mut samples = Vec::with_capacity(frames * channels);
    for frame in 0..frames {
        for channel in 0..channels {
            samples.push(
                clip.channel(channel)
                    .and_then(|samples| samples.get(start_frame + frame))
                    .copied()
                    .unwrap_or(0.0)
                    .clamp(-1.0, 1.0),
            );
        }
    }
    rw_native_audio::DecodedSound::new(clip.sample_rate(), channels as u16, samples)
}

#[cfg(not(target_arch = "wasm32"))]
impl PreviewPlayer {
    fn play(
        &mut self,
        clip: Arc<AudioClip>,
        start: f64,
        end: f64,
        looping: bool,
        volume: f32,
        muted: bool,
    ) -> Result<(), String> {
        self.stop();
        if !(start.is_finite() && end.is_finite()) || end <= start {
            return Err("There is no range to play".to_owned());
        }
        let engine = self
            .engine
            .get_or_insert_with(rw_native_audio::NativeAudioEngine::new);
        engine.set_master_volume(volume.clamp(0.0, 100.0) / 100.0);
        engine.set_muted(muted);
        let rate = f64::from(clip.sample_rate().max(1));
        let len = clip.frame_count();
        let start_frame = (start * rate).floor().clamp(0.0, len as f64) as usize;
        let end_frame =
            ((end * rate).ceil().clamp(0.0, len as f64) as usize).max((start_frame + 1).min(len));
        let base = frame_seconds(start_frame, clip.sample_rate());
        let decoded = interleaved_sound(&clip, start_frame, end_frame);
        engine.register_decoded_sound("sound-editor-preview", decoded);
        let voice = engine
            .play_sound_span(
                "sound-editor-preview",
                "sound-editor",
                start - base,
                end - start,
            )
            .map_err(|error| format!("Could not play the sound: {error}"))?;
        self.voice = Some(voice);
        self.clip = Some(clip);
        self.start = start;
        self.end = end;
        self.base = base;
        self.looping = looping;
        self.playing = true;
        self.volume = volume;
        self.muted = muted;
        Ok(())
    }

    fn stop(&mut self) {
        if let (Some(engine), Some(voice)) = (self.engine.as_mut(), self.voice.take()) {
            engine.stop_voice(voice);
        }
        self.playing = false;
    }

    fn position(&mut self) -> Option<f64> {
        if !self.playing {
            return None;
        }
        let position = match (self.engine.as_ref(), self.voice) {
            (Some(engine), Some(voice)) => engine.voice_position_secs(voice),
            _ => None,
        };
        if let Some(position) = position {
            let position = position + self.base;
            if position < self.end + 0.05 {
                return Some(position.min(self.end));
            }
        }
        if self.looping {
            let clip = self.clip.clone()?;
            let (start, end, looping, volume, muted) =
                (self.start, self.end, self.looping, self.volume, self.muted);
            if self.play(clip, start, end, looping, volume, muted).is_ok() {
                return Some(start);
            }
        }
        self.playing = false;
        None
    }

    fn playing(&self) -> bool {
        self.playing
    }

    fn set_volume(&mut self, volume: f32, muted: bool) {
        self.volume = volume;
        self.muted = muted;
        if let Some(engine) = &mut self.engine {
            engine.set_master_volume(volume.clamp(0.0, 100.0) / 100.0);
            engine.set_muted(muted);
        }
    }
}

#[cfg(target_arch = "wasm32")]
struct WebPreviewPlayback {
    source: web_sys::AudioBufferSourceNode,
    started_context: f64,
    start: f64,
    end: f64,
    looping: bool,
}

#[cfg(target_arch = "wasm32")]
struct PreviewPlayer {
    context: Option<web_sys::AudioContext>,
    gain: Option<web_sys::GainNode>,
    playback: Option<WebPreviewPlayback>,
    playing: bool,
    volume: f32,
    muted: bool,
}

#[cfg(target_arch = "wasm32")]
impl Default for PreviewPlayer {
    fn default() -> Self {
        Self {
            context: None,
            gain: None,
            playback: None,
            playing: false,
            volume: 100.0,
            muted: false,
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl PreviewPlayer {
    fn context(&mut self) -> Result<web_sys::AudioContext, String> {
        if let Some(context) = &self.context {
            return Ok(context.clone());
        }
        let context = web_sys::AudioContext::new()
            .map_err(|error| format!("Could not create audio output: {error:?}"))?;
        let gain = context
            .create_gain()
            .map_err(|error| format!("Could not create volume control: {error:?}"))?;
        gain.connect_with_audio_node(&context.destination())
            .map_err(|error| format!("Could not connect audio output: {error:?}"))?;
        gain.gain()
            .set_value(if self.muted { 0.0 } else { self.volume / 100.0 });
        self.gain = Some(gain);
        self.context = Some(context.clone());
        Ok(context)
    }

    fn play(
        &mut self,
        clip: Arc<AudioClip>,
        start: f64,
        end: f64,
        looping: bool,
        volume: f32,
        muted: bool,
    ) -> Result<(), String> {
        use wasm_bindgen_futures::JsFuture;

        self.stop();
        if !(start.is_finite() && end.is_finite()) || end <= start || clip.frame_count() == 0 {
            return Err("There is no range to play".to_owned());
        }
        self.volume = volume;
        self.muted = muted;
        let context = self.context()?;
        let gain = self
            .gain
            .clone()
            .ok_or_else(|| "Volume control is missing".to_owned())?;
        gain.gain()
            .set_value(if muted { 0.0 } else { volume / 100.0 });
        if let Ok(promise) = context.resume() {
            wasm_bindgen_futures::spawn_local(async move {
                let _ = JsFuture::from(promise).await;
            });
        }
        let rate = f64::from(clip.sample_rate().max(1));
        let len = clip.frame_count();
        let start_frame = (start * rate).floor().clamp(0.0, len as f64) as usize;
        let end_frame =
            ((end * rate).ceil().clamp(0.0, len as f64) as usize).max((start_frame + 1).min(len));
        let base = frame_seconds(start_frame, clip.sample_rate());
        let offset = start - base;
        let channels = clip.channel_count() as u32;
        let frames = (end_frame - start_frame).min(u32::MAX as usize) as u32;
        let buffer = context
            .create_buffer(channels, frames, clip.sample_rate() as f32)
            .map_err(|error| format!("Could not create the playback sound: {error:?}"))?;
        for channel in 0..clip.channel_count() {
            if let Some(samples) = clip.channel(channel) {
                buffer
                    .copy_to_channel(&samples[start_frame..end_frame], channel as i32)
                    .map_err(|error| format!("Could not copy the playback sound: {error:?}"))?;
            }
        }
        let source = context
            .create_buffer_source()
            .map_err(|error| format!("Could not create the player: {error:?}"))?;
        source.set_buffer(Some(&buffer));
        source.set_loop(looping);
        if looping {
            source.set_loop_start(offset);
            source.set_loop_end((offset + end - start).min(f64::from(frames) / rate));
        }
        source
            .connect_with_audio_node(&gain)
            .map_err(|error| format!("Could not connect audio output: {error:?}"))?;
        let started_context = context.current_time();
        if looping {
            source
                .start_with_when_and_grain_offset(started_context, offset)
                .map_err(|error| format!("Could not play the sound: {error:?}"))?;
        } else {
            source
                .start_with_when_and_grain_offset_and_grain_duration(
                    started_context,
                    offset,
                    end - start,
                )
                .map_err(|error| format!("Could not play the sound: {error:?}"))?;
        }
        self.playback = Some(WebPreviewPlayback {
            source,
            started_context,
            start,
            end,
            looping,
        });
        self.playing = true;
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(playback) = self.playback.take() {
            let _ = web_sys::AudioScheduledSourceNode::stop(&playback.source);
            let _ = playback.source.disconnect();
        }
        self.playing = false;
    }

    fn position(&mut self) -> Option<f64> {
        if !self.playing {
            return None;
        }
        let playback = self.playback.as_ref()?;
        let context = self.context.as_ref()?;
        let elapsed = (context.current_time() - playback.started_context).max(0.0);
        let duration = (playback.end - playback.start).max(0.0);
        if duration == 0.0 {
            return None;
        }
        if playback.looping {
            return Some(playback.start + elapsed % duration);
        }
        let position = playback.start + elapsed;
        if position >= playback.end {
            self.playing = false;
            return None;
        }
        Some(position)
    }

    fn playing(&self) -> bool {
        self.playing
    }

    fn set_volume(&mut self, volume: f32, muted: bool) {
        self.volume = volume;
        self.muted = muted;
        if let Some(gain) = &self.gain {
            gain.gain()
                .set_value(if muted { 0.0 } else { volume / 100.0 });
        }
    }
}

struct LoadedSoundAsset {
    name: String,
    bytes: Vec<u8>,
    /// 読み込み中に少しずつ計算した名前。未計算なら挿入時にまとめて計算する。
    file_name: Option<String>,
}

#[cfg(target_arch = "wasm32")]
struct PendingSoundCopy {
    name: String,
    source: js_sys::Uint8Array,
    bytes: Vec<u8>,
    total: usize,
    hasher: ez_file::AssetNameHasher,
}

#[cfg(target_arch = "wasm32")]
impl PendingSoundCopy {
    fn new(name: String, source: js_sys::Uint8Array) -> Self {
        let total = source.length() as usize;
        Self {
            name,
            bytes: Vec::with_capacity(total),
            total,
            source,
            hasher: ez_file::AssetNameHasher::new(),
        }
    }

    fn poll(&mut self) -> bool {
        let started_ms = web_performance_now();
        let mut chunks = 0;
        loop {
            let start = self.bytes.len();
            let end = (start + WEB_BYTE_COPY_CHUNK).min(self.total);
            if start >= end {
                return true;
            }
            {
                let target = &mut self.bytes.spare_capacity_mut()[..end - start];
                self.source
                    .subarray(start as u32, end as u32)
                    .copy_to_uninit(target);
            }
            // copy_to_uninit が埋めた範囲までだけを確定させる。
            unsafe { self.bytes.set_len(end) };
            self.hasher.update(&self.bytes[start..end]);
            chunks += 1;
            if end >= self.total || web_work_done(started_ms, chunks) {
                return end >= self.total;
            }
        }
    }

    fn finish(self) -> LoadedSoundAsset {
        let extension = self.name.rsplit('.').next().unwrap_or("wav").to_owned();
        LoadedSoundAsset {
            file_name: Some(self.hasher.finish_name(&extension)),
            name: self.name,
            bytes: self.bytes,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingSoundHash {
    asset: LoadedSoundAsset,
    hasher: ez_file::AssetNameHasher,
    next: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl PendingSoundHash {
    fn new(asset: LoadedSoundAsset) -> Self {
        Self {
            asset,
            hasher: ez_file::AssetNameHasher::new(),
            next: 0,
        }
    }
}

#[derive(Default)]
struct SoundInboxState {
    ready: Vec<LoadedSoundAsset>,
    #[cfg(target_arch = "wasm32")]
    copying: Vec<PendingSoundCopy>,
    #[cfg(not(target_arch = "wasm32"))]
    hashing: Vec<PendingSoundHash>,
}

#[derive(Clone, Default)]
struct SoundInbox(Arc<Mutex<SoundInboxState>>);

impl SoundInbox {
    fn push(&self, asset: LoadedSoundAsset) {
        let mut inner = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(target_arch = "wasm32")]
        inner.ready.push(asset);
        #[cfg(not(target_arch = "wasm32"))]
        inner.hashing.push(PendingSoundHash::new(asset));
    }

    #[cfg(target_arch = "wasm32")]
    fn push_copy(&self, name: String, source: js_sys::Uint8Array) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .copying
            .push(PendingSoundCopy::new(name, source));
    }

    fn poll(&self, ctx: &egui::Context) {
        let mut inner = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(copy) = inner.copying.first_mut()
                && copy.poll()
            {
                let copy = inner.copying.remove(0);
                inner.ready.push(copy.finish());
            }
            if !inner.copying.is_empty() {
                ctx.request_repaint();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let started = std::time::Instant::now();
            while !inner.hashing.is_empty() {
                let complete = {
                    let pending = &mut inner.hashing[0];
                    let end = (pending.next + 65_536).min(pending.asset.bytes.len());
                    pending
                        .hasher
                        .update(&pending.asset.bytes[pending.next..end]);
                    pending.next = end;
                    end >= pending.asset.bytes.len()
                };
                if !complete {
                    if started.elapsed() >= std::time::Duration::from_millis(4) {
                        break;
                    }
                    continue;
                }
                let mut pending = inner.hashing.remove(0);
                let extension = pending
                    .asset
                    .name
                    .rsplit('.')
                    .next()
                    .unwrap_or("wav")
                    .to_owned();
                pending.asset.file_name = Some(pending.hasher.finish_name(&extension));
                inner.ready.push(pending.asset);
            }
            if !inner.hashing.is_empty() {
                ctx.request_repaint();
            }
        }
    }

    fn take(&self) -> Vec<LoadedSoundAsset> {
        std::mem::take(
            &mut self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .ready,
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn request_sound_file(inbox: SoundInbox, ctx: &egui::Context) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Sound", &["wav", "mp3"])
        .pick_file()
    else {
        return;
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let repaint = ctx.clone();
    std::thread::spawn(move || {
        match std::fs::read(&path) {
            Ok(bytes) => inbox.push(LoadedSoundAsset {
                name,
                bytes,
                file_name: None,
            }),
            Err(error) => log::error!("Could not read the sound: {error}"),
        }
        repaint.request_repaint();
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn receive_dropped_sound(
    inbox: SoundInbox,
    file: egui::DroppedFileHandle,
    name: String,
    ctx: &egui::Context,
) {
    let repaint = ctx.clone();
    let path = file.path().to_path_buf();
    std::thread::spawn(move || {
        match std::fs::read(&path) {
            Ok(bytes) => inbox.push(LoadedSoundAsset {
                name,
                bytes,
                file_name: None,
            }),
            Err(error) => log::error!("Could not read the sound: {error}"),
        }
        repaint.request_repaint();
    });
}

#[cfg(target_arch = "wasm32")]
fn request_sound_file(inbox: SoundInbox, ctx: &egui::Context) {
    use wasm_bindgen::{JsCast, closure::Closure};

    let ctx = ctx.clone();
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Some(body) = document.body() else {
        return;
    };
    let Ok(input) = document.create_element("input") else {
        return;
    };
    let Ok(input) = input.dyn_into::<web_sys::HtmlInputElement>() else {
        return;
    };
    input.set_type("file");
    input.set_accept(".wav,.mp3,audio/wav,audio/mpeg");
    input.set_hidden(true);
    let _ = body.append_child(&input);
    let on_change = Closure::once(move |event: web_sys::Event| {
        let input = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok());
        let Some(input) = input else {
            return;
        };
        let file = input.files().and_then(|files| files.item(0));
        input.remove();
        let Some(file) = file else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                inbox.push_copy(file.name(), js_sys::Uint8Array::new(&buffer));
                ctx.request_repaint();
            }
        });
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    input.click();
}

#[cfg(target_arch = "wasm32")]
fn receive_dropped_sound(
    inbox: SoundInbox,
    file: egui::DroppedFileHandle,
    name: String,
    ctx: &egui::Context,
) {
    use wasm_bindgen_futures::JsFuture;

    let ctx = ctx.clone();
    if let Some(web_file) = file.web_file().cloned() {
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(buffer) = JsFuture::from(web_file.array_buffer()).await {
                inbox.push_copy(name, js_sys::Uint8Array::new(&buffer));
                ctx.request_repaint();
            }
        });
    } else {
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(bytes) = file.bytes_async().await {
                inbox.push(LoadedSoundAsset {
                    name,
                    bytes,
                    file_name: None,
                });
                ctx.request_repaint();
            }
        });
    }
}

fn consume_sound_keys(ctx: &egui::Context) -> Vec<SoundAction> {
    if ctx.text_edit_focused() {
        return Vec::new();
    }
    ctx.input_mut(|input| {
        let mut actions = Vec::new();
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
            else {
                return true;
            };
            let key = *key;
            let modifiers = *modifiers;
            let command = modifiers.matches_exact(egui::Modifiers::COMMAND);
            let plain = modifiers.matches_exact(egui::Modifiers::NONE);
            let action = match (key, command, plain) {
                (Key::X, true, _) => Some(SoundAction::Cut),
                (Key::C, true, _) => Some(SoundAction::Copy),
                (Key::V, true, _) => Some(SoundAction::Paste),
                (Key::A, true, _) => Some(SoundAction::SelectAll),
                (Key::Delete | Key::Backspace, _, true) => Some(SoundAction::DeleteRange),
                _ => None,
            };
            if let Some(action) = action {
                actions.push(action);
                false
            } else {
                true
            }
        });
        actions
    })
}

impl SoundPanel {
    fn insert_sound(&mut self, document: &mut Document, asset: LoadedSoundAsset) {
        let LoadedSoundAsset {
            name,
            bytes,
            file_name,
        } = asset;
        if !is_sound_file_name(&name) {
            self.status = Some("Only WAV and MP3 files can be added".to_owned());
            return;
        }
        let extension = name.rsplit('.').next().unwrap_or("wav");
        let file = file_name.unwrap_or_else(|| ez_file::asset_file_name(&bytes, extension));
        let remove_on_revert = document.assets().get(&file).is_none();
        let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(&name);
        let sound_name = unique_name(stem, |candidate| {
            document
                .project()
                .sounds
                .iter()
                .any(|sound| sound.name == candidate)
        });
        let index = document.project().sounds.len();
        let sound = Sound {
            name: sound_name,
            file: file.clone(),
            edits: EditList::new(),
        };
        document.edit(SoundInsertEdit {
            index,
            sound,
            asset: Some((file, Arc::from(bytes.as_slice()), remove_on_revert)),
        });
        self.selected = Some(index);
        self.cursor = 0;
        self.selection = None;
        self.status = None;
    }

    fn receive_assets(&mut self, document: &mut Document, _egui_ctx: &egui::Context) {
        self.inbox.poll(_egui_ctx);
        for asset in self.inbox.take() {
            self.insert_sound(document, asset);
        }
    }

    fn validate_preview_sound(&mut self, project: &Project) {
        let Some(index) = self.preview_sound else {
            return;
        };
        let valid = project.sounds.get(index).is_some_and(|sound| {
            Some(&sound.file) == self.preview_file.as_ref()
                && Some(&sound.name) == self.preview_name.as_ref()
                && edit_prefix_len(&self.preview_edits, &sound.edits).is_some()
        });
        if !valid {
            self.preview.stop();
            self.preview_sound = None;
            self.preview_file = None;
            self.preview_name = None;
            self.preview_edits = EditList::new();
        }
    }

    fn receive_drops(
        &mut self,
        drops: &mut Vec<egui::DroppedFileHandle>,
        egui_ctx: &egui::Context,
    ) {
        for file in std::mem::take(drops) {
            let name = file
                .path()
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "sound.wav".to_owned());
            if is_sound_file_name(&name) {
                receive_dropped_sound(self.inbox.clone(), file, name, egui_ctx);
            } else {
                self.status = Some("Only WAV and MP3 files can be added to Sounds".to_owned());
            }
        }
    }

    fn duplicate_sound(&mut self, document: &mut Document, index: usize) {
        let Some(source) = document.project().sounds.get(index) else {
            return;
        };
        let mut sound = source.clone();
        sound.name = unique_name(&format!("{} copy", source.name), |candidate| {
            document
                .project()
                .sounds
                .iter()
                .any(|sound| sound.name == candidate)
        });
        let insert_at = index + 1;
        if self
            .preview_sound
            .is_some_and(|preview| preview >= insert_at)
        {
            self.preview_sound = self.preview_sound.map(|preview| preview + 1);
        }
        document.edit(SoundInsertEdit {
            index: insert_at,
            sound,
            asset: None,
        });
        self.selected = Some(insert_at);
    }

    fn delete_sound(&mut self, document: &mut Document, index: usize) {
        let Some(edit) = SoundDeleteEdit::new(document.project(), document.assets(), index) else {
            return;
        };
        if self.preview_sound.is_some() {
            self.preview.stop();
            self.preview_sound = None;
        }
        if self.rename_index.is_some() {
            self.rename_index = None;
        }
        if self.clipboard.is_some() {
            self.clipboard = None;
        }
        document.edit(edit);
        if self.selected == Some(index) {
            self.selected = None;
        } else if self.selected.is_some_and(|selected| selected > index) {
            self.selected = self.selected.map(|selected| selected - 1);
        }
        self.pending_delete = None;
    }

    fn rename_sound(&mut self, document: &mut Document, index: usize) {
        let value = unique_name(&self.rename_text, |candidate| {
            document
                .project()
                .sounds
                .iter()
                .enumerate()
                .any(|(at, sound)| at != index && sound.name == candidate)
        });
        if document
            .project()
            .sounds
            .get(index)
            .is_some_and(|sound| sound.name != value)
        {
            if self.preview_sound == Some(index) {
                self.preview_name = Some(value.clone());
            }
            document.edit(SoundRenameEdit { index, value });
        }
        self.rename_index = None;
    }

    fn toggle_music(&mut self, document: &mut Document, index: usize) {
        let value = if document.project().timeline.music == Some(index) {
            None
        } else {
            Some(index)
        };
        document.edit(SoundMusicEdit { value });
    }

    fn normalized_selection(&self, len: usize) -> Option<(usize, usize)> {
        let (start, end) = self.selection?;
        let start = start.min(len);
        let end = end.min(len);
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        (start < end).then_some((start, end))
    }

    fn effect_range(&self, len: usize) -> Option<(usize, usize)> {
        self.normalized_selection(len)
            .or_else(|| (len > 0).then_some((0, len)))
    }

    fn push_op(&mut self, document: &mut Document, index: usize, op: EditOp) {
        let Some(sound) = document.project().sounds.get(index) else {
            return;
        };
        let mut edits = sound.edits.clone();
        edits.push(op);
        document.edit(SoundEditsEdit {
            index,
            value: edits,
        });
        self.status = None;
    }

    fn push_edit_list(&mut self, document: &mut Document, index: usize, edits: EditList) {
        document.edit(SoundEditsEdit {
            index,
            value: edits,
        });
        self.status = None;
    }

    fn play(&mut self, ctx: &mut PanelContext, index: usize, selection: bool) {
        let Some(sound) = ctx.document.project().sounds.get(index) else {
            return;
        };
        let Some(ready) = self.current_ready_for(index, sound) else {
            self.status = Some("The sound is not ready yet".to_owned());
            return;
        };
        let len = ready.clip.frame_count();
        let range = if selection {
            self.normalized_selection(len)
        } else {
            None
        };
        let start_frame = range.map_or(self.cursor.min(len), |(start, _)| start);
        let end_frame = range.map_or(len, |(_, end)| end);
        if end_frame <= start_frame {
            self.status = Some("There is no range to play".to_owned());
            return;
        }
        if ctx.transport.is_playing() {
            ctx.transport.stop();
        }
        let rate = ready.clip.sample_rate();
        let start = frame_seconds(start_frame, rate);
        let end = frame_seconds(end_frame, rate);
        match self.preview.play(
            ready.clip,
            start,
            end,
            self.loop_preview,
            ctx.output_volume,
            ctx.output_muted,
        ) {
            Ok(()) => {
                self.preview_sound = Some(index);
                self.preview_file = Some(sound.file.clone());
                self.preview_name = Some(sound.name.clone());
                self.preview_edits = sound.edits.clone();
                self.status = None;
            }
            Err(error) => self.status = Some(error),
        }
    }

    fn apply_action(
        &mut self,
        ctx: &mut PanelContext,
        action: SoundAction,
        egui_ctx: &egui::Context,
    ) {
        match action {
            SoundAction::Add => request_sound_file(self.inbox.clone(), egui_ctx),
            SoundAction::Select(index) => {
                self.selected = Some(index);
                self.cursor = 0;
                self.selection = None;
                self.rename_index = None;
            }
            SoundAction::Duplicate(index) => self.duplicate_sound(ctx.document, index),
            SoundAction::Delete(index) => self.pending_delete = Some(index),
            SoundAction::Rename(index) => self.rename_sound(ctx.document, index),
            SoundAction::ToggleMusic(index) => self.toggle_music(ctx.document, index),
            SoundAction::PlaySelection => {
                if let Some(index) = self.selected {
                    self.play(ctx, index, true);
                }
            }
            SoundAction::PlayCursor => {
                if let Some(index) = self.selected {
                    self.play(ctx, index, false);
                }
            }
            SoundAction::StopPreview => self.preview.stop(),
            SoundAction::Cut => {
                let Some(index) = self.selected else { return };
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                let Some(ready) = self.current_ready_for(index, sound) else {
                    return;
                };
                let len = ready.clip.frame_count();
                let Some((start, end)) = self.normalized_selection(len) else {
                    return;
                };
                self.clipboard = Some(Clipboard {
                    sound: index,
                    file: sound.file.clone(),
                    start,
                    end,
                    op_index: sound.edits.ops.len(),
                    edits: sound.edits.clone(),
                });
                self.push_op(ctx.document, index, EditOp::Delete { start, end });
            }
            SoundAction::Copy => {
                let Some(index) = self.selected else { return };
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                let Some(ready) = self.current_ready_for(index, sound) else {
                    return;
                };
                let len = ready.clip.frame_count();
                let (start, end) = self.normalized_selection(len).unwrap_or((0, len));
                if start < end {
                    self.clipboard = Some(Clipboard {
                        sound: index,
                        file: sound.file.clone(),
                        start,
                        end,
                        op_index: sound.edits.ops.len(),
                        edits: sound.edits.clone(),
                    });
                }
            }
            SoundAction::CopyToNew => {
                let Some(index) = self.selected else { return };
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                let mut edits = sound.edits.clone();
                if let Some(ready) = self.current_ready_for(index, sound)
                    && let Some((start, end)) = self.normalized_selection(ready.clip.frame_count())
                {
                    edits.push(EditOp::Trim { start, end });
                }
                let mut copied = sound.clone();
                copied.edits = edits;
                copied.name = unique_name(&format!("{} copy", sound.name), |candidate| {
                    ctx.document
                        .project()
                        .sounds
                        .iter()
                        .any(|sound| sound.name == candidate)
                });
                let insert_at = index + 1;
                if self
                    .preview_sound
                    .is_some_and(|preview| preview >= insert_at)
                {
                    self.preview_sound = self.preview_sound.map(|preview| preview + 1);
                }
                ctx.document.edit(SoundInsertEdit {
                    index: insert_at,
                    sound: copied,
                    asset: None,
                });
                self.selected = Some(insert_at);
                self.cursor = 0;
                self.selection = None;
            }
            SoundAction::Paste => {
                let Some(index) = self.selected else { return };
                let Some(clipboard) = self.clipboard.clone() else {
                    return;
                };
                if clipboard.sound != index {
                    self.status =
                        Some("Only a range copied from this sound can be pasted".to_owned());
                    return;
                }
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                if sound.file != clipboard.file {
                    self.status =
                        Some("Only a range copied from this sound can be pasted".to_owned());
                    return;
                }
                let copy_state_still_exists = clipboard.op_index <= sound.edits.ops.len()
                    && clipboard.edits.ops.len() == clipboard.op_index
                    && sound.edits.ops[..clipboard.op_index] == clipboard.edits.ops[..];
                if !copy_state_still_exists {
                    self.status = Some(
                        "The edit history changed after copying. Copy the range again".to_owned(),
                    );
                    return;
                }
                let Some(ready) = self.current_ready_for(index, sound) else {
                    return;
                };
                let len = ready.clip.frame_count();
                let selection = self.normalized_selection(len);
                let mut edits = sound.edits.clone();
                let copy_at = clipboard.op_index.min(edits.ops.len());
                edits.ops.insert(
                    copy_at,
                    EditOp::Copy {
                        start: clipboard.start,
                        end: clipboard.end,
                    },
                );
                if let Some((start, end)) = selection {
                    edits.push(EditOp::Delete { start, end });
                    edits.push(EditOp::Paste { at: start });
                    self.selection = Some((start, start + (clipboard.end - clipboard.start)));
                    self.cursor = start;
                } else {
                    edits.push(EditOp::Paste { at: len });
                    self.selection = None;
                    self.cursor = len + (clipboard.end - clipboard.start);
                }
                self.push_edit_list(ctx.document, index, edits);
            }
            SoundAction::DeleteRange
            | SoundAction::Trim
            | SoundAction::Silence
            | SoundAction::Gain
            | SoundAction::FadeIn
            | SoundAction::FadeOut
            | SoundAction::Normalize
            | SoundAction::Reverse
            | SoundAction::ChannelGain
            | SoundAction::Speed
            | SoundAction::Faster
            | SoundAction::Slower
            | SoundAction::Louder
            | SoundAction::Softer => {
                let Some(index) = self.selected else { return };
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                let Some(ready) = self.current_ready_for(index, sound) else {
                    return;
                };
                let len = ready.clip.frame_count();
                let range = if matches!(action, SoundAction::DeleteRange | SoundAction::Trim) {
                    self.normalized_selection(len)
                } else {
                    self.effect_range(len)
                };
                let Some((start, end)) = range else { return };
                let op = match action {
                    SoundAction::DeleteRange => EditOp::Delete { start, end },
                    SoundAction::Trim => EditOp::Trim { start, end },
                    SoundAction::Silence => EditOp::Silence { start, end },
                    SoundAction::Gain => EditOp::Gain {
                        start,
                        end,
                        db: self.gain_db as f32,
                    },
                    SoundAction::FadeIn => EditOp::FadeIn { start, end },
                    SoundAction::FadeOut => EditOp::FadeOut { start, end },
                    SoundAction::Normalize => EditOp::Normalize { start, end },
                    SoundAction::Reverse => EditOp::Reverse { start, end },
                    SoundAction::ChannelGain => EditOp::ChannelGain {
                        start,
                        end,
                        left_db: self.left_gain_db as f32,
                        right_db: self.right_gain_db as f32,
                    },
                    SoundAction::Speed => EditOp::Speed {
                        start,
                        end,
                        factor: self.speed_factor as f32,
                    },
                    SoundAction::Faster => EditOp::Speed {
                        start,
                        end,
                        factor: 1.259921,
                    },
                    SoundAction::Slower => EditOp::Speed {
                        start,
                        end,
                        factor: 1.0 / 1.259921,
                    },
                    SoundAction::Louder => EditOp::Gain {
                        start,
                        end,
                        db: 20.0 * 1.25f32.log10(),
                    },
                    SoundAction::Softer => EditOp::Gain {
                        start,
                        end,
                        db: 20.0 * 0.75f32.log10(),
                    },
                    _ => unreachable!(),
                };
                self.push_op(ctx.document, index, op);
            }
            SoundAction::InsertSilence => {
                let Some(index) = self.selected else { return };
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                let Some(ready) = self.current_ready_for(index, sound) else {
                    return;
                };
                let len = ready.clip.frame_count();
                let rate = ready.clip.sample_rate();
                let at = self
                    .normalized_selection(len)
                    .map_or(self.cursor.min(len), |(start, _)| start);
                let count =
                    seconds_frame(self.insert_silence_seconds.max(0.0), rate, usize::MAX / 2)
                        .min(ez_audio::MAX_AUDIO_FRAMES.saturating_sub(len));
                if count > 0 {
                    self.push_op(
                        ctx.document,
                        index,
                        EditOp::InsertSilence { at, len: count },
                    );
                }
            }
            SoundAction::SwapChannels => {
                if let Some(index) = self.selected {
                    self.push_op(ctx.document, index, EditOp::SwapChannels);
                }
            }
            SoundAction::SelectAll => {
                let Some(index) = self.selected else { return };
                let Some(sound) = ctx.document.project().sounds.get(index) else {
                    return;
                };
                if let Some(ready) = self.current_ready_for(index, sound) {
                    self.selection = Some((0, ready.clip.frame_count()));
                }
            }
        }
    }
}

fn format_duration(seconds: f64) -> String {
    if seconds >= 60.0 {
        format!("{}:{:04.1}", seconds as usize / 60, seconds % 60.0)
    } else {
        format!("{seconds:.2} s")
    }
}

fn format_time_reference(seconds: f64) -> String {
    let minutes = (seconds / 60.0).floor();
    format!("{:02}:{:05.2}", minutes as i64, seconds - minutes * 60.0)
}

fn format_duration_reference(
    playhead: Option<f64>,
    trim_start: Option<f64>,
    trim_end: Option<f64>,
    duration: f64,
) -> String {
    let trim_start = trim_start.unwrap_or(0.0);
    let trim_end = trim_end.unwrap_or(1.0);
    let playhead = playhead.unwrap_or(trim_start);
    let size = {
        let size = trim_end - trim_start;
        if size == 0.0 { 1.0 } else { size }
    };
    let trim_duration = size * duration;
    let current = (playhead - trim_start) / size * trim_duration;
    format!(
        "{} / {}",
        format_time_reference(current),
        format_time_reference(trim_duration)
    )
}

fn format_sound_size(bytes: usize) -> String {
    if bytes > 1_000_000 {
        format!("{:.2}MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{:.2}KB", bytes as f64 / 1_000.0)
    }
}

fn nice_time_step(seconds_per_pixel: f64) -> f64 {
    let want = seconds_per_pixel * 72.0;
    let mut step = 0.001_f64;
    while step < want {
        step *= 10.0;
    }
    for candidate in [step / 10.0, step / 5.0, step / 2.0, step] {
        if candidate >= want {
            return candidate;
        }
    }
    step
}

fn paint_small_waveform(
    painter: &egui::Painter,
    rect: Rect,
    ready: Option<&DisplaySound>,
    color: Color32,
    center_color: Color32,
) {
    painter.rect_filled(rect, 2.0, center_color.gamma_multiply(0.16));
    painter.line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0, center_color.gamma_multiply(0.45)),
    );
    let Some(ready) = ready else {
        return;
    };
    let columns = rect.width().floor().max(1.0) as usize;
    let Some(window) = ready.waveform_window(0, ready.frame_count(), columns.max(1)) else {
        return;
    };
    for channel in window.channels.iter().take(1) {
        for (x, peak) in channel.iter().enumerate() {
            let x = rect.left() + x as f32 + 0.5;
            let half = rect.height() * 0.42;
            let center = rect.center().y;
            let min = peak.min.clamp(-1.0, 1.0);
            let max = peak.max.clamp(-1.0, 1.0);
            painter.line_segment(
                [
                    pos2(x, center - max * half),
                    pos2(x, (center - min * half).max(center - max * half + 1.0)),
                ],
                Stroke::new(1.0, color),
            );
        }
    }
}

fn themed_button_width(ctx: &egui::Context, label: &str) -> f32 {
    (text::width(ctx, label, text::NORMAL, false) + 16.0).max(36.0)
}

fn themed_checkbox_width(ctx: &egui::Context, label: &str) -> f32 {
    20.0 + text::width(ctx, label, text::NORMAL, false)
}

fn icon_button_width(ctx: &egui::Context, label: &str) -> f32 {
    (text::width(ctx, label, text::SMALL, false) + 22.0).max(48.0)
}

/// 折り返し配置になる行数を幅から見積もる。
fn wrapped_rows(available: f32, start_x: f32, widths: &[f32], gap: f32) -> usize {
    let mut rows = 1usize;
    let mut x = start_x;
    for &width in widths {
        if x > start_x && x + width > available {
            rows += 1;
            x = start_x;
        }
        x += width + gap;
    }
    rows
}

fn nice_beat_step(beats_per_pixel: f64) -> f64 {
    let want = beats_per_pixel * 54.0;
    let mut step = 1.0;
    while step < want {
        step *= 2.0;
    }
    step
}

impl SoundPanel {
    /// TurboWarpのアイコンボタン。透明な丸角ボタンに、上のアイコンと小さいラベルを置く。
    fn icon_button(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        icon: SoundIcon,
        label: &str,
        enabled: bool,
    ) -> bool {
        let width = text::width(ui.ctx(), label, text::SMALL, false).max(24.0) + 22.0;
        let (rect, response) = ui.allocate_exact_size(
            vec2(width.max(48.0), 44.0),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if enabled && response.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, 8.0, theme.looks_light_transparent);
        }
        let opacity = if enabled { 1.0 } else { 0.45 };
        self.icons.paint(
            ui,
            icon,
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 15.0), vec2(22.0, 22.0)),
            theme.looks_secondary,
            opacity,
        );
        text::paint(
            ui.painter(),
            pos2(rect.center().x, rect.bottom() - 8.0),
            Align2::CENTER_CENTER,
            label,
            text::SMALL,
            false,
            theme.text_primary.gamma_multiply(opacity),
        );
        enabled && response.clicked()
    }

    /// TurboWarpの小さい角丸アイコンボタン。
    fn small_icon_button(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        icon: SoundIcon,
        label: &str,
        enabled: bool,
    ) -> bool {
        let (rect, response) = ui.allocate_exact_size(
            vec2(31.0, 31.0),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        response.clone().on_hover_text(label);
        ui.painter().rect(
            rect,
            4.0,
            if enabled && response.is_pointer_button_down_on() {
                theme.looks_light_transparent
            } else {
                theme.input_background
            },
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        self.icons.paint(
            ui,
            icon,
            Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
            theme.looks_secondary,
            if enabled { 1.0 } else { 0.25 },
        );
        enabled && response.clicked()
    }

    /// rw-themeの書体で描く小さなボタン。本家の小さなボタンに寄せる。
    fn themed_button(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        label: &str,
        enabled: bool,
    ) -> (bool, Rect) {
        let width = themed_button_width(ui.ctx(), label);
        let (rect, response) = ui.allocate_exact_size(
            vec2(width, 26.0),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let pressed = enabled && response.is_pointer_button_down_on();
        ui.painter().rect(
            rect,
            5.0,
            if pressed {
                theme.looks_light_transparent
            } else {
                theme.input_background
            },
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        text::paint(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            text::NORMAL,
            false,
            theme
                .text_primary
                .gamma_multiply(if enabled { 1.0 } else { 0.45 }),
        );
        (enabled && response.clicked(), rect)
    }

    /// rw-themeの書体で描くラベル。
    fn themed_label(&self, ui: &mut Ui, theme: &Theme, label: &str) {
        let width = text::width(ui.ctx(), label, text::NORMAL, false);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
        text::paint(
            ui.painter(),
            pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            label,
            text::NORMAL,
            false,
            theme.text_primary,
        );
    }

    /// rw-themeの書体で描くチェック箱。
    fn themed_checkbox(ui: &mut Ui, theme: &Theme, value: &mut bool, label: &str) -> bool {
        let width = themed_checkbox_width(ui.ctx(), label);
        let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
        let mut changed = false;
        if response.clicked() {
            *value = !*value;
            changed = true;
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let box_rect =
            Rect::from_min_size(pos2(rect.left(), rect.center().y - 7.0), vec2(14.0, 14.0));
        ui.painter().rect(
            box_rect,
            3.0,
            if *value {
                theme.looks_secondary
            } else {
                theme.input_background
            },
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        if *value {
            let center_y = box_rect.center().y;
            ui.painter().line_segment(
                [
                    pos2(box_rect.left() + 3.0, center_y),
                    pos2(box_rect.center().x - 1.0, box_rect.bottom() - 3.0),
                ],
                Stroke::new(2.0, Color32::WHITE),
            );
            ui.painter().line_segment(
                [
                    pos2(box_rect.center().x - 1.0, box_rect.bottom() - 3.0),
                    pos2(box_rect.right() - 3.0, box_rect.top() + 3.0),
                ],
                Stroke::new(2.0, Color32::WHITE),
            );
        }
        text::paint(
            ui.painter(),
            pos2(box_rect.right() + 6.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            text::NORMAL,
            false,
            theme.text_primary,
        );
        changed
    }

    /// TurboWarpの大きい丸い再生ボタン。
    fn play_button(&mut self, ui: &mut Ui, theme: &Theme, playing: bool, enabled: bool) -> bool {
        let (rect, response) = ui.allocate_exact_size(
            vec2(52.0, 52.0),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        response
            .clone()
            .on_hover_text(if playing { "Stop" } else { "Play" });
        let center = rect.center();
        let color = if enabled {
            theme.looks_secondary
        } else {
            theme.looks_secondary.gamma_multiply(0.45)
        };
        ui.painter().circle_filled(center, 24.0, color);
        let icon = if playing {
            SoundIcon::Stop
        } else {
            SoundIcon::Play
        };
        self.icons.paint(
            ui,
            icon,
            Rect::from_center_size(center, vec2(23.0, 23.0)),
            theme.looks_secondary,
            1.0,
        );
        enabled && response.clicked()
    }

    fn list_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        ctx: &mut PanelContext,
        actions: &mut Vec<SoundAction>,
    ) {
        ui.painter()
            .rect_filled(rect, 0.0, ctx.theme.assets_background);
        ui.painter().line_segment(
            [rect.right_top(), rect.right_bottom()],
            Stroke::new(1.0, ctx.theme.ui_black_transparent),
        );
        let header_widths = [
            themed_button_width(ui.ctx(), "Duplicate"),
            themed_button_width(ui.ctx(), "Delete"),
            themed_button_width(ui.ctx(), "Set as music"),
        ];
        let header_rows = wrapped_rows(rect.width(), 10.0, &header_widths, 6.0);
        let header_h = 4.0 + header_rows as f32 * 26.0 + (header_rows - 1) as f32 * 6.0 + 4.0;
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), header_h));
        ui.scope_builder(UiBuilder::new().max_rect(header), |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                let selected = self.selected;
                ui.add_enabled_ui(selected.is_some(), |ui| {
                    if self
                        .themed_button(ui, ctx.theme, "Duplicate", selected.is_some())
                        .0
                        && let Some(index) = selected
                    {
                        actions.push(SoundAction::Duplicate(index));
                    }
                    if self
                        .themed_button(ui, ctx.theme, "Delete", selected.is_some())
                        .0
                        && let Some(index) = selected
                    {
                        actions.push(SoundAction::Delete(index));
                    }
                    let music = selected
                        .is_some_and(|index| ctx.document.project().timeline.music == Some(index));
                    if self
                        .themed_button(
                            ui,
                            ctx.theme,
                            if music { "Unset music" } else { "Set as music" },
                            selected.is_some(),
                        )
                        .0
                        && let Some(index) = selected
                    {
                        actions.push(SoundAction::ToggleMusic(index));
                    }
                });
            });
        });

        let list_rect = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
            if ctx.document.project().sounds.is_empty() {
                // 音が無いときはスクロールバー自体を出さない。
                ui.add_space(12.0);
                text::paint(
                    ui.painter(),
                    pos2(list_rect.left() + 12.0, list_rect.top() + 22.0),
                    Align2::LEFT_CENTER,
                    "Add a WAV or MP3 file",
                    text::SMALL,
                    false,
                    ctx.theme.text_primary_transparent,
                );
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = (list_rect.width() - 10.0).max(40.0);
                for (index, sound) in ctx.document.project().sounds.iter().enumerate() {
                    let (row_rect, response) =
                        ui.allocate_exact_size(vec2(width, LIST_ROW_H), Sense::click());
                    let selected = self.selected == Some(index);
                    if selected {
                        ui.painter().rect_filled(
                            row_rect.expand(3.0),
                            10.0,
                            ctx.theme.looks_transparent,
                        );
                    }
                    let card_fill = if selected || response.hovered() {
                        ctx.theme.ui_white
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect(
                        row_rect,
                        8.0,
                        card_fill,
                        Stroke::new(
                            if selected || response.hovered() {
                                2.0
                            } else {
                                1.0
                            },
                            if selected || response.hovered() {
                                ctx.theme.looks_secondary
                            } else {
                                ctx.theme.ui_black_transparent
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    if response.clicked() {
                        actions.push(SoundAction::Select(index));
                    }
                    if response.double_clicked() {
                        self.rename_index = Some(index);
                        self.rename_text = sound.name.clone();
                    }

                    let name_rect = Rect::from_min_size(
                        pos2(row_rect.left() + 8.0, row_rect.top() + 5.0),
                        vec2(row_rect.width() - 16.0, 20.0),
                    );
                    if self.rename_index == Some(index) {
                        let edit = ui.put(
                            name_rect,
                            egui::TextEdit::singleline(&mut self.rename_text)
                                .desired_width(name_rect.width()),
                        );
                        if edit.lost_focus() || ui.input(|input| input.key_pressed(Key::Enter)) {
                            actions.push(SoundAction::Rename(index));
                        }
                    } else {
                        text::paint(
                            ui.painter(),
                            name_rect.left_center(),
                            Align2::LEFT_CENTER,
                            &sound.name,
                            text::NORMAL,
                            selected,
                            ctx.theme.text_primary,
                        );
                    }
                    if ctx.document.project().timeline.music == Some(index) {
                        let badge = Rect::from_min_size(
                            pos2(row_rect.right() - 34.0, row_rect.top() + 4.0),
                            vec2(26.0, 17.0),
                        );
                        ui.painter()
                            .rect_filled(badge, 3.0, ctx.theme.sound_primary);
                        text::paint(
                            ui.painter(),
                            badge.center(),
                            Align2::CENTER_CENTER,
                            "Music",
                            text::SMALL,
                            true,
                            Color32::WHITE,
                        );
                    }

                    let info_rect = Rect::from_min_size(
                        pos2(row_rect.left() + 8.0, row_rect.top() + 27.0),
                        vec2(86.0, 20.0),
                    );
                    let wave_rect = Rect::from_min_max(
                        pos2(info_rect.right() + 6.0, row_rect.top() + 28.0),
                        pos2(row_rect.right() - 8.0, row_rect.bottom() - 5.0),
                    );
                    let ready = self.display_for(index, sound);
                    let duration = ready.as_ref().map_or_else(
                        || "--".to_owned(),
                        |ready| format_duration(ready.duration_seconds()),
                    );
                    text::paint(
                        ui.painter(),
                        info_rect.left_center(),
                        Align2::LEFT_CENTER,
                        &duration,
                        text::SMALL,
                        false,
                        ctx.theme.text_primary_transparent,
                    );
                    paint_small_waveform(
                        ui.painter(),
                        wave_rect,
                        ready.as_ref(),
                        ctx.theme.sound_primary,
                        ctx.theme.text_primary_transparent,
                    );
                    if let Some(message) = self.cache_message(index, sound) {
                        text::paint(
                            ui.painter(),
                            wave_rect.center(),
                            Align2::CENTER_CENTER,
                            &message,
                            text::SMALL,
                            false,
                            ctx.theme.text_primary_transparent,
                        );
                    }
                }
            });
        });

        let button_rect = Rect::from_center_size(
            pos2(rect.right() - 34.0, rect.bottom() - 34.0),
            vec2(46.0, 46.0),
        );
        let add = ui.interact(
            button_rect,
            egui::Id::unique("sound_add_button"),
            Sense::click(),
        );
        if add.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        ui.painter().circle_filled(
            button_rect.center(),
            23.0,
            if add.is_pointer_button_down_on() {
                ctx.theme.looks_secondary_dark
            } else {
                ctx.theme.looks_secondary
            },
        );
        self.icons.paint(
            ui,
            SoundIcon::AddSound,
            Rect::from_center_size(button_rect.center(), vec2(20.0, 20.0)),
            ctx.theme.looks_secondary,
            1.0,
        );
        if add.clicked() {
            actions.push(SoundAction::Add);
        }
    }

    fn paint_time_ruler(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        len: usize,
        sample_rate: u32,
        theme: &Theme,
    ) {
        painter.rect_filled(rect, 0.0, theme.ui_secondary);
        painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        if len == 0 {
            return;
        }
        let start_seconds = frame_seconds(self.view.start.floor() as usize, sample_rate);
        let visible_seconds =
            f64::from(rect.width()) * self.view.frames_per_pixel / f64::from(sample_rate.max(1));
        let end_seconds = start_seconds + visible_seconds;
        let step = nice_time_step(self.view.frames_per_pixel / f64::from(sample_rate.max(1)));
        let first = (start_seconds / step).floor().max(0.0) as i64;
        for tick in first.. {
            let seconds = tick as f64 * step;
            if seconds > end_seconds + step {
                break;
            }
            let frame = seconds * f64::from(sample_rate.max(1));
            let x = rect.left() + ((frame - self.view.start) / self.view.frames_per_pixel) as f32;
            if x < rect.left() - 1.0 || x > rect.right() + 1.0 {
                continue;
            }
            painter.line_segment(
                [pos2(x, rect.bottom() - 5.0), pos2(x, rect.bottom())],
                Stroke::new(1.0, theme.text_primary_transparent),
            );
            text::paint(
                painter,
                pos2(x + 3.0, rect.center().y),
                Align2::LEFT_CENTER,
                format!("{seconds:.3}")
                    .trim_end_matches('0')
                    .trim_end_matches('.'),
                text::SMALL,
                false,
                theme.text_primary_transparent,
            );
        }
    }

    fn paint_beat_ruler(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        sample_rate: u32,
        timeline: &Timeline,
        theme: &Theme,
    ) {
        painter.rect_filled(rect, 0.0, theme.ui_tertiary);
        painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        if timeline.bpm <= 0.0 || !timeline.bpm.is_finite() {
            return;
        }
        let start_seconds = self.view.start / f64::from(sample_rate.max(1));
        let visible_seconds =
            f64::from(rect.width()) * self.view.frames_per_pixel / f64::from(sample_rate.max(1));
        let start_beat = timeline.seconds_to_beat(start_seconds);
        let end_beat = timeline.seconds_to_beat(start_seconds + visible_seconds);
        let beats_per_pixel = (end_beat - start_beat).abs() / f64::from(rect.width().max(1.0));
        let step = nice_beat_step(beats_per_pixel);
        let first = (start_beat / step).ceil() as i64;
        for tick in first.. {
            let beat = tick as f64 * step;
            if beat > end_beat + step {
                break;
            }
            let seconds = timeline.beat_to_seconds(beat);
            let frame = seconds * f64::from(sample_rate.max(1));
            let x = rect.left() + ((frame - self.view.start) / self.view.frames_per_pixel) as f32;
            if x < rect.left() - 1.0 || x > rect.right() + 1.0 {
                continue;
            }
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.0, theme.sound_primary.gamma_multiply(0.65)),
            );
            text::paint(
                painter,
                pos2(x + 2.0, rect.center().y),
                Align2::LEFT_CENTER,
                &format!("{beat:.0}"),
                text::SMALL,
                false,
                theme.text_primary_transparent,
            );
        }
    }

    fn snap_frame(&self, frame: usize, sample_rate: u32, timeline: &Timeline, len: usize) -> usize {
        if !self.snap_beat || timeline.bpm <= 0.0 || !timeline.bpm.is_finite() {
            return frame.min(len);
        }
        let seconds = frame_seconds(frame, sample_rate);
        let beat = timeline.seconds_to_beat(seconds).round();
        seconds_frame(timeline.beat_to_seconds(beat), sample_rate, len)
    }

    fn frame_at_x(&self, rect: Rect, x: f32, len: usize) -> usize {
        let ratio = f64::from((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        (self.view.start + ratio * f64::from(rect.width()) * self.view.frames_per_pixel)
            .round()
            .clamp(0.0, len as f64) as usize
    }

    fn apply_drag_position(
        &mut self,
        rect: Rect,
        len: usize,
        sample_rate: u32,
        timeline: &Timeline,
        pos: egui::Pos2,
    ) {
        let Some(mode) = self.drag else {
            return;
        };
        let frame = self.snap_frame(
            self.frame_at_x(rect, pos.x, len),
            sample_rate,
            timeline,
            len,
        );
        match mode {
            DragMode::Select => {
                let anchor = self.drag_anchor;
                self.selection = Some((anchor.min(frame), anchor.max(frame)));
                self.cursor = frame;
            }
            DragMode::StartEdge => {
                if let Some((_, end)) = self.normalized_selection(len) {
                    self.selection = Some((frame.min(end), end));
                    self.cursor = frame.min(end);
                }
            }
            DragMode::EndEdge => {
                if let Some((start, _)) = self.normalized_selection(len) {
                    self.selection = Some((start, frame.max(start)));
                    self.cursor = frame.max(start);
                }
            }
        }
    }

    fn paint_waveform(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        ready: &DisplaySound,
        playhead: Option<f64>,
        theme: &Theme,
    ) {
        let wave_bg = blend_over(theme.assets_background, theme.sound_primary, 0.15);
        painter.rect(
            rect,
            5.0,
            wave_bg,
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        let len = ready.frame_count();
        if len == 0 {
            return;
        }
        if let Some((start, end)) = self.normalized_selection(len) {
            let x0 = rect.left()
                + ((start as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
            let x1 =
                rect.left() + ((end as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
            let selection = Rect::from_min_max(
                pos2(x0.max(rect.left()), rect.top()),
                pos2(x1.min(rect.right()), rect.bottom()),
            );
            if selection.width() > 0.0 {
                painter.rect_filled(
                    selection,
                    0.0,
                    Color32::from_rgba_unmultiplied(
                        theme.looks_secondary.r(),
                        theme.looks_secondary.g(),
                        theme.looks_secondary.b(),
                        128,
                    ),
                );
            }
        }

        let channels = ready.channel_count();
        let lane_h = rect.height() / channels as f32;
        let width = rect.width().floor().max(1.0) as usize;
        if self.view.frames_per_pixel <= 1.0
            && let Some(clip) = ready.clip()
        {
            let start = self.view.start.floor().max(0.0) as usize;
            let end = (self.view.start + f64::from(rect.width()) * self.view.frames_per_pixel)
                .ceil() as usize;
            for channel in 0..channels {
                let center = rect.top() + lane_h * (channel as f32 + 0.5);
                let half = lane_h * 0.42;
                if let Some(samples) = clip.channel(channel) {
                    let end = end.min(samples.len());
                    let mut points = Vec::new();
                    for (offset, sample) in samples
                        .get(start..end)
                        .unwrap_or_default()
                        .iter()
                        .enumerate()
                    {
                        let frame = start + offset;
                        let x = rect.left()
                            + ((frame as f64 - self.view.start) / self.view.frames_per_pixel)
                                as f32;
                        let sample = sample.clamp(-1.0, 1.0);
                        points.push(pos2(x, center - sample * half));
                    }
                    if points.len() >= 2 {
                        painter.add(egui::Shape::line(
                            points,
                            Stroke::new(1.0, theme.sound_tertiary),
                        ));
                    }
                }
            }
        } else {
            let start = self.view.start.floor().max(0.0) as usize;
            let end = (self.view.start + f64::from(rect.width()) * self.view.frames_per_pixel)
                .ceil() as usize;
            if let Some(window) = ready.waveform_window(start, end, width) {
                for (channel, peaks) in window.channels.iter().enumerate().take(channels) {
                    let center = rect.top() + lane_h * (channel as f32 + 0.5);
                    let half = lane_h * 0.42;
                    painter.line_segment(
                        [pos2(rect.left(), center), pos2(rect.right(), center)],
                        Stroke::new(1.0, theme.ui_black_transparent),
                    );
                    for (column, peak) in peaks.iter().enumerate() {
                        let x = rect.left() + column as f32 + 0.5;
                        let min = peak.min.clamp(-1.0, 1.0);
                        let max = peak.max.clamp(-1.0, 1.0);
                        let top = center - max * half;
                        let bottom = (center - min * half).max(top + 0.7);
                        painter.line_segment(
                            [pos2(x, top), pos2(x, bottom)],
                            Stroke::new(1.0, theme.sound_tertiary),
                        );
                    }
                }
            }
        }
        for channel in 1..channels {
            let y = rect.top() + lane_h * channel as f32;
            painter.line_segment(
                [pos2(rect.left(), y), pos2(rect.right(), y)],
                Stroke::new(1.0, theme.ui_black_transparent),
            );
        }

        let cursor_x = rect.left()
            + ((self.cursor as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
        if cursor_x >= rect.left() && cursor_x <= rect.right() {
            painter.line_segment(
                [pos2(cursor_x, rect.top()), pos2(cursor_x, rect.bottom())],
                Stroke::new(1.0, theme.text_primary),
            );
        }
        if let Some(seconds) = playhead {
            let frame = seconds * f64::from(ready.sample_rate().max(1));
            let x = rect.left() + ((frame - self.view.start) / self.view.frames_per_pixel) as f32;
            if x >= rect.left() && x <= rect.right() {
                painter.line_segment(
                    [pos2(x, rect.top()), pos2(x, rect.bottom())],
                    Stroke::new(1.5, theme.error_primary),
                );
            }
        }
    }

    fn waveform_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        ready: &DisplaySound,
        timeline: &Timeline,
        theme: &Theme,
    ) {
        let len = ready.frame_count();
        let rate = ready.sample_rate();
        if len > 0 && self.view.sound.is_none() {
            self.view.fit(len, rect.width());
        }
        self.view.clamp(len.max(1), rect.width());

        if ui.rect_contains_pointer(rect) {
            let (zoom_delta, wheel, modifiers, pointer) = ui.input(|input| {
                (
                    input.zoom_delta(),
                    input.smooth_scroll_delta,
                    input.modifiers,
                    input.pointer.hover_pos(),
                )
            });
            let mut zoom = zoom_delta as f64;
            if !modifiers.shift && wheel.y != 0.0 {
                zoom *= 1.001_f64.powf(f64::from(wheel.y));
            }
            if zoom != 1.0 {
                let x = pointer.map_or(rect.center().x, |pos| pos.x);
                let ratio = f64::from((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                let anchor =
                    self.view.start + ratio * f64::from(rect.width()) * self.view.frames_per_pixel;
                self.view.frames_per_pixel /= zoom;
                self.view.clamp(len.max(1), rect.width());
                let visible = f64::from(rect.width()) * self.view.frames_per_pixel;
                self.view.start = anchor - ratio * visible;
                self.view.clamp(len.max(1), rect.width());
            }
            let horizontal = if modifiers.shift {
                wheel.x + wheel.y
            } else {
                wheel.x
            };
            if horizontal != 0.0 {
                self.view.start += f64::from(horizontal) * self.view.frames_per_pixel;
                self.view.clamp(len.max(1), rect.width());
            }
            if zoom != 1.0 || horizontal != 0.0 {
                ui.input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }

        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let pointer_frame = |pos: egui::Pos2, panel: &SoundPanel| {
            let frame = panel.frame_at_x(rect, pos.x, len);
            panel.snap_frame(frame, rate, timeline, len)
        };
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let frame = pointer_frame(pos, self);
            self.cursor = frame;
            self.selection = None;
        }
        if response.drag_started()
            && let Some(pos) = ui.input(|input| input.pointer.press_origin())
        {
            let frame = pointer_frame(pos, self);
            let mut mode = DragMode::Select;
            if let Some((start, end)) = self.normalized_selection(len) {
                let start_x = rect.left()
                    + ((start as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
                let end_x = rect.left()
                    + ((end as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
                if (pos.x - start_x).abs() <= 6.0 {
                    mode = DragMode::StartEdge;
                } else if (pos.x - end_x).abs() <= 6.0 {
                    mode = DragMode::EndEdge;
                }
            }
            self.drag = Some(mode);
            self.drag_anchor = frame;
            if mode == DragMode::Select {
                self.selection = Some((frame, frame));
                self.cursor = frame;
            }
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.apply_drag_position(rect, len, rate, timeline, pos);
        }
        if response.drag_stopped() {
            let pos = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|input| input.pointer.latest_pos()));
            if let Some(pos) = pos {
                self.apply_drag_position(rect, len, rate, timeline, pos);
            }
            if let Some((start, end)) = self.selection
                && start == end
            {
                self.selection = None;
            }
            self.drag = None;
        }
        if let Some((start, end)) = self.normalized_selection(len) {
            let start_x = rect.left()
                + ((start as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
            let end_x =
                rect.left() + ((end as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
            if let Some(pos) = ui.input(|input| input.pointer.hover_pos())
                && ((pos.x - start_x).abs() <= 6.0 || (pos.x - end_x).abs() <= 6.0)
            {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            let _ = PointerButton::Primary;
        }

        let playhead = self.preview.position();
        self.paint_waveform(ui.painter(), rect, ready, playhead, theme);
    }

    fn editor_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        ctx: &mut PanelContext,
        actions: &mut Vec<SoundAction>,
    ) {
        ui.painter()
            .rect_filled(rect, 0.0, ctx.theme.assets_background);
        let Some(index) = self.selected else {
            text::paint(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                "Choose a sound from the list",
                text::NORMAL,
                false,
                ctx.theme.text_primary_transparent,
            );
            return;
        };
        let Some((name, file)) = ctx
            .document
            .project()
            .sounds
            .get(index)
            .map(|sound| (sound.name.clone(), sound.file.clone()))
        else {
            text::paint(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                "No sounds",
                text::NORMAL,
                false,
                ctx.theme.text_primary_transparent,
            );
            return;
        };
        let view_key = (index, ctx.document_generation, file.clone());
        if self.view.sound.as_ref() != Some(&view_key) {
            self.view.sound = Some(view_key);
            self.cursor = 0;
            self.selection = None;
            self.view.frames_per_pixel = 128.0;
            self.view.start = 0.0;
        }

        let Some(sound) = ctx.document.project().sounds.get(index) else {
            return;
        };
        let ready = self.display_for(index, sound);
        let current_ready = self.current_ready_for(index, sound);
        let message = self.cache_message(index, sound);
        let has_selection = current_ready.as_ref().is_some_and(|ready| {
            self.normalized_selection(ready.clip.frame_count())
                .is_some()
        });
        if let Some(ready) = &ready
            && self.view.frames_per_pixel == 128.0
            && self.view.start == 0.0
        {
            let wave_width = (rect.width() - 12.0).max(1.0);
            self.view.fit(ready.frame_count(), wave_width);
        }

        let name_width = (rect.width() * 0.32).clamp(80.0, 140.0);
        let toolbar_widths = [
            text::width(ui.ctx(), "Sound", text::NORMAL, false),
            name_width + 8.0,
            62.0 + 16.0,
            icon_button_width(ui.ctx(), "Copy")
                + icon_button_width(ui.ctx(), "Paste")
                + icon_button_width(ui.ctx(), "Copy to New"),
            16.0 + icon_button_width(ui.ctx(), "Delete"),
            themed_button_width(ui.ctx(), "More"),
        ];
        let toolbar_rows = wrapped_rows(rect.width(), 12.0, &toolbar_widths, 6.0);
        let toolbar_h = 7.0 + toolbar_rows as f32 * 44.0 + (toolbar_rows - 1) as f32 * 6.0 + 7.0;
        let toolbar =
            Rect::from_min_size(rect.min, vec2(rect.width(), toolbar_h.min(rect.height())));
        ui.painter()
            .rect_filled(toolbar, 0.0, ctx.theme.assets_background);
        ui.scope_builder(UiBuilder::new().max_rect(toolbar), |ui| {
            ui.add_space(7.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(12.0);
                self.themed_label(ui, ctx.theme, "Sound");
                let (name_rect, name_response) =
                    ui.allocate_exact_size(vec2(name_width, 32.0), Sense::click());
                ui.painter().rect(
                    name_rect,
                    4.0,
                    ctx.theme.input_background,
                    Stroke::new(1.0, ctx.theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                if self.rename_index == Some(index) {
                    let edit = ui.put(
                        name_rect.shrink2(vec2(5.0, 2.0)),
                        egui::TextEdit::singleline(&mut self.rename_text)
                            .desired_width(name_rect.width() - 10.0)
                            .frame(egui::Frame::NONE),
                    );
                    if edit.lost_focus() || ui.input(|input| input.key_pressed(Key::Enter)) {
                        actions.push(SoundAction::Rename(index));
                    }
                } else {
                    text::paint(
                        &ui.painter()
                            .with_clip_rect(name_rect.shrink2(vec2(6.0, 0.0))),
                        pos2(name_rect.left() + 6.0, name_rect.center().y),
                        Align2::LEFT_CENTER,
                        &name,
                        text::NORMAL,
                        false,
                        ctx.theme.text_primary,
                    );
                    if name_response.double_clicked() {
                        self.rename_index = Some(index);
                        self.rename_text = name.clone();
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if self.small_icon_button(
                        ui,
                        ctx.theme,
                        SoundIcon::Undo,
                        "Undo",
                        ctx.document.can_undo(),
                    ) {
                        ctx.document.undo();
                    }
                    if self.small_icon_button(
                        ui,
                        ctx.theme,
                        SoundIcon::Redo,
                        "Redo",
                        ctx.document.can_redo(),
                    ) {
                        ctx.document.redo();
                    }
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (icon, label, action, enabled) in [
                        (
                            SoundIcon::Copy,
                            "Copy",
                            SoundAction::Copy,
                            current_ready.is_some(),
                        ),
                        (
                            SoundIcon::Paste,
                            "Paste",
                            SoundAction::Paste,
                            current_ready.is_some() && self.clipboard.is_some(),
                        ),
                        (
                            SoundIcon::CopyToNew,
                            "Copy to New",
                            SoundAction::CopyToNew,
                            current_ready.is_some(),
                        ),
                    ] {
                        if self.icon_button(ui, ctx.theme, icon, label, enabled) {
                            actions.push(action);
                        }
                    }
                });
                ui.add_space(16.0);
                if self.icon_button(ui, ctx.theme, SoundIcon::Delete, "Delete", has_selection) {
                    actions.push(SoundAction::DeleteRange);
                }
                let (more_clicked, more_rect) = self.themed_button(ui, ctx.theme, "More", true);
                if more_clicked {
                    self.more_open = !self.more_open;
                }
                if self.more_open {
                    let mut close_more = false;
                    let area = egui::Area::new(egui::Id::unique("sound-more-menu"))
                        .fixed_pos(pos2(more_rect.left(), more_rect.bottom() + 4.0))
                        .constrain(true)
                        .order(egui::Order::Foreground)
                        .show(ui.ctx(), |ui| {
                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                ui.set_min_width(190.0);
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        self.themed_label(ui, ctx.theme, "Silence length");
                                        ui.add(
                                            egui::DragValue::new(&mut self.insert_silence_seconds)
                                                .speed(0.05)
                                                .range(0.0..=600.0)
                                                .suffix("s"),
                                        );
                                        if self.themed_button(ui, ctx.theme, "Insert", true).0 {
                                            actions.push(SoundAction::InsertSilence);
                                            close_more = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        self.themed_label(ui, ctx.theme, "Volume");
                                        ui.add(
                                            egui::DragValue::new(&mut self.gain_db)
                                                .speed(0.1)
                                                .range(-120.0..=60.0)
                                                .suffix("dB"),
                                        );
                                        if self.themed_button(ui, ctx.theme, "Apply", true).0 {
                                            actions.push(SoundAction::Gain);
                                            close_more = true;
                                        }
                                    });
                                    for (label, act) in [
                                        ("Trim", SoundAction::Trim),
                                        ("Cut", SoundAction::Cut),
                                        ("Mute", SoundAction::Silence),
                                        ("Normalize", SoundAction::Normalize),
                                        ("Swap channels", SoundAction::SwapChannels),
                                    ] {
                                        ui.horizontal(|ui| {
                                            if self.themed_button(ui, ctx.theme, label, true).0 {
                                                actions.push(act);
                                                close_more = true;
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        self.themed_label(ui, ctx.theme, "Left");
                                        ui.add(
                                            egui::DragValue::new(&mut self.left_gain_db)
                                                .speed(0.1)
                                                .range(-120.0..=60.0)
                                                .suffix("dB"),
                                        );
                                        self.themed_label(ui, ctx.theme, "Right");
                                        ui.add(
                                            egui::DragValue::new(&mut self.right_gain_db)
                                                .speed(0.1)
                                                .range(-120.0..=60.0)
                                                .suffix("dB"),
                                        );
                                        if self
                                            .themed_button(
                                                ui,
                                                ctx.theme,
                                                "Apply channel volume",
                                                true,
                                            )
                                            .0
                                        {
                                            actions.push(SoundAction::ChannelGain);
                                            close_more = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        self.themed_label(ui, ctx.theme, "Speed");
                                        ui.add(
                                            egui::DragValue::new(&mut self.speed_factor)
                                                .speed(0.01)
                                                .range(0.05..=20.0)
                                                .suffix("\u{00d7}"),
                                        );
                                        if self.themed_button(ui, ctx.theme, "Apply", true).0 {
                                            actions.push(SoundAction::Speed);
                                            close_more = true;
                                        }
                                    });
                                });
                            });
                        });
                    let outside_click = ui.input(|input| {
                        input.pointer.primary_pressed()
                            && input.pointer.hover_pos().is_some_and(|pos| {
                                !area.response.rect.contains(pos) && !more_rect.contains(pos)
                            })
                    });
                    if close_more || outside_click {
                        self.more_open = false;
                    }
                }
            });
        });

        let (info_left, info_right) = if let Some(message) = message.clone() {
            (message, String::new())
        } else {
            ready
                .as_ref()
                .map_or((String::new(), String::new()), |ready| {
                    let len = ready.frame_count();
                    let duration = ready.duration_seconds();
                    let (trim_start, trim_end) =
                        self.normalized_selection(len)
                            .map_or((None, None), |(start, end)| {
                                (
                                    Some(start as f64 / len.max(1) as f64),
                                    Some(end as f64 / len.max(1) as f64),
                                )
                            });
                    let left = format_duration_reference(
                        self.preview.position(),
                        trim_start,
                        trim_end,
                        duration,
                    );
                    let channels = if ready.channel_count() == 2 {
                        "Stereo"
                    } else {
                        "Mono"
                    };
                    let right = ctx.document.assets().get(&file).map_or_else(
                        || channels.to_owned(),
                        |bytes| format!("{} ({})", channels, format_sound_size(bytes.len())),
                    );
                    (left, right)
                })
        };

        let mut top = toolbar.bottom();
        let time_ruler = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), RULER_H));
        if let Some(ready) = &ready {
            self.paint_time_ruler(
                &ui.painter().with_clip_rect(time_ruler),
                time_ruler,
                ready.frame_count(),
                ready.sample_rate(),
                ctx.theme,
            );
        } else {
            ui.painter()
                .rect_filled(time_ruler, 0.0, ctx.theme.ui_secondary);
        }
        top = time_ruler.bottom();
        if self.show_beat_ruler {
            let beat_ruler =
                Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), BEAT_RULER_H));
            if let Some(ready) = &ready {
                self.paint_beat_ruler(
                    &ui.painter().with_clip_rect(beat_ruler),
                    beat_ruler,
                    ready.sample_rate(),
                    &ctx.document.project().timeline,
                    ctx.theme,
                );
            } else {
                ui.painter()
                    .rect_filled(beat_ruler, 0.0, ctx.theme.ui_tertiary);
            }
            top = beat_ruler.bottom();
        }
        let control_widths: Vec<f32> = std::iter::once(52.0 + 8.0)
            .chain(
                [
                    "Faster", "Slower", "Louder", "Softer", "Mute", "Fade in", "Fade out",
                    "Reverse",
                ]
                .iter()
                .map(|label| icon_button_width(ui.ctx(), label)),
            )
            .chain(std::iter::once(
                4.0 + themed_checkbox_width(ui.ctx(), "Loop"),
            ))
            .collect();
        let control_rows = wrapped_rows(rect.width(), 10.0, &control_widths, 6.0);
        let control_h = 6.0 + control_rows as f32 * 52.0 + (control_rows - 1) as f32 * 6.0 + 6.0;
        let numeric_has_selection = ready
            .as_ref()
            .is_some_and(|ready| self.normalized_selection(ready.frame_count()).is_some());
        let numeric_widths: Vec<f32> = if ready.is_none() {
            vec![themed_button_width(ui.ctx(), "All")]
        } else if numeric_has_selection {
            vec![
                text::width(ui.ctx(), "Start", text::NORMAL, false),
                72.0,
                text::width(ui.ctx(), "End", text::NORMAL, false),
                72.0,
                text::width(ui.ctx(), "Length", text::NORMAL, false),
                72.0,
                themed_button_width(ui.ctx(), "All"),
                themed_button_width(ui.ctx(), "Fit selection"),
                themed_checkbox_width(ui.ctx(), "Snap to beats"),
                themed_checkbox_width(ui.ctx(), "Beat ruler"),
            ]
        } else {
            vec![
                text::width(ui.ctx(), "No selection", text::NORMAL, false),
                themed_button_width(ui.ctx(), "All"),
                themed_button_width(ui.ctx(), "Fit selection"),
                themed_checkbox_width(ui.ctx(), "Snap to beats"),
                themed_checkbox_width(ui.ctx(), "Beat ruler"),
            ]
        };
        // 範囲を選ぶ前から同じ行数を取り、上のボタンの位置を変えない。
        let numeric_height_widths: Vec<f32> = if ready.is_some() {
            vec![
                text::width(ui.ctx(), "Start", text::NORMAL, false),
                72.0,
                text::width(ui.ctx(), "End", text::NORMAL, false),
                72.0,
                text::width(ui.ctx(), "Length", text::NORMAL, false),
                72.0,
                themed_button_width(ui.ctx(), "All"),
                themed_button_width(ui.ctx(), "Fit selection"),
                themed_checkbox_width(ui.ctx(), "Snap to beats"),
                themed_checkbox_width(ui.ctx(), "Beat ruler"),
            ]
        } else {
            numeric_widths.clone()
        };
        let numeric_rows = wrapped_rows(rect.width(), 8.0, &numeric_height_widths, 6.0);
        let numeric_h = 4.0 + numeric_rows as f32 * 26.0 + (numeric_rows - 1) as f32 * 6.0 + 4.0;
        let bottom_reserved = control_h + numeric_h + INFO_H + 18.0;
        let controls_top = (rect.bottom() - bottom_reserved).max(top + 48.0);
        let controls_rect = Rect::from_min_max(
            pos2(rect.left(), controls_top),
            pos2(rect.right(), controls_top + control_h),
        );
        ui.painter()
            .rect_filled(controls_rect, 0.0, ctx.theme.assets_background);
        ui.painter().hline(
            controls_rect.left()..=controls_rect.right(),
            controls_rect.top(),
            Stroke::new(1.0, ctx.theme.ui_black_transparent),
        );
        ui.scope_builder(UiBuilder::new().max_rect(controls_rect), |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                let playing = self.preview.playing();
                if self.play_button(ui, ctx.theme, playing, current_ready.is_some()) {
                    actions.push(if playing {
                        SoundAction::StopPreview
                    } else if has_selection {
                        SoundAction::PlaySelection
                    } else {
                        SoundAction::PlayCursor
                    });
                }
                ui.add_space(8.0);
                let has_ready = current_ready.is_some();
                for (icon, label, action) in [
                    (SoundIcon::Faster, "Faster", SoundAction::Faster),
                    (SoundIcon::Slower, "Slower", SoundAction::Slower),
                    (SoundIcon::Louder, "Louder", SoundAction::Louder),
                    (SoundIcon::Softer, "Softer", SoundAction::Softer),
                    (SoundIcon::Mute, "Mute", SoundAction::Silence),
                    (SoundIcon::FadeIn, "Fade in", SoundAction::FadeIn),
                    (SoundIcon::FadeOut, "Fade out", SoundAction::FadeOut),
                    (SoundIcon::Reverse, "Reverse", SoundAction::Reverse),
                ] {
                    if self.icon_button(ui, ctx.theme, icon, label, has_ready) {
                        actions.push(action);
                    }
                }
                ui.add_space(4.0);
                Self::themed_checkbox(ui, ctx.theme, &mut self.loop_preview, "Loop");
            });
        });

        let numeric_rect = Rect::from_min_max(
            pos2(rect.left(), controls_rect.bottom()),
            pos2(rect.right(), controls_rect.bottom() + numeric_h),
        );
        ui.painter()
            .rect_filled(numeric_rect, 0.0, ctx.theme.ui_secondary);
        ui.scope_builder(UiBuilder::new().max_rect(numeric_rect), |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(8.0);
                if let Some(ready) = &ready {
                    let len = ready.frame_count();
                    let rate = ready.sample_rate();
                    let duration = ready.duration_seconds();
                    if let Some((start, end)) = self.normalized_selection(len) {
                        let mut start_seconds = frame_seconds(start, rate);
                        let mut end_seconds = frame_seconds(end, rate);
                        let mut length_seconds = frame_seconds(end - start, rate);
                        self.themed_label(ui, ctx.theme, "Start");
                        let start_changed = ui
                            .add(
                                egui::DragValue::new(&mut start_seconds)
                                    .speed(0.01)
                                    .range(0.0..=duration)
                                    .suffix("s"),
                            )
                            .changed();
                        self.themed_label(ui, ctx.theme, "End");
                        let end_changed = ui
                            .add(
                                egui::DragValue::new(&mut end_seconds)
                                    .speed(0.01)
                                    .range(0.0..=duration)
                                    .suffix("s"),
                            )
                            .changed();
                        self.themed_label(ui, ctx.theme, "Length");
                        let length_changed = ui
                            .add(
                                egui::DragValue::new(&mut length_seconds)
                                    .speed(0.01)
                                    .range(0.0..=duration)
                                    .suffix("s"),
                            )
                            .changed();
                        if start_changed || end_changed || length_changed {
                            let mut next_start = seconds_frame(start_seconds, rate, len);
                            let mut next_end = if length_changed {
                                seconds_frame(start_seconds + length_seconds, rate, len)
                            } else {
                                seconds_frame(end_seconds, rate, len)
                            };
                            next_start = self.snap_frame(
                                next_start,
                                rate,
                                &ctx.document.project().timeline,
                                len,
                            );
                            next_end = self.snap_frame(
                                next_end,
                                rate,
                                &ctx.document.project().timeline,
                                len,
                            );
                            if next_end < next_start {
                                std::mem::swap(&mut next_start, &mut next_end);
                            }
                            self.selection = Some((next_start, next_end));
                            self.cursor = next_start;
                        }
                    } else {
                        self.themed_label(ui, ctx.theme, "No selection");
                    }
                    if self.themed_button(ui, ctx.theme, "All", true).0 {
                        self.view.fit(len, rect.width() - 12.0);
                    }
                    if self
                        .themed_button(ui, ctx.theme, "Fit selection", has_selection)
                        .0
                        && let Some((start, end)) = self.normalized_selection(len)
                    {
                        let width = (rect.width() - 12.0).max(1.0);
                        let span = (end - start).max(1) as f64;
                        self.view.frames_per_pixel =
                            (span / f64::from(width)).max(MIN_FRAMES_PER_PIXEL);
                        let visible = f64::from(width) * self.view.frames_per_pixel;
                        self.view.start = start as f64 - (visible - span) / 2.0;
                        self.view.clamp(len, width);
                    }
                    Self::themed_checkbox(ui, ctx.theme, &mut self.snap_beat, "Snap to beats");
                    Self::themed_checkbox(ui, ctx.theme, &mut self.show_beat_ruler, "Beat ruler");
                }
            });
        });

        let info_rect = Rect::from_min_size(
            pos2(rect.left(), numeric_rect.bottom()),
            vec2(rect.width(), INFO_H),
        );
        ui.painter()
            .rect_filled(info_rect, 0.0, ctx.theme.assets_background);
        let info_clip = ui
            .painter()
            .with_clip_rect(info_rect.shrink2(vec2(10.0, 0.0)));
        if !info_left.is_empty() {
            text::paint(
                &info_clip,
                pos2(info_rect.left() + 10.0, info_rect.center().y),
                Align2::LEFT_CENTER,
                &info_left,
                text::SMALL,
                false,
                ctx.theme.text_primary_transparent,
            );
        }
        if !info_right.is_empty() {
            text::paint(
                &info_clip,
                pos2(info_rect.right() - 10.0, info_rect.center().y),
                Align2::RIGHT_CENTER,
                &info_right,
                text::SMALL,
                false,
                ctx.theme.text_primary_transparent,
            );
        }

        let wave_rect = Rect::from_min_max(
            pos2(rect.left() + 6.0, top + 4.0),
            pos2(rect.right() - 6.0, controls_top - 4.0),
        );
        if wave_rect.height() > 8.0 {
            if let Some(ready) = &ready {
                self.waveform_ui(
                    ui,
                    wave_rect,
                    ready,
                    &ctx.document.project().timeline,
                    ctx.theme,
                );
            } else {
                ui.painter().rect_filled(
                    wave_rect,
                    0.0,
                    ctx.theme.sound_tertiary.gamma_multiply(0.25),
                );
                text::paint(
                    ui.painter(),
                    wave_rect.center(),
                    Align2::CENTER_CENTER,
                    message.as_deref().unwrap_or("Loading sound"),
                    text::NORMAL,
                    false,
                    ctx.theme.text_primary_transparent,
                );
            }
        }
    }

    pub fn stop_preview(&mut self) {
        self.preview.stop();
    }

    fn delete_confirm_ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let Some(index) = self.pending_delete else {
            return;
        };
        let Some((name, used)) = ctx.document.project().sounds.get(index).map(|sound| {
            (
                sound.name.clone(),
                ctx.document.project().timeline.music == Some(index),
            )
        }) else {
            self.pending_delete = None;
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut confirm = false;
        egui::Window::new("Delete Sound")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                if used {
                    ui.label(
                        "This sound is used as the project music. Deleting it will unset the music.",
                    );
                }
                self.themed_label(ui, ctx.theme, &format!("Delete {name}?"));
                ui.horizontal(|ui| {
                    if self.themed_button(ui, ctx.theme, "Cancel", true).0 {
                        cancel = true;
                    }
                    if self.themed_button(ui, ctx.theme, "Delete", true).0 {
                        confirm = true;
                    }
                });
            });
        if confirm {
            self.delete_sound(ctx.document, index);
        } else if cancel || !open {
            self.pending_delete = None;
        }
    }
}

impl Panel for SoundPanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let egui_ctx = ui.ctx().clone();
        self.ensure_cache(ctx, &egui_ctx);
        self.receive_drops(ctx.sound_drops, &egui_ctx);
        self.receive_assets(ctx.document, &egui_ctx);
        self.preview.set_volume(ctx.output_volume, ctx.output_muted);
        if ctx.transport.is_playing() && self.preview.playing() {
            self.preview.stop();
        }
        self.validate_preview_sound(ctx.document.project());

        let sound_count = ctx.document.project().sounds.len();
        if sound_count == 0 {
            self.selected = None;
        } else {
            match self.selected {
                Some(index) if index < sound_count => {}
                _ => self.selected = Some(0),
            }
        }

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, ctx.theme.ui_secondary);
        let list_width = LIST_WIDTH.min((rect.width() * 0.45).max(150.0));
        let list_rect = Rect::from_min_size(rect.min, vec2(list_width, rect.height()));
        let editor_rect = Rect::from_min_max(pos2(rect.left() + list_width, rect.top()), rect.max);

        let mut actions = consume_sound_keys(&egui_ctx);
        self.list_ui(ui, list_rect, ctx, &mut actions);
        self.editor_ui(ui, editor_rect, ctx, &mut actions);
        for action in actions {
            self.apply_action(ctx, action, &egui_ctx);
        }
        self.delete_confirm_ui(ui, ctx);

        let strip = Rect::from_min_max(
            pos2(editor_rect.left(), editor_rect.bottom() - 18.0),
            editor_rect.max,
        );
        let status = self.status.clone().or_else(|| {
            self.selected.and_then(|index| {
                ctx.document
                    .project()
                    .sounds
                    .get(index)
                    .and_then(|sound| self.cache_message(index, sound))
            })
        });
        // 状態が無いときは帯自体を描かない（横スクロールバーに見える）。
        if let Some(status) = status {
            ui.painter().rect_filled(strip, 0.0, ctx.theme.ui_tertiary);
            text::paint(
                ui.painter(),
                pos2(strip.left() + 8.0, strip.center().y),
                Align2::LEFT_CENTER,
                &status,
                text::SMALL,
                false,
                ctx.theme.text_primary_transparent,
            );
        }
        if self.preview.playing() {
            egui_ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_plan_uses_the_longest_finished_prefix() {
        let clip = AudioClip::new(48_000, vec![vec![0.0; 8]]).unwrap();
        let peaks = WaveformPeaks::from_clip(&clip);
        let source = ReadySound {
            clip: Arc::new(clip.clone()),
            peaks: Arc::new(peaks),
        };
        let first = EditList {
            ops: vec![EditOp::Reverse { start: 0, end: 8 }],
        };
        let mut target = first.clone();
        target.ops.push(EditOp::FadeIn { start: 0, end: 8 });
        let snapshot = RenderSnapshot {
            edits: first.clone(),
            ready: source.clone(),
        };
        let plan = render_plan(&source, &[snapshot], &target);
        assert_eq!(plan.base_edits, first);
        assert_eq!(plan.ops.ops, vec![EditOp::FadeIn { start: 0, end: 8 }]);
    }

    #[test]
    fn seconds_frames_and_beats_convert_back() {
        let timeline = Timeline {
            bpm: 172.0,
            offset: 1.5,
            end: 32.0,
            music: None,
            sync: Vec::new(),
            sections: Vec::new(),
            lyrics: Vec::new(),
        };
        let seconds = timeline.beat_to_seconds(8.25);
        assert!((timeline.seconds_to_beat(seconds) - 8.25).abs() < 1e-9);
        let frame = seconds_frame(seconds, 48_000, usize::MAX / 2);
        assert!((frame_seconds(frame, 48_000) - seconds).abs() < 1.0 / 48_000.0);
    }
}
