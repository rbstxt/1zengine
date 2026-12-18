//! Port of TurboWarp's `variable-manager` addon (`addons/variable-manager/userscript.js`,
//! `addons/variable-manager/style.css`).
//!
//! Every size and colour below is taken from the reference checkout
//! `reference/scratch-gui/src/addons/addons/variable-manager/` and the scratch-gui stylesheets the
//! addon inherits (`components/asset-panel/asset-panel.css`, `components/forms/input.css`).
//! Numbers marked "measured" were read off Reference TurboWarp at 1280×720, DPR 1.
//!
//! Copyright (C) 2021-2023 Scratch Addons contributors
//! SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;

use egui::{Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_core::AppState;
use rw_theme::{
    Mode, TextInput, Theme,
    text::{self, Overflow, TextStyle},
};
use serde::Deserialize;
use serde_json::json;

use crate::Addons;

// ---------------------------------------------------------------------------------------------
// Metrics — `addons/variable-manager/style.css`
// ---------------------------------------------------------------------------------------------

/// `.sa-var-manager { padding: 18px }` — style.css:20.
const PANEL_PADDING: f32 = 18.0;
/// `.asset-panel_wrapper { border: 1px solid $ui-black-transparent }` — asset-panel.css:7.
const PANEL_BORDER: f32 = 1.0;
/// `[dir="ltr"] .wrapper { border-top-right-radius: $space; border-bottom-right-radius: $space }`
/// — asset-panel.css:13-16 ($space = 0.5rem = 8px, css/units.css:4).
const PANEL_RADIUS: u8 = 8;

/// `.sa-var-manager-searchbox { width: 25% }` — style.css:28.
const SEARCH_WIDTH_FRACTION: f32 = 0.25;
/// `.input-form { height: 2rem }` — components/forms/input.css:5 (2rem = 32px).
const SEARCH_HEIGHT: f32 = 32.0;
/// `.sa-var-manager-searchbox { border-radius: 4px }` — style.css:32 (overrides input.css:17).
const SEARCH_RADIUS: u8 = 4;
/// `.sa-var-manager-searchbox { margin-bottom: 4px }` — style.css:29.
const SEARCH_MARGIN_BOTTOM: f32 = 4.0;
/// `.sa-var-manager-searchbox { font-size: 0.75rem }` — style.css:36 (12px), with
/// `.input-form { font-weight: bold }` — components/forms/input.css:10.
const SEARCH_FONT_SIZE: f32 = 12.0;
/// `.sa-var-manager-searchbox { padding: 8px; padding-right: 32px }` — style.css:30-31.
const SEARCH_PAD_START: f32 = 8.0;
const SEARCH_PAD_END: f32 = 32.0;
/// `.sa-var-manager-searchbox { background-size: 18px 18px }` — style.css:34.
const SEARCH_ICON: f32 = 18.0;
/// `.sa-var-manager-searchbox { background-position: calc(100% - 7px) center }` — style.css:35.
const SEARCH_ICON_INSET: f32 = 7.0;
/// `.input-form { border-width: 1px }` — components/forms/input.css:14.
const SEARCH_BORDER: f32 = 1.0;

/// `.sa-var-manager-heading { font-size: large; margin: 6px 0 }` — style.css:58-60.
/// `large` is an absolute CSS size keyword (18px), independent of the 13.6px parent.
const HEADING_FONT_SIZE: f32 = 18.0;
const HEADING_MARGIN: f32 = 6.0;
/// Line box of an 18px bold Helvetica run (`line-height: normal`, style.css:55-61); measured:
/// the `.sa-var-manager-heading` span is 22px tall.
const HEADING_LINE_HEIGHT: f32 = 22.0;

/// `.asset-panel_wrapper { font-size: 0.85rem }` — components/asset-panel/asset-panel.css:10;
/// the cells inherit 13.6px through `button, input, … { font: inherit }`.
const ROW_FONT_SIZE: f32 = 13.6;
/// `.sa-var-manager * > input { padding: 8px }` — style.css:74, and
/// `.sa-var-manager-value > textarea { padding: 8px }` — style.css:82.
const CELL_PADDING: f32 = 8.0;
/// `.sa-var-manager td { border: 1px solid $ui-black-transparent }` — style.css:119-122.
const CELL_BORDER: f32 = 1.0;
/// `.sa-var-manager .sa-var-manager-value { width: 75% }` — style.css:67-69 (name keeps 25%).
const VALUE_WIDTH_FRACTION: f32 = 0.75;
/// Measured pitch of a one-line variable row: the 32.5px `<input>` plus the collapsed 1px cell
/// border (style.css:71-77 + 119-122).
const ROW_HEIGHT: f32 = 33.5;
/// The row's border box starts half a pixel above the cell content (collapsed border + the input's
/// 0.5px inline centring); measured: row 181.5, input 182.
const CELL_VERTICAL_INSET: f32 = 0.5;
/// `.sa-var-manager-value > textarea { line-height: 2em }` — style.css:85 (2 × 13.6px = 27.2px).
const LIST_LINE_HEIGHT: f32 = 27.2;
/// A `<textarea>` defaults to `rows="2"`, so an empty list is two line boxes tall.
const LIST_MIN_LINES: usize = 2;
/// Measured difference between a list row and its textarea border box (74.5 − 70, 102.5 − 98).
/// The textarea is an inline-block, so its cell also holds the 2px collapsed borders plus the
/// baseline strut Chromium leaves under the box.
const LIST_ROW_SLACK: f32 = 4.5;

/// `.sa-var-manager-too-big { opacity: 0.8 }` — style.css:99.
const TOO_BIG_OPACITY: f32 = 0.8;
/// `updateValue()` size guards — userscript.js:99-103.
const MAX_SAFE_VALUE_LENGTH: usize = 1_000_000;
const MAX_SAFE_LIST_LENGTH: usize = 5_000_000;

/// `newValue.length` in `updateValue()` (userscript.js:99-103) is a JavaScript string length,
/// i.e. UTF-16 code units, not UTF-8 bytes. A value of 600_000 `😀` is 600_000 in JS but
/// 2_400_000 bytes in UTF-8, so the byte check would wrongly flag it as oversized.
fn js_string_length(value: &str) -> usize {
    value.encode_utf16().count()
}

/// Chrome's default `::placeholder` foreground in both themes; the addon never overrides it
/// (style.css:26-37) — measured rgb(117,117,117) on Reference TurboWarp light and dark.
const PLACEHOLDER: Color32 = Color32::from_rgb(0x75, 0x75, 0x75);

/// The `.sa-var-manager` text colour. The addon sets no `color`, so the manager and its plain
/// `<input>`s inherit the document colour, which `color-scheme`
/// (lib/themes/gui/light.js:2 / gui/dark.js:2) resolves to CanvasText: black in light, white in
/// dark. (Not `$text-primary`, which is what the search box explicitly asks for.)
fn canvas_text(theme: &Theme) -> Color32 {
    match theme.mode {
        Mode::Dark => Color32::WHITE,
        Mode::Light => Color32::BLACK,
    }
}

/// `.sa-var-manager-searchbox { width: 25% }` of the padded content box (style.css:28).
fn search_width(content_width: f32) -> f32 {
    content_width * SEARCH_WIDTH_FRACTION
}

/// `.sa-var-manager .sa-var-manager-value { width: 75% }` of the collapsed content box, so the
/// name/value divider sits this far from the table's left edge (style.css:67-69, 113-122).
/// Measured on Reference TurboWarp: a 744px table puts the divider at +186.25, leaving cells of
/// 185.75px and 557.25px.
fn column_split(row_width: f32) -> f32 {
    let inner = (row_width - CELL_BORDER).max(0.0);
    CELL_BORDER * 0.5 + inner * (1.0 - VALUE_WIDTH_FRACTION)
}

/// Border-box width of the value cell (style.css:67-69).
fn value_width(row_width: f32) -> f32 {
    (row_width - CELL_BORDER).max(0.0) * VALUE_WIDTH_FRACTION
}

/// `.sa-var-manager-value > textarea { padding: 8px; line-height: 2em }` (style.css:79-87).
/// `resizeInputIfList()` assigns `scrollHeight` (an integer) back to the height, so the border box
/// is the rounded line-box total; measured 70px for 2 rows, 98px for 3 and 152px for 5.
fn list_value_height(lines: usize) -> f32 {
    let lines = lines.max(LIST_MIN_LINES);
    (lines as f32 * LIST_LINE_HEIGHT + CELL_PADDING * 2.0).round()
}

/// Height of one table row. The list `<textarea>` is an inline-block, so its cell also holds the
/// 2px collapsed borders and the ~2.5px baseline strut below it; measured 74.5px for the 70px
/// empty textarea and 102.5px for a 3-line one.
fn row_height(is_list: bool, value_lines: usize) -> f32 {
    if is_list {
        list_value_height(value_lines) + LIST_ROW_SLACK
    } else {
        ROW_HEIGHT
    }
}

/// Distance from the top of the padded content box to the first section heading:
/// 32px search + 4px margin-bottom + 6px heading margin-top (style.css:26-37, 55-61).
/// Reference TurboWarp puts the heading top at 92 + 61 = 153 with an 18px padding and 1px border.
const CONTENT_TO_HEADING: f32 = SEARCH_HEIGHT + SEARCH_MARGIN_BOTTOM + HEADING_MARGIN;

#[derive(Default)]
pub(crate) struct VariableManager {
    search: String,
    rows: Vec<VarEntry>,
    editing: Option<EditingCell>,
    refresh_at: f64,
    dirty_version: u64,
    last_target: Option<String>,
    /// `WrappedVariable.ignoreTooBig` per row key (userscript.js:88, 228-231).
    revealed: HashSet<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VarEntry {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    is_cloud: bool,
    is_local: bool,
    target_id: String,
    value: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct VariablesPayload {
    #[serde(default)]
    local: Vec<VarEntry>,
    #[serde(default)]
    global: Vec<VarEntry>,
}

fn parse_variables_payload(value: serde_json::Value) -> Option<Vec<VarEntry>> {
    if value.is_object() {
        let mut payload: VariablesPayload = serde_json::from_value(value).ok()?;
        let mut rows = Vec::with_capacity(payload.local.len() + payload.global.len());
        rows.append(&mut payload.local);
        rows.append(&mut payload.global);
        return Some(rows);
    }
    serde_json::from_value::<Vec<VarEntry>>(value).ok()
}

enum EditingCell {
    Name {
        key: String,
        target_id: String,
        id: String,
        draft: String,
        focus: bool,
    },
    Value {
        key: String,
        target_id: String,
        id: String,
        is_list: bool,
        draft: String,
        focus: bool,
    },
}

/// The addon's tab icon (`addons/variable-manager/icon.svg`, fill `#855cd6`).
const TAB_ICON_SVG: &[u8] = include_bytes!("../assets/icons/variable-manager.svg");
/// The addon's search glyph (`addons/variable-manager/search.svg`, fill `#D3D3D3`).
const SEARCH_ICON_SVG: &[u8] = include_bytes!("../assets/icons/search.svg");

/// `addon.tab.recolorable()` rewrites the SVG's `#855cd6` to `--looks-secondary`
/// (`addons/api.js:678-697`). `.tab img { filter: grayscale(100%) }` then grayscales it while the
/// tab is not selected and `.tab.is-selected img { filter: none }` keeps the accent
/// (`components/gui/gui.css:137-161`), so `color` is the accent for the selected tab and
/// [`Theme::css_grayscale`] of it otherwise. Tinting a `#855cd6` source can never produce either
/// (tint multiplies the source channels), so the fill is rewritten instead.
pub fn paint_tab_icon(ui: &Ui, rect: Rect, color: Color32) {
    let svg = core::str::from_utf8(TAB_ICON_SVG).unwrap_or_default();
    // egui treats '#' as a URI fragment delimiter when checking the SVG extension.
    let rgb = format!("{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
    let svg = svg.replace("#855cd6", &format!("#{rgb}"));
    egui::Image::new(egui::ImageSource::Bytes {
        uri: format!("bytes://addon-icons/variable-manager-{rgb}.svg").into(),
        bytes: egui::load::Bytes::Shared(svg.into_bytes().into()),
    })
    .paint_at(ui, rect);
}

/// `.sa-var-manager-searchbox { background-image: url("search.svg") }` (style.css:27): the
/// material search glyph, which the reference fills with `#D3D3D3`
/// (`addons/variable-manager/search.svg`). The RustWarp copy of that glyph has no `fill`, so the
/// colour is set on the root (paths that opt out keep their own `fill="none"`).
fn search_icon() -> egui::Image<'static> {
    const FILL: &str = "#D3D3D3";
    let svg = core::str::from_utf8(SEARCH_ICON_SVG).unwrap_or_default();
    let svg = svg.replacen("<svg ", &format!("<svg fill=\"{FILL}\" "), 1);
    egui::Image::new(egui::ImageSource::Bytes {
        uri: "bytes://addon-icons/variable-manager-search.svg".into(),
        bytes: egui::load::Bytes::Shared(svg.into_bytes().into()),
    })
}

/// `updateValue()` — userscript.js:92-116.
fn value_text(value: &serde_json::Value, is_list: bool) -> String {
    if is_list {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|v| match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    } else {
        match value {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Null => String::new(),
            other => other.to_string(),
        }
    }
}

/// Line count of a list value inside the value column, whose `<textarea>` is its full border box
/// (`resizeInputIfList()`, userscript.js:129-137).
fn list_lines(ui: &Ui, text: &str, row_width: f32, style: TextStyle) -> usize {
    let width = (value_width(row_width) - CELL_PADDING * 2.0).max(1.0);
    text::layout(
        ui.ctx(),
        text,
        style.line_height(LIST_LINE_HEIGHT),
        Overflow::Wrap(width),
    )
    .lines
    .len()
}

impl Addons {
    pub fn variable_manager_enabled(&self) -> bool {
        self.active.enabled("variable-manager")
    }

    pub fn show_variable_manager(&mut self, ui: &mut Ui, state: &AppState, theme: &Theme) {
        let now = ui.input(|i| i.time);
        let editing_target = state.editing_target.clone();
        let target_changed = self.variables.last_target != editing_target;
        if target_changed {
            self.variables.last_target = editing_target;
            self.variables.editing = None;
            self.variables.revealed.clear();
            self.variables.refresh_at = 0.0;
        }
        let needs_poll = self.variables.rows.is_empty()
            || target_changed
            || now >= self.variables.refresh_at;
        if needs_poll {
            if let Some(value) = self.invoke("getVariables", &json!({}))
                && let Some(parsed) = parse_variables_payload(value)
            {
                self.variables.rows = parsed;
            }
            self.variables.refresh_at = now + if state.running { 0.2 } else { 0.5 };
        }
        if state.running {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }

        let area = ui.available_rect_before_wrap();
        let rtl = rw_i18n::is_rtl();

        // `.asset-panel_wrapper` (asset-panel.css:4-21) merged with `.sa-var-manager`
        // (style.css:18-24): `$assets-background` fill, a 1px `$ui-black-transparent` border, and
        // an 8px radius on the inline-end side only.
        let radius = CornerRadius {
            nw: if rtl { PANEL_RADIUS } else { 0 },
            ne: if rtl { 0 } else { PANEL_RADIUS },
            sw: if rtl { PANEL_RADIUS } else { 0 },
            se: if rtl { 0 } else { PANEL_RADIUS },
        };
        ui.painter().rect(
            area,
            radius,
            theme.assets_background,
            Stroke::new(PANEL_BORDER, theme.ui_black_transparent),
            StrokeKind::Inside,
        );

        let content = area.shrink(PANEL_PADDING + PANEL_BORDER);
        if content.width() < 40.0 || content.height() < 40.0 {
            return;
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(content.intersect(child.clip_rect()));
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);

        let text_color = canvas_text(theme);
        let row_style = TextStyle::gui(ROW_FONT_SIZE);
        let heading_style = TextStyle::gui(HEADING_FONT_SIZE).bold();
        let query = self.variables.search.trim().to_lowercase();
        let rows_snapshot = self.variables.rows.clone();
        let matches =
            |row: &VarEntry| query.is_empty() || row.name.to_lowercase().contains(&query);
        // `fullReload()` splits the editing target's variables from the stage's
        // (userscript.js:285-294); `handleSearch()` filters by name only (userscript.js:118-127).
        let local_rows: Vec<&VarEntry> = rows_snapshot
            .iter()
            .filter(|r| r.is_local && matches(r))
            .collect();
        let stage_rows: Vec<&VarEntry> = rows_snapshot
            .iter()
            .filter(|r| !r.is_local && matches(r))
            .collect();

        let frozen = self.variables.editing.is_some();
        let mut pending_rename: Option<(String, String, String)> = None;
        let mut pending_value: Option<(String, String, serde_json::Value)> = None;

        // `.sa-var-manager { overflow-y: auto }` — style.css:21-23. The search box scrolls with
        // the rows in the reference because it is a child of the same overflow container.
        egui::ScrollArea::vertical()
            .id_salt("sa-var-manager-scroll")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let width = ui.available_width();
                self.show_search(ui, width, theme, rtl);

                let sections = [
                    (
                        rw_i18n::addon_msg_or(
                            "variable-manager/for-this-sprite",
                            "Variables for this sprite",
                        ),
                        &local_rows,
                    ),
                    (
                        rw_i18n::addon_msg_or(
                            "variable-manager/for-all-sprites",
                            "Variables for all sprites",
                        ),
                        &stage_rows,
                    ),
                ];
                for (heading, entries) in sections {
                    // `updateHeadingVisibility()` sets `display: none` on an empty section's
                    // heading (userscript.js:62-68); an empty table is 0px tall, so the section
                    // contributes nothing at all.
                    if entries.is_empty() {
                        continue;
                    }
                    // `.sa-var-manager-heading { margin-top: 6px }` — style.css:59.
                    ui.add_space(HEADING_MARGIN);
                    let (hdr_rect, _) =
                        ui.allocate_exact_size(vec2(width, HEADING_LINE_HEIGHT), Sense::hover());
                    let layout = text::layout(ui.ctx(), heading, heading_style, Overflow::Visible);
                    let position = pos2(
                        hdr_rect.left(),
                        hdr_rect.center().y - layout.size.y * 0.5,
                    );
                    layout.paint(ui.painter(), position, text_color);
                    // `.sa-var-manager-heading { margin-bottom: 6px }` — style.css:60.
                    ui.add_space(HEADING_MARGIN);

                    self.show_rows(
                        ui,
                        width,
                        entries,
                        theme,
                        rtl,
                        text_color,
                        row_style,
                        frozen,
                        &mut pending_rename,
                        &mut pending_value,
                    );
                }
            });

        if let Some((target_id, id, name)) = pending_rename {
            self.invoke(
                "renameVariable",
                &json!({ "targetId": target_id, "id": id, "name": name }),
            );
            self.variables.dirty_version = self.variables.dirty_version.wrapping_add(1);
            self.variables.refresh_at = 0.0;
        }
        if let Some((target_id, id, value)) = pending_value {
            self.invoke(
                "setVariableValue",
                &json!({ "targetId": target_id, "id": id, "value": value }),
            );
            self.variables.dirty_version = self.variables.dirty_version.wrapping_add(1);
            self.variables.refresh_at = 0.0;
        }
    }

    /// The `.sa-var-manager-searchbox` input plus its `search.svg` background (style.css:26-43).
    fn show_search(&mut self, ui: &mut Ui, available: f32, theme: &Theme, rtl: bool) {
        let width = search_width(available);
        let (rect, _) = ui.allocate_exact_size(vec2(width, SEARCH_HEIGHT), Sense::hover());
        // `.sa-var-manager-searchbox { margin-bottom: 4px }` — style.css:29.
        ui.add_space(SEARCH_MARGIN_BOTTOM);

        let id = Id::unique("sa-var-manager-search");
        let bg_slot = ui.painter().add(egui::Shape::Noop);
        let inner = rect.shrink(SEARCH_BORDER);
        // `[dir="rtl"] .sa-var-manager-searchbox { padding-right: 8px; padding-left: 32px }`.
        let (start, end) = if rtl {
            (SEARCH_PAD_END, SEARCH_PAD_START)
        } else {
            (SEARCH_PAD_START, SEARCH_PAD_END)
        };
        let text_rect = Rect::from_min_max(
            pos2(inner.left() + start, inner.top()),
            pos2(inner.right() - end, inner.bottom()),
        );
        let style = TextStyle::gui(SEARCH_FONT_SIZE).bold();
        let response = ui
            .add(
                TextInput::unframed(
                    &mut self.variables.search,
                    text_rect,
                    style,
                    theme.text_primary,
                )
                .id(id)
                .width(text_rect.width().max(1.0))
                .right_aligned(rtl),
            )
            .on_hover_cursor(egui::CursorIcon::Text);

        // `.input-form` / `:hover` / `:focus` — components/forms/input.css:12-42. The form's
        // `:hover` covers the whole 25%-wide field including the `search.svg` background area,
        // while `TextInput` only owns the padded text box, so the field rect is hit-tested too.
        let focused = response.has_focus();
        let hovered = response.hovered()
            || ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| rect.contains(p));
        let border = if focused || hovered {
            theme.looks_secondary
        } else {
            theme.ui_black_transparent
        };
        let corner = CornerRadius::same(SEARCH_RADIUS);
        let fill = egui::epaint::RectShape::new(
            rect,
            corner,
            theme.input_background,
            Stroke::new(SEARCH_BORDER, border),
            StrokeKind::Inside,
        );
        if focused {
            // `box-shadow: 0 0 0 0.25rem $looks-transparent` — input.css:41 (4px).
            let ring = rw_theme::shadows::FOCUS_RING.egui(theme.looks_transparent);
            ui.painter().set(bg_slot, fill);
            ui.painter().add(ring.as_shape(rect, corner));
        } else {
            ui.painter().set(bg_slot, egui::Shape::Rect(fill));
        }

        // `background-position: calc(100% - 7px) center; background-size: 18px 18px`
        // — style.css:34-35.
        let icon_rect = Rect::from_center_size(
            pos2(
                if rtl {
                    rect.left() + SEARCH_BORDER + SEARCH_ICON_INSET + SEARCH_ICON * 0.5
                } else {
                    rect.right() - SEARCH_BORDER - SEARCH_ICON_INSET - SEARCH_ICON * 0.5
                },
                rect.center().y,
            ),
            vec2(SEARCH_ICON, SEARCH_ICON),
        );
        search_icon().paint_at(ui, icon_rect);

        if self.variables.search.is_empty() {
            let placeholder = rw_i18n::addon_msg_or("variable-manager/search", "Search");
            let clip = ui.painter_at(text_rect);
            let layout = text::layout(ui.ctx(), placeholder, style, Overflow::Visible);
            let position = pos2(
                if rtl {
                    text_rect.right() - layout.size.x
                } else {
                    text_rect.left()
                },
                text_rect.center().y - layout.size.y * 0.5,
            );
            layout.paint(&clip, position, PLACEHOLDER);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_rows(
        &mut self,
        ui: &mut Ui,
        width: f32,
        entries: &[&VarEntry],
        theme: &Theme,
        rtl: bool,
        text_color: Color32,
        row_style: TextStyle,
        frozen: bool,
        pending_rename: &mut Option<(String, String, String)>,
        pending_value: &mut Option<(String, String, serde_json::Value)>,
    ) {
        let split = column_split(width);
        let rows_height = entries
            .iter()
            .map(|entry| {
                let is_list = entry.kind == "list";
                let lines = if is_list {
                    list_lines(ui, &value_text(&entry.value, true), width, row_style)
                } else {
                    1
                };
                row_height(is_list, lines)
            })
            .sum::<f32>();
        // `border-collapse: collapse` centres the shared border on the grid line, so the table's
        // border box extends half a border past the first and last row (style.css:113-122).
        let height = rows_height + CELL_BORDER;
        let (table, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

        // `.sa-var-manager table { border-collapse: collapse }` + `.sa-var-manager td { border:
        // 1px solid $ui-black-transparent }` — style.css:113-122. Collapsed borders share one
        // line, so each boundary is painted once. `border-radius: 5px` has no effect on collapsed
        // borders in Blink (measured: the reference corners are square).
        ui.painter().rect_stroke(
            table,
            CornerRadius::ZERO,
            Stroke::new(CELL_BORDER, theme.ui_black_transparent),
            StrokeKind::Inside,
        );
        let ppp = ui.pixels_per_point();
        let snap = |value: f32| (value * ppp).round() / ppp;
        let divider = if rtl {
            table.right() - split
        } else {
            table.left() + split
        };
        // Collapsed borders land on one device-pixel column in Blink (measured: a single
        // rgb(217,217,217) column), so snap the shared rule instead of antialiasing it.
        let rule_x = snap(divider + CELL_BORDER * 0.5) - CELL_BORDER * 0.5;
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(rule_x, table.top()),
                pos2(rule_x + CELL_BORDER, table.bottom()),
            ),
            CornerRadius::ZERO,
            theme.ui_black_transparent,
        );

        let mut y = table.top() + CELL_BORDER * 0.5;
        for entry in entries.iter() {
            let is_list = entry.kind == "list";
            let key = format!("{}:{}", entry.target_id, entry.id);
            let text = value_text(&entry.value, is_list);
            let lines = if is_list {
                list_lines(ui, &text, width, row_style)
            } else {
                1
            };
            let pitch = row_height(is_list, lines);
            let row = Rect::from_min_size(pos2(table.left(), y), vec2(width, pitch));
            if y > table.top() + CELL_BORDER * 0.5 {
                let row_y = snap(y + CELL_BORDER * 0.5) - CELL_BORDER * 0.5;
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        pos2(table.left(), row_y),
                        pos2(table.right(), row_y + CELL_BORDER),
                    ),
                    CornerRadius::ZERO,
                    theme.ui_black_transparent,
                );
            }
            let (name_rect, value_rect) = if rtl {
                (
                    Rect::from_min_max(pos2(divider, row.top()), row.max),
                    Rect::from_min_max(row.min, pos2(divider, row.bottom())),
                )
            } else {
                (
                    Rect::from_min_max(row.min, pos2(divider, row.bottom())),
                    Rect::from_min_max(pos2(divider, row.top()), row.max),
                )
            };

            // `.sa-var-manager.freeze .sa-var-manager-value *,
            //  .sa-var-manager.freeze .sa-var-manager-name * { opacity: 0.5 }`
            // — style.css:45-48, applied while either cell has focus (`preventUpdate`).
            let editing_name = matches!(
                &self.variables.editing,
                Some(EditingCell::Name { key: k, .. }) if k == &key
            );
            let editing_value = matches!(
                &self.variables.editing,
                Some(EditingCell::Value { key: k, .. }) if k == &key
            );
            self.show_name_cell(
                ui,
                &key,
                entry,
                name_rect,
                text_color,
                row_style,
                rtl,
                frozen && !editing_name,
                pending_rename,
            );
            self.show_value_cell(
                ui,
                &key,
                entry,
                value_rect,
                &text,
                is_list,
                text_color,
                row_style,
                rtl,
                frozen && !editing_value,
                pending_value,
            );
            y += pitch;
        }
    }

    /// Builds `WrappedVariable`'s name cell: an unstyled `<input>` inside a `.sa-var-manager-name`
    /// `<td>` (userscript.js:152-216, style.css:63-77).
    #[allow(clippy::too_many_arguments)]
    fn show_name_cell(
        &mut self,
        ui: &mut Ui,
        key: &str,
        entry: &VarEntry,
        rect: Rect,
        text_color: Color32,
        row_style: TextStyle,
        rtl: bool,
        dim: bool,
        pending_rename: &mut Option<(String, String, String)>,
    ) {
        let color = if dim {
            text_color.gamma_multiply(0.5)
        } else {
            text_color
        };
        let content = rect.shrink2(vec2(CELL_BORDER, CELL_VERTICAL_INSET));
        let editing = matches!(
            &self.variables.editing,
            Some(EditingCell::Name { key: k, .. }) if k == key
        );
        if editing {
            let mut commit: Option<(String, String, String)> = None;
            let mut cancel = false;
            if let Some(EditingCell::Name {
                target_id,
                id,
                draft,
                focus,
                ..
            }) = &mut self.variables.editing
            {
                let resp = ui.put(
                    content.shrink(CELL_PADDING),
                    egui::TextEdit::singleline(draft)
                        .id(Id::unique(("sa-vm-name", key)))
                        .frame(egui::Frame::NONE)
                        .font(row_style.egui_id())
                        .text_color(text_color)
                        .align(if rtl {
                            egui::Align2::RIGHT_CENTER
                        } else {
                            egui::Align2::LEFT_CENTER
                        }),
                );
                if *focus {
                    resp.request_focus();
                    *focus = false;
                }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if escape {
                    cancel = true;
                } else if enter || resp.lost_focus() {
                    commit = Some((target_id.clone(), id.clone(), draft.trim().to_owned()));
                }
            }
            if cancel {
                // `Escape` blurs without renaming; the reference simply restores the value.
                self.variables.editing = None;
            } else if let Some((target_id, id, trimmed)) = commit {
                if !trimmed.is_empty() && trimmed != entry.name {
                    *pending_rename = Some((target_id, id, trimmed));
                }
                self.variables.editing = None;
            }
            return;
        }

        let resp = ui
            .interact(rect, Id::unique(("sa-vm-name-click", key)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::Text);
        let text_rect = content.shrink(CELL_PADDING);
        let clip = ui.painter_at(text_rect);
        let layout = text::layout(ui.ctx(), &entry.name, row_style, Overflow::Visible);
        let position = pos2(
            if rtl {
                text_rect.right() - layout.size.x
            } else {
                text_rect.left()
            },
            text_rect.center().y - layout.size.y * 0.5,
        );
        layout.paint(&clip, position, color);
        if resp.clicked() {
            self.variables.editing = Some(EditingCell::Name {
                key: key.to_owned(),
                target_id: entry.target_id.clone(),
                id: entry.id.clone(),
                draft: entry.name.clone(),
                focus: true,
            });
        }
    }

    /// Builds `WrappedVariable`'s value cell: `<input>` for variables, `<textarea>` for lists, or
    /// the `.sa-var-manager-too-big` button for oversized values (userscript.js:221-276).
    #[allow(clippy::too_many_arguments)]
    fn show_value_cell(
        &mut self,
        ui: &mut Ui,
        key: &str,
        entry: &VarEntry,
        rect: Rect,
        text: &str,
        is_list: bool,
        text_color: Color32,
        row_style: TextStyle,
        rtl: bool,
        dim: bool,
        pending_value: &mut Option<(String, String, serde_json::Value)>,
    ) {
        let color = if dim {
            text_color.gamma_multiply(0.5)
        } else {
            text_color
        };
        let content = rect.shrink2(vec2(CELL_BORDER, CELL_VERTICAL_INSET));
        let limit = if is_list {
            MAX_SAFE_LIST_LENGTH
        } else {
            MAX_SAFE_VALUE_LENGTH
        };
        if js_string_length(text) > limit && !self.variables.revealed.contains(key) {
            // `.sa-var-manager-too-big` — style.css:89-111: `font: inherit; font-style: italic;
            // opacity: 0.8; text-align: left`.
            let label = rw_i18n::addon_msg_or(
                "variable-manager/too-big",
                "Click to display very large value.",
            );
            let too_big_style = row_style.italic();
            let resp = ui
                .interact(rect, Id::unique(("sa-vm-too-big", key)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let text_rect = content.shrink(CELL_PADDING);
            let clip = ui.painter_at(text_rect);
            let layout = text::layout(ui.ctx(), label, too_big_style, Overflow::Visible);
            let position = pos2(
                if rtl {
                    text_rect.right() - layout.size.x
                } else {
                    text_rect.left()
                },
                text_rect.center().y - layout.size.y * 0.5,
            );
            layout.paint(&clip, position, color.gamma_multiply(TOO_BIG_OPACITY));
            if resp.hovered() {
                // `.sa-var-manager-too-big:hover { text-decoration: underline }`.
                let y = position.y + layout.size.y - 1.0;
                ui.painter().line_segment(
                    [
                        pos2(position.x, y),
                        pos2(position.x + layout.size.x, y),
                    ],
                    Stroke::new(1.0, color),
                );
            }
            if resp.clicked() {
                self.variables.revealed.insert(key.to_owned());
            }
            return;
        }

        let editing = matches!(
            &self.variables.editing,
            Some(EditingCell::Value { key: k, .. }) if k == key
        );
        if editing {
            let mut commit: Option<(String, String, serde_json::Value)> = None;
            let mut cancel = false;
            if let Some(EditingCell::Value {
                target_id,
                id,
                is_list,
                draft,
                focus,
                ..
            }) = &mut self.variables.editing
            {
                let edit = if *is_list {
                    egui::TextEdit::multiline(draft)
                } else {
                    egui::TextEdit::singleline(draft)
                };
                let resp = ui.put(
                    content.shrink(CELL_PADDING),
                    edit.id(Id::unique(("sa-vm-val", key)))
                        .frame(egui::Frame::NONE)
                        .font(row_style.egui_id())
                        .text_color(text_color)
                        .align(if *is_list {
                            if rtl {
                                egui::Align2::RIGHT_TOP
                            } else {
                                egui::Align2::LEFT_TOP
                            }
                        } else if rtl {
                            egui::Align2::RIGHT_CENTER
                        } else {
                            egui::Align2::LEFT_CENTER
                        }),
                );
                if *focus {
                    resp.request_focus();
                    *focus = false;
                }
                let enter = !*is_list && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if escape {
                    cancel = true;
                } else if enter || resp.lost_focus() {
                    // `onInputOut` (userscript.js:248-256): lists split on newlines.
                    let next = if *is_list {
                        if draft.is_empty() {
                            json!([])
                        } else {
                            json!(draft.split('\n').collect::<Vec<_>>())
                        }
                    } else {
                        json!(draft.as_str())
                    };
                    commit = Some((target_id.clone(), id.clone(), next));
                }
            }
            if cancel || commit.is_some() {
                if let Some((target_id, id, next)) = commit {
                    *pending_value = Some((target_id, id, next));
                }
                self.variables.editing = None;
            }
            return;
        }

        let resp = ui
            .interact(rect, Id::unique(("sa-vm-val-click", key)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::Text);
        let text_rect = content.shrink(CELL_PADDING);
        let clip = ui.painter_at(text_rect);
        let x = if rtl {
            text_rect.right() - text::measure_width(ui.ctx(), text, row_style)
        } else {
            text_rect.left()
        };
        if is_list {
            // `.sa-var-manager-value > textarea { line-height: 2em }` — style.css:85. The
            // textarea's first line box starts at its padding edge.
            let layout = text::layout(
                ui.ctx(),
                text,
                row_style.line_height(LIST_LINE_HEIGHT),
                Overflow::Wrap(text_rect.width().max(1.0)),
            );
            layout.paint(&clip, pos2(x, text_rect.top()), color);
        } else {
            let layout = text::layout(ui.ctx(), text, row_style, Overflow::Visible);
            layout.paint(
                &clip,
                pos2(x, text_rect.center().y - layout.size.y * 0.5),
                color,
            );
        }
        if resp.clicked() {
            self.variables.editing = Some(EditingCell::Value {
                key: key.to_owned(),
                target_id: entry.target_id.clone(),
                id: entry.id.clone(),
                is_list,
                draft: text.to_owned(),
                focus: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_theme::{Accent, blocks::BlockTheme};

    #[test]
    fn parse_variables_payload_accepts_object_and_flat_array() {
        let obj = json!({
            "local": [{
                "id": "v1",
                "name": "local_var",
                "type": "",
                "isCloud": false,
                "isLocal": true,
                "targetId": "sprite1",
                "value": 42
            }],
            "global": [{
                "id": "v2",
                "name": "my variable",
                "type": "",
                "isCloud": false,
                "isLocal": false,
                "targetId": "stage",
                "value": 0
            }]
        });
        let rows = parse_variables_payload(obj).expect("object payload must parse");
        assert_eq!(rows.len(), 2);
        assert!(rows[0].is_local);
        assert_eq!(rows[0].name, "local_var");
        assert!(!rows[1].is_local);
        assert_eq!(rows[1].name, "my variable");

        let flat = json!([{
            "id": "v3",
            "name": "legacy",
            "type": "list",
            "isCloud": false,
            "isLocal": false,
            "targetId": "stage",
            "value": ["a", "b"]
        }]);
        let rows = parse_variables_payload(flat).expect("flat array fallback must parse");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "legacy");
        assert_eq!(rows[0].kind, "list");
    }

    /// Reference TurboWarp at 1280×720: the manager's 18px padding and 1px border leave a 744px
    /// content box. The search box is 25% of that (186×32) and the collapsed table's value column
    /// is 75% of the 743px inner width, 557.25px, with the divider at +186.25
    /// (style.css:20, 28, 63-69, 113-122; measured).
    #[test]
    fn search_and_column_widths_match_reference_1280_viewport() {
        let content = 782.0 - 2.0 * (PANEL_PADDING + PANEL_BORDER);
        assert_eq!(content, 744.0);
        assert_eq!(search_width(content), 186.0);
        assert_eq!(value_width(content), 557.25);
        assert_eq!(column_split(content), 186.25);
        // The name cell is 25% of the shared border box (185.75px) and the two cells plus their
        // shared 1px divider add up to the table width.
        assert_eq!(content - column_split(content) - CELL_BORDER * 0.5, 557.25);
        assert_eq!(column_split(content) - CELL_BORDER * 0.5, 185.75);
    }

    /// One-line rows are 33.5px (a 32.5px `<input>` plus the collapsed border). List rows follow
    /// the textarea's `line-height: 2em`, rounded the way `resizeInputIfList()` assigns
    /// `scrollHeight`, with a two-row minimum (style.css:79-87; measured 74.5 / 102.5 / 156.5px).
    #[test]
    fn row_heights_match_reference_measurements() {
        assert_eq!(row_height(false, 1), 33.5);
        // An empty textarea is 2 × 27.2 + 16 = 70.4 → 70px inside a 74.5px row.
        assert_eq!(list_value_height(0), 70.0);
        assert_eq!(row_height(true, 0), 74.5);
        assert_eq!(row_height(true, 1), row_height(true, 2));
        // 3 rows: 3 × 27.2 + 16 = 97.6 → 98px, inside a 102.5px row.
        assert_eq!(list_value_height(3), 98.0);
        assert_eq!(row_height(true, 3), 102.5);
        // 5 rows: 5 × 27.2 + 16 = 152 → 152px, inside a 156.5px row.
        assert_eq!(row_height(true, 5), 156.5);
    }

    /// `18px` padding + `32px` search + `4px` margin + `6px` heading margin puts the first
    /// heading's top 61px below the panel's content top, i.e. at y=153 in the editor
    /// (style.css:20, 26-37, 55-61; measured on Reference TurboWarp).
    #[test]
    fn first_heading_offset_matches_reference() {
        assert_eq!(PANEL_PADDING + PANEL_BORDER, 19.0);
        assert_eq!(CONTENT_TO_HEADING, 42.0);
        assert_eq!(PANEL_PADDING + PANEL_BORDER + CONTENT_TO_HEADING, 61.0);
        assert_eq!(92.0 + PANEL_PADDING + PANEL_BORDER + CONTENT_TO_HEADING, 153.0);
    }

    /// The manager's own text is CanvasText, while the search box explicitly asks for
    /// `$text-primary` (components/forms/input.css:11). Reference: cells are rgb(0,0,0) in light
    /// and rgb(255,255,255) in dark; the search text is rgb(87,94,117) / rgb(238,238,238).
    #[test]
    fn cell_text_colour_is_canvas_text_and_differs_from_the_search_box() {
        let light = Theme::new(Mode::Light, Accent::Red, BlockTheme::Three);
        let dark = Theme::new(Mode::Dark, Accent::Red, BlockTheme::Three);
        assert_eq!(canvas_text(&light), Color32::from_rgb(0, 0, 0));
        assert_eq!(canvas_text(&dark), Color32::from_rgb(255, 255, 255));
        assert_eq!(light.text_primary, Color32::from_rgb(87, 94, 117));
        assert_eq!(dark.text_primary, Color32::from_rgb(238, 238, 238));
        assert_ne!(canvas_text(&light), light.text_primary);
    }

    /// `.tab img { filter: grayscale(100%) }` over the recoloured `--looks-secondary` fill
    /// (components/gui/gui.css:137-140, addons/api.js:678-697). With the red accent that is
    /// #FF4C4C → rgb(114,114,114), which is what Reference TurboWarp paints.
    #[test]
    fn unselected_tab_icon_is_the_gray_of_the_accent() {
        let light = Theme::new(Mode::Light, Accent::Red, BlockTheme::Three);
        assert_eq!(light.looks_secondary, Color32::from_rgb(255, 76, 76));
        assert_eq!(
            Theme::css_grayscale(light.looks_secondary),
            Color32::from_rgb(114, 114, 114)
        );
    }

    /// The panel is `$assets-background` behind a `$ui-black-transparent` border with an 8px
    /// radius on the inline-end side only (asset-panel.css:7,13-21; style.css:18-20).
    #[test]
    fn panel_uses_assets_background_and_end_side_radius() {
        let light = Theme::new(Mode::Light, Accent::Red, BlockTheme::Three);
        let dark = Theme::new(Mode::Dark, Accent::Red, BlockTheme::Three);
        assert_eq!(light.assets_background, Color32::from_rgb(255, 255, 255));
        assert_eq!(dark.assets_background, Color32::from_rgb(0x11, 0x11, 0x11));
        // Reference: 1px solid rgba(0,0,0,0.15) light / rgba(255,255,255,0.15) dark.
        assert_eq!(
            light.ui_black_transparent.to_srgba_unmultiplied(),
            [0, 0, 0, 38]
        );
        assert_eq!(
            dark.ui_black_transparent.to_srgba_unmultiplied(),
            [255, 255, 255, 38]
        );
        assert_eq!(PANEL_RADIUS, 8);
    }

    /// `.sa-var-manager-too-big` measures the value length in JavaScript string units, not bytes
    /// (`updateValue()`, userscript.js:99-103): a run of N astral characters is 2N code units.
    #[test]
    fn too_big_guard_counts_utf16_code_units_like_javascript() {
        assert_eq!(js_string_length("abc"), 3);
        // U+1F600 is one char, two UTF-16 code units, four UTF-8 bytes.
        assert_eq!(js_string_length("😀"), 2);
        assert_eq!("😀".len(), 4);
        let emoji = "😀".repeat(MAX_SAFE_VALUE_LENGTH / 2);
        assert_eq!(js_string_length(&emoji), MAX_SAFE_VALUE_LENGTH);
        assert!(emoji.len() > MAX_SAFE_VALUE_LENGTH);
        // A list uses the 5,000,000 limit (userscript.js:101).
        assert_eq!(MAX_SAFE_LIST_LENGTH, 5_000_000);
    }

    /// `.sa-var-manager-too-big { opacity: 0.8 }` — style.css:99.
    #[test]
    fn too_big_button_uses_authored_opacity() {
        assert_eq!(TOO_BIG_OPACITY, 0.8);
    }
}
