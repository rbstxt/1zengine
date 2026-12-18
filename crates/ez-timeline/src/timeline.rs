use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
};

use egui::{Align2, Color32, Key, Mesh, PointerButton, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use ez_core::project::{BlockId, Lyric, Section};
use rw_theme::{Theme, text as rw_text};

const DEFAULT_LABEL_WIDTH: f32 = 128.0;
const MIN_LABEL_WIDTH: f32 = 56.0;
const MAX_LABEL_WIDTH: f32 = 280.0;
const LABEL_SPLITTER_WIDTH: f32 = 6.0;
const SCROLLBAR_WIDTH: f32 = 8.0;
const RULER_HEIGHT: f32 = 24.0;
const SECTION_HEIGHT: f32 = 18.0;
const WAVE_HEIGHT: f32 = 56.0;
const ROW_HEIGHT: f32 = 24.0;
const KEYFRAME_HIT_HALF_WIDTH: f32 = 5.0;
const SHORT_RANGE_HIT_WIDTH: f32 = 30.0;
const MIN_RANGE_BEATS: f64 = 1.0 / 64.0;
const MIN_PIXELS_PER_BEAT: f64 = 2.0;
const MAX_PIXELS_PER_BEAT: f64 = 400.0;
const DEFAULT_PIXELS_PER_BEAT: f64 = 48.0;
const WAVE_CHUNK_COLUMNS: usize = 128;

/// タイムラインの行が対応する引数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrackId {
    pub block: BlockId,
    /// `Builtin::params` の添字。
    pub param: usize,
}

/// タイムラインに出す時間範囲。
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: TrackId,
    pub label: String,
    /// 折りたたみできる関数の名前。同じ名前が続く行を1つにまとめる。
    pub group: Option<String>,
    pub color: Color32,
    pub start: f64,
    pub end: f64,
    /// 範囲が確定しているか。false の行は、これから範囲を作る場所としてだけ出す。
    pub has_range: bool,
    /// 範囲が実行時の式で決まり、キーフレームにできない。
    pub expression_range: bool,
    pub editable: bool,
    pub selected: bool,
    /// 選んだ行に薄く重ねるだけの行。自分の行は持たず、押すと選ばれる。
    pub faint: bool,
}

/// 拍と画面横位置の変換。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatTransform {
    pub origin_x: f32,
    pub view_start: f64,
    pub pixels_per_beat: f64,
}

impl BeatTransform {
    pub fn beat_to_x(self, beat: f64) -> f32 {
        (f64::from(self.origin_x) + (beat - self.view_start) * self.pixels_per_beat) as f32
    }

    pub fn x_to_beat(self, x: f32) -> f64 {
        self.view_start + (f64::from(x) - f64::from(self.origin_x)) / self.pixels_per_beat
    }
}

/// 拍の 1/1、1/2、1/3、1/4、1/8 のうち一番近い位置に吸着する。
pub fn snap_beat(beat: f64) -> f64 {
    let mut best = beat.round();
    let mut best_diff = (best - beat).abs();
    for denominator in [2.0, 3.0, 4.0, 8.0] {
        let candidate = (beat * denominator).round() / denominator;
        let diff = (candidate - beat).abs();
        if diff + 1e-12 < best_diff {
            best = candidate;
            best_diff = diff;
        }
    }
    best
}

/// タイムラインへの入力。所有権はアプリ側に残る。
pub struct TimelineInput<'a> {
    /// 作品の終わりの拍。
    pub end: f64,
    /// 左へスクロールできる拍。曲の前奏に合わせて0拍より前へ広げられる。
    pub min_view_beat: f64,
    /// シークできる最も早い拍。0秒が0拍より前にある作品では負になる。
    pub min_seek_beat: f64,
    pub tracks: &'a [Track],
    pub sections: &'a [Section],
    pub lyrics: &'a [Lyric],
    pub sync: &'a [f64],
    /// 1 チャンネルか 2 チャンネル。各値はその列の最小と最大。表示に必要な部分だけでよい。
    pub waveform: &'a [&'a [(f32, f32)]],
    /// 波形の最初の列が始まる拍。負なら0拍より前から音がある。
    pub waveform_start: f64,
    /// 波形1列の幅（拍）。
    pub waveform_step: f64,
    pub playback_beat: f64,
    pub playing: bool,
    /// 表示用の曲の速さ。拍と秒の換算はアプリ側で行う。
    pub bpm: f64,
    /// 0拍の秒。目盛りの秒はこの値から数える。
    pub offset: f64,
    /// 範囲を作成中の引数。`Some` の間は 2 回クリックで範囲を作る。
    pub pending: Option<TrackId>,
    /// このフレームだけ、行と範囲が見える位置まで移動する引数。
    pub reveal: Option<TrackId>,
}

impl<'a> TimelineInput<'a> {
    pub fn new(end: f64, tracks: &'a [Track]) -> Self {
        Self {
            end,
            min_view_beat: -4.0,
            min_seek_beat: 0.0,
            tracks,
            sections: &[],
            lyrics: &[],
            sync: &[],
            waveform: &[],
            waveform_start: 0.0,
            waveform_step: 1.0,
            playback_beat: 0.0,
            playing: false,
            bpm: 120.0,
            offset: 0.0,
            pending: None,
            reveal: None,
        }
    }
}

/// タイムラインの操作。`Dragged` はドラッグ途中、`Committed` は元に戻す単位。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimelineEvent {
    Seek {
        beat: f64,
    },
    /// 行を押した。選択が変わるときだけ出す。
    TrackSelected {
        id: TrackId,
    },
    TrackDragged {
        id: TrackId,
        start: f64,
        end: f64,
    },
    TrackCommitted {
        id: TrackId,
        start: f64,
        end: f64,
    },
    /// Esc で取り消したドラッグ。`start` と `end` はドラッグ前の値。
    TrackCancelled {
        id: TrackId,
        start: f64,
        end: f64,
    },
    RangeCreated {
        id: TrackId,
        start: f64,
        end: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragTarget {
    Start,
    End,
    Move,
}

#[derive(Clone, Copy, Debug)]
struct TrackDrag {
    id: TrackId,
    target: DragTarget,
    grab_offset: f64,
    original_start: f64,
    original_end: f64,
    current_start: f64,
    current_end: f64,
}

#[derive(Clone, Copy, Debug)]
struct CreationPress {
    pos: Pos2,
    id: TrackId,
}

#[derive(Clone, Copy, Debug)]
struct ScrollbarDrag {
    thumb_offset: f32,
}

#[derive(Clone, Debug)]
struct WaveformChunk {
    min_x: f32,
    max_x: f32,
    mesh: Mesh,
}

#[derive(Clone, Debug)]
struct WaveformCache {
    key: u64,
    channels: Vec<Vec<WaveformChunk>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowEntry {
    /// `tracks[start]` から続く同じ関数の行をまとめる見出し。
    Group {
        start: usize,
    },
    Track {
        index: usize,
        indented: bool,
    },
}

fn layout_rows(tracks: &[Track], collapsed: &HashSet<String>) -> Vec<RowEntry> {
    let mut rows = Vec::new();
    let mut index = 0;
    while index < tracks.len() {
        if tracks[index].faint {
            index += 1;
            continue;
        }
        let Some(group) = tracks[index].group.as_deref() else {
            rows.push(RowEntry::Track {
                index,
                indented: false,
            });
            index += 1;
            continue;
        };
        let start = index;
        let mut end = index + 1;
        while end < tracks.len() && tracks[end].group.as_deref() == Some(group) {
            end += 1;
        }
        rows.push(RowEntry::Group { start });
        if !collapsed.contains(group) {
            for (track_index, track) in tracks.iter().enumerate().take(end).skip(start) {
                if track.faint {
                    continue;
                }
                rows.push(RowEntry::Track {
                    index: track_index,
                    indented: true,
                });
            }
        }
        index = end;
    }
    rows
}

/// 表示位置、ドラッグ、波形の Mesh を保持する状態。
pub struct TimelineState {
    view_start: f64,
    pixels_per_beat: f64,
    row_scroll: f32,
    label_width: f32,
    label_width_drag: bool,
    drag: Option<TrackDrag>,
    seeking: bool,
    creation_press: Option<CreationPress>,
    creation_first: Option<(TrackId, f64)>,
    scrollbar_drag: Option<ScrollbarDrag>,
    waveform_cache: Option<WaveformCache>,
    collapsed_groups: HashSet<String>,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            view_start: 0.0,
            pixels_per_beat: DEFAULT_PIXELS_PER_BEAT,
            row_scroll: 0.0,
            label_width: DEFAULT_LABEL_WIDTH,
            label_width_drag: false,
            drag: None,
            seeking: false,
            creation_press: None,
            creation_first: None,
            scrollbar_drag: None,
            waveform_cache: None,
            collapsed_groups: HashSet::new(),
        }
    }
}

