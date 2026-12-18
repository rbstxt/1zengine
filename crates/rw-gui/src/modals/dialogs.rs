//! 確認ダイアログ、Invalid project、Restore Points、About。

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use rw_bridge::Runtime;
use rw_core::{
    AppState, Command, ConfirmRequest, ModalKind, RestorePointPendingAction, RestorePointThumbnail,
};
use rw_theme::{
    TextInput, Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame::{self, Palette};

/// これらのモーダルはすべてこの関数で描く。
pub fn show(
    ctx: &egui::Context,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    kind: ModalKind,
) {
    match kind {
        ModalKind::Confirm => confirm(ctx, state, theme),
        ModalKind::InvalidProject => invalid_project(ctx, state, rt, theme),
        ModalKind::RestorePoints => restore_points(ctx, state, rt, theme),
        ModalKind::About => about(ctx, state, rt, theme),
        ModalKind::Username => username_modal(ctx, state, rt, theme),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Confirm
// ---------------------------------------------------------------------------

fn confirm(ctx: &egui::Context, state: &mut AppState, theme: &Theme) {
    let pal = frame::palette(theme);
    let Some(request) = state.modals.confirm.clone() else {
        state.modals.close();
        return;
    };
    let spec = frame::ModalSpec::new(request.title.clone()).width(480.0);
    let mut confirmed: Option<bool> = None;
    {
        let frame = frame::modal(ctx, theme, "confirm-modal", &spec, |ui, body| {
            let content = Rect::from_min_size(
                pos2(body.left() + 36.0, body.top() + 24.0),
                vec2(body.width() - 72.0, body.height() - 24.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                ui.set_width(content.width());
                let rtl = rw_i18n::is_rtl();
                let galley = text::layout(
                    ui.ctx(),
                    &request.message,
                    TextStyle::gui(16.0),
                    Overflow::Wrap(content.width()),
                );
                let height = galley.size.y;
                let msg_x = if rtl {
                    content.right() - galley.size.x
                } else {
                    content.left()
                };
                galley.paint(ui.painter(), pos2(msg_x, content.top()), pal.text_primary);
                let y = content.top() + height + 24.0;

                let cancel_label = rw_i18n::t("gui.prompt.cancel", "Cancel");
                let ok_width =
                    (text::measure(ui.ctx(), &request.confirm_label, TextStyle::gui(13.6)).x
                        + 32.0)
                        .max(80.0)
                        .min(content.width() * 0.5 - 4.0);
                let cancel_width = (text::measure(ui.ctx(), &cancel_label, TextStyle::gui(13.6)).x
                    + 32.0)
                    .max(80.0)
                    .min(content.width() * 0.5 - 4.0);
                let (ok, cancel) = if rtl {
                    let ok = Rect::from_min_size(pos2(content.left(), y), vec2(ok_width, 44.0));
                    let cancel =
                        Rect::from_min_size(pos2(ok.right() + 8.0, y), vec2(cancel_width, 44.0));
                    (ok, cancel)
                } else {
                    let ok = Rect::from_min_size(
                        pos2(content.right() - ok_width, y),
                        vec2(ok_width, 44.0),
                    );
                    let cancel = Rect::from_min_size(
                        pos2(ok.left() - 8.0 - cancel_width, y),
                        vec2(cancel_width, 44.0),
                    );
                    (ok, cancel)
                };
                let ok_resp = ui
                    .interact(ok, ui.scope_id().with("confirm-ok"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let fill = if request.danger {
                    pal.data_primary
                } else {
                    pal.looks_secondary
                };
                ui.painter().rect_filled(ok, CornerRadius::same(4), fill);
                text::paint_aligned(
                    ui.painter(),
                    ok.center(),
                    Align2::CENTER_CENTER,
                    &request.confirm_label,
                    TextStyle::gui(13.6),
                    Color32::WHITE,
                );
                let cancel_resp = ui
                    .interact(cancel, ui.scope_id().with("confirm-cancel"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect(
                    cancel,
                    CornerRadius::same(4),
                    pal.input_background,
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(
                    ui.painter(),
                    cancel.center(),
                    Align2::CENTER_CENTER,
                    &cancel_label,
                    TextStyle::gui(13.6),
                    pal.text_primary,
                );
                if ok_resp.clicked() || ui.ctx().input(|i| i.key_pressed(egui::Key::Enter)) {
                    confirmed = Some(true);
                }
                if cancel_resp.clicked() {
                    confirmed = Some(false);
                }
                ui.allocate_rect(
                    Rect::from_min_size(
                        content.min,
                        vec2(content.width(), y + 44.0 + 24.0 - content.top()),
                    ),
                    Sense::hover(),
                );
            });
        });
        if frame.close {
            confirmed = Some(false);
        }
    }

    if let Some(value) = confirmed {
        state.modals.push_confirm_result(rw_core::ConfirmOutcome {
            id: request.id,
            confirmed: value,
        });
        state.modals.close();
    }
}

// ---------------------------------------------------------------------------
// Invalid project
// ---------------------------------------------------------------------------

fn invalid_project(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let pal = frame::palette(theme);
    let message = state.modals.invalid_project.clone().unwrap_or_default();
    let spec = frame::ModalSpec::new(rw_i18n::t("tw.invalidProject.title", "Error"))
        // scratch-gui components/tw-invalid-project-modal/invalid-project-modal.css:5-6 (max-width: 480px; margin-top: 50px)
        .width(480.0)
        .top(50.0);
    let mut close = false;
    let mut restore = false;
    {
        let frame = frame::modal(ctx, theme, "invalid-project-modal", &spec, |ui, body| {
            // scratch-gui components/tw-invalid-project-modal/invalid-project-modal.css:11 (padding: 1.5rem 2.25rem)
            let content = Rect::from_min_size(
                pos2(body.left() + 36.0, body.top() + 24.0),
                vec2(body.width() - 72.0, body.height() - 48.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                ui.set_width(content.width());
                let rtl = rw_i18n::is_rtl();
                let mut y = content.top();
                y += paragraph_aligned(
                    ui,
                    content,
                    y,
                    &rw_i18n::t("tw.invalidProject.error", "Could not load project:"),
                    &pal,
                    rtl,
                );

                // scratch-gui components/tw-invalid-project-modal/invalid-project-modal.css:21,25-27 (height: 125px; padding/radius: $space = 8px; border: 1px)
                let error_rect = Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), 125.0));
                ui.painter().rect(
                    error_rect,
                    CornerRadius::same(8),
                    pal.input_background,
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                let mut error_text = message.clone();
                if error_text.len() > 4000 {
                    error_text.truncate(error_text.floor_char_boundary(4000));
                }
                ui.add(TextInput::unframed(&mut error_text.as_str(), error_rect.shrink(8.0), TextStyle::new(text::Font::Monospace, 14.0), pal.text_primary)
            .id(egui::Id::unique("invalid-project-error")).multiline_rows(5).interactive(false));
                // scratch-gui components/tw-invalid-project-modal/invalid-project-modal.css:16 (gap: 1rem = 16px)
                y += 125.0 + 16.0;

                if message.contains("Corrupted zip") || message.contains("uncompressed data size mismatch") {
                    let sb3fix_label = rw_i18n::t("tw.invalidProject.usingSb3fix", "using sb3fix");
                    y += paragraph_aligned(
                        ui,
                        content,
                        y,
                        &rw_i18n::t_args(
                            "tw.invalidProject.zipCorruption",
                            "This error often means that the file was corrupted, possibly due to a faulty storage device, power outage, or unplugging a USB drive without ejecting. Try {usingSb3fix} to recover your project as it can fix this type of error.",
                            &[("usingSb3fix", &sb3fix_label)],
                        ),
                        &pal,
                        rtl,
                    );
                } else if message.contains("validationError") {
                    let report_label = rw_i18n::t("tw.invalidProject.reportIt", "report it");
                    y += paragraph_aligned(
                        ui,
                        content,
                        y,
                        &rw_i18n::t_args(
                            "tw.invalidProject.validationError",
                            "This error often means that a small part of the project has been corrupted, but that it is otherwise valid. This can be easy to fix, so please {reportIt}.",
                            &[("reportIt", &report_label)],
                        ),
                        &pal,
                        rtl,
                    );
                }

                y += paragraph_aligned(
                    ui,
                    content,
                    y,
                    &rw_i18n::t(
                        "tw.invalidProject.options",
                        "You may be able to recover an older version of the project from automatic restore points or other backups.",
                    ),
                    &pal,
                    rtl,
                );

                // scratch-gui components/tw-invalid-project-modal/invalid-project-modal.css:32-40
                // .button { font: inherit; font-weight: bold; padding: 0.75rem 1rem; border-radius: 0.25rem; border: 1px solid $ui-black-transparent; }
                let btn_label = rw_i18n::t("tw.invalidProject.restorePoints", "View Restore Points");
                let btn_style = TextStyle::gui(16.0).bold();
                let btn_w = (text::measure(ui.ctx(), &btn_label, btn_style).x + 32.0)
                    .max(140.0)
                    .min(content.width());
                let btn_x = if rtl {
                    content.right() - btn_w
                } else {
                    content.left()
                };
                let button = Rect::from_min_size(pos2(btn_x, y), vec2(btn_w, 44.0));
                let resp = ui
                    .interact(button, ui.scope_id().with("view-restore-points"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect(
                    button,
                    CornerRadius::same(4),
                    pal.looks_secondary,
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(ui.painter(),
                    button.center(),
                    Align2::CENTER_CENTER,
                    &btn_label,
                    btn_style,
                    Color32::WHITE,
                );
                if resp.clicked() {
                    restore = true;
                }
                ui.allocate_rect(
                    Rect::from_min_size(content.min, vec2(content.width(), button.bottom() + 24.0 - content.top())),
                    Sense::hover(),
                );
            });
        });
        if frame.close {
            close = true;
        }
    }
    if restore {
        state.modals.close();
        state.modals.restore_points.loading = true;
        state.modals.restore_points.error = None;
        state.modals.open(ModalKind::RestorePoints);
        send(rt, "restorePoints.list", serde_json::json!([]));
    } else if close {
        state.modals.close();
    }
}

// ---------------------------------------------------------------------------
// Restore points
// ---------------------------------------------------------------------------

const RESTORE_INTERVAL_POPUP_ID: &str = "rw_restore_point_interval_open";

fn forget_all_restore_thumbs(ctx: &egui::Context, state: &mut AppState) {
    for uri in state.modals.restore_points.loaded_thumb_uris.drain(..) {
        ctx.forget_image(&uri);
    }
}

fn forget_stale_restore_thumbs(ctx: &egui::Context, state: &mut AppState) {
    let rp = &mut state.modals.restore_points;
    let mut i = 0;
    while i < rp.loaded_thumb_uris.len() {
        let keep = rp.points.iter().any(|p| {
            rp.loaded_thumb_uris[i] == format!("bytes://restore-point-thumb/{}.png", p.id)
        });
        if keep {
            i += 1;
        } else {
            let uri = rp.loaded_thumb_uris.swap_remove(i);
            ctx.forget_image(&uri);
        }
    }
}

fn restore_points(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    forget_stale_restore_thumbs(ctx, state);
    // Handle pending confirmation outcome first (Load / Delete / DeleteAll).
    if let Some((confirm_id, pending)) = state.modals.restore_points.pending_confirm {
        if let Some(outcome) = state.modals.take_confirm_result_matching(confirm_id) {
            state.modals.restore_points.pending_confirm = None;
            if outcome.confirmed {
                match pending {
                    RestorePointPendingAction::Load(id) => {
                        send(rt, "restorePoints.load", serde_json::json!([id]));
                        forget_all_restore_thumbs(ctx, state);
                        state.modals.close();
                        return;
                    }
                    RestorePointPendingAction::Delete(id) => {
                        let uri = format!("bytes://restore-point-thumb/{id}.png");
                        ctx.forget_image(&uri);
                        state
                            .modals
                            .restore_points
                            .loaded_thumb_uris
                            .retain(|u| u != &uri);
                        state.modals.restore_points.loading = true;
                        state.modals.restore_points.error = None;
                        send(rt, "restorePoints.delete", serde_json::json!([id]));
                    }
                    RestorePointPendingAction::DeleteAll => {
                        forget_all_restore_thumbs(ctx, state);
                        state.modals.restore_points.loading = true;
                        state.modals.restore_points.error = None;
                        send(rt, "restorePoints.deleteAll", serde_json::json!([]));
                    }
                }
            }
        } else if !state.modals.is_open(ModalKind::Confirm) {
            state.modals.restore_points.pending_confirm = None;
        }
    }

    // Request thumbnails for any loaded restore points that don't have one yet.
    {
        let rp = &mut state.modals.restore_points;
        let missing: Vec<u64> = rp
            .points
            .iter()
            .map(|p| p.id)
            .filter(|id| !rp.thumbnails.contains_key(id))
            .collect();
        for id in missing {
            rp.thumbnails.insert(id, RestorePointThumbnail::Loading);
            send(rt, "restorePoints.getThumbnail", serde_json::json!([id]));
        }
    }

    let pal = frame::palette(theme);
    let rtl = rw_i18n::is_rtl();
    let popup_id = egui::Id::unique(RESTORE_INTERVAL_POPUP_ID);
    let mut dropdown_open = ctx.data(|d| d.get_temp::<bool>(popup_id)).unwrap_or(false);
    let was_dropdown_open = dropdown_open;
    let escape_closed_dropdown =
        was_dropdown_open && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if escape_closed_dropdown {
        dropdown_open = false;
    }

    let spec = frame::ModalSpec::new(rw_i18n::t("tw.restorePoints.title", "Restore Points"))
        .width(600.0)
        .top(50.0)
        .close_on_escape(!was_dropdown_open);
    let mut close = false;
    let mut new_interval = state.modals.restore_points.interval_minutes;
    let mut delete_all = false;
    let mut load_id: Option<u64> = None;
    let mut delete_target: Option<(u64, String)> = None;
    let mut export_id: Option<u64> = None;
    let mut dropdown_anchor: Option<Rect> = None;
    let mut painted_uris: Vec<String> = Vec::new();

    {
        let rp = state.modals.restore_points.clone();
        let frame_res = frame::modal(ctx, theme, "restore-points-modal", &spec, |ui, body| {
            let max_body_h = (ctx.content_rect().height() - 150.0).max(160.0);
            let max_scroll_h = (max_body_h - 48.0).max(100.0);
            let height_id = egui::Id::unique("restore-points-content-h");
            let remembered_h = ctx
                .data(|d| d.get_temp::<f32>(height_id))
                .unwrap_or(max_scroll_h)
                .clamp(64.0, max_scroll_h);
            let content_w = (body.width() - 72.0).max(120.0);
            let mut measured_h = remembered_h;
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: 36,
                    right: 36,
                    top: 24,
                    bottom: 24,
                })
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .min_scrolled_height(remembered_h)
                        .max_height(max_scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(content_w);
                            let origin = ui.min_rect().min;
                            let area = Rect::from_min_size(origin, vec2(content_w, 0.0));
                            let mut y = origin.y;

                        let description = rw_i18n::t_args(
                            "tw.restorePoints.description",
                            "{APP_NAME} periodically saves restore points on your computer to help recover your project if you forget to save. This is intended as a last resort for recovery. Your computer may silently delete these restore points at any time. DO NOT rely on this feature.",
                            &[("APP_NAME", "RustWarp")],
                        );
                        y += paragraph_aligned(ui, area, y, &description, &pal, rtl);

                        // Interval selector line: "Restore points are created [dropdown]."
                        let template = rw_i18n::t_args(
                            "tw.restorePoints.intervalOption",
                            "Restore points are created {time}.",
                            &[("time", "\u{0000}")],
                        );
                        let (prefix, suffix) = template
                            .split_once('\u{0000}')
                            .unwrap_or((template.as_str(), ""));
                        let text_style = TextStyle::gui(16.0);
                        let select_style = TextStyle::gui(13.5);
                        let selected_label = restore_interval_label(new_interval);
                        let prefix_w = text::measure(ui.ctx(), prefix, text_style).x;
                        let suffix_w = text::measure(ui.ctx(), suffix, text_style).x;
                        let select_w =
                            (text::measure(ui.ctx(), &selected_label, select_style).x + 30.0)
                                .max(96.0)
                                .min(area.width());
                        let row_h = 26.0;
                        let wrap_interval = prefix_w + select_w + suffix_w + 8.0 > area.width();
                        let (select_y, select_x, suffix_x, suffix_cy) = if wrap_interval {
                            if !prefix.is_empty() {
                                let pg = text::layout(
                                    ui.ctx(),
                                    prefix.trim_end(),
                                    text_style,
                                    Overflow::Wrap(area.width()),
                                );
                                let px = if rtl {
                                    area.right() - pg.size.x
                                } else {
                                    area.left()
                                };
                                pg.paint(ui.painter(), pos2(px, y), pal.text_primary);
                                y += pg.size.y + 6.0;
                            }
                            let sx = if rtl {
                                area.right() - select_w
                            } else {
                                area.left()
                            };
                            let sfx = if rtl {
                                sx - suffix_w - 4.0
                            } else {
                                sx + select_w + 4.0
                            };
                            (y, sx, sfx, y + row_h / 2.0)
                        } else {
                            let row_cy = y + row_h / 2.0;
                            let (px, sx, sfx) = if rtl {
                                let px = area.right() - prefix_w;
                                let sx = px - select_w - 4.0;
                                let sfx = sx - suffix_w - 4.0;
                                (px, sx, sfx)
                            } else {
                                let px = area.left();
                                let sx = px + prefix_w + 4.0;
                                let sfx = sx + select_w + 4.0;
                                (px, sx, sfx)
                            };
                            if !prefix.is_empty() {
                                text::paint_aligned(
                                    ui.painter(),
                                    pos2(px, row_cy),
                                    Align2::LEFT_CENTER,
                                    prefix,
                                    text_style,
                                    pal.text_primary,
                                );
                            }
                            (y, sx, sfx, row_cy)
                        };
                        let select_rect =
                            Rect::from_min_size(pos2(select_x, select_y), vec2(select_w, row_h));
                        let select_resp = ui
                            .interact(
                                select_rect,
                                ui.scope_id().with("restore-interval-select"),
                                Sense::click(),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand);
                        ui.painter().rect(
                            select_rect,
                            CornerRadius::same(4),
                            theme.input_background,
                            Stroke::new(
                                1.0,
                                if select_resp.hovered() || dropdown_open {
                                    pal.looks_secondary
                                } else {
                                    pal.ui_black_transparent
                                },
                            ),
                            StrokeKind::Inside,
                        );
                        text::paint_aligned(
                            ui.painter(),
                            pos2(
                                if rtl {
                                    select_rect.right() - 8.0
                                } else {
                                    select_rect.left() + 8.0
                                },
                                select_rect.center().y,
                            ),
                            if rtl {
                                Align2::RIGHT_CENTER
                            } else {
                                Align2::LEFT_CENTER
                            },
                            &selected_label,
                            select_style,
                            pal.text_primary,
                        );
                        // Small down caret inside select box
                        let caret_x = if rtl {
                            select_rect.left() + 10.0
                        } else {
                            select_rect.right() - 10.0
                        };
                        let caret_y = select_rect.center().y;
                        ui.painter().add(egui::Shape::convex_polygon(
                            vec![
                                pos2(caret_x - 4.0, caret_y - 2.0),
                                pos2(caret_x + 4.0, caret_y - 2.0),
                                pos2(caret_x, caret_y + 3.0),
                            ],
                            pal.text_primary,
                            Stroke::NONE,
                        ));
                        if select_resp.clicked() {
                            dropdown_open = !dropdown_open;
                        }
                        dropdown_anchor = Some(select_rect);

                        if !suffix.is_empty() {
                            text::paint_aligned(
                                ui.painter(),
                                pos2(suffix_x, suffix_cy),
                                Align2::LEFT_CENTER,
                                suffix,
                                text_style,
                                pal.text_primary,
                            );
                        }
                        y = select_y + row_h + 16.0;

                        // Warning banner when disabled (`interval < 0` / `0` minutes).
                        if new_interval == 0 {
                            let warn_text = rw_i18n::t(
                                "tw.restorePoints.off",
                                "Disabling restore points is dangerous.",
                            );
                            let warn_galley = text::layout(
                                ui.ctx(),
                                &warn_text,
                                TextStyle::gui(16.0).bold(),
                                Overflow::Wrap((area.width() - 20.0).max(40.0)),
                            );
                            let box_h = warn_galley.size.y + 16.0;
                            let warn_rect =
                                Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), box_h));
                            ui.painter().rect(
                                warn_rect,
                                CornerRadius::same(8),
                                Color32::from_rgba_unmultiplied(255, 0, 0, 46),
                                Stroke::new(2.0, Color32::from_rgba_unmultiplied(255, 0, 0, 145)),
                                StrokeKind::Inside,
                            );
                            let tx = if rtl {
                                warn_rect.right() - 8.0 - warn_galley.size.x
                            } else {
                                warn_rect.left() + 8.0
                            };
                            warn_galley.paint(ui.painter(), pos2(tx, warn_rect.top() + 8.0), pal.text_primary);
                            y += box_h + 16.0;
                        }

                        if let Some(error_msg) = &rp.error {
                            let heading = rw_i18n::t_args(
                                "tw.restorePoints.error",
                                "Restore points are not available due to an error: {error}",
                                &[("error", error_msg)],
                            );
                            y += paragraph_aligned(ui, area, y, &heading, &pal, rtl);
                        } else if rp.loading {
                            y += paragraph_aligned(
                                ui,
                                area,
                                y,
                                &rw_i18n::t("tw.restorePoints.loading", "Loading..."),
                                &pal,
                                rtl,
                            );
                        } else if rp.points.is_empty() {
                            y += paragraph_aligned(
                                ui,
                                area,
                                y,
                                &rw_i18n::t("tw.restorePoints.empty", "No restore points found."),
                                &pal,
                                rtl,
                            );
                        } else {
                            // scratch-gui components/tw-restore-point-modal/restore-point-modal.css:58,66-69,81-82
                            // border: 2px; padding: 0.5rem (8px); thumb height: 75px -> 75 + 16 + 4 = 95px (border-box).
                            const ROW_HEIGHT: f32 = 95.0;
                            const ROW_INSET: f32 = 10.0; // 2px border + 8px padding
                            const ROW_GAP: f32 = 8.0; // 0.5rem
                            for (index, point) in rp.points.iter().enumerate() {
                                let row = Rect::from_min_size(
                                    pos2(area.left(), y),
                                    vec2(area.width(), ROW_HEIGHT),
                                );
                                let is_exporting = rp.exporting.contains(&point.id);
                                let hovered = ui.rect_contains_pointer(row);
                                ui.painter().rect(
                                    row,
                                    CornerRadius::same(8),
                                    pal.modal_background,
                                    Stroke::new(
                                        2.0,
                                        if hovered {
                                            pal.looks_secondary
                                        } else {
                                            pal.ui_black_transparent
                                        },
                                    ),
                                    StrokeKind::Inside,
                                );

                                // Action icon buttons (Export + Delete), 32x32 circles (`restore-point-modal.css:103,111-112`).
                                let btn_size = 32.0;
                                let btn_gap = 8.0;
                                let btn_y = row.center().y - btn_size / 2.0;
                                let (export_rect, delete_rect) = if rtl {
                                    let del = Rect::from_min_size(
                                        pos2(row.left() + ROW_INSET, btn_y),
                                        vec2(btn_size, btn_size),
                                    );
                                    let exp = Rect::from_min_size(
                                        pos2(del.right() + btn_gap, btn_y),
                                        vec2(btn_size, btn_size),
                                    );
                                    (exp, del)
                                } else {
                                    let del = Rect::from_min_size(
                                        pos2(row.right() - ROW_INSET - btn_size, btn_y),
                                        vec2(btn_size, btn_size),
                                    );
                                    let exp = Rect::from_min_size(
                                        pos2(del.left() - btn_gap - btn_size, btn_y),
                                        vec2(btn_size, btn_size),
                                    );
                                    (exp, del)
                                };

                                // Whole row click loads the restore point; register before
                                // the nested Export/Delete buttons so those sit above the row
                                // in egui's hit-test stack.
                                let row_resp = ui
                                    .interact(
                                        row,
                                        ui.scope_id().with(("restore-row", point.id, index)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand);

                                let exp_resp = restore_icon_button(
                                    ui,
                                    export_rect,
                                    ui.scope_id().with(("restore-export", point.id, index)),
                                    restore_icon_source(
                                        "export",
                                        include_str!(concat!(
                                            env!("CARGO_MANIFEST_DIR"),
                                            "/../../assets/gui/components/tw-restore-point-modal/export.svg"
                                        )),
                                        theme,
                                    ),
                                    &rw_i18n::t("tw.restorePoints.export", "Export"),
                                    is_exporting,
                                    &pal,
                                );
                                let del_resp = restore_icon_button(
                                    ui,
                                    delete_rect,
                                    ui.scope_id().with(("restore-delete", point.id, index)),
                                    restore_icon_source(
                                        "delete",
                                        include_str!(concat!(
                                            env!("CARGO_MANIFEST_DIR"),
                                            "/../../assets/gui/components/tw-restore-point-modal/delete.svg"
                                        )),
                                        theme,
                                    ),
                                    &rw_i18n::t("tw.restorePoints.delete", "Delete"),
                                    is_exporting,
                                    &pal,
                                );

                                if exp_resp.clicked() && !is_exporting {
                                    export_id = Some(point.id);
                                } else if del_resp.clicked() && !is_exporting {
                                    delete_target = Some((point.id, point.label.clone()));
                                } else if row_resp.clicked()
                                    && !exp_resp.hovered()
                                    && !del_resp.hovered()
                                {
                                    load_id = Some(point.id);
                                }

                                // 4:3 Thumbnail (100 x 75, `restore-point-modal.css:81-82,86`)
                                let thumb = if rtl {
                                    Rect::from_min_size(
                                        pos2(row.right() - ROW_INSET - 100.0, row.top() + ROW_INSET),
                                        vec2(100.0, 75.0),
                                    )
                                } else {
                                    Rect::from_min_size(
                                        pos2(row.left() + ROW_INSET, row.top() + ROW_INSET),
                                        vec2(100.0, 75.0),
                                    )
                                };
                                match rp.thumbnails.get(&point.id) {
                                    Some(RestorePointThumbnail::Ready(bytes)) => {
                                        let uri = format!(
                                            "bytes://restore-point-thumb/{}.png",
                                            point.id
                                        );
                                        painted_uris.push(uri.clone());
                                        let source = egui::ImageSource::Bytes {
                                            uri: uri.into(),
                                            bytes: egui::load::Bytes::Shared(
                                                bytes.clone().into(),
                                            ),
                                        };
                                        egui::Image::new(source)
                                            .corner_radius(4.0)
                                            .maintain_aspect_ratio(false)
                                            .show_loading_spinner(false)
                                            .paint_at(ui, thumb);
                                    }
                                    Some(RestorePointThumbnail::Error) => {
                                        text::paint_aligned(
                                            ui.painter(),
                                            thumb.center(),
                                            Align2::CENTER_CENTER,
                                            "?",
                                            TextStyle::gui(32.0),
                                            pal.text_primary,
                                        );
                                    }
                                    _ => {
                                        ui.painter().rect_filled(
                                            thumb,
                                            CornerRadius::same(4),
                                            pal.ui_tertiary,
                                        );
                                    }
                                }

                                // Text block: Title (bold), Time, Size + Asset count
                                let (text_left, text_right) = if rtl {
                                    (export_rect.right() + 8.0, thumb.left() - 8.0)
                                } else {
                                    (thumb.right() + 8.0, export_rect.left() - 8.0)
                                };
                                let text_w = (text_right - text_left).max(40.0);
                                let line1 = Rect::from_min_size(
                                    pos2(text_left, row.top() + 14.0),
                                    vec2(text_w, 22.0),
                                );
                                let line2 = Rect::from_min_size(
                                    pos2(text_left, line1.bottom() + 2.0),
                                    vec2(text_w, 20.0),
                                );
                                let line3 = Rect::from_min_size(
                                    pos2(text_left, line2.bottom() + 2.0),
                                    vec2(text_w, 20.0),
                                );

                                paint_text_line(
                                    ui,
                                    line1,
                                    &point.label,
                                    TextStyle::gui(16.0).bold(),
                                    pal.text_primary,
                                    rtl,
                                );
                                let time_str = format_restore_time(point.created);
                                paint_text_line(
                                    ui,
                                    line2,
                                    &time_str,
                                    TextStyle::gui(14.0),
                                    pal.text_primary,
                                    rtl,
                                );
                                let assets_str = rw_i18n::t_args(
                                    "tw.restorePoints.assets",
                                    "{n} assets",
                                    &[("n", &point.asset_count.to_string())],
                                );
                                let size_str =
                                    format!("{}, {}", format_bytes(point.size_bytes), assets_str);
                                paint_text_line(
                                    ui,
                                    line3,
                                    &size_str,
                                    TextStyle::gui(14.0),
                                    pal.text_primary,
                                    rtl,
                                );

                                y += ROW_HEIGHT + ROW_GAP;
                            }

                            y += 8.0;

                            // `.extra-container`: total size info + Delete All button (`restore-point-modal.css:30-48`)
                            let delete_all_label =
                                rw_i18n::t("tw.restorePoints.deleteAll", "Delete All");
                            let del_btn_style =
                                TextStyle::gui(13.6).weight(text::Weight::SemiBold);
                            let del_btn_w =
                                (text::measure(ui.ctx(), &delete_all_label, del_btn_style).x
                                    + 32.0)
                                    .max(100.0);
                            let del_btn_h = 42.0;

                            let size_info_w = (area.width() - del_btn_w - 16.0).max(80.0);
                            let size_heading = rw_i18n::t_args(
                                "tw.restorePoints.size",
                                "Estimated storage used: {size}",
                                &[("size", &format_bytes(rp.total_size))],
                            );
                            let size_sub = rw_i18n::t(
                                "tw.restorePoints.size2",
                                "Costumes or sounds used by multiple restore points are only stored once.",
                            );
                            let g1 = text::layout(
                                ui.ctx(),
                                &size_heading,
                                TextStyle::gui(16.0),
                                Overflow::Wrap(size_info_w),
                            );
                            let g2 = text::layout(
                                ui.ctx(),
                                &size_sub,
                                TextStyle::gui(13.0),
                                Overflow::Wrap(size_info_w),
                            );
                            let extra_h = (g1.size.y + 4.0 + g2.size.y).max(del_btn_h);
                            let (info_left, del_btn_x) = if rtl {
                                (area.left() + del_btn_w + 16.0, area.left())
                            } else {
                                (area.left(), area.right() - del_btn_w)
                            };
                            let g1_x = if rtl {
                                area.right() - g1.size.x
                            } else {
                                info_left
                            };
                            let g2_x = if rtl {
                                area.right() - g2.size.x
                            } else {
                                info_left
                            };
                            g1.paint(ui.painter(), pos2(g1_x, y), pal.text_primary);
                            g2.paint(ui.painter(), pos2(g2_x, y + g1.size.y + 4.0), pal.text_primary);

                            let delete_all_rect = Rect::from_min_size(
                                pos2(del_btn_x, y + (extra_h - del_btn_h) / 2.0),
                                vec2(del_btn_w, del_btn_h),
                            );
                            let resp = ui
                                .interact(
                                    delete_all_rect,
                                    ui.scope_id().with("restore-delete-all"),
                                    Sense::click(),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            ui.painter().rect(
                                delete_all_rect,
                                CornerRadius::same(4),
                                pal.data_primary,
                                Stroke::new(1.0, pal.ui_black_transparent),
                                StrokeKind::Inside,
                            );
                            text::paint_aligned(
                                ui.painter(),
                                delete_all_rect.center(),
                                Align2::CENTER_CENTER,
                                &delete_all_label,
                                del_btn_style,
                                Color32::WHITE,
                            );
                            if resp.clicked() {
                                delete_all = true;
                            }
                            y += extra_h;
                        }

                            let content_h = (y - origin.y).max(0.0);
                            measured_h = content_h;
                            ui.allocate_exact_size(vec2(area.width(), content_h), Sense::hover());
                        });
                });
            let clamped = measured_h.clamp(64.0, max_scroll_h);
            if (clamped - remembered_h).abs() > 0.5 {
                ctx.data_mut(|d| d.insert_temp(height_id, measured_h));
                ctx.request_repaint();
            }
        });
        if frame_res.close && !was_dropdown_open && !escape_closed_dropdown {
            close = true;
        }
    }
    for uri in painted_uris {
        if !state.modals.restore_points.loaded_thumb_uris.contains(&uri) {
            state.modals.restore_points.loaded_thumb_uris.push(uri);
        }
    }

    // Floating interval dropdown menu above the modal so it never clips.
    if dropdown_open && let Some(anchor) = dropdown_anchor {
        let options = [1_u32, 5, 10, 15, 30, 0];
        let item_h = 28.0;
        let menu_w = anchor.width().max(150.0);
        let menu_rect = Rect::from_min_size(
            pos2(anchor.left(), anchor.bottom() + 2.0),
            vec2(menu_w, item_h * options.len() as f32 + 4.0),
        );
        let mut clicked_inside = false;
        egui::Area::new(egui::Id::unique("restore-interval-popup"))
            .order(egui::Order::Tooltip)
            .fixed_pos(menu_rect.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(menu_rect.size(), Sense::hover());
                ui.painter().rect(
                    rect,
                    CornerRadius::same(4),
                    theme.popover_background,
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                for (idx, minutes) in options.iter().enumerate() {
                    let item_rect = Rect::from_min_size(
                        pos2(rect.left() + 2.0, rect.top() + 2.0 + idx as f32 * item_h),
                        vec2(rect.width() - 4.0, item_h),
                    );
                    let resp = ui
                        .interact(
                            item_rect,
                            ui.scope_id().with(("restore-interval-opt", *minutes)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let selected = *minutes == new_interval;
                    if resp.hovered() || selected {
                        ui.painter().rect_filled(
                            item_rect,
                            CornerRadius::same(3),
                            if resp.hovered() {
                                pal.looks_secondary
                            } else {
                                pal.looks_light_transparent
                            },
                        );
                    }
                    let color = if resp.hovered() {
                        Color32::WHITE
                    } else {
                        pal.text_primary
                    };
                    text::paint_aligned(
                        ui.painter(),
                        pos2(
                            if rtl {
                                item_rect.right() - 8.0
                            } else {
                                item_rect.left() + 8.0
                            },
                            item_rect.center().y,
                        ),
                        if rtl {
                            Align2::RIGHT_CENTER
                        } else {
                            Align2::LEFT_CENTER
                        },
                        restore_interval_label(*minutes),
                        TextStyle::gui(13.5),
                        color,
                    );
                    if resp.clicked() {
                        new_interval = *minutes;
                        dropdown_open = false;
                        clicked_inside = true;
                    }
                }
            });
        if !clicked_inside && ctx.input(|i| i.pointer.any_click()) {
            let pos = ctx.input(|i| i.pointer.interact_pos());
            if pos.is_none_or(|p| !menu_rect.contains(p) && !anchor.contains(p)) {
                dropdown_open = false;
            }
        }
    }
    if close {
        dropdown_open = false;
    }
    ctx.data_mut(|d| d.insert_temp(popup_id, dropdown_open));

    if new_interval != state.modals.restore_points.interval_minutes {
        state.modals.restore_points.interval_minutes = new_interval;
        send(
            rt,
            "restorePoints.setInterval",
            serde_json::json!([new_interval]),
        );
    }
    if let Some(id) = export_id
        && !state.modals.restore_points.exporting.contains(&id)
    {
        state.modals.restore_points.exporting.push(id);
        send(rt, "restorePoints.export", serde_json::json!([id]));
    }
    if let Some(id) = load_id {
        if state.project_changed {
            let msg = rw_i18n::t(
                "tw.restorePoints.confirmLoad",
                "You have unsaved changes. Replace existing project?",
            );
            let confirm_id = state.modals.request_confirm(ConfirmRequest {
                id: 0,
                title: rw_i18n::t("tw.restorePoints.title", "Restore Points"),
                message: msg,
                confirm_label: rw_i18n::t("gui.prompt.ok", "OK"),
                danger: false,
            });
            state.modals.restore_points.pending_confirm =
                Some((confirm_id, RestorePointPendingAction::Load(id)));
        } else {
            send(rt, "restorePoints.load", serde_json::json!([id]));
            close = true;
        }
    }
    if let Some((id, project_title)) = delete_target {
        let msg = rw_i18n::t_args(
            "tw.restorePoints.confirmDelete",
            "Are you sure you want to delete \"{projectTitle}\"? This cannot be undone.",
            &[("projectTitle", &project_title)],
        );
        let confirm_id = state.modals.request_confirm(ConfirmRequest {
            id: 0,
            title: rw_i18n::t("tw.restorePoints.title", "Restore Points"),
            message: msg,
            confirm_label: rw_i18n::t("gui.prompt.ok", "OK"),
            danger: true,
        });
        state.modals.restore_points.pending_confirm =
            Some((confirm_id, RestorePointPendingAction::Delete(id)));
    }
    if delete_all {
        let msg = rw_i18n::t(
            "tw.restorePoints.confirmDeleteAll",
            "Are you sure you want to delete ALL restore points? This cannot be undone.",
        );
        let confirm_id = state.modals.request_confirm(ConfirmRequest {
            id: 0,
            title: rw_i18n::t("tw.restorePoints.title", "Restore Points"),
            message: msg,
            confirm_label: rw_i18n::t("gui.prompt.ok", "OK"),
            danger: true,
        });
        state.modals.restore_points.pending_confirm =
            Some((confirm_id, RestorePointPendingAction::DeleteAll));
    }
    if close {
        forget_all_restore_thumbs(ctx, state);
        state.modals.close();
    }
}

fn restore_icon_source(name: &str, raw_svg: &str, theme: &Theme) -> egui::ImageSource<'static> {
    // `restore-point-modal.css:124` applies `filter: $filter-icon-gray` to `#575e75`.
    let color = theme.apply_filter_icon_gray(Color32::from_rgb(0x57, 0x5e, 0x75));
    let hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
    let svg = raw_svg.replace("#575e75", &hex).replace("#575E75", &hex);
    let mode_tag = if theme.mode == rw_theme::Mode::Dark {
        "dark"
    } else {
        "light"
    };
    egui::ImageSource::Bytes {
        uri: format!("bytes://restore-point/{name}-{mode_tag}.svg").into(),
        bytes: egui::load::Bytes::Shared(svg.into_bytes().into()),
    }
}

fn restore_icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    source: egui::ImageSource<'static>,
    tooltip: &str,
    disabled: bool,
    pal: &Palette,
) -> egui::Response {
    let resp = ui
        .interact(
            rect,
            id,
            if disabled {
                Sense::hover()
            } else {
                Sense::click()
            },
        )
        .on_hover_cursor(if disabled {
            CursorIcon::Default
        } else {
            CursorIcon::PointingHand
        })
        .on_hover_text(tooltip);
    if !disabled && resp.hovered() {
        ui.painter()
            .circle_filled(rect.center(), rect.width() / 2.0, pal.ui_black_transparent);
    }
    let icon_rect = Rect::from_center_size(rect.center(), rect.size() * 0.75);
    let tint = if disabled {
        Color32::from_white_alpha(128)
    } else {
        Color32::WHITE
    };
    egui::Image::new(source).tint(tint).paint_at(ui, icon_rect);
    resp
}

fn paint_text_line(ui: &Ui, rect: Rect, value: &str, style: TextStyle, color: Color32, rtl: bool) {
    let layout = text::layout(ui.ctx(), value, style, Overflow::Ellipsis(rect.width()));
    let x = if rtl {
        rect.right() - layout.size.x
    } else {
        rect.left()
    };
    layout.paint(
        ui.painter(),
        pos2(x, rect.center().y - layout.size.y / 2.0),
        color,
    );
}

fn paragraph_aligned(ui: &Ui, content: Rect, y: f32, value: &str, pal: &Palette, rtl: bool) -> f32 {
    let galley = text::layout(
        ui.ctx(),
        value,
        TextStyle::gui(16.0),
        Overflow::Wrap(content.width()),
    );
    let height = galley.size.y;
    let x = if rtl {
        content.right() - galley.size.x
    } else {
        content.left()
    };
    galley.paint(ui.painter(), pos2(x, y), pal.text_primary);
    height + 16.0
}

fn restore_interval_label(minutes: u32) -> String {
    match minutes {
        0 => rw_i18n::t("tw.restorePoints.never", "never"),
        1 => rw_i18n::t("tw.restorePoints.1minute", "every minute"),
        n => rw_i18n::t_args(
            "tw.restorePoints.minutes",
            "every {n} minutes",
            &[("n", &n.to_string())],
        ),
    }
}

fn format_restore_time(created_unix_secs: i64) -> String {
    if created_unix_secs <= 0 {
        return String::new();
    }
    let now = current_unix_seconds();
    let delta = now - created_unix_secs;
    let relative = format_relative_seconds(delta);
    let abs = format_date_time(created_unix_secs);
    if relative.is_empty() {
        abs
    } else {
        format!("{relative} ({abs})")
    }
}

fn current_unix_seconds() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0).floor() as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

#[cfg(target_arch = "wasm32")]
fn intl_relative_time(value: f64, unit: &str) -> Option<String> {
    use wasm_bindgen::{JsCast, JsValue};
    let global = js_sys::global();
    let intl = js_sys::Reflect::get(&global, &JsValue::from_str("Intl")).ok()?;
    let ctor = js_sys::Reflect::get(&intl, &JsValue::from_str("RelativeTimeFormat"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &opts,
        &JsValue::from_str("numeric"),
        &JsValue::from_str("auto"),
    );
    let args = js_sys::Array::of2(&JsValue::from_str(rw_i18n::locale_code()), &opts);
    let formatter = js_sys::Reflect::construct(&ctor, &args).ok()?;
    let format_fn = js_sys::Reflect::get(&formatter, &JsValue::from_str("format"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    format_fn
        .call2(
            &formatter,
            &JsValue::from_f64(value),
            &JsValue::from_str(unit),
        )
        .ok()
        .and_then(|v| v.as_string())
}

fn format_relative_seconds(delta_secs: i64) -> String {
    let secs = delta_secs.max(0);
    #[cfg(target_arch = "wasm32")]
    {
        let (val, unit) = if secs < 60 {
            (-(secs as f64), "second")
        } else if secs < 3600 {
            (-((secs as f64 / 60.0).round()), "minute")
        } else if secs < 86400 {
            (-((secs as f64 / 3600.0).round()), "hour")
        } else if secs < 26 * 86400 {
            (-((secs as f64 / 86400.0).round()), "day")
        } else if secs < 320 * 86400 {
            (-((secs as f64 / (30.0 * 86400.0)).round()), "month")
        } else {
            (-((secs as f64 / (365.0 * 86400.0)).round()), "year")
        };
        if let Some(formatted) = intl_relative_time(val, unit) {
            return formatted;
        }
    }
    if secs < 45 {
        rw_i18n::t("rw.relativeTime.justNow", "just now")
    } else if secs < 90 {
        rw_i18n::t("rw.relativeTime.oneMinuteAgo", "1 minute ago")
    } else if secs < 45 * 60 {
        rw_i18n::t_args(
            "rw.relativeTime.minutesAgo",
            "{n} minutes ago",
            &[("n", &((secs + 30) / 60).to_string())],
        )
    } else if secs < 90 * 60 {
        rw_i18n::t("rw.relativeTime.oneHourAgo", "1 hour ago")
    } else if secs < 22 * 3600 {
        rw_i18n::t_args(
            "rw.relativeTime.hoursAgo",
            "{n} hours ago",
            &[("n", &((secs + 1800) / 3600).to_string())],
        )
    } else if secs < 36 * 3600 {
        rw_i18n::t("rw.relativeTime.yesterday", "yesterday")
    } else if secs < 26 * 86400 {
        rw_i18n::t_args(
            "rw.relativeTime.daysAgo",
            "{n} days ago",
            &[("n", &((secs + 43200) / 86400).to_string())],
        )
    } else if secs < 45 * 86400 {
        rw_i18n::t("rw.relativeTime.oneMonthAgo", "1 month ago")
    } else if secs < 320 * 86400 {
        rw_i18n::t_args(
            "rw.relativeTime.monthsAgo",
            "{n} months ago",
            &[("n", &((secs + 15 * 86400) / (30 * 86400)).to_string())],
        )
    } else if secs < 548 * 86400 {
        rw_i18n::t("rw.relativeTime.oneYearAgo", "1 year ago")
    } else {
        rw_i18n::t_args(
            "rw.relativeTime.yearsAgo",
            "{n} years ago",
            &[("n", &((secs + 182 * 86400) / (365 * 86400)).to_string())],
        )
    }
}

fn format_date_time(unix_secs: i64) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(
            (unix_secs as f64) * 1000.0,
        ));
        let locale = rw_i18n::locale_code();
        let d = date
            .to_locale_date_string(locale, &wasm_bindgen::JsValue::UNDEFINED)
            .as_string()
            .unwrap_or_default();
        let t = date
            .to_locale_time_string(locale)
            .as_string()
            .unwrap_or_default();
        format!("{d}, {t}")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Civil date from Unix days (Howard Hinnant algorithm, UTC).
        let days = unix_secs.div_euclid(86400);
        let rem = unix_secs.rem_euclid(86400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = y + i64::from(m <= 2);
        let hour = rem / 3600;
        let min = (rem % 3600) / 60;
        let sec = rem % 60;
        format!("{m}/{d}/{year}, {hour:02}:{min:02}:{sec:02}")
    }
}

fn send(rt: &mut dyn Runtime, method: &str, args: serde_json::Value) {
    rt.send(Command::Raw {
        method: method.into(),
        args_json: serde_json::to_string(&args).unwrap_or_default(),
    });
}

fn format_bytes(bytes: usize) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

// ---------------------------------------------------------------------------
// About / Credits
// ---------------------------------------------------------------------------

// scratch-gui components/tw-settings-modal/settings-modal.css:4,19 (width: 600px; margin-top: 50px)
const ABOUT_WIDTH: f32 = 600.0;
const ABOUT_TOP_MARGIN: f32 = 50.0;
// scratch-gui components/tw-username-modal/username-modal.css:9 (padding: 1.5rem 2.25rem = 24px 36px)
const ABOUT_PAD_X: f32 = 36.0;
const ABOUT_PAD_Y: f32 = 24.0;
// scratch-gui css/typography.css:11 (body base font-size: 1rem = 16px)
const ABOUT_FONT_SIZE: f32 = 16.0;
// scratch-gui css/units.css:4 ($space = 0.5rem = 8px; indent 2 * $space = 16px)
const ABOUT_INDENT: f32 = 16.0;
const ABOUT_SECTION_GAP: f32 = 8.0;
// Single-line item height for credits and links (16px font with comfortable leading).
const ABOUT_LINK_LINE_HEIGHT: f32 = 24.0;
// Vertical chrome allowance above/below scrollable body: top margin (50) + header (50) + border/bottom margin (50).
const ABOUT_VIEWPORT_CHROME_RESERVE: f32 = 150.0;

const ABOUT_CREDITS: [&str; 3] = [
    // Upstream attribution (GPL-3.0). Names the authors and their site, not this
    // app; the paragraph above already says RustWarp is not affiliated with the
    // project it is built on.
    "Upstream editor by GarboMuffin and contributors (turbowarp.org)",
    "Scratch — Scratch Foundation and MIT Media Lab",
    "egui / eframe — Emil Ernerfeldt and contributors",
];

const ABOUT_LINKS: [(&str, &str); 4] = [
    (
        "github.com/rbstxt/rustwarp",
        "https://github.com/rbstxt/rustwarp",
    ),
    (
        "github.com/rbstxt/rustwarp/issues",
        "https://github.com/rbstxt/rustwarp/issues",
    ),
    ("turbowarp.org", "https://turbowarp.org/"),
    ("scratch.mit.edu", "https://scratch.mit.edu/"),
];

fn about_copy(locale_code: &str) -> (&'static str, &'static str, &'static str) {
    if locale_code.starts_with("ja") {
        (
            "RustWarp は Rust で再実装された独立プロジェクトであり、TurboWarp および Scratch のプロジェクトと互換性があります。RustWarp は TurboWarp または Scratch と提携・推奨・後援関係にはありません。",
            "Scratch は Scratch Foundation が MIT メディアラボの Lifelong Kindergarten グループと共同で進めているプロジェクトです。scratch.mit.edu から無料で利用できます。",
            "RustWarp は GNU 一般公衆利用許諾書（GNU GPL v3.0）の下で提供されるフリーソフトウェアであり、無保証です。",
        )
    } else {
        (
            "RustWarp is an independent project rewritten in Rust, compatible with TurboWarp and Scratch projects. RustWarp is not affiliated with, endorsed by, or sponsored by TurboWarp or Scratch.",
            "Scratch is a project of the Scratch Foundation, in collaboration with the Lifelong Kindergarten Group at the MIT Media Lab. It is available for free at scratch.mit.edu.",
            "RustWarp is free software licensed under the GNU General Public License v3.0. This program comes with absolutely no warranty.",
        )
    }
}

fn about(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let pal = frame::palette(theme);
    let rtl = rw_i18n::is_rtl();
    let spec = frame::ModalSpec::new(rw_i18n::t("gui.menuBar.about", "About"))
        .width(ABOUT_WIDTH)
        .top(ABOUT_TOP_MARGIN);
    let mut close = false;
    let mut open: Option<&'static str> = None;
    {
        let (desc_default, scratch_default, license_default) = about_copy(rw_i18n::locale_code());
        let frame = frame::modal(ctx, theme, "about-modal", &spec, |ui, body| {
            let max_body_h =
                (ctx.content_rect().height() - ABOUT_VIEWPORT_CHROME_RESERVE).max(160.0);
            let max_scroll_h = (max_body_h - ABOUT_PAD_Y * 2.0).max(100.0);
            let content_w = (body.width() - ABOUT_PAD_X * 2.0).max(120.0);
            let height_id = egui::Id::unique("about-modal-content-h");
            let remembered_h = ctx
                .data(|d| d.get_temp::<f32>(height_id))
                .unwrap_or(max_scroll_h)
                .clamp(64.0, max_scroll_h);
            let mut measured_h = remembered_h;
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: ABOUT_PAD_X as i8,
                    right: ABOUT_PAD_X as i8,
                    top: ABOUT_PAD_Y as i8,
                    bottom: ABOUT_PAD_Y as i8,
                })
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .min_scrolled_height(remembered_h)
                        .max_height(max_scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(content_w);
                            let origin = ui.min_rect().min;
                            let content = Rect::from_min_size(origin, vec2(content_w, 0.0));
                            let mut y = origin.y;

                            y += paragraph_aligned(
                                ui,
                                content,
                                y,
                                &rw_i18n::t("rw.about.description", desc_default),
                                &pal,
                                rtl,
                            );
                            y += paragraph_aligned(
                                ui,
                                content,
                                y,
                                &rw_i18n::t("rw.about.scratch", scratch_default),
                                &pal,
                                rtl,
                            );
                            y += paragraph_aligned(
                                ui,
                                content,
                                y,
                                &rw_i18n::t("rw.about.license", license_default),
                                &pal,
                                rtl,
                            );
                            y += paragraph_aligned(
                                ui,
                                content,
                                y,
                                &rw_i18n::t("tw.menuBar.credits", "Credits"),
                                &pal,
                                rtl,
                            );
                            let credit_w = (content.width() - ABOUT_INDENT).max(60.0);
                            for line in ABOUT_CREDITS {
                                let galley = text::layout(
                                    ui.ctx(),
                                    line,
                                    TextStyle::gui(ABOUT_FONT_SIZE),
                                    Overflow::Wrap(credit_w),
                                );
                                let x = if rtl {
                                    content.right() - ABOUT_INDENT - galley.size.x
                                } else {
                                    content.left() + ABOUT_INDENT
                                };
                                galley.paint(ui.painter(), pos2(x, y), pal.text_primary);
                                y += galley.size.y.max(ABOUT_LINK_LINE_HEIGHT) + 2.0;
                            }
                            y += ABOUT_SECTION_GAP;
                            for (label, url) in ABOUT_LINKS {
                                let link_w =
                                    text::measure(ui.ctx(), label, TextStyle::gui(ABOUT_FONT_SIZE))
                                        .x
                                        .min(credit_w);
                                let link_x = if rtl {
                                    content.right() - ABOUT_INDENT - link_w
                                } else {
                                    content.left() + ABOUT_INDENT
                                };
                                let rect = Rect::from_min_size(
                                    pos2(link_x, y),
                                    vec2(link_w, ABOUT_LINK_LINE_HEIGHT),
                                );
                                let resp = ui
                                    .interact(
                                        rect,
                                        ui.scope_id().with(("about-link", url)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                paint_text_line(
                                    ui,
                                    rect,
                                    label,
                                    TextStyle::gui(ABOUT_FONT_SIZE),
                                    pal.link_color,
                                    rtl,
                                );
                                if resp.hovered() {
                                    ui.painter().line_segment(
                                        [
                                            pos2(rect.left(), rect.bottom() - 2.0),
                                            pos2(rect.right(), rect.bottom() - 2.0),
                                        ],
                                        Stroke::new(1.0, pal.link_color),
                                    );
                                }
                                if resp.clicked() {
                                    open = Some(url);
                                }
                                y += ABOUT_LINK_LINE_HEIGHT;
                            }
                            measured_h = (y - origin.y).max(64.0);
                            ui.allocate_rect(
                                Rect::from_min_size(origin, vec2(content_w, measured_h)),
                                Sense::hover(),
                            );
                        });
                });
            ctx.data_mut(|d| d.insert_temp(height_id, measured_h));
        });
        if frame.close {
            close = true;
        }
    }
    if let Some(url) = open {
        send(rt, "openURL", serde_json::json!([url]));
    }
    if close {
        state.modals.close();
    }
}

