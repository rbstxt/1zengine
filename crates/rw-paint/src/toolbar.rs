use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Key, Modifiers, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2,
    ecolor::{Hsva, hsv_from_rgb, rgb_from_hsv},
    pos2, vec2,
};
use rw_i18n::t;
use rw_theme::{
    TextInput, Theme, metrics,
    text::{self, Overflow, TextStyle},
};

use crate::{
    canvas,
    editor::{Action, ColorField, Editor, MAX_STROKE_WIDTH, Mode},
    vector::{Gradient, Paint, color_css, color_hex},
};

macro_rules! asset {
    ($file:literal) => {
        Icon {
            name: $file,
            svg: include_str!(concat!("../assets/icons/", $file)),
        }
    };
}

const GRID_UNIT: f32 = 4.0; // scratch-paint css/units.css:12 ($grid-unit: .25rem)
const FULL_SIZE_EDITOR_MIN_WIDTH: f32 = 1274.0; // scratch-paint lib/layout-constants.js:2 (fullSizeEditorMinWidth: 1274)
const BORDER_RADIUS: f32 = 4.0; // scratch-paint components/paint-editor/paint-editor.css:49, components/fixed-tools/fixed-tools.css:28, components/tool-select-base/tool-select-base.css:5 (0.25rem)
const LABELED_HEIGHT: f32 = 46.0; // scratch-paint components/paint-editor/paint-editor.css:46 (2.85rem), components/labeled-icon-button/labeled-icon-button.css:10,20,31-32
const ICON_ONLY_HEIGHT: f32 = 32.0; // scratch-paint components/labeled-icon-button/labeled-icon-button.css:10,19-20 (24px icon + 4px padding on either side)
const OPTIONS_HEIGHT: f32 = 48.0; // scratch-paint components/mode-tools/mode-tools.css:7 (min-height: 3rem)
const SMALL_BUTTON: f32 = 32.1875; // scratch-paint components/paint-editor/paint-editor.css:53-56,104-106, components/fixed-tools/fixed-tools.css:32-35,83-86 (padding .35rem + icon 1.25rem + border 1px)
const COMPACT_FIXED_ROW_HEIGHT: f32 = SMALL_BUTTON + 1.0; // scratch-paint components/fixed-tools/fixed-tools.css:32-35,83-86 (undo/redo is taller than icon-only buttons)
// Center the 1px dashed border on its raster row (scratch-paint components/paint-editor/paint-editor.css:19-21).
const COMPACT_RULE_OFFSET: f32 = 0.5;
const LABELED_RULE_OFFSET: f32 = -0.5;

const SMALL_BUTTON_ICON: f32 = 20.0; // scratch-paint components/paint-editor/paint-editor.css:105-106, components/fixed-tools/fixed-tools.css:84-85 (1.25rem)
const MODE_SELECTOR_WIDE: f32 = 120.0; // scratch-paint components/paint-editor/paint-editor.css:144 (max-width: 7.5rem)
const MODE_SELECTOR_COMPACT: f32 = 92.0;
const MODE_BUTTON_SIZE: f32 = 40.0; // scratch-paint components/tool-select-base/tool-select-base.css:14,28-29 (padding 4px + icon 2rem)
const CANVAS_CONTROLS_HEIGHT: f32 = 36.0; // scratch-paint components/paint-editor/paint-editor.css:168 (height: 36px)
const BITMAP_BUTTON_RADIUS: f32 = 5.0; // scratch-paint components/paint-editor/paint-editor.css:175 (border-radius: 5px)
const COSTUME_INPUT_WIDTH: f32 = 128.0; // scratch-paint components/fixed-tools/fixed-tools.css:11 (width: 8rem)
const INPUT_HEIGHT: f32 = 32.0; // scratch-paint components/forms/input.css:13 (height: 2rem)
const INPUT_RADIUS: u8 = 16; // scratch-paint components/forms/input.css:25 (border-radius: 2rem -> pill radius height/2 = 16px)
const INPUT_SMALL_RANGE_WIDTH: f32 = 64.0; // scratch-paint components/forms/input.css:58 (width: 4rem)
const COLOR_BUTTON_WIDTH: f32 = 48.0; // scratch-paint components/color-button/color-button.css:5 (width: 3rem)
const COLOR_SWATCH_WIDTH: f32 = 32.0; // scratch-paint components/color-button/color-button.css:13 (flex-basis: 2rem)
const FONT_DROPDOWN_WIDTH: f32 = 136.0; // scratch-paint components/font-dropdown/font-dropdown.css:11,44 (width: 8.5rem)
const DROPDOWN_RADIUS: f32 = 5.0; // scratch-paint components/dropdown/dropdown.css:7 (border-radius: 5px)
const DROPDOWN_CARET_SIZE: f32 = 8.0; // scratch-paint components/dropdown/dropdown.css:19-20 (0.5rem)
const SLIDER_WIDTH: f32 = 150.0; // scratch-paint components/forms/slider.css:4, components/forms/slider.jsx:9 (150px)
const SLIDER_HEIGHT: f32 = 22.0; // scratch-paint components/forms/slider.css:3 (22px)
const SLIDER_RADIUS: f32 = 11.0; // scratch-paint components/forms/slider.css:7 (border-radius: 11px)
const SLIDER_HANDLE_WIDTH: f32 = 26.0; // scratch-paint components/forms/slider.css:17-18, components/forms/slider.jsx:10 (26px)
const SLIDER_HANDLE_RADIUS: f32 = SLIDER_HANDLE_WIDTH / 2.0; // 13px
const SLIDER_HANDLE_SHADOW_SPREAD: f32 = 4.0; // scratch-paint components/forms/slider.css:23 (box-shadow: 0 0 0 4px rgba(0, 0, 0, 0.15))
const SLIDER_HANDLE_SHADOW_ALPHA: u8 = 38; // scratch-paint components/forms/slider.css:23 (rgba(0, 0, 0, 0.15))
const POPOVER_INNER_WIDTH: f32 = SLIDER_WIDTH + 2.0 * (2.0 * GRID_UNIT); // scratch-paint components/forms/slider.css:2,4 (150px + 8px*2 margin = 166px)
const SWATCH_OUTER_SIZE: f32 = 26.0; // scratch-paint components/color-picker/color-picker.css:66-70 (1.5rem + 1px*2 content-box border)
const LARGE_SWATCH_SIZE: f32 = 32.0; // scratch-paint components/color-picker/color-picker.css:81-82 (2rem)
const ACTIVE_SWATCH_RING: f32 = 3.0; // scratch-paint components/color-picker/color-picker.css:87 (box-shadow: 0 0 0 3px $looks-transparent)
const COLOR_READOUT_WIDTH: f32 = 54.0; // scratch-paint components/tw-color-readout/tw-color-readout.css:2 (28px) + components/forms/input.css:14,22 (padding 12px*2 + border 1px*2)
const COLOR_READOUT_HEIGHT: f32 = 18.0; // scratch-paint components/tw-color-readout/tw-color-readout.css:3 (16px) + components/forms/input.css:22 (border 1px*2)
const COLOR_READOUT_MARGIN: f32 = 10.0; // scratch-paint components/tw-color-readout/tw-color-readout.css:10 (margin-left: 10px)
const DISABLED_BUTTON_ALPHA: u8 = 128; // scratch-paint components/button/button.css:16 (.mod-disabled opacity: .5)
const DISABLED_INPUT_GROUP_OPACITY: f32 = 0.3; // scratch-paint components/input-group/input-group.css:18 (.disabled opacity: 0.3)
const FONT_SIZE_LABEL: f32 = 10.0; // scratch-paint components/forms/label.css:10, components/labeled-icon-button/labeled-icon-button.css:32 (0.625rem)
const FONT_SIZE_PICKER_HEADER: f32 = 10.4; // scratch-paint components/color-picker/color-picker.css:43 (0.65rem)
const FONT_SIZE_INPUT: f32 = 12.0; // scratch-paint components/forms/input.css:17, components/paint-editor/paint-editor.css:179 (0.75rem)
const FONT_SIZE_DROPDOWN: f32 = 12.8; // scratch-paint components/font-dropdown/font-dropdown.css:33 (.8rem)
const FONT_SIZE_MENU_ITEM: f32 = 16.0; // scratch-paint components/font-dropdown/font-dropdown.css:42 (1rem)
const CARET: Icon = asset!("dropdown/dropdown-caret.svg");
const UNDO: Icon = asset!("fixed-tools/icons/undo.svg");
const REDO: Icon = asset!("fixed-tools/icons/redo.svg");
const TRANSPARENT: Icon = asset!("color-button/no-fill.svg");

fn show_tool_labels() -> bool {
    // scratch-paint lib/hide-label.js:1-30
    !matches!(
        rw_i18n::locale_code(),
        "ab" | "ca"
            | "cy"
            | "de"
            | "et"
            | "el"
            | "ga"
            | "gd"
            | "gl"
            | "mi"
            | "nl"
            | "ja"
            | "ja-Hira"
            | "nb"
            | "nn"
            | "rap"
            | "th"
            | "sr"
            | "sk"
            | "sl"
            | "fi"
            | "sv"
            | "sw"
            | "vi"
            | "tr"
            | "uk"
    )
}

pub(crate) fn format_canvas_height_delta() -> f32 {
    if show_tool_labels() {
        (LABELED_HEIGHT + LABELED_RULE_OFFSET) - (COMPACT_FIXED_ROW_HEIGHT + COMPACT_RULE_OFFSET)
    } else {
        0.0
    }
}

pub(crate) fn name_id() -> Id {
    Id::unique("paint-costume-name")
}

#[derive(Clone, Copy)]
struct Icon {
    name: &'static str,
    svg: &'static str,
}

impl Icon {
    fn paint(self, ui: &Ui, rect: Rect, accent: Option<Color32>, alpha: u8) {
        self.paint_ex(ui, rect, accent, alpha, false);
    }

    fn paint_themed(self, ui: &Ui, rect: Rect, accent: Option<Color32>, alpha: u8, theme: &Theme) {
        self.paint_ex_themed(ui, rect, accent, alpha, false, theme);
    }

    fn paint_ex(self, ui: &Ui, rect: Rect, accent: Option<Color32>, alpha: u8, flip_x: bool) {
        self.paint_with_dark(ui, rect, accent, alpha, flip_x, None);
    }

    fn paint_ex_themed(
        self,
        ui: &Ui,
        rect: Rect,
        accent: Option<Color32>,
        alpha: u8,
        flip_x: bool,
        theme: &Theme,
    ) {
        self.paint_with_dark(ui, rect, accent, alpha, flip_x, Some(theme));
    }

    fn paint_with_dark(
        self,
        ui: &Ui,
        rect: Rect,
        accent: Option<Color32>,
        alpha: u8,
        flip_x: bool,
        theme: Option<&Theme>,
    ) {
        let (uri, bytes) = cached_icon_source(self, accent, theme);
        let source = egui::Image::from_bytes(uri, bytes);
        let image = source
            .tint(Color32::from_white_alpha(alpha))
            .show_loading_spinner(false);
        let image = if flip_x {
            image.uv(Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0)))
        } else {
            image
        };
        image.paint_at(ui, rect);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct IconCacheKey {
    name: &'static str,
    variant: u8,
    rgb: [u8; 3],
}

fn cached_icon_source(
    icon: Icon,
    accent: Option<Color32>,
    theme: Option<&Theme>,
) -> (&'static str, egui::load::Bytes) {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<IconCacheKey, (&'static str, Option<Arc<[u8]>>)>>> =
        OnceLock::new();

    let (variant, rgb) = if let Some(accent) = accent {
        let [r, g, b, _] = accent.to_srgba_unmultiplied();
        (1, [r, g, b])
    } else if let Some(theme) = theme.filter(|t| t.mode == rw_theme::Mode::Dark) {
        let [r, g, b, _] = theme
            .apply_paint_filter_icon_gray(Color32::from_rgb(0x57, 0x5E, 0x75))
            .to_srgba_unmultiplied();
        (2, [r, g, b])
    } else {
        (0, [0, 0, 0])
    };
    let key = IconCacheKey {
        name: icon.name,
        variant,
        rgb,
    };
    let mut map = CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    if let Some(&(uri, ref bytes)) = map.get(&key) {
        let out = match bytes {
            Some(shared) => egui::load::Bytes::Shared(Arc::clone(shared)),
            None => egui::load::Bytes::Static(icon.svg.as_bytes()),
        };
        return (uri, out);
    }
    let (uri_string, shared): (String, Option<Arc<[u8]>>) = match variant {
        1 => {
            let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let hex = color_hex(color);
            let replaced = if color == Color32::WHITE {
                icon.svg
                    .replace("#575E75", "#FFFFFF")
                    .replace("#575e75", "#FFFFFF")
            } else {
                icon.svg.replace("#855CD6", &hex).replace("#855cd6", &hex)
            };
            (
                // URI に `#` を入れると以降がフラグメント扱いになり、拡張子で SVG と判定されなくなる。
                format!(
                    "bytes://rw-paint/{}/{}",
                    hex.trim_start_matches('#'),
                    icon.name
                ),
                Some(Arc::from(replaced.into_bytes())),
            )
        }
        2 => {
            let dark_gray = color_hex(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            let replaced = icon
                .svg
                .replace("#575E75", &dark_gray)
                .replace("#575e75", &dark_gray);
            (
                format!("bytes://rw-paint/dark/{}", icon.name),
                Some(Arc::from(replaced.into_bytes())),
            )
        }
        _ => (format!("bytes://rw-paint/{}", icon.name), None),
    };
    let uri: &'static str = Box::leak(uri_string.into_boxed_str());
    let out = match &shared {
        Some(arc) => egui::load::Bytes::Shared(Arc::clone(arc)),
        None => egui::load::Bytes::Static(icon.svg.as_bytes()),
    };
    map.insert(key, (uri, shared));
    (uri, out)
}

/// Direction-aware horizontal cursor for LTR / RTL toolbar rows.
struct RowCursor {
    rtl: bool,
    x: f32,
}

impl RowCursor {
    fn new(row: Rect, rtl: bool) -> Self {
        Self {
            rtl,
            x: if rtl { row.right() } else { row.left() },
        }
    }

    fn take(&mut self, width: f32) -> f32 {
        if self.rtl {
            self.x -= width;
            self.x
        } else {
            let left = self.x;
            self.x += width;
            left
        }
    }

    fn skip(&mut self, gap: f32) {
        if self.rtl {
            self.x -= gap;
        } else {
            self.x += gap;
        }
    }

    fn remaining(&self, row: Rect) -> f32 {
        if self.rtl {
            self.x - row.left()
        } else {
            row.right() - self.x
        }
    }
}

pub(crate) fn show(
    editor: &mut Editor,
    ui: &mut Ui,
    theme: &Theme,
    addons: Option<(
        &rw_addons::SettingsStore,
        &mut rw_addons::paint::PaintAddons,
    )>,
) {
    let area = ui.available_rect_before_wrap();
    if area.width() <= 1.0 || area.height() <= 0.0 {
        return;
    }
    let rtl = rw_i18n::is_rtl();
    ui.allocate_rect(area, Sense::hover());
    // Preserve the 1px detail-area border painted by rw-gui::asset_list.
    let content = if rtl {
        Rect::from_min_max(area.min, pos2(area.right() - 1.0, area.bottom()))
    } else {
        Rect::from_min_max(pos2(area.left() + 1.0, area.top()), area.max)
    };
    // `.detail-area` has no background of its own (scratch-gui
    // components/asset-panel/asset-panel.css:26-37); the white comes from `.wrapper`, whose
    // 8px `border-radius` and translucent border live here. A square fill over `content` erases
    // the wrapper's border arc on the stage-facing side, so the fill follows the wrapper's inner
    // radius (8 - 1px border = 7px) and stays square everywhere else, exactly like the CSS box.
    // The detail pane sits on the physical side `!rtl`.
    let corners = match rw_addons::Addons::settings_for(ui.ctx()) {
        Some(settings) => {
            let [nw, ne, sw, se] = settings.editor_panel_content_radius(
                rtl,
                rw_addons::Addons::stage_hidden_for(ui.ctx()),
                !rtl,
            );
            egui::CornerRadius { nw, ne, sw, se }
        }
        None => {
            let (left, right) = if rtl { (7, 0) } else { (0, 7) };
            egui::CornerRadius {
                nw: left,
                ne: right,
                sw: left,
                se: right,
            }
        }
    };
    ui.painter().rect_filled(content, corners, theme.ui_white);

    let pad = metrics::paint_editor_horizontal_padding(content.width());
    let min_editor_width = metrics::PAINT_CANVAS_ROW_MIN_WIDTH + 2.0 * pad;
    if content.width() < min_editor_width {
        let mut outer = ui.new_child(egui::UiBuilder::new().max_rect(content));
        outer.set_clip_rect(content);
        egui::ScrollArea::horizontal()
            .id_salt(("paint-editor-hscroll", rtl))
            .stick_to_right(rtl)
            .auto_shrink([false, false])
            .show(&mut outer, |ui| {
                let (rect, _) = ui
                    .allocate_exact_size(vec2(min_editor_width, content.height()), Sense::hover());
                show_inner(
                    editor,
                    ui,
                    rect,
                    rect.intersect(ui.clip_rect()),
                    theme,
                    addons,
                    rtl,
                );
            });
    } else {
        show_inner(editor, ui, content, content, theme, addons, rtl);
    }
}

