//! `components/green-flag`, `components/stop-all`, `components/turbo-mode`,
//! `components/tw-framerate-indicator`, `components/controls` の再現。
//! 緑の旗・停止・Turbo Mode・FPS / Interpolation ラベルを並べる。

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Ui, pos2, vec2};
use rw_addons::{Addons, stage::ProjectMode};
use rw_bridge::Runtime;
use rw_core::{AppState, Command};
use rw_theme::{
    Theme,
    text::{self, TextStyle},
};

use super::icons::{self, Filter, Icon};

/// `.green-flag` / `.stop-all`: `width: 2rem; height: 2rem;` = 32px.
// scratch-gui components/green-flag/green-flag.css:4-5, components/stop-all/stop-all.css:4-5
pub const BUTTON_SIZE: f32 = 2.0 * rw_theme::REM;
/// `.green-flag` / `.stop-all`: `padding: 0.375rem;` = 6px.
// scratch-gui components/green-flag/green-flag.css:6, components/stop-all/stop-all.css:6
const ICON_PADDING: f32 = 0.375 * rw_theme::REM;
/// `.green-flag` / `.stop-all`: `border-radius: 0.25rem;` = 4px.
// scratch-gui components/green-flag/green-flag.css:7, components/stop-all/stop-all.css:7
const BUTTON_RADIUS: u8 = (0.25 * rw_theme::REM) as u8;
/// `.stop-all { opacity: 0.5; }` (round(0.5 * 255) = 128).
// scratch-gui components/stop-all/stop-all.css:17
const STOP_INACTIVE_ALPHA: u8 = 128;
/// `.turbo-label` / `.framerate-label`: `font-size: 0.625rem;` = 10px, bold.
// scratch-gui components/turbo-mode/turbo-mode.css:15-16, components/tw-framerate-indicator/framerate-indicator.css:11-12
const INDICATOR_FONT_SIZE: f32 = 0.625 * rw_theme::REM;
/// `.turbo-container` / `.framerate-container`: `padding: 0.25rem;` = 4px.
// scratch-gui components/turbo-mode/turbo-mode.css:6, components/tw-framerate-indicator/framerate-indicator.css:6
const INDICATOR_PADDING: f32 = 0.25 * rw_theme::REM;
/// `.turbo-icon { margin: 0.25rem; }` = 4px; `icon--turbo.svg` intrinsic size 16×16px.
// scratch-gui components/turbo-mode/turbo-mode.css:11, components/turbo-mode/icon--turbo.svg
const TURBO_ICON_MARGIN: f32 = 0.25 * rw_theme::REM;
const TURBO_ICON_SIZE: f32 = 16.0;

/// コントロール列の高さ（ボタンと同じ 2rem = 32px）。
pub const HEIGHT: f32 = BUTTON_SIZE;

#[derive(Clone, Copy)]
enum PrimaryControl {
    GreenFlag,
    Pause,
    StopAll,
}

