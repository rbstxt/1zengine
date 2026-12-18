//! 差し替えられる画面領域。本体は配置と配線だけを受け持つ。

use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, Rect, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use ez_core::{BlockId, DrawCommand};
use ez_timeline::{
    CurveEditor, CurveEditorState, CurveEvent, EzCurveMath, Timeline, TimelineEvent, TimelineInput,
    TimelineState, Track, TrackId,
};
use rw_theme::Theme;

pub use crate::blocks_panel::BlocksPanel;

use crate::{
    audio::{WaveformPeaks, sound_start_beat},
    document::Document,
    layout,
    stage::{
        FrameSource, StageRenderState, costume_signatures, costume_sources, stage_paint_callback,
    },
    stage_vm::VmFrameSource,
    text,
    time_ranges::{
        CURVE_GROUP_SALT, RANGE_GROUP_SALT, TimeRange, collect_time_ranges, easing_args,
        edit_group, ranges_for_selected, set_curve_field, set_curve_kind, set_range,
    },
    transport::Transport,
};

/// 各領域はこのtraitを実装し、本体は配置と配線だけを受け持つ。
pub trait Panel {
    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut PanelContext);
}

pub struct PanelContext<'a> {
    pub document: &'a mut Document,
    pub transport: &'a mut Transport,
    pub selected_block: &'a mut Option<BlockId>,
    /// 時刻範囲を取る引数。ブロックIDと引数番号の組。
    pub selected_time_arg: &'a mut Option<(BlockId, usize)>,
    /// タイムラインで一度だけ表示位置まで移動する行。
    pub timeline_reveal: &'a mut Option<TrackId>,
    /// 開き直した `Document` を区別する番号。
    pub document_generation: u64,
    /// コスチューム欄に落とされた画像。コスチューム欄だけが取り出す。
    pub costume_drops: &'a mut Vec<egui::DroppedFileHandle>,
    /// 音の欄に落とされた音声。音の欄だけが取り出す。
    pub sound_drops: &'a mut Vec<egui::DroppedFileHandle>,
    /// 読み込み済みの曲の波形。復号中は `None`。
    pub waveform: Option<Arc<WaveformPeaks>>,
    /// タイムラインのルーラーをドラッグしている間は true。
    pub timeline_scrubbing: &'a mut bool,
    pub output_volume: f32,
    pub output_muted: bool,
    pub theme: &'a Theme,
}

pub struct StagePanel {
    render_state: Arc<Mutex<StageRenderState>>,
    frame_source: Box<dyn FrameSource>,
    commands: Vec<DrawCommand>,
    frame_key: Option<(u64, u64)>,
    costume_signatures: Vec<u64>,
    quality_viewport: Option<[u32; 2]>,
    error: Option<String>,
}

#[derive(Default)]
pub struct CurvePanel {
    state: CurveEditorState,
    active_drag: bool,
}

#[derive(Default)]
pub struct TimelinePanel {
    state: TimelineState,
    cache_key: Option<(u64, u64)>,
    ranges: Vec<TimeRange>,
    tracks_key: Option<(u64, u64, Option<TrackId>)>,
    tracks: Vec<Track>,
    active_drag: Option<TrackId>,
    drag_original: Option<(TrackId, f64, f64)>,
}

impl StagePanel {
    pub fn vm_shared(&self) -> Option<std::sync::Arc<std::sync::Mutex<crate::stage_vm::VmShared>>> {
        self.frame_source.vm_shared()
    }

    pub fn new(target_format: Option<wgpu::TextureFormat>) -> Self {
        let render_state = Arc::new(Mutex::new(StageRenderState::new(target_format)));
        let frame_source = VmFrameSource::new(&render_state);
        Self {
            render_state,
            frame_source: Box::new(frame_source),
            commands: Vec::new(),
            frame_key: None,
            costume_signatures: Vec::new(),
            quality_viewport: None,
            error: None,
        }
    }
}

