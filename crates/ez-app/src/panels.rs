//! 差し替えられる画面領域。本体は配置と配線だけを受け持つ。

use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, Rect, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use ez_core::{BlockId, Builtin, DrawCommand};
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
        edit_group, set_curve_field, set_curve_kind, set_range,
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
    active_drag: Option<TrackId>,
}

impl StagePanel {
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
            let selected = (*ctx.selected_time_arg).map(|(block, param)| TrackId { block, param });
            let Some(id) = selected else {
                paint_hint(
                    ui,
                    inner,
                    "タイムラインでイージングを選んでください",
                    ctx.theme,
                );
                return;
            };
            let Some((_, args)) = easing_args(ctx.document.project(), id) else {
                paint_hint(ui, inner, "選んだ範囲には曲線がありません", ctx.theme);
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

fn paint_hint(ui: &Ui, rect: Rect, label: &str, theme: &Theme) {
    text::paint(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        text::SMALL,
        false,
        theme.text_primary_transparent,
    );
}

fn track_color(theme: &Theme, builtin: Builtin) -> Color32 {
    match builtin {
        Builtin::Easing | Builtin::BatchEasing => theme.motion_primary,
        Builtin::Queue | Builtin::HsvaQueue | Builtin::Effect => theme.control_primary,
        Builtin::Cbg | Builtin::Line | Builtin::Arc | Builtin::Shape | Builtin::Shockwave => {
            theme.looks_secondary
        }
        Builtin::Rotate
        | Builtin::Distance
        | Builtin::Direction
        | Builtin::Clamp
        | Builtin::Bezier => theme.sound_primary,
    }
}

fn selected_track(ctx: &PanelContext<'_>) -> Option<TrackId> {
    (*ctx.selected_time_arg).map(|(block, param)| TrackId { block, param })
}

impl Panel for TimelinePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let cache_key = (ctx.document_generation, ctx.document.revision());
        if self.cache_key != Some(cache_key) {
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

        let selected = selected_track(ctx);
        let tracks: Vec<Track> = self
            .ranges
            .iter()
            .map(|range| Track {
                id: range.id,
                label: range.label.clone(),
                group: range.group.clone(),
                color: track_color(ctx.theme, range.builtin),
                start: range.start,
                end: range.end,
                has_range: range.has_range,
                expression_range: range.expression_range,
                editable: range.editable,
                selected: Some(range.id) == selected,
            })
            .collect();
        let pending = self
            .ranges
            .iter()
            .find(|range| Some(range.id) == selected && !range.has_range && range.editable)
            .map(|range| range.id);

        let events = {
            let project = ctx.document.project();
            let mut input = TimelineInput::new(project.timeline.end.max(1.0), &tracks);
            input.sections = &project.timeline.sections;
            input.lyrics = &project.timeline.lyrics;
            input.sync = &project.timeline.sync;
            input.playback_beat = ctx.transport.beat(&project.timeline);
            input.playing = ctx.transport.is_playing();
            input.bpm = project.timeline.bpm;
            input.pending = pending;
            input.reveal = ctx.timeline_reveal.take();

            if ctx.waveform.is_some() {
                input.min_view_beat = (sound_start_beat(&project.timeline) - 1.0).min(-4.0);
            }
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

        let bpm = ctx.document.project().timeline.bpm;
        let offset = ctx.document.project().timeline.offset;
        for event in events {
            match event {
                TimelineEvent::Seek { beat } => {
                    ctx.transport.seek(offset + beat * 60.0 / bpm);
                }
                TimelineEvent::TrackSelected { id } => {
                    *ctx.selected_time_arg = Some((id.block, id.param));
                    *ctx.selected_block = Some(id.block);
                }
                TimelineEvent::TrackDragged { id, start, end } => {
                    self.active_drag = Some(id);
                    set_range(
                        ctx.document,
                        id,
                        start,
                        end,
                        Some(edit_group(id, RANGE_GROUP_SALT)),
                    );
                }
                TimelineEvent::TrackCommitted { id, start, end } => {
                    set_range(
                        ctx.document,
                        id,
                        start,
                        end,
                        Some(edit_group(id, RANGE_GROUP_SALT)),
                    );
                    ctx.document.end_group();
                    self.active_drag = None;
                }
                TimelineEvent::TrackCancelled { id, .. } => {
                    if self.active_drag == Some(id) {
                        ctx.document.rollback_last();
                    }
                    self.active_drag = None;
                }
                TimelineEvent::RangeCreated { id, start, end } => {
                    let group = edit_group(id, RANGE_GROUP_SALT);
                    set_range(ctx.document, id, start, end, Some(group));
                    ctx.document.end_group();
                }
            }
        }
    }
}
