//! Shared dimensions and styles from scratch-gui's CSS.

/// Standard CSS root font size (`1rem = 16px`).
pub const REM: f32 = 16.0;

/// CSS lengths in logical pixels.
pub mod metrics {
    use super::REM;

    pub const SPACE: f32 = 0.5 * REM; // scratch-gui css/units.css:4 ($space: 0.5rem = 8px)
    pub const SPRITES_PER_ROW: usize = 5; // scratch-gui css/units.css:6 ($sprites-per-row: 5)
    pub const MENU_BAR_HEIGHT: f32 = 3.0 * REM; // scratch-gui css/units.css:8 ($menu-bar-height: 3rem = 48px)
    pub const SPRITE_INFO_HEIGHT: f32 = 6.0 * REM; // scratch-gui css/units.css:9 ($sprite-info-height: 6rem = 96px)
    pub const STAGE_MENU_HEIGHT: f32 = 2.75 * REM; // scratch-gui css/units.css:10 ($stage-menu-height: 2.75rem = 44px)
    pub const LIBRARY_HEADER_HEIGHT: f32 = 3.125 * REM; // scratch-gui css/units.css:12 ($library-header-height: 3.125rem = 50px)
    pub const LIBRARY_FILTER_BAR_HEIGHT: f32 = 2.5 * REM; // scratch-gui css/units.css:13 ($library-filter-bar-height: 2.5rem = 40px)
    pub const STAGE_STANDARD_BORDER_WIDTH: f32 = 0.0625 * REM; // scratch-gui css/units.css:15 ($stage-standard-border-width: 0.0625rem = 1px)
    pub const STAGE_FULL_SCREEN_BORDER_WIDTH: f32 = 0.0625 * REM; // scratch-gui css/units.css:16 ($stage-full-screen-border-width: 0.0625rem = 1px)
    pub const STAGE_FULL_SCREEN_STAGE_PADDING: f32 = 0.1875 * REM; // scratch-gui css/units.css:17 ($stage-full-screen-stage-padding: 0.1875rem = 3px)
    pub const FORM_RADIUS: f32 = SPACE / 2.0; // scratch-gui css/units.css:19 ($form-radius: calc($space / 2) = 4px)
    pub const FULL_SIZE: f32 = 1095.0; // scratch-gui css/units.css:22 ($full-size: 1095px)
    pub const FULL_SIZE_PAINT: f32 = 1249.0; // scratch-gui css/units.css:23 ($full-size-paint: 1249px)
    pub const PAINT_EDITOR_LAYOUT_BREAKPOINT: f32 = 1256.0; // scratch-paint css/units.css:26
    pub const PAINT_CANVAS_ROW_MIN_WIDTH: f32 = 524.0; // scratch-paint components/paint-editor/paint-editor.css:29

    /// Horizontal padding on each side of scratch-paint's editor container.
    pub fn paint_editor_horizontal_padding(viewport_width: f32) -> f32 {
        // scratch-paint components/paint-editor/paint-editor.css:10,194-197
        let grid_unit = REM / 4.0; // scratch-paint css/units.css:12
        if viewport_width > PAINT_EDITOR_LAYOUT_BREAKPOINT {
            3.0 * grid_unit
        } else {
            grid_unit
        }
    }

    pub const MENU_BAR_STANDARD_FONT_SIZE: f32 = 0.75 * REM; // scratch-gui css/units.css:25 ($menu-bar-standard-font-size: 0.75rem = 12px)
    pub const MENU_BAR_LARGE_FONT_SIZE: f32 = 0.875 * REM; // scratch-gui css/units.css:26 ($menu-bar-large-font-size: 0.875rem = 14px)
    pub const MENU_BAR_BUTTON_SIZE: f32 = 2.0 * REM; // scratch-gui css/units.css:27 ($menu-bar-button-size: 2rem = 32px)
    pub const MENU_BAR_ITEM_MAX_WIDTH: f32 = 12.0 * REM; // scratch-gui css/units.css:29 ($menu-bar-item-max-width: 12rem = 192px)
    pub const STAGE_WIDTH: f32 = 480.0; // scratch-gui lib/layout-constants.js:41 (FIXED_WIDTH = 480)
    pub const STAGE_HEIGHT: f32 = 360.0; // scratch-gui reducers/custom-stage-size.js:35 (default height: 360)
}