// ---------------------------------------------------------------------------
// Username modal (`components/tw-username-modal/`)
// ---------------------------------------------------------------------------

fn is_valid_username(value: &str) -> bool {
    value.len() <= 20
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn username_modal(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let pal = frame::palette(theme);
    let rtl = rw_i18n::is_rtl();
    // scratch-gui components/tw-username-modal/username-modal.css:4 (.modal-content width: 400px)
    let spec =
        frame::ModalSpec::new(rw_i18n::t("tw.usernameModal.title", "Change Username")).width(400.0);

    let mut submit = false;
    let mut reset = false;
    let mut cancel = false;
    {
        let um = &mut state.modals.username_modal;
        let frame_res = frame::modal(ctx, theme, "username-modal", &spec, |ui, body| {
            // scratch-gui components/tw-username-modal/username-modal.css:9 (.body padding: 1.5rem 2.25rem)
            let content = Rect::from_min_size(
                pos2(body.left() + 36.0, body.top() + 24.0),
                vec2((body.width() - 72.0).max(120.0), body.height() - 24.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                ui.set_width(content.width());
                let mut y = content.top();
                // scratch-gui css/typography.css:10-13 sets paragraph size and leading.
                let help_style = TextStyle::gui(16.0).line_height(24.0);

                if um.must_change {
                    let reset_it = rw_i18n::t(
                        "tw.usernameModal.mustChange.resetIt",
                        "reset it (recommended)",
                    );
                    let msg = rw_i18n::t_args(
                        "tw.usernameModal.mustChange",
                        "Sorry, the cloud variable server thinks your username may be unsafe. Please change it to something else or {resetIt}.",
                        &[("resetIt", &reset_it)],
                    );
                    // scratch-gui components/tw-username-modal/username-modal.css:62-68
                    let galley = text::layout(
                        ui.ctx(),
                        &msg,
                        help_style.bold(),
                        Overflow::Wrap(content.width()),
                    );
                    let x = if rtl { content.right() - galley.size.x } else { content.left() };
                    galley.paint(ui.painter(), pos2(x, y), pal.modal_foreground);
                    y += galley.size.y + 16.0;
                }

                // scratch-gui components/tw-username-modal/username-modal.css:18-26 (.text-input: margin-bottom: 1rem; border-radius: 5px; padding: 0 1rem; height: 3rem; font-size: .875rem)
                let valid = is_valid_username(&um.value);
                let input_rect = Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), 48.0));
                let input_id = ui.scope_id().with("tw-username-input");
                let focused = !um.initialized || ui.memory(|m| m.has_focus(input_id));
                let border_color = if !valid {
                    pal.error_primary
                } else if focused {
                    pal.looks_secondary
                } else {
                    pal.ui_black_transparent
                };
                ui.painter().rect(
                    input_rect,
                    CornerRadius::same(5),
                    pal.input_background,
                    Stroke::new(if focused || !valid { 2.0 } else { 1.0 }, border_color),
                    StrokeKind::Inside,
                );
                let resp = ui.add(
                    TextInput::unframed(
                        &mut um.value,
                        input_rect.shrink2(vec2(16.0, 0.0)),
                        TextStyle::gui(14.0),
                        pal.text_primary,
                    )
                    .id(input_id)
                    .char_limit(20),
                );
                if !um.initialized {
                    um.initialized = true;
                    resp.request_focus();
                }
                if (resp.has_focus() || resp.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && is_valid_username(&um.value)
                {
                    submit = true;
                }
                y += 48.0 + 16.0;

                // scratch-gui components/tw-username-modal/username-modal.css:62-64 (.help-text margin-bottom: 1rem)
                let help1 = rw_i18n::t(
                    "tw.usernameModal.help",
                    "This value will be stored in your browser's storage. It may be logged when you interact with projects that contain cloud variables.",
                );
                let help2 = rw_i18n::t(
                    "tw.usernameModal.help2",
                    "Values that do not correspond to a valid Scratch account will typically be rejected by the cloud variable server. We recommend leaving it as-is or changing it to your Scratch username.",
                );
                for text_str in [&help1, &help2] {
                    let g = text::layout(ui.ctx(), text_str, help_style, Overflow::Wrap(content.width()));
                    let tx = if rtl { content.right() - g.size.x } else { content.left() };
                    g.paint(ui.painter(), pos2(tx, y), pal.modal_foreground);
                    y += g.size.y + 16.0;
                }

                // scratch-gui components/tw-username-modal/username-modal.css:34-46 (.button-row button: padding: 0.75rem 1rem; border-radius: 0.25rem; font-weight: 600; font-size: 0.85rem; :disabled opacity: 0.5)
                let valid = is_valid_username(&um.value);
                let reset_label = rw_i18n::t("tw.usernameModal.reset", "Reset");
                let cancel_label = rw_i18n::t("gui.prompt.cancel", "Cancel");
                let ok_label = rw_i18n::t("gui.prompt.ok", "OK");
                let btn_style = TextStyle::gui(13.6).weight(text::Weight::SemiBold);
                let reset_w = (text::measure(ui.ctx(), &reset_label, btn_style).x + 32.0).max(76.0);
                let cancel_w = (text::measure(ui.ctx(), &cancel_label, btn_style).x + 32.0).max(76.0);
                let ok_w = (text::measure(ui.ctx(), &ok_label, btn_style).x + 32.0).max(76.0);
                let btn_h = 40.0;
                let btn_y = y + 4.0;

                let (reset_rect, cancel_rect, ok_rect) = if rtl {
                    let ok_r = Rect::from_min_size(pos2(content.left(), btn_y), vec2(ok_w, btn_h));
                    let cancel_r = Rect::from_min_size(pos2(ok_r.right() + 8.0, btn_y), vec2(cancel_w, btn_h));
                    let reset_r = Rect::from_min_size(pos2(content.right() - reset_w, btn_y), vec2(reset_w, btn_h));
                    (reset_r, cancel_r, ok_r)
                } else {
                    let ok_r = Rect::from_min_size(pos2(content.right() - ok_w, btn_y), vec2(ok_w, btn_h));
                    let cancel_r = Rect::from_min_size(pos2(ok_r.left() - 8.0 - cancel_w, btn_y), vec2(cancel_w, btn_h));
                    let reset_r = Rect::from_min_size(pos2(content.left(), btn_y), vec2(reset_w, btn_h));
                    (reset_r, cancel_r, ok_r)
                };

                let reset_resp = ui
                    .interact(reset_rect, ui.scope_id().with("username-reset"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect(
                    reset_rect,
                    CornerRadius::same(4),
                    pal.input_background,
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(ui.painter(), reset_rect.center(), Align2::CENTER_CENTER, &reset_label, btn_style, pal.text_primary);

                let cancel_resp = ui
                    .interact(cancel_rect, ui.scope_id().with("username-cancel"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect(
                    cancel_rect,
                    CornerRadius::same(4),
                    pal.input_background,
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint_aligned(ui.painter(), cancel_rect.center(), Align2::CENTER_CENTER, &cancel_label, btn_style, pal.text_primary);

                let ok_resp = ui
                    .interact(ok_rect, ui.scope_id().with("username-ok"), if valid { Sense::click() } else { Sense::hover() })
                    .on_hover_cursor(if valid { CursorIcon::PointingHand } else { CursorIcon::Default });
                let ok_alpha = if valid { 1.0 } else { 0.5 };
                ui.painter().rect_filled(ok_rect, CornerRadius::same(4), pal.looks_secondary.gamma_multiply(ok_alpha));
                text::paint_aligned(ui.painter(), ok_rect.center(), Align2::CENTER_CENTER, &ok_label, btn_style, Color32::WHITE.gamma_multiply(ok_alpha));

                if reset_resp.clicked() {
                    reset = true;
                } else if cancel_resp.clicked() {
                    cancel = true;
                } else if valid && ok_resp.clicked() {
                    submit = true;
                }

                ui.allocate_rect(
                    Rect::from_min_size(content.min, vec2(content.width(), btn_y + btn_h + 24.0 - content.top())),
                    Sense::hover(),
                );
            });
        });
        if frame_res.close {
            cancel = true;
        }
    }

    if reset {
        send(rt, "tw.resetUsername", serde_json::json!([]));
        state.modals.close();
    } else if submit {
        let value = state.modals.username_modal.value.clone();
        state.username.clone_from(&value);
        send(rt, "tw.setUsername", serde_json::json!([value]));
        state.modals.close();
    } else if cancel {
        state.modals.close();
    }
}

/// About モーダルを開く。
pub fn open_about(state: &mut AppState) {
    state.modals.open(ModalKind::About);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_modal_links_and_disclaimer_rules() {
        assert_eq!(
            ABOUT_LINKS[0],
            (
                "github.com/rbstxt/rustwarp",
                "https://github.com/rbstxt/rustwarp"
            )
        );
        assert_eq!(
            ABOUT_LINKS[1],
            (
                "github.com/rbstxt/rustwarp/issues",
                "https://github.com/rbstxt/rustwarp/issues"
            )
        );
        // Every link the About modal opens must belong to RustWarp, Scratch, or
        // the TurboWarp project RustWarp is built on top of.
        for (label, url) in ABOUT_LINKS {
            assert!(
                url.starts_with("https://github.com/rbstxt/rustwarp")
                    || url.starts_with("https://turbowarp.org/")
                    || url.starts_with("https://scratch.mit.edu/"),
                "unexpected About link {label} -> {url}"
            );
            assert_ne!(url, "https://github.com/TurboWarp/scratch-gui");
        }
        for locale in ["en", "ja", "ja-Hira"] {
            let (desc, scratch, license) = about_copy(locale);
            for text in [desc, scratch, license] {
                assert!(
                    !text.to_ascii_lowercase().contains("fork"),
                    "About modal copy for {locale} must not contain disallowed wording"
                );
            }
            assert!(license.contains("GNU") && license.contains("v3.0"));
        }
        let (en_desc, _, _) = about_copy("en");
        assert!(
            en_desc
                .contains("not affiliated with, endorsed by, or sponsored by TurboWarp or Scratch")
        );
        let (ja_desc, _, _) = about_copy("ja");
        assert!(ja_desc.contains("提携・推奨・後援関係にはありません"));
    }
}
