use egui::{
    Color32, Context, CornerRadius, Shadow, Stroke, Style, TextStyle, Visuals,
    style::{Selection, WidgetVisuals, Widgets},
};

use crate::{
    Mode, Theme,
    fonts::{self, Font, Weight},
    metrics, typography,
};

/// CSS's default timing function, `ease` = `cubic-bezier(0.25, 0.1, 0.25, 1)`
/// (<https://www.w3.org/TR/css-easing-1/#cubic-bezier-easing-functions>).
///
/// Several transitions in `reference/scratch-gui` use the
/// default timing function: `components/library/library.css:43` (`transition: .2s`),
/// `components/sprite-selector/sprite-selector.css:90` and
/// `components/stage-selector/stage-selector.css:23` (`transition: all 0.25s ease`), and the
/// `drag-drop` addon's `element.animate(..., {duration: 250, easing: "ease"})`
/// (`addons/addons/drag-drop/userscript.js:22-31`). egui only ships polynomial easings
/// (`emath::easing`), so solve the CSS curve directly. `x1 = 0.25, y1 = 0.1, x2 = 0.25, y2 = 1`.
pub fn css_ease(t: f32) -> f32 {
    css_cubic_bezier(t, 0.25, 0.1, 0.25, 1.0)
}

/// CSS `ease-out` = `cubic-bezier(0, 0, 0.58, 1)` (CSS Easing Level 1).
pub fn css_ease_out(t: f32) -> f32 {
    css_cubic_bezier(t, 0.0, 0.0, 0.58, 1.0)
}

fn css_cubic_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    // The curve is pinned at both ends (`ease` is `0 -> 0`, `1 -> 1`). Bisection in f32 cannot
    // reach the exact endpoints (it settles ~6e-7 away), and callers use `css_ease` on a 0..=1
    // animation value, so return the endpoints exactly instead of leaking that error into
    // "fully closed" / "fully open" states.
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let bezier = |p1: f32, p2: f32, u: f32| {
        // B(u) = 3(1-u)^2 u p1 + 3(1-u) u^2 p2 + u^3
        let v = 1.0 - u;
        3.0 * v * v * u * p1 + 3.0 * v * u * u * p2 + u * u * u
    };
    // Invert x(u) = t, then read y(u).
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if bezier(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier(y1, y2, (low + high) / 2.0).clamp(0.0, 1.0)
}