impl TimelineState {
    pub fn view_start(&self) -> f64 {
        self.view_start
    }

    pub fn pixels_per_beat(&self) -> f64 {
        self.pixels_per_beat
    }

    pub fn label_width(&self) -> f32 {
        self.label_width
    }

    /// ルーラーを押して再生位置を動かしている間は true。
    pub fn is_seeking(&self) -> bool {
        self.seeking
    }

    pub fn set_label_width(&mut self, width: f32) {
        self.label_width = width.clamp(MIN_LABEL_WIDTH, MAX_LABEL_WIDTH);
    }

    pub fn set_view(&mut self, view_start: f64, pixels_per_beat: f64) {
        self.view_start = view_start;
        self.pixels_per_beat = pixels_per_beat.clamp(MIN_PIXELS_PER_BEAT, MAX_PIXELS_PER_BEAT);
    }

    fn clamp_view(&mut self, end: f64, min_view_beat: f64, visible_beats: f64) {
        let lower = min_view_beat.min(-4.0);
        // 終わりが画面の中央より右へ行かない位置で止める。
        let upper = (end.max(0.0) - visible_beats * 0.5).max(lower);
        self.view_start = self.view_start.clamp(lower, upper);
    }
}

#[derive(Clone, Copy)]
struct ViewBounds {
    end: f64,
    min_start: f64,
}

fn show_section_strip(input: &TimelineInput<'_>) -> bool {
    !input.sections.is_empty() || !input.lyrics.is_empty()
}

fn show_wave_strip(input: &TimelineInput<'_>) -> bool {
    !input.waveform.is_empty() || !input.sync.is_empty()
}

fn header_height(input: &TimelineInput<'_>) -> f32 {
    RULER_HEIGHT
        + if show_section_strip(input) {
            SECTION_HEIGHT
        } else {
            0.0
        }
        + if show_wave_strip(input) {
            WAVE_HEIGHT
        } else {
            0.0
        }
}

/// egui のタイムラインウィジェット。
pub struct Timeline<'a> {
    input: TimelineInput<'a>,
    theme: &'a Theme,
    height: Option<f32>,
}

