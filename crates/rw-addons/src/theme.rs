//! Palette and style hooks for addons that alter editor rendering.

use egui::{Color32, ImageSource};

use crate::{SettingsStore, settings_ui::color_from_json};

/// Which parts of a menu-bar item are painted.
///
/// The base menu bar hides its labels below 1124px
/// (scratch-gui `components/menu-bar/menu-bar.css:216-226`, `components/settings-menu/settings-menu.css:65-69`).
/// `custom-menu-bar/menu-labels.css` hides the icons instead, and re-shows them at
/// `max-width: 1024px` (`custom-menu-bar/menu-labels.css:1-18`). Between 1025px and 1124px
/// neither side is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBarVisibility {
    pub labels: bool,
    pub icons: bool,
    /// `custom-menu-bar/menu-labels.css:6-11` zeroes the label span's margin and padding in
    /// "labels" mode, including the ≤1024px interval where the icons come back.
    pub labels_plain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Sprite,
    Costume,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackAppearance {
    Script,
    Orphan,
    Flyout,
    Dragging,
}

#[derive(Clone, Copy, Debug)]
pub struct BlockColors {
    pub primary: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub quaternary: Color32,
    pub text: Color32,
    pub icon_background: Color32,
    pub icon_border: Color32,
}

#[derive(Clone, Copy, Debug)]
pub struct FieldColors {
    pub input: Color32,
    pub input_text: Color32,
    pub comment: Color32,
    pub comment_text: Color32,
    pub comment_border: Color32,
    pub dark_icons: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeScale {
    pub padding: f32,
    pub corner: f32,
    pub notch: f32,
    /// True when `custom-block-shape` is active. Some formulas (for example
    /// `STATEMENT_INPUT_INNER_SPACE`) only the addon rewrites, so they must use the addon's
    /// expression even at its 100% defaults.
    pub custom: bool,
}

impl ShapeScale {
    pub const DEFAULT: Self = Self {
        padding: 1.0,
        corner: 1.0,
        notch: 1.0,
        custom: false,
    };
}

/// Metrics driven by the `editor-compact` addon (`addons/editor-compact/userstyle.css`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompactMetrics {
    pub active: bool,
    pub hide_labels: bool,
    pub menu_bar_height: f32,
    pub stage_header_height: f32,
    pub stage_button_size: f32,
    pub stage_control_size: f32,
    pub tab_height: f32,
    pub tab_radius: f32,
    pub hide_tab_icons: bool,
    pub sprite_info_height: f32,
    pub delete_button_size: f32,
    pub action_menu_button_size: f32,
    pub asset_selector_width: f32,
    pub toolbox_category_padding_y: f32,
    pub toolbox_bubble_size: f32,
    pub toolbox_ext_btn_height: f32,
}

impl CompactMetrics {
    pub const NORMAL: Self = Self {
        active: false,
        hide_labels: false,
        menu_bar_height: 48.0,     // scratch-gui css/units.css:3 (3rem)
        stage_header_height: 44.0, // scratch-gui css/units.css:4 (2.75rem)
        stage_button_size: 34.0, // scratch-gui components/stage-header/stage-header.css:68-69 (calc(2rem + 2px))
        stage_control_size: 32.0, // scratch-gui components/controls/controls.css (2rem)
        tab_height: 44.0,        // scratch-gui css/units.css:4 (2.75rem)
        tab_radius: 16.0,        // scratch-gui components/gui/gui.css (1rem)
        hide_tab_icons: false,
        sprite_info_height: 92.0, // scratch-gui components/sprite-info/sprite-info.css
        delete_button_size: 28.0, // scratch-gui components/delete-button/delete-button.css (1.75rem)
        action_menu_button_size: 44.0, // scratch-gui components/action-menu/action-menu.css (2.75rem)
        asset_selector_width: 150.0,   // scratch-gui components/asset-panel/selector.css
        toolbox_category_padding_y: 5.6, // scratch-blocks core/css.js (0.35rem)
        toolbox_bubble_size: 20.0,     // scratch-blocks core/css.js (20px)
        toolbox_ext_btn_height: 52.0,  // scratch-gui components/gui/gui.css
    };
}

