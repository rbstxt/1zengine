//! 差し替えられる画面領域。今は枠と、タイムラインの基本操作だけを持つ。

use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use ez_core::BlockId;
use rw_theme::Theme;

use crate::{document::Document, layout, text, transport::Transport};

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
    pub theme: &'a Theme,
}

pub struct BlocksPanel;
pub struct StagePanel;

#[derive(Default)]
pub struct CurvePanel {
    velocity: bool,
}

pub struct TimelinePanel;

fn paint_panel_label(ui: &Ui, rect: Rect, label: &str, theme: &Theme) {
    text::paint(
        ui.painter(),
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        text::NORMAL,
        true,
        theme.text_primary,
    );
}

fn tab(ui: &mut Ui, rect: Rect, label: &str, selected: bool, theme: &Theme) -> egui::Response {
    let response = ui.allocate_rect(rect, Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            3.0,
            if selected {
                theme.ui_black_transparent
            } else {
                theme.ui_white_transparent
            },
        );
    }
    text::paint(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        text::SMALL,
        selected,
        theme.text_primary,
    );
    response
}

impl Panel for BlocksPanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let rect = ui.max_rect();
        let theme = ctx.theme;
        ui.painter().rect_filled(rect, 0.0, theme.ui_white);

        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 28.0));
        ui.painter().rect_filled(header, 0.0, theme.ui_tertiary);
        paint_panel_label(ui, header, "ブロック", theme);

        let project = ctx.document.project();
        let rows = [
            ("init", project.init.len(), theme.control_primary),
            ("frame", project.frame.len(), theme.motion_primary),
        ];
        for (index, (name, count, color)) in rows.into_iter().enumerate() {
            let top = header.bottom() + 12.0 + index as f32 * 54.0;
            if top + 44.0 > rect.bottom() {
                break;
            }
            text::paint(
                ui.painter(),
                pos2(rect.left() + 10.0, top),
                Align2::LEFT_TOP,
                name,
                text::SMALL,
                true,
                theme.text_primary_transparent,
            );
            let block = Rect::from_min_size(
                pos2(rect.left() + 10.0, top + 18.0),
                vec2((rect.width() - 20.0).max(24.0), 24.0),
            );
            ui.painter().rect_filled(block, 4.0, color);
            ui.painter().rect_stroke(
                block,
                4.0,
                Stroke::new(1.0, theme.ui_black_transparent),
                StrokeKind::Inside,
            );
            text::paint(
                ui.painter(),
                pos2(block.left() + 8.0, block.center().y),
                Align2::LEFT_CENTER,
                &format!("{count} 個"),
                text::SMALL,
                false,
                Color32::WHITE,
            );
        }
    }
}

impl Panel for StagePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let slot = ui.max_rect();
        let theme = ctx.theme;
        ui.painter().rect_filled(slot, 0.0, theme.ui_secondary);
        let stage = layout::fit_4_3(slot.shrink(4.0));
        ui.painter().rect_filled(stage, 0.0, Color32::BLACK);
        ui.painter().rect_stroke(
            stage,
            0.0,
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
    }
}

impl Panel for CurvePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let rect = ui.max_rect();
        let theme = ctx.theme;
        ui.painter().rect_filled(rect, 0.0, theme.ui_white);

        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 26.0));
        ui.painter().rect_filled(header, 0.0, theme.ui_tertiary);
        paint_panel_label(ui, header, "曲線", theme);

        let position_tab =
            Rect::from_min_size(pos2(rect.left() + 62.0, rect.top() + 3.0), vec2(48.0, 20.0));
        let velocity_tab = Rect::from_min_size(
            pos2(rect.left() + 114.0, rect.top() + 3.0),
            vec2(48.0, 20.0),
        );
        if tab(ui, position_tab, "位置", !self.velocity, theme).clicked() {
            self.velocity = false;
        }
        if tab(ui, velocity_tab, "速度", self.velocity, theme).clicked() {
            self.velocity = true;
        }

        let graph = Rect::from_min_max(
            pos2(rect.left() + 8.0, header.bottom() + 8.0),
            pos2(rect.right() - 8.0, rect.bottom() - 8.0),
        );
        if !graph.is_positive() {
            return;
        }
        ui.painter().rect_filled(graph, 0.0, theme.ui_secondary);
        let axis = Stroke::new(1.0, theme.ui_black_transparent);
        ui.painter()
            .line_segment([graph.left_bottom(), graph.right_bottom()], axis);
        ui.painter()
            .line_segment([graph.left_bottom(), graph.left_top()], axis);
        let zero_y = graph.bottom() - graph.height() * 0.25;
        ui.painter().line_segment(
            [pos2(graph.left(), zero_y), pos2(graph.right(), zero_y)],
            Stroke::new(1.0, theme.text_primary_transparent),
        );
        if self.velocity {
            ui.painter().line_segment(
                [graph.left_bottom(), graph.right_top()],
                Stroke::new(1.5, theme.looks_secondary),
            );
        } else {
            ui.painter().line_segment(
                [
                    pos2(graph.left(), graph.bottom() - graph.height() * 0.2),
                    pos2(graph.right(), graph.top() + graph.height() * 0.2),
                ],
                Stroke::new(1.5, theme.looks_secondary),
            );
        }
    }
}

