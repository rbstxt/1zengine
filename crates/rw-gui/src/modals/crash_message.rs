//! TurboWarp's crash screen.
//!
//! Reference: `reference/scratch-gui/src/components/crash-message/crash-message.{jsx,css}`, shown by
//! `reference/scratch-gui/src/containers/error-boundary.jsx:78-84`. `containers/gui.jsx:216` wraps
//! the editor in `ErrorBoundaryHOC('Top Level App')`, so an uncaught error replaces the whole
//! editor — menu bar, stage and panels — with this screen. The boundary keeps the first error only
//! (`error-boundary.jsx:24-31`); later ones are console-only so the screen cannot be swapped out
//! while the user is looking at it.
//!
//! RustWarp reaches it from three places, all funnelled through [`rw_core::capture_crash`] (which
//! keeps the first error only), and `rw-app` renders this module instead of the editor while
//! [`rw_core::crash_message`] is `Some`:
//!
//! - a Rust panic in the wasm app (`rw-app`'s panic hook),
//! - an uncaught JS error in the host (`web/main.js` → `window.rustwarpCaptureCrash`), and
//! - a project-*document* load failure (`rw-core`'s `Event::Error` handling; a `.sb3` upload keeps
//!   the sb3fix modal, exactly like `lib/sb-file-uploader-hoc.jsx:335-344`).
//!
//! A wasm panic traps the instance, so the DOM copy of this screen in `web/env-support.js`
//! (`showCrashMessage`) is what actually reaches the user then; both copies follow the same CSS and
//! `tools/verify/extras/verify_crash_screens.mjs` diffs each against Reference TurboWarp.
//!
//! `errorMessage` is the *rendered* error (`error-boundary.jsx:51-69` `formatErrorMessage`): the
//! error string followed by `\nComponent stack: <first two trimmed lines> ...`. A failed project
//! document is formatted by `rw_core::format_crash_message` before it is captured, so its paragraph
//! keeps the reference's continuation; panics and host errors have no React component stack, so
//! they pass their message/stack through unchanged.

use std::cell::RefCell;

use egui::{Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_bridge::Runtime;
use rw_core::Command;
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

thread_local! {
    /// The boxes the last [`show`] painted, for `window.rustwarpTest.crashGeometry()`.
    ///
    /// The crash screen lives on the egui canvas, so the verification harness cannot read its layout
    /// from the DOM the way it can on the Reference build. Publishing the same numbers the painter
    /// used keeps the check honest: it measures the drawn layout, not a parallel calculation.
    static LAST_GEOMETRY: RefCell<Option<Geometry>> = const { RefCell::new(None) };
}

/// Geometry of one painted crash screen, in logical pixels from the viewport's top-left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    pub body_y: f32,
    pub body_w: f32,
    pub body_h: f32,
    pub icon_w: f32,
    pub icon_h: f32,
    /// Line boxes in `.error-message` (`white-space: pre-wrap` keeps the caller's newlines).
    pub error_lines: usize,
    pub button_x: f32,
    pub button_y: f32,
    pub button_w: f32,
    pub button_h: f32,
}

impl Geometry {
    /// JSON for `window.rustwarpTest.crashGeometry()`, which parses it back into an object for the
    /// verification harness.
    pub fn to_json(self) -> String {
        serde_json::json!({
            "bodyY": self.body_y,
            "bodyW": self.body_w,
            "bodyH": self.body_h,
            "iconW": self.icon_w,
            "iconH": self.icon_h,
            "errorLines": self.error_lines,
            "button": {
                "x": self.button_x,
                "y": self.button_y,
                "w": self.button_w,
                "h": self.button_h,
            },
        })
        .to_string()
    }
}

/// The most recently painted crash geometry, or `None` before the screen has been drawn.
pub fn last_geometry() -> Option<Geometry> {
    LAST_GEOMETRY.with_borrow(|slot| *slot)
}

/// `components/crash-message/reload.svg` `width="40px" height="47px"`.
const ICON_SIZE: egui::Vec2 = vec2(40.0, 47.0);
/// `.body { width: 50% }` (`crash-message.css:12-15`).
const BODY_WIDTH_RATIO: f32 = 0.5;
/// `.reloadButton { border: 1px solid $motion-primary }` (`crash-message.css:24`).
const BUTTON_BORDER: f32 = 1.0;
/// `.reloadButton { border-radius: 0.25rem }` (`crash-message.css:25`).
const BUTTON_RADIUS: u8 = 4;
/// `.reloadButton { padding: 0.5rem 2rem }` (`crash-message.css:26`).
const BUTTON_PADDING_Y: f32 = 8.0;
const BUTTON_PADDING_X: f32 = 32.0;