impl<'a> Timeline<'a> {
    pub fn new(input: TimelineInput<'a>, theme: &'a Theme) -> Self {
        Self {
            input,
            theme,
            height: None,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn show(self, ui: &mut Ui, state: &mut TimelineState) -> Vec<TimelineEvent> {
        let mut events = Vec::new();
        let input = self.input;
        let available = ui.available_size();
        let width = available.x.max(240.0);
        let height = self.height.unwrap_or(220.0).min(available.y).max(120.0);
        // ドラッグ部品の割り当てでEscが消費される前に、入力を読み切っておく。
        let (pointer, pressed, released, down, zoom_delta, wheel, modifiers, escape) =
            ui.input(|i| {
                (
                    i.pointer.interact_pos(),
                    i.pointer.button_pressed(PointerButton::Primary),
                    i.pointer.button_released(PointerButton::Primary),
                    i.pointer.button_down(PointerButton::Primary),
                    i.zoom_delta(),
                    i.smooth_scroll_delta(),
                    i.modifiers,
                    i.key_pressed(Key::Escape),
                )
            });
        let (rect, response) =
            ui.allocate_exact_size(vec2(width, height), egui::Sense::click_and_drag());
        if rect.width() < state.label_width + SCROLLBAR_WIDTH + 40.0 {
            return events;
        }

        let time_left = rect.left() + state.label_width;
        let time_right = rect.right() - SCROLLBAR_WIDTH;
        let time_rect =
            Rect::from_min_max(pos2(time_left, rect.top()), pos2(time_right, rect.bottom()));
        let ruler_rect =
            Rect::from_min_max(time_rect.min, pos2(time_right, rect.top() + RULER_HEIGHT));
        let section_height = if show_section_strip(&input) {
            SECTION_HEIGHT
        } else {
            0.0
        };
        let wave_height = if show_wave_strip(&input) {
            WAVE_HEIGHT
        } else {
            0.0
        };
        let section_rect = Rect::from_min_max(
            pos2(time_left, ruler_rect.bottom()),
            pos2(time_right, ruler_rect.bottom() + section_height),
        );
        let wave_rect = Rect::from_min_max(
            pos2(time_left, section_rect.bottom()),
            pos2(time_right, section_rect.bottom() + wave_height),
        );
        let body_rect = Rect::from_min_max(
            pos2(rect.left(), rect.top() + header_height(&input)),
            rect.max,
        );
        let time_body_rect = Rect::from_min_max(
            pos2(time_left, body_rect.top()),
            pos2(time_right, body_rect.bottom()),
        );

        let min_view_beat = input.min_view_beat.min(input.min_seek_beat);
        state.clamp_view(
            input.end,
            min_view_beat,
            f64::from(time_rect.width()) / state.pixels_per_beat,
        );
        if let Some(id) = input.reveal
            && let Some(track) = input.tracks.iter().find(|track| track.id == id)
            && let Some(group) = &track.group
        {
            state.collapsed_groups.remove(group);
        }
        let rows = layout_rows(input.tracks, &state.collapsed_groups);
        let rows_height = rows.len() as f32 * ROW_HEIGHT;
        let max_scroll = (rows_height - body_rect.height()).max(0.0);
        state.row_scroll = state.row_scroll.clamp(0.0, max_scroll);
        if input.playing {
            follow_playback(state, input.playback_beat, time_rect.width());
        }

        if let Some(id) = input.reveal {
            reveal_track(
                state,
                input.tracks,
                &rows,
                id,
                body_rect.height(),
                time_rect.width(),
                ViewBounds {
                    end: input.end,
                    min_start: min_view_beat,
                },
            );
        }

        if state
            .creation_first
            .is_some_and(|(id, _)| Some(id) != input.pending)
        {
            state.creation_first = None;
            state.creation_press = None;
        }

        // 自分が押されたときだけ操作を始める。ほかの部品のドラッグや上に重なった窓・メニューでは始めない。
        let own_press = pressed
            && (ui.ctx().dragged_id() == Some(response.id)
                || response.drag_started()
                || response.is_pointer_button_down_on());
        let inside = response.hovered();
        let over_label_splitter = pointer
            .is_some_and(|pos| inside && (pos.x - time_left).abs() <= LABEL_SPLITTER_WIDTH / 2.0);
        if over_label_splitter || state.label_width_drag {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }

        // Escはeguiのドラッグ取り消しとして消費されることがある。押下の消失やドラッグの停止で気づく。
        // ドラッグIDの不一致は、eguiのドラッグ開始前にも起きるため取り消しにはしない。
        let drag_cancelled =
            state.drag.is_some() && !released && (!down || response.drag_stopped());
        if escape || drag_cancelled {
            cancel_interactions(state, &mut events);
        }

        if inside && state.drag.is_none() && !state.label_width_drag {
            if zoom_delta != 1.0 {
                if let Some(pointer) = pointer {
                    let x = pointer.x.clamp(time_left, time_right);
                    zoom_at(state, x, time_left, zoom_delta);
                }
            } else if wheel != egui::Vec2::ZERO {
                let horizontal = if modifiers.shift {
                    wheel.x + wheel.y
                } else {
                    wheel.x
                };
                let vertical = if modifiers.shift { 0.0 } else { wheel.y };
                if horizontal != 0.0 {
                    state.view_start -= f64::from(horizontal) / state.pixels_per_beat;
                    state.clamp_view(
                        input.end,
                        min_view_beat,
                        f64::from(time_right - time_left) / state.pixels_per_beat,
                    );
                }
                if vertical != 0.0 {
                    state.row_scroll = (state.row_scroll - vertical).clamp(0.0, max_scroll);
                }
            }
            if zoom_delta != 1.0 || wheel != egui::Vec2::ZERO {
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }

        let transform = BeatTransform {
            origin_x: time_left,
            view_start: state.view_start,
            pixels_per_beat: state.pixels_per_beat,
        };

        if own_press
            && inside
            && let Some(pos) = pointer
        {
            if over_label_splitter {
                state.label_width_drag = true;
            } else if let Some(drag) =
                scrollbar_press(state, pos, body_rect, max_scroll, rows_height)
            {
                state.scrollbar_drag = Some(drag);
            } else if ruler_rect.contains(pos) {
                state.seeking = true;
            } else if body_rect.contains(pos) {
                let row = ((pos.y - body_rect.top() + state.row_scroll) / ROW_HEIGHT).floor();
                let entry = if row >= 0.0 {
                    rows.get(row as usize).copied()
                } else {
                    None
                };
                match entry {
                    Some(RowEntry::Group { start }) => {
                        if let Some(group) = input.tracks[start].group.clone()
                            && !state.collapsed_groups.remove(&group)
                        {
                            state.collapsed_groups.insert(group);
                        }
                    }
                    Some(RowEntry::Track {
                        index: track_index, ..
                    }) => {
                        let row_track = input.tracks.get(track_index);
                        let main_hit = row_track.is_some_and(|track| {
                            track.has_range
                                && hit_range(
                                    pos.x,
                                    transform.beat_to_x(track.start),
                                    transform.beat_to_x(track.end),
                                )
                                .is_some()
                        });
                        let faint_hit = if main_hit {
                            None
                        } else {
                            input.tracks.iter().find(|track| {
                                track.faint
                                    && track.has_range
                                    && hit_range(
                                        pos.x,
                                        transform.beat_to_x(track.start),
                                        transform.beat_to_x(track.end),
                                    )
                                    .is_some()
                            })
                        };
                        if let Some(track) = faint_hit {
                            events.push(TimelineEvent::TrackSelected { id: track.id });
                        } else {
                            if let Some(track) = row_track {
                                events.push(TimelineEvent::TrackSelected { id: track.id });
                            }
                            let creation_track = row_track.filter(|track| {
                                Some(track.id) == input.pending
                                    || (input.pending.is_none()
                                        && !track.has_range
                                        && track.editable)
                            });
                            if let Some(track) = creation_track {
                                state.creation_press = Some(CreationPress { pos, id: track.id });
                            } else if let Some((track, target, grab_offset)) = hit_track(
                                input.tracks,
                                &rows,
                                pos,
                                transform,
                                body_rect.top(),
                                state.row_scroll,
                            ) && track.editable
                            {
                                state.drag = Some(TrackDrag {
                                    id: track.id,
                                    target,
                                    grab_offset,
                                    original_start: track.start,
                                    original_end: track.end,
                                    current_start: track.start,
                                    current_end: track.end,
                                });
                            }
                        }
                    }
                    None => {}
                }
            }
        }

        if down {
            if state.label_width_drag
                && let Some(pos) = pointer
            {
                state.set_label_width(pos.x - rect.left());
            }
            if state.seeking
                && let Some(pos) = pointer
            {
                events.push(TimelineEvent::Seek {
                    beat: transform.x_to_beat(pos.x).max(input.min_seek_beat),
                });
            }
            if let Some(drag) = state.scrollbar_drag {
                update_scrollbar(state, drag, pointer, body_rect, max_scroll, rows_height);
            }
            if let Some(pos) = pointer {
                update_track_drag(state, pos.x, transform, modifiers.alt, &mut events);
            }
        }

        if released {
            state.label_width_drag = false;
            state.seeking = false;
            state.scrollbar_drag = None;
            if let Some(drag) = state.drag.take()
                && (different(drag.current_start, drag.original_start)
                    || different(drag.current_end, drag.original_end))
            {
                events.push(TimelineEvent::TrackCommitted {
                    id: drag.id,
                    start: drag.current_start,
                    end: drag.current_end,
                });
            }
            if let Some(press) = state.creation_press.take()
                && let Some(pos) = pointer
                && (pos - press.pos).length() <= 6.0
                && time_body_rect.contains(pos)
            {
                creation_click(
                    state,
                    press.id,
                    transform.x_to_beat(pos.x),
                    modifiers.alt,
                    &mut events,
                );
            }
        }

        paint_timeline(
            ui,
            rect,
            time_left,
            time_right,
            ruler_rect,
            section_rect,
            wave_rect,
            body_rect,
            transform,
            &input,
            &rows,
            state,
            self.theme,
            pointer,
            modifiers.alt,
        );

        events
    }
}

fn different(a: f64, b: f64) -> bool {
    (a - b).abs() > 1e-9
}

fn cancel_interactions(state: &mut TimelineState, events: &mut Vec<TimelineEvent>) {
    state.seeking = false;
    state.scrollbar_drag = None;
    state.creation_press = None;
    state.creation_first = None;
    if let Some(drag) = state.drag.take()
        && (different(drag.current_start, drag.original_start)
            || different(drag.current_end, drag.original_end))
    {
        events.push(TimelineEvent::TrackCancelled {
            id: drag.id,
            start: drag.original_start,
            end: drag.original_end,
        });
    }
}

fn follow_playback(state: &mut TimelineState, beat: f64, width: f32) {
    let width = f64::from(width).max(1.0);
    let x = (beat - state.view_start) * state.pixels_per_beat;
    let right_margin = width * 0.22;
    if x > width - right_margin {
        state.view_start = beat - (width - right_margin) / state.pixels_per_beat;
    } else if x < 0.0 {
        state.view_start = beat - width * 0.12 / state.pixels_per_beat;
    }
}

fn reveal_track(
    state: &mut TimelineState,
    tracks: &[Track],
    rows: &[RowEntry],
    id: TrackId,
    row_viewport_height: f32,
    time_viewport_width: f32,
    view: ViewBounds,
) {
    let Some(track_index) = tracks.iter().position(|track| track.id == id) else {
        return;
    };
    if let Some(row_index) = rows
        .iter()
        .position(|entry| matches!(entry, RowEntry::Track { index, .. } if *index == track_index))
    {
        let top = row_index as f32 * ROW_HEIGHT;
        let bottom = top + ROW_HEIGHT;
        if top < state.row_scroll {
            state.row_scroll = top;
        } else if bottom > state.row_scroll + row_viewport_height {
            state.row_scroll = (bottom - row_viewport_height).max(0.0);
        }
    }

    let track = &tracks[track_index];
    if !track.has_range {
        return;
    }
    let width = f64::from(time_viewport_width).max(1.0);
    let length = (track.end - track.start).max(MIN_RANGE_BEATS);
    let usable = (width - 48.0).max(24.0);
    if length * state.pixels_per_beat > usable {
        state.pixels_per_beat = (usable / length).clamp(MIN_PIXELS_PER_BEAT, state.pixels_per_beat);
    }
    let center = (track.start + track.end) / 2.0;
    state.view_start = center - width / state.pixels_per_beat / 2.0;
    state.clamp_view(view.end, view.min_start, width / state.pixels_per_beat);
}

fn zoom_at(state: &mut TimelineState, pointer_x: f32, origin_x: f32, zoom: f32) {
    let old = BeatTransform {
        origin_x,
        view_start: state.view_start,
        pixels_per_beat: state.pixels_per_beat,
    };
    let anchor = old.x_to_beat(pointer_x);
    state.pixels_per_beat =
        (state.pixels_per_beat * f64::from(zoom)).clamp(MIN_PIXELS_PER_BEAT, MAX_PIXELS_PER_BEAT);
    state.view_start =
        anchor - (f64::from(pointer_x) - f64::from(origin_x)) / state.pixels_per_beat;
}

fn hit_range(x: f32, start_x: f32, end_x: f32) -> Option<DragTarget> {
    let left = start_x.min(end_x);
    let right = start_x.max(end_x);
    if right - left >= SHORT_RANGE_HIT_WIDTH {
        if (x - left).abs() <= KEYFRAME_HIT_HALF_WIDTH {
            return Some(DragTarget::Start);
        }
        if (x - right).abs() <= KEYFRAME_HIT_HALF_WIDTH {
            return Some(DragTarget::End);
        }
        if x > left && x < right {
            return Some(DragTarget::Move);
        }
        return None;
    }

    let center = (left + right) / 2.0;
    let hit_left = center - SHORT_RANGE_HIT_WIDTH / 2.0;
    let hit_right = center + SHORT_RANGE_HIT_WIDTH / 2.0;
    if x < hit_left || x > hit_right {
        return None;
    }
    let third = SHORT_RANGE_HIT_WIDTH / 3.0;
    if x < hit_left + third {
        Some(DragTarget::Start)
    } else if x < hit_left + third * 2.0 {
        Some(DragTarget::Move)
    } else {
        Some(DragTarget::End)
    }
}

fn hit_track<'a>(
    tracks: &'a [Track],
    rows: &[RowEntry],
    pos: Pos2,
    transform: BeatTransform,
    body_top: f32,
    row_scroll: f32,
) -> Option<(&'a Track, DragTarget, f64)> {
    let row = ((pos.y - body_top + row_scroll) / ROW_HEIGHT).floor();
    if row < 0.0 {
        return None;
    }
    let Some(RowEntry::Track {
        index: track_index, ..
    }) = rows.get(row as usize).copied()
    else {
        return None;
    };
    let track = tracks.get(track_index)?;
    if !track.has_range {
        return None;
    }
    let start_x = transform.beat_to_x(track.start);
    let end_x = transform.beat_to_x(track.end);
    let target = hit_range(pos.x, start_x, end_x)?;
    let grab_offset = transform.x_to_beat(pos.x) - track.start;
    Some((track, target, grab_offset))
}

fn snapped_or_plain(beat: f64, disable_snap: bool) -> f64 {
    if disable_snap { beat } else { snap_beat(beat) }
}

fn update_track_drag(
    state: &mut TimelineState,
    x: f32,
    transform: BeatTransform,
    disable_snap: bool,
    events: &mut Vec<TimelineEvent>,
) {
    let Some(drag) = state.drag.as_mut() else {
        return;
    };
    let raw_beat = transform.x_to_beat(x);
    let beat = snapped_or_plain(raw_beat, disable_snap);
    let before_start = drag.current_start;
    let before_end = drag.current_end;
    let original_len = (drag.original_end - drag.original_start).max(MIN_RANGE_BEATS);
    match drag.target {
        DragTarget::Start => {
            drag.current_start = beat.min(drag.current_end - MIN_RANGE_BEATS);
        }
        DragTarget::End => {
            drag.current_end = beat.max(drag.current_start + MIN_RANGE_BEATS);
        }
        DragTarget::Move => {
            let moved = raw_beat - drag.grab_offset;
            drag.current_start = if disable_snap {
                moved
            } else {
                snap_beat(moved)
            };
            drag.current_end = drag.current_start + original_len;
        }
    }
    let id = drag.id;
    let start = drag.current_start;
    let end = drag.current_end;
    let changed = different(start, before_start) || different(end, before_end);
    if changed {
        events.push(TimelineEvent::TrackDragged { id, start, end });
    }
}

fn creation_click(
    state: &mut TimelineState,
    id: TrackId,
    beat: f64,
    disable_snap: bool,
    events: &mut Vec<TimelineEvent>,
) {
    let beat = snapped_or_plain(beat, disable_snap);
    if let Some((first_id, first)) = state.creation_first {
        if first_id != id {
            state.creation_first = Some((id, beat));
            return;
        }
        state.creation_first = None;
        let start = first.min(beat);
        let end = first.max(beat);
        let end = if end - start < MIN_RANGE_BEATS {
            start + MIN_RANGE_BEATS
        } else {
            end
        };
        events.push(TimelineEvent::RangeCreated { id, start, end });
    } else {
        state.creation_first = Some((id, beat));
    }
}

fn scrollbar_press(
    state: &TimelineState,
    pos: Pos2,
    body_rect: Rect,
    max_scroll: f32,
    rows_height: f32,
) -> Option<ScrollbarDrag> {
    if max_scroll <= 0.0 || pos.x < body_rect.right() - 14.0 || !body_rect.contains(pos) {
        return None;
    }
    let (_, thumb) = scrollbar_rects(body_rect, max_scroll, rows_height, state.row_scroll);
    if thumb.contains(pos) {
        Some(ScrollbarDrag {
            thumb_offset: pos.y - thumb.top(),
        })
    } else {
        Some(ScrollbarDrag {
            thumb_offset: thumb.height() / 2.0,
        })
    }
}

fn update_scrollbar(
    state: &mut TimelineState,
    drag: ScrollbarDrag,
    pointer: Option<Pos2>,
    body_rect: Rect,
    max_scroll: f32,
    rows_height: f32,
) {
    if max_scroll <= 0.0 {
        return;
    }
    let Some(pos) = pointer else {
        return;
    };
    let (_, thumb) = scrollbar_rects(body_rect, max_scroll, rows_height, state.row_scroll);
    let movable = (body_rect.height() - thumb.height()).max(1.0);
    let top = pos.y - drag.thumb_offset - body_rect.top();
    state.row_scroll = (top / movable * max_scroll).clamp(0.0, max_scroll);
}

fn scrollbar_rects(
    body_rect: Rect,
    max_scroll: f32,
    rows_height: f32,
    scroll: f32,
) -> (Rect, Rect) {
    let trough = Rect::from_min_max(
        pos2(body_rect.right() - SCROLLBAR_WIDTH, body_rect.top()),
        body_rect.max,
    );
    let visible_ratio = if rows_height > 0.0 {
        (body_rect.height() / rows_height).clamp(0.05, 1.0)
    } else {
        1.0
    };
    let thumb_height = (body_rect.height() * visible_ratio).max(18.0);
    let movable = (body_rect.height() - thumb_height).max(1.0);
    let ratio = if max_scroll > 0.0 {
        scroll / max_scroll
    } else {
        0.0
    };
    let top = body_rect.top() + ratio * movable;
    (
        trough,
        Rect::from_min_size(
            pos2(trough.left(), top),
            vec2(SCROLLBAR_WIDTH, thumb_height),
        ),
    )
}

#[expect(clippy::too_many_arguments)]
fn paint_timeline(
    ui: &Ui,
    rect: Rect,
    time_left: f32,
    time_right: f32,
    ruler_rect: Rect,
    section_rect: Rect,
    wave_rect: Rect,
    body_rect: Rect,
    transform: BeatTransform,
    input: &TimelineInput<'_>,
    rows: &[RowEntry],
    state: &mut TimelineState,
    theme: &Theme,
    pointer: Option<Pos2>,
    disable_snap: bool,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme.assets_background);
    painter.rect_filled(
        Rect::from_min_max(rect.min, pos2(rect.right(), body_rect.top())),
        0.0,
        theme.ui_primary,
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(rect.left(), body_rect.top()),
            pos2(time_left, rect.bottom()),
        ),
        0.0,
        theme.ui_secondary,
    );