pub mod z_index {
    pub const TOOLBOX: u16 = 40; // scratch-gui css/z-index.css:7 (scratch-blocks toolbox z-index: 40)
    pub const EXTENSION_BUTTON: u16 = 42; // scratch-gui css/z-index.css:8
    pub const STAGE_INDICATOR: u16 = 45; // scratch-gui css/z-index.css:9
    pub const ADD_BUTTON: u16 = 46; // scratch-gui css/z-index.css:10
    pub const TOOLTIP: u16 = 47; // scratch-gui css/z-index.css:11
    pub const MONITOR: u16 = 48; // scratch-gui css/z-index.css:12
    pub const STAGE_QUESTION: u16 = 49; // scratch-gui css/z-index.css:13
    pub const CARD: u16 = 480; // scratch-gui css/z-index.css:15
    pub const ALERTS: u16 = 490; // scratch-gui css/z-index.css:16
    pub const MENU_BAR: u16 = 491; // scratch-gui css/z-index.css:17
    pub const LOADER: u16 = 490; // scratch-gui css/z-index.css:18
    pub const MODAL: u16 = 510; // scratch-gui css/z-index.css:19
    pub const DRAG_LAYER: u16 = 1000; // scratch-gui css/z-index.css:21
    pub const BLOCK_DRAG: u16 = 1000; // scratch-gui css/z-index.css:22
    pub const MONITOR_DRAGGING: u16 = 1010; // scratch-gui css/z-index.css:23
    pub const DRAGGING_SPRITE: u16 = 1020; // scratch-gui css/z-index.css:24
    pub const STAGE_COLOR_PICKER_BACKGROUND: u16 = 2000; // scratch-gui css/z-index.css:26
    pub const STAGE_WITH_COLOR_PICKER: u16 = 2010; // scratch-gui css/z-index.css:27
    pub const STAGE_HEADER: u16 = 500; // scratch-gui css/z-index.css:28
    pub const STAGE_WRAPPER_OVERLAY: u16 = 500; // scratch-gui css/z-index.css:29
    pub const CONTEXT_MENU: u16 = 10000; // scratch-gui css/z-index.css:32
}

pub mod typography {
    use super::REM;

    pub const GUI_FONT_STACK: &str = "\"Helvetica Neue\", Helvetica, Arial, sans-serif"; // scratch-gui css/typography.css:2
    /// scratch-blocks core/css.js:231 uses the GUI stack for its block labels.
    pub const BLOCK_FONT_STACK: &str = "\"Helvetica Neue\", Helvetica, sans-serif"; // scratch-blocks core/css.js:231
    pub const H2_FONT_SIZE: f32 = 1.5 * REM; // scratch-gui css/typography.css:6 (1.5rem = 24px)
    pub const H2_FONT_WEIGHT: u16 = 700; // scratch-gui css/typography.css:7 (font-weight: bold)
    pub const PARAGRAPH_FONT_SIZE: f32 = REM; // scratch-gui css/typography.css:11 (1rem = 16px)
    pub const PARAGRAPH_LINE_HEIGHT: f32 = 1.5 * PARAGRAPH_FONT_SIZE; // scratch-gui css/typography.css:12 (line-height: 1.5em = 24px)
}

pub mod filters {
    use egui::Color32;

    use crate::{Theme, theme::hexa};

    /// Theme-dependent filters from scratch-gui css/filters.css:1-3 and scratch-paint overrides (lib/themes/gui/light.js:95, dark.js:46).
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Icon {
        Black,
        Gray,
        White,
        PaintGray,
    }

    impl Icon {
        pub fn css(self, theme: &Theme) -> &'static str {
            match self {
                Self::Black => theme.filter_icon_black,
                Self::Gray => theme.filter_icon_gray,
                Self::White => theme.filter_icon_white,
                Self::PaintGray => theme.paint_filter_icon_gray,
            }
        }
    }

    /// Disabled selector icons: scratch-gui components/sprite-selector/sprite-selector.css:126 and components/asset-panel/selector.css:83.
    pub const DISABLED_SELECTOR_CSS: &str = "opacity(15%) brightness(0%)"; // scratch-gui components/sprite-selector/sprite-selector.css:126
    pub const DISABLED_SELECTOR_COLOR: Color32 = hexa(0x00000026); // opacity(15%) brightness(0%) -> black alpha round(0.15 * 255) = 38 = 0x26
    pub const INPUT_HOVER_BORDER: fn(&Theme) -> Color32 = |theme| theme.looks_secondary; // scratch-gui components/forms/input.css:36
    pub const INPUT_FOCUS_BORDER: fn(&Theme) -> Color32 = INPUT_HOVER_BORDER; // scratch-gui components/forms/input.css:40
    pub const INPUT_FOCUS_RING: fn(&Theme) -> Color32 = |theme| theme.looks_transparent; // scratch-gui components/forms/input.css:41
}

pub mod shadows {
    use egui::{Color32, Shadow};

    use crate::Theme;