fn show_inner(
    editor: &mut Editor,
    ui: &mut Ui,
    content: Rect,
    clip: Rect,
    theme: &Theme,
    mut addons: Option<(
        &rw_addons::SettingsStore,
        &mut rw_addons::paint::PaintAddons,
    )>,
    rtl: bool,
) {
    let wide_modes = content.width() > metrics::PAINT_EDITOR_LAYOUT_BREAKPOINT;
    let wide_fixed = content.width() >= FULL_SIZE_EDITOR_MIN_WIDTH;
    let pad = metrics::paint_editor_horizontal_padding(content.width());
    let editor_rect = content.shrink2(vec2(pad, 3.0 * GRID_UNIT));
    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(editor_rect));
    body.set_clip_rect(clip);
    body.spacing_mut().item_spacing = Vec2::ZERO;
    let show_labels = show_tool_labels();
    let compact_fixed = editor.document.is_bitmap() || !show_labels;
    let fixed_height = if compact_fixed {
        COMPACT_FIXED_ROW_HEIGHT
    } else if rtl && wide_fixed {
        rtl_fixed_tool_height(ui.ctx(), editor_rect.width())
    } else {
        LABELED_HEIGHT
    };
    let first = Rect::from_min_size(editor_rect.min, vec2(editor_rect.width(), fixed_height));
    // scratch-paint components/paint-editor/paint-editor.css:33 (.row + .row margin-top: calc(2 * $grid-unit) = 8px)
    let second = Rect::from_min_size(
        first.left_bottom() + vec2(0.0, 2.0 * GRID_UNIT),
        vec2(editor_rect.width(), OPTIONS_HEIGHT),
    );
    // scratch-paint components/paint-editor/paint-editor.css:20-21 (padding-bottom: 8px + 1px dashed border)
    //
    // The reference's editor content starts half a pixel above the integer CSS box (its rows, input
    // borders and canvas all land on the lower device pixel), and Chromium snaps the 1px border to the
    // row containing its top edge. In vector mode that puts the dashed border on row 214 and the canvas
    // container on rows 235..633 (`tools/pixeldiff/reference/costumes-vector/reference.png`); painting
    // it a pixel lower shifted the whole tool column down 1px and shortened the paper view from the
    // reference's 465x395 to 465x394, which moved the fitted zoom off 1.11839 (the reference's 8.9471px
    // checkerboard tile) to 1.11556. The compact 33.1875px row (bitmap or vector with hidden
    // labels) places the border on row 202 in the English bitmap reference capture.
    let rule_offset = if compact_fixed {
        COMPACT_RULE_OFFSET
    } else {
        LABELED_RULE_OFFSET
    };
    let rule_y = second.bottom() + 2.0 * GRID_UNIT + rule_offset;
    fixed(
        editor,
        &mut body,
        first,
        theme,
        wide_fixed,
        rtl,
        show_labels,
    );
    options(
        editor,
        &mut body,
        second,
        theme,
        wide_modes,
        rtl,
        show_labels,
    );
    dashed(
        body.painter(),
        pos2(editor_rect.left(), rule_y),
        pos2(editor_rect.right(), rule_y),
        theme,
    );
    // scratch-paint components/paint-editor/paint-editor.css:28 (.top-align-row padding-top: calc(5 * $grid-unit) = 20px)
    let y = rule_y + 5.0 * GRID_UNIT + 0.5;
    let tools = if wide_modes {
        MODE_SELECTOR_WIDE
    } else {
        MODE_SELECTOR_COMPACT
    };
    // scratch-paint components/paint-editor/paint-editor.css:128-129,204-205 (wide 2*$grid-unit = 8px, narrow $grid-unit = 4px)
    let gap = if wide_modes {
        2.0 * GRID_UNIT
    } else {
        GRID_UNIT
    };
    let modes_x = if rtl {
        editor_rect.right() - tools
    } else {
        editor_rect.left()
    };
    modes(editor, &body, pos2(modes_x, y), theme, wide_modes, rtl);

    let (left, right) = if rtl {
        let l = editor_rect.left() + gap;
        let r = (editor_rect.right() - tools - gap).max(l + 1.0);
        (l, r)
    } else {
        let l = editor_rect.left() + tools + gap;
        let r = (editor_rect.right() - gap).max(l + 1.0);
        (l, r)
    };
    // scratch-paint components/paint-editor/paint-editor.css:168-169 (.canvas-controls height: 36px + margin-top: 4px = 40px)
    let controls_total_h = CANVAS_CONTROLS_HEIGHT + GRID_UNIT;
    let bottom = (editor_rect.bottom() - controls_total_h).max(y + 1.0);
    let canvas_rect = Rect::from_min_max(pos2(left, y), pos2(right, bottom));
    if canvas_rect.width() > 3.0 {
        let controls = Rect::from_min_max(
            pos2(left, bottom + GRID_UNIT),
            pos2(right, bottom + controls_total_h),
        );
        let snap_on = addons
            .as_ref()
            .is_some_and(|(settings, _)| settings.enabled("paint-snap"));
        let onion_on = addons
            .as_ref()
            .is_some_and(|(settings, _)| settings.enabled("onion-skinning"));
        // scratch-gui addons/api.js:378-390 inserts each addon group as a `.button-group`
        // (`margin-left: 8px`, scratch-paint components/button-group/button-group.css:5-6) into
        // the row-reverse wrapper next to the zoom controls.
        let addon_count = usize::from(snap_on) + usize::from(onion_on);
        let addon_reserve_w = if addon_count > 0 {
            addon_count as f32
                * (rw_addons::paint::ADDON_GROUP_WIDTH + rw_addons::paint::ADDON_GROUP_GAP)
                + rw_addons::paint::ADDON_GROUP_GAP
        } else {
            0.0
        };
        canvas_controls(editor, &body, controls, theme, rtl, addon_reserve_w);

        // Stack `paint-snap` (order 2) and `onion-skinning` (order 1) in the
        // `.sa-paintEditorZoomControls-wrapper` row-reverse container so they sit immediately
        // left of the zoom controls (addons/api.js:378-390, paint-snap ui.js:299-303,
        // onion-skinning userscript.js:790-794). Each slot is one `.button-group`: the group
        // plus its 8px leading margin.
        let slot_w = rw_addons::paint::ADDON_GROUP_WIDTH + rw_addons::paint::ADDON_GROUP_GAP;
        let slot_h = rw_addons::paint::ADDON_GROUP_HEIGHT;
        // `canvas_controls` right-aligns the zoom `InputGroup` flush with the row's right edge;
        // measured live in the Reference at 1280x720 it is 146.75px wide (theme group 33.1875px
        // + 8px + zoom group 97.5625px + 8px, scratch-paint
        // components/paint-editor/paint-editor.css:51-86,
        // components/button-group/button-group.css:5-6).
        let zoom_input_w = 4.0 * SMALL_BUTTON + 1.0 + 2.0 * 2.0 * GRID_UNIT + 1.0;
        let mut addon_edge = if rtl {
            controls.left() + zoom_input_w
        } else {
            controls.right() - zoom_input_w
        };
        if let Some((settings, tools)) = addons.as_mut() {
            // In the row-reverse wrapper `order` 1 (onion-skinning) sits closer to the zoom
            // controls than `order` 2 (paint-snap).
            if onion_on {
                let x = if rtl { addon_edge } else { addon_edge - slot_w };
                tools.show_onion_controls(
                    &mut body,
                    Rect::from_min_size(pos2(x, controls.top()), vec2(slot_w, slot_h)),
                    settings,
                    theme,
                    rtl,
                );
                addon_edge = if rtl { x + slot_w } else { x };
            }
            if snap_on {
                let x = if rtl { addon_edge } else { addon_edge - slot_w };
                tools.show_snap_controls(
                    &mut body,
                    Rect::from_min_size(pos2(x, controls.top()), vec2(slot_w, slot_h)),
                    settings,
                    theme,
                    rtl,
                );
            }
        }
        canvas::show(editor, &mut body, canvas_rect, theme);
    }
}

struct ButtonSpec {
    icon: Icon,
    label: String,
    enabled: bool,
    selected: bool,
    flip_x: bool,
}

impl ButtonSpec {
    fn new(icon: Icon, label: impl Into<String>) -> Self {
        Self {
            icon,
            label: label.into(),
            enabled: true,
            selected: false,
            flip_x: false,
        }
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn flip_x(mut self, flip: bool) -> Self {
        self.flip_x = flip;
        self
    }
}

fn button(ui: &Ui, rect: Rect, spec: &ButtonSpec, theme: &Theme) -> Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("paint-control", spec.icon.name)),
        if spec.enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if highlighted(spec, &response) {
        ui.painter()
            .rect_filled(rect, BORDER_RADIUS, theme.looks_transparent);
    }
    if spec.enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// scratch-paint components/button/button.css:8-13 (`.button:active` and `.highlighted.button`
/// both set `background-color: $looks-transparent`) and components/button/button.css:18-20
/// (`.mod-disabled:active` keeps `background: none`).
fn highlighted(spec: &ButtonSpec, response: &Response) -> bool {
    spec.selected || (spec.enabled && response.is_pointer_button_down_on())
}

/// Tooltip over the icon only, as `LabeledIconButton` sets `title` on its `<img>` rather than on
/// the surrounding `<button>` (scratch-paint
/// components/labeled-icon-button/labeled-icon-button.jsx:28-35). Upstream therefore shows it only
/// while the pointer is over the 24x24 icon, not over the label or the button padding.
fn icon_tooltip(ui: &Ui, icon: Rect, name: &str, label: &str) {
    let id = ui.scope_id().with((
        "paint-icon-tooltip",
        name,
        icon.min.x.to_bits(),
        icon.min.y.to_bits(),
    ));
    ui.interact(icon, id, Sense::hover()).on_hover_text(label);
}

/// The backdrop for an opaque caption tile (see `paint_opaque_aligned`).
///
/// The reference draws the caption straight onto the button's background, which is
/// `$looks-transparent` over the panel while pressed/highlighted
/// (scratch-paint components/button/button.css:8-13, components/labeled-icon-button/labeled-icon-button.css:6-7).
/// Painting the tile with plain `$ui-white` instead left an opaque rectangle (white in Light,
/// `#111111` in Dark) inside the pressed button.
fn caption_background(theme: &Theme, highlight: bool) -> Color32 {
    if highlight {
        composite_over(theme.looks_transparent, theme.ui_white)
    } else {
        theme.ui_white
    }
}

fn group(
    ui: &Ui,
    start: Pos2,
    buttons: &[ButtonSpec],
    theme: &Theme,
    recolor: bool,
) -> Option<usize> {
    let mut clicked = None;
    let height = SMALL_BUTTON + 1.0;
    let mut cursor_x = start.x;
    for (index, spec) in buttons.iter().enumerate() {
        let is_first = index == 0;
        let is_last = index + 1 == buttons.len();
        let width = if is_first {
            SMALL_BUTTON + 1.0
        } else {
            SMALL_BUTTON
        };
        let rect = Rect::from_min_size(pos2(cursor_x, start.y), vec2(width, height));
        // Undo/redo (scratch-paint components/fixed-tools/fixed-tools.jsx:118-160) and the zoom /
        // theme controls (components/paint-editor/paint-editor.jsx:272-311) are plain
        // `<Button>`s whose `<img>` carries only an `alt`: upstream shows no `title` tooltip.
        let response = button(ui, rect, spec, theme);
        let border_alpha = if spec.enabled { 1.0 } else { 0.5 };
        let border = Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(border_alpha));
        let corner = CornerRadius {
            nw: if is_first { 4 } else { 0 },
            sw: if is_first { 4 } else { 0 },
            ne: if is_last { 4 } else { 0 },
            se: if is_last { 4 } else { 0 },
        };
        if is_first && is_last {
            ui.painter()
                .rect_stroke(rect, corner, border, StrokeKind::Inside);
        } else {
            let x1 = rect.right() - 0.5;
            let y0 = rect.top() + 0.5;
            let y1 = rect.bottom() - 0.5;
            if is_first {
                let left_clip = Rect::from_min_max(
                    pos2(rect.left(), rect.top()),
                    pos2(rect.right() - 1.0, rect.bottom()),
                );
                ui.painter().with_clip_rect(left_clip).rect_stroke(
                    rect,
                    corner,
                    border,
                    StrokeKind::Inside,
                );
                let next_enabled = buttons.get(index + 1).is_some_and(|next| next.enabled);
                let div_alpha = if spec.enabled || next_enabled {
                    1.0
                } else {
                    0.5
                };
                ui.painter().line_segment(
                    [pos2(x1, rect.top()), pos2(x1, rect.bottom())],
                    Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(div_alpha)),
                );
            } else if is_last {
                let right_clip = Rect::from_min_max(
                    pos2(rect.left() + 1.0, rect.top()),
                    pos2(rect.right(), rect.bottom()),
                );
                ui.painter().with_clip_rect(right_clip).rect_stroke(
                    rect,
                    corner,
                    border,
                    StrokeKind::Inside,
                );
                ui.painter()
                    .line_segment([pos2(rect.left(), y0), pos2(rect.left() + 1.0, y0)], border);
                ui.painter()
                    .line_segment([pos2(rect.left(), y1), pos2(rect.left() + 1.0, y1)], border);
            } else {
                ui.painter()
                    .line_segment([pos2(rect.left(), y0), pos2(rect.right(), y0)], border);
                ui.painter()
                    .line_segment([pos2(rect.left(), y1), pos2(rect.right(), y1)], border);
                let next_enabled = buttons.get(index + 1).is_some_and(|next| next.enabled);
                let div_alpha = if spec.enabled || next_enabled {
                    1.0
                } else {
                    0.5
                };
                ui.painter().line_segment(
                    [pos2(x1, rect.top()), pos2(x1, rect.bottom())],
                    Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(div_alpha)),
                );
            }
        }
        // scratch-paint components/paint-editor/paint-editor.css:55,105-106 (padding: .35rem = 5.6px; +1px left border on first button)
        let icon_left = rect.left() + if is_first { 6.59375 } else { 5.59375 };
        spec.icon.paint_ex_themed(
            ui,
            Rect::from_min_size(
                pos2(icon_left, rect.center().y - SMALL_BUTTON_ICON / 2.0),
                Vec2::splat(SMALL_BUTTON_ICON),
            ),
            recolor.then_some(theme.looks_secondary),
            if spec.enabled {
                255
            } else {
                DISABLED_BUTTON_ALPHA
            },
            spec.flip_x,
            theme,
        );
        if response.clicked() && spec.enabled {
            clicked = Some(index);
        }
        cursor_x += width;
    }
    clicked
}

fn labeled_width(ui: &Ui, label: &str, show_label: bool) -> f32 {
    // scratch-paint components/labeled-icon-button/labeled-icon-button.css:10,13,32 (padding-x .325rem*2 = 10.4px, min-width: 3rem = 48px, font-size: .625rem = 10px)
    if show_label {
        let style = TextStyle::gui(FONT_SIZE_LABEL).line_height(12.0);
        (text::measure(ui.ctx(), label, style).x + 10.4).max(48.0)
    } else {
        48.0
    }
}

fn labeled_fitted(
    ui: &Ui,
    start: Pos2,
    spec: &ButtonSpec,
    theme: &Theme,
    recolor: bool,
    show_label: bool,
    max_width: Option<f32>,
) -> bool {
    let single_style = TextStyle::gui(10.0).line_height(12.0);
    let natural = labeled_width(ui, &spec.label, show_label);
    let width = max_width.map_or(natural, |limit| natural.min(limit.max(36.0)));
    // scratch-paint components/labeled-icon-button/labeled-icon-button.jsx:29-36
    let height = if show_label {
        LABELED_HEIGHT
    } else {
        ICON_ONLY_HEIGHT
    };
    let rect = Rect::from_min_size(
        start + vec2(0.0, (LABELED_HEIGHT - height) / 2.0),
        vec2(width, height),
    );
    let response = button(ui, rect, spec, theme);
    let mut icon_rect =
        Rect::from_center_size(pos2(rect.center().x, rect.top() + 16.0), Vec2::splat(24.0));
    let alpha = if spec.enabled { 255 } else { 128 };
    let text_color = chrome_label_color(theme).gamma_multiply(f32::from(alpha) / 255.0);
    let caption_bg = caption_background(theme, highlighted(spec, &response));
    if show_label && max_width.is_some() && natural > width + 0.5 {
        // Fit multi-word non-English labels onto up to 2 compact centered lines without clipping.
        let inner_w = (width - 4.0).max(20.0);
        let compact_style = TextStyle::gui(9.5).line_height(10.5);
        let mut layout = text::layout(
            ui.ctx(),
            &spec.label,
            compact_style,
            Overflow::Wrap(inner_w),
        );
        if layout.lines.len() > 2 {
            // Fall back to 2nd line ellipsized so it stays cleanly inside the 46px button height.
            let joined = layout.lines[1..]
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let second = text::layout(
                ui.ctx(),
                &joined,
                compact_style,
                Overflow::Ellipsis(inner_w),
            );
            layout.lines.truncate(1);
            if let Some(line) = second.lines.into_iter().next() {
                layout.lines.push(line);
            }
        }
        let icon_y = if layout.lines.len() > 1 { 13.0 } else { 16.0 };
        icon_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + icon_y),
            Vec2::splat(22.0),
        );
        spec.icon.paint_ex_themed(
            ui,
            icon_rect,
            recolor.then_some(theme.looks_secondary),
            alpha,
            spec.flip_x,
            theme,
        );
        let painter = ui.painter().with_clip_rect(rect);
        let mut line_y = if layout.lines.len() > 1 {
            rect.top() + 25.0
        } else {
            rect.top() + 30.0
        };
        for line in &layout.lines {
            let lx = rect.center().x - line.width / 2.0;
            text::paint_baseline(
                &painter,
                pos2(lx, line_y + line.baseline),
                &line.text,
                compact_style,
                text_color,
            );
            line_y += line.height;
        }
    } else {
        // scratch-paint components/labeled-icon-button/labeled-icon-button.css:10,19-20,31-32 (pad-top 4px + icon 24px + margin-top 2px + 10px label)
        spec.icon.paint_ex_themed(
            ui,
            icon_rect,
            recolor.then_some(theme.looks_secondary),
            alpha,
            spec.flip_x,
            theme,
        );
        if show_label {
            paint_opaque_aligned(
                ui,
                pos2(rect.center().x, rect.top() + 36.0),
                Align2::CENTER_CENTER,
                &spec.label,
                single_style,
                text_color,
                caption_bg,
            );
        }
    }
    icon_tooltip(ui, icon_rect, spec.icon.name, &spec.label);
    response.clicked() && spec.enabled
}

fn more_button_width(ui: &Ui, label: &str) -> f32 {
    // scratch-paint components/dropdown/dropdown.css:6-27 (padding .5rem*2 + caret .5rem + margin .5rem + borders)
    (text::measure(ui.ctx(), label, TextStyle::gui(FONT_SIZE_DROPDOWN)).x + 36.0).max(65.0)
}

// scratch-paint fixed-tools.jsx:163-219 and input-group.css:9-14.
const FIXED_GROUP_GAP: f32 = 17.0;
// scratch-paint labeled-icon-button.css:10-13,19-20,31-32.
const FIXED_TOOL_PADDING_X: f32 = 0.325 * 16.0;
const FIXED_TOOL_MIN_WIDTH: f32 = 3.0 * 16.0;
const FIXED_TOOL_CHROME_HEIGHT: f32 = 2.0 * GRID_UNIT + 24.0 + 0.125 * 16.0;

fn fixed_vector_tools() -> [(u8, Icon, String, Action); 6] {
    [
        (
            0,
            asset!("fixed-tools/icons/group.svg"),
            t("paint.paintEditor.group", "Group"),
            Action::Group,
        ),
        (
            0,
            asset!("fixed-tools/icons/ungroup.svg"),
            t("paint.paintEditor.ungroup", "Ungroup"),
            Action::Ungroup,
        ),
        (
            1,
            asset!("fixed-tools/icons/send-forward.svg"),
            t("paint.paintEditor.forward", "Forward"),
            Action::Order {
                forward: true,
                end: false,
            },
        ),
        (
            1,
            asset!("fixed-tools/icons/send-backward.svg"),
            t("paint.paintEditor.backward", "Backward"),
            Action::Order {
                forward: false,
                end: false,
            },
        ),
        (
            2,
            asset!("fixed-tools/icons/send-front.svg"),
            t("paint.paintEditor.front", "Front"),
            Action::Order {
                forward: true,
                end: true,
            },
        ),
        (
            2,
            asset!("fixed-tools/icons/send-back.svg"),
            t("paint.paintEditor.back", "Back"),
            Action::Order {
                forward: false,
                end: true,
            },
        ),
    ]
}