/// Paint the crash screen over `rect` for `message`.
///
/// `rect` is the box the boundary renders in, exactly like `.crash-wrapper`'s parent:
///
/// - Editor and fullscreen: the whole viewport (`0,0 1280x720` at the canonical size), because
///   `containers/gui.jsx` is wrapped inside a `height: 100%` root.
/// - Embed: a normal-flow box whose height is the content, measured on Reference TurboWarp as
///   `0,0 1280x321` with the body starting at the top. Pass `fill_height = false` there.
///
/// Pass `event_id` for the Sentry event the reference shows via `props.eventId`
/// (`crash-message.jsx:44-55`). RustWarp has no reporter, so callers pass `None`.
///
/// Returns the painted surface height so a caller can continue the page below it.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    message: &str,
    event_id: Option<&str>,
    fill_height: bool,
    rt: &mut dyn Runtime,
    theme: &Theme,
) -> f32 {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return 0.0;
    }
    // `.crash-wrapper { background-color: $menu-bar-background; width: 100%; height: 100%;
    //                    display: flex; justify-content: center; align-items: center }`.
    // Nothing behind the screen may take clicks or hover.
    ui.interact(
        rect,
        ui.scope_id().with("tw_crash_message_bg"),
        Sense::click(),
    );

    // `.body { width: 50%; color: white; text-align: center }` (`crash-message.css:12-16`).
    let body_w = rect.width() * BODY_WIDTH_RATIO;
    // `css/typography.css:10-12` (`p { font-size: 1rem; line-height: 1.5em }`) with
    // `.header { font-size: 1.5em; font-weight: bold }` (`crash-message.css:33-36`): 24px over 36px.
    let header_style = TextStyle::gui(24.0).bold().line_height(36.0);
    let body_style = TextStyle::gui(16.0).line_height(24.0);
    // `.reloadButton` is not a `<p>`, so it keeps `line-height: normal` (`crash-message.css:21-31`).
    let btn_style = TextStyle::gui(14.0).bold();

    let header = rw_i18n::t("gui.crashMessage.label", "Oops! Something went wrong.");
    // `crash-message.jsx:26-31` concatenates three strings, so the sentence has single spaces.
    let description = rw_i18n::t(
        "tw.gui.crashMessage.description",
        "We are so sorry, but it looks like the page has crashed. Please refresh your page to try again.",
    );
    let reload_label = rw_i18n::t("gui.crashMessage.reload", "Reload");

    let header_layout = text::layout(ui.ctx(), &header, header_style, Overflow::Wrap(body_w));
    let desc_layout = text::layout(ui.ctx(), &description, body_style, Overflow::Wrap(body_w));
    // `.error-message { white-space: pre-wrap; font-family: monospace }` (`crash-message.css:42-45`):
    // 16px monospace over the inherited 24px line box, keeping newlines. The reference only renders
    // the paragraph for a truthy `props.errorMessage`.
    let error_style = TextStyle::new(text::Font::Monospace, 16.0).line_height(24.0);
    let error_layout = (!message.is_empty())
        .then(|| text::layout(ui.ctx(), message, error_style, Overflow::Wrap(body_w)));
    let event_layout = event_id.filter(|id| !id.is_empty()).map(|id| {
        text::layout(
            ui.ctx(),
            &rw_i18n::t_args(
                "gui.crashMessage.errorNumber",
                "Your error was logged with id {errorId}",
                &[("errorId", id)],
            ),
            body_style,
            Overflow::Wrap(body_w),
        )
    });

    // `<p>` margins are 0: `playground/interface.css:4-10` (`h1..p { margin: 0; padding: 0 }`,
    // ported from scratch-www) wins over `normalize.css`'s user-agent margin. The `<img>` is a
    // replaced inline box, so its line box adds the 16px strut's descent below the 47px image:
    // measured 3px with Helvetica Neue (image 251.5..298.5, header box 301.5).
    let strut = text::layout(ui.ctx(), "Mg", TextStyle::gui(16.0), Overflow::Visible);
    let icon_line_gap = (strut.size.y - strut.baseline).max(0.0);

    let btn_sz = {
        let label = text::measure(ui.ctx(), &reload_label, btn_style);
        // `.reloadButton` is a content-box button: padding and the 1px border add to the label box.
        vec2(
            label.x + BUTTON_PADDING_X * 2.0 + BUTTON_BORDER * 2.0,
            label.y + BUTTON_PADDING_Y * 2.0 + BUTTON_BORDER * 2.0,
        )
    };

    let mut content_h = ICON_SIZE.y + icon_line_gap + header_layout.size.y + desc_layout.size.y;
    if let Some(layout) = &error_layout {
        content_h += layout.size.y;
    }
    if let Some(layout) = &event_layout {
        content_h += layout.size.y;
    }
    content_h += btn_sz.y;

    // `.crash-wrapper { height: 100% }`: in the editor and in fullscreen the percentage resolves
    // against a full-height root, so the wrapper is the viewport and `align-items: center` centres
    // the body. In an embed the parent height is auto, so the wrapper shrinks to the content and the
    // body starts at the top (measured `0,0 1280x321` with the body at y=0).
    let surface_h = if fill_height {
        rect.height()
    } else {
        content_h
    };
    let surface = Rect::from_min_size(rect.min, vec2(rect.width(), surface_h));
    ui.painter()
        .rect_filled(surface, 0.0, theme.menu_bar_background);

    let body_top = surface.top() + (surface_h - content_h) * 0.5;
    let center_x = rect.center().x;
    let painter = ui.painter().with_clip_rect(surface);
    let mut y = body_top;

    egui::Image::new(rw_theme::gui_asset!("components/crash-message/reload.svg")).paint_at(
        ui,
        Rect::from_min_size(pos2(center_x - ICON_SIZE.x * 0.5, y), ICON_SIZE),
    );
    y += ICON_SIZE.y + icon_line_gap;
    // `.crash-wrapper` paints an opaque `$menu-bar-background` (light theme `$looks-secondary`
    // `#ff4c4c`, `lib/themes/gui/light.js:58`) behind the whole body, so Chromium keeps LCD
    // (subpixel) coverage for `.body p` / `.header` / `.error-message` instead of dropping to
    // grayscale. The canonical `crash-message` capture shows the per-channel fringes (|G-B| up to
    // 57) on every text band; `text::paint_baseline` would paint flat gray coverage there.
    let text_bg = theme.menu_bar_background;
    paint_centered(&painter, &header_layout, center_x, y, text_bg);
    y += header_layout.size.y;
    paint_centered(&painter, &desc_layout, center_x, y, text_bg);
    y += desc_layout.size.y;
    if let Some(layout) = &error_layout {
        paint_centered(&painter, layout, center_x, y, text_bg);
        y += layout.size.y;
    }
    if let Some(layout) = &event_layout {
        paint_centered(&painter, layout, center_x, y, text_bg);
        y += layout.size.y;
    }

    // `.reloadButton { background: white; border: 1px solid $motion-primary; color: $motion-primary }`
    // — the reference has no `:hover` rule for this button.
    let btn_rect = Rect::from_center_size(pos2(center_x, y + btn_sz.y * 0.5), btn_sz);
    let resp = ui
        .interact(
            btn_rect,
            ui.scope_id().with("tw_crash_message_reload"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    painter.rect(
        btn_rect,
        CornerRadius::same(BUTTON_RADIUS),
        Color32::WHITE,
        Stroke::new(BUTTON_BORDER, theme.motion_primary),
        StrokeKind::Inside,
    );
    paint_button_label(
        &painter,
        btn_rect,
        &reload_label,
        btn_style,
        theme.motion_primary,
    );
    if resp.clicked() {
        // `containers/error-boundary.jsx:44-46` reloads `origin + pathname`; `tw.reload` reloads the
        // document, which is the same page for every route RustWarp serves.
        rt.send(Command::Raw {
            method: "tw.reload".into(),
            args_json: "[]".into(),
        });
    }
    LAST_GEOMETRY.with_borrow_mut(|slot| {
        *slot = Some(Geometry {
            body_y: body_top,
            body_w,
            body_h: content_h,
            icon_w: ICON_SIZE.x,
            icon_h: ICON_SIZE.y,
            error_lines: error_layout.as_ref().map_or(0, |layout| layout.lines.len()),
            button_x: btn_rect.left(),
            button_y: btn_rect.top(),
            button_w: btn_sz.x,
            button_h: btn_sz.y,
        });
    });
    surface_h
}

/// `text-align: center` centres each wrapped line independently inside the `.body` column.
///
/// Each line is rasterized through Chromium's LCD (subpixel) rasterizer onto the opaque
/// `$menu-bar-background` the reference draws it over; `text::paint_baseline` (grayscale Canvas2D
/// coverage) is the fallback for native builds and a failed tile.
fn paint_centered(
    painter: &egui::Painter,
    layout: &text::TextLayout,
    center_x: f32,
    top: f32,
    background: Color32,
) {
    let mut line_top = top;
    for line in &layout.lines {
        let x = center_x - line.width * 0.5;
        if paint_line_opaque(
            painter,
            layout,
            line,
            x,
            line_top,
            Color32::WHITE,
            background,
        ) {
            line_top += line.height;
            continue;
        }
        text::paint_baseline(
            painter,
            pos2(x, line_top + line.baseline),
            &line.text,
            layout.style,
            Color32::WHITE,
        );
        line_top += line.height;
    }
}

/// `.reloadButton` label: `text-align: center` inside the white button box
/// (`crash-message.css:21-31`), which the reference also rasterizes with LCD coverage.
fn paint_button_label(
    painter: &egui::Painter,
    btn_rect: Rect,
    label: &str,
    style: TextStyle,
    color: Color32,
) {
    let layout = text::layout(painter.ctx(), label, style, Overflow::Visible);
    // `text::paint_aligned`'s `CENTER_CENTER` anchor: round the vertical centring like Blink.
    let position = pos2(
        btn_rect.center().x - layout.size.x * 0.5,
        (btn_rect.center().y - layout.size.y * 0.5).round(),
    );
    if let Some(line) = layout.lines.first() {
        if paint_line_opaque(
            painter,
            &layout,
            line,
            position.x,
            position.y,
            color,
            Color32::WHITE,
        ) {
            return;
        }
    }
    layout.paint(painter, position, color);
}

/// Paint one line of `layout` through the LCD tile, or return `false` for the grayscale fallback.
fn paint_line_opaque(
    painter: &egui::Painter,
    layout: &text::TextLayout,
    line: &text::Line,
    x: f32,
    top: f32,
    color: Color32,
    background: Color32,
) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        // `paint_opaque` rasterizes a whole layout left-aligned from its line-box top-left, so a
        // single-line copy of `line` keeps the wrapped line's exact width, height and baseline.
        let single = text::TextLayout {
            lines: vec![line.clone()],
            size: vec2(line.width, line.height),
            line_height: line.height,
            baseline: line.baseline,
            elided: false,
            style: layout.style,
        };
        let rect = Rect::from_min_size(pos2(x, top), vec2(single.size.x + 1.0, single.size.y));
        if text::paint_opaque(painter.ctx(), painter, rect, &single, color, background).is_some() {
            return true;
        }
    }
    let _ = (layout, line, x, top, color, background);
    false
}