    paint_sections(&painter, section_rect, transform, input.sections, theme);
    paint_waveform(&painter, wave_rect, transform, input, state, theme);
    paint_ruler(
        &painter,
        ruler_rect,
        transform,
        input.end,
        input.bpm,
        input.offset,
        theme,
    );
    let header_font = rw_text::TextStyle::gui(10.0);
    rw_text::paint_aligned(
        &painter,
        pos2(rect.left() + 6.0, ruler_rect.center().y),
        Align2::LEFT_CENTER,
        "beats",
        header_font,
        theme.text_primary_transparent,
    );
    if show_section_strip(input) {
        rw_text::paint_aligned(
            &painter,
            pos2(rect.left() + 6.0, section_rect.center().y),
            Align2::LEFT_CENTER,
            "Section",
            header_font,
            theme.text_primary_transparent,
        );
    }
    paint_body_grid(
        &painter,
        Rect::from_min_max(
            pos2(time_left, body_rect.top()),
            pos2(time_right, body_rect.bottom()),
        ),
        transform,
        input.end,
        theme,
    );
    let bpm_label = format!("{} BPM", input.bpm);
    let bpm_width =
        rw_text::measure_width(painter.ctx(), &bpm_label, rw_text::TextStyle::gui(10.0)) + 12.0;
    let bpm_left = (ruler_rect.right() - bpm_width).max(ruler_rect.left());
    let bpm_rect = Rect::from_min_max(pos2(bpm_left, ruler_rect.top()), ruler_rect.max);
    painter.rect_filled(bpm_rect, 0.0, theme.ui_secondary);
    painter.line_segment(
        [bpm_rect.left_top(), bpm_rect.left_bottom()],
        Stroke::new(1.0, theme.ui_black_transparent),
    );
    rw_text::paint_aligned(
        &painter,
        pos2(ruler_rect.right() - 5.0, ruler_rect.center().y),
        Align2::RIGHT_CENTER,
        bpm_label,
        rw_text::TextStyle::gui(10.0),
        theme.text_primary_transparent,
    );
    paint_marks(&painter, section_rect, wave_rect, transform, input, theme);
    paint_rows(
        &painter,
        body_rect,
        time_left,
        time_right,
        transform,
        input.tracks,
        rows,
        state,
        theme,
    );
    paint_pending(
        &painter,
        body_rect,
        transform,
        input.tracks,
        rows,
        state.row_scroll,
        input.pending,
        state.creation_first,
        pointer,
        disable_snap,
        theme,
    );
    paint_playback(
        &painter,
        rect,
        time_left,
        time_right,
        transform,
        input.playback_beat,
        theme,
    );
    paint_scrollbar(
        &painter,
        body_rect,
        rows.len() as f32 * ROW_HEIGHT,
        state.row_scroll,
        theme,
    );