fn fixed_prefix_width(ctx: &egui::Context) -> f32 {
    let title = t("paint.paintEditor.costume", "Costume");
    text::measure_width(ctx, &title, TextStyle::gui(FONT_SIZE_LABEL).bold())
        + 2.0 * GRID_UNIT
        + COSTUME_INPUT_WIDTH
        + 16.0
        + (SMALL_BUTTON * 2.0 + 1.0)
        + 8.0
}

fn fixed_tool_widths(ctx: &egui::Context, labels: &[&str; 6], row_width: f32) -> [f32; 6] {
    let style = TextStyle::gui(FONT_SIZE_LABEL);
    let preferred =
        labels.map(|label| text::measure_width(ctx, label, style) + 2.0 * FIXED_TOOL_PADDING_X);
    let available = row_width - fixed_prefix_width(ctx) - 2.0 * FIXED_GROUP_GAP;
    // A flex row shrinks each item in proportion to its base size, then freezes
    // items at min-width and redistributes the remaining deficit.
    let mut widths = preferred.map(|width| width.max(FIXED_TOOL_MIN_WIDTH));
    loop {
        let deficit = widths.iter().sum::<f32>() - available;
        let shrinkable = widths
            .iter()
            .zip(preferred)
            .filter(|(width, _)| **width > FIXED_TOOL_MIN_WIDTH)
            .map(|(_, base)| base)
            .sum::<f32>();
        if deficit <= 0.01 || shrinkable <= 0.0 {
            return widths;
        }
        let mut clamped = false;
        for (width, base) in widths.iter_mut().zip(preferred) {
            if *width > FIXED_TOOL_MIN_WIDTH {
                let next = *width - deficit * base / shrinkable;
                clamped |= next < FIXED_TOOL_MIN_WIDTH;
                *width = next.max(FIXED_TOOL_MIN_WIDTH);
            }
        }
        if !clamped {
            return widths;
        }
    }
}

/// Width of the localized fixed toolbar before flex shrinking. The adjacent
/// costume selector shares the shrink deficit of asset-panel's flex row.
pub fn rtl_vector_editor_preferred_width(ctx: &egui::Context) -> Option<f32> {
    let viewport = ctx.content_rect().width();
    if !rw_i18n::is_rtl() || viewport < FULL_SIZE_EDITOR_MIN_WIDTH || !show_tool_labels() {
        return None;
    }
    let preferred = fixed_vector_tools()
        .iter()
        .map(|(_, _, title, _)| {
            (text::measure_width(ctx, title, TextStyle::gui(FONT_SIZE_LABEL))
                + 2.0 * FIXED_TOOL_PADDING_X)
                .max(FIXED_TOOL_MIN_WIDTH)
        })
        .sum::<f32>();
    Some(
        fixed_prefix_width(ctx)
            + preferred
            + 2.0 * FIXED_GROUP_GAP
            + 2.0 * metrics::paint_editor_horizontal_padding(viewport),
    )
}

fn fixed_tool_label(ctx: &egui::Context, title: &str, width: f32) -> text::TextLayout {
    text::layout(
        ctx,
        title,
        TextStyle::gui(FONT_SIZE_LABEL),
        Overflow::WrapWord(width - 2.0 * FIXED_TOOL_PADDING_X),
    )
}

fn rtl_fixed_tool_height(ctx: &egui::Context, row_width: f32) -> f32 {
    let items = fixed_vector_tools();
    let labels = items.each_ref().map(|(_, _, title, _)| title.as_str());
    let widths = fixed_tool_widths(ctx, &labels, row_width);
    labels
        .iter()
        .zip(widths)
        .map(|(label, width)| FIXED_TOOL_CHROME_HEIGHT + fixed_tool_label(ctx, label, width).size.y)
        .fold(LABELED_HEIGHT, f32::max)
}

fn fixed(
    editor: &mut Editor,
    ui: &mut Ui,
    row: Rect,
    theme: &Theme,
    wide: bool,
    rtl: bool,
    show_labels: bool,
) {
    let mut cur = RowCursor::new(row, rtl);
    if wide {
        let title = t("paint.paintEditor.costume", "Costume");
        let w = text::measure(ui.ctx(), &title, TextStyle::gui(FONT_SIZE_LABEL).bold()).x;
        let x = cur.take(w);
        chrome_bold_label(ui, pos2(x, row.center().y), &title, FONT_SIZE_LABEL, theme);
        cur.skip(2.0 * GRID_UNIT); // scratch-paint components/forms/label.css:16,20 (calc(2 * $grid-unit))
    }
    let name_x = cur.take(COSTUME_INPUT_WIDTH);
    let name = Rect::from_min_size(
        pos2(name_x, row.center().y - INPUT_HEIGHT / 2.0),
        vec2(COSTUME_INPUT_WIDTH, INPUT_HEIGHT),
    );
    if editor.ready() {
        let id = name_id();
        input_frame(ui, name, id, theme, CornerRadius::same(INPUT_RADIUS));
        // scratch-paint components/forms/input.css:16-20 (opaque input background)
        input_text(
            ui,
            name,
            id,
            &mut editor.name,
            theme,
            Some(theme.input_background),
            TextStyle::gui(FONT_SIZE_INPUT).bold(),
            rtl,
        );
    }
    // scratch-paint components/input-group/input-group.css:10 (8px) + components/button-group/button-group.css:6 ($space = 8px) = 16px
    cur.skip(16.0);
    let undo = ButtonSpec::new(UNDO, t("paint.paintEditor.undo", "Undo"))
        .enabled(editor.can(Action::Undo))
        .flip_x(rtl);
    let redo = ButtonSpec::new(REDO, t("paint.paintEditor.redo", "Redo"))
        .enabled(editor.can(Action::Redo))
        .flip_x(rtl);
    let group_w = SMALL_BUTTON * 2.0 + 1.0;
    let group_x = cur.take(group_w);
    let ordered = if rtl { [redo, undo] } else { [undo, redo] };
    if let Some(index) = group(
        ui,
        pos2(group_x, row.center().y - (SMALL_BUTTON + 1.0) / 2.0),
        &ordered,
        theme,
        true,
    ) {
        let is_undo = if rtl { index == 1 } else { index == 0 };
        editor.action(if is_undo { Action::Undo } else { Action::Redo });
    }
    cur.skip(8.0);
    if editor.document.is_bitmap() {
        return;
    }

    let items = fixed_vector_tools();
    if rtl && wide && show_labels {
        let labels = items.each_ref().map(|(_, _, title, _)| title.as_str());
        let widths = fixed_tool_widths(ui.ctx(), &labels, row.width());
        for (i, ((_, icon, title, action), width)) in items.into_iter().zip(widths).enumerate() {
            if matches!(i, 2 | 4) {
                divider_cur(ui, row, &mut cur, theme);
            }
            let label = fixed_tool_label(ui.ctx(), &title, width);
            let height = FIXED_TOOL_CHROME_HEIGHT + label.size.y;
            let x = cur.take(width);
            let rect =
                Rect::from_min_size(pos2(x, row.center().y - height / 2.0), vec2(width, height));
            let enabled = editor.can(action);
            let spec = ButtonSpec::new(icon, title).enabled(enabled);
            let response = button(ui, rect, &spec, theme);
            let icon_rect =
                Rect::from_center_size(pos2(rect.center().x, rect.top() + 16.0), Vec2::splat(24.0));
            icon.paint_ex_themed(
                ui,
                icon_rect,
                Some(theme.looks_secondary),
                if enabled { 255 } else { 128 },
                false,
                theme,
            );
            icon_tooltip(ui, icon_rect, icon.name, &spec.label);
            let mut y = rect.top() + FIXED_TOOL_CHROME_HEIGHT - 4.0;
            let color = chrome_label_color(theme).gamma_multiply(if enabled { 1.0 } else { 0.5 });
            let background = caption_background(theme, highlighted(&spec, &response));
            for line in label.lines {
                paint_opaque_aligned(
                    ui,
                    pos2(rect.center().x, y + line.height / 2.0),
                    Align2::CENTER_CENTER,
                    &line.text,
                    label.style,
                    color,
                    background,
                );
                y += line.height;
            }
            if response.clicked() {
                editor.action(action);
            }
        }
        return;
    }

    // scratch-paint components/fixed-tools/fixed-tools.jsx:163-219
    let label_top = row.center().y - LABELED_HEIGHT / 2.0;
    let widths: Vec<f32> = items
        .iter()
        .map(|(_, _, title, _)| labeled_width(ui, title, show_labels))
        .collect();
    let total_all_w: f32 = widths.iter().sum::<f32>() + 17.0 * 2.0;

    if wide && total_all_w <= cur.remaining(row) {
        let mut prev_grp = None;
        for ((grp, icon, title, action), &w) in items.iter().zip(&widths) {
            if prev_grp.is_some_and(|pg| pg != *grp) {
                divider_cur(ui, row, &mut cur, theme);
            }
            let spec = ButtonSpec::new(*icon, title.clone()).enabled(editor.can(*action));
            let x = cur.take(w);
            if labeled_fitted(
                ui,
                pos2(x, label_top),
                &spec,
                theme,
                true,
                show_labels,
                None,
            ) {
                editor.action(*action);
            }
            prev_grp = Some(*grp);
        }
        return;
    }

    let more_label = t("paint.paintEditor.more", "More");
    let more_w = more_button_width(ui, &more_label);
    let mut overflow: Vec<(Icon, String, Action)> = Vec::new();
    let mut prev_grp: Option<u8> = None;
    let mut folding = false;

    for ((grp, icon, title, action), &w) in items.iter().zip(&widths) {
        if folding || (!wide && *grp == 2) {
            overflow.push((*icon, title.clone(), *action));
            folding = true;
            continue;
        }
        let need_div = prev_grp.is_some_and(|pg| pg != *grp);
        let div_w = if need_div { 17.0 } else { 0.0 };
        // Reserve room for trailing divider + measured "More" button so it never clips.
        if div_w + w + 17.0 + more_w <= cur.remaining(row) {
            if need_div {
                divider_cur(ui, row, &mut cur, theme);
            }
            let spec = ButtonSpec::new(*icon, title.clone()).enabled(editor.can(*action));
            let x = cur.take(w);
            if labeled_fitted(
                ui,
                pos2(x, label_top),
                &spec,
                theme,
                true,
                show_labels,
                None,
            ) {
                editor.action(*action);
            }
            prev_grp = Some(*grp);
        } else {
            overflow.push((*icon, title.clone(), *action));
            folding = true;
        }
    }

    if !overflow.is_empty() {
        if prev_grp.is_some() && cur.remaining(row) >= more_w + 17.0 {
            divider_cur(ui, row, &mut cur, theme);
        }
        let btn_w = more_w.min(cur.remaining(row).max(40.0));
        let more_x = cur.take(btn_w);
        let response = dropdown(
            ui,
            Rect::from_min_size(pos2(more_x, row.center().y - 16.0), vec2(btn_w, 32.0)),
            "paint-more",
            &more_label,
            theme,
            rtl,
        );
        let popup_w = overflow
            .iter()
            .map(|(_, title, _)| text::measure(ui.ctx(), title, TextStyle::gui(12.8)).x + 48.0)
            .fold(136.0_f32, f32::max);
        let shown = popup(&response, theme, false).show(|ui| {
            for (icon, title, action) in &overflow {
                if menu_row_sized(
                    ui,
                    title,
                    Some(*icon),
                    editor.can(*action),
                    theme,
                    TextStyle::gui(12.8),
                    popup_w,
                    rtl,
                ) {
                    editor.action(*action);
                }
            }
        });
        if shown.is_some() {
            editor.popover_open = true;
        }
    }
}