    /// Integer CSS shadow dimensions, in the order used by `box-shadow`.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct BoxShadow {
        pub offset: [i8; 2],
        pub blur: u8,
        pub spread: u8,
    }

    impl BoxShadow {
        pub const fn egui(self, color: Color32) -> Shadow {
            Shadow {
                offset: self.offset,
                blur: self.blur,
                spread: self.spread,
                color,
            }
        }
    }

    // scratch-gui lib/themes/global-styles.css:19 (box-shadow: 0px 0px 8px 1px $shadow)
    pub const POPOVER: BoxShadow = BoxShadow {
        offset: [0, 0],
        blur: 8,
        spread: 1,
    };
    // scratch-gui components/context-menu/context-menu.css:14 (box-shadow: 0px 0px 5px 1px $shadow)
    pub const CONTEXT_MENU: BoxShadow = BoxShadow {
        offset: [0, 0],
        blur: 5,
        spread: 1,
    };
    // scratch-gui components/cards/card.css:98 (box-shadow: 0px 5px 25px 5px $shadow)
    pub const CARD: BoxShadow = BoxShadow {
        offset: [0, 5],
        blur: 25,
        spread: 5,
    };
    // scratch-gui components/forms/input.css:41 (box-shadow: 0 0 0 0.25rem $looks-transparent; 0.25rem = 4px)
    pub const FOCUS_RING: BoxShadow = BoxShadow {
        offset: [0, 0],
        blur: 0,
        spread: 4,
    };
    // scratch-gui components/menu-bar/community-button.css:4 (box-shadow: 0 0 0 1px $ui-black-transparent)
    pub const MENU_BUTTON: BoxShadow = BoxShadow {
        offset: [0, 0],
        blur: 0,
        spread: 1,
    };
    // scratch-gui components/menu/menu.css:12 (box-shadow: 0 8px 8px 0 $shadow)
    pub const DROPDOWN: BoxShadow = BoxShadow {
        offset: [0, 8],
        blur: 8,
        spread: 0,
    };
    // scratch-gui components/tw-featured-projects/featured-projects.css:29 (box-shadow: 0 0 8px 0 $shadow)
    pub const FEATURED_PROJECT: BoxShadow = BoxShadow {
        offset: [0, 0],
        blur: 8,
        spread: 0,
    };

    impl Theme {
        pub fn popover_shadow(&self) -> Shadow {
            POPOVER.egui(self.shadow)
        }

        pub fn focus_shadow(&self) -> Shadow {
            FOCUS_RING.egui(self.looks_transparent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_layout_matches_reference_css_pixels() {
        use metrics::*;
        // scratch-gui css/units.css:4-19
        assert_eq!(SPRITES_PER_ROW, 5);
        assert_eq!(
            [
                SPACE,
                MENU_BAR_HEIGHT,
                SPRITE_INFO_HEIGHT,
                STAGE_MENU_HEIGHT
            ],
            [8.0, 48.0, 96.0, 44.0]
        );
        assert_eq!(
            [LIBRARY_HEADER_HEIGHT, LIBRARY_FILTER_BAR_HEIGHT],
            [50.0, 40.0]
        );
        assert_eq!(
            [
                STAGE_STANDARD_BORDER_WIDTH,
                STAGE_FULL_SCREEN_BORDER_WIDTH,
                STAGE_FULL_SCREEN_STAGE_PADDING,
                FORM_RADIUS
            ],
            [1.0, 1.0, 3.0, 4.0],
        );
        // scratch-gui css/units.css:22-29
        assert_eq!([FULL_SIZE, FULL_SIZE_PAINT], [1095.0, 1249.0]);
        assert_eq!(
            [
                MENU_BAR_STANDARD_FONT_SIZE,
                MENU_BAR_LARGE_FONT_SIZE,
                MENU_BAR_BUTTON_SIZE,
                MENU_BAR_ITEM_MAX_WIDTH
            ],
            [12.0, 14.0, 32.0, 192.0],
        );
        // scratch-gui reducers/custom-stage-size.js:33-36
        assert_eq!([STAGE_WIDTH, STAGE_HEIGHT], [480.0, 360.0]);
    }

    #[test]
    fn popover_and_focus_shadows_use_reference_dimensions_and_alpha() {
        use crate::{Accent, Mode, Theme, blocks::BlockTheme, theme::hexa};
        for mode in [Mode::Light, Mode::Dark] {
            let theme = Theme::new(mode, Accent::Red, BlockTheme::Three);
            // scratch-gui lib/themes/global-styles.css:19 and lib/themes/gui/light.js:68
            let popover = theme.popover_shadow();
            assert_eq!(
                (popover.offset, popover.blur, popover.spread),
                ([0, 0], 8, 1)
            );
            assert_eq!(popover.color, hexa(0x00000026));
            // scratch-gui components/forms/input.css:41 and lib/themes/accent/red.js:7
            let focus = theme.focus_shadow();
            assert_eq!((focus.offset, focus.blur, focus.spread), ([0, 0], 0, 4));
            assert_eq!(focus.color, hexa(0xFF4D4D59));
        }
    }
}
