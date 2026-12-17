//! 「音」タブ。原本を残したまま編集記録だけを文書へ積み、表示と試し聞きには適用結果を使う。

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use ez_audio::{AudioClip, EditList, EditOp, WaveformPeaks, WaveformWindow};
#[cfg(target_arch = "wasm32")]
use ez_audio::{RenderJob, WaveformPeaksBuilder, WaveformPyramidBuilder, WaveformRangeUpdate};
use ez_core::{Project, Sound, Timeline};
use rw_gui::target_pane::{
    action_menu::{self, ActionMenuClick, TooltipPlace},
    selector_item::{self, ItemOptions},
};
#[cfg(not(target_arch = "wasm32"))]
use rw_native_audio::AudioBackend;
use rw_theme::{
    Mode, TextInput, Theme,
    text::{self, Overflow, TextStyle},
};

use crate::{
    archive::Assets,
    document::{Document, Edit},
    panels::{Panel, PanelContext},
    sound_icons::{SoundIcon, SoundIcons},
};

const MIN_FRAMES_PER_PIXEL: f64 = 0.02;
const SPACE: f32 = 8.0;
const EDITOR_PADDING: f32 = 2.0 * SPACE;
const ROW_GAP: f32 = 2.0 * SPACE;
const LABEL_MARGIN: f32 = 8.0;
const INPUT_HEIGHT: f32 = 32.0;
const BUTTON_GROUP_MARGIN: f32 = 16.0;
const BUTTON_RADIUS: u8 = 4;
const WAVEFORM_MARGIN_Y: f32 = 20.0;
const WAVEFORM_RADIUS: u8 = 5;
const WAVEFORM_BG_TINT: Color32 = Color32::from_rgb(207, 99, 207);
const WAVEFORM_BG_OPACITY: f32 = 0.15;
const WAVEFORM_FILL: Color32 = Color32::from_rgb(0xDE, 0x91, 0xDE);
const WAVEFORM_STROKE: Color32 = Color32::from_rgb(0xBD, 0x42, 0xBD);
const PLAY_BUTTON_SIZE: f32 = 48.0;
const PLAY_BUTTON_PADDING: f32 = 12.0;
const PLAY_ICON_HEIGHT: f32 = PLAY_BUTTON_SIZE - 2.0 * PLAY_BUTTON_PADDING;
const PLAY_ICON_WIDTH: f32 = PLAY_ICON_HEIGHT * 49.0 / 52.0;
const TOOL_ICON_SIZE: f32 = 24.0;
const EFFECT_ICON_SIZE: f32 = 20.0;
const ICON_BUTTON_PAD_Y: f32 = 4.0;
const ICON_BUTTON_LABEL_GAP: f32 = 2.0;
const ICON_BUTTON_RADIUS: f32 = 8.0;
const ICON_BUTTON_DISABLED_OPACITY: f32 = 0.5;
const UNDO_DISABLED_OPACITY: f32 = 0.25;
const ROW_HEIGHT_MIN: f32 = 2.0 * ICON_BUTTON_PAD_Y + TOOL_ICON_SIZE + ICON_BUTTON_LABEL_GAP;
const EFFECT_HEIGHT_MIN: f32 = 2.0 * ICON_BUTTON_PAD_Y + EFFECT_ICON_SIZE + ICON_BUTTON_LABEL_GAP;
const NAME_INPUT_WIDTH: f32 = 139.0;
const UNDO_FIRST_WIDTH: f32 = 32.1875;
const UNDO_SECOND_WIDTH: f32 = 33.1875;
const TOOL_BUTTON_WIDTH: f32 = 64.0;
const EFFECT_WIDTH: f32 = 60.0;
const PLAY_OUTER_WIDTH: f32 = PLAY_BUTTON_SIZE + 2.0 * SPACE + 1.0;
const INFO_ROW_HEIGHT: f32 = 15.0;
const FONT_TINY: TextStyle = TextStyle::gui(10.0);
const FONT_BODY: TextStyle = TextStyle::gui(13.6);
const SELECTION_ALPHA: u8 = 128;
const HANDLE_SIZE: f32 = 30.0;
const LEFT_HANDLE_OFFSET_X: f32 = -25.5;
const RIGHT_HANDLE_OFFSET_X: f32 = -4.5;
const TOP_HANDLE_OFFSET_Y: f32 = -26.0;
const BOTTOM_HANDLE_OFFSET_Y: f32 = -4.0;
const TILE_SIZE: f32 = 80.0;
const NARROW_TILE_WIDTH: f32 = 64.0;
const TILE_MARGIN_Y: f32 = 8.0;
const TILE_STRIDE: f32 = TILE_SIZE + TILE_MARGIN_Y * 2.0;
const MAIN_BUTTON: f32 = 44.0;
const NEW_BUTTONS_PADDING: f32 = 12.0;
const MENU_FONT: TextStyle = TextStyle::gui(13.6);
const MENU_MIN_WIDTH: f32 = 130.0;
const MENU_ITEM_PAD_X: f32 = 12.0;
const MENU_ITEM_PAD_Y: f32 = 8.0;
const MENU_PADDING: f32 = 5.0;
const ADVANCED_MENU_WIDTH: f32 = 484.0;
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