fn options(
    editor: &mut Editor,
    ui: &mut Ui,
    row: Rect,
    theme: &Theme,
    wide: bool,
    rtl: bool,
    show_labels: bool,
) {
    let bitmap = editor.document.is_bitmap();
    // scratch-paint components/mode-tools/mode-tools.jsx:206-241 uses the locale list for
    // Copy/Paste/Delete and shows the two Flip labels only in English.
    let show_select_label = |index| {
        if index < 3 {
            show_labels
        } else {
            rw_i18n::locale_code() == "en"
        }
    };
    // Measure mode tools up-front so long locales can switch Fill/Outline to stacked labels
    // rather than hard-clipping Flip Vertical or other trailing controls at 1280x720.
    let natural_mode_w = match editor.mode {
        Mode::Select => {
            let labels = [
                t("paint.modeTools.copy", "Copy"),
                t("paint.modeTools.paste", "Paste"),
                t("paint.modeTools.delete", "Delete"),
                t("paint.modeTools.flipHorizontal", "Flip Horizontal"),
                t("paint.modeTools.flipVertical", "Flip Vertical"),
            ];
            labels
                .iter()
                .enumerate()
                .map(|(index, label)| labeled_width(ui, label, show_select_label(index)))
                .sum::<f32>()
                + 21.0 * 2.0
        }
        Mode::Reshape => {
            let labels = [
                t("paint.modeTools.curved", "Curved"),
                t("paint.modeTools.pointed", "Pointed"),
                t("paint.modeTools.delete", "Delete"),
            ];
            labels
                .iter()
                .map(|label| labeled_width(ui, label, show_labels))
                .sum::<f32>()
                + 21.0
        }
        _ => 0.0,
    };
    let fill_w = text::measure(
        ui.ctx(),
        &t("paint.paintEditor.fill", "Fill"),
        TextStyle::gui(10.0).bold(),
    )
    .x;
    let stroke_w = text::measure(
        ui.ctx(),
        &t("paint.paintEditor.stroke", "Outline"),
        TextStyle::gui(10.0).bold(),
    )
    .x;
    let wide_colors_w = if bitmap {
        fill_w + 8.0 + 48.0 + 8.0 + 17.0
    } else {
        fill_w + 8.0 + 48.0 + 16.0 + stroke_w + 8.0 + 48.0 + 8.0 + 64.0 + 17.0
    };
    let wide_colors =
        wide && (natural_mode_w == 0.0 || wide_colors_w + natural_mode_w <= row.width());

    let mut cur = RowCursor::new(row, rtl);
    color_indicator(
        editor,
        ui,
        row,
        &mut cur,
        ColorField::Fill,
        wide_colors,
        theme,
        rtl,
    );
    if !bitmap {
        // Fill has mod-margin-after (8px) plus the adjacent InputGroup margin-left (8px).
        cur.skip(16.0);
        color_indicator(
            editor,
            ui,
            row,
            &mut cur,
            ColorField::Stroke,
            wide_colors,
            theme,
            rtl,
        );
        cur.skip(8.0);
        let nx = cur.take(INPUT_SMALL_RANGE_WIDTH);
        let rect = Rect::from_min_size(
            pos2(nx, field_y(row, wide_colors, false)),
            vec2(INPUT_SMALL_RANGE_WIDTH, INPUT_HEIGHT),
        );
        if let Some(width) = number(
            ui,
            rect,
            NumberField::Outline,
            editor.stroke_width,
            color_enabled(editor, ColorField::Stroke),
            theme,
        ) {
            editor.outline_width(width);
        }
    } else {
        // Bitmap fill still has mod-margin-after (8px) inside the dashed InputGroup.
        cur.skip(8.0);
    }
    if bitmap {
        bitmap_fill_divider(ui, row, &mut cur, theme);
    } else {
        divider_cur(ui, row, &mut cur, theme);
    }
    let center = row.center().y - 16.0;
    // scratch-paint components/mode-tools/mode-tools.css:5-9,28-32 centers the 2.85rem
    // button groups in the 3rem mode row. After the compact bitmap fixed row, the
    // fractional center puts the buttons one pixel lower in the bitmap raster rows.
    let labeled_top = row.top() + if bitmap { 2.0 } else { 1.0 };
    match editor.mode {
        Mode::Select => {
            let specs = [
                (
                    asset!("mode-tools/icons/copy.svg"),
                    t("paint.modeTools.copy", "Copy"),
                    Action::Copy,
                ),
                (
                    asset!("mode-tools/icons/paste.svg"),
                    t("paint.modeTools.paste", "Paste"),
                    Action::Paste,
                ),
                (
                    asset!("mode-tools/icons/delete.svg"),
                    t("paint.modeTools.delete", "Delete"),
                    Action::Delete,
                ),
                (
                    asset!("mode-tools/icons/flip-horizontal.svg"),
                    t("paint.modeTools.flipHorizontal", "Flip Horizontal"),
                    Action::Flip(true),
                ),
                (
                    asset!("mode-tools/icons/flip-vertical.svg"),
                    t("paint.modeTools.flipVertical", "Flip Vertical"),
                    Action::Flip(false),
                ),
            ];
            let natural_widths: Vec<f32> = specs
                .iter()
                .enumerate()
                .map(|(index, (_, label, _))| labeled_width(ui, label, show_select_label(index)))
                .collect();
            let sum_natural: f32 = natural_widths.iter().sum();
            let remaining = cur.remaining(row);
            let compact = sum_natural + 21.0 * 2.0 > remaining;
            let div_step = if compact { 9.0 } else { 21.0 };
            let avail_btns = (remaining - div_step * 2.0).max(1.0);
            let scale = if compact && sum_natural > avail_btns {
                avail_btns / sum_natural
            } else {
                1.0
            };
            for (index, ((icon, label, action), &nat_w)) in
                specs.into_iter().zip(&natural_widths).enumerate()
            {
                if index == 2 || index == 3 {
                    if compact {
                        compact_divider_cur(ui, row, &mut cur, theme);
                    } else {
                        mode_divider_cur(ui, row, &mut cur, theme);
                    }
                }
                let enabled = if matches!(action, Action::Copy | Action::Delete) {
                    editor.ready()
                } else {
                    editor.can(action)
                };
                let spec = ButtonSpec::new(icon, label).enabled(enabled);
                let limit = if compact {
                    Some((nat_w * scale).floor().max(40.0).min(cur.remaining(row)))
                } else {
                    None
                };
                let w = limit.map_or(nat_w, |l| nat_w.min(l.max(36.0)));
                let x = cur.take(w);
                if labeled_fitted(
                    ui,
                    pos2(x, labeled_top),
                    &spec,
                    theme,
                    true,
                    show_select_label(index),
                    limit,
                ) {
                    editor.action(action);
                }
            }
        }
        Mode::Reshape => {
            let specs = [
                (
                    asset!("mode-tools/icons/curved-point.svg"),
                    t("paint.modeTools.curved", "Curved"),
                    Action::Curve(true),
                ),
                (
                    asset!("mode-tools/icons/straight-point.svg"),
                    t("paint.modeTools.pointed", "Pointed"),
                    Action::Curve(false),
                ),
                (
                    asset!("mode-tools/icons/delete.svg"),
                    t("paint.modeTools.delete", "Delete"),
                    Action::Delete,
                ),
            ];
            let natural_widths: Vec<f32> = specs
                .iter()
                .map(|(_, label, _)| labeled_width(ui, label, show_labels))
                .collect();
            let sum_natural: f32 = natural_widths.iter().sum();
            let remaining = cur.remaining(row);
            let compact = sum_natural + 21.0 > remaining;
            let div_step = if compact { 9.0 } else { 21.0 };
            let avail_btns = (remaining - div_step).max(1.0);
            let scale = if compact && sum_natural > avail_btns {
                avail_btns / sum_natural
            } else {
                1.0
            };
            for ((icon, label, action), &nat_w) in specs.into_iter().zip(&natural_widths) {
                if matches!(action, Action::Delete) {
                    if compact {
                        compact_divider_cur(ui, row, &mut cur, theme);
                    } else {
                        mode_divider_cur(ui, row, &mut cur, theme);
                    }
                }
                let enabled = if matches!(action, Action::Delete) {
                    editor.ready()
                } else {
                    editor.can(action)
                };
                let spec = ButtonSpec::new(icon, label).enabled(enabled);
                let limit = if compact {
                    Some((nat_w * scale).floor().max(40.0).min(cur.remaining(row)))
                } else {
                    None
                };
                let w = limit.map_or(nat_w, |l| nat_w.min(l.max(36.0)));
                let x = cur.take(w);
                if labeled_fitted(
                    ui,
                    pos2(x, labeled_top),
                    &spec,
                    theme,
                    true,
                    show_labels,
                    limit,
                ) {
                    editor.action(action);
                }
            }
        }
        Mode::Brush | Mode::Eraser | Mode::Line if bitmap || editor.mode != Mode::Line => {
            let eraser = editor.mode == Mode::Eraser;
            let icon = tool_icon(editor.mode, bitmap);
            // scratch-paint components/mode-tools/mode-tools.css:11-15 (width/height: 2rem = 32px, margin-right: 8px)
            let icon_x = cur.take(32.0);
            icon.paint_themed(
                ui,
                Rect::from_min_size(pos2(icon_x, center - 1.5), Vec2::splat(32.0)),
                None,
                255,
                theme,
            );
            cur.skip(2.0 * GRID_UNIT);
            let num_x = cur.take(INPUT_SMALL_RANGE_WIDTH);
            let value = match (bitmap, eraser) {
                (false, false) => &mut editor.vector_brush,
                (false, true) => &mut editor.vector_eraser,
                (true, false) => &mut editor.bitmap_brush,
                (true, true) => &mut editor.bitmap_eraser,
            };
            if let Some(next) = number(
                ui,
                Rect::from_min_size(
                    pos2(num_x, center),
                    vec2(INPUT_SMALL_RANGE_WIDTH, INPUT_HEIGHT),
                ),
                NumberField::Brush,
                *value,
                true,
                theme,
            ) {
                *value = next;
            }
        }
        Mode::Rectangle | Mode::Oval if bitmap => {
            let outline = if editor.mode == Mode::Oval {
                asset!("bit-oval-mode/oval-outlined.svg")
            } else {
                asset!("bit-rect-mode/rectangle-outlined.svg")
            };
            for (icon, text, filled) in [
                (
                    tool_icon(editor.mode, true),
                    t("paint.modeTools.filled", "Filled"),
                    true,
                ),
                (outline, t("paint.modeTools.outlined", "Outlined"), false),
            ] {
                let spec = ButtonSpec::new(icon, text).selected(filled == editor.filled);
                let w = labeled_width(ui, &spec.label, true);
                let x = cur.take(w);
                let chosen =
                    labeled_fitted(ui, pos2(x, labeled_top), &spec, theme, false, true, None);
                cur.skip(8.0);
                if chosen {
                    editor.set_bitmap_filled(filled);
                }
            }
            if !editor.filled {
                let title = t("paint.modeTools.thickness", "Thickness");
                let w = text::measure(ui.ctx(), &title, TextStyle::gui(10.0)).x;
                let lx = cur.take(w);
                chrome_label(ui, pos2(lx, row.center().y), &title, 10.0, theme);
                cur.skip(8.0);
                let nx = cur.take(64.0);
                if let Some(next) = number(
                    ui,
                    Rect::from_min_size(pos2(nx, center), vec2(64.0, 32.0)),
                    NumberField::BitmapOutline,
                    editor.bitmap_brush,
                    true,
                    theme,
                ) {
                    editor.set_bitmap_brush_width(next);
                }
            }
        }
        Mode::Text => {
            let title = crate::fonts::display_name(&editor.font, &editor.project_fonts).to_owned();
            let button_style = costume_font_style(&editor.font, FONT_SIZE_DROPDOWN);
            let dd_x = cur.take(FONT_DROPDOWN_WIDTH);
            let dd_rect =
                Rect::from_min_size(pos2(dd_x, center), vec2(FONT_DROPDOWN_WIDTH, INPUT_HEIGHT));
            let response = dropdown_styled(
                ui,
                dd_rect,
                "paint-font",
                &title,
                button_style,
                theme,
                rtl,
                // scratch-paint components/font-dropdown/font-dropdown.css:37 (color: $text-primary)
                theme.text_primary,
            );
            let mut dropdown_bounds = dd_rect;
            let mut hovered_font: Option<String> = None;
            let mut open_fonts_modal = false;
            let shown = popup(&response, theme, false).show(|ui| {
                editor.begin_font_preview();
                let mut chosen = None;
                egui::ScrollArea::vertical()
                    .max_height(288.0)
                    .show(ui, |ui| {
                        for font in rw_theme::text::CostumeFont::ALL {
                            let label =
                                crate::fonts::display_name(font.name(), &editor.project_fonts);
                            let style = TextStyle::new(
                                rw_theme::text::Font::Costume(font),
                                FONT_SIZE_MENU_ITEM,
                            );
                            let (clicked, hovered) = font_menu_row(ui, label, theme, style, rtl);
                            if hovered {
                                hovered_font = Some(font.name().to_owned());
                            }
                            if clicked {
                                chosen = Some(font.name().to_owned());
                            }
                        }
                        for (label, family) in crate::fonts::CJK_FAMILIES {
                            let style = TextStyle::custom_family(family, FONT_SIZE_MENU_ITEM);
                            let (clicked, hovered) = font_menu_row(ui, label, theme, style, rtl);
                            if hovered {
                                hovered_font = Some(family.to_owned());
                            }
                            if clicked {
                                chosen = Some(family.to_owned());
                            }
                        }
                        for (name, family) in &editor.project_fonts.options {
                            let style = TextStyle::custom_family(family, FONT_SIZE_MENU_ITEM);
                            let (clicked, hovered) = font_menu_row(ui, name, theme, style, rtl);
                            if hovered {
                                hovered_font = Some(family.clone());
                            }
                            if clicked {
                                chosen = Some(family.clone());
                            }
                        }
                        // Divider + "Add more fonts" action (opens `tw-fonts-modal`).
                        let (sep, _) =
                            ui.allocate_exact_size(vec2(FONT_DROPDOWN_WIDTH, 1.0), Sense::hover());
                        ui.painter().hline(
                            sep.x_range(),
                            sep.center().y,
                            Stroke::new(1.0, theme.ui_black_transparent),
                        );
                        let add_label = t("paint.fontDropdown.addMore", "Add more fonts");
                        let (clicked, _) = font_menu_row(
                            ui,
                            &add_label,
                            theme,
                            TextStyle::gui(FONT_SIZE_DROPDOWN).bold(),
                            rtl,
                        );
                        if clicked {
                            open_fonts_modal = true;
                        }
                    });
                chosen
            });
            if let Some(popup_resp) = shown {
                dropdown_bounds = dropdown_bounds.union(popup_resp.response.rect);
                editor.font_dropdown_active = true;
                editor.popover_open = true;
                if open_fonts_modal {
                    editor.cancel_font_preview();
                    editor.open_fonts_modal = true;
                } else if let Some(font) = popup_resp.inner {
                    editor.commit_font(&font);
                } else if let Some(font) = hovered_font {
                    editor.preview_font(&font);
                }
            } else if editor.font_preview.is_some() {
                editor.cancel_font_preview();
            }
            editor.font_dropdown_rect = Some(dropdown_bounds);
        }
        _ => {}
    }
}

fn tool_icon(mode: Mode, bitmap: bool) -> Icon {
    match (mode, bitmap) {
        (Mode::Select, false) => asset!("select-mode/select.svg"),
        (Mode::Reshape, _) => asset!("reshape-mode/reshape.svg"),
        (Mode::Brush, false) => asset!("brush-mode/brush.svg"),
        (Mode::Eraser, false) => asset!("eraser-mode/eraser.svg"),
        (Mode::Fill, false) => asset!("fill-mode/fill.svg"),
        (Mode::Text, false) => asset!("text-mode/text.svg"),
        (Mode::Line, false) => asset!("line-mode/line.svg"),
        (Mode::Oval, false) => asset!("oval-mode/oval.svg"),
        (Mode::Rectangle, false) => asset!("rect-mode/rectangle.svg"),
        (Mode::Select, true) => asset!("bit-select-mode/marquee.svg"),
        (Mode::Brush, true) => asset!("bit-brush-mode/brush.svg"),
        (Mode::Eraser, true) => asset!("bit-eraser-mode/eraser.svg"),
        (Mode::Fill, true) => asset!("bit-fill-mode/fill.svg"),
        (Mode::Text, true) => asset!("bit-text-mode/text.svg"),
        (Mode::Line, true) => asset!("bit-line-mode/line.svg"),
        (Mode::Oval, true) => asset!("bit-oval-mode/oval.svg"),
        (Mode::Rectangle, true) => asset!("bit-rect-mode/rectangle.svg"),
    }
}