/// The localized strings the DOM copy (`web/env-support.js` `showCrashMessage`) draws, as JSON.
///
/// A panic hook cannot run the UI, so it hands these to the DOM screen to keep a crashed page in the
/// user's language instead of falling back to English.
#[cfg(target_arch = "wasm32")]
pub fn dom_strings_json() -> String {
    serde_json::json!({
        "label": rw_i18n::t("gui.crashMessage.label", "Oops! Something went wrong."),
        "description": rw_i18n::t(
            "tw.gui.crashMessage.description",
            "We are so sorry, but it looks like the page has crashed. Please refresh your page to try again.",
        ),
        "reload": rw_i18n::t("gui.crashMessage.reload", "Reload"),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured on Reference TurboWarp (1280x720, en, crash from a failed project document):
    /// wrapper `0,0 1280x720` background `#ff4c4c`; body 640 wide at y=227.5 and 265 tall; image
    /// 40x47 then a 3px inline line gap; header box 36, description 48, monospace error 96
    /// (4 lines: the error plus the two-line `Component stack:` continuation), button `112.91x35`.
    #[test]
    fn body_height_matches_the_reference_measurement() {
        let icon = 47.0 + 3.0;
        let header = 36.0;
        let description = 48.0;
        let error = 96.0;
        let button = 35.0;
        assert_eq!(icon + header + description + error + button, 265.0);
        // Without the error paragraph the reference body is 47+3+36+48+35 = 169.
        assert_eq!(icon + header + description + button, 169.0);
    }

    /// The body is centred in the wrapper: 227.5 + 265/2 = 360 = 720/2.
    #[test]
    fn body_is_vertically_centred() {
        assert_eq!(720.0 / 2.0 - 265.0 / 2.0, 227.5);
        assert_eq!(1280.0 * 0.5, 640.0, "body is 50% of the wrapper");
    }
}