impl SettingsStore {
    pub fn bool_setting(&self, addon: &str, setting: &str) -> bool {
        self.setting(addon, setting)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    pub fn number_setting(&self, addon: &str, setting: &str) -> f64 {
        self.setting(addon, setting)
            .and_then(serde_json::Value::as_f64)
            .unwrap_or_default()
    }

    pub fn string_setting(&self, addon: &str, setting: &str) -> &str {
        self.setting(addon, setting)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    pub fn color_setting(&self, addon: &str, setting: &str) -> Option<Color32> {
        color_from_json(self.setting(addon, setting)?)
    }

    /// Resolve which parts of the menu bar are painted.
    ///
    /// Base CSS hides labels at `max-width: 1124px`
    /// (scratch-gui `components/menu-bar/menu-bar.css:216-226`,
    /// `components/settings-menu/settings-menu.css:65-69`).
    /// `custom-menu-bar/menu-labels.css:1-18` hides the icons instead and re-shows them at
    /// `max-width: 1024px`; `custom-menu-bar/menu-icons.css:1-5` always hides the labels.
    /// The 1025–1124px interval therefore shows neither for the "labels" mode.
    pub fn menu_bar_visibility(&self, viewport_width: f32) -> MenuBarVisibility {
        let base_labels = viewport_width > 1124.0;
        if !self.enabled("custom-menu-bar") {
            return MenuBarVisibility {
                labels: base_labels,
                icons: true,
                labels_plain: false,
            };
        }
        match self.string_setting("custom-menu-bar", "menu-labels") {
            "icons" => MenuBarVisibility {
                labels: false,
                icons: true,
                labels_plain: false,
            },
            "labels" => MenuBarVisibility {
                labels: base_labels,
                // custom-menu-bar/menu-labels.css:14-18 (@media (max-width: 1024px))
                icons: viewport_width <= 1024.0,
                labels_plain: true,
            },
            _ => MenuBarVisibility {
                labels: base_labels,
                icons: true,
                labels_plain: false,
            },
        }
    }

    pub fn compact(&self) -> CompactMetrics {
        if !self.enabled("editor-compact") {
            return CompactMetrics::NORMAL;
        }
        CompactMetrics {
            active: true,
            hide_labels: self.bool_setting("editor-compact", "hideLabels"),
            menu_bar_height: 32.0, // scratch-gui addons/editor-compact/userstyle.css:15 (2rem)
            stage_header_height: 36.0, // scratch-gui addons/editor-compact/userstyle.css:54 (2.25rem)
            stage_button_size: 24.0, // scratch-gui addons/editor-compact/userstyle.css:62-63 (1.5rem)
            stage_control_size: 24.0, // scratch-gui addons/editor-compact/userstyle.css:73-74 (1.5rem)
            tab_height: 32.0,         // scratch-gui addons/editor-compact/userstyle.css:122 (2rem)
            tab_radius: 8.0, // scratch-gui addons/editor-compact/userstyle.css:131-132 (0.5rem)
            hide_tab_icons: true, // scratch-gui addons/editor-compact/userstyle.css:137-139
            // `editor-compact/userstyle.css:94-97`: `padding: 0.5rem; height: 4.75rem` = 76px.
            sprite_info_height: 76.0, // scratch-gui addons/editor-compact/userstyle.css:94-97
            delete_button_size: 16.0, // scratch-gui addons/editor-compact/userstyle.css:235 (1rem)
            action_menu_button_size: 32.0, // scratch-gui addons/editor-compact/userstyle.css:256-257 (2rem)
            asset_selector_width: 100.0, // scratch-gui addons/editor-compact/userstyle.css:273 (100px)
            toolbox_category_padding_y: 4.0, // scratch-gui addons/editor-compact/userstyle.css:284 (0.25rem)
            toolbox_bubble_size: 16.0, // scratch-gui addons/editor-compact/userstyle.css:288-289 (1rem)
            toolbox_ext_btn_height: 32.0, // scratch-gui addons/editor-compact/userstyle.css:300 (2rem)
        }
    }

    pub fn show_asset_delete(&self, kind: AssetKind) -> bool {
        let setting = match kind {
            AssetKind::Sprite => "sprites",
            AssetKind::Costume => "costumes",
            AssetKind::Sound => "sounds",
        };
        !self.enabled("hide-delete-button") || !self.bool_setting("hide-delete-button", setting)
    }

    pub fn stage_radius(&self, original: f32) -> f32 {
        if self.enabled("remove-curved-stage-border") {
            0.0
        } else {
            original
        }
    }

    /// Corner rounding of the editor panels next to the stage column.
    ///
    /// The base CSS rounds the side facing the stage
    /// (`components/asset-panel/asset-panel.css:4-11`, `components/backpack/backpack.css:22-28`).
    /// `editor-stage-left/stageleft.css:30-47` moves the stage column to the other side, so the
    /// rounding follows: LTR gets `border-bottom-left-radius: 0.5rem` and zero on the right.
    /// `rtl ^ stage_on_left` is the physical side the editor sits on.
    pub fn editor_panel_radius(&self, rtl: bool, radius: u8) -> [u8; 4] {
        let stage_left = self.enabled("editor-stage-left");
        // Base LTR puts the stage on the right and rounds the panel's right (stage-facing)
        // side (`components/asset-panel/asset-panel.css:14-20`); RTL mirrors it.
        // `editor-stage-left` flips which physical side the stage occupies.
        let stage_right = !(rtl ^ stage_left);
        // [nw, ne, sw, se]
        if stage_right {
            [0, radius, 0, radius]
        } else {
            [radius, 0, radius, 0]
        }
    }

    /// `editor-stage-left/stageleft.css:30-35,39-44` backpack header corner.
    pub fn backpack_header_radius(&self, rtl: bool, radius: u8) -> [u8; 4] {
        let stage_left = self.enabled("editor-stage-left");
        // `.backpack-header` rounds the top corner on the stage-facing side
        // (`components/backpack/backpack.css:22-28`).
        let stage_right = !(rtl ^ stage_left);
        if stage_right {
            [0, radius, 0, 0]
        } else {
            [radius, 0, 0, 0]
        }
    }

    /// `hide-stage/style.css:6-10` squares every editor panel corner while the stage is hidden:
    ///
    /// ```css
    /// .sa-stage-hidden [class*="blocks_blocks_"] .injectionDiv,
    /// .sa-stage-hidden [class*="asset-panel_wrapper_"],
    /// .sa-stage-hidden [class*="backpack_backpack-header_"] {
    ///   border-radius: 0;
    /// }
    /// ```
    ///
    /// It sits after the base and `editor-stage-left` rules, so it zeroes the rounded corners
    /// that [`Self::editor_panel_radius`] / [`Self::backpack_header_radius`] produce.
    pub fn stage_hidden_panel_radius(&self, radius: [u8; 4], hidden: bool) -> [u8; 4] {
        if hidden && self.enabled("hide-stage") {
            [0; 4]
        } else {
            radius
        }
    }

    /// [`Self::editor_panel_radius`] plus the `hide-stage/style.css:6-10` override.
    pub fn editor_panel_radius_when(&self, rtl: bool, radius: u8, stage_hidden: bool) -> [u8; 4] {
        self.stage_hidden_panel_radius(self.editor_panel_radius(rtl, radius), stage_hidden)
    }

    /// [`Self::backpack_header_radius`] plus the `hide-stage/style.css:6-10` override.
    pub fn backpack_header_radius_when(
        &self,
        rtl: bool,
        radius: u8,
        stage_hidden: bool,
    ) -> [u8; 4] {
        self.stage_hidden_panel_radius(self.backpack_header_radius(rtl, radius), stage_hidden)
    }

    /// Corner radius a fill *inside* the asset-panel wrapper must use.
    ///
    /// `.wrapper` is a border box with `border: 1px solid $ui-black-transparent` and an 8px
    /// `border-radius` on the stage-facing side (scratch-gui
    /// `components/asset-panel/asset-panel.css:4-20`), and `.detail-area` sets no background of
    /// its own (`:26-37`), so the wrapper's border arc is meant to stay visible. A content fill
    /// that reaches the wrapper edge has to stop at the inner radius, which is the outer radius
    /// minus the 1px border (`8 - 1`), or it paints over the arc and the corner turns square.
    ///
    /// The wrapper only has an arc on its stage-facing side, so this is `[0; 4]` unless the fill
    /// itself sits on that side. `fill_on_right` is the physical side of the fill, i.e. `!rtl`
    /// for the detail pane and `rtl` for the selector column.
    pub fn editor_panel_content_radius(
        &self,
        rtl: bool,
        stage_hidden: bool,
        fill_on_right: bool,
    ) -> [u8; 4] {
        let stage_left = self.enabled("editor-stage-left");
        // Same stage-facing side as `editor_panel_radius`.
        if fill_on_right != !(rtl ^ stage_left) {
            return [0; 4];
        }
        self.stage_hidden_panel_radius(self.editor_panel_radius(rtl, 7), stage_hidden)
    }

    pub fn block_opacity(&self, appearance: StackAppearance) -> f32 {
        if !self.enabled("transparent-orphans") {
            return 1.0;
        }
        let key = match appearance {
            StackAppearance::Script | StackAppearance::Flyout => "block",
            StackAppearance::Orphan => "orphan",
            StackAppearance::Dragging => "dragged",
        };
        1.0 - (self
            .number_setting("transparent-orphans", key)
            .clamp(0.0, 100.0)
            / 100.0) as f32
    }

    pub fn palette_icon(&self, category: &str) -> Option<ImageSource<'static>> {
        if !self.enabled("block-palette-icons") {
            return None;
        }
        macro_rules! icon {
            ($name:literal) => {
                ImageSource::Bytes {
                    uri: concat!("bytes://block-palette/", $name, "_icon.svg").into(),
                    bytes: egui::load::Bytes::Static(include_bytes!(concat!(
                        "../assets/block-palette/",
                        $name,
                        "_icon.svg",
                    ))),
                }
            };
        }
        Some(match category {
            "motion" => icon!("motion"),
            "looks" => icon!("looks"),
            "sound" | "sounds" => icon!("sound"),
            "events" | "event" => icon!("events"),
            "control" => icon!("control"),
            "sensing" => icon!("sensing"),
            "operators" => icon!("operators"),
            "variables" | "data" => icon!("variables"),
            "lists" | "data_lists" => icon!("list"),
            "myBlocks" | "more" => icon!("block"),
            _ => return None,
        })
    }

    pub fn block_colors(
        &self,
        category: &str,
        extension_color: Option<Color32>,
    ) -> Option<BlockColors> {
        if !self.enabled("editor-theme3") {
            return None;
        }
        let key = match category {
            "motion" => "motion-color",
            "looks" => "looks-color",
            "sound" | "sounds" => "sounds-color",
            "events" | "event" => "events-color",
            "control" => "control-color",
            "sensing" => "sensing-color",
            "operators" => "operators-color",
            "variables" | "data" => "data-color",
            "lists" | "data_lists" => "data-lists-color",
            "myBlocks" | "more" => "custom-color",
            "addons" | "a-b" => "sa-color",
            _ => "Pen-color",
        };
        let color = extension_color.or_else(|| self.color_setting("editor-theme3", key))?;
        let mode = self.string_setting("editor-theme3", "text");
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let rgb = [r, g, b];
        let normal = if mode == "black" {
            // scratch-gui addons/editor-theme3/theme3.js:86-107 (text === "black")
            BlockColors {
                primary: color,
                secondary: toward_white(rgb, a, 0.6), // theme3.js:94
                tertiary: multiply(rgb, a, 0.65),     // theme3.js:100
                quaternary: toward_white(rgb, a, 0.4), // theme3.js:106
                text: Color32::BLACK,
                icon_background: color,
                icon_border: multiply(rgb, a, 0.65),
            }
        } else {
            // scratch-gui addons/editor-theme3/theme3.js:94-101 (text === "white")
            BlockColors {
                primary: color,
                secondary: multiply(rgb, a, 0.9),  // theme3.js:95
                tertiary: multiply(rgb, a, 0.8),   // theme3.js:101
                quaternary: multiply(rgb, a, 0.8), // theme3.js:107
                text: Color32::WHITE,
                icon_background: color,
                icon_border: multiply(rgb, a, 0.8),
            }
        };
        let background = match mode {
            // scratch-gui addons/editor-theme3/theme3.js:86-90
            "colorOnWhite" => Color32::WHITE,         // #ffffff
            "colorOnBlack" => Color32::from_gray(40), // #282828 (rgb(40,40,40))
            _ => return Some(normal),
        };
        let shade = |opacity: f64| {
            // theme3.js:93,105 passes the result of multiply() to alphaBlend().
            // text-color.esm.js:10-21,84-91,107-114 round and reparse the alpha byte first.
            let weight = (f64::from(a) * opacity).round() / 255.0;
            let bg = f64::from(background.r());
            let [r, g, b] = rgb
                .map(|channel| ((1.0 - weight) * bg + weight * f64::from(channel)).round() as u8);
            Color32::from_rgb(r, g, b)
        };
        let quaternary = shade(0.25); // addons/editor-theme3/theme3.js:104-107
        Some(BlockColors {
            primary: background,
            secondary: shade(0.15), // addons/editor-theme3/theme3.js:92-95
            tertiary: color,
            quaternary,
            text: color,
            icon_background: quaternary,
            icon_border: color,
        })
    }

    pub fn field_colors(&self) -> Option<FieldColors> {
        if !self.enabled("editor-theme3") {
            return None;
        }
        let input = self.color_setting("editor-theme3", "input-color")?;
        let comment = self.color_setting("editor-theme3", "comment-color")?;
        let mode = self.string_setting("editor-theme3", "text");
        let [r, g, b, a] = comment.to_srgba_unmultiplied();
        Some(FieldColors {
            input,
            input_text: contrast(input, mode == "black"),
            comment,
            comment_text: contrast(comment, false),
            comment_border: multiply([r, g, b], a, 0.7), // scratch-gui addons/editor-theme3/theme3.js:150
            dark_icons: matches!(mode, "black" | "colorOnWhite"),
        })
    }

    /// Text used by editor-colored-context-menus for a block using the custom palette.
    pub fn editor_theme3_uncolored_text(&self) -> Option<Color32> {
        if !self.enabled("editor-theme3") {
            return None;
        }
        // addons/editor-colored-context-menus/userscript.js:15-21 reads Colours.text.
        // addons/editor-theme3/theme3.js:129-132,328 supplies the text color.
        Some(match self.string_setting("editor-theme3", "text") {
            "black" | "colorOnWhite" => Color32::BLACK,
            _ => Color32::WHITE,
        })
    }

    pub fn shape_scale(&self) -> ShapeScale {
        if !self.enabled("custom-block-shape") {
            return ShapeScale::DEFAULT;
        }
        // scratch-gui addons/custom-block-shape/_manifest_entry.js (padding 50-200%, corner 0-300%, notch 0-150%)
        let factor = |key| (self.number_setting("custom-block-shape", key) / 100.0) as f32;
        ShapeScale {
            padding: factor("paddingSize").clamp(0.5, 2.0),
            corner: factor("cornerSize").clamp(0.0, 3.0),
            notch: factor("notchSize").clamp(0.0, 1.5),
            custom: true,
        }
    }

    pub fn zebra_color(&self, color: Color32, same_color_depth: usize) -> Color32 {
        // scratch-gui addons/zebra-striping/userscript.js (CSS brightness + saturate filter)
        if !self.enabled("zebra-striping") || same_color_depth.is_multiple_of(2) {
            return color;
        }
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let p = self
            .number_setting("zebra-striping", "intensity")
            .clamp(0.0, 100.0)
            / 100.0;
        let is_darker = self.string_setting("zebra-striping", "shade") == "darker";
        let brightness = if is_darker { 1.0 - p } else { 1.0 + p };
        let saturate = if is_darker { 1.0 + p } else { 1.0 - p };

        // W3C Filter Effects Level 1: brightness(B) followed by saturate(S)
        let (br, bg, bb) = (
            (f64::from(r) / 255.0) * brightness,
            (f64::from(g) / 255.0) * brightness,
            (f64::from(b) / 255.0) * brightness,
        );
        let s = saturate;
        let nr = (0.213 + 0.787 * s) * br + (0.715 - 0.715 * s) * bg + (0.072 - 0.072 * s) * bb;
        let ng = (0.213 - 0.213 * s) * br + (0.715 + 0.285 * s) * bg + (0.072 - 0.072 * s) * bb;
        let nb = (0.213 - 0.213 * s) * br + (0.715 - 0.715 * s) * bg + (0.072 + 0.928 * s) * bb;
        let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color32::from_rgba_unmultiplied(to_u8(nr), to_u8(ng), to_u8(nb), a)
    }
}

fn multiply(rgb: [u8; 3], a: u8, factor: f64) -> Color32 {
    let [r, g, b] = rgb.map(|ch| (f64::from(ch) * factor).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn toward_white(rgb: [u8; 3], a: u8, factor: f64) -> Color32 {
    let [r, g, b] = rgb.map(|ch| (255.0 * (1.0 - factor) + f64::from(ch) * factor).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn contrast(color: Color32, black: bool) -> Color32 {
    // scratch-gui addons/editor-theme3/theme3.js (`textColor`: ITU-R BT.601 luma threshold 170)
    let [r, g, b, _] = color.to_srgba_unmultiplied().map(f64::from);
    if r * 0.299 + g * 0.587 + b * 0.114 > 170.0 {
        if black {
            Color32::BLACK
        } else {
            Color32::from_rgb(0x57, 0x5e, 0x75) // #575E75
        }
    } else {
        Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shape_scale_default_and_clamped() {
        let mut settings = SettingsStore::default();
        assert_eq!(settings.shape_scale(), ShapeScale::DEFAULT);

        settings
            .set_enabled("custom-block-shape", Some(true))
            .unwrap();
        settings
            .set_setting("custom-block-shape", "paddingSize", json!(200))
            .unwrap();
        settings
            .set_setting("custom-block-shape", "cornerSize", json!(300))
            .unwrap();
        settings
            .set_setting("custom-block-shape", "notchSize", json!(150))
            .unwrap();
        let scale = settings.shape_scale();
        assert!((scale.padding - 2.0).abs() < 1e-4);
        assert!((scale.corner - 3.0).abs() < 1e-4);
        assert!((scale.notch - 1.5).abs() < 1e-4);
    }

    #[test]
    fn menu_labels_uses_1124_breakpoint_guardrail_c2() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("custom-menu-bar", Some(true)).unwrap();
        settings
            .set_setting("custom-menu-bar", "menu-labels", json!("labels"))
            .unwrap();
        // 1025–1124px keeps no labels (base breakpoint) and no icons (addon rule).
        let mid = settings.menu_bar_visibility(1100.0);
        assert!(!mid.labels);
        assert!(!mid.icons);
        assert!(mid.labels_plain);

        // `custom-menu-bar/menu-labels.css:14-18` restores the icons at ≤1024px.
        let narrow = settings.menu_bar_visibility(1024.0);
        assert!(!narrow.labels);
        assert!(narrow.icons);

        let wide = settings.menu_bar_visibility(1280.0);
        assert!(wide.labels);
        assert!(!wide.icons);

        // "icons" mode always keeps the icon and never shows the label (`menu-icons.css:1-5`).
        settings
            .set_setting("custom-menu-bar", "menu-labels", json!("icons"))
            .unwrap();
        let icons = settings.menu_bar_visibility(1280.0);
        assert!(!icons.labels);
        assert!(icons.icons);

        // Addon off: base breakpoint only.
        let mut base = SettingsStore::default();
        assert!(base.menu_bar_visibility(1280.0).labels);
        assert!(!base.menu_bar_visibility(1124.0).labels);
        assert!(base.menu_bar_visibility(1124.0).icons);
    }

    #[test]
    fn editor_stage_left_moves_the_rounded_panel_side() {
        let mut settings = SettingsStore::default();
        // base: LTR rounds the right side, RTL the left side.
        assert_eq!(settings.editor_panel_radius(false, 8), [0, 8, 0, 8]);
        assert_eq!(settings.editor_panel_radius(true, 8), [8, 0, 8, 0]);
        assert_eq!(settings.backpack_header_radius(false, 16), [0, 16, 0, 0]);
        assert_eq!(settings.backpack_header_radius(true, 16), [16, 0, 0, 0]);

        settings
            .set_enabled("editor-stage-left", Some(true))
            .unwrap();
        // editor-stage-left/stageleft.css:30-47 flips both physical sides.
        assert_eq!(settings.editor_panel_radius(false, 8), [8, 0, 8, 0]);
        assert_eq!(settings.editor_panel_radius(true, 8), [0, 8, 0, 8]);
        assert_eq!(settings.backpack_header_radius(false, 16), [16, 0, 0, 0]);
        assert_eq!(settings.backpack_header_radius(true, 16), [0, 16, 0, 0]);
    }

    /// `hide-stage/style.css:6-10` zeroes every editor panel corner while the stage is hidden,
    /// for both stage sides and both writing directions.
    #[test]
    fn hide_stage_squares_editor_panels_and_backpack_header() {
        for stage_left in [false, true] {
            for rtl in [false, true] {
                let mut settings = SettingsStore::default();
                settings.set_enabled("hide-stage", Some(true)).unwrap();
                if stage_left {
                    settings
                        .set_enabled("editor-stage-left", Some(true))
                        .unwrap();
                }
                // The stage is visible: unchanged.
                assert_eq!(
                    settings.editor_panel_radius_when(rtl, 8, false),
                    settings.editor_panel_radius(rtl, 8)
                );
                assert_eq!(
                    settings.backpack_header_radius_when(rtl, 16, false),
                    settings.backpack_header_radius(rtl, 16)
                );
                // Hidden: every corner becomes square.
                assert_eq!(settings.editor_panel_radius_when(rtl, 8, true), [0; 4]);
                assert_eq!(settings.backpack_header_radius_when(rtl, 16, true), [0; 4]);
                assert_eq!(
                    settings.editor_panel_content_radius(rtl, true, !rtl),
                    [0; 4]
                );
            }
        }

        // The override only exists while the addon is enabled.
        let mut settings = SettingsStore::default();
        assert_eq!(
            settings.editor_panel_radius_when(false, 8, true),
            [0, 8, 0, 8]
        );
        assert_eq!(
            settings.backpack_header_radius_when(false, 16, true),
            [0, 16, 0, 0]
        );
    }

    /// A content fill inside `.wrapper` stops at the inner (7px) radius so the 8px border arc
    /// stays visible (scratch-gui components/asset-panel/asset-panel.css:4-20,26-37). Only the
    /// fill that actually sits on the wrapper's rounded side gets the radius; the other side is an
    /// interior edge.
    #[test]
    fn editor_panel_content_radius_is_the_inner_border_radius() {
        let mut settings = SettingsStore::default();
        // Detail pane in LTR: the panel's rounded (right) side. Selector: interior.
        assert_eq!(
            settings.editor_panel_content_radius(false, false, true),
            [0, 7, 0, 7]
        );
        assert_eq!(
            settings.editor_panel_content_radius(false, false, false),
            [0; 4]
        );
        // RTL mirrors both.
        assert_eq!(
            settings.editor_panel_content_radius(true, false, false),
            [7, 0, 7, 0]
        );
        assert_eq!(
            settings.editor_panel_content_radius(true, false, true),
            [0; 4]
        );

        settings
            .set_enabled("editor-stage-left", Some(true))
            .unwrap();
        assert_eq!(
            settings.editor_panel_content_radius(false, false, false),
            [7, 0, 7, 0]
        );
        assert_eq!(
            settings.editor_panel_content_radius(true, false, true),
            [0, 7, 0, 7]
        );
    }

    #[test]
    fn editor_theme3_uncolored_text_contrast() {
        let mut settings = SettingsStore::default();
        assert_eq!(settings.editor_theme3_uncolored_text(), None);

        settings.set_enabled("editor-theme3", Some(true)).unwrap();
        // addons/editor-theme3/theme3.js:129-132,328
        for (mode, color) in [
            ("white", Color32::WHITE),
            ("black", Color32::BLACK),
            ("colorOnWhite", Color32::BLACK),
            ("colorOnBlack", Color32::WHITE),
        ] {
            settings
                .set_setting("editor-theme3", "text", json!(mode))
                .unwrap();
            assert_eq!(settings.editor_theme3_uncolored_text(), Some(color));
        }
    }

    #[test]
    fn editor_theme3_blends_the_serialized_alpha() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("editor-theme3", Some(true)).unwrap();
        settings
            .set_setting("editor-theme3", "text", json!("colorOnWhite"))
            .unwrap();
        let colors = settings.block_colors("pen", Some(Color32::BLACK)).unwrap();
        // addons/editor-theme3/theme3.js:93,105 and text-color.esm.js:16-21,84-91,107-114
        assert_eq!(colors.secondary, Color32::from_gray(217)); // 255 - round(255 × 0.15)
        assert_eq!(colors.quaternary, Color32::from_gray(191)); // 255 - round(255 × 0.25)

        settings
            .set_setting("editor-theme3", "text", json!("colorOnBlack"))
            .unwrap();
        let colors = settings
            .block_colors("pen", Some(Color32::from_rgb(70, 42, 43)))
            .unwrap();
        assert_eq!(colors.secondary, Color32::from_rgb(44, 40, 40));
        assert_eq!(colors.quaternary, Color32::from_rgb(48, 41, 41));
        assert_eq!(colors.icon_background, colors.quaternary); // theme3.js:147
    }

    #[test]
    fn zebra_color_w3c_filter_even_unchanged_odd_shaded() {
        let mut settings = SettingsStore::default();
        settings.set_enabled("zebra-striping", Some(true)).unwrap();
        settings
            .set_setting("zebra-striping", "shade", json!("lighter"))
            .unwrap();
        settings
            .set_setting("zebra-striping", "intensity", json!(20))
            .unwrap();
        let base = Color32::from_rgb(0x4C, 0x97, 0xFF);
        assert_eq!(settings.zebra_color(base, 0), base);
        assert_eq!(settings.zebra_color(base, 2), base);
        let shaded = settings.zebra_color(base, 1);
        assert_ne!(shaded, base);
        assert!(shaded.r() > base.r());
    }

    #[test]
    fn compact_metrics_normal_and_active() {
        let mut settings = SettingsStore::default();
        let normal = settings.compact();
        assert!(!normal.active);
        assert_eq!(normal.menu_bar_height, 48.0);
        assert_eq!(normal.asset_selector_width, 150.0);

        settings.set_enabled("editor-compact", Some(true)).unwrap();
        let compact = settings.compact();
        assert!(compact.active);
        assert_eq!(compact.menu_bar_height, 32.0);
        assert_eq!(compact.stage_header_height, 36.0);
        assert_eq!(compact.asset_selector_width, 100.0);
        assert_eq!(compact.delete_button_size, 16.0);
    }
}
