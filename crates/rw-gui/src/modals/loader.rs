//! `components/loader/` の再現。プロジェクト読み込み中の全画面表示。
//!
//! 参考実装にはランダムなメッセージは無い（`gui.loader.headline` /
//! `gui.loader.creating` と進捗メッセージのみ）ため、ここでも追加していない。

use egui::{Align2, Color32, Rect, pos2, vec2};
use rw_core::{AppState, LoaderTitle};
use rw_theme::{
    Theme,
    text::{self, TextStyle},
};

const ANIMATION_WIDTH: f32 = 125.0; // scratch-gui components/loader/loader.css:29 (width: 125px)
const ANIMATION_HEIGHT: f32 = 150.0; // scratch-gui components/loader/loader.css:30 (height: 150px)
const BLOCK_HEIGHT: f32 = 45.0; // scratch-gui components/loader/loader.css:37 (height: 30% of 150px = 45px)
const BLOCK_STEP_Y: f32 = 41.0; // scratch-gui components/loader/loader.css:37-38 (45px + margin-top: -4px = 41px)
const SLIDE_DISTANCE_Y: f64 = 50.0; // scratch-gui components/loader/loader.css:67 (translateY(50px))
const ANIMATION_PERIOD_SECS: f64 = 1.5; // scratch-gui components/loader/loader.css:42 (1.5s ease infinite)
const TITLE_FONT_SIZE: f32 = 32.0; // scratch-gui components/loader/loader.css:166 (font-size: 2rem = 32px)
const TITLE_MARGIN_Y: f32 = 12.0; // scratch-gui components/loader/loader.css:168 (margin: 0.75rem 0 = 12px)
const MESSAGE_FONT_SIZE: f32 = 16.0; // scratch-gui css/typography.css:11 (1rem = 16px)
const BAR_WIDTH: f32 = 250.0; // scratch-gui components/loader/loader.css:177 (width: 250px)
const BAR_HEIGHT: f32 = 8.0; // scratch-gui components/loader/loader.css:178 (height: 8px)
const BAR_RADIUS: u8 = 8; // scratch-gui components/loader/loader.css:179 (border-radius: 8px)
// scratch-gui components/loader/loader.css:180 ($ui-white-transparent-default = hsla(0,100%,100%,0.25))
fn bar_track_color() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 64)
}

pub fn show(ctx: &egui::Context, state: &AppState, theme: &Theme) {
    let loader = &state.modals.loader;
    if !loader.visible {
        return;
    }
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("loader-overlay"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            show_in(ui, screen, state, theme);
        });
}