fn modes(editor: &mut Editor, ui: &Ui, start: Pos2, theme: &Theme, wide: bool, rtl: bool) {
    let bitmap = editor.document.is_bitmap();
    let order: &[Mode] = if bitmap {
        &[
            Mode::Brush,
            Mode::Line,
            Mode::Oval,
            Mode::Rectangle,
            Mode::Text,
            Mode::Fill,
            Mode::Eraser,
            Mode::Select,
        ]
    } else {
        &[
            Mode::Select,
            Mode::Reshape,
            Mode::Brush,
            Mode::Eraser,
            Mode::Fill,
            Mode::Text,
            Mode::Line,
            Mode::Oval,
            Mode::Rectangle,
        ]
    };
    let selector_width = if wide {
        MODE_SELECTOR_WIDE
    } else {
        MODE_SELECTOR_COMPACT
    };
    for (index, &mode) in order.iter().enumerate() {
        // scratch-paint components/tool-select-base/tool-select-base.css:9,14,28-29,42 & components/paint-editor/paint-editor.css:144,149
        // Wide: 4px margin + 40px button + justify-content: space-between in 120px -> cols at 4px and 76px, row stride 48px.
        // 埋め込みの狭い画面でも2列のままにし、列と行の間を詰める。
        let (column, row, stride, offset) = if wide {
            let col = index % 2;
            (
                if rtl { 1 - col } else { col },
                index / 2,
                MODE_BUTTON_SIZE + 2.0 * GRID_UNIT,
                GRID_UNIT,
            )
        } else {
            let col = index % 2;
            (
                if rtl { 1 - col } else { col },
                index / 2,
                MODE_BUTTON_SIZE + GRID_UNIT,
                GRID_UNIT,
            )
        };
        let x = start.x
            + if column == 0 {
                offset
            } else {
                selector_width - GRID_UNIT - MODE_BUTTON_SIZE
            };
        let rect = Rect::from_min_size(
            pos2(x, start.y + offset + row as f32 * stride),
            Vec2::splat(MODE_BUTTON_SIZE),
        );
        let icon = tool_icon(mode, bitmap);
        // scratch-paint components/tool-select-base/tool-select-base.jsx:10-14,25 puts the tooltip
        // on the tool button and appends the key binding in parentheses.
        let (text, keybinding) = match mode {
            Mode::Select => (t("paint.selectMode.select", "Select"), "S"),
            Mode::Reshape => (t("paint.reshapeMode.reshape", "Reshape"), "A"),
            Mode::Brush => (t("paint.brushMode.brush", "Brush"), "B"),
            Mode::Eraser => (t("paint.eraserMode.eraser", "Eraser"), "E"),
            Mode::Fill => (t("paint.fillMode.fill", "Fill"), "F"),
            Mode::Text => (t("paint.textMode.text", "Text"), "T"),
            Mode::Line => (t("paint.lineMode.line", "Line"), "L"),
            Mode::Oval => (t("paint.ovalMode.oval", "Circle"), "C"),
            Mode::Rectangle => (t("paint.rectMode.rect", "Rectangle"), "R"),
        };
        let title = format!("{text} ({keybinding})");
        let response = ui
            .interact(
                rect,
                ui.scope_id().with(("paint-mode", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(title);
        if response.clicked() {
            editor.set_mode(mode);
        }
        let selected = editor.mode == mode;
        if selected {
            ui.painter()
                .rect_filled(rect, BORDER_RADIUS, theme.looks_secondary);
        }
        icon.paint_themed(
            ui,
            rect.shrink(GRID_UNIT),
            selected.then_some(Color32::WHITE),
            255,
            theme,
        );
    }
}

fn canvas_controls(
    editor: &mut Editor,
    ui: &Ui,
    rect: Rect,
    theme: &Theme,
    rtl: bool,
    addon_reserve_w: f32,
) {
    let buttons = [
        ButtonSpec::new(
            asset!("paint-editor/icons/zoom-out.svg"),
            t("paint.paintEditor.zoomOut", "Zoom Out"),
        ),
        ButtonSpec::new(
            asset!("paint-editor/icons/zoom-reset.svg"),
            t("paint.paintEditor.zoomReset", "Zoom Reset"),
        ),
        ButtonSpec::new(
            asset!("paint-editor/icons/zoom-in.svg"),
            t("paint.paintEditor.zoomIn", "Zoom In"),
        ),
    ];
    let zoom_w = 3.0 * SMALL_BUTTON + 1.0;
    let zoom_x = if rtl {
        rect.left()
    } else {
        rect.right() - zoom_w
    };
    // scratch-gui addons/api.js:378-395 wraps the zoom controls and addon groups in a
    // row-reverse flex box of height calc(1.95rem + 2px), flush with the canvas controls' top.
    let y = if addon_reserve_w > 0.0 {
        rect.top()
    } else {
        rect.top() + (CANVAS_CONTROLS_HEIGHT - SMALL_BUTTON - 1.0) / 2.0
    };
    if let Some(index) = group(ui, pos2(zoom_x, y), &buttons, theme, false) {
        canvas::zoom(editor, index as i8 - 1);
    }
    let theme_button = ButtonSpec::new(
        asset!("paint-editor/icons/theme.svg"),
        t("paint.paintEditor.changeTheme", "Change theme"),
    );
    // scratch-paint components/button-group/button-group.css:6 (margin-left: $space = 8px)
    let theme_x = if rtl {
        zoom_x + zoom_w + 2.0 * GRID_UNIT
    } else {
        zoom_x - (2.0 * GRID_UNIT + 1.0) - SMALL_BUTTON
    };
    if group(ui, pos2(theme_x, y), &[theme_button], theme, false).is_some() {
        // scratch-paint containers/paint-editor.jsx:224-229 toggles between
        // the opposite canvas theme and the GUI default.
        editor.dark = if editor.dark.is_some() {
            None
        } else {
            Some(theme.mode != rw_theme::Mode::Dark)
        };
    }
    let icon = asset!("paint-editor/icons/bitmap.svg");
    let text = if editor.document.is_bitmap() {
        t("paint.paintEditor.vector", "Convert to Vector")
    } else {
        t("paint.paintEditor.bitmap", "Convert to Bitmap")
    };
    // scratch-paint components/paint-editor/paint-editor.css:173-191 (font-size: 12px bold,
    // line-height: 1.5rem, padding and icon margin: 8px) and paint-editor/icons/bitmap.svg:2 (20px).
    let style = TextStyle::gui(FONT_SIZE_INPUT).bold().line_height(24.0);
    let padding = 2.0 * GRID_UNIT;
    let icon_size = SMALL_BUTTON_ICON;
    let label_inset = padding + icon_size + padding;
    // Reserve the zoom controls (three buttons + the theme button and their 8px `.button-group`
    // margins, 146.75px) and any enabled bottom-row addon group so Convert never overlaps them
    // (scratch-paint components/paint-editor/paint-editor.css:51-86,
    // components/button-group/button-group.css:5-6).
    let right_reserved = (4.0 * SMALL_BUTTON + 1.0 + 2.0 * 2.0 * GRID_UNIT) + 8.0 + addon_reserve_w;
    let max_convert_w = (rect.width() - right_reserved).max(CANVAS_CONTROLS_HEIGHT);
    let chrome_width = label_inset + padding;
    let natural_convert_w = text::measure(ui.ctx(), &text, style).x + chrome_width;
    let convert_w = natural_convert_w.min(max_convert_w);
    let convert_x = if rtl {
        rect.right() - convert_w
    } else {
        rect.left()
    };
    let convert = Rect::from_min_size(
        pos2(convert_x, rect.top()),
        vec2(convert_w, CANVAS_CONTROLS_HEIGHT),
    );
    let response = button(
        ui,
        convert,
        &ButtonSpec::new(icon, &text).enabled(editor.ready()),
        theme,
    );
    // scratch-paint components/paint-editor/paint-editor.jsx:246-268: the Convert button is a plain
    // `<Button>` with an icon and a visible `<span>` label, no `title`, so upstream has no tooltip.
    ui.painter()
        .rect_filled(convert, BITMAP_BUTTON_RADIUS, theme.looks_secondary);
    let icon_inset = padding + icon_size / 2.0;
    let icon_x = if rtl {
        convert.right() - icon_inset
    } else {
        convert.left() + icon_inset
    };
    icon.paint(
        ui,
        Rect::from_center_size(pos2(icon_x, convert.center().y), Vec2::splat(icon_size)),
        None,
        255,
    );
    let label_max_w = convert_w - chrome_width;
    if label_max_w >= padding {
        let layout = text::layout(ui.ctx(), &text, style, Overflow::Ellipsis(label_max_w));
        let x = if rtl {
            convert.right() - label_inset - layout.size.x
        } else {
            convert.left() + label_inset
        };
        // The flex item's line box starts after the top padding even though the 24px
        // line height is taller than the button's 20px content box.
        paint_layout_on_background(
            &ui.painter()
                .with_clip_rect(convert.shrink2(vec2(padding, 0.0))),
            pos2(x, convert.top() + padding),
            &layout,
            Color32::WHITE,
            theme.looks_secondary,
        );
    }
    if response.clicked() {
        editor.action(Action::Convert);
    }
}

fn field_y(row: Rect, wide: bool, bitmap: bool) -> f32 {
    if wide {
        // scratch-paint components/paint-editor/paint-editor.css:45-49 wraps the vector
        // fill/stroke/stroke-width group in `.mod-labeled-icon-height` (2.85rem = 45.6px) inside
        // the 48px row (components/mode-tools/mode-tools.css:7,25-29). The fractional 45.6px
        // wrapper (the fixed row above is also 2.85rem) puts the 2rem fields on rows 166..197 in
        // the vector capture. The compact bitmap fixed row changes where the fractional center
        // snaps, placing the bitmap field on rows 154..185.
        if bitmap {
            row.center().y - 16.0
        } else {
            row.center().y - 17.0
        }
    } else {
        row.bottom() - 32.0
    }
}

fn color_enabled(editor: &Editor, field: ColorField) -> bool {
    editor.ready()
        && match field {
            ColorField::Fill => editor.mode != Mode::Line || editor.document.is_bitmap(),
            ColorField::Stroke => !matches!(editor.mode, Mode::Text | Mode::Brush | Mode::Fill),
        }
}

#[allow(clippy::too_many_arguments)]
fn color_indicator(
    editor: &mut Editor,
    ui: &Ui,
    row: Rect,
    cur: &mut RowCursor,
    field: ColorField,
    wide: bool,
    theme: &Theme,
    rtl: bool,
) {
    let enabled = color_enabled(editor, field);
    let opacity = if enabled {
        1.0
    } else {
        DISABLED_INPUT_GROUP_OPACITY
    };
    let label_color = chrome_label_color(theme).gamma_multiply(opacity);
    let outline = field == ColorField::Stroke;
    let title = if outline {
        t("paint.paintEditor.stroke", "Outline")
    } else {
        t("paint.paintEditor.fill", "Fill")
    };
    let bitmap = editor.document.is_bitmap();
    let y = field_y(row, wide, bitmap);
    let label_style = if !outline || wide {
        TextStyle::gui(FONT_SIZE_LABEL).line_height(12.0).bold()
    } else {
        TextStyle::gui(FONT_SIZE_LABEL).line_height(12.0)
    };
    let label_w = text::measure(ui.ctx(), &title, label_style).x;
    let group_start = cur.x;
    let rect = if wide {
        let lx = cur.take(label_w);
        // scratch-paint components/paint-editor/paint-editor.jsx:113-125 and
        // components/paint-editor/paint-editor.css:13-17,45-47. The Fill span is centered
        // in the 2.85rem group. After the compact bitmap fixed row, Blink places its
        // line box one device row lower than rounding from the 3rem mode row.
        let label_y = row.center().y + if bitmap { 1.0 } else { 0.0 };
        paint_label_color(
            ui,
            pos2(lx, label_y),
            &title,
            label_style,
            label_color,
            theme.ui_white,
        );
        cur.skip(2.0 * GRID_UNIT); // scratch-paint components/forms/label.css:16,20
        let sx = cur.take(COLOR_BUTTON_WIDTH);
        Rect::from_min_size(pos2(sx, y), vec2(COLOR_BUTTON_WIDTH, INPUT_HEIGHT))
    } else {
        let sx = cur.take(COLOR_BUTTON_WIDTH);
        let rect = Rect::from_min_size(pos2(sx, y), vec2(COLOR_BUTTON_WIDTH, INPUT_HEIGHT));
        let lx = if rtl {
            rect.right() - label_w
        } else {
            rect.left()
        };
        paint_label_color(
            ui,
            pos2(lx, y - 2.0 * GRID_UNIT),
            &title,
            label_style,
            label_color,
            theme.ui_white,
        );
        rect
    };
    let group_center_x = (group_start + cur.x) / 2.0;

    let swatch = if rtl {
        Rect::from_min_size(
            pos2(rect.right() - COLOR_SWATCH_WIDTH, rect.top()),
            vec2(COLOR_SWATCH_WIDTH, INPUT_HEIGHT),
        )
    } else {
        Rect::from_min_size(rect.min, vec2(COLOR_SWATCH_WIDTH, INPUT_HEIGHT))
    };
    let paint = if outline { editor.stroke } else { editor.fill };
    let mixed = if outline {
        editor.stroke_mixed
    } else {
        editor.fill_mixed
    };
    let id = ui.scope_id().with(if outline {
        "paint-stroke"
    } else {
        "paint-fill"
    });
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled {
        response.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    ui.painter()
        .rect_filled(rect, BORDER_RADIUS, theme.ui_white);
    let swatch_radius = if rtl {
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 4,
            se: 4,
        }
    } else {
        CornerRadius {
            nw: 4,
            sw: 4,
            ne: 0,
            se: 0,
        }
    };
    if mixed {
        // scratch-paint components/color-button/color-button.jsx:14 (`colorToBackground` returns the
        // CSS keyword `white` for MIXED) - a theme-independent literal, unlike `$ui-white`, which is
        // `#111111` in Dark mode (scratch-gui src/lib/themes/gui/dark.js:14).
        ui.painter().rect_filled(
            swatch,
            swatch_radius,
            Color32::WHITE.gamma_multiply(opacity),
        );
    } else {
        swatch_paint(ui, swatch, paint, swatch_radius, opacity);
    }
    if outline && !mixed {
        // scratch-paint components/color-button/color-button.css:65-75 (0.75rem = 12px inner + 1px*2 border = 14px, background: white, border: 1px solid rgba(0, 0, 0, 0.25)); the
        // :after box is shown whenever the outline swatch is not MIXED, including a null stroke.
        ui.painter().rect(
            Rect::from_center_size(swatch.center(), Vec2::splat(14.0)),
            0.0,
            Color32::WHITE.gamma_multiply(opacity),
            Stroke::new(1.0, Color32::from_black_alpha((64.0 * opacity) as u8)),
            StrokeKind::Inside,
        );
    }
    if mixed {
        // scratch-paint components/color-button/color-button.css:59 (.swatch-icon width: 1.75rem = 28px -> 32px.shrink(2))
        asset!("color-button/mixed-fill.svg").paint(
            ui,
            swatch.shrink(2.0),
            None,
            (opacity * 255.0) as u8,
        );
    } else if paint.colors[0].is_none() && paint.gradient == Gradient::Solid {
        TRANSPARENT.paint(ui, swatch.shrink(2.0), None, (opacity * 255.0) as u8);
    }
    ui.painter().rect_stroke(
        rect,
        BORDER_RADIUS,
        Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(opacity)),
        StrokeKind::Inside,
    );
    let sep_x = if rtl {
        swatch.left() + 0.5
    } else {
        swatch.right() - 0.5
    };
    ui.painter().line_segment(
        [
            pos2(sep_x, swatch.top() + 1.0),
            pos2(sep_x, swatch.bottom() - 1.0),
        ],
        Stroke::new(1.0, theme.ui_black_transparent.gamma_multiply(opacity)),
    );
    // scratch-paint components/color-button/color-button.css:38-54 (.color-button-arrow is a centered
    // 1rem box with `font-size: .75rem` showing the "▾" glyph, not a drawn triangle).
    let arrow_x = if rtl {
        rect.left() + 8.0
    } else {
        rect.right() - 8.0
    };
    paint_opaque_aligned(
        ui,
        pos2(arrow_x, rect.center().y),
        Align2::CENTER_CENTER,
        "▾",
        TextStyle::gui(12.0),
        theme.text_primary.gamma_multiply(opacity),
        theme.ui_white,
    );
    if enabled {
        let popup_id = id.with("popup");
        let was_open_id = id.with("was-open");
        let was_open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(was_open_id).unwrap_or(false));
        let anchor = pos2(group_center_x, rect.bottom());
        // scratch-paint components/color-indicator.jsx:17-42 anchors below the label and button
        // (react-popover's 7px tip + 4px gap). Both option rows land the popover's top border on
        // 11px below the button's bottom edge in the reference captures (row 209 for the vector
        // button at 166..198, row 197 for the bitmap button at 154..186).
        let gap = 11.0;
        let mut pop = popup(&response, theme, true)
            .id(popup_id)
            .anchor(egui::Rect::from_min_max(anchor, anchor))
            .align(egui::RectAlign::BOTTOM)
            .gap(gap)
            .width(POPOVER_INNER_WIDTH);
        if editor.capture_picker == Some(field) {
            pop = pop.open(true);
        }
        let mut nested_open = false;
        let shown = pop.show(|ui| {
            nested_open = picker(editor, ui, field, theme);
        });
        if let Some(inner) = shown {
            editor.popover_open = true;
            ui.ctx().data_mut(|d| d.insert_temp(was_open_id, true));
            // Immediately dismiss on outside pointerdown (e.g. starting a canvas drag or Undo click).
            let pressed_outside = ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !inner.response.rect.contains(p) && !rect.contains(p))
            });
            if pressed_outside && !nested_open && editor.capture_picker != Some(field) {
                egui::Popup::close_id(ui.ctx(), popup_id);
                editor.commit_style();
            }
        } else if was_open {
            ui.ctx().data_mut(|d| d.insert_temp(was_open_id, false));
            editor.commit_style();
        }
    }
}

/// CSS background for one swatch colour stop.
///
/// scratch-paint components/color-button/color-button.jsx:15-16 (`if (color === null) color =
/// 'white';`, and the same for `color2`) and components/color-picker/color-picker.jsx:159-160,192-193
/// (`backgroundColor: this.props.color === null || MIXED ? 'white' : …`). The CSS keyword `white`
/// is a literal, so a `null` colour stays white in Dark mode too, unlike `$ui-white`, which is
/// `#111111` there (scratch-gui src/lib/themes/gui/dark.js:14).
fn swatch_background(color: Option<Color32>) -> Color32 {
    color.unwrap_or(Color32::WHITE)
}

