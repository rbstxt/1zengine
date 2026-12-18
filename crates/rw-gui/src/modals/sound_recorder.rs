//! TurboWarp Sound Recorder modal (`components/record-modal/`, `components/meter/`,
//! `components/audio-trimmer/`, `containers/record-modal.jsx`, GPL-3.0).

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};

use egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, load::Bytes, pos2, vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, SoundRecorderState};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle, Weight},
};
use serde_json::{Value, json};

use super::frame;

// scratch-gui components/record-modal/record-modal.css:5 (.modal-content width: 600px)
const MODAL_WIDTH: f32 = 600.0;
// scratch-gui components/record-modal/record-modal.css:10 (.body padding: 1.5rem 2.25rem)
const PAD_X: f32 = 36.0;
const PAD_Y: f32 = 24.0;
// scratch-gui components/record-modal/record-modal.css:29,37 (.meter-container/.waveform-container height: 180px)
const VIS_HEIGHT: f32 = 180.0;
// scratch-gui components/record-modal/recording-step.jsx:41 (width={20}) + record-modal.css:20,22 (2*(3px pad + 1px border))
const METER_OUTER_W: f32 = 28.0;
// scratch-gui components/record-modal/record-modal.css:28 (.meter-container margin-right: 5px)
const METER_GAP: f32 = 5.0;
// scratch-gui components/record-modal/record-modal.css:60 (.main-button-row margin-top: 15px)
const MAIN_ROW_TOP_MARGIN: f32 = 15.0;
// scratch-gui components/record-modal/recording-step.jsx:77-78 (svg.record-button width/height="52")
const MAIN_BTN_SIZE: f32 = 52.0;
// scratch-gui components/record-modal/record-modal.css:42 (.help-text margin: 10px auto 0)
const MAIN_LABEL_GAP: f32 = 10.0;
// scratch-gui components/record-modal/record-modal.css:42,45,64 (8px pad * 2 + 52px icon + 10px gap + ~18px text)
const MAIN_ROW_HEIGHT: f32 = 96.0;
// scratch-gui components/record-modal/record-modal.css:78-83 (.button-row spacing below main-button-row)
const FOOTER_TOP_MARGIN: f32 = 16.0;
// scratch-gui components/record-modal/record-modal.css:86,91 (padding: 0.75rem 1rem; font-size: 0.85rem; 1px border)
const FOOTER_BTN_HEIGHT: f32 = 42.0;
// scratch-gui containers/record-modal.jsx (minimum non-zero trim selection length)
const MIN_TRIM_LENGTH: f64 = 0.01;

// scratch-gui components/audio-trimmer/audio-trimmer.css:4-6,104-110,128,138-144
// $trim-handle-width: 30px; $trim-handle-height: 30px; $trim-handle-border: 3px;
// img left: calc(3px * 1.5) = 4.5px; top-trim-handle top: calc(-30px + 3px) = -27px;
// bottom-trim-handle bottom: calc(-30px + 3px) = -27px -> top at height - 3px.
const HANDLE_SIZE: f32 = 30.0;
const LEFT_HANDLE_OFFSET_X: f32 = -25.5;
const RIGHT_HANDLE_OFFSET_X: f32 = -4.5;
const TOP_HANDLE_OFFSET_Y: f32 = -27.0;
const BOTTOM_HANDLE_OFFSET_Y: f32 = -3.0;

// scratch-gui components/record-modal/record-modal.css:44 (.help-text color: rgb(167, 170, 181))
const HELP_TEXT_COLOR: Color32 = Color32::from_rgb(167, 170, 181);
// scratch-gui components/meter/meter.css:4,9,14 (.green/.yellow/.red fill)
const METER_GREEN: Color32 = Color32::from_rgb(0xAB, 0xDC, 0xAA);
const METER_YELLOW: Color32 = Color32::from_rgb(0xFB, 0xDB, 0x82);
const METER_RED: Color32 = Color32::from_rgb(0xFB, 0xC2, 0x8E);

const ICON_STOP_RECORDING: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/gui/components/record-modal/icon--stop-recording.svg"
));
const ICON_PLAY: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/gui/components/record-modal/icon--play.svg"
));
const ICON_STOP_PLAYBACK: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/gui/components/record-modal/icon--stop-playback.svg"
));
const ICON_BACK: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/gui/components/record-modal/icon--back.svg"
));
const ICON_HANDLE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/gui/components/audio-trimmer/icon--handle.svg"
));

static NEXT_WAVEFORM_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrimSide {
    Start,
    End,
}

#[derive(Clone, Debug, Default)]
struct TrimDrag {
    side: Option<TrimSide>,
    press_x: f32,
    initial_start: f64,
    initial_end: f64,
}

#[derive(Clone)]
struct CachedWaveform {
    key: (usize, u32, u32, u32, u32, u32),
    uri: String,
    bytes: Bytes,
}