impl Theme {
    /// Resolve the preferences the app uses on startup.
    pub fn detect(ctx: &Context) -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            crate::preferences::Preferences::detect().theme()
        }
        #[cfg(not(target_arch = "wasm32"))]
        crate::preferences::Preferences::from_system(
            ctx.system_theme() == Some(egui::Theme::Dark),
            false,
        )
        .theme()
    }

    /// Install fonts and editor defaults before the first egui frame.
    pub fn install(&self, ctx: &Context) {
        fonts::install(ctx);
        self.apply(ctx);
    }

    /// Apply a palette after changing theme preferences.
    pub fn apply(&self, ctx: &Context) {
        let mut style = Style::default();
        style.text_styles.insert(
            TextStyle::Small,
            // scratch-gui components/forms/input.css:9 (0.625rem = 10px)
            Font::Gui.egui_id(10.0, Weight::Regular),
        );
        style.text_styles.insert(
            TextStyle::Body,
            // scratch-gui css/units.css:25 ($menu-bar-standard-font-size: 0.75rem = 12px)
            Font::Gui.egui_id(metrics::MENU_BAR_STANDARD_FONT_SIZE, Weight::Regular),
        );
        style.text_styles.insert(
            TextStyle::Button,
            // scratch-gui css/units.css:25 ($menu-bar-standard-font-size: 0.75rem = 12px)
            Font::Gui.egui_id(metrics::MENU_BAR_STANDARD_FONT_SIZE, Weight::Bold),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            // scratch-gui css/typography.css:6-7 (h2: 1.5rem = 24px, bold)
            Font::Gui.egui_id(typography::H2_FONT_SIZE, Weight::Bold),
        );

        let dark = self.color_scheme == Mode::Dark;
        let mut visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        let widget = |fill| WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: fill,
            bg_stroke: Stroke::NONE,
            fg_stroke: Stroke::new(1.0, self.text_primary),
            corner_radius: CornerRadius::ZERO,
            expansion: 0.0,
        };
        visuals.widgets = Widgets {
            noninteractive: widget(Color32::TRANSPARENT),
            inactive: widget(Color32::TRANSPARENT),
            hovered: widget(self.looks_light_transparent),
            active: widget(self.looks_transparent),
            open: widget(self.looks_light_transparent),
        };
        visuals.selection = Selection {
            // Browser `::selection`, not the accent: egui paints both the text-edit highlight
            // and `selectable_label` fills from here. The accent reds stay on focus rings.
            bg_fill: self.text_selection_background,
            // macOS Chromium keeps selected glyphs at their originating `color`
            // (`layout_theme_mac.h` `SupportsSelectionForegroundColors()` returns false), so the
            // default matches the field text. `TextInput` overrides this with the caller's colour.
            stroke: Stroke::new(1.0, self.text_primary),
        };
        visuals.hyperlink_color = self.link_color;
        visuals.faint_bg_color = self.ui_secondary;
        visuals.extreme_bg_color = self.input_background;
        visuals.text_edit_bg_color = Some(self.input_background);
        visuals.code_bg_color = self.assets_background;
        visuals.warn_fg_color = self.error_primary;
        visuals.error_fg_color = self.red_primary;
        visuals.window_corner_radius = CornerRadius::ZERO;
        visuals.window_shadow = Shadow::NONE;
        visuals.window_fill = self.popover_background; // scratch-gui lib/themes/global-styles.css:17
        visuals.window_stroke = Stroke::new(1.0, self.ui_black_transparent); // scratch-gui lib/themes/global-styles.css:18 (1px solid $ui-black-transparent)
        visuals.window_highlight_topmost = false;
        visuals.menu_corner_radius = CornerRadius::same(metrics::FORM_RADIUS as u8); // scratch-gui css/units.css:19 ($form-radius: 4px)
        visuals.panel_fill = self.ui_primary; // scratch-gui components/gui/gui.css:13 ($ui-primary)
        // Native browser-tooltip-style popup shadow for egui tooltips (tested in style::tests).
        visuals.popup_shadow = Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 0,
            color: self.shadow, // scratch-gui lib/themes/gui/light.js:68
        };
        visuals.resize_corner_size = 0.0;
        visuals.text_cursor.stroke = Stroke::new(1.0, self.text_primary);
        visuals.ime_composition.active_underline_stroke = Stroke::new(2.0, self.text_primary);
        visuals.ime_composition.inactive_underline_stroke = Stroke::new(1.0, self.text_primary);
        visuals.button_frame = false;
        visuals.collapsing_header_frame = false;
        visuals.indent_has_left_vline = false;

        // scratch-gui css/units.css:4,19 ($space: 8px, $form-radius: 4px)
        style.spacing.menu_margin =
            egui::Margin::symmetric(metrics::SPACE as i8, metrics::FORM_RADIUS as i8);
        style.interaction.tooltip_delay = 0.4; // Standard browser title tooltip hover delay (400ms)
        // TurboWarp has no default transition: menus, context menus, popups, modals, tooltips and
        // tab switches appear on the frame they are opened, and hover/selected fills change
        // instantly. Every `transition`/`animation` in scratch-gui is declared explicitly per
        // component (see `reference/scratch-gui/src/components/**/*.css`), so egui's implicit
        // 0.2 s fallback (`egui-0.37 src/style.rs:1550`) is always an extra animation. Code that
        // mirrors one of those explicit declarations uses its own duration
        // (`animate_*_with_time`), which is unaffected by this value.
        style.animation_time = 0.0;
        // `ui.scroll_to_rect` / `scroll_to_cursor` (e.g. the find bar, the language menu) animate
        // the scroll position by default (`egui-0.37 src/style.rs:941-956`: 0.1-0.3 s). The
        // reference jumps instantly: `addons/find-bar/userscript.js:466` calls
        // `scrollIntoView({block: 'nearest'})` without `behavior`, and
        // `components/menu-bar/language-menu.jsx:58` assigns `scrollTop` directly.
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.visuals = visuals;
        let egui_mode = if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        ctx.set_style_of(egui_mode, style);
        ctx.set_theme(egui_mode);
        #[cfg(target_arch = "wasm32")]
        crate::preferences::apply_document(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Accent, blocks::BlockTheme};

    #[test]
    fn apply_configures_tooltip_and_popup_frame_styling() {
        let ctx = Context::default();
        for mode in [Mode::Light, Mode::Dark] {
            let theme = Theme::new(mode, Accent::Red, BlockTheme::Three);
            theme.apply(&ctx);
            let style = ctx.global_style();
            assert_eq!(style.visuals.window_fill, theme.popover_background);
            assert_eq!(
                style.visuals.window_stroke,
                Stroke::new(1.0, theme.ui_black_transparent)
            );
            assert_eq!(style.visuals.menu_corner_radius, CornerRadius::same(4));
            assert_eq!(
                style.visuals.popup_shadow,
                Shadow {
                    offset: [0, 2],
                    blur: 6,
                    spread: 0,
                    color: theme.shadow,
                }
            );
            assert_eq!(style.spacing.menu_margin, egui::Margin::symmetric(8, 4));
            assert_eq!(style.interaction.tooltip_delay, 0.4);
            assert_eq!(style.animation_time, 0.0);
            assert_eq!(style.scroll_animation, egui::style::ScrollAnimation::none());
        }
    }

    #[test]
    fn selection_uses_the_browser_highlight_not_the_accent() {
        // egui paints text-edit highlights and `selectable_label` fills from `visuals.selection`.
        // TurboWarp's inputs show Chromium's UA `::selection`, never the accent (the reds stay on
        // focus rings, `components/forms/input.css:41`).
        for mode in [Mode::Light, Mode::Dark] {
            for accent in [Accent::Red, Accent::Blue, Accent::Purple, Accent::Rainbow] {
                let theme = Theme::new(mode, accent, BlockTheme::Three);
                let ctx = Context::default();
                theme.apply(&ctx);
                let style = ctx.global_style();
                assert_eq!(
                    style.visuals.selection.bg_fill,
                    theme.text_selection_background
                );
                assert_ne!(style.visuals.selection.bg_fill, theme.looks_transparent);
            }
        }
    }

    #[test]
    fn css_ease_matches_the_css_cubic_bezier() {
        // `ease` = cubic-bezier(0.25, 0.1, 0.25, 1), the default timing function used by every
        // transition RustWarp keeps (scratch-gui components/library/library.css:43 etc.).
        assert_eq!(css_ease(0.0), 0.0);
        assert_eq!(css_ease(1.0), 1.0);
        // Reference values computed from the curve; `ease` is steeper than linear at the start.
        assert!((css_ease(0.25) - 0.4085).abs() < 0.002);
        assert!((css_ease(0.5) - 0.8024).abs() < 0.002);
        assert!((css_ease(0.75) - 0.9602).abs() < 0.002);
        // Monotonic and clamped outside [0, 1].
        let mut previous = 0.0;
        for step in 0..=100 {
            let value = css_ease(step as f32 / 100.0);
            assert!(value >= previous - 1e-4, "not monotonic at {step}");
            previous = value;
        }
        assert_eq!(css_ease(-1.0), 0.0);
        assert_eq!(css_ease(2.0), 1.0);
    }
}