impl Panel for StagePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let slot = ui.max_rect();
        let theme = ctx.theme;
        ui.painter().rect_filled(slot, 0.0, theme.ui_secondary);

        let now = ui.ctx().input(|input| input.time);
        if self.frame_source.update_document(
            ctx.document.project(),
            ctx.document_generation,
            ctx.document.stage_revision(),
            now,
        ) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(20));
        }
        let seconds = ctx.transport.seconds();
        let key = (self.frame_source.version(), seconds.to_bits());
        let mut frame_error = None;
        if self.frame_key != Some(key) {
            frame_error = self.frame_source.frame(seconds, &mut self.commands).err();
            if let Ok(mut state) = self.render_state.lock() {
                state.set_commands(&self.commands, seconds);
            }
            self.frame_key = Some(key);
        }
        self.error = frame_error.or_else(|| self.frame_source.error().map(str::to_owned));

        let mut stage_area = slot.shrink(4.0);
        if self.error.is_some() {
            let bottom = (stage_area.bottom() - 20.0).max(stage_area.top() + 1.0);
            stage_area = Rect::from_min_max(stage_area.min, pos2(stage_area.right(), bottom));
        }
        let stage = layout::fit_stage(
            stage_area,
            ctx.document.project().stage.width,
            ctx.document.project().stage.height,
        );

        let signatures = costume_signatures(ctx.document.project(), ctx.document.assets());
        if self.costume_signatures != signatures {
            let costumes = costume_sources(ctx.document.project(), ctx.document.assets());
            if let Ok(mut state) = self.render_state.lock() {
                state.set_costumes(costumes);
            }
            self.costume_signatures = signatures;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(20));
        }

        ui.painter().rect_filled(stage, 0.0, Color32::BLACK);
        let pixels_per_point = ui.ctx().pixels_per_point();
        let viewport = [
            (stage.width() * pixels_per_point).round().max(1.0) as u32,
            (stage.height() * pixels_per_point).round().max(1.0) as u32,
        ];
        let quality = crate::stage_quality::selected_quality(ui.ctx());
        let resizing = ui.input(|input| input.pointer.any_down());
        if quality == crate::stage_quality::Quality::Auto && self.quality_viewport != Some(viewport)
        {
            self.quality_viewport = Some(viewport);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
        ui.painter().add(stage_paint_callback(
            stage,
            Arc::clone(&self.render_state),
            viewport,
            [
                ctx.document.project().stage.width,
                ctx.document.project().stage.height,
            ],
            quality,
            resizing,
        ));
        ui.painter().rect_stroke(
            stage,
            0.0,
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        if let Some(error) = &self.error {
            text::paint(
                ui.painter(),
                pos2(slot.left() + 8.0, slot.bottom() - 4.0),
                Align2::LEFT_BOTTOM,
                error,
                text::SMALL,
                false,
                theme.error_primary,
            );
        }
    }
}

impl Panel for CurvePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, 0.0, theme_panel_fill(ctx.theme));
        let inner = rect.shrink2(vec2(8.0, 5.0));
        if !inner.is_positive() {
            return;
        }
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            if let Some((block, _)) = *ctx.selected_time_arg
                && *ctx.selected_block != Some(block)
            {
                *ctx.selected_time_arg = None;
            }
            let selected = (*ctx.selected_time_arg).map(|(block, param)| TrackId { block, param });
            let Some(id) = selected else {
                return;
            };
            let Some((_, args)) = easing_args(ctx.document.project(), id) else {
                return;
            };
            let playback = ctx.transport.beat(&ctx.document.project().timeline);
            let height = ui.available_height();
            let events = CurveEditor::new(args, &EzCurveMath, ctx.theme)
                .playback_beat(playback)
                .height(height)
                .show(ui, &mut self.state);
            let mut finish_group = false;
            let mut rollback = false;
            for event in events {
                match event {
                    CurveEvent::KindChanged { kind } => {
                        ctx.document.end_group();
                        self.active_drag = false;
                        set_curve_kind(ctx.document, id, kind);
                    }
                    CurveEvent::ValueDragged { field, value } => {
                        let before = ctx.document.revision();
                        set_curve_field(
                            ctx.document,
                            id,
                            field,
                            value,
                            Some(edit_group(id, CURVE_GROUP_SALT)),
                        );
                        self.active_drag |= ctx.document.revision() != before;
                    }
                    CurveEvent::ValueCommitted { field, value } => {
                        let grouped = self.active_drag;
                        set_curve_field(
                            ctx.document,
                            id,
                            field,
                            value,
                            grouped.then_some(edit_group(id, CURVE_GROUP_SALT)),
                        );
                        finish_group |= grouped;
                        self.active_drag = false;
                    }
                    CurveEvent::ValueCancelled { .. } => {
                        if self.active_drag {
                            rollback = true;
                        }
                        self.active_drag = false;
                    }
                }
            }
            if rollback {
                ctx.document.rollback_last();
            } else if finish_group {
                ctx.document.end_group();
            }
        });
    }
}