    painter.line_segment(
        [pos2(time_left, rect.top()), pos2(time_left, rect.bottom())],
        Stroke::new(1.0, theme.ui_black_transparent),
    );
}

fn paint_body_grid(
    painter: &egui::Painter,
    rect: Rect,
    transform: BeatTransform,
    end: f64,
    theme: &Theme,
) {
    let step = label_step(transform.pixels_per_beat);
    let first = (transform.view_start / step).floor() as i64 - 1;
    let visible_beats = f64::from(rect.width()) / transform.pixels_per_beat;
    let last = ((transform.view_start + visible_beats) / step).ceil() as i64 + 1;
    let grid_painter = painter.with_clip_rect(rect);
    for index in first..=last {
        let beat = index as f64 * step;
        if beat > end + step * 2.0 {
            continue;
        }
        let x = transform.beat_to_x(beat);
        grid_painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(0.5)),
        );
    }
}

fn paint_ruler(
    painter: &egui::Painter,
    rect: Rect,
    transform: BeatTransform,
    end: f64,
    bpm: f64,
    offset: f64,
    theme: &Theme,
) {
    painter.rect_filled(rect, 0.0, theme.ui_secondary);
    let step = tick_step(transform.pixels_per_beat);
    let first = (transform.view_start / step).floor() as i64 - 1;
    let visible_beats = f64::from(rect.width()) / transform.pixels_per_beat;
    let last = ((transform.view_start + visible_beats) / step).ceil() as i64 + 1;
    let label_step = label_step(transform.pixels_per_beat);
    let font = rw_text::TextStyle::gui(10.0);
    for index in first..=last {
        let beat = index as f64 * step;
        if beat > end + step * 2.0 {
            continue;
        }
        let x = transform.beat_to_x(beat);
        let measure = (beat / 4.0).round() * 4.0;
        let major = (measure - beat).abs() < step * 0.49;
        let top = if major {
            rect.top() + 9.0
        } else {
            rect.top() + 15.0
        };
        painter.line_segment(
            [pos2(x, top), pos2(x, rect.bottom())],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        let label_measure = (beat / label_step).round() * label_step;
        if (label_measure - beat).abs() < step * 0.49 {
            rw_text::paint_aligned(
                painter,
                pos2(x + 3.0, rect.top() + 6.0),
                Align2::LEFT_CENTER,
                format_beat(beat),
                font,
                theme.text_primary,
            );
            if bpm.is_finite() && bpm > 0.0 {
                rw_text::paint_aligned(
                    painter,
                    pos2(x + 3.0, rect.top() + 17.0),
                    Align2::LEFT_CENTER,
                    format_seconds(offset + beat * 60.0 / bpm),
                    rw_text::TextStyle::gui(9.0),
                    theme.text_primary_transparent,
                );
            }
        }
    }
}

fn tick_step(pixels_per_beat: f64) -> f64 {
    for step in [0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0] {
        if step * pixels_per_beat >= 8.0 {
            return step;
        }
    }
    128.0
}

fn label_step(pixels_per_beat: f64) -> f64 {
    for step in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0] {
        if step * pixels_per_beat >= 36.0 {
            return step;
        }
    }
    256.0
}

fn format_seconds(seconds: f64) -> String {
    if (seconds.fract()).abs() < 1e-8 || (1.0 - seconds.fract()).abs() < 1e-8 {
        format!("{}s", seconds.round() as i64)
    } else {
        format!("{seconds:.1}s")
    }
}

fn format_beat(beat: f64) -> String {
    if (beat.fract()).abs() < 1e-8 {
        format!("{}", beat.round() as i64)
    } else {
        format!("{beat:.2}")
    }
}

fn paint_sections(
    painter: &egui::Painter,
    rect: Rect,
    transform: BeatTransform,
    sections: &[Section],
    theme: &Theme,
) {
    painter.rect_filled(rect, 0.0, theme.ui_tertiary);
    let section_painter = painter.with_clip_rect(rect);
    for (index, section) in sections.iter().enumerate() {
        let x0 = transform.beat_to_x(section.start);
        let x1 = transform.beat_to_x(section.end);
        let left = x0.min(x1).max(rect.left());
        let right = x0.max(x1).min(rect.right());
        if right <= left {
            continue;
        }
        let band = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
        let fill = if index % 2 == 0 {
            theme.looks_light_transparent
        } else {
            theme.ui_secondary
        };
        section_painter.rect_filled(band, 0.0, fill);
        let label = if let Some(fps) = section.fps {
            format!("{}: {} {}fps", index + 1, section.name, fps)
        } else {
            format!("{}: {}", index + 1, section.name)
        };
        rw_text::paint_aligned(
            &section_painter,
            pos2(band.left() + 4.0, band.center().y),
            Align2::LEFT_CENTER,
            label,
            rw_text::TextStyle::gui(10.0),
            theme.text_primary,
        );
    }
}

fn paint_marks(
    painter: &egui::Painter,
    section_rect: Rect,
    wave_rect: Rect,
    transform: BeatTransform,
    input: &TimelineInput<'_>,
    theme: &Theme,
) {
    for lyric in input.lyrics {
        let x = transform.beat_to_x(lyric.beat);
        if x < section_rect.left() - 4.0 || x > section_rect.right() + 4.0 {
            continue;
        }
        let y = section_rect.bottom() - 4.0;
        painter.add(Shape::convex_polygon(
            vec![
                pos2(x, y - 4.0),
                pos2(x + 4.0, y),
                pos2(x, y + 4.0),
                pos2(x - 4.0, y),
            ],
            theme.data_primary,
            Stroke::NONE,
        ));
    }
    for &beat in input.sync {
        let x = transform.beat_to_x(beat);
        if x < wave_rect.left() || x > wave_rect.right() {
            continue;
        }
        painter.line_segment(
            [
                pos2(x, wave_rect.top() + 3.0),
                pos2(x, wave_rect.bottom() - 3.0),
            ],
            Stroke::new(1.0, theme.control_primary),
        );
    }
}

#[derive(Clone, Copy)]
struct WaveformMeshSpec {
    start_beat: f64,
    step_beats: f64,
    pixels_per_beat: f64,
    channel_height: f32,
    color: Color32,
}