fn swatch_paint(ui: &Ui, rect: Rect, paint: Paint, radius: CornerRadius, opacity: f32) {
    let color = |index: usize| swatch_background(paint.colors[index]).gamma_multiply(opacity);
    if paint.gradient == Gradient::Solid {
        ui.painter().rect_filled(rect, radius, color(0));
        return;
    }
    if paint.gradient == Gradient::Radial {
        let strip_count = 24;
        ui.painter().rect_filled(rect, radius, color(1));
        let painter = ui.painter().with_clip_rect(rect);
        for i in (1..=strip_count).rev() {
            let t = i as f32 / strip_count as f32;
            painter.circle_filled(
                rect.center(),
                rect.width().min(rect.height()) * t * 0.5,
                mix(color(0), color(1), t),
            );
        }
    } else {
        // Vertex-colored 2-triangle GPU mesh for smooth linear gradient swatches.
        let c0 = color(0);
        let c1 = color(1);
        let (tl, tr, br, bl) = if paint.gradient == Gradient::Horizontal {
            (c0, c1, c1, c0)
        } else {
            (c0, c0, c1, c1)
        };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(rect.left_top(), tl);
        mesh.colored_vertex(rect.right_top(), tr);
        mesh.colored_vertex(rect.right_bottom(), br);
        mesh.colored_vertex(rect.left_bottom(), bl);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().with_clip_rect(rect).add(mesh);
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let a = a.to_array();
    let b = b.to_array();
    let [r, g, b, alpha] = std::array::from_fn(|i| {
        (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8
    });
    Color32::from_rgba_premultiplied(r, g, b, alpha)
}

/// Returns `true` if the nested native color-picker popup is open.
fn picker(editor: &mut Editor, ui: &mut Ui, field: ColorField, theme: &Theme) -> bool {
    let mut paint = if field == ColorField::Fill {
        editor.fill
    } else {
        editor.stroke
    };
    let id = ui.scope_id().with("gradient-stop");
    let mut stop = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(id).unwrap_or(0));
    let left = ui.cursor().min.x + 2.0 * GRID_UNIT; // scratch-paint components/color-picker/color-picker.css:44,53,62,108 (margin: 8px)
    let top = ui.cursor().min.y + 2.0 * GRID_UNIT;
    let rtl = rw_i18n::is_rtl();
    let right = left + SLIDER_WIDTH;
    // color-picker.jsx:87-90 applies direction to the popover's content.
    let logical_start = if rtl { right } else { left };
    let label_align = if rtl {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    ui.set_width(POPOVER_INNER_WIDTH);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let border_color = composite_over(theme.ui_black_transparent, theme.paint_popover_background);
    // scratch-paint components/color-picker/color-picker.css:26-29 (Popover-tipShape, default
    // react-popover tipSize = 7px). The reference capture puts the 14x7 triangle's base exactly
    // on the body's top border (`Popover-tip` at 191.828,190.188 and `Popover-body` at
    // 197.188 in tools/pixeldiff/reference/costumes-bitmap-fill-picker/layout.json), and
    // react-popover paints the tip *behind* the body, so the body's 1px border stays unbroken
    // across the tip: the capture keeps the $ui-pane-border row running under the triangle.
    let tip = pos2(left + SLIDER_WIDTH / 2.0, top - 13.0);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            tip - vec2(7.0, 0.0),
            tip - vec2(0.0, 7.0),
            tip + vec2(7.0, 0.0),
        ],
        theme.paint_popover_background,
        Stroke::NONE,
    ));
    ui.painter().line_segment(
        [tip - vec2(7.0, 0.0), tip - vec2(0.0, 7.0)],
        Stroke::new(1.0, border_color),
    );
    ui.painter().line_segment(
        [tip - vec2(0.0, 7.0), tip + vec2(7.0, 0.0)],
        Stroke::new(1.0, border_color),
    );
    // Restore the body's top border across the tip's base (`tip.y` sits on the border row, so
    // the half-pixel offset asks egui to paint exactly that device row).
    ui.painter().hline(
        tip.x - 7.0..=tip.x + 7.0,
        tip.y + 0.5,
        Stroke::new(1.0, border_color),
    );

    let mut continuous_active = false;
    let mut discrete_commit = false;

    let mut y = top;
    let inactive_gradient = desaturate(theme.looks_secondary);
    let show_gradients = !matches!(editor.mode, Mode::Brush | Mode::Eraser)
        && !(editor.document.is_bitmap() && matches!(editor.mode, Mode::Line | Mode::Text));
    if show_gradients {
        for (i, (kind, icon, title)) in [
            (
                Gradient::Solid,
                asset!("color-picker/icons/fill-solid-enabled.svg"),
                "Solid",
            ),
            (
                Gradient::Horizontal,
                asset!("color-picker/icons/fill-horz-gradient-enabled.svg"),
                "Horizontal gradient",
            ),
            (
                Gradient::Vertical,
                asset!("color-picker/icons/fill-vert-gradient-enabled.svg"),
                "Vertical gradient",
            ),
            (
                Gradient::Radial,
                asset!("color-picker/icons/fill-radial-enabled.svg"),
                "Radial gradient",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            // scratch-paint components/color-picker/color-picker.jsx:103-104 (20x20), color-picker.css:107,113 (8px gap; 4*20 + 3*8 = 104 centered in 150 -> 23px)
            let column = if rtl { 3 - i } else { i };
            let rect = Rect::from_min_size(
                pos2(left + 23.0 + column as f32 * 28.0, y),
                Vec2::splat(20.0),
            );
            icon.paint(
                ui,
                rect,
                Some(if paint.gradient == kind {
                    theme.looks_secondary
                } else {
                    inactive_gradient
                }),
                255,
            );
            // scratch-paint components/color-picker/color-picker.jsx:108-153: the four gradient
            // swatches are bare `<img>`s with `onClick` and no `title`/`alt`, so upstream shows no
            // tooltip.
            if button(ui, rect, &ButtonSpec::new(icon, title), theme).clicked() {
                if paint.gradient == Gradient::Solid
                    && kind != Gradient::Solid
                    && paint.colors[1].is_none()
                {
                    paint.colors[1] = Some(secondary_color(paint.colors[0]));
                }
                paint.gradient = kind;
                if kind == Gradient::Solid {
                    stop = 0;
                }
                discrete_commit = true;
            }
        }
        // scratch-paint components/color-picker/color-picker.css:51-54 (.divider border-top: 1px solid; margin: 8px)
        ui.painter().hline(
            left..=left + SLIDER_WIDTH,
            y + 28.5,
            Stroke::new(1.0, theme.ui_black_transparent),
        );
        y += 37.0;
        if paint.gradient != Gradient::Solid {
            for (i, x) in [left + 26.0, left + 90.0].into_iter().enumerate() {
                let rect = Rect::from_min_size(pos2(x, y), Vec2::splat(LARGE_SWATCH_SIZE));
                if stop == i {
                    ui.painter().rect_filled(
                        rect.expand(ACTIVE_SWATCH_RING),
                        BORDER_RADIUS + ACTIVE_SWATCH_RING,
                        theme.looks_transparent,
                    );
                }
                swatch_paint(
                    ui,
                    rect,
                    Paint::solid(paint.colors[i]),
                    CornerRadius::same(BORDER_RADIUS as u8),
                    1.0,
                );
                ui.painter().rect_stroke(
                    rect,
                    BORDER_RADIUS,
                    Stroke::new(
                        1.0,
                        if stop == i {
                            theme.looks_secondary
                        } else {
                            theme.ui_black_transparent
                        },
                    ),
                    StrokeKind::Inside,
                );
                if paint.colors[i].is_none() {
                    // scratch-paint components/color-picker/color-picker.css:76 (.large-swatch-icon width: 1.75rem = 28px -> 32.shrink(2))
                    TRANSPARENT.paint(ui, rect.shrink(2.0), None, 255);
                }
                if ui
                    .interact(rect, id.with(i), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    stop = i;
                }
            }
            let swap = asset!("color-picker/icons/swap.svg");
            let swap_label = t("paint.colorPicker.swap", "Swap");
            let rect = Rect::from_min_size(pos2(left + 62.0, y + 4.0), Vec2::splat(24.0));
            swap.paint(ui, rect, Some(theme.looks_secondary), 255);
            // scratch-paint components/color-picker/color-picker.jsx:177-183: the swap control is a
            // `LabeledIconButton` whose `title` sits on the `<img>`, so the tooltip is icon-only.
            let swap_clicked =
                button(ui, rect, &ButtonSpec::new(swap, &swap_label), theme).clicked();
            icon_tooltip(ui, rect, swap.name, &swap_label);
            if swap_clicked {
                paint.colors.swap(0, 1);
                discrete_commit = true;
            }
            y += 43.0;
        }
    }
    let two_dimensional = editor
        .addon_settings
        .as_deref()
        .is_some_and(|settings| settings.enabled("2d-color-picker"));
    let state_id = id.with(("hsv-state", field == ColorField::Stroke, stop));
    let mut hsv = ui
        .ctx()
        .data(|data| data.get_temp::<(Option<Color32>, Hsva)>(state_id))
        .filter(|(stored, _)| *stored == paint.colors[stop])
        .map(|(_, hsv)| hsv)
        .unwrap_or_else(|| initial_picker_hsv(paint.colors[stop]));
    // scratch-paint components/color-picker/color-picker.css:41-49 and
    // components/tw-color-readout/tw-color-readout.css:6-7 (inherit the header font).
    let header_style = TextStyle::custom_family(
        "\"Helvetica Neue\", Helvetica, sans-serif",
        FONT_SIZE_PICKER_HEADER,
    )
    .bold();
    for (i, title) in [
        t("paint.paintEditor.hue", "Color"),
        t("paint.paintEditor.saturation", "Saturation"),
        t("paint.paintEditor.brightness", "Brightness"),
        t("tw.paint.alpha", "Opacity"),
    ]
    .into_iter()
    .enumerate()
    {
        if two_dimensional && matches!(i, 1 | 2) {
            if i == 1 {
                let title = rw_i18n::addon_msg_or("2d-color-picker/shade", "Shade");
                // 2d-color-picker/style.css:1-5,17-19 and scratch-paint
                // color-picker.css:41-49 (header typography and 8px top margin).
                let readout_style = TextStyle::custom_family(
                    "\"Helvetica Neue\", Helvetica, sans-serif",
                    FONT_SIZE_PICKER_HEADER,
                );
                let label_size = text::measure(ui.ctx(), title, header_style);
                let center = pos2(logical_start, y + label_size.y / 2.0);
                text::paint_aligned(
                    ui.painter(),
                    center,
                    label_align,
                    title,
                    header_style,
                    theme.paint_text_primary,
                );
                const SHADE_SIZE: f32 = 150.0; // 2d-color-picker/style.css:2-3
                const SHADE_MARGIN: f32 = 8.0; // 2d-color-picker/style.css:5
                let rect = Rect::from_min_size(
                    pos2(left, y + label_size.y + SHADE_MARGIN),
                    Vec2::splat(SHADE_SIZE),
                );
                let (changed, dragging, stopped, live_sv) =
                    shade_picker(ui, rect, id.with("shade"), &mut hsv);
                // `updateHandle` writes the label every pointermove (paint-editor.js:177-180), while
                // only the swatch preview is throttled; show the live values while dragging.
                let (label_s, label_v) = live_sv.unwrap_or((hsv.s, hsv.v));
                // In RTL the addon's physical margin-left is on the trailing side
                // of the value, so it adds no gap between the label and value.
                let value_offset = if rtl {
                    -label_size.x
                } else {
                    label_size.x + 10.0
                };
                text::paint_aligned(
                    ui.painter(),
                    center + vec2(value_offset, 0.0),
                    label_align,
                    format!("{:.0}, {:.0}", label_s * 100.0, label_v * 100.0),
                    readout_style,
                    theme.paint_text_primary,
                );
                if changed {
                    if hsv.a == 0.0 {
                        hsv.a = 1.0;
                    }
                    paint.colors[stop] = Some(picker_color(hsv));
                }
                if dragging {
                    continuous_active = true;
                }
                if stopped {
                    discrete_commit = true;
                }
                y = rect.bottom() + SHADE_MARGIN;
            }
            continue;
        }
        let value = [hsv.h, hsv.s, hsv.v, hsv.a][i];
        // color-picker.css:27-30,41-49 and tw-color-readout.css:9-14.
        // The inline label and its readout follow the row's logical start.
        text::paint_aligned(
            ui.painter(),
            pos2(logical_start, y + COLOR_READOUT_HEIGHT / 2.0),
            label_align,
            &title,
            header_style,
            theme.paint_text_primary,
        );
        let width = text::measure(ui.ctx(), &title, header_style).x;
        let readout_x = if rtl {
            right - width - COLOR_READOUT_MARGIN - COLOR_READOUT_WIDTH
        } else {
            left + width + COLOR_READOUT_MARGIN
        };
        let readout = Rect::from_min_size(
            pos2(readout_x, y),
            vec2(COLOR_READOUT_WIDTH, COLOR_READOUT_HEIGHT),
        );
        let readout_id = id.with(("readout", i));
        let formatted = format!("{:.1}", value * 100.0);
        let formatted = formatted.trim_end_matches(".0");
        let mut draft = ui
            .ctx()
            .data(|data| data.get_temp::<String>(readout_id))
            .filter(|_| ui.memory(|memory| memory.has_focus(readout_id)))
            .unwrap_or_else(|| formatted.to_owned());
        ui.painter().rect_stroke(
            readout,
            COLOR_READOUT_HEIGHT / 2.0,
            Stroke::new(1.0, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        let mut readout_ui = ui.new_child(egui::UiBuilder::new().max_rect(readout));
        if readout_ui
            .add(
                TextInput::unframed(
                    &mut draft,
                    readout.translate(vec2(0.0, -0.5)),
                    header_style.direction(text::TextDirection::Ltr),
                    theme.text_primary,
                )
                .centered(true)
                .id(readout_id),
            )
            .changed()
        {
            ui.ctx()
                .data_mut(|data| data.insert_temp(readout_id, draft.clone()));
            if let Ok(next) = draft.parse::<f32>()
                && next.is_finite()
            {
                apply_slider_value(
                    &mut hsv,
                    i,
                    (next / 100.0).clamp(0.0, 1.0),
                    &mut paint.colors[stop],
                );
                discrete_commit = true;
            }
        }
        let rect = Rect::from_min_size(pos2(left, y + 26.0), vec2(SLIDER_WIDTH, SLIDER_HEIGHT));
        let response = ui
            .interact(rect, id.with(("slider", i)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        if i == 3 {
            alpha_checker(ui, rect);
        }
        paint_slider_track(ui, rect, hsv, i);
        let handle = pos2(
            rect.left() + SLIDER_HANDLE_RADIUS + value * (rect.width() - SLIDER_HANDLE_WIDTH),
            rect.center().y,
        );
        ui.painter().circle_filled(
            handle,
            SLIDER_HANDLE_RADIUS + SLIDER_HANDLE_SHADOW_SPREAD,
            Color32::from_black_alpha(SLIDER_HANDLE_SHADOW_ALPHA),
        );
        ui.painter()
            .circle_filled(handle, SLIDER_HANDLE_RADIUS, Color32::WHITE);
        if (response.clicked() || response.dragged() || response.is_pointer_button_down_on())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let value = ((pointer.x - rect.left() - SLIDER_HANDLE_RADIUS)
                / (rect.width() - SLIDER_HANDLE_WIDTH))
                .clamp(0.0, 1.0);
            apply_slider_value(&mut hsv, i, value, &mut paint.colors[stop]);
        }
        if response.dragged() || (response.is_pointer_button_down_on() && !response.clicked()) {
            continuous_active = true;
        }
        if response.drag_stopped() || response.clicked() {
            discrete_commit = true;
        }
        // scratch-paint components/forms/slider.css:2-8 (18px header + 8px top + 22px track + 16px bottom = 64px)
        y += 64.0;
    }
    // scratch-paint components/forms/slider.css:11-13 (.last margin-bottom: 4px) + components/color-picker/color-picker.css:127 (margin-top: 12px)
    let hex_y = y - 4.0;
    let show_transparent = !(editor.document.is_bitmap()
        && matches!(
            editor.mode,
            Mode::Line | Mode::Rectangle | Mode::Oval | Mode::Text
        ));
    for (i, (icon, title, visible, active_swatch)) in [
        (
            TRANSPARENT,
            "No fill",
            show_transparent,
            paint.colors[stop].is_none(),
        ),
        (
            asset!("color-picker/icons/eye-dropper.svg"),
            "Eyedropper",
            true,
            editor.eyedropper == Some((field, stop)),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if !visible {
            continue;
        }
        // color-picker.css:35-38 lays out the two footer swatches in a flex row.
        let column = if rtl { 1 - i } else { i };
        let rect = Rect::from_min_size(
            pos2(
                left + column as f32 * (SLIDER_WIDTH - SWATCH_OUTER_SIZE),
                hex_y + 48.0,
            ),
            Vec2::splat(SWATCH_OUTER_SIZE),
        );
        if active_swatch {
            ui.painter().rect_filled(
                rect.expand(ACTIVE_SWATCH_RING),
                BORDER_RADIUS + ACTIVE_SWATCH_RING,
                theme.looks_transparent,
            );
        }
        ui.painter().rect_stroke(
            rect,
            BORDER_RADIUS,
            Stroke::new(
                1.0,
                if active_swatch {
                    theme.looks_secondary
                } else {
                    theme.ui_black_transparent
                },
            ),
            StrokeKind::Inside,
        );
        if i == 0 {
            icon.paint(ui, rect.shrink(1.0), None, 255);
        } else {
            icon.paint_themed(ui, rect.shrink(1.0), None, 255, theme);
        }
        // scratch-paint components/color-picker/color-picker.jsx:305-333: the no-fill and
        // eyedropper swatches are `<div>`/`<img>` without `title`, so upstream shows no tooltip.
        if button(ui, rect, &ButtonSpec::new(icon, title), theme).clicked() {
            if i == 0 {
                paint.colors[stop] = None;
                hsv = initial_picker_hsv(None);
                discrete_commit = true;
            } else {
                editor.eyedropper = Some((field, stop));
                ui.close();
            }
        }
    }
    let hex_id = id.with("hex");
    let hex_default = paint.colors[stop].map_or_else(|| "#00000000".to_owned(), color_css);
    let previous_draft = ui.data_mut(|data| data.remove_temp::<(usize, String)>(hex_id));
    let was_edited = previous_draft.is_some();
    let (draft_stop, mut hex) = previous_draft.unwrap_or((stop, hex_default));
    let chip_color = paint.colors[stop].map_or(Color32::BLACK, |color| {
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        Color32::from_rgb(r, g, b)
    });
    // color-picker.css:123-152 (.picker-row is a flex row inheriting direction).
    let chip_x = if rtl { right - 34.61 } else { left };
    let chip_outer = Rect::from_min_size(pos2(chip_x, hex_y), vec2(34.61, 32.0));
    // scratch-paint components/color-picker/color-picker.css:131-140 (`.picker-color` keeps the
    // browser's own 1px swatch border and fills the content box). Reference capture: the box is
    // 31x24 at (126,515), border rgb(119,119,119), color pixels 29x22.
    let chip_swatch = Rect::from_min_size(pos2(chip_x + 2.17, hex_y + 4.0), vec2(31.0, 24.0));
    ui.painter().rect(
        chip_swatch,
        0.0,
        chip_color,
        Stroke::new(1.0, Color32::from_gray(119)),
        StrokeKind::Inside,
    );
    let mut opaque = chip_color;
    let response = ui
        .interact(chip_outer, hex_id.with("chip"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let chip_popup = egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            egui::color_picker::color_picker_color32(
                ui,
                &mut opaque,
                egui::color_picker::Alpha::Opaque,
            )
        });
    let nested_open = chip_popup.is_some();
    if chip_popup.is_some_and(|result| result.inner) {
        paint.colors[stop] = Some(opaque);
        hsv = initial_picker_hsv(Some(opaque));
        discrete_commit = true;
    }
    let hex_x = if rtl { left } else { chip_outer.right() };
    let rect = Rect::from_min_size(pos2(hex_x, hex_y), vec2(115.39, 32.0));
    input_frame(
        ui,
        rect,
        hex_id,
        theme,
        CornerRadius {
            nw: if rtl { 16 } else { 0 },
            sw: if rtl { 16 } else { 0 },
            ne: if rtl { 0 } else { 16 },
            se: if rtl { 0 } else { 16 },
        },
    );
    let response = input_text(
        ui,
        rect,
        hex_id,
        &mut hex,
        theme,
        None,
        TextStyle::gui(FONT_SIZE_INPUT)
            .bold()
            .direction(text::TextDirection::Ltr),
        rtl,
    );
    // scratch-paint forms/buffered-input-hoc.jsx:27-50 flushes the draft on
    // Enter or blur. The color-picker addon's paint-editor.js:102-106 uses change.
    let clicked_away = ui.input(|input| {
        input.pointer.any_pressed()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|pos| !rect.contains(pos))
    });
    if response.lost_focus() || (response.has_focus() && clicked_away) || draft_stop != stop {
        if (was_edited || response.changed())
            && let Ok(color) = hex.parse::<svgtypes::Color>()
        {
            let parsed =
                Color32::from_rgba_unmultiplied(color.red, color.green, color.blue, color.alpha);
            paint.colors[draft_stop] = (parsed.a() > 0).then_some(parsed);
            if draft_stop == stop {
                hsv = initial_picker_hsv(paint.colors[stop]);
            }
            discrete_commit = true;
        }
    } else if response.has_focus() && (was_edited || response.changed()) {
        ui.data_mut(|data| data.insert_temp(hex_id, (draft_stop, hex)));
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(state_id, (paint.colors[stop], hsv)));
    ui.ctx().data_mut(|data| data.insert_temp(id, stop));
    ui.allocate_rect(
        Rect::from_min_max(ui.cursor().min, pos2(left + 158.0, hex_y + 82.0)),
        Sense::hover(),
    );
    let previous = if field == ColorField::Fill {
        editor.fill
    } else {
        editor.stroke
    };
    if previous != paint {
        editor.preview_style(field, paint);
        if discrete_commit || !continuous_active {
            editor.commit_style();
        }
    } else if discrete_commit && editor.color_preview.is_some() {
        editor.commit_style();
    }
    nested_open
}

fn shade_picker(
    ui: &Ui,
    rect: Rect,
    id: egui::Id,
    hsv: &mut Hsva,
) -> (bool, bool, bool, Option<(f32, f32)>) {
    let response = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    // Both layers are rounded in 2d-color-picker/style.css:1-14.
    const SHADE_RADIUS: u8 = 8;
    ui.painter().rect_filled(
        rect,
        SHADE_RADIUS,
        picker_color(Hsva {
            h: hsv.h,
            s: 1.0,
            v: 1.0,
            a: 1.0,
        }),
    );
    rw_addons::paint::shade_gradient()
        .corner_radius(SHADE_RADIUS)
        .paint_at(ui, rect);
    // `2d-color-picker/paint-editor.js:236-244`: `originalPos` is the *handle* position at
    // pointerdown (`parseFloat(handle.style.left) + 8`), not the point the pointer went down on.
    // Shift then locks the axis that moved further from that handle position.
    let origin_id = id.with("shade-origin");
    let pressed = response.is_pointer_button_down_on() && !response.drag_stopped();
    if pressed
        && !ui
            .ctx()
            .data(|d| d.get_temp::<(f32, f32)>(origin_id).is_some())
    {
        ui.ctx()
            .data_mut(|d| d.insert_temp(origin_id, (hsv.s, hsv.v)));
    }
    if !pressed && response.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<(f32, f32)>(origin_id));
    }
    let origin = ui
        .ctx()
        .data(|d| d.get_temp::<(f32, f32)>(origin_id))
        .map(|(s, v)| {
            pos2(
                rect.left() + s * rect.width(),
                rect.bottom() - v * rect.height(),
            )
        });
    let mut changed = false;
    let mut live_sv = None;
    if (response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let limit = |pos: Pos2| pos.clamp(rect.min, rect.max);
        let mut value = limit(pointer);
        if ui.input(|input| input.modifiers.shift)
            && let Some(origin) = origin.map(limit)
        {
            let delta = value - origin;
            if delta.x.abs() > delta.y.abs() {
                value.y = origin.y;
            } else {
                value.x = origin.x;
            }
        }
        hsv.s = (value.x - rect.left()) / rect.width();
        hsv.v = 1.0 - (value.y - rect.top()) / rect.height();
        // `updateHandle` writes the label on every pointermove (paint-editor.js:177-180), while the
        // swatch preview is throttled to 250 ms. `changed` (the commit) only fires on release
        // (`updateFinal`, paint-editor.js:196-221).
        live_sv = Some((hsv.s, hsv.v));
        changed = response.drag_stopped() || response.clicked();
    } else {
        ui.ctx().data_mut(|d| d.remove::<(f32, f32)>(origin_id));
    }
    let handle = pos2(
        rect.left() + hsv.s * rect.width(),
        rect.bottom() - hsv.v * rect.height(),
    );
    // 2d-color-picker/paint-editor.js:115-118,173-175 uses the 26px
    // slider handle with an 8px left/top offset and CSS margin-top of -2px.
    let handle = handle + vec2(SLIDER_HANDLE_RADIUS - 8.0, SLIDER_HANDLE_RADIUS - 8.0 - 2.0);
    ui.painter().circle_filled(
        handle,
        SLIDER_HANDLE_RADIUS + SLIDER_HANDLE_SHADOW_SPREAD,
        Color32::from_black_alpha(SLIDER_HANDLE_SHADOW_ALPHA),
    );
    ui.painter()
        .circle_filled(handle, SLIDER_HANDLE_RADIUS, Color32::WHITE);
    let dragging =
        response.dragged() || (response.is_pointer_button_down_on() && !response.clicked());
    let stopped = response.drag_stopped() || response.clicked();
    (changed, dragging, stopped, live_sv)
}

fn composite_over(foreground: Color32, background: Color32) -> Color32 {
    let a = u16::from(foreground.a());
    let inv = 255 - a;
    let [fr, fg, fb, _] = foreground.to_srgba_unmultiplied();
    let [br, bg, bb, _] = background.to_srgba_unmultiplied();
    let mix = |f: u8, b: u8| ((u16::from(f) * a + u16::from(b) * inv + 127) / 255) as u8;
    Color32::from_rgb(mix(fr, br), mix(fg, bg), mix(fb, bb))
}

fn desaturate(color: Color32) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let luma =
        (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)).round() as u8;
    Color32::from_gray(luma)
}

fn initial_picker_hsv(color: Option<Color32>) -> Hsva {
    let Some(color) = color else {
        return Hsva {
            h: 0.5,
            s: 1.0,
            v: 1.0,
            a: 0.0,
        };
    };
    let mut hsv = picker_hsv(color);
    // Match scratch-paint ColorPicker: black opens with saturation 100 so brightness shows color.
    if hsv.s == 0.0 && hsv.v == 0.0 {
        hsv.s = 1.0;
    }
    hsv
}