fn blend_over_floor(background: Color32, foreground: Color32, opacity: f32) -> Color32 {
    let blend = |a, b| (f32::from(a) * (1.0 - opacity) + f32::from(b) * opacity).floor() as u8;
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
    ClearSelection,
    Rename(usize, String),
    ToggleMusic(usize),
    PlaySelection,
    PlayCursor,
    PlayToggle,
    StopPreview,
    Undo,
    Redo,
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
    wave_width: f32,
    snap_beat: bool,
    show_beat_ruler: bool,
    loop_preview: bool,
    advanced_menu: Option<Pos2>,
    advanced_menu_pass: u64,
    list_menu: Option<(usize, Pos2)>,
    list_menu_pass: u64,
    clipboard: Option<Clipboard>,
    name_buffer: String,
    name_input_active: bool,
    name_input_id: Id,
    pending_delete: Option<usize>,
    insert_silence_seconds: f64,
    gain_db: f64,
    left_gain_db: f64,
    right_gain_db: f64,
    speed_factor: f64,
    range_start_text: String,
    range_end_text: String,
    range_length_text: String,
    gain_text: String,
    left_gain_text: String,
    right_gain_text: String,
    speed_text: String,
    silence_text: String,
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
            wave_width: 0.0,
            snap_beat: false,
            show_beat_ruler: false,
            loop_preview: false,
            advanced_menu: None,
            advanced_menu_pass: 0,
            list_menu: None,
            list_menu_pass: 0,
            clipboard: None,
            name_buffer: String::new(),
            name_input_active: false,
            name_input_id: Id::unique("sound-panel-name-input"),
            pending_delete: None,
            insert_silence_seconds: 1.0,
            gain_db: 0.0,
            left_gain_db: 0.0,
            right_gain_db: 0.0,
            speed_factor: 1.25,
            range_start_text: "0.00".to_owned(),
            range_end_text: "0.00".to_owned(),
            range_length_text: "0.00".to_owned(),
            gain_text: "0.0".to_owned(),
            left_gain_text: "0.0".to_owned(),
            right_gain_text: "0.0".to_owned(),
            speed_text: "1.25".to_owned(),
            silence_text: "1.0".to_owned(),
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
            let command_shift =
                modifiers.matches_exact(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT);
            let plain = modifiers.matches_exact(egui::Modifiers::NONE);
            let action = match (key, command, command_shift, plain) {
                (Key::X, true, _, _) => Some(SoundAction::Cut),
                (Key::C, true, _, _) => Some(SoundAction::Copy),
                (Key::V, true, _, _) => Some(SoundAction::Paste),
                (Key::A, true, _, _) => Some(SoundAction::SelectAll),
                (Key::Z, true, _, _) => Some(SoundAction::Undo),
                (Key::Z, _, true, _) | (Key::Y, true, _, _) => Some(SoundAction::Redo),
                (Key::Delete | Key::Backspace, _, _, true) => Some(SoundAction::DeleteRange),
                (Key::Space, _, _, true) => Some(SoundAction::PlayToggle),
                (Key::Escape, _, _, true) => Some(SoundAction::ClearSelection),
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

    fn rename_sound(&mut self, document: &mut Document, index: usize, text: &str) {
        let value = unique_name(text, |candidate| {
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
            document.edit(SoundRenameEdit {
                index,
                value: value.clone(),
            });
        }
        if self.selected == Some(index) {
            self.name_buffer = value;
        }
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

    fn apply_edit_op(&mut self, ctx: &mut PanelContext, action: &SoundAction) {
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

    fn apply_action(
        &mut self,
        ctx: &mut PanelContext,
        action: SoundAction,
        egui_ctx: &egui::Context,
    ) {
        if matches!(
            &action,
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
                | SoundAction::Softer
        ) {
            self.apply_edit_op(ctx, &action);
            return;
        }
        match action {
            SoundAction::Add => request_sound_file(self.inbox.clone(), egui_ctx),
            SoundAction::Select(index) => {
                self.selected = Some(index);
                self.cursor = 0;
                self.selection = None;
                self.name_input_active = false;
                egui_ctx.memory_mut(|memory| memory.surrender_focus(self.name_input_id));
                if let Some(sound) = ctx.document.project().sounds.get(index) {
                    self.name_buffer.clone_from(&sound.name);
                }
            }
            SoundAction::Duplicate(index) => self.duplicate_sound(ctx.document, index),
            SoundAction::Delete(index) => {
                self.pending_delete = Some(index);
                self.advanced_menu = None;
                self.list_menu = None;
            }
            SoundAction::Rename(index, text) => self.rename_sound(ctx.document, index, &text),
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
            SoundAction::PlayToggle => {
                if self.preview.playing() {
                    self.preview.stop();
                } else if let Some(index) = self.selected {
                    let has_selection = ctx
                        .document
                        .project()
                        .sounds
                        .get(index)
                        .and_then(|sound| self.current_ready_for(index, sound))
                        .is_some_and(|ready| {
                            self.normalized_selection(ready.clip.frame_count())
                                .is_some()
                        });
                    self.play(ctx, index, has_selection);
                }
            }
            SoundAction::StopPreview => self.preview.stop(),
            SoundAction::Undo => {
                ctx.document.undo();
            }
            SoundAction::Redo => {
                ctx.document.redo();
            }
            SoundAction::ClearSelection => {
                self.selection = None;
                self.drag = None;
            }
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
            _ => {}
        }
    }
}

fn format_time(seconds: f64) -> String {
    let minutes = (seconds / 60.0).floor();
    let seconds = seconds % 60.0;
    format!("{:02}:{:05.2}", minutes as i64, seconds)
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
    format!("{} / {}", format_time(current), format_time(trim_duration))
}

fn format_sound_size(bytes: usize) -> String {
    if bytes > 1_000_000 {
        format!("{:.2}MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{:.2}KB", bytes as f64 / 1_000.0)
    }
}

fn nice_beat_step(beats_per_pixel: f64) -> f64 {
    let want = beats_per_pixel * 54.0;
    let mut step = 1.0;
    while step < want {
        step *= 2.0;
    }
    step
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RangeField {
    Start,
    End,
    Length,
}

const EFFECTS: [(SoundIcon, &str); 8] = [
    (SoundIcon::Faster, "Faster"),
    (SoundIcon::Slower, "Slower"),
    (SoundIcon::Louder, "Louder"),
    (SoundIcon::Softer, "Softer"),
    (SoundIcon::Mute, "Mute"),
    (SoundIcon::FadeIn, "Fade in"),
    (SoundIcon::FadeOut, "Fade out"),
    (SoundIcon::Reverse, "Reverse"),
];

fn effect_action(icon: SoundIcon) -> Option<SoundAction> {
    match icon {
        SoundIcon::Faster => Some(SoundAction::Faster),
        SoundIcon::Slower => Some(SoundAction::Slower),
        SoundIcon::Louder => Some(SoundAction::Louder),
        SoundIcon::Softer => Some(SoundAction::Softer),
        SoundIcon::Mute => Some(SoundAction::Silence),
        SoundIcon::FadeIn => Some(SoundAction::FadeIn),
        SoundIcon::FadeOut => Some(SoundAction::FadeOut),
        SoundIcon::Reverse => Some(SoundAction::Reverse),
        _ => None,
    }
}

fn icon_flips_in_rtl(icon: SoundIcon) -> bool {
    matches!(
        icon,
        SoundIcon::Undo
            | SoundIcon::Redo
            | SoundIcon::CopyToNew
            | SoundIcon::Louder
            | SoundIcon::Softer
            | SoundIcon::Mute
    )
}

#[derive(Clone, Debug)]
struct Layout {
    rtl: bool,
    content: Rect,
    row1: Rect,
    name_input: Rect,
    undo_group: Rect,
    divider_1_x: f32,
    tool_rects: [Rect; 3],
    divider_2_x: f32,
    delete: Rect,
    wave_outer: Rect,
    wave_inner: Rect,
    row3: Rect,
    play: Rect,
    effects: Rect,
    effect_rects: [Rect; 8],
    info: Rect,
    more: Rect,
}

impl Layout {
    fn new(
        editor: Rect,
        label_width: f32,
        tool_sizes: [(f32, f32); 4],
        effect_sizes: [(f32, f32); 8],
        rtl: bool,
        name_input_width: f32,
        more_width: f32,
    ) -> Self {
        let content = editor.shrink(EDITOR_PADDING);
        let row1_height = tool_sizes
            .iter()
            .map(|&(_, h)| h)
            .fold(ROW_HEIGHT_MIN, f32::max);
        let row1 = Rect::from_min_size(content.min, Vec2::new(content.width(), row1_height));
        let name_offset = label_width + LABEL_MARGIN;
        let undo_width = UNDO_FIRST_WIDTH + UNDO_SECOND_WIDTH;
        let tool_group_width = tool_sizes[0].0 + tool_sizes[1].0 + tool_sizes[2].0;
        let delete_width = tool_sizes[3].0;
        let reserved = name_offset
            + undo_width
            + BUTTON_GROUP_MARGIN * 4.0
            + 2.0
            + tool_group_width
            + delete_width;
        let input_width = name_input_width.min((content.width() - reserved).max(26.0));
        let input_top = row1.top() + ((row1_height - INPUT_HEIGHT) / 2.0).round();
        let name_input = Rect::from_min_size(
            Pos2::new(content.left() + name_offset, input_top),
            Vec2::new(input_width, INPUT_HEIGHT),
        );
        let undo_group = Rect::from_min_size(
            Pos2::new(name_input.right() + BUTTON_GROUP_MARGIN, name_input.top()),
            Vec2::new(undo_width, INPUT_HEIGHT),
        );
        let divider_1_x = undo_group.right() + ROW_GAP + 0.5;
        let tool_group_left = divider_1_x + ROW_GAP + 0.5;
        let mut tool_rects = [Rect::NOTHING; 3];
        let mut cursor_x = tool_group_left;
        let group_height = tool_sizes[..3].iter().map(|&(_, h)| h).fold(0.0, f32::max);
        let top = row1.top() + ((row1_height - group_height) / 2.0).round();
        for i in 0..3 {
            let w = tool_sizes[i].0;
            tool_rects[i] =
                Rect::from_min_size(Pos2::new(cursor_x, top), Vec2::new(w, group_height));
            cursor_x += w;
        }
        let divider_2_x = cursor_x + ROW_GAP + 0.5;
        let delete_top = row1.top() + ((row1_height - tool_sizes[3].1) / 2.0).round();
        let delete = Rect::from_min_size(
            Pos2::new(divider_2_x + 0.5, delete_top),
            Vec2::new(delete_width, tool_sizes[3].1),
        );
        let reflect_x = |x: f32| {
            if rtl {
                content.right() - (x - content.left())
            } else {
                x
            }
        };
        let reflect_rect = |rect: Rect| {
            Rect::from_two_pos(
                Pos2::new(reflect_x(rect.left()), rect.top()),
                Pos2::new(reflect_x(rect.right()), rect.bottom()),
            )
        };
        for rect in &mut tool_rects {
            *rect = reflect_rect(*rect);
        }

        let wave_width = content.width();
        let wave_height = ((wave_width - 2.0) * 160.0 / 600.0 * 64.0).floor() / 64.0 + 2.0;
        let wave_outer = Rect::from_min_size(
            Pos2::new(content.left(), row1.bottom() + ROW_GAP + WAVEFORM_MARGIN_Y),
            Vec2::new(wave_width, wave_height),
        );
        let wave_inner = wave_outer.shrink(1.0);

        let effects_width = (content.width() - PLAY_OUTER_WIDTH).max(EFFECT_WIDTH);
        let effects_origin = Pos2::new(
            content.left() + PLAY_OUTER_WIDTH,
            wave_outer.bottom() + WAVEFORM_MARGIN_Y + ROW_GAP,
        );
        let mut effect_rects = [Rect::NOTHING; 8];
        let mut row_items: Vec<(usize, f32, f32)> = Vec::new();
        let mut row_w = 0.0f32;
        let mut cursor_y = 0.0f32;
        let flush_row = |items: &mut Vec<(usize, f32, f32)>, y: &mut f32, rects: &mut [Rect; 8]| {
            if items.is_empty() {
                return;
            }
            let row_h = items
                .iter()
                .map(|&(_, _, h)| h)
                .fold(EFFECT_HEIGHT_MIN, f32::max);
            let mut x = 0.0f32;
            for &(idx, w, _) in items.iter() {
                let left = if rtl {
                    effects_origin.x + effects_width - x - w
                } else {
                    effects_origin.x + x
                };
                rects[idx] = Rect::from_min_size(
                    Pos2::new(left, effects_origin.y + *y),
                    Vec2::new(w, row_h),
                );
                x += w;
            }
            *y += row_h;
            items.clear();
        };
        for (idx, &(w, h)) in effect_sizes.iter().enumerate() {
            if !row_items.is_empty() && row_w + w > effects_width + 0.01 {
                flush_row(&mut row_items, &mut cursor_y, &mut effect_rects);
                row_w = 0.0;
            }
            row_items.push((idx, w, h));
            row_w += w;
        }
        flush_row(&mut row_items, &mut cursor_y, &mut effect_rects);

        let effects_height = cursor_y.max(EFFECT_HEIGHT_MIN);
        let row3_height = effects_height.max(PLAY_BUTTON_SIZE);
        let row3 = Rect::from_min_size(
            Pos2::new(
                content.left(),
                wave_outer.bottom() + WAVEFORM_MARGIN_Y + ROW_GAP,
            ),
            Vec2::new(content.width(), row3_height),
        );
        let play_top = (row3.center().y - PLAY_BUTTON_SIZE / 2.0).round();
        let play = Rect::from_min_size(
            Pos2::new(row3.left(), play_top),
            Vec2::splat(PLAY_BUTTON_SIZE),
        );
        let effects = Rect::from_min_size(effects_origin, Vec2::new(effects_width, effects_height));
        let info = Rect::from_min_size(
            Pos2::new(content.left(), row3.bottom() + ROW_GAP),
            Vec2::new(content.width(), INFO_ROW_HEIGHT),
        );
        let more = reflect_rect(Rect::from_min_size(
            Pos2::new(content.right() - more_width, info.top()),
            Vec2::new(more_width, INFO_ROW_HEIGHT),
        ));
        Self {
            rtl,
            content,
            row1,
            name_input: reflect_rect(name_input),
            undo_group: reflect_rect(undo_group),
            divider_1_x: reflect_x(divider_1_x),
            tool_rects,
            divider_2_x: reflect_x(divider_2_x),
            delete: reflect_rect(delete),
            wave_outer,
            wave_inner,
            row3,
            play,
            effects,
            effect_rects,
            info,
            more,
        }
    }

    fn effect_rect(&self, index: usize) -> Rect {
        self.effect_rects[index]
    }

    fn text_anchor(&self, rect: Rect, start: bool) -> (Pos2, Align2) {
        if start != self.rtl {
            (rect.left_center(), Align2::LEFT_CENTER)
        } else {
            (rect.right_center(), Align2::RIGHT_CENTER)
        }
    }
}

fn measure_icon_button(
    ctx: &egui::Context,
    title: &str,
    min_width: f32,
    icon_size: f32,
    min_height: f32,
) -> (f32, f32, text::TextLayout) {
    let label_layout = text::layout(ctx, title, FONT_TINY, Overflow::Wrap(min_width));
    let cell_h = min_height
        .max(2.0 * ICON_BUTTON_PAD_Y + icon_size + ICON_BUTTON_LABEL_GAP + label_layout.size.y);
    (min_width, cell_h, label_layout)
}

fn paint_text_opaque(
    painter: &egui::Painter,
    position: Pos2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) {
    let layout = text::layout(painter.ctx(), value, style, Overflow::Visible);
    paint_layout_opaque(painter, position, &layout, color, background);
}

fn paint_layout_opaque(
    painter: &egui::Painter,
    position: Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    #[cfg(target_arch = "wasm32")]
    if text::paint_opaque(
        painter.ctx(),
        painter,
        Rect::from_min_size(position, layout.size),
        layout,
        color,
        background,
    )
    .is_some()
    {
        return;
    }
    let _ = background;
    layout.paint(painter, position, color);
}

fn paint_aligned_opaque(
    painter: &egui::Painter,
    anchor: Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) {
    let layout = text::layout(painter.ctx(), value, style, Overflow::Visible);
    let mut position = align.anchor_size(anchor, layout.size).min;
    if align.y() == egui::Align::Center {
        position.y = position.y.round();
    }
    paint_layout_opaque(painter, position, &layout, color, background);
}

fn paint_divider(painter: &egui::Painter, x: f32, row: Rect, theme: &Theme) {
    let top = row.top().round();
    let bottom = row.bottom().round();
    let x = x.round();
    let height = bottom - top;
    if height <= 0.0 {
        return;
    }
    let Some((count, dash, gap)) = dashes(1.0, height) else {
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(x, top), Vec2::new(1.0, height)),
            0.0,
            theme.ui_black_transparent,
        );
        return;
    };
    let mut mesh = egui::Mesh::default();
    let mut quad = |lo: f32, hi: f32, coverage: f32| {
        if hi <= lo || coverage <= 0.0 {
            return;
        }
        let color = theme
            .ui_black_transparent
            .gamma_multiply(coverage.clamp(0.0, 1.0));
        let min = Pos2::new(x, top + lo);
        let max = Pos2::new(x + 1.0, top + hi);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(min, color);
        mesh.colored_vertex(Pos2::new(max.x, min.y), color);
        mesh.colored_vertex(max, color);
        mesh.colored_vertex(Pos2::new(min.x, max.y), color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    };
    let step = dash + gap;
    for i in 0..count {
        let from_dash = i as f32 * step;
        let to_dash = (from_dash + dash).min(height);
        if to_dash <= from_dash {
            continue;
        }
        let first = from_dash.ceil();
        let last = to_dash.floor();
        quad(from_dash, first.min(to_dash), first - from_dash);
        quad(first.max(from_dash), last.max(from_dash), 1.0);
        quad(last.max(from_dash), to_dash, to_dash - last);
    }
    if !mesh.vertices.is_empty() {
        painter.add(mesh);
    }
}

fn dashes(thickness: f32, length: f32) -> Option<(usize, f32, f32)> {
    let (dash_ratio, gap_ratio) = if thickness >= 3.0 {
        (2.0, 1.0)
    } else {
        (3.0, 2.0)
    };
    let dash = thickness * dash_ratio;
    let gap = thickness * gap_ratio;
    if length <= dash * 2.0 {
        return None;
    }
    let two_dashes_with_gap = 2.0 * dash + gap;
    if length <= two_dashes_with_gap {
        let multiplier = length / two_dashes_with_gap;
        return Some((2, dash * multiplier, gap * multiplier));
    }
    let available = length + gap;
    let min_dashes = (available / (dash + gap)).floor();
    let min_gap = (length - min_dashes * dash) / (min_dashes - 1.0);
    let max_gap = (length - (min_dashes + 1.0) * dash) / min_dashes;
    if max_gap <= 0.0 || (min_gap - gap).abs() < (max_gap - gap).abs() {
        Some((min_dashes as usize, dash, min_gap))
    } else {
        Some((min_dashes as usize + 1, dash, max_gap))
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_button(
    icons: &mut SoundIcons,
    ui: &Ui,
    rect: Rect,
    icon: SoundIcon,
    label_layout: &text::TextLayout,
    enabled: bool,
    flip: bool,
    id: Id,
    theme: &Theme,
    icon_size: f32,
) -> bool {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let pressed = enabled && response.is_pointer_button_down_on();
    if pressed {
        painter.rect_filled(rect, ICON_BUTTON_RADIUS, theme.looks_light_transparent);
    }
    let opacity = if enabled {
        1.0
    } else {
        ICON_BUTTON_DISABLED_OPACITY
    };
    let center = Pos2::new(
        rect.center().x,
        rect.top() + ICON_BUTTON_PAD_Y + icon_size / 2.0,
    );
    icons.paint(
        ui,
        icon,
        Rect::from_center_size(center, Vec2::splat(icon_size)),
        theme.looks_secondary,
        opacity,
        flip,
        false,
    );
    let color = theme.text_primary.gamma_multiply(opacity);
    let mut top = rect.top() + ICON_BUTTON_PAD_Y + icon_size + ICON_BUTTON_LABEL_GAP;
    for line in &label_layout.lines {
        let x = rect.center().x - line.width / 2.0;
        if pressed {
            text::paint_baseline(
                painter,
                Pos2::new(x, top + line.baseline),
                &line.text,
                FONT_TINY,
                color,
            );
        } else {
            paint_text_opaque(
                painter,
                Pos2::new(x, top),
                &line.text,
                FONT_TINY,
                color,
                theme.assets_background,
            );
        }
        top += line.height;
    }
    enabled && response.clicked()
}

fn draw_small_button(
    ui: &Ui,
    rect: Rect,
    label: &str,
    enabled: bool,
    primary: bool,
    theme: &Theme,
    id: Id,
) -> bool {
    let response = ui.interact(
        rect,
        id,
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
    let fill = if primary {
        if pressed || response.hovered() {
            theme.looks_secondary_dark
        } else {
            theme.looks_secondary
        }
    } else if pressed {
        theme.looks_light_transparent
    } else {
        theme.input_background
    };
    let border = if primary {
        theme.looks_secondary
    } else {
        theme.ui_black_transparent
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(BUTTON_RADIUS),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let color = if primary {
        Color32::WHITE
    } else {
        theme
            .text_primary
            .gamma_multiply(if enabled { 1.0 } else { 0.5 })
    };
    text::paint_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FONT_TINY,
        color,
    );
    enabled && response.clicked()
}

fn draw_text_input(
    ui: &mut Ui,
    theme: &Theme,
    id: Id,
    value: &mut String,
    rect: Rect,
) -> (bool, bool) {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.spacing_mut().item_spacing = Vec2::ZERO;
    let response = child.add(
        TextInput::singleline(value, theme)
            .width(rect.width())
            .id(id),
    );
    let focused = response.has_focus();
    let enter = focused && child.ctx().input(|i| i.key_pressed(Key::Enter));
    if enter {
        response.surrender_focus();
    }
    (enter || response.lost_focus(), focused)
}

fn draw_checkbox_row(ui: &Ui, rect: Rect, label: &str, value: bool, theme: &Theme, id: Id) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let box_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - 7.0),
        Vec2::splat(14.0),
    );
    ui.painter().rect(
        box_rect,
        CornerRadius::same(3),
        if value {
            theme.looks_secondary
        } else {
            theme.input_background
        },
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    if value {
        let center_y = box_rect.center().y;
        ui.painter().line_segment(
            [
                Pos2::new(box_rect.left() + 3.0, center_y),
                Pos2::new(box_rect.center().x - 1.0, box_rect.bottom() - 3.0),
            ],
            Stroke::new(2.0, Color32::WHITE),
        );
        ui.painter().line_segment(
            [
                Pos2::new(box_rect.center().x - 1.0, box_rect.bottom() - 3.0),
                Pos2::new(box_rect.right() - 3.0, box_rect.top() + 3.0),
            ],
            Stroke::new(2.0, Color32::WHITE),
        );
    }
    text::paint_aligned(
        ui.painter(),
        Pos2::new(box_rect.right() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FONT_BODY,
        theme.text_primary,
    );
    response.clicked()
}

fn draw_action_row(ui: &Ui, rect: Rect, label: &str, enabled: bool, theme: &Theme, id: Id) -> bool {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(BUTTON_RADIUS),
            theme.looks_secondary,
        );
    }
    let color = if enabled && response.hovered() {
        Color32::WHITE
    } else {
        theme
            .text_primary
            .gamma_multiply(if enabled { 1.0 } else { 0.5 })
    };
    text::paint_aligned(
        ui.painter(),
        Pos2::new(rect.left() + MENU_ITEM_PAD_X, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        MENU_FONT,
        color,
    );
    enabled && response.clicked()
}

#[allow(clippy::too_many_arguments)]
fn draw_labeled_input_row(
    ui: &mut Ui,
    theme: &Theme,
    row: Rect,
    label: &str,
    label_width: f32,
    text: &mut String,
    input_id: Id,
    button_label: &str,
    button_id: Id,
    enabled: bool,
) -> (bool, bool) {
    text::paint_aligned(
        ui.painter(),
        Pos2::new(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        label,
        FONT_BODY,
        theme.text_primary,
    );
    let button_w = 50.0;
    let input_left = row.left() + label_width;
    let input_w = (row.right() - button_w - 6.0 - input_left).max(40.0);
    let input_rect = Rect::from_min_size(
        Pos2::new(input_left, row.center().y - INPUT_HEIGHT / 2.0),
        Vec2::new(input_w, INPUT_HEIGHT),
    );
    let (submitted, _) = draw_text_input(ui, theme, input_id, text, input_rect);
    let button_rect = Rect::from_center_size(
        Pos2::new(row.right() - button_w / 2.0, row.center().y),
        Vec2::new(button_w, 26.0),
    );
    let clicked = draw_small_button(
        ui,
        button_rect,
        button_label,
        enabled,
        true,
        theme,
        button_id,
    );
    (submitted, clicked)
}

fn parse_number(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

fn release_advanced_focus(ctx: &egui::Context) {
    let advanced = [
        Id::unique("sound-adv-start"),
        Id::unique("sound-adv-end"),
        Id::unique("sound-adv-length"),
        Id::unique("sound-adv-gain"),
        Id::unique("sound-adv-left-gain"),
        Id::unique("sound-adv-right-gain"),
        Id::unique("sound-adv-speed"),
        Id::unique("sound-adv-silence"),
    ];
    if let Some(focused) = ctx.memory(|memory| memory.focused())
        && advanced.contains(&focused)
    {
        ctx.memory_mut(|memory| memory.surrender_focus(focused));
    }
}

fn sample_waveform_curve(start: Pos2, controls: &[Pos2], end: Pos2) -> Vec<Pos2> {
    const STEPS: usize = 8;
    let mut out = Vec::with_capacity(controls.len() * STEPS + 2);
    out.push(start);
    let mut previous = start;
    for (i, &control) in controls.iter().enumerate() {
        let next = controls.get(i + 1).copied().unwrap_or(end);
        let end_point = Pos2::new((control.x + next.x) * 0.5, (control.y + next.y) * 0.5);
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let mt = 1.0 - t;
            let x = mt * mt * previous.x + 2.0 * mt * t * control.x + t * t * end_point.x;
            let y = mt * mt * previous.y + 2.0 * mt * t * control.y + t * t * end_point.y;
            out.push(Pos2::new(x, y));
        }
        previous = end_point;
    }
    out
}

fn paint_waveform_window(painter: &egui::Painter, inner: Rect, window: &WaveformWindow) {
    let columns = window.channels.first().map_or(0, Vec::len);
    if columns == 0 || inner.width() <= 0.0 || inner.height() <= 0.0 {
        return;
    }
    let mut values = Vec::with_capacity(columns);
    for column in 0..columns {
        let mut peak = 0.0f32;
        for channel in &window.channels {
            if let Some(range) = channel.get(column) {
                peak = peak.max(range.max.abs()).max(range.min.abs());
            }
        }
        let rms = peak / std::f32::consts::SQRT_2;
        values.push((rms / 0.55).max(0.0).sqrt());
    }
    if values.len() == 1 {
        let first = values[0];
        values.push(first);
    }
    let n = values.len();
    let center = inner.center().y;
    let half = inner.height() * 0.5;
    let x_at = |index: usize| {
        if n <= 1 {
            0.0
        } else {
            inner.width() * index as f32 / (n - 1) as f32
        }
    };
    let top_controls: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            Pos2::new(inner.left() + x_at(index), center - half * value.min(1.2))
        })
        .collect();
    let bottom_controls: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            Pos2::new(inner.left() + x_at(index), center + half * value.min(1.2))
        })
        .collect();
    let left_center = Pos2::new(inner.left(), center);
    let right_center = Pos2::new(inner.right(), center);
    let top = sample_waveform_curve(left_center, &top_controls, right_center);
    let bottom = sample_waveform_curve(left_center, &bottom_controls, right_center);
    if top.len() < 2 || bottom.len() != top.len() {
        return;
    }
    let clipped = painter.with_clip_rect(inner);
    let mut mesh = egui::Mesh::default();
    for (top_point, bottom_point) in top.iter().zip(&bottom) {
        mesh.colored_vertex(*top_point, WAVEFORM_FILL);
        mesh.colored_vertex(*bottom_point, WAVEFORM_FILL);
    }
    for index in 0..top.len() - 1 {
        let base = (index * 2) as u32;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 2, base + 1, base + 3);
    }
    clipped.add(mesh);
    clipped.add(egui::Shape::line(top, Stroke::new(1.0, WAVEFORM_STROKE)));
    clipped.add(egui::Shape::line(bottom, Stroke::new(1.0, WAVEFORM_STROKE)));
}

#[derive(Clone, Debug)]
struct MenuItem {
    label: String,
    dangerous: bool,
    bordered: bool,
}

impl SoundPanel {
    fn list_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        ctx: &mut PanelContext,
        actions: &mut Vec<SoundAction>,
    ) -> Option<(usize, Pos2)> {
        let theme = ctx.theme;
        ui.painter().rect_filled(rect, 0.0, theme.ui_tertiary);
        if rect.width() < 20.0 || rect.height() < 20.0 {
            return None;
        }
        let sound_icon = self.icons.source(SoundIcon::Sound, theme.looks_secondary);
        let items: Vec<(String, String, bool)> = ctx
            .document
            .project()
            .sounds
            .iter()
            .enumerate()
            .map(|(index, sound)| {
                let duration = self.display_for(index, sound).map_or_else(
                    || "--".to_owned(),
                    |ready| format!("{:.2}", ready.duration_seconds()),
                );
                let details = if ctx.document.project().timeline.music == Some(index) {
                    format!("{duration} - Music")
                } else {
                    duration
                };
                (sound.name.clone(), details, self.selected == Some(index))
            })
            .collect();
        let row_count = items.len();
        if row_count == 0 {
            text::paint_aligned(
                ui.painter(),
                Pos2::new(rect.left() + 12.0, rect.top() + 28.0),
                Align2::LEFT_CENTER,
                "Add a WAV or MP3 file",
                FONT_BODY,
                theme.text_primary_transparent,
            );
        }
        let narrow = rect.width() <= rw_gui::asset_list::NARROW_WIDTH + 1.0;
        let tile_width = if narrow { NARROW_TILE_WIDTH } else { TILE_SIZE };
        let virtual_rows = row_count + 1;
        let mut menu_request = None;
        let scroll = egui::ScrollArea::vertical()
            .id_salt("sound-list")
            .auto_shrink([false, false]);
        ui.scope_builder(
            UiBuilder::new().id_salt("sound-list-pane").max_rect(rect),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                scroll.show_rows(ui, TILE_STRIDE, virtual_rows, |ui, range| {
                    let painter = ui.painter().with_clip_rect(rect);
                    for row_index in range {
                        let (row_rect, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), TILE_STRIDE),
                            Sense::hover(),
                        );
                        if row_index >= row_count {
                            continue;
                        }
                        let tile_rect = Rect::from_center_size(
                            Pos2::new(
                                row_rect.center().x,
                                row_rect.top() + TILE_MARGIN_Y + TILE_SIZE * 0.5,
                            ),
                            vec2(tile_width, TILE_SIZE),
                        );
                        let (name, details, is_selected) = &items[row_index];
                        let item_options = ItemOptions {
                            name: name.as_str(),
                            details: Some(details.as_str()),
                            number: Some(row_index + 1),
                            selected: *is_selected,
                            show_delete: true,
                            thumbnail: None,
                            placeholder: Some(sound_icon.clone()),
                            has_preview: true,
                            background_tint: None,
                            collage: None,
                            thumbnail_backdrop: None,
                            thumbnail_checkerboard: false,
                            hover_fill: None,
                            pane_background: Some(theme.ui_tertiary),
                        };
                        let item_id = Id::unique(("sound-tile", row_index));
                        let item = selector_item::draw(
                            ui,
                            &painter,
                            tile_rect,
                            item_id,
                            &item_options,
                            theme,
                        );
                        if item.delete_clicked {
                            actions.push(SoundAction::Delete(row_index));
                        } else if item.response.secondary_clicked() {
                            actions.push(SoundAction::Select(row_index));
                            if let Some(pos) = item
                                .response
                                .interact_pointer_pos()
                                .or_else(|| ui.ctx().pointer_interact_pos())
                            {
                                menu_request = Some((row_index, pos));
                            }
                        } else if item.response.clicked() {
                            actions.push(SoundAction::Select(row_index));
                        }
                    }
                });
            },
        );
        let main_rect = Rect::from_center_size(
            Pos2::new(
                rect.center().x,
                rect.bottom() - NEW_BUTTONS_PADDING - MAIN_BUTTON * 0.5,
            ),
            Vec2::splat(MAIN_BUTTON),
        );
        let place = if rw_i18n::is_rtl() {
            TooltipPlace::Left
        } else {
            TooltipPlace::Right
        };
        match action_menu::show_visual(
            ui,
            Id::unique("sound-add-menu"),
            main_rect,
            "Upload Sound",
            rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
            0,
            |_| "",
            |_| rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
            place,
            theme,
        ) {
            Some(ActionMenuClick::Main) => actions.push(SoundAction::Add),
            Some(ActionMenuClick::More(_)) | None => {}
        }
        menu_request
    }

    fn editor_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        ctx: &mut PanelContext,
        actions: &mut Vec<SoundAction>,
    ) {
        let theme = ctx.theme;
        let Some(index) = self.selected else {
            text::paint_aligned(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                "Choose a sound from the list",
                FONT_BODY,
                theme.text_primary_transparent,
            );
            return;
        };
        let Some(sound) = ctx.document.project().sounds.get(index).cloned() else {
            text::paint_aligned(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                "No sounds",
                FONT_BODY,
                theme.text_primary_transparent,
            );
            return;
        };
        let name = sound.name.clone();
        let file = sound.file.clone();
        let view_key = (index, ctx.document_generation, file.clone());
        if self.view.sound.as_ref() != Some(&view_key) {
            self.view.sound = Some(view_key);
            self.cursor = 0;
            self.selection = None;
            self.view.frames_per_pixel = 128.0;
            self.view.start = 0.0;
            self.name_buffer.clone_from(&name);
            self.name_input_active = false;
        }
        let ready = self.display_for(index, &sound);
        let current_ready = self.current_ready_for(index, &sound);
        let message = self.cache_message(index, &sound);
        let has_ready = current_ready.is_some();
        let has_selection = current_ready.as_ref().is_some_and(|ready| {
            self.normalized_selection(ready.clip.frame_count())
                .is_some()
        });
        if !self.name_input_active
            && !ui.memory(|memory| memory.has_focus(self.name_input_id))
            && self.name_buffer != name
        {
            self.name_buffer.clone_from(&name);
        }
        let label = "Sound";
        let label_width = text::measure(ui.ctx(), label, FONT_TINY.bold()).x;
        let tool_labels = ["Copy", "Paste", "Copy to New", "Delete"];
        let mut tool_sizes = [(TOOL_BUTTON_WIDTH, ROW_HEIGHT_MIN); 4];
        let mut tool_layouts = Vec::with_capacity(4);
        for (i, title) in tool_labels.iter().enumerate() {
            let (w, h, layout) = measure_icon_button(
                ui.ctx(),
                title,
                TOOL_BUTTON_WIDTH,
                TOOL_ICON_SIZE,
                ROW_HEIGHT_MIN,
            );
            tool_sizes[i] = (w, h);
            tool_layouts.push(layout);
        }
        let mut effect_sizes = [(EFFECT_WIDTH, EFFECT_HEIGHT_MIN); 8];
        let mut effect_layouts = Vec::with_capacity(8);
        for (i, (_, title)) in EFFECTS.iter().enumerate() {
            let (w, h, layout) = measure_icon_button(
                ui.ctx(),
                title,
                EFFECT_WIDTH,
                EFFECT_ICON_SIZE,
                EFFECT_HEIGHT_MIN,
            );
            effect_sizes[i] = (w, h);
            effect_layouts.push(layout);
        }
        let more_width = text::measure_width(ui.ctx(), "More", FONT_TINY) + 12.0;
        let layout = Layout::new(
            rect,
            label_width,
            tool_sizes,
            effect_sizes,
            rw_i18n::is_rtl(),
            NAME_INPUT_WIDTH,
            more_width,
        );
        if layout.content.width() < 100.0 || layout.content.height() < 100.0 {
            return;
        }
        if let Some(ready) = &ready
            && self.view.frames_per_pixel == 128.0
            && self.view.start == 0.0
        {
            self.view
                .fit(ready.frame_count(), layout.wave_inner.width());
        }
        let painter = ui.painter().clone();
        let color = if theme.mode == Mode::Dark {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        let (anchor, align) = layout.text_anchor(layout.row1, true);
        paint_aligned_opaque(
            &painter,
            anchor,
            align,
            label,
            FONT_TINY.bold(),
            color,
            theme.assets_background,
        );
        if let Some(action) = self.draw_name_input(ui, &layout, theme, index, &name) {
            actions.push(action);
        }
        if let Some(action) = self.draw_undo_group(
            ui,
            &layout,
            theme,
            ctx.document.can_undo(),
            ctx.document.can_redo(),
        ) {
            actions.push(action);
        }
        let has_clipboard = self.clipboard.is_some();
        if let Some(action) = self.draw_tool_group(
            ui,
            &layout,
            theme,
            &tool_layouts[..3],
            has_ready,
            has_clipboard,
        ) {
            actions.push(action);
        }
        if let Some(action) =
            self.draw_delete_button(ui, &layout, theme, &tool_layouts[3], has_selection)
        {
            actions.push(action);
        }
        paint_divider(&painter, layout.divider_1_x, layout.undo_group, theme);
        paint_divider(&painter, layout.divider_2_x, layout.tool_rects[0], theme);

        let timeline = ctx.document.project().timeline.clone();
        self.waveform_ui(
            ui,
            &layout,
            ready.as_ref(),
            message.as_deref(),
            &timeline,
            theme,
        );

        paint_divider(&painter, layout.effects.left() - 0.5, layout.row3, theme);
        let playing = self.preview.playing();
        if self.draw_play_button(ui, &layout, theme, playing, has_ready) {
            actions.push(if playing {
                SoundAction::StopPreview
            } else if has_selection {
                SoundAction::PlaySelection
            } else {
                SoundAction::PlayCursor
            });
        }
        if let Some(action) = self.draw_effects(ui, &layout, theme, &effect_layouts, has_ready) {
            actions.push(action);
        }

        let (info_left, info_right) = if let Some(message) = message.clone() {
            (message, String::new())
        } else if let Some(ready) = &ready {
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
            let left =
                format_duration_reference(self.preview.position(), trim_start, trim_end, duration);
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
        } else {
            (String::new(), String::new())
        };
        if !info_left.is_empty() {
            let (anchor, align) = layout.text_anchor(layout.info, true);
            paint_aligned_opaque(
                &painter,
                anchor,
                align,
                &info_left,
                FONT_BODY.bold(),
                color,
                theme.assets_background,
            );
        }
        if !info_right.is_empty() {
            if layout.rtl {
                paint_aligned_opaque(
                    &painter,
                    Pos2::new(layout.more.right() + SPACE, layout.info.center().y),
                    Align2::LEFT_CENTER,
                    &info_right,
                    FONT_BODY,
                    color,
                    theme.assets_background,
                );
            } else {
                paint_aligned_opaque(
                    &painter,
                    Pos2::new(layout.more.left() - SPACE, layout.info.center().y),
                    Align2::RIGHT_CENTER,
                    &info_right,
                    FONT_BODY,
                    color,
                    theme.assets_background,
                );
            }
        }
        let more_hit = layout.more.expand2(vec2(4.0, 2.0));
        let more_response = ui.interact(more_hit, Id::unique("sound-more"), Sense::click());
        if more_response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if more_response.is_pointer_button_down_on() {
            painter.rect_filled(
                layout.more,
                CornerRadius::same(BUTTON_RADIUS),
                theme.looks_light_transparent,
            );
        }
        text::paint_aligned(
            &painter,
            layout.more.right_center(),
            Align2::RIGHT_CENTER,
            "More",
            FONT_TINY,
            theme.text_primary.gamma_multiply(0.75),
        );
        if more_response.clicked() {
            if self.advanced_menu.is_some() {
                self.advanced_menu = None;
                release_advanced_focus(ui.ctx());
            } else {
                self.sync_advanced_inputs(ready.as_ref());
                self.advanced_menu =
                    Some(Pos2::new(layout.more.left(), layout.more.bottom() + 4.0));
                self.advanced_menu_pass = ui.ctx().cumulative_pass_nr();
                self.list_menu = None;
            }
        }
    }

    fn draw_name_input(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        theme: &Theme,
        index: usize,
        current_name: &str,
    ) -> Option<SoundAction> {
        let mut input_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(layout.name_input)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        input_ui.spacing_mut().item_spacing = Vec2::ZERO;
        let response = input_ui.add(
            TextInput::singleline(&mut self.name_buffer, theme)
                .width(layout.name_input.width())
                .right_aligned(layout.rtl)
                .id(self.name_input_id),
        );
        let focused = response.has_focus();
        let escape = focused && ui.ctx().input(|input| input.key_pressed(Key::Escape));
        if escape {
            self.name_buffer = current_name.to_owned();
            self.name_input_active = false;
            response.surrender_focus();
            return None;
        }
        let enter = focused && ui.ctx().input(|input| input.key_pressed(Key::Enter));
        if enter {
            response.surrender_focus();
        }
        let submit = enter || response.lost_focus();
        self.name_input_active = focused;
        submit.then(|| SoundAction::Rename(index, self.name_buffer.clone()))
    }

    fn draw_undo_group(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        theme: &Theme,
        can_undo: bool,
        can_redo: bool,
    ) -> Option<SoundAction> {
        let rect = layout.undo_group;
        let split = if layout.rtl {
            rect.right() - UNDO_FIRST_WIDTH
        } else {
            rect.left() + UNDO_FIRST_WIDTH
        };
        let left = Rect::from_min_max(rect.min, Pos2::new(split, rect.bottom()));
        let right = Rect::from_min_max(Pos2::new(split, rect.top()), rect.max);
        let (first, second) = if layout.rtl {
            (right, left)
        } else {
            (left, right)
        };
        let r1 = ui.interact(
            first,
            Id::unique("sound_undo"),
            if can_undo {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let r2 = ui.interact(
            second,
            Id::unique("sound_redo"),
            if can_redo {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if can_undo && r1.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if can_redo && r2.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let painter = ui.painter().clone();
        let left_corner = CornerRadius {
            nw: BUTTON_RADIUS,
            ne: 0,
            sw: BUTTON_RADIUS,
            se: 0,
        };
        let right_corner = CornerRadius {
            nw: 0,
            ne: BUTTON_RADIUS,
            sw: 0,
            se: BUTTON_RADIUS,
        };
        let (first_corner, second_corner) = if layout.rtl {
            (right_corner, left_corner)
        } else {
            (left_corner, right_corner)
        };
        painter.rect(
            rect,
            CornerRadius::same(BUTTON_RADIUS),
            theme.ui_white,
            Stroke::NONE,
            StrokeKind::Inside,
        );
        if can_undo && r1.is_pointer_button_down_on() {
            painter.rect(
                first,
                first_corner,
                theme.looks_transparent,
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        if can_redo && r2.is_pointer_button_down_on() {
            painter.rect(
                second,
                second_corner,
                theme.looks_transparent,
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        painter.rect(
            rect,
            CornerRadius::same(BUTTON_RADIUS),
            Color32::TRANSPARENT,
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                Pos2::new(
                    split + if layout.rtl { -0.5 } else { 0.5 },
                    rect.top() + 1.0,
                ),
                Pos2::new(
                    split + if layout.rtl { -0.5 } else { 0.5 },
                    rect.bottom() - 1.0,
                ),
            ],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        let size = Vec2::new(20.0, 18.8125);
        let offset = if layout.rtl { -0.5 } else { 0.5 };
        for (icon, icon_rect, enabled) in [
            (SoundIcon::Undo, first, can_undo),
            (SoundIcon::Redo, second, can_redo),
        ] {
            let x = icon_rect.center().x + if icon == SoundIcon::Undo { offset } else { 0.0 };
            self.icons.paint(
                ui,
                icon,
                Rect::from_center_size(Pos2::new(x, icon_rect.center().y), size),
                theme.looks_secondary,
                if enabled { 1.0 } else { UNDO_DISABLED_OPACITY },
                layout.rtl && icon_flips_in_rtl(icon),
                false,
            );
        }
        if r1.clicked() {
            Some(SoundAction::Undo)
        } else if r2.clicked() {
            Some(SoundAction::Redo)
        } else {
            None
        }
    }

    fn draw_tool_group(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        theme: &Theme,
        label_layouts: &[text::TextLayout],
        has_ready: bool,
        has_clipboard: bool,
    ) -> Option<SoundAction> {
        let buttons = [
            (SoundIcon::Copy, has_ready, SoundAction::Copy),
            (
                SoundIcon::Paste,
                has_ready && has_clipboard,
                SoundAction::Paste,
            ),
            (SoundIcon::CopyToNew, has_ready, SoundAction::CopyToNew),
        ];
        let mut action = None;
        for (i, (icon, enabled, act)) in buttons.into_iter().enumerate() {
            let rect = layout.tool_rects[i];
            if draw_icon_button(
                &mut self.icons,
                ui,
                rect,
                icon,
                &label_layouts[i],
                enabled,
                layout.rtl && icon_flips_in_rtl(icon),
                Id::unique(("sound_tool", i)),
                theme,
                TOOL_ICON_SIZE,
            ) {
                action = action.or(Some(act));
            }
        }
        action
    }

    fn draw_delete_button(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        theme: &Theme,
        label_layout: &text::TextLayout,
        enabled: bool,
    ) -> Option<SoundAction> {
        if draw_icon_button(
            &mut self.icons,
            ui,
            layout.delete,
            SoundIcon::Delete,
            label_layout,
            enabled,
            false,
            Id::unique("sound_delete"),
            theme,
            TOOL_ICON_SIZE,
        ) {
            Some(SoundAction::DeleteRange)
        } else {
            None
        }
    }

    fn draw_play_button(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        theme: &Theme,
        playing: bool,
        enabled: bool,
    ) -> bool {
        let rect = layout.play;
        let response = ui.interact(rect, Id::unique("sound_play"), Sense::click());
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let painter = ui.painter().clone();
        let color = if enabled {
            theme.looks_secondary
        } else {
            theme.looks_secondary.gamma_multiply(0.45)
        };
        painter.circle_filled(rect.center(), PLAY_BUTTON_SIZE / 2.0, color);
        let icon = if playing {
            SoundIcon::Stop
        } else {
            SoundIcon::Play
        };
        let icon_rect = if playing {
            Rect::from_center_size(rect.center(), Vec2::splat(PLAY_ICON_HEIGHT))
        } else {
            Rect::from_center_size(rect.center(), Vec2::new(PLAY_ICON_WIDTH, PLAY_ICON_HEIGHT))
        };
        self.icons.paint(
            ui,
            icon,
            icon_rect,
            theme.looks_secondary,
            if enabled { 1.0 } else { 0.45 },
            false,
            false,
        );
        enabled && response.clicked()
    }

    fn draw_effects(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        theme: &Theme,
        label_layouts: &[text::TextLayout],
        has_ready: bool,
    ) -> Option<SoundAction> {
        let mut action = None;
        for (i, (icon, _)) in EFFECTS.iter().enumerate() {
            let Some(act) = effect_action(*icon) else {
                continue;
            };
            let rect = layout.effect_rect(i);
            if draw_icon_button(
                &mut self.icons,
                ui,
                rect,
                *icon,
                &label_layouts[i],
                has_ready,
                layout.rtl && icon_flips_in_rtl(*icon),
                Id::unique(("sound_effect", i)),
                theme,
                EFFECT_ICON_SIZE,
            ) {
                action = action.or(Some(act));
            }
        }
        action
    }

    fn waveform_ui(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        ready: Option<&DisplaySound>,
        message: Option<&str>,
        timeline: &Timeline,
        theme: &Theme,
    ) {
        let inner = layout.wave_inner;
        self.wave_width = inner.width();
        let len = ready.map_or(0, DisplaySound::frame_count);
        let rate = ready.map_or(1, DisplaySound::sample_rate);
        if len > 0 {
            self.view.clamp(len.max(1), inner.width());
        }
        if ui.rect_contains_pointer(layout.wave_outer) {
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
            if zoom != 1.0 && len > 0 {
                let x = pointer.map_or(inner.center().x, |pos| pos.x);
                let ratio = f64::from((x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0);
                let anchor =
                    self.view.start + ratio * f64::from(inner.width()) * self.view.frames_per_pixel;
                self.view.frames_per_pixel /= zoom;
                self.view.clamp(len.max(1), inner.width());
                let visible = f64::from(inner.width()) * self.view.frames_per_pixel;
                self.view.start = anchor - ratio * visible;
                self.view.clamp(len.max(1), inner.width());
            }
            let horizontal = if modifiers.shift {
                wheel.x + wheel.y
            } else {
                wheel.x
            };
            if horizontal != 0.0 && len > 0 {
                self.view.start += f64::from(horizontal) * self.view.frames_per_pixel;
                self.view.clamp(len.max(1), inner.width());
            }
            if zoom != 1.0 || horizontal != 0.0 {
                ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
            }
        }

        let hit_rect = layout.wave_outer.expand2(vec2(2.0, HANDLE_SIZE * 0.5));
        let response = ui.interact(
            hit_rect,
            Id::unique("sound-waveform"),
            Sense::click_and_drag(),
        );
        if response.secondary_clicked()
            && let Some(pos) = response
                .interact_pointer_pos()
                .or_else(|| ui.ctx().pointer_interact_pos())
        {
            self.sync_advanced_inputs(ready);
            self.advanced_menu = Some(pos);
            self.advanced_menu_pass = ui.ctx().cumulative_pass_nr();
            self.list_menu = None;
        }
        if let Some(handles) = self.selection_handle_rects(inner) {
            for (handle_index, (side, handle_rect)) in handles.into_iter().enumerate() {
                let handle_response = ui.interact(
                    handle_rect,
                    Id::unique(("sound-handle", handle_index)),
                    Sense::click_and_drag(),
                );
                if handle_response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if handle_response.drag_started() {
                    self.drag = Some(match side {
                        WaveSide::Start => DragMode::StartEdge,
                        WaveSide::End => DragMode::EndEdge,
                    });
                }
                if handle_response.dragged()
                    && let Some(pos) = handle_response.interact_pointer_pos()
                {
                    self.apply_drag_position(inner, len, rate, timeline, pos);
                }
                if handle_response.drag_stopped() {
                    let pos = handle_response
                        .interact_pointer_pos()
                        .or_else(|| ui.input(|input| input.pointer.latest_pos()));
                    if let Some(pos) = pos {
                        self.apply_drag_position(inner, len, rate, timeline, pos);
                    }
                    self.drag = None;
                }
            }
        }
        let pointer_frame = |pos: Pos2, panel: &SoundPanel| {
            let frame = panel.frame_at_x(inner, pos.x, len);
            panel.snap_frame(frame, rate, timeline, len)
        };
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
            && self.handle_hit(inner, pos).is_none()
        {
            let frame = pointer_frame(pos, self);
            self.cursor = frame;
            self.selection = None;
        }
        if response.drag_started()
            && let Some(pos) = ui.input(|input| input.pointer.press_origin())
        {
            let frame = pointer_frame(pos, self);
            let mode = if let Some(side) = self.handle_hit(inner, pos) {
                match side {
                    WaveSide::Start => Some(DragMode::StartEdge),
                    WaveSide::End => Some(DragMode::EndEdge),
                }
            } else if inner.contains(pos) {
                Some(DragMode::Select)
            } else {
                None
            };
            if let Some(mode) = mode {
                self.drag = Some(mode);
                self.drag_anchor = frame;
                if mode == DragMode::Select {
                    self.selection = Some((frame, frame));
                    self.cursor = frame;
                }
            }
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.apply_drag_position(inner, len, rate, timeline, pos);
        }
        if response.drag_stopped() {
            let pos = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|input| input.pointer.latest_pos()));
            if let Some(pos) = pos {
                self.apply_drag_position(inner, len, rate, timeline, pos);
            }
            if let Some((start, end)) = self.selection
                && start == end
            {
                self.selection = None;
            }
            self.drag = None;
        }
        if let Some(pos) = ui.input(|input| input.pointer.hover_pos()) {
            if self.handle_hit(inner, pos).is_some() || inner.contains(pos) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        let playhead = self.preview.position();
        self.paint_waveform(ui, layout, ready, playhead, message, timeline, theme);
    }

    fn selection_handle_rects(&self, inner: Rect) -> Option<[(WaveSide, Rect); 4]> {
        let (start, end) = self.selection?;
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let x0 =
            inner.left() + ((start as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
        let x1 =
            inner.left() + ((end as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
        let top = inner.top() + TOP_HANDLE_OFFSET_Y;
        let bottom = inner.bottom() + BOTTOM_HANDLE_OFFSET_Y;
        Some([
            (
                WaveSide::Start,
                Rect::from_min_size(
                    Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, top),
                    Vec2::splat(HANDLE_SIZE),
                ),
            ),
            (
                WaveSide::Start,
                Rect::from_min_size(
                    Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, bottom),
                    Vec2::splat(HANDLE_SIZE),
                ),
            ),
            (
                WaveSide::End,
                Rect::from_min_size(
                    Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, top),
                    Vec2::splat(HANDLE_SIZE),
                ),
            ),
            (
                WaveSide::End,
                Rect::from_min_size(
                    Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, bottom),
                    Vec2::splat(HANDLE_SIZE),
                ),
            ),
        ])
    }

    fn handle_hit(&self, inner: Rect, pos: Pos2) -> Option<WaveSide> {
        let (start, end) = self.selection?;
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let x0 =
            inner.left() + ((start as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
        let x1 =
            inner.left() + ((end as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
        let top = inner.top() + TOP_HANDLE_OFFSET_Y;
        let bottom = inner.bottom() + BOTTOM_HANDLE_OFFSET_Y;
        let left_line = Rect::from_min_max(
            Pos2::new(x0 - 1.0, inner.top()),
            Pos2::new(x0 + 1.0, inner.bottom()),
        );
        let right_line = Rect::from_min_max(
            Pos2::new(x1 - 1.0, inner.top()),
            Pos2::new(x1 + 1.0, inner.bottom()),
        );
        let left_top = Rect::from_min_size(
            Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, top),
            Vec2::splat(HANDLE_SIZE),
        );
        let left_bottom = Rect::from_min_size(
            Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, bottom),
            Vec2::splat(HANDLE_SIZE),
        );
        let right_top = Rect::from_min_size(
            Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, top),
            Vec2::splat(HANDLE_SIZE),
        );
        let right_bottom = Rect::from_min_size(
            Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, bottom),
            Vec2::splat(HANDLE_SIZE),
        );
        if left_line.contains(pos) || left_top.contains(pos) || left_bottom.contains(pos) {
            Some(WaveSide::Start)
        } else if right_line.contains(pos) || right_top.contains(pos) || right_bottom.contains(pos)
        {
            Some(WaveSide::End)
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_waveform(
        &mut self,
        ui: &Ui,
        layout: &Layout,
        ready: Option<&DisplaySound>,
        playhead: Option<f64>,
        message: Option<&str>,
        timeline: &Timeline,
        theme: &Theme,
    ) {
        let painter = ui.painter().clone();
        let wave_bg = blend_over(
            theme.assets_background,
            WAVEFORM_BG_TINT,
            WAVEFORM_BG_OPACITY,
        );
        let [r, g, b, a] = theme.ui_black_transparent.to_srgba_unmultiplied();
        let wave_border = blend_over_floor(
            wave_bg,
            Color32::from_rgb(r, g, b),
            (f32::from(a) / 255.0).max(WAVEFORM_BG_OPACITY),
        );
        painter.rect(
            layout.wave_outer,
            CornerRadius::same(WAVEFORM_RADIUS),
            wave_bg,
            Stroke::new(1.0, wave_border),
            StrokeKind::Inside,
        );
        let inner = layout.wave_inner;
        if let Some(ready) = ready {
            let len = ready.frame_count();
            let columns = inner.width().floor().max(1.0) as usize;
            if len > 0 {
                let start = self.view.start.floor().max(0.0) as usize;
                let end = (self.view.start + f64::from(inner.width()) * self.view.frames_per_pixel)
                    .ceil()
                    .max(0.0) as usize;
                if let Some(window) = ready.waveform_window(start, end.min(len), columns) {
                    paint_waveform_window(&painter, inner, &window);
                }
            }
            if self.show_beat_ruler {
                self.paint_beat_ruler(
                    &painter.with_clip_rect(inner),
                    inner,
                    ready.sample_rate(),
                    timeline,
                    theme,
                );
            }
            if let Some((start, end)) = self.normalized_selection(len) {
                let x0 = inner.left()
                    + ((start as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
                let x1 = inner.left()
                    + ((end as f64 - self.view.start) / self.view.frames_per_pixel) as f32;
                let clipped = painter.with_clip_rect(inner);
                let selection = Color32::from_rgba_unmultiplied(
                    theme.looks_secondary.r(),
                    theme.looks_secondary.g(),
                    theme.looks_secondary.b(),
                    SELECTION_ALPHA,
                );
                clipped.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, inner.top()), Pos2::new(x1, inner.bottom())),
                    0.0,
                    selection,
                );
                clipped.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0 - 1.0, inner.top()),
                        Pos2::new(x0 + 1.0, inner.bottom()),
                    ),
                    0.0,
                    theme.looks_secondary,
                );
                clipped.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x1 - 1.0, inner.top()),
                        Pos2::new(x1 + 1.0, inner.bottom()),
                    ),
                    0.0,
                    theme.looks_secondary,
                );
                let top_y = inner.top() + TOP_HANDLE_OFFSET_Y;
                let bottom_y = inner.bottom() + BOTTOM_HANDLE_OFFSET_Y;
                let accent = theme.looks_secondary;
                self.icons.paint(
                    ui,
                    SoundIcon::Handle,
                    Rect::from_min_size(
                        Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, top_y),
                        Vec2::splat(HANDLE_SIZE),
                    ),
                    accent,
                    1.0,
                    false,
                    true,
                );
                self.icons.paint(
                    ui,
                    SoundIcon::Handle,
                    Rect::from_min_size(
                        Pos2::new(x0 + LEFT_HANDLE_OFFSET_X, bottom_y),
                        Vec2::splat(HANDLE_SIZE),
                    ),
                    accent,
                    1.0,
                    false,
                    false,
                );
                self.icons.paint(
                    ui,
                    SoundIcon::Handle,
                    Rect::from_min_size(
                        Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, top_y),
                        Vec2::splat(HANDLE_SIZE),
                    ),
                    accent,
                    1.0,
                    true,
                    true,
                );
                self.icons.paint(
                    ui,
                    SoundIcon::Handle,
                    Rect::from_min_size(
                        Pos2::new(x1 + RIGHT_HANDLE_OFFSET_X, bottom_y),
                        Vec2::splat(HANDLE_SIZE),
                    ),
                    accent,
                    1.0,
                    true,
                    false,
                );
            }
            if let Some(seconds) = playhead {
                let frame = seconds * f64::from(ready.sample_rate().max(1));
                let x =
                    inner.left() + ((frame - self.view.start) / self.view.frames_per_pixel) as f32;
                if x >= inner.left() && x <= inner.right() {
                    painter.with_clip_rect(inner).rect_filled(
                        Rect::from_min_max(
                            Pos2::new(x, inner.top()),
                            Pos2::new(x + 1.0, inner.bottom()),
                        ),
                        0.0,
                        theme.looks_secondary,
                    );
                }
            }
        }
        if let Some(message) = message {
            if ready.is_none() {
                text::paint_aligned(
                    &painter,
                    inner.center(),
                    Align2::CENTER_CENTER,
                    message,
                    FONT_BODY,
                    theme.text_primary_transparent,
                );
            } else {
                text::paint_aligned(
                    &painter.with_clip_rect(inner),
                    Pos2::new(inner.center().x, inner.top() + 16.0),
                    Align2::CENTER_CENTER,
                    message,
                    FONT_TINY,
                    theme.text_primary_transparent,
                );
            }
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
                Stroke::new(1.0, theme.looks_secondary.gamma_multiply(0.55)),
            );
            text::paint_aligned(
                painter,
                pos2(x + 2.0, rect.top() + 8.0),
                Align2::LEFT_CENTER,
                &format!("{beat:.0}"),
                FONT_TINY,
                theme.text_primary,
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
        pos: Pos2,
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

    fn sync_range_texts(&mut self, len: usize, rate: u32) {
        let (start, end) = self.normalized_selection(len).unwrap_or((0, len));
        self.range_start_text = format!("{:.2}", frame_seconds(start, rate));
        self.range_end_text = format!("{:.2}", frame_seconds(end, rate));
        self.range_length_text = format!("{:.2}", frame_seconds(end.saturating_sub(start), rate));
    }

    fn sync_advanced_inputs(&mut self, ready: Option<&DisplaySound>) {
        self.gain_text = format!("{:.1}", self.gain_db);
        self.left_gain_text = format!("{:.1}", self.left_gain_db);
        self.right_gain_text = format!("{:.1}", self.right_gain_db);
        self.speed_text = format!("{:.2}", self.speed_factor);
        self.silence_text = format!("{:.2}", self.insert_silence_seconds);
        if let Some(ready) = ready {
            self.sync_range_texts(ready.frame_count(), ready.sample_rate());
        } else {
            self.range_start_text = "0.00".to_owned();
            self.range_end_text = "0.00".to_owned();
            self.range_length_text = "0.00".to_owned();
        }
    }

    fn apply_range_field(&mut self, field: RangeField, len: usize, rate: u32, timeline: &Timeline) {
        let duration = frame_seconds(len, rate);
        let (current_start, current_end) = self.normalized_selection(len).unwrap_or((0, len));
        let current_start_s = frame_seconds(current_start, rate);
        let current_end_s = frame_seconds(current_end, rate);
        let parse =
            |text: &str, fallback: f64| parse_number(text).unwrap_or(fallback).clamp(0.0, duration);
        let (mut start_s, mut end_s) = match field {
            RangeField::Start => {
                let start = parse(&self.range_start_text, current_start_s);
                (start, start + (current_end_s - current_start_s).max(0.0))
            }
            RangeField::End => (current_start_s, parse(&self.range_end_text, current_end_s)),
            RangeField::Length => {
                let length = parse(
                    &self.range_length_text,
                    (current_end_s - current_start_s).max(0.0),
                );
                (current_start_s, current_start_s + length)
            }
        };
        if end_s < start_s {
            std::mem::swap(&mut start_s, &mut end_s);
        }
        let mut start_frame = seconds_frame(start_s, rate, len);
        let mut end_frame = seconds_frame(end_s, rate, len);
        start_frame = self.snap_frame(start_frame, rate, timeline, len);
        end_frame = self.snap_frame(end_frame, rate, timeline, len);
        if end_frame < start_frame {
            std::mem::swap(&mut start_frame, &mut end_frame);
        }
        self.selection = Some((start_frame, end_frame));
        self.cursor = start_frame;
        self.sync_range_texts(len, rate);
    }

    fn fit_selection(&mut self, len: usize, width: f32) {
        if let Some((start, end)) = self.normalized_selection(len) {
            let width = width.max(1.0);
            let span = (end - start).max(1) as f64;
            self.view.frames_per_pixel = (span / f64::from(width)).max(MIN_FRAMES_PER_PIXEL);
            let visible = f64::from(width) * self.view.frames_per_pixel;
            self.view.start = start as f64 - (visible - span) / 2.0;
            self.view.clamp(len, width);
        }
    }

    fn show_simple_menu(
        ui: &Ui,
        id: Id,
        pos: Pos2,
        items: &[MenuItem],
        theme: &Theme,
        open_pass: u64,
    ) -> (Option<usize>, bool) {
        if items.is_empty() {
            return (None, false);
        }
        let ctx = ui.ctx().clone();
        let layouts: Vec<text::TextLayout> = items
            .iter()
            .map(|item| {
                text::layout(
                    &ctx,
                    &item.label,
                    MENU_FONT,
                    Overflow::Ellipsis(250.0 - 2.0 * MENU_ITEM_PAD_X),
                )
            })
            .collect();
        let text_width = layouts
            .iter()
            .map(|layout| layout.size.x)
            .fold(0.0_f32, f32::max);
        let width = (text_width + 2.0 * MENU_ITEM_PAD_X).max(MENU_MIN_WIDTH - 2.0);
        let heights: Vec<f32> = items
            .iter()
            .zip(&layouts)
            .map(|(item, layout)| {
                layout.size.y + 2.0 * MENU_ITEM_PAD_Y + f32::from(u8::from(item.bordered))
            })
            .collect();
        let height = heights.iter().sum::<f32>() + 2.0 * (MENU_PADDING + 1.0);
        let screen = ctx.content_rect();
        let x = pos
            .x
            .min((screen.right() - width - 4.0).max(screen.left() + 4.0))
            .max(screen.left() + 4.0);
        let y = if pos.y + height > screen.bottom() {
            (pos.y - height).max(screen.top())
        } else {
            pos.y.max(screen.top())
        };
        let mut selected = None;
        let area = egui::Area::new(id.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x.round(), y.round()))
            .show(&ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let painter = ui.painter().clone();
                painter.rect_filled(
                    rect.expand(3.0),
                    CornerRadius::same(7),
                    theme.shadow.gamma_multiply(0.35),
                );
                painter.rect(
                    rect,
                    CornerRadius::same(4),
                    theme.ui_white,
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                let mut cursor_y = rect.top() + MENU_PADDING + 1.0;
                for (index, (item, layout)) in items.iter().zip(&layouts).enumerate() {
                    let item_height = heights[index];
                    let item_rect = Rect::from_min_size(
                        pos2(rect.left() + 1.0, cursor_y),
                        vec2(width - 2.0, item_height),
                    );
                    let response = ui.interact(item_rect, id.with(("item", index)), Sense::click());
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        painter.rect_filled(
                            item_rect,
                            0.0,
                            if item.dangerous {
                                theme.error_primary
                            } else {
                                theme.looks_secondary
                            },
                        );
                    }
                    if item.bordered {
                        painter.line_segment(
                            [
                                pos2(item_rect.left(), item_rect.top() + 0.5),
                                pos2(item_rect.right(), item_rect.top() + 0.5),
                            ],
                            Stroke::new(1.0, theme.ui_black_transparent),
                        );
                    }
                    let color = if response.hovered() {
                        Color32::WHITE
                    } else {
                        theme.text_primary
                    };
                    let top =
                        item_rect.top() + MENU_ITEM_PAD_Y + if item.bordered { 1.0 } else { 0.0 };
                    layout.paint(
                        &painter,
                        pos2(item_rect.left() + MENU_ITEM_PAD_X, top),
                        color,
                    );
                    if response.clicked() {
                        selected = Some(index);
                    }
                    cursor_y += item_height;
                }
            });
        let menu_rect = area.response.rect;
        let pass = ctx.cumulative_pass_nr();
        let mut close = selected.is_some();
        if pass > open_pass {
            let pressed_outside = ctx.input(|input| {
                input.pointer.any_click()
                    && input
                        .pointer
                        .interact_pos()
                        .map(|pos| !menu_rect.expand(2.0).contains(pos))
                        .unwrap_or(false)
            });
            if pressed_outside || ctx.input(|input| input.key_pressed(Key::Escape)) {
                close = true;
            }
        }
        (selected, close)
    }

    fn advanced_menu_ui(
        &mut self,
        ui: &mut Ui,
        ctx: &mut PanelContext,
        actions: &mut Vec<SoundAction>,
    ) -> bool {
        let Some(pos) = self.advanced_menu else {
            return false;
        };
        let theme = ctx.theme;
        let index = self.selected;
        let sound = index.and_then(|index| ctx.document.project().sounds.get(index).cloned());
        let timeline = ctx.document.project().timeline.clone();
        let ready_info = match (index, sound.as_ref()) {
            (Some(index), Some(sound)) => self
                .current_ready_for(index, sound)
                .map(|ready| (ready.clip.frame_count(), ready.clip.sample_rate())),
            _ => None,
        };
        let has_selection =
            ready_info.is_some_and(|(len, _)| self.normalized_selection(len).is_some());
        let wave_width = self.wave_width.max(1.0);
        let open_pass = self.advanced_menu_pass;
        let width = ADVANCED_MENU_WIDTH;
        let height = 283.0;
        let screen = ui.ctx().content_rect();
        let x = pos
            .x
            .min((screen.right() - width - 4.0).max(screen.left() + 4.0))
            .max(screen.left() + 4.0);
        let y = if pos.y + height > screen.bottom() - 4.0 {
            (pos.y - height).max(screen.top() + 4.0)
        } else {
            pos.y.max(screen.top() + 4.0)
        };
        let egui_ctx = ui.ctx().clone();
        let mut close = false;
        let area = egui::Area::new(Id::unique("sound-advanced-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x.round(), y.round()))
            .show(&egui_ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let painter = ui.painter().clone();
                painter.rect_filled(
                    rect.expand(3.0),
                    CornerRadius::same(7),
                    theme.shadow.gamma_multiply(0.35),
                );
                painter.rect(
                    rect,
                    CornerRadius::same(4),
                    theme.ui_white,
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                let left_x = rect.left() + 8.0;
                let left_w = 170.0;
                let right_x = left_x + left_w + 12.0;
                let right_w = rect.right() - 8.0 - right_x;
                let mut y = rect.top() + 8.0;
                for (label, id) in [
                    ("Beat ruler", "sound-adv-beat-ruler"),
                    ("Snap to beats", "sound-adv-snap"),
                    ("Loop", "sound-adv-loop"),
                ] {
                    let row = Rect::from_min_size(pos2(left_x, y), vec2(left_w, 26.0));
                    let value = match id {
                        "sound-adv-beat-ruler" => self.show_beat_ruler,
                        "sound-adv-snap" => self.snap_beat,
                        _ => self.loop_preview,
                    };
                    if draw_checkbox_row(ui, row, label, value, theme, Id::unique(id)) {
                        match id {
                            "sound-adv-beat-ruler" => self.show_beat_ruler = !self.show_beat_ruler,
                            "sound-adv-snap" => self.snap_beat = !self.snap_beat,
                            _ => self.loop_preview = !self.loop_preview,
                        }
                    }
                    y += 26.0;
                }
                y += 4.0;
                painter.line_segment(
                    [pos2(left_x, y), pos2(left_x + left_w, y)],
                    Stroke::new(1.0, theme.ui_black_transparent),
                );
                y += 5.0;
                for (label, action, enabled, id) in [
                    ("Trim", SoundAction::Trim, has_selection, "sound-adv-trim"),
                    ("Cut", SoundAction::Cut, has_selection, "sound-adv-cut"),
                    (
                        "Normalize",
                        SoundAction::Normalize,
                        ready_info.is_some(),
                        "sound-adv-normalize",
                    ),
                    (
                        "Swap channels",
                        SoundAction::SwapChannels,
                        ready_info.is_some(),
                        "sound-adv-swap",
                    ),
                ] {
                    let row = Rect::from_min_size(pos2(left_x, y), vec2(left_w, 28.0));
                    if draw_action_row(ui, row, label, enabled, theme, Id::unique(id)) {
                        actions.push(action);
                        close = true;
                    }
                    y += 28.0;
                }
                y += 4.0;
                painter.line_segment(
                    [pos2(left_x, y), pos2(left_x + left_w, y)],
                    Stroke::new(1.0, theme.ui_black_transparent),
                );
                y += 5.0;
                for (label, id, is_fit_selection) in [
                    ("Fit all", "sound-adv-fit-all", false),
                    ("Fit selection", "sound-adv-fit-selection", true),
                ] {
                    let row = Rect::from_min_size(pos2(left_x, y), vec2(left_w, 28.0));
                    let enabled = ready_info.is_some() && (!is_fit_selection || has_selection);
                    if draw_action_row(ui, row, label, enabled, theme, Id::unique(id)) {
                        if let Some((len, _)) = ready_info {
                            if is_fit_selection {
                                self.fit_selection(len, wave_width);
                            } else {
                                self.view.fit(len, wave_width);
                            }
                        }
                    }
                    y += 28.0;
                }

                let mut y = rect.top() + 8.0;
                text::paint_aligned(
                    &painter,
                    pos2(right_x, y + 10.0),
                    Align2::LEFT_CENTER,
                    "Range (seconds)",
                    FONT_TINY.bold(),
                    theme.text_primary,
                );
                y += 20.0;
                for (label, field, id) in [
                    ("Start", RangeField::Start, "sound-adv-start"),
                    ("End", RangeField::End, "sound-adv-end"),
                    ("Length", RangeField::Length, "sound-adv-length"),
                ] {
                    let row = Rect::from_min_size(pos2(right_x, y), vec2(right_w, 34.0));
                    text::paint_aligned(
                        &painter,
                        pos2(row.left(), row.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FONT_BODY,
                        theme.text_primary,
                    );
                    let input_rect = Rect::from_min_size(
                        pos2(row.left() + 52.0, row.center().y - INPUT_HEIGHT / 2.0),
                        vec2(96.0, INPUT_HEIGHT),
                    );
                    let text = match field {
                        RangeField::Start => &mut self.range_start_text,
                        RangeField::End => &mut self.range_end_text,
                        RangeField::Length => &mut self.range_length_text,
                    };
                    let (submitted, _) =
                        draw_text_input(ui, theme, Id::unique(id), text, input_rect);
                    if submitted && let Some((len, rate)) = ready_info {
                        self.apply_range_field(field, len, rate, &timeline);
                    }
                    y += 34.0;
                }
                y += 4.0;
                painter.line_segment(
                    [pos2(right_x, y), pos2(right_x + right_w, y)],
                    Stroke::new(1.0, theme.ui_black_transparent),
                );
                y += 5.0;

                let gain_row = Rect::from_min_size(pos2(right_x, y), vec2(right_w, 34.0));
                let (submitted, clicked) = draw_labeled_input_row(
                    ui,
                    theme,
                    gain_row,
                    "Gain (dB)",
                    72.0,
                    &mut self.gain_text,
                    Id::unique("sound-adv-gain"),
                    "Apply",
                    Id::unique("sound-adv-gain-apply"),
                    ready_info.is_some(),
                );
                if submitted {
                    if let Some(value) = parse_number(&self.gain_text) {
                        self.gain_db = value.clamp(-120.0, 60.0);
                    }
                    self.gain_text = format!("{:.1}", self.gain_db);
                }
                if clicked {
                    if let Some(value) = parse_number(&self.gain_text) {
                        self.gain_db = value.clamp(-120.0, 60.0);
                    }
                    self.gain_text = format!("{:.1}", self.gain_db);
                    actions.push(SoundAction::Gain);
                    close = true;
                }
                y += 34.0;

                let channel_row = Rect::from_min_size(pos2(right_x, y), vec2(right_w, 34.0));
                text::paint_aligned(
                    &painter,
                    pos2(channel_row.left(), channel_row.center().y),
                    Align2::LEFT_CENTER,
                    "L / R (dB)",
                    FONT_BODY,
                    theme.text_primary,
                );
                let left_input = Rect::from_min_size(
                    pos2(
                        channel_row.left() + 72.0,
                        channel_row.center().y - INPUT_HEIGHT / 2.0,
                    ),
                    vec2(64.0, INPUT_HEIGHT),
                );
                let right_input = Rect::from_min_size(
                    pos2(left_input.right() + 4.0, left_input.top()),
                    vec2(64.0, INPUT_HEIGHT),
                );
                let (left_submit, _) = draw_text_input(
                    ui,
                    theme,
                    Id::unique("sound-adv-left-gain"),
                    &mut self.left_gain_text,
                    left_input,
                );
                let (right_submit, _) = draw_text_input(
                    ui,
                    theme,
                    Id::unique("sound-adv-right-gain"),
                    &mut self.right_gain_text,
                    right_input,
                );
                if left_submit || right_submit {
                    if let Some(value) = parse_number(&self.left_gain_text) {
                        self.left_gain_db = value.clamp(-120.0, 60.0);
                    }
                    if let Some(value) = parse_number(&self.right_gain_text) {
                        self.right_gain_db = value.clamp(-120.0, 60.0);
                    }
                    self.left_gain_text = format!("{:.1}", self.left_gain_db);
                    self.right_gain_text = format!("{:.1}", self.right_gain_db);
                }
                let channel_apply = Rect::from_center_size(
                    pos2(channel_row.right() - 25.0, channel_row.center().y),
                    vec2(50.0, 26.0),
                );
                if draw_small_button(
                    ui,
                    channel_apply,
                    "Apply",
                    ready_info.is_some(),
                    true,
                    theme,
                    Id::unique("sound-adv-channel-apply"),
                ) {
                    if let Some(value) = parse_number(&self.left_gain_text) {
                        self.left_gain_db = value.clamp(-120.0, 60.0);
                    }
                    if let Some(value) = parse_number(&self.right_gain_text) {
                        self.right_gain_db = value.clamp(-120.0, 60.0);
                    }
                    self.left_gain_text = format!("{:.1}", self.left_gain_db);
                    self.right_gain_text = format!("{:.1}", self.right_gain_db);
                    actions.push(SoundAction::ChannelGain);
                    close = true;
                }
                y += 34.0;

                let speed_row = Rect::from_min_size(pos2(right_x, y), vec2(right_w, 34.0));
                let (submitted, clicked) = draw_labeled_input_row(
                    ui,
                    theme,
                    speed_row,
                    "Speed",
                    72.0,
                    &mut self.speed_text,
                    Id::unique("sound-adv-speed"),
                    "Apply",
                    Id::unique("sound-adv-speed-apply"),
                    ready_info.is_some(),
                );
                if submitted {
                    if let Some(value) = parse_number(&self.speed_text) {
                        self.speed_factor = value.clamp(0.05, 20.0);
                    }
                    self.speed_text = format!("{:.2}", self.speed_factor);
                }
                if clicked {
                    if let Some(value) = parse_number(&self.speed_text) {
                        self.speed_factor = value.clamp(0.05, 20.0);
                    }
                    self.speed_text = format!("{:.2}", self.speed_factor);
                    actions.push(SoundAction::Speed);
                    close = true;
                }
                y += 34.0;

                let silence_row = Rect::from_min_size(pos2(right_x, y), vec2(right_w, 34.0));
                let (submitted, clicked) = draw_labeled_input_row(
                    ui,
                    theme,
                    silence_row,
                    "Silence (s)",
                    72.0,
                    &mut self.silence_text,
                    Id::unique("sound-adv-silence"),
                    "Insert",
                    Id::unique("sound-adv-silence-apply"),
                    ready_info.is_some(),
                );
                if submitted {
                    if let Some(value) = parse_number(&self.silence_text) {
                        self.insert_silence_seconds = value.clamp(0.0, 600.0);
                    }
                    self.silence_text = format!("{:.2}", self.insert_silence_seconds);
                }
                if clicked {
                    if let Some(value) = parse_number(&self.silence_text) {
                        self.insert_silence_seconds = value.clamp(0.0, 600.0);
                    }
                    self.silence_text = format!("{:.2}", self.insert_silence_seconds);
                    actions.push(SoundAction::InsertSilence);
                    close = true;
                }
            });
        let menu_rect = area.response.rect;
        let pass = egui_ctx.cumulative_pass_nr();
        if pass > open_pass {
            let pressed_outside = egui_ctx.input(|input| {
                input.pointer.any_click()
                    && input
                        .pointer
                        .interact_pos()
                        .map(|pos| !menu_rect.expand(2.0).contains(pos))
                        .unwrap_or(false)
            });
            if pressed_outside || egui_ctx.input(|input| input.key_pressed(Key::Escape)) {
                close = true;
            }
        }
        close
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
        let theme = ctx.theme;
        let panel_rect = ui.max_rect();
        let egui_ctx = ui.ctx().clone();
        let mut cancel = false;
        let mut confirm = false;
        egui::Area::new(Id::unique("sound-delete-modal"))
            .order(egui::Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&egui_ctx, |ui| {
                let (bg, _) = ui.allocate_exact_size(panel_rect.size(), Sense::click());
                let painter = ui.painter().clone();
                painter.rect_filled(bg, 0.0, theme.ui_modal_overlay);
                let modal = Rect::from_center_size(bg.center(), vec2(360.0, 150.0));
                painter.rect(
                    modal,
                    CornerRadius::same(8),
                    theme.ui_modal_background,
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(
                    &painter,
                    pos2(modal.left() + 16.0, modal.top() + 20.0),
                    Align2::LEFT_CENTER,
                    "Delete Sound",
                    FONT_BODY.bold(),
                    theme.ui_modal_foreground,
                );
                let message = if used {
                    format!(
                        "This sound is used as the project music. Deleting it will unset the music.\nDelete {name}?"
                    )
                } else {
                    format!("Delete {name}?")
                };
                let layout = text::layout(
                    &egui_ctx,
                    &message,
                    FONT_BODY,
                    Overflow::Wrap(modal.width() - 32.0),
                );
                layout.paint(
                    &painter,
                    pos2(modal.left() + 16.0, modal.top() + 40.0),
                    theme.ui_modal_foreground,
                );
                let button_h = 28.0;
                let delete_w = (text::measure_width(&egui_ctx, "Delete", FONT_BODY) + 24.0).max(64.0);
                let cancel_w = (text::measure_width(&egui_ctx, "Cancel", FONT_BODY) + 24.0).max(64.0);
                let button_y = modal.bottom() - 16.0 - button_h;
                let delete_rect = Rect::from_min_size(
                    pos2(modal.right() - 16.0 - delete_w, button_y),
                    vec2(delete_w, button_h),
                );
                let cancel_rect = Rect::from_min_size(
                    pos2(delete_rect.left() - 8.0 - cancel_w, button_y),
                    vec2(cancel_w, button_h),
                );
                if draw_small_button(
                    ui,
                    cancel_rect,
                    "Cancel",
                    true,
                    false,
                    theme,
                    Id::unique("sound-delete-cancel"),
                ) {
                    cancel = true;
                }
                if draw_small_button(
                    ui,
                    delete_rect,
                    "Delete",
                    true,
                    true,
                    theme,
                    Id::unique("sound-delete-confirm"),
                ) {
                    confirm = true;
                }
            });
        if egui_ctx.input(|input| input.key_pressed(Key::Escape)) {
            cancel = true;
        }
        if confirm {
            self.delete_sound(ctx.document, index);
        } else if cancel {
            self.pending_delete = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaveSide {
    Start,
    End,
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
        if self
            .pending_delete
            .is_some_and(|index| index >= sound_count)
        {
            self.pending_delete = None;
        }

        let rect = ui.max_rect();
        rw_gui::asset_list::draw_sound_wrapper(ui.painter(), rect, ctx.theme, rw_i18n::is_rtl());
        let left_width = rw_gui::asset_list::selector_width_for(
            ui.ctx(),
            rw_gui::asset_list::AssetKind::Sounds,
            rect.width(),
        );
        let list_rect = Rect::from_min_size(rect.min, vec2(left_width, rect.height()));
        let editor_rect =
            Rect::from_min_max(pos2(rect.left() + left_width + 1.0, rect.top()), rect.max);
        rw_gui::asset_list::draw_detail_border(ui.painter(), editor_rect, ctx.theme);

        let mut actions = Vec::new();
        let modal_open = self.pending_delete.is_some();
        let menu_open = self.advanced_menu.is_some() || self.list_menu.is_some();
        if !modal_open && !menu_open {
            actions.extend(consume_sound_keys(&egui_ctx));
        }
        if let Some((index, pos)) = self.list_ui(ui, list_rect, ctx, &mut actions) {
            self.list_menu = Some((index, pos));
            self.list_menu_pass = egui_ctx.cumulative_pass_nr();
            self.advanced_menu = None;
            release_advanced_focus(&egui_ctx);
        }
        self.editor_ui(ui, editor_rect, ctx, &mut actions);

        if let Some((index, pos)) = self.list_menu {
            let music = ctx.document.project().timeline.music == Some(index);
            let items = vec![
                MenuItem {
                    label: "duplicate".to_owned(),
                    dangerous: false,
                    bordered: false,
                },
                MenuItem {
                    label: if music {
                        "unset music".to_owned()
                    } else {
                        "set as music".to_owned()
                    },
                    dangerous: false,
                    bordered: false,
                },
                MenuItem {
                    label: "delete".to_owned(),
                    dangerous: true,
                    bordered: true,
                },
            ];
            let (clicked, close) = Self::show_simple_menu(
                ui,
                Id::unique("sound-list-menu"),
                pos,
                &items,
                ctx.theme,
                self.list_menu_pass,
            );
            if let Some(choice) = clicked {
                match choice {
                    0 => actions.push(SoundAction::Duplicate(index)),
                    1 => actions.push(SoundAction::ToggleMusic(index)),
                    2 => actions.push(SoundAction::Delete(index)),
                    _ => {}
                }
            }
            if clicked.is_some() || close {
                self.list_menu = None;
            }
        }
        if self.advanced_menu.is_some() && self.advanced_menu_ui(ui, ctx, &mut actions) {
            self.advanced_menu = None;
            release_advanced_focus(&egui_ctx);
        }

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
        if let Some(status) = status {
            ui.painter().rect_filled(strip, 0.0, ctx.theme.ui_tertiary);
            text::paint_aligned(
                ui.painter(),
                pos2(strip.left() + 8.0, strip.center().y),
                Align2::LEFT_CENTER,
                &status,
                FONT_TINY,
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