fn waveform_key(waveform: &[&[(f32, f32)]], spec: WaveformMeshSpec) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    waveform.len().hash(&mut hasher);
    for channel in waveform.iter().take(2) {
        channel.len().hash(&mut hasher);
        for &(min, max) in channel.iter() {
            min.to_bits().hash(&mut hasher);
            max.to_bits().hash(&mut hasher);
        }
    }
    spec.start_beat.to_bits().hash(&mut hasher);
    spec.step_beats.to_bits().hash(&mut hasher);
    spec.pixels_per_beat.to_bits().hash(&mut hasher);
    spec.channel_height.to_bits().hash(&mut hasher);
    spec.color.to_srgba_unmultiplied().hash(&mut hasher);
    hasher.finish()
}

fn build_waveform_cache(
    waveform: &[&[(f32, f32)]],
    spec: WaveformMeshSpec,
    key: u64,
) -> WaveformCache {
    let mut channels = Vec::new();
    for channel in waveform.iter().take(2) {
        let mut chunks = Vec::new();
        if !channel.is_empty() && spec.step_beats.is_finite() && spec.step_beats > 0.0 {
            for start in (0..channel.len()).step_by(WAVE_CHUNK_COLUMNS) {
                let stop = (start + WAVE_CHUNK_COLUMNS).min(channel.len());
                let (mesh, min_x, max_x) = waveform_chunk_mesh(channel, start, stop, spec);
                if !mesh.vertices.is_empty() {
                    chunks.push(WaveformChunk { min_x, max_x, mesh });
                }
            }
        }
        channels.push(chunks);
    }
    WaveformCache { key, channels }
}

fn waveform_chunk_mesh(
    channel: &[(f32, f32)],
    start: usize,
    stop: usize,
    spec: WaveformMeshSpec,
) -> (Mesh, f32, f32) {
    let mut mesh = Mesh::default();
    let column_width = (spec.step_beats * spec.pixels_per_beat).max(0.75) as f32;
    let center = spec.channel_height / 2.0;
    let half = spec.channel_height * 0.46;
    mesh.vertices.reserve((stop - start) * 4);
    mesh.indices.reserve((stop - start) * 6);
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    for (index, &(min, max)) in channel.iter().enumerate().take(stop).skip(start) {
        let beat = spec.start_beat + index as f64 * spec.step_beats;
        let x = (beat * spec.pixels_per_beat) as f32;
        let mut top = center - max.clamp(-1.0, 1.0) * half;
        let mut bottom = center - min.clamp(-1.0, 1.0) * half;
        if bottom - top < 1.0 {
            let middle = (top + bottom) / 2.0;
            top = middle - 0.5;
            bottom = middle + 0.5;
        }
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(x, top), spec.color);
        mesh.colored_vertex(pos2(x + column_width, top), spec.color);
        mesh.colored_vertex(pos2(x + column_width, bottom), spec.color);
        mesh.colored_vertex(pos2(x, bottom), spec.color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
        min_x = min_x.min(x);
        max_x = max_x.max(x + column_width);
    }
    (mesh, min_x, max_x)
}

