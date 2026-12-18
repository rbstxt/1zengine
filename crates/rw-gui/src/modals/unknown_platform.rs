//! `components/tw-unknown-platform-modal/` implementation (GPL-3.0).

use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame;

const WIDTH: f32 = 480.0; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:4 (max-width: 480px)
const TOP_MARGIN: f32 = 50.0; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:5 (margin-top: 50px)
const BODY_PAD_X: f32 = 36.0; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:10 (padding: 1.5rem 2.25rem)
const BODY_PAD_Y: f32 = 24.0; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:10 (1.5rem = 24px)
const BODY_GAP: f32 = 16.0; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:15 (gap: 1rem = 16px)
const BODY_FONT_SIZE: f32 = 16.0; // scratch-gui css/typography.css:11 (p: 1rem = 16px); unknown-platform-modal.css:30 (font: inherit)
const BUTTON_RADIUS: u8 = 4; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:33 (border-radius: 0.25rem = 4px)
const BUTTON_DISABLED_OPACITY: f32 = 0.8; // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:39 (opacity: 0.8)
const BUTTON_DELAY_SECS: f64 = 1.0; // scratch-gui containers/tw-unknown-platform-modal.jsx:25 (1000ms)

fn platform_to_string(name: Option<&str>, url: Option<&str>) -> String {
    match (
        name.filter(|s| !s.is_empty()),
        url.filter(|s| !s.is_empty()),
    ) {
        (Some(n), Some(u)) => format!("\"{n} ({u})\""),
        (Some(n), None) => format!("\"{n}\""),
        (None, Some(u)) => format!("\"{u}\""),
        (None, None) => "\"(?)\"".to_owned(),
    }
}

pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let Some(prompt_id) = state.modals.unknown_platform.as_ref().map(|s| s.id) else {
        state.modals.close();
        return;
    };

    let now = ctx.input(|i| i.time);
    let (can_close, details) = {
        let up = state
            .modals
            .unknown_platform
            .as_mut()
            .expect("unknown_platform");
        let opened_at = *up.opened_at.get_or_insert(now);
        let elapsed = (now - opened_at).max(0.0);
        let ready = if elapsed < BUTTON_DELAY_SECS {
            ctx.request_repaint_after(Duration::from_secs_f64(
                (BUTTON_DELAY_SECS - elapsed).max(0.02),
            ));
            false
        } else {
            true
        };
        (
            ready,
            platform_to_string(up.name.as_deref(), up.url.as_deref()),
        )
    };

    let pal = frame::palette(theme);
    let spec = frame::ModalSpec::new(rw_i18n::t("tw.unknownPlatform.title", "Unknown Platform"))
        .width(WIDTH)
        .top(TOP_MARGIN)
        .close_on_escape(can_close);

    let mut acknowledged = false;
    let frame_res = frame::modal(ctx, theme, "unknown-platform-modal", &spec, |ui, body| {
        let content = Rect::from_min_size(
            pos2(body.left() + BODY_PAD_X, body.top() + BODY_PAD_Y),
            vec2(
                (body.width() - BODY_PAD_X * 2.0).max(120.0),
                body.height() - BODY_PAD_Y,
            ),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.set_width(content.width());
            let mut y = content.top();

            let p1 = rw_i18n::t(
                "tw.unknownPlatform.1",
                "The project was made for a different platform:",
            );
            let g1 = text::layout(
                ui.ctx(),
                &p1,
                TextStyle::gui(BODY_FONT_SIZE),
                Overflow::Wrap(content.width()),
            );
            g1.paint(ui.painter(), pos2(content.left(), y), pal.text_primary);
            y += g1.size.y + BODY_GAP;

            // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:18-24 (.details)
            let details_galley = text::layout(
                ui.ctx(),
                &details,
                TextStyle::new(text::Font::Monospace, BODY_FONT_SIZE),
                Overflow::Ellipsis(content.width()),
            );
            details_galley.paint(ui.painter(), pos2(content.left(), y), pal.text_primary);
            y += details_galley.size.y + BODY_GAP;

            let p2 = rw_i18n::t_args(
                "tw.unknownPlatform.2",
                "Compatibility with {APP_NAME} is not guaranteed. You can continue at your own risk, but we may not be able to help if you encounter any problems.",
                &[("APP_NAME", "RustWarp")],
            );
            let g2 = text::layout(
                ui.ctx(),
                &p2,
                TextStyle::gui(BODY_FONT_SIZE),
                Overflow::Wrap(content.width()),
            );
            g2.paint(ui.painter(), pos2(content.left(), y), pal.text_primary);
            y += g2.size.y + BODY_GAP;

            // scratch-gui components/tw-unknown-platform-modal/unknown-platform-modal.css:29-40 (.button)
            let label = rw_i18n::t("tw.unknownPlatform.continue", "I understand");
            let btn_rect = Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), 44.0));
            let sense = if can_close { Sense::click() } else { Sense::hover() };
            let resp = ui
                .interact(btn_rect, ui.scope_id().with("unknown-platform-continue"), sense)
                .on_hover_cursor(if can_close { CursorIcon::PointingHand } else { CursorIcon::Default });
            let alpha = if can_close { 1.0 } else { BUTTON_DISABLED_OPACITY };
            ui.painter().rect(
                btn_rect,
                CornerRadius::same(BUTTON_RADIUS),
                pal.looks_secondary.gamma_multiply(alpha),
                Stroke::new(1.0, pal.ui_black_transparent),
                StrokeKind::Inside,
            );
            text::paint_aligned(
                ui.painter(),
                btn_rect.center(),
                Align2::CENTER_CENTER,
                &label,
                TextStyle::gui(BODY_FONT_SIZE).bold(),
                Color32::WHITE.gamma_multiply(alpha),
            );
            if can_close && resp.clicked() {
                acknowledged = true;
            }

            ui.allocate_rect(
                Rect::from_min_size(content.min, vec2(content.width(), btn_rect.bottom() + BODY_PAD_Y - content.top())),
                Sense::hover(),
            );
        });
    });

    if frame_res.close && can_close {
        acknowledged = true;
    }

    if acknowledged {
        rt.send(Command::Raw {
            method: "tw.unknownPlatformResponse".into(),
            args_json: format!("[{prompt_id}]"),
        });
        state.modals.close_unknown_platform(prompt_id);
    }
}