fn apply_slider_value(hsv: &mut Hsva, channel: usize, value: f32, target: &mut Option<Color32>) {
    if channel < 3 && hsv.a == 0.0 {
        hsv.a = 1.0;
    }
    set_channel(hsv, channel, value);
    if channel == 3 && value == 0.0 {
        *target = None;
    } else {
        *target = Some(picker_color(*hsv));
    }
}

fn paint_slider_track(ui: &Ui, rect: Rect, hsv: Hsva, channel: usize) {
    // scratch-paint components/color-picker/color-picker.jsx:49-78 (11 stops, inner span = CONTAINER_WIDTH - HANDLE_WIDTH = 124px)
    let stops: [[u8; 4]; 11] = std::array::from_fn(|k| {
        let value = k as f32 / 10.0;
        let mut next = hsv;
        match channel {
            0 => next.h = value,
            1 => next.s = value,
            2 => next.v = value,
            _ => next.a = value,
        }
        if channel < 3 {
            next.a = 1.0;
        }
        picker_color(next).to_srgba_unmultiplied()
    });
    let span = SLIDER_WIDTH - SLIDER_HANDLE_WIDTH;
    let sample = |x: f32| -> Color32 {
        let u = ((x - rect.left() - SLIDER_HANDLE_RADIUS) / span).clamp(0.0, 1.0);
        let scaled = u * 10.0;
        let index = (scaled.floor() as usize).min(9);
        let frac = scaled - index as f32;
        let a = stops[index];
        let b = stops[index + 1];
        let lerp =
            |c0: u8, c1: u8| (f32::from(c0) + (f32::from(c1) - f32::from(c0)) * frac).round() as u8;
        Color32::from_rgba_unmultiplied(
            lerp(a[0], b[0]),
            lerp(a[1], b[1]),
            lerp(a[2], b[2]),
            lerp(a[3], b[3]),
        )
    };
    let mut xs = Vec::with_capacity(48);
    // scratch-paint components/forms/slider.css:7 (border-radius: 11px) — Chromium paints the
    // capsule with a real arc. Sample each cap by angle instead of by whole x steps: equal x
    // lanes miss the arc where it turns (up to 0.5px of chord error at the cap corners), which
    // the capture shows as a 30/255 edge difference there.
    const CAP_SEGMENTS: usize = 12;
    for k in 0..=CAP_SEGMENTS {
        let angle = std::f32::consts::FRAC_PI_2 * k as f32 / CAP_SEGMENTS as f32;
        let offset = SLIDER_RADIUS * (1.0 - angle.cos());
        xs.push(rect.left() + offset);
        xs.push(rect.right() - offset);
    }
    for k in 0..=10 {
        xs.push(rect.left() + SLIDER_HANDLE_RADIUS + k as f32 * (span / 10.0));
    }
    xs.sort_by(|a, b| a.total_cmp(b));
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.01);

    let mut mesh = egui::Mesh::default();
    let r2 = SLIDER_RADIUS * SLIDER_RADIUS;
    for (step, &x) in xs.iter().enumerate() {
        let to_edge = (x - rect.left()).min(rect.right() - x);
        let dx = (SLIDER_RADIUS - to_edge).max(0.0);
        let inset = SLIDER_RADIUS - (r2 - dx * dx).max(0.0).sqrt();
        let top = rect.top() + inset;
        let bottom = rect.bottom() - inset;
        let color = sample(x);
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        let clear = Color32::from_rgba_unmultiplied(r, g, b, 0);
        // Same anti-aliasing band as epaint's `fill_closed_path` (`epaint/src/tessellator.rs`,
        // `feathering`): a 1px band centred on the edge, opaque half a pixel inside and
        // transparent half a pixel outside. A bare `Mesh` gets no feathering, so without this
        // the capsule's top/bottom edges and cap arcs were hard 255/0 cuts while Chromium
        // anti-aliases them (the capture shows 236/145/75/27 on the same edge).
        mesh.colored_vertex(pos2(x, top - 0.5), clear);
        mesh.colored_vertex(pos2(x, top + 0.5), color);
        mesh.colored_vertex(pos2(x, bottom - 0.5), color);
        mesh.colored_vertex(pos2(x, bottom + 0.5), clear);
        if step > 0 {
            let i = (4 * step) as u32;
            mesh.add_triangle(i - 4, i, i - 3);
            mesh.add_triangle(i - 3, i, i + 1);
            mesh.add_triangle(i - 3, i + 1, i - 2);
            mesh.add_triangle(i - 2, i + 1, i + 2);
            mesh.add_triangle(i - 2, i + 2, i - 1);
            mesh.add_triangle(i - 1, i + 2, i + 3);
        }
    }
    ui.painter().add(mesh);
}

fn alpha_checker(ui: &Ui, rect: Rect) {
    // scratch-paint components/forms/slider.css:7 (border-radius: 11px), components/color-picker/alpha.png (22x22 tile -> 11px cells)
    ui.painter()
        .rect_filled(rect, SLIDER_RADIUS, Color32::WHITE);
    let painter = ui.painter();
    let shade = Color32::from_gray(160);
    for column in 0..14 {
        let start = column as f32 * SLIDER_RADIUS;
        let end = (start + SLIDER_RADIUS).min(rect.width());
        let x = rect.left() + start;
        if column == 0 || end == rect.width() {
            let center = pos2(
                if column == 0 {
                    rect.left() + SLIDER_RADIUS
                } else {
                    rect.right() - SLIDER_RADIUS
                },
                rect.center().y,
            );
            let y_dir = if column % 2 == 0 { 1.0 } else { -1.0 };
            let clip = Rect::from_min_max(
                pos2(
                    x,
                    rect.top() + if y_dir > 0.0 { SLIDER_RADIUS } else { 0.0 },
                ),
                pos2(
                    rect.left() + end,
                    rect.bottom() - if y_dir < 0.0 { SLIDER_RADIUS } else { 0.0 },
                ),
            );
            painter
                .with_clip_rect(clip)
                .circle_filled(center, SLIDER_RADIUS, shade);
        } else {
            let y = rect.top() + if column % 2 == 0 { SLIDER_RADIUS } else { 0.0 };
            painter.rect_filled(
                Rect::from_min_size(pos2(x, y), vec2(end - start, SLIDER_RADIUS)),
                0.0,
                shade,
            );
        }
    }
}

fn picker_hsv(color: Color32) -> Hsva {
    let [r, g, b, a] = color
        .to_srgba_unmultiplied()
        .map(|channel| f32::from(channel) / 255.0);
    let (h, s, v) = hsv_from_rgb([r, g, b]);
    Hsva { h, s, v, a }
}

fn picker_color(hsv: Hsva) -> Color32 {
    let [r, g, b] =
        rgb_from_hsv((hsv.h, hsv.s, hsv.v)).map(|channel| (channel * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, (hsv.a * 255.0).round() as u8)
}

fn set_channel(hsv: &mut Hsva, channel: usize, value: f32) {
    match channel {
        0 => hsv.h = value,
        1 => hsv.s = value,
        2 => hsv.v = value,
        _ => hsv.a = value,
    }
}

fn secondary_color(first: Option<Color32>) -> Color32 {
    // scratch-paint helper/style-path.js:56-69, reducers/fill-style.js:7
    // (DEFAULT_COLOR = #9966FF, desaturated <= 0.15, brightness <= 0.4 -> <0.55 ? 1.0 : 0.1, hue -= 72deg = 0.2)
    let Some(first) = first.filter(|color| color.a() != 0) else {
        return Color32::from_rgb(153, 102, 255);
    };
    let mut hsv = picker_hsv(first);
    let desaturated = hsv.s <= 0.15;
    if desaturated || hsv.v <= 0.4 {
        hsv.v = if hsv.v < 0.55 { 1.0 } else { 0.1 };
    }
    if !desaturated {
        hsv.h = (hsv.h - 0.2).rem_euclid(1.0);
    }
    picker_color(hsv)
}

fn input_frame(ui: &Ui, rect: Rect, id: Id, theme: &Theme, radius: CornerRadius) {
    let focused = ui.memory(|memory| memory.focused()) == Some(id);
    if focused {
        // scratch-paint components/forms/input.css:49 (box-shadow: 0 0 0 $grid-unit $looks-transparent)
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(GRID_UNIT, theme.looks_transparent),
            StrokeKind::Outside,
        );
    }
    ui.painter().rect(
        rect,
        radius,
        theme.paint_input_background,
        Stroke::new(
            1.0,
            if focused || ui.rect_contains_pointer(rect) {
                theme.looks_secondary
            } else {
                theme.ui_black_transparent
            },
        ),
        StrokeKind::Inside,
    );
}

fn input_text(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    value: &mut String,
    theme: &Theme,
    background: Option<Color32>,
    style: TextStyle,
    rtl: bool,
) -> Response {
    // scratch-paint components/forms/input.css:14,22 (padding: 0 0.75rem = 12px + 1px border = 13px)
    let input = TextInput::unframed(
        value,
        rect.shrink2(vec2(13.0, 0.0)),
        style,
        theme.paint_text_primary,
    )
    .right_aligned(rtl)
    .id(id);
    let input = if let Some(background) = background {
        input.background(background)
    } else {
        input
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.add(input)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberField {
    Outline,
    Brush,
    BitmapOutline,
}

fn number(
    ui: &mut Ui,
    rect: Rect,
    field: NumberField,
    value: f64,
    enabled: bool,
    theme: &Theme,
) -> Option<f64> {
    let (key, minimum) = match field {
        NumberField::Outline => ("paint-outline-width", 0.0),
        NumberField::Brush => ("paint-brush-width", 1.0),
        NumberField::BitmapOutline => ("paint-bitmap-outline", 1.0),
    };
    let outline = field == NumberField::Outline;
    let display = || {
        if outline {
            value.to_string()
        } else {
            format!("{value:.0}")
        }
    };
    let id = ui.scope_id().with(key);
    // scratch-paint components/forms/input.css:13-22 (padding 0 12px) + Chrome's number spinner: at a 64px
    // wide input the reference's "4" ink centers 25.77px from the left edge (render at x=347.734, ink
    // 371..376), i.e. text-align:center over the content box minus the spinner.
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.top()),
        pos2((rect.right() - 20.5).max(rect.left() + 12.0), rect.bottom()),
    );
    if !enabled {
        ui.painter().rect(
            rect,
            f32::from(INPUT_RADIUS),
            theme.paint_input_background,
            Stroke::new(
                1.0,
                theme
                    .ui_black_transparent
                    .gamma_multiply(DISABLED_INPUT_GROUP_OPACITY),
            ),
            StrokeKind::Inside,
        );
        text::paint_aligned(
            ui.painter(),
            text_rect.center(),
            Align2::CENTER_CENTER,
            display(),
            TextStyle::gui(FONT_SIZE_INPUT).bold(),
            theme
                .paint_text_primary
                .gamma_multiply(DISABLED_INPUT_GROUP_OPACITY),
        );

        ui.memory_mut(|memory| memory.surrender_focus(id));
        ui.ctx().data_mut(|data| data.remove::<String>(id));
        return None;
    }
    let had_focus = ui.memory(|memory| memory.focused()) == Some(id);
    let mut text = if had_focus {
        ui.ctx()
            .data(|data| data.get_temp::<String>(id).unwrap_or_else(display))
    } else {
        display()
    };
    let mut stepped = false;
    if had_focus {
        if outline {
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    let egui::Event::Key {
                        key: key @ (Key::ArrowUp | Key::ArrowDown),
                        pressed: true,
                        modifiers: Modifiers::NONE,
                        ..
                    } = event
                    else {
                        return true;
                    };
                    text = step_outline_width(&text, *key == Key::ArrowUp).to_string();
                    stepped = true;
                    false
                });
            });
        } else if let Some(settings) = rw_addons::Addons::settings_for(ui.ctx())
            && settings.step_number(ui, &mut text)
        {
            stepped = true;
            if let Some(clamped) = parse_number(&text, minimum) {
                text = clamped.to_string();
            }
        }
    }
    if stepped {
        place_number_cursor(ui, id, &text);
    }
    input_frame(ui, rect, id, theme, CornerRadius::same(INPUT_RADIUS));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let response = child.add(
        TextInput::unframed(
            &mut text,
            text_rect,
            TextStyle::gui(FONT_SIZE_INPUT).bold(),
            theme.paint_text_primary,
        )
        .centered(true)
        .id(id),
    );
    // scratch-paint forms/input.css: every toolbar number input keeps Chromium's spin button.
    if let Some(up) = number_spinner(ui, rect, text_rect.right(), id, theme) {
        text = step_number(&text, up, minimum).to_string();
        place_number_cursor(ui, id, &text);
        response.request_focus();
        stepped = true;
    }
    if response.has_focus() {
        ui.ctx().data_mut(|data| data.insert_temp(id, text.clone()));
    } else {
        ui.ctx().data_mut(|data| data.remove::<String>(id));
    }
    if response.changed() || stepped {
        // LiveInputHOC uses Number(input.value), which maps an empty field to zero.
        if outline && text.is_empty() {
            return Some(0.0);
        }
        return parse_number(&text, minimum);
    }
    None
}

fn parse_number(text: &str, minimum: f64) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(minimum, MAX_STROKE_WIDTH))
}

fn step_outline_width(text: &str, up: bool) -> f64 {
    step_number(text, up, 0.0)
}

fn step_number(text: &str, up: bool, minimum: f64) -> f64 {
    let value = parse_number(text, minimum).unwrap_or(minimum);
    // Native number inputs step to the next integer when the current value is off-step.
    let next = if up {
        value.floor() + 1.0
    } else {
        value.ceil() - 1.0
    };
    next.clamp(minimum, MAX_STROKE_WIDTH)
}

fn place_number_cursor(ui: &Ui, id: Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(text.chars().count()),
            )));
        egui::TextEdit::store_state(ui.ctx(), id, state);
    }
    ui.ctx().request_repaint();
}

