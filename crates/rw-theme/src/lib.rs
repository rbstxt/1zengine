//! TurboWarp's editor palette, shared CSS metrics, and text rendering.
//!
//! `Theme::default()` is the upstream light editor with the red accent.
//!
//! Call [`Theme::install`] with the detected preferences when creating the egui context.
//! Use [`Theme::apply`] to replace the palette later. On the web, [`preferences`] reads and
//! writes TurboWarp's `tw:theme` key and exposes the media-query change listener.
//!
//! [`text`] provides logical-pixel measurement, wrapping, ellipsis and painting.
//! [`text::Label`] wraps that API as an egui widget. [`TextInput`] uses egui's editing state
//! for navigation, selection, clipboard and IME events.
//!
//! The browser paints shaped text runs with Canvas2D and caches the resulting egui textures.
//! It measures advances with `measureText` and gets the line-box height and baseline from a DOM
//! probe cached by style, line-height, and text when fallback fonts can affect the line box.
//! Native builds use egui's HarfRust and
//! Skrifa font engine with the system Helvetica Neue collection on macOS.
//!
//! [`fonts::CostumeFont`] exposes each Scratch costume font by its SVG family name,
//! plus the upstream WOFF2 data and the decoded font tables.
//! [`blocks::BlockTheme`] supplies the block palettes and high-contrast SVG overrides.

pub mod blocks;
mod css;
pub mod fonts;
mod input;
pub mod preferences;
mod style;
pub mod text;
mod theme;

pub use css::{REM, filters, metrics, shadows, typography, z_index};
pub use input::TextInput;
pub use style::{css_ease, css_ease_out};
pub use theme::{Accent, EditorDarkModeColors, LinearGradient, Mode, Theme};

/// Scale the player's rem-based CSS metrics from the browser's root font size.
pub fn set_player_root_font_size(ctx: &egui::Context, size: f32) {
    let scale = if size.is_finite() && size > 0.0 {
        size / REM
    } else {
        1.0
    };
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique("rw_player_rem_scale"), scale));
}

pub fn player_rem_scale(ctx: &egui::Context) -> f32 {
    ctx.data(|data| {
        data.get_temp(egui::Id::unique("rw_player_rem_scale"))
            .unwrap_or(1.0)
    })
}

fn fg_popup_rects_id() -> egui::Id {
    egui::Id::unique("rw_fg_popup_rects")
}

fn dismiss_popups_id() -> egui::Id {
    egui::Id::unique("rw_dismiss_popups")
}

/// Reset per-frame foreground popup rects and latch any popup-dismiss signal.
pub fn begin_frame_popups(ctx: &egui::Context, dismiss: bool) {
    ctx.data_mut(|data| {
        data.insert_temp(fg_popup_rects_id(), Vec::<egui::Rect>::new());
        data.insert_temp(dismiss_popups_id(), dismiss);
    });
}

/// Record a visible foreground popup / floating window rect so DOM stage overlays drop behind it
/// and stage pointer events are suppressed while it is open.
pub fn register_foreground_popup(ctx: &egui::Context, rect: egui::Rect) {
    if !rect.is_positive() {
        return;
    }
    ctx.data_mut(|data| {
        let rects = data.get_temp_mut_or_default::<Vec<egui::Rect>>(fg_popup_rects_id());
        rects.push(rect);
    });
}

/// Read all foreground popup rects registered during the current frame as `[x, y, w, h]`.
pub fn foreground_popups(ctx: &egui::Context) -> Vec<[f32; 4]> {
    ctx.data(|data| {
        data.get_temp::<Vec<egui::Rect>>(fg_popup_rects_id())
            .map(|rects| {
                rects
                    .into_iter()
                    .map(|r| [r.min.x, r.min.y, r.width(), r.height()])
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// True for the current frame when an external event (DOM stage click or viewport resize)
/// requested that open egui popups/menus close.
pub fn popups_dismissed(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(dismiss_popups_id()).unwrap_or(false))
}

/// `assets/gui/` 以下の画像を埋め込んで egui の ImageSource にする。
/// パスは scratch-gui の `src/` からの相対パスと同じ（例: `"components/menu-bar/tw-advanced.svg"`）。
/// SVG の読み込みは rw-app が `egui_extras::install_image_loaders` で有効にしている。
#[macro_export]
macro_rules! gui_asset {
    ($path:literal) => {
        egui::ImageSource::Bytes {
            uri: ::std::borrow::Cow::Borrowed(concat!("bytes://gui/", $path)),
            bytes: egui::load::Bytes::Static(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/gui/",
                $path
            ))),
        }
    };
}