/// `origin`（LTR なら左上、RTL なら右上）から緑の旗・停止ボタン・Turbo Mode・FPS/Interpolation を描く。
pub fn show(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    origin: Pos2,
    small: bool,
) {
    let rtl = rw_i18n::is_rtl();
    let bounds = if rtl {
        Rect::from_min_max(
            pos2(ui.max_rect().left().min(origin.x), origin.y),
            pos2(origin.x, origin.y + HEIGHT),
        )
    } else {
        Rect::from_min_max(
            origin,
            pos2(ui.max_rect().right().max(origin.x), origin.y + HEIGHT),
        )
    };
    show_with_addons(
        ui,
        state,
        rt,
        theme,
        bounds,
        small,
        ProjectMode::Editor,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_with_addons(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    controls_rect: Rect,
    small: bool,
    mode: ProjectMode,
    addons: Option<&Addons>,
) {
    let rtl = rw_i18n::is_rtl();
    let reverse = addons.is_some_and(|addons| addons.active().reverse_stage_controls());
    let flow_rtl = rtl ^ reverse;
    let y = controls_rect.top();
    let mut cursor = if flow_rtl {
        controls_rect.max.x
    } else {
        controls_rect.min.x
    };

    let next_rect = |cursor: &mut f32, w: f32, h: f32, y_offset: f32| -> Rect {
        if flow_rtl {
            *cursor -= w;
            Rect::from_min_size(pos2(*cursor, y + y_offset), vec2(w, h))
        } else {
            let rect = Rect::from_min_size(pos2(*cursor, y + y_offset), vec2(w, h));
            *cursor += w;
            rect
        }
    };

    let pause_enabled = addons.is_some_and(|addons| addons.active().enabled("pause"));
    let mut primary = Vec::with_capacity(3);
    if reverse {
        primary.push(PrimaryControl::StopAll);
        if pause_enabled {
            primary.push(PrimaryControl::Pause);
        }
        primary.push(PrimaryControl::GreenFlag);
    } else {
        primary.push(PrimaryControl::GreenFlag);
        if pause_enabled {
            primary.push(PrimaryControl::Pause);
        }
        primary.push(PrimaryControl::StopAll);
    }

    let btn_size = controls_rect.height().clamp(20.0, BUTTON_SIZE);
    let icon_padding = if btn_size < 28.0 { 4.0 } else { ICON_PADDING };
    for item in primary {
        let rect = next_rect(&mut cursor, btn_size, btn_size, 0.0);
        match item {
            PrimaryControl::GreenFlag => {
                let response = ui
                    .interact(rect, ui.scope_id().with("green_flag"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(rw_i18n::t("gui.controls.go", "Go"));
                if state.running {
                    // scratch-gui components/green-flag/green-flag.css:17-19 (.is-active)
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(BUTTON_RADIUS),
                        theme.looks_transparent,
                    );
                } else if response.hovered() {
                    // scratch-gui components/green-flag/green-flag.css:13-15 (:hover)
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(BUTTON_RADIUS),
                        theme.looks_light_transparent,
                    );
                }
                icons::paint(
                    ui,
                    Icon::GreenFlag,
                    Filter::None,
                    theme.looks_secondary,
                    rect.shrink(icon_padding),
                );
                let left_clicked = response.clicked();
                let right_clicked = response.secondary_clicked();
                if (left_clicked || right_clicked)
                    && !addons
                        .is_some_and(|addons| addons.green_flag_click(ui.input(|i| i.modifiers)))
                {
                    let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
                    if shift || alt || right_clicked {
                        if shift {
                            rt.send(Command::SetTurboMode {
                                enabled: !state.turbo,
                            });
                        }
                        if alt || right_clicked {
                            let fps = if (state.modals.settings.framerate - 30.0).abs() < 0.001 {
                                60
                            } else {
                                30
                            };
                            rt.send(Command::SetFramerate { fps });
                        }
                    } else {
                        state.has_started = true;
                        rt.send(Command::GreenFlag);
                    }
                }
            }
            PrimaryControl::Pause => {
                if let Some(addons) = addons {
                    addons.show_pause_button(&mut super::row(ui, rect, flow_rtl), theme);
                }
            }
            PrimaryControl::StopAll => {
                let response = ui
                    .interact(rect, ui.scope_id().with("stop_all"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(rw_i18n::t("gui.controls.stop", "Stop"));
                if response.hovered() {
                    // scratch-gui components/stop-all/stop-all.css:12-18 (:hover + opacity: 0.5 when inactive)
                    let hover_bg = if state.running {
                        theme.looks_light_transparent
                    } else {
                        theme.looks_light_transparent.gamma_multiply(0.5)
                    };
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(BUTTON_RADIUS), hover_bg);
                }
                // scratch-gui components/stop-all/stop-all.css:16-22 (opacity: 0.5 inactive, 1 active)
                let opacity = if state.running {
                    255
                } else {
                    STOP_INACTIVE_ALPHA
                };
                icons::paint_tinted(
                    ui,
                    Icon::StopAll,
                    Filter::None,
                    theme.looks_secondary,
                    rect.shrink(icon_padding),
                    Color32::from_white_alpha(opacity),
                );
                if response.clicked() {
                    rt.send(Command::StopAll);
                }
            }
        }
    }

    let remaining_rect = if flow_rtl {
        Rect::from_min_max(
            pos2(controls_rect.min.x.min(cursor), y),
            pos2(cursor, y + btn_size),
        )
    } else {
        Rect::from_min_max(
            pos2(cursor, y),
            pos2(controls_rect.max.x.max(cursor), y + btn_size),
        )
    };
    if !remaining_rect.is_positive() {
        return;
    }

    let mut ind_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(remaining_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    ind_ui.set_clip_rect(remaining_rect.intersect(ind_ui.clip_rect()));

    let remaining_w = |cursor: f32| -> f32 {
        if flow_rtl {
            (cursor - remaining_rect.min.x).max(0.0)
        } else {
            (remaining_rect.max.x - cursor).max(0.0)
        }
    };

    let indicator_style = TextStyle::gui(INDICATOR_FONT_SIZE).bold();

    // scratch-gui components/turbo-mode/turbo-mode.css:3-20
    if state.turbo {
        let label = if small {
            None
        } else {
            Some(rw_i18n::t("gui.turboMode.active", "Turbo Mode"))
        };
        let label_w = label
            .as_deref()
            .map(|s| text::measure(ui.ctx(), s, indicator_style).x)
            .unwrap_or(0.0);
        // container padding 4+4 + icon 16 + icon margin 4+4 + label_w = 32 + label_w
        let icon_inset = INDICATOR_PADDING + TURBO_ICON_MARGIN;
        let total_w = INDICATOR_PADDING * 2.0 + TURBO_ICON_SIZE + TURBO_ICON_MARGIN * 2.0 + label_w;
        if remaining_w(cursor) >= total_w {
            let container = next_rect(&mut cursor, total_w, HEIGHT, 0.0);
            let icon = if flow_rtl {
                Rect::from_min_size(
                    pos2(
                        container.right() - icon_inset - TURBO_ICON_SIZE,
                        y + icon_inset,
                    ),
                    vec2(TURBO_ICON_SIZE, TURBO_ICON_SIZE),
                )
            } else {
                Rect::from_min_size(
                    pos2(container.left() + icon_inset, y + icon_inset),
                    vec2(TURBO_ICON_SIZE, TURBO_ICON_SIZE),
                )
            };
            icons::paint(
                &ind_ui,
                Icon::Turbo,
                Filter::None,
                theme.looks_secondary,
                icon,
            );
            if let Some(label) = label {
                let (pos, align) = if flow_rtl {
                    (
                        pos2(icon.left() - TURBO_ICON_MARGIN, y + HEIGHT / 2.0),
                        Align2::RIGHT_CENTER,
                    )
                } else {
                    (
                        pos2(icon.right() + TURBO_ICON_MARGIN, y + HEIGHT / 2.0),
                        Align2::LEFT_CENTER,
                    )
                };
                text::paint_aligned(
                    ind_ui.painter(),
                    pos,
                    align,
                    label,
                    indicator_style,
                    theme.control_primary,
                );
            }
        }
    }

    // scratch-gui components/tw-framerate-indicator/framerate-indicator.css:3-16
    // hidden when `!isSmall` is false (small stage mode).
    if !small {
        let fps = state.modals.settings.framerate;
        // 0 means "at monitor refresh rate" and 30 is default; neither is displayed.
        if (fps - 30.0).abs() > 0.001 && fps.abs() > 0.001 {
            let fps_str = format_framerate(fps);
            let raw_label =
                rw_i18n::t_args("tw.fps", "{framerate} FPS", &[("framerate", &fps_str)]);
            // Isolate pure-LTR "{framerate} FPS" text in RTL locales so Canvas2D keeps
            // the same visual order as HTML `<span dir="rtl">60 FPS</span>`.
            let label = if rtl && raw_label.is_ascii() {
                format!("\u{2066}{raw_label}\u{2069}")
            } else {
                raw_label
            };
            let needed_w =
                text::measure(ui.ctx(), &label, indicator_style).x + INDICATOR_PADDING * 2.0;
            if remaining_w(cursor) >= needed_w {
                let container = next_rect(&mut cursor, needed_w, HEIGHT, 0.0);
                text::paint_aligned(
                    ind_ui.painter(),
                    container.center(),
                    Align2::CENTER_CENTER,
                    label,
                    indicator_style,
                    theme.control_primary,
                );
            }
        }
        if state.modals.settings.interpolation {
            let label = rw_i18n::t("tw.interpolationEnabled", "Interpolation");
            let needed_w =
                text::measure(ui.ctx(), &label, indicator_style).x + INDICATOR_PADDING * 2.0;
            if remaining_w(cursor) >= needed_w {
                let container = next_rect(&mut cursor, needed_w, HEIGHT, 0.0);
                text::paint_aligned(
                    ind_ui.painter(),
                    container.center(),
                    Align2::CENTER_CENTER,
                    label,
                    indicator_style,
                    theme.control_primary,
                );
            }
        }
    }
    // controls.jsx:49-62 + addons/api.js:331-335,443-459: afterStopButton
    // appends addon controls after the built-in Turbo, FPS and interpolation indicators.
    if let Some(addons) = addons {
        let mut addon_rect = remaining_rect;
        if flow_rtl {
            addon_rect.max.x = cursor;
        } else {
            addon_rect.min.x = cursor;
        }
        if addon_rect.is_positive() {
            let mut indicators = super::row(&mut ind_ui, addon_rect, flow_rtl);
            indicators.set_clip_rect(addon_rect.intersect(indicators.clip_rect()));
            addons.show_stage_indicators(&mut indicators, theme, state, mode);
        }
    }
}

fn format_framerate(fps: f32) -> String {
    if (fps - fps.round()).abs() < 0.001 {
        format!("{}", fps.round() as i64)
    } else {
        format!("{fps}")
    }
}