pub fn show(ctx: &egui::Context, app: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let state = &mut app.modals.recorder;
    let now = ctx.input(|i| i.time);
    update_playhead(ctx, state, now);

    let spec = frame::ModalSpec::new(rw_i18n::t("gui.recordModal.title", "Record Sound"))
        .width(MODAL_WIDTH);
    let mut commands: Vec<(&'static str, Value)> = Vec::new();
    let rtl = rw_i18n::is_rtl();

    let modal = frame::modal(ctx, theme, "record-sound", &spec, |ui, body| {
        let total_height = if state.has_samples {
            PAD_Y
                + VIS_HEIGHT
                + MAIN_ROW_TOP_MARGIN
                + MAIN_ROW_HEIGHT
                + FOOTER_TOP_MARGIN
                + FOOTER_BTN_HEIGHT
                + PAD_Y
        } else {
            PAD_Y + VIS_HEIGHT + MAIN_ROW_TOP_MARGIN + MAIN_ROW_HEIGHT + PAD_Y
        };
        let (alloc, _) = ui.allocate_exact_size(vec2(body.width(), total_height), Sense::hover());
        let content = Rect::from_min_max(
            pos2(alloc.left() + PAD_X, alloc.top() + PAD_Y),
            pos2(alloc.right() - PAD_X, alloc.bottom() - PAD_Y),
        );

        let vis_rect = Rect::from_min_size(content.min, vec2(content.width(), VIS_HEIGHT));
        let (meter_box, wave_box) = if rtl {
            let meter = Rect::from_min_size(
                pos2(vis_rect.right() - METER_OUTER_W, vis_rect.top()),
                vec2(METER_OUTER_W, VIS_HEIGHT),
            );
            let wave = Rect::from_min_max(
                vis_rect.min,
                pos2(meter.left() - METER_GAP, vis_rect.bottom()),
            );
            (meter, wave)
        } else {
            let meter = Rect::from_min_size(vis_rect.min, vec2(METER_OUTER_W, VIS_HEIGHT));
            let wave = Rect::from_min_max(
                pos2(meter.right() + METER_GAP, vis_rect.top()),
                vis_rect.max,
            );
            (meter, wave)
        };

        let meter_level = if state.has_samples { 0.0 } else { state.level };
        paint_meter_box(ui, meter_box, meter_level, theme);
        paint_waveform_box(ui, wave_box, state, theme, rtl, &mut commands);

        let main_row = Rect::from_min_size(
            pos2(content.left(), vis_rect.bottom() + MAIN_ROW_TOP_MARGIN),
            vec2(content.width(), MAIN_ROW_HEIGHT),
        );
        if state.has_samples {
            paint_playback_main_button(ui, main_row, state, theme, now, &mut commands);
            let footer_row = Rect::from_min_size(
                pos2(content.left(), main_row.bottom() + FOOTER_TOP_MARGIN),
                vec2(content.width(), FOOTER_BTN_HEIGHT),
            );
            paint_playback_footer(ui, footer_row, state, theme, rtl, &mut commands);
        } else if state.error.is_none() {
            paint_record_main_button(ui, main_row, state, theme, &mut commands);
        }
    });

    if modal.close {
        clear_cached_waveform(ctx);
        app.modals.close();
        send(rt, "soundRecorder.cancel", json!([]));
    } else {
        for (method, args) in commands {
            send(rt, method, args);
        }
    }
}

fn update_playhead(ctx: &egui::Context, state: &mut SoundRecorderState, now: f64) {
    if !state.playing {
        return;
    }
    let duration = if state.sample_rate > 0 {
        state.sample_count as f64 / f64::from(state.sample_rate)
    } else {
        0.0
    };
    if duration <= 0.0 {
        state.playing = false;
        state.playhead = None;
        state.playback_started_at = None;
        return;
    }
    let started_at = *state.playback_started_at.get_or_insert(now);
    let elapsed = (now - started_at).max(0.0);
    let pos = state.trim_start + elapsed / duration;
    if pos < state.trim_end {
        state.playhead = Some(pos);
        ctx.request_repaint();
    } else {
        state.playhead = Some(state.trim_end);
        // Let soundRecorderPlaybackEnded clear `playing`, with a small safety cutoff.
        if elapsed > (state.trim_end - state.trim_start) * duration + 0.35 {
            state.playing = false;
            state.playhead = None;
            state.playback_started_at = None;
        } else {
            ctx.request_repaint();
        }
    }
}

fn paint_meter_box(ui: &Ui, outer: Rect, level: f32, theme: &Theme) {
    // scratch-gui components/record-modal/record-modal.css:18-22 (border: 1px; border-radius: 5px; padding: 3px)
    // scratch-gui components/meter/meter.jsx:12-23 (11 green, 5 yellow, 3 red; barSpacing: 2.5; barRounding: 3)
    // scratch-gui components/meter/meter.css:30-31 (.mask background: $ui-primary; opacity: 0.75)
    let painter = ui.painter();
    painter.rect(
        outer,
        CornerRadius::same(5),
        theme.ui_primary,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    let inner = outer.shrink(4.0);
    let n_green = 11usize;
    let n_yellow = 5usize;
    let n_red = 3usize;
    let n_bars = n_green + n_yellow + n_red;
    let bar_spacing = 2.5f32;
    let bar_rounding = 3.0f32;
    let bar_height = (inner.height() - bar_spacing * (n_bars + 1) as f32) / n_bars as f32;
    let bar_w = (inner.width() - 2.0).max(1.0);

    for index in 0..n_bars {
        let color = if index < n_green {
            METER_GREEN
        } else if index < n_green + n_yellow {
            METER_YELLOW
        } else {
            METER_RED
        };
        let y = inner.bottom() - (bar_spacing + bar_height) * (index + 1) as f32;
        let rect = Rect::from_min_size(pos2(inner.left() + 1.0, y), vec2(bar_w, bar_height));
        painter.rect_filled(rect, bar_rounding, color);
    }

    let clamped = level.clamp(0.0, 1.0);
    let n_unlit = n_bars.saturating_sub((clamped * n_bars as f32).floor() as usize);
    let mask_h = ((n_unlit as f32 * (bar_height + bar_spacing)) + bar_spacing / 2.0)
        .clamp(0.0, inner.height());
    if mask_h > 0.0 {
        let mask_color = Color32::from_rgba_unmultiplied(
            theme.ui_primary.r(),
            theme.ui_primary.g(),
            theme.ui_primary.b(),
            191, // 0.75 opacity matching meter.css
        );
        painter.rect_filled(
            Rect::from_min_size(inner.min, vec2(inner.width(), mask_h)),
            0.0,
            mask_color,
        );
    }
}

fn paint_waveform_box(
    ui: &mut Ui,
    outer: Rect,
    state: &mut SoundRecorderState,
    theme: &Theme,
    rtl: bool,
    commands: &mut Vec<(&'static str, Value)>,
) {
    let painter = ui.painter().clone();
    painter.rect(
        outer,
        CornerRadius::same(5),
        theme.ui_primary,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    let box_inner = outer.shrink(1.0);
    let padded = outer.shrink(4.0);

    if let Some(error) = state.error.clone() {
        let style = TextStyle::gui(14.0);
        let msg_layout = text::layout(
            ui.ctx(),
            &error,
            style,
            Overflow::Wrap(padded.width() - 24.0),
        );
        let btn_label = rw_i18n::t("gui.recordingStep.retry", "Try again");
        // scratch-gui components/record-modal/record-modal.css:90-91 (font-weight: 600; font-size: 0.85rem)
        let btn_style = TextStyle::gui(13.6).weight(Weight::SemiBold);
        let btn_w = (text::measure_width(ui.ctx(), &btn_label, btn_style) + 32.0).max(100.0);
        let btn_h = 36.0;
        let total_h = msg_layout.size.y + 16.0 + btn_h;
        let top = padded.center().y - total_h / 2.0;
        let mut y = top;
        for line in &msg_layout.lines {
            let x = padded.center().x - line.width / 2.0;
            text::paint_baseline(
                &painter,
                pos2(x, y + line.baseline),
                &line.text,
                style,
                theme.text_primary,
            );
            y += line.height;
        }
        let btn_rect = Rect::from_center_size(
            pos2(
                padded.center().x,
                top + msg_layout.size.y + 16.0 + btn_h / 2.0,
            ),
            vec2(btn_w, btn_h),
        );
        let resp = ui
            .interact(btn_rect, Id::unique("rw_recorder_retry"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        painter.rect_filled(btn_rect, 4.0, theme.looks_secondary);
        text::paint_aligned(
            &painter,
            btn_rect.center(),
            Align2::CENTER_CENTER,
            &btn_label,
            btn_style,
            Color32::WHITE,
        );
        if resp.clicked() {
            state.error = None;
            state.ready = false;
            commands.push(("soundRecorder.listen", json!([])));
        }
        return;
    }

    if state.has_samples {
        let wave_rect = Rect::from_center_size(
            padded.center(),
            vec2(padded.width(), 150.0_f32.min(padded.height())),
        );
        paint_smooth_waveform(ui, wave_rect, &state.levels, 480.0, 150.0);
        paint_audio_trimmer(ui, box_inner, state, theme, commands);
        return;
    }

    if state.recording && !state.live_levels.is_empty() {
        let wave_rect = Rect::from_center_size(
            padded.center(),
            vec2(padded.width(), 150.0_f32.min(padded.height())),
        );
        paint_smooth_waveform(ui, wave_rect, &state.live_levels, 440.0, 150.0);
        return;
    }

    let help = if state.ready {
        rw_i18n::t(
            "gui.recordingStep.beginRecord",
            "Begin recording by clicking the button below",
        )
    } else {
        let arrow = if rtl {
            "↗️ \u{00A0}"
        } else {
            "↖️ \u{00A0}"
        };
        let template = rw_i18n::t(
            "gui.recordingStep.permission",
            "{arrow}We need your permission to use your microphone",
        );
        if template.contains("{arrow}") {
            template.replace("{arrow}", arrow)
        } else {
            format!("{arrow}{template}")
        }
    };
    let style = TextStyle::gui(15.2).weight(Weight::Medium);
    let layout = text::layout(
        ui.ctx(),
        &help,
        style,
        Overflow::Wrap(padded.width() - 24.0),
    );
    let mut y = padded.center().y - layout.size.y / 2.0;
    for line in &layout.lines {
        let x = padded.center().x - line.width / 2.0;
        text::paint_baseline(
            &painter,
            pos2(x, y + line.baseline),
            &line.text,
            style,
            HELP_TEXT_COLOR,
        );
        y += line.height;
    }
}

fn paint_audio_trimmer(
    ui: &mut Ui,
    inner: Rect,
    state: &mut SoundRecorderState,
    theme: &Theme,
    commands: &mut Vec<(&'static str, Value)>,
) {
    let drag_id = Id::unique("rw_recorder_trim_drag");
    let mut drag = ui
        .ctx()
        .data(|d| d.get_temp::<TrimDrag>(drag_id))
        .unwrap_or_default();

    let (pressed, released, down, pointer) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.primary_down(),
            i.pointer.interact_pos(),
        )
    });

    let x0 = inner.left() + (state.trim_start * f64::from(inner.width())) as f32;
    let x1 = inner.left() + (state.trim_end * f64::from(inner.width())) as f32;
    let top_y = inner.top() + TOP_HANDLE_OFFSET_Y;
    let bottom_y = inner.bottom() + BOTTOM_HANDLE_OFFSET_Y;

    let left_mask = Rect::from_min_max(inner.min, pos2(x0, inner.bottom()));
    let right_mask = Rect::from_min_max(pos2(x1, inner.top()), inner.max);
    let left_top_handle = Rect::from_min_size(
        pos2(x0 + LEFT_HANDLE_OFFSET_X, top_y),
        Vec2::splat(HANDLE_SIZE),
    );
    let left_bottom_handle = Rect::from_min_size(
        pos2(x0 + LEFT_HANDLE_OFFSET_X, bottom_y),
        Vec2::splat(HANDLE_SIZE),
    );
    let right_top_handle = Rect::from_min_size(
        pos2(x1 + RIGHT_HANDLE_OFFSET_X, top_y),
        Vec2::splat(HANDLE_SIZE),
    );
    let right_bottom_handle = Rect::from_min_size(
        pos2(x1 + RIGHT_HANDLE_OFFSET_X, bottom_y),
        Vec2::splat(HANDLE_SIZE),
    );
    let left_line_hit =
        Rect::from_min_max(pos2(x0 - 4.0, inner.top()), pos2(x0 + 4.0, inner.bottom()));
    let right_line_hit =
        Rect::from_min_max(pos2(x1 - 4.0, inner.top()), pos2(x1 + 4.0, inner.bottom()));

    let hit_side = |pos: Pos2| {
        if left_top_handle.contains(pos)
            || left_bottom_handle.contains(pos)
            || left_line_hit.contains(pos)
            || (left_mask.width() > 1.0 && left_mask.contains(pos))
        {
            Some(TrimSide::Start)
        } else if right_top_handle.contains(pos)
            || right_bottom_handle.contains(pos)
            || right_line_hit.contains(pos)
            || (right_mask.width() > 1.0 && right_mask.contains(pos))
        {
            Some(TrimSide::End)
        } else {
            None
        }
    };

    if pressed
        && let Some(pos) = pointer
        && let Some(side) = hit_side(pos)
    {
        drag = TrimDrag {
            side: Some(side),
            press_x: pos.x,
            initial_start: state.trim_start,
            initial_end: state.trim_end,
        };
        if state.playing {
            state.playing = false;
            state.playhead = None;
            state.playback_started_at = None;
            commands.push(("soundRecorder.stopPlayback", json!([])));
        }
    }

    if down
        && let Some(pos) = pointer
        && let Some(side) = drag.side
    {
        let delta = f64::from(pos.x - drag.press_x) / f64::from(inner.width().max(1.0));
        match side {
            TrimSide::Start => {
                let max_start = (state.trim_end - MIN_TRIM_LENGTH).max(0.0);
                state.trim_start = (drag.initial_start + delta).clamp(0.0, max_start);
            }
            TrimSide::End => {
                let min_end = (state.trim_start + MIN_TRIM_LENGTH).min(1.0);
                state.trim_end = (drag.initial_end + delta).clamp(min_end, 1.0);
            }
        }
    }

    if released {
        drag.side = None;
    }

    if let Some(pos) = pointer
        && (drag.side.is_some() || hit_side(pos).is_some())
    {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    ui.ctx().data_mut(|d| d.insert_temp(drag_id, drag));

    // Recompute x0/x1 after any drag update so paint is lag-free.
    let x0 = inner.left() + (state.trim_start * f64::from(inner.width())) as f32;
    let x1 = inner.left() + (state.trim_end * f64::from(inner.width())) as f32;
    let left_mask = Rect::from_min_max(inner.min, pos2(x0, inner.bottom()));
    let right_mask = Rect::from_min_max(pos2(x1, inner.top()), inner.max);

    paint_striped_mask(
        ui.painter(),
        left_mask,
        CornerRadius {
            nw: 4,
            ne: 0,
            sw: 4,
            se: 0,
        },
        theme,
    );
    paint_striped_mask(
        ui.painter(),
        right_mask,
        CornerRadius {
            nw: 0,
            ne: 4,
            sw: 0,
            se: 4,
        },
        theme,
    );

    let painter = ui.painter().clone();
    painter.rect_filled(
        Rect::from_min_max(pos2(x0 - 1.0, inner.top()), pos2(x0 + 1.0, inner.bottom())),
        0.0,
        theme.red_tertiary,
    );
    painter.rect_filled(
        Rect::from_min_max(pos2(x1 - 1.0, inner.top()), pos2(x1 + 1.0, inner.bottom())),
        0.0,
        theme.red_tertiary,
    );

    if let Some(playhead) = state.playhead {
        let px = inner.left() + (playhead.clamp(0.0, 1.0) * f64::from(inner.width())) as f32;
        painter.rect_filled(
            Rect::from_min_max(pos2(px, inner.top()), pos2(px + 1.0, inner.bottom())),
            0.0,
            theme.looks_secondary,
        );
    }

    // Handles protrude above and below the waveform box (matching audio-trimmer.css).
    let handle_color = theme.red_primary;
    paint_recolored_svg(
        ui,
        "recorder-handle",
        ICON_HANDLE,
        Rect::from_min_size(
            pos2(x0 + LEFT_HANDLE_OFFSET_X, top_y),
            Vec2::splat(HANDLE_SIZE),
        ),
        handle_color,
        1.0,
        false,
        true,
    );
    paint_recolored_svg(
        ui,
        "recorder-handle",
        ICON_HANDLE,
        Rect::from_min_size(
            pos2(x0 + LEFT_HANDLE_OFFSET_X, bottom_y),
            Vec2::splat(HANDLE_SIZE),
        ),
        handle_color,
        1.0,
        false,
        false,
    );
    paint_recolored_svg(
        ui,
        "recorder-handle",
        ICON_HANDLE,
        Rect::from_min_size(
            pos2(x1 + RIGHT_HANDLE_OFFSET_X, top_y),
            Vec2::splat(HANDLE_SIZE),
        ),
        handle_color,
        1.0,
        true,
        true,
    );
    paint_recolored_svg(
        ui,
        "recorder-handle",
        ICON_HANDLE,
        Rect::from_min_size(
            pos2(x1 + RIGHT_HANDLE_OFFSET_X, bottom_y),
            Vec2::splat(HANDLE_SIZE),
        ),
        handle_color,
        1.0,
        true,
        false,
    );
}

fn paint_striped_mask(painter: &egui::Painter, rect: Rect, radius: CornerRadius, theme: &Theme) {
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return;
    }
    let primary = Color32::from_rgba_unmultiplied(
        theme.red_primary.r(),
        theme.red_primary.g(),
        theme.red_primary.b(),
        128,
    );
    let tertiary = Color32::from_rgba_unmultiplied(
        theme.red_tertiary.r(),
        theme.red_tertiary.g(),
        theme.red_tertiary.b(),
        128,
    );
    let clipped = painter.with_clip_rect(rect);
    clipped.rect_filled(rect, radius, tertiary);

    // 45-degree repeating stripes ($stripe-size = 10px, period = 20px along the diagonal).
    let step = 20.0 * std::f32::consts::SQRT_2;
    let band = 10.0 * std::f32::consts::SQRT_2;
    let h = rect.height();
    let mut start_x = rect.left() - h;
    while start_x < rect.right() + h {
        let poly = vec![
            pos2(start_x, rect.bottom()),
            pos2(start_x + band, rect.bottom()),
            pos2(start_x + band + h, rect.top()),
            pos2(start_x + h, rect.top()),
        ];
        clipped.add(Shape::convex_polygon(poly, primary, Stroke::NONE));
        start_x += step;
    }
    painter.rect(
        rect,
        radius,
        Color32::TRANSPARENT,
        Stroke::new(1.0, tertiary),
        StrokeKind::Inside,
    );
}

fn paint_record_main_button(
    ui: &mut Ui,
    row: Rect,
    state: &mut SoundRecorderState,
    theme: &Theme,
    commands: &mut Vec<(&'static str, Value)>,
) {
    let label = if state.recording {
        rw_i18n::t("gui.recordingStep.stop", "Stop recording")
    } else {
        rw_i18n::t("gui.recordingStep.record", "Record")
    };
    let style = TextStyle::gui(15.2).weight(Weight::Medium);
    let label_w = text::measure_width(ui.ctx(), &label, style);
    let hit_w = label_w.max(MAIN_BTN_SIZE) + 24.0;
    let hit_rect = Rect::from_center_size(row.center(), vec2(hit_w, row.height()));
    let enabled = state.ready || state.recording;
    let mut resp = ui.interact(
        hit_rect,
        Id::unique("rw_recorder_main_btn"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let circle_center = pos2(row.center().x, row.top() + 8.0 + MAIN_BTN_SIZE / 2.0);
    let opacity = if enabled { 1.0 } else { 0.25 };
    let painter = ui.painter().clone();

    if state.recording {
        let icon_rect = Rect::from_center_size(circle_center, Vec2::splat(MAIN_BTN_SIZE));
        let source = egui::ImageSource::Bytes {
            uri: Cow::Borrowed("bytes://gui/components/record-modal/icon--stop-recording.svg"),
            bytes: Bytes::Static(ICON_STOP_RECORDING),
        };
        egui::Image::new(source)
            .fit_to_exact_size(icon_rect.size())
            .paint_at(ui, icon_rect);
    } else {
        if state.ready {
            let halo_r = 27.0 + state.level.clamp(0.0, 1.0) * 5.0;
            let halo = Color32::from_rgba_unmultiplied(
                theme.red_primary.r(),
                theme.red_primary.g(),
                theme.red_primary.b(),
                51, // 0.2 opacity
            );
            painter.circle_filled(circle_center, halo_r, halo);
        }
        let fill = theme.red_primary.gamma_multiply(opacity);
        let stroke = theme.red_tertiary.gamma_multiply(opacity);
        painter.circle(circle_center, 25.0, fill, Stroke::new(1.0, stroke));
    }

    let text_color = theme.red_primary.gamma_multiply(opacity);
    text::paint_aligned(
        &painter,
        pos2(
            row.center().x,
            circle_center.y + MAIN_BTN_SIZE / 2.0 + MAIN_LABEL_GAP,
        ),
        Align2::CENTER_TOP,
        &label,
        style,
        text_color,
    );

    if enabled && resp.clicked() {
        if state.recording {
            state.recording = false;
            commands.push(("soundRecorder.stop", json!([])));
        } else {
            state.recording = true;
            state.live_levels.clear();
            commands.push(("soundRecorder.start", json!([])));
        }
    }
}

fn paint_playback_main_button(
    ui: &mut Ui,
    row: Rect,
    state: &mut SoundRecorderState,
    theme: &Theme,
    now: f64,
    commands: &mut Vec<(&'static str, Value)>,
) {
    let label = if state.playing {
        rw_i18n::t("gui.playbackStep.stopMsg", "Stop")
    } else {
        rw_i18n::t("gui.playbackStep.playMsg", "Play")
    };
    let style = TextStyle::gui(15.2).weight(Weight::Medium);
    let label_w = text::measure_width(ui.ctx(), &label, style);
    let hit_w = label_w.max(MAIN_BTN_SIZE) + 24.0;
    let hit_rect = Rect::from_center_size(row.center(), vec2(hit_w, row.height()));
    let resp = ui
        .interact(hit_rect, Id::unique("rw_recorder_play_btn"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    let icon_center = pos2(row.center().x, row.top() + 8.0 + MAIN_BTN_SIZE / 2.0);
    let icon_rect = Rect::from_center_size(icon_center, Vec2::splat(MAIN_BTN_SIZE));
    if state.playing {
        paint_recolored_svg(
            ui,
            "recorder-stop-playback",
            ICON_STOP_PLAYBACK,
            icon_rect,
            theme.looks_secondary,
            1.0,
            false,
            false,
        );
    } else {
        paint_recolored_svg(
            ui,
            "recorder-play",
            ICON_PLAY,
            icon_rect,
            theme.looks_secondary,
            1.0,
            false,
            false,
        );
    }
    text::paint_aligned(
        ui.painter(),
        pos2(
            row.center().x,
            icon_center.y + MAIN_BTN_SIZE / 2.0 + MAIN_LABEL_GAP,
        ),
        Align2::CENTER_TOP,
        &label,
        style,
        theme.looks_secondary,
    );

    if resp.clicked() {
        if state.playing {
            state.playing = false;
            state.playhead = None;
            state.playback_started_at = None;
            commands.push(("soundRecorder.stopPlayback", json!([])));
        } else {
            state.playing = true;
            state.playhead = Some(state.trim_start);
            state.playback_started_at = Some(now);
            commands.push((
                "soundRecorder.play",
                json!([{"trimStart": state.trim_start, "trimEnd": state.trim_end}]),
            ));
        }
    }
}

fn paint_playback_footer(
    ui: &mut Ui,
    row: Rect,
    state: &mut SoundRecorderState,
    theme: &Theme,
    rtl: bool,
    commands: &mut Vec<(&'static str, Value)>,
) {
    // scratch-gui components/record-modal/record-modal.css:90-91 (font-weight: 600; font-size: 0.85rem)
    let style = TextStyle::gui(13.6).weight(Weight::SemiBold);
    let rerecord_label = rw_i18n::t("gui.playbackStep.reRecordMsg", "Re-record");
    let save_label = if state.encoding {
        rw_i18n::t("gui.playbackStep.loadingMsg", "Loading...")
    } else {
        rw_i18n::t("gui.playbackStep.saveMsg", "Save")
    };

    let back_icon_size = vec2(18.0, 8.0);
    let back_icon_w = back_icon_size.x;
    let back_gap = 6.0;
    let rerecord_text_w = text::measure_width(ui.ctx(), &rerecord_label, style);
    let rerecord_w = (16.0 + back_icon_w + back_gap + rerecord_text_w + 16.0).max(110.0);
    let save_text_w = text::measure_width(ui.ctx(), &save_label, style);
    let save_w = (16.0 + save_text_w + 16.0).max(76.0);

    let (rerecord_rect, save_rect) = if rtl {
        (
            Rect::from_min_size(
                pos2(row.right() - rerecord_w, row.top()),
                vec2(rerecord_w, row.height()),
            ),
            Rect::from_min_size(row.min, vec2(save_w, row.height())),
        )
    } else {
        (
            Rect::from_min_size(row.min, vec2(rerecord_w, row.height())),
            Rect::from_min_size(
                pos2(row.right() - save_w, row.top()),
                vec2(save_w, row.height()),
            ),
        )
    };

    // Re-record button
    let rerecord_resp = ui
        .interact(
            rerecord_rect,
            Id::unique("rw_recorder_rerecord"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter().clone();
    painter.rect(
        rerecord_rect,
        CornerRadius::same(4),
        theme.ui_white,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    let content_w = back_icon_w + back_gap + rerecord_text_w;
    let content_left = rerecord_rect.center().x - content_w / 2.0;
    let (icon_rect, text_anchor, text_align) = if rtl {
        (
            Rect::from_center_size(
                pos2(
                    content_left + content_w - back_icon_w / 2.0,
                    rerecord_rect.center().y,
                ),
                back_icon_size,
            ),
            pos2(content_left + rerecord_text_w, rerecord_rect.center().y),
            Align2::RIGHT_CENTER,
        )
    } else {
        (
            Rect::from_center_size(
                pos2(content_left + back_icon_w / 2.0, rerecord_rect.center().y),
                back_icon_size,
            ),
            pos2(
                content_left + back_icon_w + back_gap,
                rerecord_rect.center().y,
            ),
            Align2::LEFT_CENTER,
        )
    };
    paint_recolored_svg(
        ui,
        "recorder-back",
        ICON_BACK,
        icon_rect,
        theme.looks_secondary,
        1.0,
        rtl,
        false,
    );
    text::paint_aligned(
        &painter,
        text_anchor,
        text_align,
        &rerecord_label,
        style,
        theme.looks_secondary,
    );
    if rerecord_resp.clicked() {
        state.has_samples = false;
        state.levels.clear();
        state.live_levels.clear();
        state.playing = false;
        state.playhead = None;
        state.playback_started_at = None;
        state.ready = false;
        state.recording = false;
        state.error = None;
        commands.push(("soundRecorder.stopPlayback", json!([])));
        commands.push(("soundRecorder.listen", json!([])));
    }

    // Save button
    let can_save = !state.encoding && state.trim_start < state.trim_end;
    let mut save_resp = ui.interact(
        save_rect,
        Id::unique("rw_recorder_save"),
        if can_save {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if can_save {
        save_resp = save_resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let save_alpha = if can_save { 1.0 } else { 0.5 };
    painter.rect_filled(
        save_rect,
        CornerRadius::same(4),
        theme.looks_secondary.gamma_multiply(save_alpha),
    );
    text::paint_aligned(
        &painter,
        save_rect.center(),
        Align2::CENTER_CENTER,
        &save_label,
        style,
        Color32::WHITE.gamma_multiply(save_alpha),
    );
    if can_save && save_resp.clicked() {
        state.encoding = true;
        state.playing = false;
        state.playhead = None;
        state.playback_started_at = None;
        commands.push((
            "soundRecorder.encode",
            json!([{
                "trimStart": state.trim_start,
                "trimEnd": state.trim_end,
                "add": true
            }]),
        ));
    }
}

fn paint_smooth_waveform(ui: &mut Ui, rect: Rect, levels: &[f32], viewbox_w: f32, viewbox_h: f32) {
    if levels.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let ppp = ui.pixels_per_point().max(1.0);
    let phys_w = (rect.width() * ppp).ceil().max(1.0) as u32;
    let phys_h = (rect.height() * ppp).ceil().max(1.0) as u32;
    let last_bits = levels.last().copied().unwrap_or(0.0).to_bits();
    let first_bits = levels.first().copied().unwrap_or(0.0).to_bits();
    let key = (
        levels.len(),
        first_bits,
        last_bits,
        phys_w,
        phys_h,
        viewbox_w.to_bits(),
    );
    let cache_id = Id::unique("rw_recorder_waveform_svg");

    let (uri, bytes) = ui.ctx().data_mut(|d| {
        if let Some(cached) = d.get_temp::<CachedWaveform>(cache_id)
            && cached.key == key
        {
            return (cached.uri, cached.bytes);
        }
        if let Some(old) = d.get_temp::<CachedWaveform>(cache_id) {
            ui.ctx().forget_image(&old.uri);
        }
        let path_d = build_waveform_path(levels, viewbox_w, viewbox_h);
        let scale_x = rect.width() * ppp / viewbox_w;
        let scale_y = rect.height() * ppp / viewbox_h;
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{phys_w}" height="{phys_h}" viewBox="0 0 {phys_w} {phys_h}"><g transform="scale({scale_x}, {neg_scale_y}) translate(0, {ty})"><path fill="#de91de" stroke="#bd42bd" stroke-width="1" stroke-linejoin="round" d="{path_d}"/></g></svg>"##,
            neg_scale_y = -scale_y,
            ty = -viewbox_h / 2.0,
        );
        let id = NEXT_WAVEFORM_ID.fetch_add(1, Ordering::Relaxed);
        let uri = format!("bytes://rw-gui/recorder-waveform-{id}.svg");
        let bytes = Bytes::from(svg.into_bytes());
        d.insert_temp(
            cache_id,
            CachedWaveform {
                key,
                uri: uri.clone(),
                bytes: bytes.clone(),
            },
        );
        (uri, bytes)
    });

    let target = Rect::from_min_size(rect.min, vec2(phys_w as f32 / ppp, phys_h as f32 / ppp));
    let source = egui::ImageSource::Bytes {
        uri: Cow::Owned(uri),
        bytes,
    };
    let mut clipped = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    clipped.set_clip_rect(ui.clip_rect().intersect(rect));
    egui::Image::new(source)
        .fit_to_exact_size(target.size())
        .paint_at(&clipped, target);
}

fn clear_cached_waveform(ctx: &egui::Context) {
    let cache_id = Id::unique("rw_recorder_waveform_svg");
    if let Some(old) = ctx.data_mut(|d| {
        let prev = d.get_temp::<CachedWaveform>(cache_id);
        d.remove::<CachedWaveform>(cache_id);
        prev
    }) {
        ctx.forget_image(&old.uri);
    }
}

fn build_waveform_path(levels: &[f32], width: f32, height: f32) -> String {
    let take_every_n = (levels.len() as f64 / f64::from(width)).ceil() as usize;
    let mut filtered: Vec<f32> = if take_every_n <= 1 {
        levels.to_vec()
    } else {
        levels.iter().step_by(take_every_n).copied().collect()
    };
    if filtered.len() == 1 {
        filtered.push(filtered[0]);
    }
    let max_index = filtered.len().saturating_sub(1);
    let mut outline = Vec::with_capacity(filtered.len() * 2);
    for (i, &v) in filtered.iter().enumerate() {
        let x = if max_index == 0 {
            0.0
        } else {
            width * (i as f32 / max_index as f32)
        };
        outline.push(pos2(x, height * v / 2.0));
    }
    for (i, &v) in filtered.iter().rev().enumerate() {
        let x = if max_index == 0 {
            width
        } else {
            width * (1.0 - (i as f32 / max_index as f32))
        };
        let y = -height * v / 2.0;
        outline.push(pos2(x, if y == 0.0 { 0.0 } else { y }));
    }

    let mut d = String::with_capacity(outline.len() * 28 + 16);
    d.push_str("M0 0");
    let n = outline.len();
    for i in 0..n {
        let p = outline[i];
        let next = outline[if i + 1 < n { i + 1 } else { 0 }];
        let _ = write!(
            d,
            "Q{} {} {} {} ",
            p.x,
            p.y,
            (p.x + next.x) / 2.0,
            (p.y + next.y) / 2.0,
        );
    }
    d.push('Z');
    d
}

#[allow(clippy::too_many_arguments)]
fn paint_recolored_svg(
    ui: &Ui,
    name: &'static str,
    raw_svg: &'static [u8],
    rect: Rect,
    color: Color32,
    opacity: f32,
    flip_x: bool,
    flip_y: bool,
) {
    type CacheMap = HashMap<(&'static str, [u8; 4]), (Bytes, &'static str)>;
    static CACHE: OnceLock<Mutex<CacheMap>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let (bytes, uri) = {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        let (bytes, uri) = guard.entry((name, color.to_array())).or_insert_with(|| {
            let text = std::str::from_utf8(raw_svg).unwrap_or_default();
            let recolored = recolor_svg(text, color);
            let uri: &'static str = Box::leak(
                format!(
                    "bytes://rw-gui/{name}-{:02x}{:02x}{:02x}.svg",
                    color.r(),
                    color.g(),
                    color.b()
                )
                .into_boxed_str(),
            );
            (Bytes::from(recolored.into_bytes()), uri)
        });
        (bytes.clone(), *uri)
    };
    let source = egui::ImageSource::Bytes {
        uri: Cow::Borrowed(uri),
        bytes,
    };
    let mut image = egui::Image::new(source)
        .maintain_aspect_ratio(false)
        .fit_to_exact_size(rect.size());
    let mut uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if flip_x {
        uv = Rect::from_min_max(pos2(1.0, uv.top()), pos2(0.0, uv.bottom()));
    }
    if flip_y {
        uv = Rect::from_min_max(pos2(uv.left(), 1.0), pos2(uv.right(), 0.0));
    }
    image = image.uv(uv);
    if opacity < 1.0 {
        image = image.tint(Color32::from_white_alpha(
            (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
        ));
    }
    image.paint_at(ui, rect);
}

fn recolor_svg(source: &str, accent: Color32) -> String {
    let hex = format!("#{:02x}{:02x}{:02x}", accent.r(), accent.g(), accent.b());
    let mut step1 = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(idx) = find_ignore_ascii_case(rest, "#855cd6") {
        step1.push_str(&rest[..idx]);
        step1.push_str(&hex);
        rest = &rest[idx + 7..];
    }
    step1.push_str(rest);
    let mut out = String::with_capacity(step1.len());
    let mut rest = step1.as_str();
    while let Some(idx) = find_ignore_ascii_case(rest, "#6736b5") {
        out.push_str(&rest[..idx]);
        out.push_str(&hex);
        rest = &rest[idx + 7..];
    }
    out.push_str(rest);
    out
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn send(rt: &mut dyn Runtime, method: &str, args: Value) {
    rt.send(Command::Raw {
        method: method.into(),
        args_json: args.to_string(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_bridge::NullRuntime;
    use rw_core::ModalKind;

    #[test]
    fn renders_recording_and_playback_steps_headlessly() {
        let theme = Theme::default();
        let ctx = egui::Context::default();
        theme.install(&ctx);
        let mut rt = NullRuntime::default();
        let mut app = AppState::default();
        app.modals.open(ModalKind::SoundRecorder);
        app.modals.recorder.ready = true;
        app.modals.recorder.level = 0.5;
        let mut output = ctx.run_ui(egui::RawInput::default(), |_ui| {
            show(&ctx, &mut app, &mut rt, &theme);
        });
        output.textures_delta.clear();

        app.modals.recorder.has_samples = true;
        app.modals.recorder.levels = vec![0.1, 0.4, 0.8, 0.3];
        app.modals.recorder.sample_rate = 22_050;
        app.modals.recorder.sample_count = 4096;
        app.modals.recorder.trim_start = 0.2;
        app.modals.recorder.trim_end = 0.8;
        let mut output = ctx.run_ui(egui::RawInput::default(), |_ui| {
            show(&ctx, &mut app, &mut rt, &theme);
        });
        output.textures_delta.clear();
    }
}