impl Panel for TimelinePanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let rect = ui.max_rect();
        let theme = ctx.theme;
        ui.painter().rect_filled(rect, 0.0, theme.ui_white);
        if rect.width() < 24.0 || rect.height() < 20.0 {
            return;
        }

        let inner = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.top() + 4.0),
            pos2(rect.right() - 8.0, rect.bottom() - 5.0),
        );
        let response = ui.allocate_rect(inner, Sense::click_and_drag());
        let timeline = &ctx.document.project().timeline;
        let end_beat = timeline.end.max(1.0);
        let width = inner.width().max(1.0) as f64;
        let x_of = |beat: f64| inner.left() + (beat / end_beat * width) as f32;
        let play_beat = timeline.seconds_to_beat(ctx.transport.seconds());
        let loop_range = ctx.transport.loop_range();

        if let Some((start, end)) = loop_range {
            let a = x_of(timeline.seconds_to_beat(start));
            let b = x_of(timeline.seconds_to_beat(end));
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(a.min(b), inner.top()), pos2(a.max(b), inner.bottom())),
                0.0,
                theme.looks_light_transparent,
            );
        }

        let ruler_h = 22.0_f32.min(inner.height() * 0.45);
        let ruler = Rect::from_min_size(inner.min, vec2(inner.width(), ruler_h));
        ui.painter().rect_filled(ruler, 0.0, theme.ui_secondary);

        let px_per_beat = width / end_beat;
        let tick_step = if px_per_beat < 2.0 {
            4
        } else if px_per_beat < 5.0 {
            2
        } else {
            1
        };
        let label_step = if px_per_beat >= 18.0 {
            1
        } else if px_per_beat >= 9.0 {
            2
        } else if px_per_beat >= 4.5 {
            4
        } else {
            8
        };
        let end_i = end_beat.ceil() as i32;
        for beat_i in 0..=end_i {
            let beat = f64::from(beat_i);
            if beat > end_beat + 0.001 {
                break;
            }
            if beat_i % tick_step != 0 {
                continue;
            }
            let x = x_of(beat);
            let major = beat_i % label_step == 0;
            let tick_bottom = inner.bottom();
            let tick_top = if major {
                ruler.top() + 7.0
            } else {
                ruler.bottom() - 5.0
            };
            ui.painter().line_segment(
                [pos2(x, tick_top), pos2(x, tick_bottom)],
                Stroke::new(1.0, theme.ui_black_transparent),
            );
            if major {
                text::paint(
                    ui.painter(),
                    pos2(x + 2.0, ruler.top() + 2.0),
                    Align2::LEFT_TOP,
                    &beat_i.to_string(),
                    text::SMALL,
                    false,
                    theme.text_primary_transparent,
                );
            }
        }

        for &sync in &timeline.sync {
            if (0.0..=end_beat).contains(&sync) {
                let x = x_of(sync);
                ui.painter().line_segment(
                    [pos2(x, ruler.bottom()), pos2(x, inner.bottom())],
                    Stroke::new(1.0, theme.sound_primary),
                );
            }
        }

        let play_x = x_of(play_beat.clamp(0.0, end_beat));
        ui.painter().line_segment(
            [pos2(play_x, inner.top()), pos2(play_x, inner.bottom())],
            Stroke::new(2.0, theme.looks_secondary),
        );
        ui.painter().rect_stroke(
            inner,
            0.0,
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );

        if (response.drag_started() || response.dragged() || response.clicked())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ratio = ((pos.x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0);
            let beat = f64::from(ratio) * end_beat;
            ctx.transport.seek(timeline.beat_to_seconds(beat));
        }
    }
}