fn paint_waveform(
    painter: &egui::Painter,
    rect: Rect,
    transform: BeatTransform,
    input: &TimelineInput<'_>,
    state: &mut TimelineState,
    theme: &Theme,
) {
    painter.rect_filled(rect, 0.0, theme.assets_background);
    let channels = input.waveform.len().min(2);
    if channels == 0 {
        return;
    }
    let channel_height = rect.height() / channels as f32;
    let color = theme.sound_primary.gamma_multiply(0.62);
    let spec = WaveformMeshSpec {
        start_beat: input.waveform_start,
        step_beats: input.waveform_step,
        pixels_per_beat: transform.pixels_per_beat,
        channel_height,
        color,
    };
    let key = waveform_key(input.waveform, spec);
    if state
        .waveform_cache
        .as_ref()
        .is_none_or(|cache| cache.key != key)
    {
        state.waveform_cache = Some(build_waveform_cache(input.waveform, spec, key));
    }
    let Some(cache) = state.waveform_cache.as_ref() else {
        return;
    };
    let wave_painter = painter.with_clip_rect(rect);
    let x_offset = f64::from(rect.left()) - transform.view_start * transform.pixels_per_beat;
    let view_min = transform.view_start * transform.pixels_per_beat;
    let view_max = view_min + f64::from(rect.width());
    for (channel_index, chunks) in cache.channels.iter().enumerate() {
        let top = rect.top() + channel_index as f32 * channel_height;
        wave_painter.line_segment(
            [
                pos2(rect.left(), top + channel_height / 2.0),
                pos2(rect.right(), top + channel_height / 2.0),
            ],
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        for chunk in chunks {
            if chunk.max_x < view_min as f32 || chunk.min_x > view_max as f32 {
                continue;
            }
            let mut mesh = chunk.mesh.clone();
            mesh.translate(vec2(x_offset as f32, top));
            wave_painter.add(mesh);
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn paint_rows(
    painter: &egui::Painter,
    body_rect: Rect,
    time_left: f32,
    time_right: f32,
    transform: BeatTransform,
    tracks: &[Track],
    rows: &[RowEntry],
    state: &TimelineState,
    theme: &Theme,
) {
    let first = (state.row_scroll / ROW_HEIGHT).floor().max(0.0) as usize;
    let last = ((state.row_scroll + body_rect.height()) / ROW_HEIGHT)
        .ceil()
        .max(0.0) as usize;
    let row_painter = painter.with_clip_rect(body_rect);
    let font = rw_text::TextStyle::gui(10.0);
    for (row_index, entry) in rows
        .iter()
        .enumerate()
        .take(last.min(rows.len()))
        .skip(first)
    {
        let top = body_rect.top() + row_index as f32 * ROW_HEIGHT - state.row_scroll;
        let row = Rect::from_min_max(
            pos2(body_rect.left(), top),
            pos2(body_rect.right(), top + ROW_HEIGHT),
        );
        if row_index % 2 == 1 {
            row_painter.rect_filled(row, 0.0, theme.ui_primary.gamma_multiply(0.45));
        }
        row_painter.line_segment(
            [row.left_bottom(), row.right_bottom()],
            Stroke::new(1.0, theme.ui_black_transparent),
        );

        match *entry {
            RowEntry::Group { start } => {
                let Some(group) = tracks[start].group.as_deref() else {
                    continue;
                };
                row_painter.rect_filled(row, 0.0, theme.ui_tertiary.gamma_multiply(0.7));
                let collapsed = state.collapsed_groups.contains(group);
                let x = body_rect.left() + 9.0;
                let y = row.center().y;
                let points = if collapsed {
                    vec![
                        pos2(x - 2.0, y - 4.0),
                        pos2(x - 2.0, y + 4.0),
                        pos2(x + 3.0, y),
                    ]
                } else {
                    vec![
                        pos2(x - 4.0, y - 2.0),
                        pos2(x + 4.0, y - 2.0),
                        pos2(x, y + 3.0),
                    ]
                };
                row_painter.add(Shape::convex_polygon(
                    points,
                    theme.text_primary_transparent,
                    Stroke::NONE,
                ));
                let x = body_rect.left() + 18.0;
                paint_truncated_label(
                    &row_painter,
                    x,
                    row.center().y,
                    group,
                    time_left - x - 6.0,
                    theme.text_primary,
                );
            }
            RowEntry::Track { index, indented } => {
                let Some(track) = tracks.get(index) else {
                    continue;
                };
                if track.selected {
                    row_painter.rect_filled(row, 0.0, theme.looks_light_transparent);
                }
                let label_x = body_rect.left() + if indented { 18.0 } else { 6.0 };
                paint_truncated_label(
                    &row_painter,
                    label_x,
                    row.center().y,
                    &track.label,
                    time_left - label_x - 6.0,
                    if track.editable {
                        theme.text_primary
                    } else {
                        theme.text_primary_transparent
                    },
                );
                // 同じ出力先のほかの範囲は、この行に薄く重ねる。
                for other in tracks.iter().filter(|item| item.faint && item.has_range) {
                    let x0 = transform.beat_to_x(other.start);
                    let x1 = transform.beat_to_x(other.end);
                    let left = x0.min(x1).max(time_left);
                    let right = x0.max(x1).min(time_right);
                    if right <= left {
                        continue;
                    }
                    let bar = Rect::from_min_max(
                        pos2(left, row.center().y - 3.0),
                        pos2(right.max(left + 1.5), row.center().y + 3.0),
                    );
                    row_painter.rect_filled(bar, 3.0, other.color.gamma_multiply(0.16));
                    row_painter.rect_stroke(
                        bar,
                        3.0,
                        Stroke::new(1.0, other.color.gamma_multiply(0.45)),
                        egui::StrokeKind::Inside,
                    );
                }
                if !track.has_range {
                    if track.expression_range {
                        rw_text::paint_aligned(
                            &row_painter,
                            pos2(time_right - 6.0, row.center().y),
                            Align2::RIGHT_CENTER,
                            "Expression range",
                            font,
                            theme.text_primary_transparent,
                        );
                    }
                    continue;
                }

                let mut start = track.start;
                let mut end = track.end;
                if let Some(drag) = state.drag
                    && drag.id == track.id
                {
                    start = drag.current_start;
                    end = drag.current_end;
                }
                let x0 = transform.beat_to_x(start);
                let x1 = transform.beat_to_x(end);
                let left = x0.min(x1);
                let right = x0.max(x1);
                if right < time_left || left > time_right {
                    continue;
                }
                let bar_left = left.max(time_left);
                let bar_right = right.min(time_right);
                let bar = Rect::from_min_max(
                    pos2(bar_left, row.top() + 6.0),
                    pos2(bar_right.max(bar_left + 1.5), row.bottom() - 6.0),
                );
                let alpha = if track.editable { 0.48 } else { 0.25 };
                row_painter.rect_filled(bar, 3.0, track.color.gamma_multiply(alpha));
                row_painter.rect_stroke(
                    bar,
                    3.0,
                    Stroke::new(
                        if track.selected { 2.0 } else { 1.0 },
                        if track.selected {
                            theme.looks_secondary
                        } else {
                            track.color
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                for x in [x0, x1] {
                    if x < time_left - 7.0 || x > time_right + 7.0 {
                        continue;
                    }
                    let center = pos2(x, row.center().y);
                    let radius = 5.0;
                    row_painter.add(Shape::convex_polygon(
                        vec![
                            pos2(center.x, center.y - radius),
                            pos2(center.x + radius, center.y),
                            pos2(center.x, center.y + radius),
                            pos2(center.x - radius, center.y),
                        ],
                        track.color,
                        Stroke::new(1.0, theme.text_primary),
                    ));
                }
            }
        }
    }
}

fn paint_truncated_label(
    painter: &egui::Painter,
    x: f32,
    center_y: f32,
    label: &str,
    max_width: f32,
    color: Color32,
) {
    if max_width < 8.0 {
        return;
    }
    let layout = rw_text::cached_gui_layout(
        painter.ctx(),
        label,
        rw_text::TextStyle::gui(10.0),
        rw_text::Overflow::Ellipsis(max_width),
    );
    layout.paint(painter, pos2(x, center_y - layout.size.y / 2.0), color);
}

#[expect(clippy::too_many_arguments)]
fn paint_pending(
    painter: &egui::Painter,
    body_rect: Rect,
    transform: BeatTransform,
    tracks: &[Track],
    rows: &[RowEntry],
    row_scroll: f32,
    pending: Option<TrackId>,
    creation_first: Option<(TrackId, f64)>,
    pointer: Option<Pos2>,
    disable_snap: bool,
    theme: &Theme,
) {
    let Some(pending) = pending else {
        return;
    };
    let Some((id, first)) = creation_first else {
        return;
    };
    if id != pending {
        return;
    }
    let Some(pointer) = pointer else {
        return;
    };
    let second = snapped_or_plain(transform.x_to_beat(pointer.x), disable_snap);
    let x0 = transform.beat_to_x(first.min(second));
    let x1 = transform.beat_to_x(first.max(second));
    let row = rows.iter().position(|entry| {
        matches!(
            entry,
            RowEntry::Track { index, .. } if tracks.get(*index).is_some_and(|track| track.id == pending)
        )
    });
    let Some(row) = row else {
        return;
    };
    let y = body_rect.top() + row as f32 * ROW_HEIGHT - row_scroll + ROW_HEIGHT / 2.0;
    let line_color = theme.looks_secondary.gamma_multiply(0.75);
    painter
        .with_clip_rect(body_rect)
        .line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(2.0, line_color));
    for x in [x0, x1] {
        painter.line_segment(
            [pos2(x, body_rect.top()), pos2(x, body_rect.bottom())],
            Stroke::new(1.0, line_color),
        );
    }
}

fn paint_playback(
    painter: &egui::Painter,
    rect: Rect,
    time_left: f32,
    time_right: f32,
    transform: BeatTransform,
    playback_beat: f64,
    theme: &Theme,
) {
    let x = transform.beat_to_x(playback_beat);
    if x < time_left || x > time_right {
        return;
    }
    painter.line_segment(
        [pos2(x, rect.top()), pos2(x, rect.bottom())],
        Stroke::new(1.5, theme.motion_primary),
    );
    painter.add(Shape::convex_polygon(
        vec![
            pos2(x - 4.0, rect.top()),
            pos2(x + 4.0, rect.top()),
            pos2(x, rect.top() + 6.0),
        ],
        theme.motion_primary,
        Stroke::NONE,
    ));
}

fn paint_scrollbar(
    painter: &egui::Painter,
    body_rect: Rect,
    rows_height: f32,
    scroll: f32,
    theme: &Theme,
) {
    let max_scroll = (rows_height - body_rect.height()).max(0.0);
    if max_scroll <= 0.0 {
        return;
    }
    let (trough, thumb) = scrollbar_rects(body_rect, max_scroll, rows_height, scroll);
    painter.rect_filled(trough, 3.0, theme.ui_black_transparent.gamma_multiply(0.35));
    painter.rect_filled(thumb, 3.0, theme.text_primary_transparent);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers};

    fn track(start: f64, end: f64) -> Track {
        Track {
            id: TrackId {
                block: BlockId(7),
                param: 2,
            },
            label: "範囲".into(),
            group: None,
            color: Color32::RED,
            start,
            end,
            has_range: true,
            expression_range: false,
            editable: true,
            selected: true,
            faint: false,
        }
    }

    fn input<'a>(tracks: &'a [Track]) -> TimelineInput<'a> {
        TimelineInput::new(16.0, tracks)
    }

    fn raw(events: Vec<Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700.0, 240.0))),
            events,
            ..Default::default()
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        theme: &Theme,
        state: &mut TimelineState,
        timeline_input: &TimelineInput<'_>,
        events: Vec<Event>,
    ) -> Vec<TimelineEvent> {
        let mut result = Vec::new();
        let mut output = ctx.run_pass(raw(events), |ctx| {
            ctx.root_ui(|ui| {
                result = Timeline::new(
                    TimelineInput {
                        end: timeline_input.end,
                        min_view_beat: timeline_input.min_view_beat,
                        min_seek_beat: timeline_input.min_seek_beat,
                        tracks: timeline_input.tracks,
                        sections: timeline_input.sections,
                        lyrics: timeline_input.lyrics,
                        sync: timeline_input.sync,
                        waveform: timeline_input.waveform,
                        waveform_start: timeline_input.waveform_start,
                        waveform_step: timeline_input.waveform_step,
                        playback_beat: timeline_input.playback_beat,
                        playing: timeline_input.playing,
                        bpm: timeline_input.bpm,
                        offset: timeline_input.offset,
                        pending: timeline_input.pending,
                        reveal: timeline_input.reveal,
                    },
                    theme,
                )
                .height(220.0)
                .show(ui, state);
            });
        });
        output.textures_delta.clear();
        result
    }

    fn row_pos(x: f32) -> Pos2 {
        pos2(x, RULER_HEIGHT + ROW_HEIGHT / 2.0)
    }

    fn ruler_pos(x: f32) -> Pos2 {
        pos2(x, RULER_HEIGHT / 2.0)
    }

    fn assert_seek(events: &[TimelineEvent], expected: f64) {
        assert_eq!(events.len(), 1);
        let TimelineEvent::Seek { beat } = events[0] else {
            panic!("expected a seek event");
        };
        assert!((beat - expected).abs() < 1e-4, "{beat} != {expected}");
    }

    #[test]
    fn beat_and_pixel_conversion_round_trips() {
        let transform = BeatTransform {
            origin_x: 120.0,
            view_start: 3.5,
            pixels_per_beat: 42.0,
        };
        for beat in [-1.0, 0.0, 3.5, 8.25, 100.0] {
            let x = transform.beat_to_x(beat);
            assert!((transform.x_to_beat(x) - beat).abs() < 1e-4);
        }
    }

    #[test]
    fn snapping_uses_the_nearest_supported_fraction() {
        for (actual, expected) in [
            (snap_beat(2.02), 2.0),
            (snap_beat(2.24), 2.25),
            (snap_beat(2.34), 2.0 + 1.0 / 3.0),
            (snap_beat(2.49), 2.5),
            (snap_beat(2.62), 2.625),
        ] {
            assert!((actual - expected).abs() < 1e-9);
        }
    }

    #[test]
    fn short_ranges_have_start_middle_and_end_hit_areas() {
        assert_eq!(hit_range(100.0, 105.0, 106.0), Some(DragTarget::Start));
        assert_eq!(hit_range(105.5, 105.0, 106.0), Some(DragTarget::Move));
        assert_eq!(hit_range(111.0, 105.0, 106.0), Some(DragTarget::End));
        assert_eq!(hit_range(80.0, 105.0, 106.0), None);
    }

    #[test]
    fn keyframe_drag_emits_drag_then_commit() {
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let tracks = [track(1.0, 3.0)];
        let timeline_input = input(&tracks);
        let mut state = TimelineState::default();
        run_frame(&ctx, &theme, &mut state, &timeline_input, vec![]);

        let end_x = DEFAULT_LABEL_WIDTH + 3.0 * DEFAULT_PIXELS_PER_BEAT as f32;
        let pos = row_pos(end_x);
        assert_eq!(
            run_frame(
                &ctx,
                &theme,
                &mut state,
                &timeline_input,
                vec![button(pos, true)]
            ),
            vec![TimelineEvent::TrackSelected { id: tracks[0].id }]
        );
        assert!(state.drag.is_some());

        let moved = row_pos(end_x + DEFAULT_PIXELS_PER_BEAT as f32);
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![Event::PointerMoved(moved)],
        );
        assert!(events.contains(&TimelineEvent::TrackDragged {
            id: tracks[0].id,
            start: 1.0,
            end: 4.0,
        }));

        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(moved, false)],
        );
        assert_eq!(
            events,
            vec![TimelineEvent::TrackCommitted {
                id: tracks[0].id,
                start: 1.0,
                end: 4.0,
            }]
        );
        assert!(state.drag.is_none());
    }

    #[test]
    fn escape_cancels_a_drag_with_the_original_range() {
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let tracks = [track(1.0, 3.0)];
        let timeline_input = input(&tracks);
        let mut state = TimelineState::default();
        let end_x = DEFAULT_LABEL_WIDTH + 3.0 * DEFAULT_PIXELS_PER_BEAT as f32;
        run_frame(&ctx, &theme, &mut state, &timeline_input, vec![]);
        run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(row_pos(end_x), true)],
        );
        let moved = row_pos(end_x + DEFAULT_PIXELS_PER_BEAT as f32);
        run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![Event::PointerMoved(moved)],
        );
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            events,
            vec![TimelineEvent::TrackCancelled {
                id: tracks[0].id,
                start: 1.0,
                end: 3.0,
            }]
        );
        assert!(state.drag.is_none());
    }

    #[test]
    fn selecting_a_row_can_be_the_first_creation_click() {
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let mut row = track(0.0, 0.0);
        row.has_range = false;
        row.selected = false;
        let tracks = [row];
        let mut timeline_input = input(&tracks);
        let id = tracks[0].id;
        let mut state = TimelineState::default();
        run_frame(&ctx, &theme, &mut state, &timeline_input, vec![]);

        let first = row_pos(DEFAULT_LABEL_WIDTH + 4.0 * DEFAULT_PIXELS_PER_BEAT as f32);
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(first, true)],
        );
        assert_eq!(events, vec![TimelineEvent::TrackSelected { id }]);
        assert!(
            run_frame(
                &ctx,
                &theme,
                &mut state,
                &timeline_input,
                vec![button(first, false)]
            )
            .is_empty()
        );
        assert_eq!(state.creation_first.map(|(created, _)| created), Some(id));

        timeline_input.pending = Some(id);
        let second = row_pos(DEFAULT_LABEL_WIDTH + 2.0 * DEFAULT_PIXELS_PER_BEAT as f32);
        run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(second, true)],
        );
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(second, false)],
        );
        assert_eq!(
            events,
            vec![TimelineEvent::RangeCreated {
                id,
                start: 2.0,
                end: 4.0,
            }]
        );
    }

    #[test]
    fn two_clicks_create_an_ordered_range() {
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let mut row = track(0.0, 0.0);
        row.id = TrackId {
            block: BlockId(9),
            param: 1,
        };
        row.has_range = false;
        let tracks = [row];
        let mut timeline_input = input(&tracks);
        let id = tracks[0].id;
        timeline_input.pending = Some(id);
        let mut state = TimelineState::default();
        run_frame(&ctx, &theme, &mut state, &timeline_input, vec![]);

        let first = row_pos(DEFAULT_LABEL_WIDTH + 4.0 * DEFAULT_PIXELS_PER_BEAT as f32);
        run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(first, true)],
        );
        assert!(
            run_frame(
                &ctx,
                &theme,
                &mut state,
                &timeline_input,
                vec![button(first, false)]
            )
            .is_empty()
        );
        let (created_id, first_beat) = state.creation_first.expect("1 つ目のキーフレーム");
        assert_eq!(created_id, id);
        assert!((first_beat - 4.0).abs() < 1e-9);

        let second = row_pos(DEFAULT_LABEL_WIDTH + 2.0 * DEFAULT_PIXELS_PER_BEAT as f32);
        run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(second, true)],
        );
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(second, false)],
        );
        assert_eq!(
            events,
            vec![TimelineEvent::RangeCreated {
                id,
                start: 2.0,
                end: 4.0,
            }]
        );
        assert!(state.creation_first.is_none());
    }

    #[test]
    fn seek_uses_the_beat_at_zero_seconds_as_lower_bound() {
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let tracks: [Track; 0] = [];
        let mut timeline_input = input(&tracks);
        // bpm 172、offset 4 では、0秒は0拍より約11.47拍前。
        let min_seek = -4.0 * 172.0 / 60.0;
        timeline_input.bpm = 172.0;
        timeline_input.offset = 4.0;
        timeline_input.min_seek_beat = min_seek;
        timeline_input.min_view_beat = min_seek - 1.0;
        let view_start = min_seek - 1.0;
        let mut state = TimelineState::default();
        state.set_view(view_start, DEFAULT_PIXELS_PER_BEAT);
        run_frame(&ctx, &theme, &mut state, &timeline_input, vec![]);
        assert!((state.view_start() - view_start).abs() < 1e-9);

        let x_at = |beat: f64| {
            DEFAULT_LABEL_WIDTH + ((beat - view_start) * DEFAULT_PIXELS_PER_BEAT) as f32
        };
        let before_zero = ruler_pos(x_at(min_seek - 0.5));
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(before_zero, true)],
        );
        assert_eq!(events, vec![TimelineEvent::Seek { beat: min_seek }]);
        assert!(
            run_frame(
                &ctx,
                &theme,
                &mut state,
                &timeline_input,
                vec![button(before_zero, false)],
            )
            .is_empty()
        );

        let between = -5.0;
        let events = run_frame(
            &ctx,
            &theme,
            &mut state,
            &timeline_input,
            vec![button(ruler_pos(x_at(between)), true)],
        );
        assert_seek(&events, between);
    }

    #[test]
    fn clamp_view_accepts_the_scroll_start_before_zero_seconds() {
        let min_seek = -4.0 * 172.0 / 60.0;
        let min_view = min_seek - 1.0;
        let mut state = TimelineState::default();
        state.set_view(-100.0, DEFAULT_PIXELS_PER_BEAT);
        state.clamp_view(16.0, min_view, 8.0);
        assert!((state.view_start() - min_view).abs() < 1e-9);
    }
}
