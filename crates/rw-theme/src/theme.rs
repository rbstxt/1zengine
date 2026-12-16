// GUI palettes from TurboWarp scratch-gui, src/lib/themes/{gui,accent}/.

use egui::{Color32, Mesh, Painter, Rect, pos2};

use crate::blocks::BlockTheme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Accent {
    #[default]
    Red,
    Purple,
    Blue,
    Rainbow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Light,
    Dark,
}

/// A horizontal CSS gradient with normalized stop positions.
#[derive(Clone, Copy, Debug)]
pub struct LinearGradient {
    pub css: &'static str,
    pub stops: &'static [(f32, Color32)],
}

impl LinearGradient {
    pub fn paint(self, painter: &Painter, rect: Rect) {
        let mut mesh = Mesh::default();
        for &(stop, color) in self.stops {
            let x = egui::lerp(rect.x_range(), stop);
            mesh.colored_vertex(pos2(x, rect.top()), color);
            mesh.colored_vertex(pos2(x, rect.bottom()), color);
            let count = mesh.vertices.len() as u32;
            if count >= 4 {
                mesh.add_triangle(count - 4, count - 3, count - 2);
                mesh.add_triangle(count - 2, count - 3, count - 1);
            }
        }
        painter.add(mesh);
    }
}

// scratch-gui lib/themes/accent/rainbow.js:19 (11-stop 90deg linear-gradient, alpha 0.75 = 0xBF)
#[rustfmt::skip]
const RAINBOW_MENU_BAR: LinearGradient = LinearGradient {
    css: "linear-gradient(90deg, rgba(255, 0, 0, 0.75) 0%, rgba(255, 154, 0, 0.75) 10%, rgba(208, 222, 33, 0.75) 20%, rgba(79, 220, 74, 0.75) 30%, rgba(63, 218, 216, 0.75) 40%, rgba(47, 201, 226, 0.75) 50%, rgba(28, 127, 238, 0.75) 60%, rgba(95, 21, 242, 0.75) 70%, rgba(186, 12, 248, 0.75) 80%, rgba(251, 7, 217, 0.75) 90%, rgba(255, 0, 0, 0.75) 100%)",
    stops: &[
        (0.0, hexa(0xFF0000BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.1, hexa(0xFF9A00BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.2, hexa(0xD0DE21BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.3, hexa(0x4FDC4ABF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.4, hexa(0x3FDAD8BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.5, hexa(0x2FC9E2BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.6, hexa(0x1C7FEEBF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.7, hexa(0x5F15F2BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.8, hexa(0xBA0CF8BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (0.9, hexa(0xFB07D9BF)), // scratch-gui lib/themes/accent/rainbow.js:19
        (1.0, hexa(0xFF0000BF)), // scratch-gui lib/themes/accent/rainbow.js:19
    ],
};

/// Scratch Addons' editor-dark-mode CSS aliases from `global-styles.css`.
#[derive(Clone, Copy, Debug)]
pub struct EditorDarkModeColors {
    pub primary: Color32,
    pub primary_transparent35: Color32,
    pub primary_variant: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub category_menu_text: Color32,
    pub accent_text: Color32,
    pub page: Color32,
    pub highlight_text: Color32,
}

/// Resolved GUI palette. Use `Theme::default()` for the upstream `*-default` values.
#[derive(Clone, Debug)]
pub struct Theme {
    pub mode: Mode,
    pub accent: Accent,
    pub blocks: BlockTheme,
    pub editor_dark_mode: EditorDarkModeColors,
    pub color_scheme: Mode,
    pub ui_primary: Color32,
    pub ui_secondary: Color32,
    pub ui_tertiary: Color32,
    pub ui_modal_overlay: Color32,
    pub ui_modal_background: Color32,
    pub ui_modal_foreground: Color32,
    pub ui_modal_header_background: Color32,
    pub ui_modal_header_foreground: Color32,
    pub ui_white: Color32,
    pub ui_white_dim: Color32,
    pub ui_white_transparent: Color32,
    pub ui_transparent: Color32,
    pub ui_black_transparent: Color32,
    pub text_primary: Color32,
    pub text_primary_transparent: Color32,
    /// Browser text-selection highlight (`::selection` background). Chromium, not scratch-gui:
    /// no stylesheet in `reference/` sets `::selection`.
    pub text_selection_background: Color32,
    pub motion_primary: Color32,
    pub motion_primary_transparent: Color32,
    pub motion_tertiary: Color32,
    pub looks_secondary: Color32,
    pub looks_transparent: Color32,
    pub looks_light_transparent: Color32,
    pub looks_secondary_dark: Color32,
    pub red_primary: Color32,
    pub red_tertiary: Color32,
    pub sound_primary: Color32,
    pub sound_tertiary: Color32,
    pub control_primary: Color32,
    pub data_primary: Color32,
    pub pen_primary: Color32,
    pub pen_transparent: Color32,
    pub pen_tertiary: Color32,
    pub error_primary: Color32,
    pub error_light: Color32,
    pub error_transparent: Color32,
    pub extensions_primary: Color32,
    pub extensions_tertiary: Color32,
    pub extensions_transparent: Color32,
    pub extensions_light: Color32,
    pub drop_highlight: Color32,
    pub menu_bar_background: Color32,
    pub menu_bar_background_image: Option<LinearGradient>,
    pub menu_bar_foreground: Color32,
    pub assets_background: Color32,
    pub input_background: Color32,
    pub popover_background: Color32,
    pub shadow: Color32,
    pub badge_background: Color32,
    pub badge_border: Color32,
    pub fullscreen_background: Color32,
    pub fullscreen_accent: Color32,
    pub page_background: Color32,
    pub page_foreground: Color32,
    pub project_title_inactive: Color32,
    pub project_title_hover: Color32,
    pub link_color: Color32,
    pub filter_icon_black: &'static str,
    pub filter_icon_gray: &'static str,
    pub filter_icon_white: &'static str,
    pub paint_ui_pane_border: Color32,
    pub paint_text_primary: Color32,
    pub paint_form_border: Color32,
    pub paint_looks_secondary: Color32,
    pub paint_looks_transparent: Color32,
    pub paint_input_background: Color32,
    pub paint_popover_background: Color32,
    pub paint_filter_icon_gray: &'static str,
}

impl Theme {
    pub fn new(mode: Mode, accent: Accent, blocks: BlockTheme) -> Self {
        let color_scheme = mode; // scratch-gui lib/themes/gui/light.js:2, gui/dark.js:2
        let ui_primary = match mode {
            Mode::Dark => hex(0x111111),             // scratch-gui lib/themes/gui/dark.js:4
            _ => hsl(215.0, 100, 95, 1.0),           // scratch-gui lib/themes/gui/light.js:4
        };
        let ui_secondary = match mode {
            Mode::Dark => hex(0x1E1E1E),             // scratch-gui lib/themes/gui/dark.js:5
            _ => hsl(215.0, 75, 95, 1.0),            // scratch-gui lib/themes/gui/light.js:5
        };
        let ui_tertiary = match mode {
            Mode::Dark => hex(0x2E2E2E),             // scratch-gui lib/themes/gui/dark.js:6
            _ => hsl(215.0, 50, 90, 1.0),            // scratch-gui lib/themes/gui/light.js:6
        };
        let ui_modal_background = match mode {
            Mode::Dark => hex(0x111111),             // scratch-gui lib/themes/gui/dark.js:9
            _ => hsl(0.0, 100, 100, 1.0),            // scratch-gui lib/themes/gui/light.js:9
        };
        let ui_modal_foreground = match mode {
            Mode::Dark => hex(0xEEEEEE),             // scratch-gui lib/themes/gui/dark.js:10
            _ => hsl(225.0, 15, 40, 1.0),            // scratch-gui lib/themes/gui/light.js:10
        };
        let ui_modal_header_foreground = match mode {
            Mode::Dark => hex(0xFFFFFF),             // scratch-gui lib/themes/gui/dark.js:12
            _ => hsl(0.0, 100, 100, 1.0),            // scratch-gui lib/themes/gui/light.js:12
        };
        let ui_white = match mode {
            Mode::Dark => hex(0x111111),             // scratch-gui lib/themes/gui/dark.js:14
            _ => hsl(0.0, 100, 100, 1.0),            // scratch-gui lib/themes/gui/light.js:14
        };
        let ui_white_dim = hsl(0.0, 100, 100, 0.75);         // scratch-gui lib/themes/gui/light.js:15
        let ui_white_transparent = hsl(0.0, 100, 100, 0.25); // scratch-gui lib/themes/gui/light.js:16
        let ui_transparent = hsl(0.0, 100, 100, 0.0);        // scratch-gui lib/themes/gui/light.js:17
        let ui_black_transparent = match mode {
            Mode::Dark => hexa(0xFFFFFF26),          // scratch-gui lib/themes/gui/dark.js:16
            _ => hsl(0.0, 0, 0, 0.15),               // scratch-gui lib/themes/gui/light.js:19
        };
        let text_primary = match mode {
            Mode::Dark => hex(0xEEEEEE),             // scratch-gui lib/themes/gui/dark.js:18
            _ => hsl(225.0, 15, 40, 1.0),            // scratch-gui lib/themes/gui/light.js:21
        };
        let text_primary_transparent = match mode {
            // Use the dark palette's text color with the same .75 alpha used by the web UI.
            Mode::Dark => hexa(0xEEEEEEBF), // scratch-gui lib/themes/gui/dark.js:18, light.js:22
            _ => hsl(225.0, 15, 40, 0.75), // scratch-gui lib/themes/gui/light.js:22
        };
        // Chromium's UA `::selection` (no scratch-gui stylesheet sets it; the editor only
        // inherits the browser default). Blink `LayoutTheme::ActiveSelectionBackgroundColor`
        // takes the platform highlight and `BlendWithWhite`s it
        // (third_party/blink/renderer/core/layout/layout_theme.cc); on macOS the highlight is
        // #B3D7FF (`ui/color/mac/css_system_color_mixer_mac.mm`) or, for `color-scheme: dark`,
        // #3F638B at 204/255 (`layout_theme.cc` IS_MAC branch). `BlendWithWhite` keeps the
        // opaque cue and lowers alpha from 60% in 17/255 steps until the channels stay positive:
        // #B3D7FF becomes rgba(128, 188, 255, 0.6). The selected glyphs keep the field's own
        // `color` on macOS (`layout_theme_mac.h` `SupportsSelectionForegroundColors()` is false,
        // so `DefaultForegroundColor` returns nullopt and the originating colour is used).
        let text_selection_background = match mode {
            Mode::Dark => hexa(0x3F638BCC), // `color-scheme: dark` (gui/dark.js:2)
            _ => hexa(0x80BCFF99),          // `color-scheme: light` (gui/light.js:2)
        };
        let motion_primary = match accent {
            Accent::Red | Accent::Rainbow => hex(0xFF4C4C), // scratch-gui lib/themes/accent/red.js:2, rainbow.js:2
            Accent::Purple => hsl(260.0, 60, 60, 1.0),      // scratch-gui lib/themes/accent/purple.js:2
            _ => hsl(215.0, 100, 65, 1.0),                  // scratch-gui lib/themes/gui/light.js:24
        };
        let motion_primary_transparent = match accent {
            Accent::Red | Accent::Rainbow => hexa(0xFF4C4CE6), // scratch-gui lib/themes/accent/red.js:3, rainbow.js:3
            Accent::Purple => hsl(260.0, 60, 60, 0.9),         // scratch-gui lib/themes/accent/purple.js:3
            _ => hsl(215.0, 100, 65, 0.9),                     // scratch-gui lib/themes/gui/light.js:25
        };
        let motion_tertiary = match accent {
            Accent::Red | Accent::Rainbow => hex(0xCC3333), // scratch-gui lib/themes/accent/red.js:4, rainbow.js:4
            Accent::Purple => hsl(260.0, 42, 51, 1.0),      // scratch-gui lib/themes/accent/purple.js:4
            _ => hsl(215.0, 60, 50, 1.0),                   // scratch-gui lib/themes/gui/light.js:26
        };
        let looks_secondary = match accent {
            Accent::Red | Accent::Rainbow => hex(0xFF4C4C), // scratch-gui lib/themes/accent/red.js:6, rainbow.js:6
            Accent::Blue => hsl(215.0, 100, 65, 1.0),       // scratch-gui lib/themes/accent/blue.js:2
            _ => hsl(260.0, 60, 60, 1.0),                   // scratch-gui lib/themes/gui/light.js:28, accent/purple.js:6
        };
        let looks_transparent = match accent {
            Accent::Red | Accent::Rainbow => hexa(0xFF4D4D59), // scratch-gui lib/themes/accent/red.js:7, rainbow.js:7
            Accent::Blue => hsl(215.0, 100, 65, 0.35),         // scratch-gui lib/themes/accent/blue.js:3
            _ => hsl(260.0, 60, 60, 0.35),                     // scratch-gui lib/themes/gui/light.js:29, accent/purple.js:7
        };
        let looks_light_transparent = match accent {
            Accent::Red | Accent::Rainbow => hexa(0xFF4D4D26), // scratch-gui lib/themes/accent/red.js:8, rainbow.js:8
            Accent::Blue => hsl(215.0, 100, 65, 0.15),         // scratch-gui lib/themes/accent/blue.js:4
            _ => hsl(260.0, 60, 60, 0.15),                     // scratch-gui lib/themes/gui/light.js:30, accent/purple.js:8
        };
        let looks_secondary_dark = match accent {
            Accent::Red | Accent::Rainbow => hsl(0.0, 42, 51, 1.0), // scratch-gui lib/themes/accent/red.js:9, rainbow.js:9
            Accent::Blue => hsl(215.0, 60, 50, 1.0),                // scratch-gui lib/themes/accent/blue.js:5
            _ => hsl(260.0, 42, 51, 1.0),                           // scratch-gui lib/themes/gui/light.js:31, accent/purple.js:9
        };
        let red_primary = hsl(20.0, 100, 55, 1.0);       // scratch-gui lib/themes/gui/light.js:33
        let red_tertiary = hsl(20.0, 100, 45, 1.0);      // scratch-gui lib/themes/gui/light.js:34
        let sound_primary = hsl(300.0, 53, 60, 1.0);     // scratch-gui lib/themes/gui/light.js:36
        let sound_tertiary = hsl(300.0, 48, 50, 1.0);    // scratch-gui lib/themes/gui/light.js:37
        let control_primary = hsl(38.0, 100, 55, 1.0);   // scratch-gui lib/themes/gui/light.js:39
        let data_primary = hsl(30.0, 100, 55, 1.0);      // scratch-gui lib/themes/gui/light.js:41
        let pen_primary = hsl(163.0, 85, 40, 1.0);       // scratch-gui lib/themes/gui/light.js:43
        let pen_transparent = hsl(163.0, 85, 40, 0.25);  // scratch-gui lib/themes/gui/light.js:44
        let pen_tertiary = hsl(163.0, 86, 30, 1.0);      // scratch-gui lib/themes/gui/light.js:45
        let error_primary = hsl(30.0, 100, 55, 1.0);     // scratch-gui lib/themes/gui/light.js:47
        let error_light = hsl(30.0, 100, 70, 1.0);       // scratch-gui lib/themes/gui/light.js:48
        let error_transparent = hsl(30.0, 100, 55, 0.25); // scratch-gui lib/themes/gui/light.js:49
        let extensions_primary = match accent {
            Accent::Red | Accent::Rainbow => hsl(10.0, 85, 65, 1.0), // scratch-gui lib/themes/accent/red.js:11, rainbow.js:11
            _ => hsl(163.0, 85, 40, 1.0),                            // scratch-gui lib/themes/gui/light.js:51
        };
        let extensions_tertiary = match accent {
            Accent::Red | Accent::Rainbow => hsl(10.0, 85, 40, 1.0), // scratch-gui lib/themes/accent/red.js:12, rainbow.js:12
            _ => hsl(163.0, 85, 30, 1.0),                            // scratch-gui lib/themes/gui/light.js:52
        };
        let extensions_transparent = match accent {
            Accent::Red | Accent::Rainbow => hsl(10.0, 85, 65, 0.35), // scratch-gui lib/themes/accent/red.js:13, rainbow.js:13
            _ => hsl(163.0, 85, 40, 0.35),                            // scratch-gui lib/themes/gui/light.js:53
        };
        let extensions_light = match accent {
            Accent::Red | Accent::Rainbow => hsl(10.0, 57, 85, 1.0), // scratch-gui lib/themes/accent/red.js:14, rainbow.js:14
            _ => hsl(163.0, 57, 85, 1.0),                            // scratch-gui lib/themes/gui/light.js:54
        };
        let drop_highlight = match accent {
            Accent::Red | Accent::Rainbow => hex(0xFF8C8C), // scratch-gui lib/themes/accent/red.js:16, rainbow.js:16
            _ => hsl(215.0, 100, 77, 1.0),                  // scratch-gui lib/themes/gui/light.js:56
        };
        let menu_bar_background_image = if accent == Accent::Rainbow {
            Some(RAINBOW_MENU_BAR) // scratch-gui lib/themes/accent/rainbow.js:19
        } else {
            None // scratch-gui lib/themes/gui/light.js:59
        };
        let menu_bar_foreground = hex(0xFFFFFF); // scratch-gui lib/themes/gui/light.js:60
        let assets_background = match mode {
            Mode::Dark => hex(0x111111), // scratch-gui lib/themes/gui/dark.js:22
            _ => hex(0xFFFFFF),          // scratch-gui lib/themes/gui/light.js:62
        };
        let input_background = match mode {
            Mode::Dark => hex(0x1E1E1E), // scratch-gui lib/themes/gui/dark.js:24
            _ => hex(0xFFFFFF),          // scratch-gui lib/themes/gui/light.js:64
        };
        let popover_background = match mode {
            Mode::Dark => hex(0x1E1E1E), // scratch-gui lib/themes/gui/dark.js:26
            _ => hex(0xFFFFFF),          // scratch-gui lib/themes/gui/light.js:66
        };
        let shadow = hsl(0.0, 0, 0, 0.15); // scratch-gui lib/themes/gui/light.js:68
        let badge_background = match mode {
            Mode::Dark => hex(0x16202C), // scratch-gui lib/themes/gui/dark.js:28
            _ => hex(0xDBEBFF),          // scratch-gui lib/themes/gui/light.js:70
        };
        let badge_border = match mode {
            Mode::Dark => hex(0x203652), // scratch-gui lib/themes/gui/dark.js:29
            _ => hex(0xB9D6FF),          // scratch-gui lib/themes/gui/light.js:71
        };
        let fullscreen_background = match mode {
            Mode::Dark => hex(0x111111), // scratch-gui lib/themes/gui/dark.js:31
            _ => hex(0xFFFFFF),          // scratch-gui lib/themes/gui/light.js:73
        };
        let fullscreen_accent = match mode {
            Mode::Dark => hex(0x111111), // scratch-gui lib/themes/gui/dark.js:32
            _ => hex(0xE8EDF1),          // scratch-gui lib/themes/gui/light.js:74
        };
        let page_background = match mode {
            Mode::Dark => hex(0x111111), // scratch-gui lib/themes/gui/dark.js:34
            _ => hex(0xFFFFFF),          // scratch-gui lib/themes/gui/light.js:76
        };
        let page_foreground = match mode {
            Mode::Dark => hex(0xEEEEEE), // scratch-gui lib/themes/gui/dark.js:35
            _ => hex(0x000000),          // scratch-gui lib/themes/gui/light.js:77
        };
        let project_title_hover = match mode {
            Mode::Dark => hexa(0xFFFFFF3F), // scratch-gui lib/themes/gui/dark.js:38
            _ => hexa(0xFFFFFF7F),          // scratch-gui lib/themes/gui/light.js:80
        };
        let link_color = match mode {
            Mode::Dark => hex(0x44AAFF), // scratch-gui lib/themes/gui/dark.js:40
            _ => hex(0x2255DD),          // scratch-gui lib/themes/gui/light.js:82
        };
        let filter_icon_black = match mode {
            Mode::Dark => "invert(100%)", // scratch-gui lib/themes/gui/dark.js:42
            _ => "none",                  // scratch-gui lib/themes/gui/light.js:84
        };
        let filter_icon_gray = match mode {
            Mode::Dark => "grayscale(100%) brightness(1.7)", // scratch-gui lib/themes/gui/dark.js:43
            _ => "grayscale(100%)",                          // scratch-gui lib/themes/gui/light.js:85
        };
        let filter_icon_white = match mode {
            Mode::Dark => "brightness(0) invert(100%)", // scratch-gui lib/themes/gui/dark.js:44
            _ => "none",                                // scratch-gui lib/themes/gui/light.js:86
        };
        let paint_filter_icon_gray = match mode {
            Mode::Dark => "brightness(1.7)", // scratch-gui lib/themes/gui/dark.js:46
            _ => "none",                     // scratch-gui lib/themes/gui/light.js:95
        };
        let ui_modal_overlay = match mode {
            Mode::Dark => hexa(0x333333AA), // scratch-gui lib/themes/gui/dark.js:8
            _ => motion_primary_transparent, // scratch-gui lib/themes/gui/light.js:8
        };
        let ui_modal_header_background = match mode {
            Mode::Dark => hex(0x333333), // scratch-gui lib/themes/gui/dark.js:11
            _ => looks_secondary,        // scratch-gui lib/themes/gui/light.js:11
        };
        let menu_bar_background = match mode {
            Mode::Dark => hex(0x333333), // scratch-gui lib/themes/gui/dark.js:20
            _ => looks_secondary,        // scratch-gui lib/themes/gui/light.js:58
        };
        let project_title_inactive = match mode {
            Mode::Dark => ui_secondary, // scratch-gui lib/themes/gui/dark.js:37
            _ => ui_white_transparent,  // scratch-gui lib/themes/gui/light.js:79
        };
        let paint_ui_pane_border = ui_black_transparent;     // scratch-gui lib/themes/gui/light.js:88
        let paint_text_primary = text_primary;               // scratch-gui lib/themes/gui/light.js:89
        let paint_form_border = ui_black_transparent;        // scratch-gui lib/themes/gui/light.js:90
        let paint_looks_secondary = looks_secondary;         // scratch-gui lib/themes/gui/light.js:91
        let paint_looks_transparent = looks_transparent;     // scratch-gui lib/themes/gui/light.js:92
        let paint_input_background = input_background;       // scratch-gui lib/themes/gui/light.js:93
        let paint_popover_background = popover_background;   // scratch-gui lib/themes/gui/light.js:94

        Self {
            mode,
            accent,
            blocks,
            editor_dark_mode: EditorDarkModeColors {
                primary: looks_secondary,             // scratch-gui lib/themes/global-styles.css:28
                primary_transparent35: looks_transparent, // scratch-gui lib/themes/global-styles.css:29
                primary_variant: looks_secondary_dark, // scratch-gui lib/themes/global-styles.css:30
                border: ui_black_transparent,         // scratch-gui lib/themes/global-styles.css:31
                accent: ui_modal_background,          // scratch-gui lib/themes/global-styles.css:32
                category_menu_text: text_primary,     // scratch-gui lib/themes/global-styles.css:33
                accent_text: text_primary,            // scratch-gui lib/themes/global-styles.css:34
                page: ui_primary,                     // scratch-gui lib/themes/global-styles.css:35
                highlight_text: looks_secondary,      // scratch-gui lib/themes/global-styles.css:36
            },
            color_scheme,
            ui_primary,
            ui_secondary,
            ui_tertiary,
            ui_modal_overlay,
            ui_modal_background,
            ui_modal_foreground,
            ui_modal_header_background,
            ui_modal_header_foreground,
            ui_white,
            ui_white_dim,
            ui_white_transparent,
            ui_transparent,
            ui_black_transparent,
            text_primary,
            text_primary_transparent,
            text_selection_background,
            motion_primary,
            motion_primary_transparent,
            motion_tertiary,
            looks_secondary,
            looks_transparent,
            looks_light_transparent,
            looks_secondary_dark,
            red_primary,
            red_tertiary,
            sound_primary,
            sound_tertiary,
            control_primary,
            data_primary,
            pen_primary,
            pen_transparent,
            pen_tertiary,
            error_primary,
            error_light,
            error_transparent,
            extensions_primary,
            extensions_tertiary,
            extensions_transparent,
            extensions_light,
            drop_highlight,
            menu_bar_background,
            menu_bar_background_image,
            menu_bar_foreground,
            assets_background,
            input_background,
            popover_background,
            shadow,
            badge_background,
            badge_border,
            fullscreen_background,
            fullscreen_accent,
            page_background,
            page_foreground,
            project_title_inactive,
            project_title_hover,
            link_color,
            filter_icon_black,
            filter_icon_gray,
            filter_icon_white,
            paint_ui_pane_border,
            paint_text_primary,
            paint_form_border,
            paint_looks_secondary,
            paint_looks_transparent,
            paint_input_background,
            paint_popover_background,
            paint_filter_icon_gray,
        }
    }

    pub fn turbowarp_default() -> Self {
        Self::new(Mode::Light, Accent::Red, BlockTheme::Three)
    }

    /// Paint the CSS background color followed by the optional rainbow image.
    pub fn paint_menu_bar(&self, painter: &Painter, rect: Rect) {
        painter.rect_filled(rect, 0, self.menu_bar_background);
        if let Some(gradient) = self.menu_bar_background_image {
            gradient.paint(painter, rect);
        }
    }

    /// Apply CSS `grayscale(100%)` using Rec.709 luminance coefficients.
    pub fn css_grayscale(color: Color32) -> Color32 {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let l = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        let v = l.round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(v, v, v, a)
    }

    /// Apply `$filter-icon-gray` (`grayscale(100%)` in Light, `grayscale(100%) brightness(1.7)` in Dark).
    pub fn apply_filter_icon_gray(&self, color: Color32) -> Color32 {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let mut l = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        if self.mode == Mode::Dark {
            l = (l * 1.7).min(255.0);
        }
        let v = l.round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(v, v, v, a)
    }

    /// Apply `$paint-filter-icon-gray` (`none` in Light, `brightness(1.7)` in Dark).
    pub fn apply_paint_filter_icon_gray(&self, color: Color32) -> Color32 {
        if self.mode != Mode::Dark {
            return color;
        }
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let brighten = |c: u8| (f32::from(c) * 1.7).min(255.0).round() as u8;
        Color32::from_rgba_unmultiplied(brighten(r), brighten(g), brighten(b), a)
    }

    /// Apply `$filter-icon-black` (`none` in Light, `invert(100%)` in Dark).
    pub fn apply_filter_icon_black(&self, color: Color32) -> Color32 {
        if self.mode != Mode::Dark {
            return color;
        }
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(255 - r, 255 - g, 255 - b, a)
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::turbowarp_default()
    }
}

pub(crate) const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(crate) const fn hexa(rgba: u32) -> Color32 {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color32::from_rgba_unmultiplied_const(r, g, b, a)
}

fn hsl(hue: f32, saturation: u8, lightness: u8, alpha: f64) -> Color32 {
    // CSS Color 4 HSL to sRGB conversion matching Blink (third_party/blink/renderer/
    // platform/graphics/color.cc `Color::FromHSLA`), which keeps every intermediate in
    // `float` and scales to 8 bits with `static_cast<int>(value * 255.0f + 0.5f)`.
    //
    // The scale-to-8-bit multiply must stay in f32: several TurboWarp tokens land exactly
    // on a `.5` boundary, where an f64 multiply flips the rounded channel (CSSOM reports
    // `rgb(230, 240, 255)` for `--ui-primary` and the reference capture paints that byte;
    // an f64 `229.5 * 255.0` rounds down to `229`). The canonical captures pin three of
    // them: `ui-primary` (`gui/light.js:4`, painted 230), `red-tertiary` (`gui/light.js:34`,
    // painted 230) and `error-light` (`gui/light.js:48`, painted 179).
    let light = f32::from(lightness) / 100.0;
    let a = f32::from(saturation) / 100.0 * light.min(1.0 - light);
    let channel = |offset: f32| {
        let k = (offset + hue / 30.0) % 12.0;
        let value = (light - a * (-1.0_f32).max((k - 3.0).min(9.0 - k).min(1.0))).clamp(0.0, 1.0);
        (value * 255.0_f32 + 0.5).floor() as u8
    };
    Color32::from_rgba_unmultiplied(
        channel(0.0),
        channel(8.0),
        channel(4.0),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(mode: Mode, accent: Accent) -> Theme {
        Theme::new(mode, accent, BlockTheme::Three)
    }

    /// TurboWarp resolves the GUI palette as `defaultsDeep({}, accent, gui, gui/light)`: an accent
    /// file wins over the GUI file, which wins over `gui/light.js`. Every expected value below is
    /// the sRGB result of that cascade, so a token wired to the wrong file or mode fails here.
    #[test]
    fn gui_palette_accents_match_scratch_gui_themes() {
        let red = theme(Mode::Light, Accent::Red);
        // accent/red.js:2-9,11-16 — the red accent replaces the motion group, the looks group, the
        // extension group and the drop highlight with its own colours.
        assert_eq!(red.motion_primary, hex(0xFF4C4C)); // accent/red.js:2
        assert_eq!(red.motion_primary_transparent, hexa(0xFF4C4CE6)); // accent/red.js:3
        assert_eq!(red.motion_tertiary, hex(0xCC3333)); // accent/red.js:4
        assert_eq!(red.looks_secondary, hex(0xFF4C4C)); // accent/red.js:6
        assert_eq!(red.looks_transparent, hexa(0xFF4D4D59)); // accent/red.js:7
        assert_eq!(red.looks_light_transparent, hexa(0xFF4D4D26)); // accent/red.js:8
        assert_eq!(red.looks_secondary_dark, hex(0xB74E4E)); // accent/red.js:9
        assert_eq!(red.extensions_primary, hex(0xF2735A)); // accent/red.js:11
        assert_eq!(red.extensions_tertiary, hex(0xBD2C0F)); // accent/red.js:12
        assert_eq!(red.extensions_transparent, hexa(0xF2735A59)); // accent/red.js:13
        assert_eq!(red.extensions_light, hex(0xEFCAC3)); // accent/red.js:14
        assert_eq!(red.drop_highlight, hex(0xFF8C8C)); // accent/red.js:16
        // gui/light.js:11,8,58 derive from the accent colours above.
        assert_eq!(red.ui_modal_header_background, hex(0xFF4C4C)); // gui/light.js:11
        assert_eq!(red.ui_modal_overlay, hexa(0xFF4C4CE6)); // gui/light.js:8
        assert_eq!(red.menu_bar_background, hex(0xFF4C4C)); // gui/light.js:58

        // accent/blue.js:2-5 replaces only the looks group; motion, extensions and drop-highlight
        // keep the gui/light.js values.
        let blue = theme(Mode::Light, Accent::Blue);
        assert_eq!(blue.looks_secondary, hex(0x4C97FF)); // accent/blue.js:2
        assert_eq!(blue.looks_transparent, hexa(0x4C97FF59)); // accent/blue.js:3
        assert_eq!(blue.looks_light_transparent, hexa(0x4C97FF26)); // accent/blue.js:4
        assert_eq!(blue.looks_secondary_dark, hex(0x3373CC)); // accent/blue.js:5
        assert_eq!(blue.motion_primary, hex(0x4C97FF)); // gui/light.js:24
        assert_eq!(blue.motion_tertiary, hex(0x3373CC)); // gui/light.js:26
        assert_eq!(blue.extensions_primary, hex(0x0FBD8C)); // gui/light.js:51
        assert_eq!(blue.extensions_tertiary, hex(0x0B8E69)); // gui/light.js:52
        assert_eq!(blue.extensions_transparent, hexa(0x0FBD8C59)); // gui/light.js:53
        assert_eq!(blue.extensions_light, hex(0xC3EFE2)); // gui/light.js:54
        assert_eq!(blue.drop_highlight, hex(0x8ABBFF)); // gui/light.js:56
        assert_eq!(blue.menu_bar_background, hex(0x4C97FF)); // gui/light.js:58

        // accent/purple.js:2-9 moves the motion group too.
        let purple = theme(Mode::Light, Accent::Purple);
        assert_eq!(purple.motion_primary, hex(0x855CD6)); // accent/purple.js:2
        assert_eq!(purple.motion_primary_transparent, hexa(0x855CD6E6)); // accent/purple.js:3
        assert_eq!(purple.motion_tertiary, hex(0x714EB7)); // accent/purple.js:4
        assert_eq!(purple.looks_secondary, hex(0x855CD6)); // accent/purple.js:6
        assert_eq!(purple.looks_transparent, hexa(0x855CD659)); // accent/purple.js:7
        assert_eq!(purple.looks_light_transparent, hexa(0x855CD626)); // accent/purple.js:8
        assert_eq!(purple.looks_secondary_dark, hex(0x714EB7)); // accent/purple.js:9
        assert_eq!(purple.extensions_primary, hex(0x0FBD8C)); // gui/light.js:51
        assert_eq!(purple.drop_highlight, hex(0x8ABBFF)); // gui/light.js:56
        assert_eq!(purple.menu_bar_background, hex(0x855CD6)); // gui/light.js:58

        // accent/rainbow.js:2-16 is accent/red.js plus the menu-bar gradient (line 19).
        let rainbow = theme(Mode::Light, Accent::Rainbow);
        assert_eq!(rainbow.motion_primary, red.motion_primary);
        assert_eq!(rainbow.looks_secondary, red.looks_secondary);
        assert_eq!(rainbow.looks_secondary_dark, red.looks_secondary_dark);
        assert_eq!(rainbow.extensions_primary, red.extensions_primary);
        assert_eq!(rainbow.drop_highlight, red.drop_highlight);
        assert_eq!(rainbow.menu_bar_background, hex(0xFF4C4C)); // gui/light.js:58
        let rainbow_bar = rainbow.menu_bar_background_image.expect("rainbow gradient");
        assert_eq!(rainbow_bar.stops.len(), 11); // accent/rainbow.js:19, one stop per 10%
        assert_eq!(rainbow_bar.stops[0], (0.0, hexa(0xFF0000BF)));
        assert_eq!(rainbow_bar.stops[3], (0.3, hexa(0x4FDC4ABF)));
        assert_eq!(rainbow_bar.stops[5], (0.5, hexa(0x2FC9E2BF)));
        assert_eq!(rainbow_bar.stops[7], (0.7, hexa(0x5F15F2BF)));
        assert_eq!(rainbow_bar.stops[10], (1.0, hexa(0xFF0000BF)));
        assert_eq!(
            rainbow_bar.css,
            "linear-gradient(90deg, rgba(255, 0, 0, 0.75) 0%, rgba(255, 154, 0, 0.75) 10%, \
             rgba(208, 222, 33, 0.75) 20%, rgba(79, 220, 74, 0.75) 30%, rgba(63, 218, 216, 0.75) \
             40%, rgba(47, 201, 226, 0.75) 50%, rgba(28, 127, 238, 0.75) 60%, rgba(95, 21, 242, \
             0.75) 70%, rgba(186, 12, 248, 0.75) 80%, rgba(251, 7, 217, 0.75) 90%, rgba(255, 0, \
             0, 0.75) 100%)" // accent/rainbow.js:19
        );
        // Only the rainbow accent paints an image; every other accent leaves `none`.
        assert!(red.menu_bar_background_image.is_none()); // gui/light.js:59
        assert!(blue.menu_bar_background_image.is_none());
    }

    #[test]
    fn gui_palette_modes_match_scratch_gui_themes() {
        let light = theme(Mode::Light, Accent::Red);
        // gui/light.js:4-6,9-12,14-19,21-22,70-82
        // `hsla(215, 100%, 95%, 1)` rounds its `229.5` red product up to 230 under Blink's
        // `* 255.0f + 0.5f` scaling (the capture and CSSOM both show `rgb(230, 240, 255)`), so the
        // comment's nominal `#E5F0FF` is one red byte darker than what Chromium paints.
        assert_eq!(light.ui_primary, hex(0xE6F0FF)); // gui/light.js:4
        assert_eq!(light.ui_secondary, hex(0xE9F1FC)); // gui/light.js:5
        assert_eq!(light.ui_tertiary, hex(0xD9E3F2)); // gui/light.js:6
        assert_eq!(light.ui_modal_background, hex(0xFFFFFF)); // gui/light.js:9
        assert_eq!(light.ui_modal_foreground, hex(0x575E75)); // gui/light.js:10
        assert_eq!(light.ui_modal_header_foreground, hex(0xFFFFFF)); // gui/light.js:12
        assert_eq!(light.ui_white, hex(0xFFFFFF)); // gui/light.js:14
        assert_eq!(light.ui_white_dim, hexa(0xFFFFFFBF)); // gui/light.js:15
        assert_eq!(light.ui_white_transparent, hexa(0xFFFFFF40)); // gui/light.js:16
        assert_eq!(light.ui_transparent, hexa(0xFFFFFF00)); // gui/light.js:17
        assert_eq!(light.ui_black_transparent, hexa(0x00000026)); // gui/light.js:19
        assert_eq!(light.text_primary, hex(0x575E75)); // gui/light.js:21
        assert_eq!(light.text_primary_transparent, hexa(0x575E75BF)); // gui/light.js:22
        // Chromium UA `::selection`: #B3D7FF blended with white (Blink `BlendWithWhite`, 128,188,255 @ 60%).
        assert_eq!(light.text_selection_background, hexa(0x80BCFF99));
        assert_eq!(light.menu_bar_foreground, hex(0xFFFFFF)); // gui/light.js:60
        assert_eq!(light.assets_background, hex(0xFFFFFF)); // gui/light.js:62
        assert_eq!(light.input_background, hex(0xFFFFFF)); // gui/light.js:64
        assert_eq!(light.popover_background, hex(0xFFFFFF)); // gui/light.js:66
        assert_eq!(light.badge_background, hex(0xDBEBFF)); // gui/light.js:70
        assert_eq!(light.badge_border, hex(0xB9D6FF)); // gui/light.js:71
        assert_eq!(light.fullscreen_background, hex(0xFFFFFF)); // gui/light.js:73
        assert_eq!(light.fullscreen_accent, hex(0xE8EDF1)); // gui/light.js:74
        assert_eq!(light.page_background, hex(0xFFFFFF)); // gui/light.js:76
        assert_eq!(light.page_foreground, hex(0x000000)); // gui/light.js:77
        assert_eq!(light.project_title_inactive, hexa(0xFFFFFF40)); // gui/light.js:79
        assert_eq!(light.project_title_hover, hexa(0xFFFFFF7F)); // gui/light.js:80
        assert_eq!(light.link_color, hex(0x2255DD)); // gui/light.js:82

        let dark = theme(Mode::Dark, Accent::Red);
        // gui/dark.js:4-6,8-12,14,16,18,20,22-40
        assert_eq!(dark.ui_primary, hex(0x111111)); // gui/dark.js:4
        assert_eq!(dark.ui_secondary, hex(0x1E1E1E)); // gui/dark.js:5
        assert_eq!(dark.ui_tertiary, hex(0x2E2E2E)); // gui/dark.js:6
        assert_eq!(dark.ui_modal_overlay, hexa(0x333333AA)); // gui/dark.js:8
        assert_eq!(dark.ui_modal_background, hex(0x111111)); // gui/dark.js:9
        assert_eq!(dark.ui_modal_foreground, hex(0xEEEEEE)); // gui/dark.js:10
        assert_eq!(dark.ui_modal_header_background, hex(0x333333)); // gui/dark.js:11
        assert_eq!(dark.ui_white, hex(0x111111)); // gui/dark.js:14
        // gui/dark.js leaves ui-white-* unset, so they stay the white alpha ramp.
        assert_eq!(dark.ui_white_dim, hexa(0xFFFFFFBF));
        assert_eq!(dark.ui_white_transparent, hexa(0xFFFFFF40));
        assert_eq!(dark.ui_black_transparent, hexa(0xFFFFFF26)); // gui/dark.js:16
        assert_eq!(dark.text_primary, hex(0xEEEEEE)); // gui/dark.js:18
        // Chromium UA `::selection` for `color-scheme: dark`: #3F638B at 204/255.
        assert_eq!(dark.text_selection_background, hexa(0x3F638BCC));
        assert_eq!(dark.menu_bar_background, hex(0x333333)); // gui/dark.js:20
        assert_eq!(dark.menu_bar_foreground, hex(0xFFFFFF)); // gui/light.js:60
        assert_eq!(dark.assets_background, hex(0x111111)); // gui/dark.js:22
        assert_eq!(dark.input_background, hex(0x1E1E1E)); // gui/dark.js:24
        assert_eq!(dark.popover_background, hex(0x1E1E1E)); // gui/dark.js:26
        assert_eq!(dark.badge_background, hex(0x16202C)); // gui/dark.js:28
        assert_eq!(dark.badge_border, hex(0x203652)); // gui/dark.js:29
        assert_eq!(dark.fullscreen_background, hex(0x111111)); // gui/dark.js:31
        assert_eq!(dark.fullscreen_accent, hex(0x111111)); // gui/dark.js:32
        assert_eq!(dark.page_background, hex(0x111111)); // gui/dark.js:34
        assert_eq!(dark.page_foreground, hex(0xEEEEEE)); // gui/dark.js:35
        assert_eq!(dark.project_title_inactive, hex(0x1E1E1E)); // gui/dark.js:37
        assert_eq!(dark.project_title_hover, hexa(0xFFFFFF3F)); // gui/dark.js:38
        assert_eq!(dark.link_color, hex(0x44AAFF)); // gui/dark.js:40
        assert_eq!(dark.filter_icon_black, "invert(100%)"); // gui/dark.js:42
        assert_eq!(dark.filter_icon_gray, "grayscale(100%) brightness(1.7)"); // gui/dark.js:43
        assert_eq!(dark.filter_icon_white, "brightness(0) invert(100%)"); // gui/dark.js:44
        assert_eq!(dark.paint_filter_icon_gray, "brightness(1.7)"); // gui/dark.js:46

        // The accent still wins over gui/dark.js for the template colours.
        let dark_blue = theme(Mode::Dark, Accent::Blue);
        assert_eq!(dark_blue.looks_secondary, hex(0x4C97FF)); // accent/blue.js:2
        assert_eq!(dark_blue.menu_bar_background, hex(0x333333)); // gui/dark.js:20
        let dark_rainbow = theme(Mode::Dark, Accent::Rainbow);
        assert_eq!(dark_rainbow.menu_bar_background, hex(0x333333)); // gui/dark.js:20
        assert!(dark_rainbow.menu_bar_background_image.is_some()); // accent/rainbow.js:19
    }

    #[test]
    fn hsl_matches_chromium_css_color4_rounding() {
        let blue = Theme::new(Mode::Light, Accent::Blue, BlockTheme::Three);
        assert_eq!(blue.looks_secondary, Color32::from_rgb(76, 151, 255));
        assert_eq!(blue.motion_primary, Color32::from_rgb(76, 151, 255));
        // `--ui-primary: hsla(215, 100%, 95%, 1)` (gui/light.js:4). Blink scales the
        // `0.9` red channel to 8 bits with a float `* 255.0f + 0.5f`, which rounds the
        // `229.5` product up to 230; the reference capture and CSSOM both show
        // `rgb(230, 240, 255)`.
        assert_eq!(blue.ui_primary, Color32::from_rgb(230, 240, 255));

        let red = Theme::new(Mode::Light, Accent::Red, BlockTheme::Three);
        assert_eq!(red.ui_primary, Color32::from_rgb(230, 240, 255));
        // `--red-tertiary: hsla(20, 100%, 45%, 1)` (gui/light.js:34) -> 229.5 rounds to 230.
        assert_eq!(red.red_tertiary, Color32::from_rgb(230, 77, 0));
        // `--error-light: hsla(30, 100%, 70%, 1)` (gui/light.js:48) -> 178.5 rounds to 179.
        assert_eq!(red.error_light, Color32::from_rgb(255, 179, 102));

        let purple = Theme::new(Mode::Light, Accent::Purple, BlockTheme::Three);
        assert_eq!(purple.looks_secondary, Color32::from_rgb(0x85, 0x5C, 0xD6));

        // Derived transparent blue tokens must keep #4C97FF RGB channels.
        assert_eq!(
            blue.looks_transparent,
            Color32::from_rgba_unmultiplied(76, 151, 255, (0.35_f64 * 255.0).round() as u8)
        );
        assert_eq!(
            blue.looks_light_transparent,
            Color32::from_rgba_unmultiplied(76, 151, 255, (0.15_f64 * 255.0).round() as u8)
        );
        assert_eq!(
            blue.motion_primary_transparent,
            Color32::from_rgba_unmultiplied(76, 151, 255, (0.90_f64 * 255.0).round() as u8)
        );
    }

    #[test]
    fn css_filter_helpers_match_rec709_and_dark_mode() {
        let light = Theme::new(Mode::Light, Accent::Blue, BlockTheme::Three);
        let dark = Theme::new(Mode::Dark, Accent::Blue, BlockTheme::Three);

        let blue = Color32::from_rgb(0x4C, 0x97, 0xFF);
        let purple = Color32::from_rgb(0x85, 0x5C, 0xD6);
        let red = Color32::from_rgb(0xFF, 0x4C, 0x4C);

        // Pure Rec.709 grayscale
        assert_eq!(Theme::css_grayscale(blue), Color32::from_rgb(143, 143, 143));
        assert_eq!(
            Theme::css_grayscale(purple),
            Color32::from_rgb(110, 110, 110)
        );
        assert_eq!(
            Theme::css_grayscale(Color32::from_rgba_unmultiplied(0x4C, 0x97, 0xFF, 128)),
            Color32::from_rgba_unmultiplied(143, 143, 143, 128)
        );

        // apply_filter_icon_gray
        assert_eq!(
            light.apply_filter_icon_gray(blue),
            Color32::from_rgb(143, 143, 143)
        );
        assert_eq!(
            dark.apply_filter_icon_gray(blue),
            Color32::from_rgb(242, 242, 242)
        );
        assert_eq!(
            dark.apply_filter_icon_gray(red),
            Color32::from_rgb(194, 194, 194)
        );
        assert_eq!(
            dark.apply_filter_icon_gray(Color32::WHITE),
            Color32::WHITE
        );

        // apply_paint_filter_icon_gray
        assert_eq!(light.apply_paint_filter_icon_gray(purple), purple);
        assert_eq!(
            dark.apply_paint_filter_icon_gray(Color32::from_rgb(100, 200, 50)),
            Color32::from_rgb(170, 255, 85)
        );
        assert_eq!(
            dark.apply_paint_filter_icon_gray(Color32::from_rgba_unmultiplied(100, 200, 50, 200))
                .a(),
            200
        );

        // apply_filter_icon_black
        assert_eq!(light.apply_filter_icon_black(Color32::BLACK), Color32::BLACK);
        assert_eq!(dark.apply_filter_icon_black(Color32::BLACK), Color32::WHITE);
        assert_eq!(
            dark.apply_filter_icon_black(Color32::from_rgba_unmultiplied(0x57, 0x5E, 0x75, 180)),
            Color32::from_rgba_unmultiplied(255 - 0x57, 255 - 0x5E, 255 - 0x75, 180)
        );
    }
}