fn number_spinner(ui: &Ui, rect: Rect, left: f32, id: Id, theme: &Theme) -> Option<bool> {
    // scratch-paint forms/input.css leaves Chromium's inner spin button enabled.
    // The text box already reserves space to its right for the control.
    let right = rect.right() - 13.0; // forms/input.css:14 (12px padding) + 1px border
    let center = pos2((left + right) / 2.0, rect.center().y);
    let spinner = Rect::from_center_size(center, vec2(right - left, FONT_SIZE_INPUT));
    let up = Rect::from_min_max(spinner.min, pos2(spinner.right(), center.y));
    let down = Rect::from_min_max(pos2(spinner.left(), center.y), spinner.max);
    let visible = ui.rect_contains_pointer(rect) || ui.memory(|memory| memory.has_focus(id));
    let mut direction = None;
    for (half, up) in [(up, true), (down, false)] {
        let button = ui.interact(half, id.with(up), Sense::click());
        if visible {
            let color = if button.hovered() {
                theme.paint_text_primary
            } else {
                theme.paint_text_primary.gamma_multiply(0.65)
            };
            let tip = half.center() + vec2(0.0, if up { -1.0 } else { 1.0 });
            let base = vec2(0.0, if up { 1.0 } else { -1.0 });
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    tip,
                    tip + base + vec2(2.0, 0.0),
                    tip + base - vec2(2.0, 0.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        if button.clicked() {
            direction = Some(up);
        }
    }
    direction
}

/// Paint a fixed-tools / mode-tools title; the reference inherits the UA default black here.
fn chrome_label_color(theme: &Theme) -> Color32 {
    // These labels inherit CanvasText from the root color scheme.
    // scratch-gui lib/themes/global-styles.css:6-8, gui/dark.js:2,35
    theme.page_foreground
}

fn chrome_label(ui: &Ui, center_left: Pos2, text: &str, size: f32, theme: &Theme) -> f32 {
    paint_label_color(
        ui,
        center_left,
        text,
        TextStyle::gui(size).line_height(12.0),
        chrome_label_color(theme),
        theme.ui_white,
    )
}

fn chrome_bold_label(ui: &Ui, center_left: Pos2, text: &str, size: f32, theme: &Theme) -> f32 {
    paint_label_color(
        ui,
        center_left,
        text,
        TextStyle::gui(size).line_height(12.0).bold(),
        chrome_label_color(theme),
        theme.ui_white,
    )
}

/// Paint a caption with Chromium's LCD (subpixel) coverage onto an opaque `background`.
///
/// The reference is HTML inside a plain white box, so Chromium rasterizes every fixed-tools /
/// mode-tools caption with LCD. `tools/pixeldiff` measures that as colored fringes on the stems:
/// the `costumes-vector` toolbar region carries ~1.7k `>16/255` px that are exactly the
/// grayscale-vs-LCD difference. `text::paint_opaque` runs the same Skia rasterizer with
/// `alpha: false` (see `rw-theme/src/text/opaque.rs:96-190`); on non-web builds it does not
/// exist, so the grayscale painter stays.
fn paint_opaque_aligned(
    ui: &Ui,
    anchor: Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) -> f32 {
    let layout = text::layout(ui.ctx(), value, style, Overflow::Visible);
    // Same placement as `rw-theme/src/text.rs:614-621` (`aligned_position`), which is private.
    let mut position = align.anchor_size(anchor, layout.size).min;
    if align.y() == egui::Align::Center {
        position.y = position.y.round();
    }
    paint_layout_on_background(ui.painter(), position, &layout, color, background);
    layout.size.x
}

fn paint_layout_on_background(
    painter: &egui::Painter,
    position: Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    // Chromium only turns on subpixel coverage for fully opaque text: the `.mod-disabled` /
    // `.disabled` wrappers composite the control with `opacity < 1`
    // (scratch-paint components/button/button.css:16, components/input-group/input-group.css:18),
    // and the reference capture shows those captions as pure grayscale (chroma 0, e.g. the
    // disabled Group/Forward titles) while every enabled caption carries colored fringes
    // (chroma up to 148 on Costume/Copy).
    #[cfg(target_arch = "wasm32")]
    {
        if color.a() == u8::MAX
            && text::paint_opaque(
                painter.ctx(),
                painter,
                Rect::from_min_size(position, layout.size),
                layout,
                color,
                background,
            )
            .is_some()
        {
            return;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = background;
    layout.paint(painter, position, color);
}

fn paint_label_color(
    ui: &Ui,
    center_left: Pos2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) -> f32 {
    paint_opaque_aligned(
        ui,
        center_left,
        Align2::LEFT_CENTER,
        value,
        style,
        color,
        background,
    );
    text::measure(ui.ctx(), value, style).x
}

fn divider_cur(ui: &Ui, row: Rect, cur: &mut RowCursor, theme: &Theme) {
    // scratch-paint components/fixed-tools/fixed-tools.css:15-16 (8px padding + 1px dashed) + components/input-group/input-group.css:10 (8px margin) = 17px
    let x = cur.take(17.0);
    // Chromium rounds the group's border box (`BoxBorderPainter::CalculateSideRect` ->
    // `ToRoundedRect`) and draws the 1px right border inside it, so the device column is
    // `round(group_right) - 1` = `round(content_right + 9) - 1`. The reference capture puts
    // the Group/Ungroup line on x=538 and the Copy/Paste and Delete lines on x=367 and
    // x=436 (`tools/pixeldiff/reference/costumes-{vector,bitmap}/reference.png`); both land
    // on that rule, while the fractional CSS edge can be a whole pixel past it.
    let line_x = if cur.rtl {
        x + 8.5
    } else {
        (x + 8.0).round() + 0.5
    };
    dashed(
        ui.painter(),
        pos2(line_x, row.top()),
        pos2(line_x, row.top() + row.height().min(LABELED_HEIGHT)),
        theme,
    );
}

fn bitmap_fill_divider(ui: &Ui, row: Rect, cur: &mut RowCursor, theme: &Theme) {
    // scratch-paint components/paint-editor/paint-editor.css:36-46 (8px padding,
    // 1px dashed border, 2.85rem height) and components/input-group/input-group.css:9-14
    // (8px gap). Center the group in the 3rem row (components/mode-tools/mode-tools.css:5-9).
    let padding = 2.0 * GRID_UNIT;
    let border_width = 1.0;
    let x = cur.take(padding + border_width + 2.0 * GRID_UNIT);
    let line_x = (x + padding).floor() + border_width / 2.0;
    let top = (row.center().y - LABELED_HEIGHT / 2.0).round();
    dashed(
        ui.painter(),
        pos2(line_x, top),
        pos2(line_x, top + LABELED_HEIGHT),
        theme,
    );
}

fn mode_divider_cur(ui: &Ui, row: Rect, cur: &mut RowCursor, theme: &Theme) {
    // scratch-paint components/mode-tools/mode-tools.css:19-20 (12px padding + 1px dashed) + components/input-group/input-group.css:10 (8px margin) = 21px
    let x = cur.take(21.0);
    let line_x = if cur.rtl { x + 8.5 } else { x.ceil() + 12.5 };
    // .mod-labeled-icon-height is 2.85rem (46px) and starts 1px below the 48px row; Chromium
    // snaps the fractional top (159.0 or 146.1875, plus 1px) onto the first device pixel.
    let top = (row.top() + 1.0).round();
    dashed(
        ui.painter(),
        pos2(line_x, top),
        pos2(line_x, top + LABELED_HEIGHT),
        theme,
    );
}

fn compact_divider_cur(ui: &Ui, row: Rect, cur: &mut RowCursor, theme: &Theme) {
    let x = cur.take(9.0);
    dashed(
        ui.painter(),
        pos2(x + 4.5, row.top() + 1.2),
        pos2(x + 4.5, row.bottom() - 1.2),
        theme,
    );
}

/// `border-style: dashed` for a 1px CSS border, the only width scratch-paint uses
/// (paint-editor.css:20,36-42, mode-tools.css:18-24, fixed-tools.css:14-20).
fn dashed(painter: &egui::Painter, from: Pos2, to: Pos2, theme: &Theme) {
    dashed_line(painter, from, to, 1.0, theme.ui_black_transparent);
}

/// Chromium paints a dashed side as a single stroked line with a dash path effect, not as
/// hand-placed 3/2 pixel dashes. `blink::StyledStrokeData::DashEffectFromStrokeStyle`
/// (third_party/blink/renderer/platform/graphics/styled_stroke_data.cc:64-74,81-113) sizes
/// the dash to `DashLengthRatio` x thickness (3x below 3px, 2x above) and the gap to
/// `DashGapRatio` x thickness (2x below 3px, 1x above), then `SelectBestDashGap`
/// (:40-58) picks the dash count N or N+1 whose stretched gap deviates least from the
/// ideal, so the side starts and ends on a dash. Skia then antialiases both dash ends.
///
/// That is why the reference never shows a hard 3px/2px rhythm: the 605px
/// `.editor-container-top` rule gets 121 dashes of 3.0px with a 2.01667px gap (period
/// 5.01667px), and the 46px `.mod-dashed-border` dividers get 10 dashes of 3px with a
/// 1.77778px gap.
fn dashed_line(painter: &egui::Painter, from: Pos2, to: Pos2, thickness: f32, color: Color32) {
    let delta = to - from;
    if delta == Vec2::ZERO {
        return;
    }
    let horizontal = delta.x.abs() >= delta.y.abs();
    // Blink rounds the side to whole device pixels (BoxBorderPainter::CalculateSideRect ->
    // ToRoundedRect) before stroking, so the dash phase starts on an integer and the path
    // length is an integer.
    let start = if horizontal { from.x } else { from.y };
    let finish = if horizontal { to.x } else { to.y };
    let origin = start.round();
    let sign = if horizontal { delta.x } else { delta.y };
    let length = (finish.round() - origin).abs();
    if length <= 0.0 {
        return;
    }
    let sign = sign.signum();
    let Some((count, dash, gap)) = dashed_intervals(thickness, length) else {
        return;
    };
    // The 1px stroke covers one whole device-pixel row/column: Chromium draws it on the
    // centreline `side_rect.top + thickness / 2`.
    let centre = if horizontal { from.y } else { from.x };
    let band = (centre - thickness / 2.0).round();
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(count * 12);
    mesh.indices.reserve(count * 18);
    let mut quad = |lo: f32, hi: f32, coverage: f32| {
        if hi <= lo || coverage <= 0.0 {
            return;
        }
        let alpha = (f32::from(color.a()) * coverage.clamp(0.0, 1.0)).round() as u8;
        let color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        let (min, max) = if horizontal {
            (
                pos2(origin + sign * lo, band),
                pos2(origin + sign * hi, band + thickness),
            )
        } else {
            (
                pos2(band, origin + sign * lo),
                pos2(band + thickness, origin + sign * hi),
            )
        };
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(min, color);
        mesh.colored_vertex(pos2(max.x, min.y), color);
        mesh.colored_vertex(max, color);
        mesh.colored_vertex(pos2(min.x, max.y), color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    };
    let step = dash + gap;
    for i in 0..count {
        let from_dash = i as f32 * step;
        let to_dash = (from_dash + dash).min(length);
        if to_dash <= from_dash {
            continue;
        }
        // Skia paints the dashes in path order and antialiases each end against the pixel it
        // lands in, so a dash that starts or ends inside a device pixel only covers the
        // fraction it occupies there.
        let first = from_dash.ceil();
        let last = to_dash.floor();
        let lead = first.min(to_dash);
        quad(from_dash, lead, lead - from_dash);
        quad(first.max(from_dash), last.max(from_dash), 1.0);
        quad(last.max(from_dash), to_dash, to_dash - last);
    }
    if !mesh.vertices.is_empty() {
        painter.add(mesh);
    }
}

/// `SelectBestDashGap` (styled_stroke_data.cc:40-58) for an open path: returns the dash
/// count and the gap, choosing between `floor((length + gap) / (dash + gap))` dashes and one
/// more so that the side both starts and ends with a dash.
fn dashed_intervals(thickness: f32, length: f32) -> Option<(usize, f32, f32)> {
    // styled_stroke_data.cc:64-74
    let (dash_ratio, gap_ratio) = if thickness >= 3.0 {
        (2.0, 1.0)
    } else {
        (3.0, 2.0)
    };
    let dash = thickness * dash_ratio;
    let gap = thickness * gap_ratio;
    if length <= dash * 2.0 {
        // styled_stroke_data.cc:93-96 (no space for dashes at all)
        return None;
    }
    let two_dashes_with_gap = 2.0 * dash + gap;
    if length <= two_dashes_with_gap {
        // styled_stroke_data.cc:101-107 (exactly two proportionally sized dashes)
        let multiplier = length / two_dashes_with_gap;
        return Some((2, dash * multiplier, gap * multiplier));
    }
    let available = length + gap;
    let min_dashes = (available / (dash + gap)).floor();
    let min_gap = (length - min_dashes * dash) / (min_dashes - 1.0);
    let max_gap = (length - (min_dashes + 1.0) * dash) / min_dashes;
    if max_gap <= 0.0 || (min_gap - gap).abs() < (max_gap - gap).abs() {
        Some((min_dashes as usize, dash, min_gap))
    } else {
        Some((min_dashes as usize + 1, dash, max_gap))
    }
}

fn costume_font_style(family: &str, size: f32) -> TextStyle {
    rw_theme::text::CostumeFont::ALL
        .into_iter()
        .find(|font| font.name().eq_ignore_ascii_case(family))
        .map_or_else(
            || TextStyle::custom_family(family, size),
            |font| TextStyle::new(rw_theme::text::Font::Costume(font), size),
        )
}

fn dropdown(ui: &Ui, rect: Rect, key: &str, title: &str, theme: &Theme, rtl: bool) -> Response {
    dropdown_styled(
        ui,
        rect,
        key,
        title,
        TextStyle::gui(FONT_SIZE_DROPDOWN),
        theme,
        rtl,
        // scratch-paint components/dropdown/dropdown.css:10 (color: $looks-secondary)
        theme.looks_secondary,
    )
}

fn dropdown_styled(
    ui: &Ui,
    rect: Rect,
    key: &str,
    title: &str,
    style: TextStyle,
    theme: &Theme,
    rtl: bool,
    label_color: Color32,
) -> Response {
    // scratch-paint components/dropdown/dropdown.jsx:51-70: the dropdown is a plain `<div>` holding
    // its children and caret, so upstream has no `title` (no tooltip when the text is elided).
    let response = ui
        .interact(rect, ui.scope_id().with(key), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    // scratch-paint components/dropdown/dropdown.css:6-11 (border: 1px solid, border-radius: 5px, padding: .5rem)
    ui.painter().rect_stroke(
        rect,
        DROPDOWN_RADIUS,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    let max_w = (rect.width() - 32.0).max(8.0);
    let layout = text::layout(ui.ctx(), title, style, Overflow::Ellipsis(max_w));
    if rtl {
        let label_clip = Rect::from_min_max(
            pos2(rect.left() + 20.0, rect.top()),
            pos2(rect.right() - 9.0, rect.bottom()),
        );
        let pos = pos2(
            rect.right() - 9.0 - layout.size.x,
            rect.center().y - layout.size.y / 2.0,
        );
        layout.paint(&ui.painter().with_clip_rect(label_clip), pos, label_color);
        CARET.paint(
            ui,
            Rect::from_center_size(
                rect.left_center() + vec2(13.0, 0.0),
                Vec2::splat(DROPDOWN_CARET_SIZE),
            ),
            Some(theme.looks_secondary),
            255,
        );
    } else {
        let label_clip = Rect::from_min_max(
            pos2(rect.left() + 9.0, rect.top()),
            pos2(rect.right() - 20.0, rect.bottom()),
        );
        let pos = pos2(rect.left() + 9.0, rect.center().y - layout.size.y / 2.0);
        layout.paint(&ui.painter().with_clip_rect(label_clip), pos, label_color);
        CARET.paint(
            ui,
            Rect::from_center_size(
                rect.right_center() - vec2(13.0, 0.0),
                Vec2::splat(DROPDOWN_CARET_SIZE),
            ),
            Some(theme.looks_secondary),
            255,
        );
    }
    response
}

fn font_menu_row(
    ui: &mut Ui,
    title: &str,
    theme: &Theme,
    style: TextStyle,
    rtl: bool,
) -> (bool, bool) {
    // scratch-paint components/font-dropdown/font-dropdown.css:8-11 (width: 8.5rem = 136px, padding: 8px 12px)
    let (rect, response) = ui.allocate_exact_size(vec2(FONT_DROPDOWN_WIDTH, 36.0), Sense::click());
    let hovered = response.hovered();
    // scratch-paint components/font-dropdown/font-dropdown.css:13-20.
    let hover = ui.ctx().animate_bool_with_time_and_easing(
        response.id,
        hovered,
        0.1,
        egui::emath::ease_in_ease_out,
    );
    if hover > 0.0 {
        ui.painter()
            .rect_filled(rect, 0.0, theme.looks_secondary.gamma_multiply(hover));
    }
    let max_w = (rect.width() - 24.0).max(8.0);
    let layout = text::layout(ui.ctx(), title, style, Overflow::Ellipsis(max_w));
    // scratch-paint components/font-dropdown/font-dropdown.jsx:86-137: the menu rows are
    // `<Button>`s wrapping a `<DisplayFont>` span with no `title`, so upstream has no tooltip.
    let clip = rect.shrink2(vec2(10.0, 0.0));
    let pos = if rtl {
        pos2(
            rect.right() - 3.0 * GRID_UNIT - layout.size.x,
            rect.center().y - layout.size.y / 2.0,
        )
    } else {
        pos2(
            rect.left() + 3.0 * GRID_UNIT,
            rect.center().y - layout.size.y / 2.0,
        )
    };
    layout.paint(
        &ui.painter().with_clip_rect(clip),
        pos,
        theme.text_primary.lerp_to_gamma(Color32::WHITE, hover),
    );
    (
        response.on_hover_cursor(CursorIcon::PointingHand).clicked(),
        hovered,
    )
}

fn popup<'a>(response: &Response, theme: &Theme, keep_open: bool) -> egui::Popup<'a> {
    // scratch-paint components/color-picker/color-picker.css:16-24 (padding: 4px, border-radius: 4px, border: 1px, box-shadow: 0 0 8px 1px)
    let border = composite_over(theme.ui_black_transparent, theme.paint_popover_background);
    let frame = egui::Frame::new()
        .inner_margin(GRID_UNIT as i8)
        .corner_radius(CornerRadius::same(BORDER_RADIUS as u8))
        .fill(theme.paint_popover_background)
        .stroke(Stroke::new(1.0, border))
        .shadow(egui::Shadow {
            offset: [0, 0],
            blur: 8,
            spread: 1,
            color: theme.shadow,
        });
    egui::Popup::menu(response)
        .frame(frame)
        .close_behavior(if keep_open {
            egui::PopupCloseBehavior::CloseOnClickOutside
        } else {
            egui::PopupCloseBehavior::CloseOnClick
        })
}

#[allow(clippy::too_many_arguments)]
fn menu_row_sized(
    ui: &mut Ui,
    title: &str,
    icon: Option<Icon>,
    enabled: bool,
    theme: &Theme,
    style: TextStyle,
    width: f32,
    rtl: bool,
) -> bool {
    // scratch-paint components/fixed-tools/fixed-tools.css:102-135 (padding: calc(3 * $grid-unit) = 12px, icon 20x20 + 8px gap)
    let (rect, mut response) = ui.allocate_exact_size(
        vec2(width, 36.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    if response.hovered() && enabled {
        ui.painter().rect_filled(rect, 0.0, theme.looks_transparent);
    }
    let color = theme
        .text_primary
        .gamma_multiply(if enabled { 1.0 } else { 0.5 });
    let pad = 3.0 * GRID_UNIT;
    let icon_step = SMALL_BUTTON_ICON + 2.0 * GRID_UNIT;
    if rtl {
        let mut right = rect.right() - pad;
        if let Some(icon) = icon {
            icon.paint(
                ui,
                Rect::from_center_size(
                    pos2(right - SMALL_BUTTON_ICON / 2.0, rect.center().y),
                    Vec2::splat(SMALL_BUTTON_ICON),
                ),
                Some(theme.looks_secondary),
                if enabled { 255 } else { DISABLED_BUTTON_ALPHA },
            );
            right -= icon_step;
        }
        text::paint_aligned(
            ui.painter(),
            pos2(right, rect.center().y),
            Align2::RIGHT_CENTER,
            title,
            style,
            color,
        );
    } else {
        let mut left = rect.left() + pad;
        if let Some(icon) = icon {
            icon.paint(
                ui,
                Rect::from_center_size(
                    pos2(left + SMALL_BUTTON_ICON / 2.0, rect.center().y),
                    Vec2::splat(SMALL_BUTTON_ICON),
                ),
                Some(theme.looks_secondary),
                if enabled { 255 } else { DISABLED_BUTTON_ALPHA },
            );
            left += icon_step;
        }
        text::paint_aligned(
            ui.painter(),
            pos2(left, rect.center().y),
            Align2::LEFT_CENTER,
            title,
            style,
            color,
        );
    }
    response.clicked() && enabled
}

#[cfg(test)]
mod tests {
    use super::{dashed_intervals, parse_number, step_outline_width, swatch_background};
    use egui::Color32;

    /// Bug #44: the "no fill / no outline" swatch keeps a WHITE background in Dark mode too,
    /// because scratch-paint paints the CSS keyword `white`, not the themed `$ui-white`
    /// (components/color-button/color-button.jsx:14-16, components/color-picker/color-picker.jsx:159-160;
    /// scratch-gui src/lib/themes/gui/dark.js:14 makes `$ui-white` `#111111`).
    #[test]
    fn null_swatch_colours_stay_white_in_dark_mode() {
        assert_eq!(swatch_background(None), Color32::WHITE);
        assert_eq!(
            swatch_background(Some(Color32::from_rgb(0x99, 0x66, 0xFF))),
            Color32::from_rgb(0x99, 0x66, 0xFF)
        );
    }

    #[test]
    fn outline_width_steps_from_four_and_stays_within_bounds() {
        assert_eq!(step_outline_width("4", false), 3.0);
        assert_eq!(step_outline_width("4", true), 5.0);
        assert_eq!(step_outline_width("4.5", false), 4.0);
        assert_eq!(step_outline_width("4.5", true), 5.0);
        assert_eq!(step_outline_width("0", false), 0.0);
        assert_eq!(step_outline_width("100", true), 100.0);
        assert_eq!(parse_number("-1", 0.0), Some(0.0));
        assert_eq!(parse_number("101", 0.0), Some(100.0));
        assert_eq!(parse_number("NaN", 0.0), None);
    }

    /// `SelectBestDashGap` (styled_stroke_data.cc:40-58) must reproduce the two intervals the
    /// reference captures actually show, otherwise every dashed rule drifts a fraction of a
    /// pixel per dash.
    #[test]
    fn chromium_stretches_the_dash_gap_to_end_on_a_dash() {
        // paint-editor.css:20 across the 605px paint-editor content box: the floor count wins
        // and its 120 gaps absorb 242px.
        let (count, dash, gap) = dashed_intervals(1.0, 605.0).unwrap();
        assert_eq!(count, 121);
        assert!((dash - 3.0).abs() < 1e-4);
        assert!((gap - 242.0 / 120.0).abs() < 1e-4);
        // fixed-tools.css:15 across the 46px .mod-dashed-border: the extra dash wins instead,
        // so 9 gaps absorb 16px.
        let (count, dash, gap) = dashed_intervals(1.0, 46.0).unwrap();
        assert_eq!(count, 10);
        assert!((dash - 3.0).abs() < 1e-4);
        assert!((gap - 16.0 / 9.0).abs() < 1e-4);
    }
}