fn theme_panel_fill(theme: &Theme) -> Color32 {
    theme.ui_white
}

fn track_color(theme: &Theme) -> Color32 {
    theme.motion_primary
}

/// シークの下限。前置きでは0秒が負の拍になり、前置きがない作品では0拍。
fn min_seek_beat(timeline: &ez_core::Timeline) -> f64 {
    sound_start_beat(timeline).min(0.0)
}

/// ドラッグ中に動かしている行の値だけを直す。行の集め直しは離したときに1回だけ。
fn set_track_range(tracks: &mut [Track], id: TrackId, start: f64, end: f64) {
    for track in tracks.iter_mut() {
        if track.id == id {
            track.start = start;
            track.end = end;
        }
    }
}

fn selected_track(ctx: &PanelContext<'_>) -> Option<TrackId> {
    (*ctx.selected_time_arg).map(|(block, param)| TrackId { block, param })
}

impl Panel for TimelinePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let cache_key = (ctx.document_generation, ctx.document.revision());
        // ドラッグ中は集め直さない。離してグループが閉じたあとの1回だけ集める。
        if !ctx.document.group_open() && self.cache_key != Some(cache_key) {
            self.ranges = collect_time_ranges(ctx.document.project());
            self.cache_key = Some(cache_key);
        }

        if let Some((block, param)) = *ctx.selected_time_arg {
            let exists = self
                .ranges
                .iter()
                .any(|range| range.id.block == block && range.id.param == param);
            if !exists {
                *ctx.selected_time_arg = None;
            }
        }

        // コード欄で別のブロックを選んだら、前のEasingの行は消す。
        if let Some((block, _)) = *ctx.selected_time_arg
            && *ctx.selected_block != Some(block)
        {
            *ctx.selected_time_arg = None;
        }

        let selected = selected_track(ctx);
        let tracks_key = (cache_key.0, cache_key.1, selected);
        if !ctx.document.group_open() && self.tracks_key != Some(tracks_key) {
            self.tracks_key = Some(tracks_key);
            self.tracks = match selected {
                Some(id) => ranges_for_selected(&self.ranges, id)
                    .iter()
                    .enumerate()
                    .map(|(index, range)| Track {
                        id: range.id,
                        label: range.label.clone(),
                        group: None,
                        color: track_color(ctx.theme),
                        start: range.start,
                        end: range.end,
                        has_range: range.has_range,
                        expression_range: range.expression_range,
                        editable: range.editable,
                        selected: index == 0,
                        faint: index > 0,
                    })
                    .collect(),
                None => Vec::new(),
            };
        }
        let tracks = &self.tracks;
        let pending = tracks
            .iter()
            .find(|track| !track.faint && !track.has_range && track.editable)
            .map(|track| track.id);

        let events = {
            let project = ctx.document.project();
            let mut input = TimelineInput::new(project.timeline.end.max(1.0), tracks);
            input.sections = &project.timeline.sections;
            input.lyrics = &project.timeline.lyrics;
            input.sync = &project.timeline.sync;
            input.playback_beat = ctx.transport.beat(&project.timeline);
            input.playing = ctx.transport.is_playing();
            input.bpm = project.timeline.bpm;
            input.offset = project.timeline.offset;
            input.pending = pending;
            input.reveal = ctx.timeline_reveal.take();

            let seek_floor = min_seek_beat(&project.timeline);
            input.min_seek_beat = seek_floor;
            input.min_view_beat = (seek_floor - 1.0).min(-4.0);
            let mut waveform_channels: Vec<&[(f32, f32)]> = Vec::new();
            if let Some(peaks) = &ctx.waveform {
                let width = (ui.available_width() - self.state.label_width() - 8.0).max(1.0);
                let pixels_per_beat = self.state.pixels_per_beat();
                let visible_beats = f64::from(width) / pixels_per_beat;
                let start_beat = self.state.view_start();
                let start_seconds = project.timeline.beat_to_seconds(start_beat);
                let end_seconds = project.timeline.beat_to_seconds(start_beat + visible_beats);
                if let Some(slice) =
                    peaks.slice(start_seconds, end_seconds, width.floor().max(1.0) as usize)
                {
                    input.waveform_start = project.timeline.seconds_to_beat(slice.start_seconds);
                    input.waveform_step = slice.seconds_per_column * project.timeline.bpm / 60.0;
                    waveform_channels.extend(slice.channels);
                    input.waveform = &waveform_channels;
                }
            }

            Timeline::new(input, ctx.theme)
                .height(ui.available_height())
                .show(ui, &mut self.state)
        };
        *ctx.timeline_scrubbing = self.state.is_seeking();

        // 1フレームに複数の移動が来たら、最後の1つだけを反映する。
        let mut pending_drag: Option<(TrackId, f64, f64)> = None;
        let mut drag_finished = false;
        for event in events {
            match event {
                TimelineEvent::Seek { beat } => {
                    let seconds = ctx.document.project().timeline.beat_to_seconds(beat);
                    ctx.transport.seek(seconds);
                }
                TimelineEvent::TrackSelected { id } => {
                    *ctx.selected_time_arg = Some((id.block, id.param));
                    *ctx.selected_block = Some(id.block);
                }
                TimelineEvent::TrackDragged { id, start, end } => {
                    pending_drag = Some((id, start, end));
                }
                TimelineEvent::TrackCommitted { id, start, end } => {
                    drag_finished = true;
                    set_track_range(&mut self.tracks, id, start, end);
                    set_range(
                        ctx.document,
                        id,
                        start,
                        end,
                        Some(edit_group(id, RANGE_GROUP_SALT)),
                    );
                    ctx.document.end_group();
                    self.active_drag = None;
                    self.drag_original = None;
                }
                TimelineEvent::TrackCancelled { id, .. } => {
                    drag_finished = true;
                    if self.active_drag == Some(id) {
                        ctx.document.rollback_last();
                    }
                    if let Some((original_id, start, end)) = self.drag_original
                        && original_id == id
                    {
                        set_track_range(&mut self.tracks, id, start, end);
                    }
                    self.active_drag = None;
                    self.drag_original = None;
                }
                TimelineEvent::RangeCreated { id, start, end } => {
                    let group = edit_group(id, RANGE_GROUP_SALT);
                    set_range(ctx.document, id, start, end, Some(group));
                    ctx.document.end_group();
                }
            }
        }
        if !drag_finished && let Some((id, start, end)) = pending_drag {
            if self.active_drag != Some(id) {
                self.drag_original = self
                    .tracks
                    .iter()
                    .find(|track| track.id == id)
                    .map(|track| (id, track.start, track.end));
            }
            self.active_drag = Some(id);
            set_track_range(&mut self.tracks, id, start, end);
            set_range(
                ctx.document,
                id,
                start,
                end,
                Some(edit_group(id, RANGE_GROUP_SALT)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2};

    use super::*;
    use crate::{archive::Assets, document::empty_project};
    use ez_core::{Assign, Block, Builtin, Expr, Output, Place, Stmt};

    fn easing_length(document: &Document) -> f64 {
        let id = TrackId {
            block: BlockId(7),
            param: 1,
        };
        easing_args(document.project(), id).unwrap().1.length
    }

    struct TestApp {
        panel: TimelinePanel,
        document: Document,
        transport: Transport,
        selected_block: Option<BlockId>,
        selected_time_arg: Option<(BlockId, usize)>,
        reveal: Option<TrackId>,
        drops: Vec<egui::DroppedFileHandle>,
        sound_drops: Vec<egui::DroppedFileHandle>,
        scrubbing: bool,
    }

    impl TestApp {
        fn frame(&mut self, egui_ctx: &egui::Context, theme: &Theme, events: Vec<Event>) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 240.0))),
                events,
                ..Default::default()
            };
            let mut output = egui_ctx.run_pass(raw, |ctx| {
                ctx.root_ui(|ui| {
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 240.0))),
                        |ui| {
                            let mut panel_ctx = PanelContext {
                                document: &mut self.document,
                                transport: &mut self.transport,
                                selected_block: &mut self.selected_block,
                                selected_time_arg: &mut self.selected_time_arg,
                                timeline_reveal: &mut self.reveal,
                                document_generation: 0,
                                costume_drops: &mut self.drops,
                                sound_drops: &mut self.sound_drops,
                                waveform: None,
                                timeline_scrubbing: &mut self.scrubbing,
                                output_volume: 1.0,
                                output_muted: false,
                                theme,
                            };
                            self.panel.ui(ui, &mut panel_ctx);
                        },
                    );
                });
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn dragging_the_band_end_updates_the_document() {
        let mut project = empty_project();
        project.frame.push(Block {
            id: BlockId(7),
            stmt: Stmt::Builtin {
                builtin: Builtin::Easing,
                args: vec![
                    None,
                    Some(Expr::Num { value: 0.0 }),
                    Some(Expr::Num { value: 2.0 }),
                ],
                outputs: vec![Output {
                    to: Place {
                        var: "camera.x".into(),
                        index: None,
                    },
                    how: Assign::Set,
                }],
            },
        });
        let mut app = TestApp {
            panel: TimelinePanel::default(),
            document: Document::new(project, Assets::default(), None),
            transport: Transport::default(),
            selected_block: Some(BlockId(7)),
            selected_time_arg: Some((BlockId(7), 1)),
            reveal: None,
            drops: Vec::new(),
            sound_drops: Vec::new(),
            scrubbing: false,
        };
        let theme = Theme::default();
        let egui_ctx = egui::Context::default();
        theme.install(&egui_ctx);
        let button = |pos: Pos2, pressed: bool| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        // 既定の表示では帯の右端は128+2*48の位置、行の中心は目盛りの下。
        let end = Pos2::new(224.0, 36.0);
        let small_move = Pos2::new(236.0, 36.0);
        let big_move = Pos2::new(284.0, 36.0);

        app.frame(&egui_ctx, &theme, vec![]);
        app.frame(&egui_ctx, &theme, vec![button(end, true)]);
        // 小さな移動でも取り消されず、値がその場で進む。
        app.frame(&egui_ctx, &theme, vec![Event::PointerMoved(small_move)]);
        assert!((easing_length(&app.document) - 2.25).abs() < 1e-9);
        app.frame(&egui_ctx, &theme, vec![Event::PointerMoved(big_move)]);
        app.frame(&egui_ctx, &theme, vec![button(big_move, false)]);
        assert!((easing_length(&app.document) - 3.25).abs() < 1e-9);
    }

    #[test]
    fn min_seek_beat_is_zero_unless_zero_seconds_is_before_beat_zero() {
        let mut project = empty_project();
        for offset in [0.0, -2.0] {
            project.timeline.offset = offset;
            assert_eq!(min_seek_beat(&project.timeline), 0.0);
        }

        project.timeline.bpm = 172.0;
        project.timeline.offset = 4.0;
        let min_seek = min_seek_beat(&project.timeline);
        assert!((min_seek - (-4.0 * 172.0 / 60.0)).abs() < 1e-9);
        assert!(project.timeline.beat_to_seconds(min_seek).abs() < 1e-9);
    }

    #[test]
    fn seek_before_beat_zero_stops_at_zero_seconds() {
        let mut project = empty_project();
        project.timeline.bpm = 172.0;
        project.timeline.offset = 4.0;
        let min_seek = min_seek_beat(&project.timeline);
        let mut app = TestApp {
            panel: TimelinePanel::default(),
            document: Document::new(project, Assets::default(), None),
            transport: Transport::default(),
            selected_block: None,
            selected_time_arg: None,
            reveal: None,
            drops: Vec::new(),
            sound_drops: Vec::new(),
            scrubbing: false,
        };
        let theme = Theme::default();
        let egui_ctx = egui::Context::default();
        theme.install(&egui_ctx);
        let button = |pos: Pos2, pressed: bool| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let view_start = min_seek - 1.0;
        app.panel.state.set_view(view_start, 48.0);
        app.frame(&egui_ctx, &theme, vec![]);
        let x_at = |beat: f64| 128.0 + ((beat - view_start) * 48.0) as f32;

        let before_zero = Pos2::new(x_at(min_seek - 0.5), 12.0);
        app.frame(&egui_ctx, &theme, vec![button(before_zero, true)]);
        assert!(app.transport.seconds().abs() < 1e-9);
        let beat = app.transport.beat(&app.document.project().timeline);
        assert!((beat - min_seek).abs() < 1e-9);
        app.frame(&egui_ctx, &theme, vec![button(before_zero, false)]);

        let between = -5.0;
        app.frame(
            &egui_ctx,
            &theme,
            vec![button(Pos2::new(x_at(between), 12.0), true)],
        );
        assert!(app.transport.seconds() > 0.0);
        assert!(app.transport.seconds() < 4.0);
        let beat = app.transport.beat(&app.document.project().timeline);
        assert!((beat - between).abs() < 1e-4);
    }
}