/// The player and non-fullscreen embed mount this inside the stage wrapper
/// (scratch-gui components/stage-wrapper/stage-wrapper.jsx:25-56).
pub fn show_in(ui: &mut egui::Ui, rect: Rect, state: &AppState, theme: &Theme) {
    let clip = ui.clip_rect().intersect(rect);
    if !clip.is_positive() {
        return;
    }
    let loader = &state.modals.loader;
    let capture = crate::is_pixel_state(ui.ctx(), "loading-project");
    let time = ui.input(|i| i.time);

    let mut surface = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    surface.set_clip_rect(clip);
    surface.interact(
        rect,
        surface.id().with("loader-background"),
        egui::Sense::click(),
    );
    let ui = &mut surface;
    // scratch-gui components/loader/loader.css:5-19.
    ui.painter().rect_filled(rect, 0, theme.menu_bar_background);
    let container =
        Rect::from_center_size(rect.center(), vec2(BAR_WIDTH, 246.0)).translate(vec2(0.0, 23.0));

    // ブロックアニメーション（1.5s ease のループ）
    let animation = Rect::from_min_size(
        pos2(
            container.center().x - ANIMATION_WIDTH * 0.5,
            container.top(),
        ),
        vec2(ANIMATION_WIDTH, ANIMATION_HEIGHT),
    );
    let phase = if capture {
        1499.0 / 1500.0
    } else {
        (time / ANIMATION_PERIOD_SECS) % 1.0
    };
    // Intrinsic aspect-scaled widths at height 45px from components/loader/*-block.svg
    let blocks = [
        (
            rw_theme::gui_asset!("components/loader/top-block.svg"),
            123.421875,
            0.0,
            0.33,
        ),
        (
            rw_theme::gui_asset!("components/loader/middle-block.svg"),
            87.421875,
            0.33,
            0.66,
        ),
        (
            rw_theme::gui_asset!("components/loader/bottom-block.svg"),
            109.28125,
            0.66,
            1.0,
        ),
    ];
    let rtl = rw_i18n::is_rtl();
    for (index, (source, width, start, end)) in blocks.into_iter().enumerate() {
        let t = ((phase - start) / (end - start)).clamp(0.0, 1.0);
        // loader.css:42-50 applies CSS ease to each animated segment.
        let t = if capture {
            t
        } else {
            f64::from(rw_theme::css_ease(t as f32))
        };
        let dy = SLIDE_DISTANCE_Y * (1.0 - t);
        let alpha = (t * 255.0) as u8;
        let x = if rtl {
            animation.right() - width
        } else {
            animation.left()
        };
        let block = Rect::from_min_size(
            pos2(x, animation.top() + index as f32 * BLOCK_STEP_Y + dy as f32),
            vec2(width, BLOCK_HEIGHT),
        );
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
        if rtl {
            crate::stage_header::icons::paint_image_flipped(
                ui,
                egui::Image::new(source).show_loading_spinner(false),
                block,
                tint,
            );
        } else {
            egui::Image::new(source)
                .tint(tint)
                .show_loading_spinner(false)
                .paint_at(ui, block);
        }
    }

    let title = match loader.title {
        LoaderTitle::LoadingProject => rw_i18n::t("gui.loader.headline", "Loading Project"),
        LoaderTitle::CreatingProject => rw_i18n::t("gui.loader.creating", "Creating Project"),
    };
    let title_y = animation.bottom() + TITLE_MARGIN_Y;
    text::paint_aligned(
        ui.painter(),
        pos2(container.center().x, title_y),
        Align2::CENTER_TOP,
        &title,
        TextStyle::gui(TITLE_FONT_SIZE).bold(),
        Color32::WHITE,
    );
    // loader.jsx:75-80 displays project-data status before the first asset request.
    let message = if let Some((complete, total)) = loader.asset_counts {
        // scratch-gui components/loader/loader.jsx:36-45,87-93.
        let (id, fallback) = if loader.remote {
            (
                "tw.loader.downloadingAssets",
                "Downloading assets ({complete}/{total}) …",
            )
        } else {
            (
                "tw.loader.loadingAssets",
                "Loading assets ({complete}/{total}) …",
            )
        };
        rw_i18n::t_args(
            id,
            fallback,
            &[
                ("complete", &complete.to_string()),
                ("total", &total.to_string()),
            ],
        )
    } else if loader.message.is_empty() {
        rw_i18n::t("tw.loader.projectData", "Loading project …")
    } else {
        loader.message.clone()
    };
    text::paint_aligned(
        ui.painter(),
        pos2(container.center().x, title_y + 51.0),
        Align2::CENTER_TOP,
        &message,
        TextStyle::gui(MESSAGE_FONT_SIZE),
        Color32::WHITE,
    );

    // scratch-gui components/loader/loader.css:176-192 (.bar-outer, .bar-inner)
    let bar = Rect::from_min_size(
        pos2(
            container.center().x - BAR_WIDTH * 0.5,
            title_y + 51.0 + 25.0,
        ),
        vec2(BAR_WIDTH, BAR_HEIGHT),
    );
    ui.painter()
        .rect_filled(bar, egui::CornerRadius::same(BAR_RADIUS), bar_track_color());
    if loader.progress > 0.0 {
        // The straight edge of .bar-inner is clipped by the rounded .bar-outer.
        let filled =
            Rect::from_min_size(bar.min, vec2(bar.width() * loader.progress, bar.height()));
        ui.painter().with_clip_rect(filled).rect_filled(
            bar,
            egui::CornerRadius::same(BAR_RADIUS),
            Color32::WHITE,
        );
    }
    if !capture {
        ui.request_repaint();
    }
}
