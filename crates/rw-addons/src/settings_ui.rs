//! Port of TurboWarp's addon settings view and search ranking.
//!
//! Copyright (C) 2021-2023 Thomas Weber
//! SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Painter, Pos2, Rect,
    Response, Sense, Shadow, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use rw_theme::{
    Mode, Theme,
    text::{self, Overflow, TextStyle},
};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::catalog::{CATALOG, Manifest, Setting, SettingKind, manifest};
use crate::locales::{Locale, display_value};
use crate::perf::span;
use crate::platform::Platform;
use crate::settings::SettingsStore;

// scratch-gui addons/settings/settings.css:52-57 (`padding: 8px 20px` around the 38px row)
const HEADER_HEIGHT: f32 = 54.0;
// settings.css:47-50 (`.section { max-width: 1280px; margin: auto; }`)
const SECTION_MAX_WIDTH: f32 = 1280.0;
// settings.css:155-166 (`.addons { padding: 10px 20px; }`, 5px below 700px)
const ADDONS_PADDING: f32 = 10.0;
// settings.css:168-190 (`.addon-group-name`: 24px expand container + UA button 1px padding)
const GROUP_HEIGHT: f32 = 26.0;
const GROUP_ICON: f32 = 24.0;
// settings.css:203-219 (`.addon` border 1px, margin 10px 0; `.addon-header` height 50px)
const CARD_BORDER: f32 = 1.0;
const CARD_HEADER: f32 = 50.0;
const CARD_GAP: f32 = 10.0;
const CARD_RADIUS: u8 = 5;
// settings.css:280-291 (`.switch { width: 40px; height: 22px; border: 1px; }`)
const SWITCH_WIDTH: f32 = 40.0;
const SWITCH_HEIGHT: f32 = 22.0;
// settings.css:70-90,460-475 (`.button` padding 8px 12px + 1px border around the 20px icon,
// with `border-left-width: 0`): 20 + 24 + 1 = 45px
const RESET_WIDTH: f32 = 45.0;
// The colour row's reset column: `input[type="color"]::-webkit-color-swatch` is positioned at
// `left: -2px; width: 100%`, so Chromium lays the commit control out 2px wider than the 100px
// border box and the neighbouring button gets 44px. The split in
// `rw-bug-shots/1577899004992164032/01_image.png` is swatch 122..224, button 224..265.
const COLOR_RESET_WIDTH: f32 = 44.0;

macro_rules! icon {
    ($name:literal) => {
        egui::Image::from_bytes(
            concat!("bytes://addon-settings/", $name, ".svg"),
            include_bytes!(concat!("../assets/icons/", $name, ".svg")).as_slice(),
        )
    };
}

/// Convert a monochrome black SVG into white so `Image::tint(color)` renders accurately in both
/// light and dark themes (multiplying black pixels by light text color would otherwise stay black).
fn themed_svg_bytes(raw: &'static [u8]) -> &'static [u8] {
    let svg = std::str::from_utf8(raw).unwrap_or_default();
    let white = svg
        .replace("fill=\"black\"", "fill=\"#ffffff\"")
        .replace("fill=\"#000\"", "fill=\"#ffffff\"")
        .replace("fill=\"#000000\"", "fill=\"#ffffff\"");
    let white = if !white.contains("fill=\"#ffffff\"") {
        white.replacen("<svg ", "<svg fill=\"#ffffff\" ", 1)
    } else {
        white
    };
    Box::leak(white.into_bytes().into_boxed_slice())
}

macro_rules! icon_tinted {
    ($name:literal, $color:expr) => {{
        static BYTES: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();
        let bytes = *BYTES.get_or_init(|| {
            themed_svg_bytes(include_bytes!(concat!("../assets/icons/", $name, ".svg")).as_slice())
        });
        egui::Image::from_bytes(
            concat!("bytes://addon-settings/", $name, "-themed.svg"),
            bytes,
        )
        .tint($color)
    }};
}

#[derive(Default)]
pub struct SettingsPage {
    locale: Locale,
    search: String,
    search_cache: SearchCache,
    card_heights: HashMap<&'static str, f32>,
    card_text: HashMap<&'static str, CardText>,
    text_scale: f32,
    closed_groups: BTreeSet<&'static str>,
    open_danger: bool,
    debug: bool,
    first_frame: bool,
    dirty_notice_started: Option<f64>,
    /// TurboWarp focuses the search input on mount (`addons/settings/settings.jsx:1057-1063`),
    /// which shows the 3px `:focus-within` halo. Paint that halo until the first pointer press so
    /// the page matches the reference without a blinking canvas caret.
    autofocus_ring: bool,
    escape_consumed: bool,
    drafts: HashMap<Id, String>,
    open_color_popup: Option<Id>,
    dialog: Option<Dialog>,
    error: Option<String>,
    json: String,
    viewport_width: f32,
}

#[derive(Default)]
struct SearchCache {
    query: String,
    fields: Vec<(&'static Manifest, SearchFields)>,
    results: Arc<[&'static Manifest]>,
}

#[derive(Default)]
struct CardText {
    title: Option<text::TextLayout>,
    debug_id: Option<text::TextLayout>,
    description: Option<(f32, text::TextLayout)>,
}

enum Dialog {
    ResetAll,
    /// Native only: the browser page asks with `window.confirm()` instead.
    Danger(String),
    Import,
    Export,
}

struct Colors<'a> {
    theme: &'a Theme,
    page: Color32,
    text: Color32,
    input: Color32,
    placeholder: Color32,
    /// `$filter-icon-black` is `none` in light and `invert(100%)` in dark, so monochrome
    /// icons are pure black / pure white regardless of the text colour.
    icon: Color32,
    shadow: Shadow,
}

impl<'a> Colors<'a> {
    fn new(theme: &'a Theme) -> Self {
        // scratch-gui lib/themes/gui/light.js:76-77 and dark.js:34-35 (page background / foreground)
        let dark = theme.mode == Mode::Dark;
        Self {
            theme,
            page: theme.page_background,
            text: theme.page_foreground,
            input: theme.input_background,
            // Blink's default placeholder foreground is #757575 in light and #b4b4b4 in dark.
            placeholder: if dark { rgb(0xb4b4b4) } else { rgb(0x757575) },
            icon: if dark { Color32::WHITE } else { Color32::BLACK },
            // settings.css:52-57 (`box-shadow: 0 2px 5px $shadow`, $shadow = hsla(0,0%,0%,0.15))
            shadow: Shadow {
                offset: [0, 2],
                blur: 5,
                spread: 0,
                color: Color32::from_black_alpha(38),
            },
        }
    }

    fn border(&self) -> Stroke {
        Stroke::new(1.0, self.theme.ui_black_transparent)
    }

    fn border_color(&self) -> Color32 {
        self.theme.ui_black_transparent
    }
}

pub(crate) struct PageState<'a> {
    pub store: &'a mut SettingsStore,
    pub dirty: &'a BTreeSet<String>,
    pub reload_required: bool,
    pub closable: bool,
    pub platform: &'a Platform,
}

pub(crate) struct PageOutcome {
    pub reload: bool,
    pub close: bool,
}

impl SettingsPage {
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        state: PageState<'_>,
        theme: &Theme,
        locale: &str,
    ) -> PageOutcome {
        let _layout = (!self.first_frame).then(|| span("addons-first-layout"));
        let locale_changed = {
            let _locale = (!self.first_frame).then(|| span("addons-locale"));
            self.locale.set(locale)
        };
        if locale_changed {
            self.search_cache = SearchCache::default();
        }
        if locale_changed || self.text_scale != ui.pixels_per_point() {
            self.card_text.clear();
            self.card_heights.clear();
            self.text_scale = ui.pixels_per_point();
        }
        self.escape_consumed = false;
        let modal_open_before = self.dialog.is_some() || self.error.is_some();
        let had_focus_before = ui.ctx().text_edit_focused();
        if let Some(result) = state.platform.receive_import() {
            match result.and_then(|text| self.import(state.store, &text)) {
                Ok(()) => {
                    self.search.clear();
                    self.drafts.clear();
                }
                Err(error) => self.error = Some(error),
            }
        }

        let colors = Colors::new(theme);
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0, colors.page);
        if self.viewport_width != area.width() || locale_changed {
            self.card_heights.clear();
        }
        self.viewport_width = area.width();
        // settings.css:47-50,155-166 (`.section` max-width 1280px, gutter 20px / 5px <= 700px)
        let gutter = if area.width() <= 700.0 { 5.0 } else { 20.0 };
        let width = (area.width() - gutter * 2.0).clamp(0.0, SECTION_MAX_WIDTH);
        let left = area.center().x - width * 0.5;
        let header = Rect::from_min_size(area.min, vec2(area.width(), HEADER_HEIGHT));
        // settings.css:52-57 (`background-color: $ui-secondary`)
        ui.painter().rect_filled(header, 0, theme.ui_secondary);
        let resolve_hash = |query: String, locale: &Locale| {
            manifest(&query).map_or(query.clone(), |addon| {
                locale.addon(&addon.id, "name", &addon.name).to_owned()
            })
        };
        if !self.first_frame {
            self.search = state
                .platform
                .settings_search()
                .map(|query| resolve_hash(query, &self.locale))
                .unwrap_or_default();
            // `addons/settings/settings.jsx:1057-1063` only focuses the search bar when it starts empty.
            self.autofocus_ring = self.search.is_empty();
        } else if let Some(query) = state.platform.take_hash_search() {
            self.search = if query.is_empty() {
                String::new()
            } else {
                resolve_hash(query, &self.locale)
            };
        }

        let close_clicked = self.header(
            ui,
            header,
            left,
            width,
            state.closable,
            &colors,
            state.platform,
        );
        // settings.css:155-166: the scrollport spans the page. Only its contents are inset.
        let list = Rect::from_min_max(pos2(area.left(), header.bottom()), area.max);
        let mut body = ui.new_child(
            UiBuilder::new()
                .max_rect(list)
                .layout(Layout::top_down(Align::Min)),
        );
        let clip = list.intersect(ui.clip_rect());
        body.set_clip_rect(clip);
        let scrolling = ui.input(|input| input.smooth_scroll_delta().y != 0.0)
            && ui.rect_contains_pointer(list);
        let scroll_opacity = ui
            .ctx()
            .animate_bool(body.id().with("scrolling"), scrolling);
        let scroll = &mut body.spacing_mut().scroll;
        *scroll = egui::style::ScrollStyle::floating();
        // .addons uses the platform scrollbar (settings.css:155-160). Keep the
        // overlay hidden at rest and reveal it during wheel or scrollbar interaction.
        scroll.active_handle_opacity *= scroll_opacity;
        scroll.dormant_handle_opacity = scroll.active_handle_opacity;
        scroll.active_background_opacity = 0.0;
        body.spacing_mut().item_spacing = Vec2::ZERO;
        body.visuals_mut().override_text_color = Some(colors.text);

        egui::ScrollArea::vertical()
            .id_salt("addons-list")
            .auto_shrink([false; 2])
            .show(&mut body, |ui| {
                ui.add_space(ADDONS_PADDING);
                let section = Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(width, 0.0));
                ui.scope_builder(UiBuilder::new().max_rect(section), |ui| {
                    ui.set_min_width(width);
                    self.list(ui, state.store, state.dirty, state.platform, &colors);
                    self.footer(ui, state.store, &colors, state.platform);
                });
                ui.add_space(ADDONS_PADDING);
            });

        // settings.css:52-57: the positioned header casts its shadow over the scrolling cards.
        paint_box_shadow(
            &ui.painter().with_clip_rect(clip),
            header,
            0.0,
            &colors.shadow,
        );
        let reload = if state.reload_required {
            self.dirty_notice(ui, header, &colors, modal_open_before)
        } else {
            self.dirty_notice_started = None;
            false
        };
        self.dialogs(ui, state.store, state.platform, &colors);
        ui.advance_cursor_after_rect(area);
        self.first_frame = true;
        let close = close_clicked
            || (state.closable
                && !modal_open_before
                && !had_focus_before
                && !self.escape_consumed
                && self.dialog.is_none()
                && self.error.is_none()
                && ui.input(|i| i.key_pressed(egui::Key::Escape)));
        PageOutcome { reload, close }
    }

    #[allow(clippy::too_many_arguments)]
    fn header(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        left: f32,
        width: f32,
        closable: bool,
        colors: &Colors<'_>,
        platform: &Platform,
    ) -> bool {
        // settings.css:92-129 (search container 203x38 at the section edge, radius 4px, icon 24px)
        let search = Rect::from_min_size(pos2(left, rect.min.y + 8.0), vec2(203.0, 38.0));
        let tip = self.locale.label("search");
        let search_id = ui.make_persistent_id("addon-search");
        let pressed_outside = ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .press_origin()
                    .is_some_and(|p| !search.contains(p))
        });
        // Surrender search focus on pointerdown outside the search box so eframe's DOM text_agent
        // blurs before pointerup and never races with 1st-click buttons (e.g. Import filechooser).
        if ui.memory(|memory| memory.has_focus(search_id)) && pressed_outside {
            ui.memory_mut(|memory| memory.surrender_focus(search_id));
        }
        if pressed_outside {
            self.autofocus_ring = false;
        }
        // settings.css:98-100 (`.search-container:focus-within` 3px $looks-transparent halo)
        if self.autofocus_ring || ui.memory(|memory| memory.has_focus(search_id)) {
            ui.painter()
                .rect_filled(search.expand(3.0), 7, colors.theme.looks_transparent);
        }
        // settings.css:92-100 (`.search-container`: 1px `$ui-black-transparent` border, radius 4px,
        // `$ui-secondary` background painted under the border).
        paint_bordered_box(
            ui.painter(),
            search,
            4,
            colors.theme.ui_secondary,
            colors.border(),
        );
        // settings.css:101-110 (150px input, `padding: 10px 0 10px 15px`, 1px container border).
        // `rw_theme::TextInput` paints through Canvas2D with the page's
        // `"Helvetica Neue", Helvetica, Arial, sans-serif` stack (settings.css:23), so the field
        // matches the reference glyphs and the ja CJK fallback instead of egui's bundled face.
        let field = Rect::from_min_size(
            pos2(search.left() + 16.0, search.top() + 1.0),
            vec2(150.0, 36.0),
        );
        // The HTML placeholder sits under the caret, so paint it before the editable run.
        if self.search.is_empty() {
            let layout = text::layout(ui.ctx(), tip, TextStyle::gui(14.0), Overflow::Visible);
            paint_text_opaque_aligned(
                ui.painter(),
                pos2(field.left(), search.center().y),
                Align2::LEFT_CENTER,
                &layout,
                colors.placeholder,
                colors.theme.ui_secondary,
            );
        }
        let response = ui.add(
            rw_theme::TextInput::unframed(
                &mut self.search,
                field,
                TextStyle::gui(14.0),
                colors.text,
            )
            .id(search_id)
            // settings.css:92-100 (`.search-container` background `$ui-secondary`).
            .background(colors.theme.ui_secondary),
        );
        if response.changed() {
            platform.clear_search();
        }
        if response.lost_focus() {
            self.autofocus_ring = false;
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.escape_consumed = true;
            }
        }
        if !response.has_focus()
            && ui.input_mut(|input| {
                let mut matched = false;
                input.events.retain(|event| {
                    if !matched
                        && let egui::Event::Key {
                            key: egui::Key::F,
                            pressed: true,
                            modifiers,
                            ..
                        } = event
                        && modifiers.matches_exact(egui::Modifiers::COMMAND)
                    {
                        matched = true;
                        false
                    } else {
                        true
                    }
                });
                matched
            })
        {
            response.request_focus();
        }
        // Typing any printable non-space character while nothing is focused jumps to the search bar
        // (matching upstream settings.jsx handleKeyDown).
        if !response.has_focus()
            && self.dialog.is_none()
            && self.error.is_none()
            && self.open_color_popup.is_none()
            && !ui.ctx().text_edit_focused()
        {
            let typed: String = ui.input(|input| {
                if input.modifiers.ctrl || input.modifiers.command || input.modifiers.alt {
                    return String::new();
                }
                input
                    .events
                    .iter()
                    .filter_map(|ev| match ev {
                        egui::Event::Text(text) if text != " " && !text.is_empty() => {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                    .collect()
            });
            if !typed.is_empty() {
                self.search.push_str(&typed);
                platform.clear_search();
                response.request_focus();
                let mut state = TextEdit::load_state(ui.ctx(), search_id).unwrap_or_default();
                let end = self.search.chars().count();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(end),
                    )));
                TextEdit::store_state(ui.ctx(), search_id, state);
            }
        }
        // settings.css:115-126 (36x36 button at the right edge, 24x24 search icon)
        let button = Rect::from_min_size(
            pos2(search.left() + 166.0, search.top() + 1.0),
            vec2(36.0, 36.0),
        );
        let clear = ui
            .interact(button, search_id.with("button"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (icon, size) = if self.search.is_empty() {
            (icon_tinted!("search", colors.icon), 24.0) // icons/search.svg is 24x24
        } else {
            (icon_tinted!("clear", colors.icon), 18.0) // icons/clear.svg is 18x18
        };
        paint_icon(
            ui,
            icon,
            Rect::from_center_size(button.center(), vec2(size, size)),
        );
        if clear.clicked() {
            self.search.clear();
            platform.clear_search();
            response.request_focus();
        }
        // settings.css:131-153 (12px bold label, 12px horizontal padding, 1px border, height 36)
        let title = self.locale.label("addonFeedback");
        let feedback_style = TextStyle::gui(12.0).bold();
        let text_layout = text::layout(ui.ctx(), title, feedback_style, Overflow::Visible);
        let text_width = text_layout.size.x;
        let feedback = Rect::from_min_size(
            pos2(search.right() + 10.0, search.top() + 1.0),
            vec2(text_width + 26.0, 36.0),
        );
        let feedback_resp = ui
            .interact(feedback, search_id.with("feedback"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        paint_bordered_box(
            ui.painter(),
            feedback,
            4,
            colors.theme.ui_secondary,
            colors.border(),
        );
        paint_text_opaque_aligned(
            ui.painter(),
            feedback.center(),
            Align2::CENTER_CENTER,
            &text_layout,
            colors.text,
            colors.theme.ui_secondary,
        );
        if feedback_resp.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(
                "https://github.com/rbstxt/rustwarp/issues",
            ));
        }
        // `Addons::open_settings` opens `addons.html` in a separate tab on the web
        // (`crates/rw-addons/src/lib.rs:143-163`), so the wasm build only ever shows this view as
        // that document: `closable` is false there (`crates/rw-addons/src/lib.rs:193`) and
        // `addons/settings/settings.jsx:1087-1122` paints no close control at all — the page has
        // only the search box, the feedback link and the dirty notice in its header. The native
        // window keeps the button because it hosts the page in the editor and Escape is the only
        // other way back.
        if closable && cfg!(not(target_arch = "wasm32")) {
            let close_label = rw_i18n::t("gui.modal.close", "Close");
            let close_w = width_of(ui, &close_label, 14.0) + 26.0;
            let close_rect = Rect::from_min_size(
                pos2(left + width - close_w, rect.min.y + 11.0),
                vec2(close_w, 32.0),
            );
            if close_rect.left() > feedback.right() + 8.0 {
                return css_button(
                    ui,
                    close_rect,
                    search_id.with("close"),
                    &close_label,
                    colors,
                )
                .clicked();
            }
        }
        false
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        store: &mut SettingsStore,
        dirty: &BTreeSet<String>,
        platform: &Platform,
        colors: &Colors<'_>,
    ) {
        if !self.search.is_empty() {
            // settings.jsx:755-760,859-889 unmounts the groups while search is active.
            self.open_danger = false;
            self.closed_groups.clear();
            let matches = self.search_cache.results(&self.search, &self.locale, store);
            if matches.is_empty() {
                // settings.css:551-554 (`.no-results { text-align: center; font-style: italic; }`).
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.add(
                        text::Label::new(self.locale.label("noResults"))
                            .style(TextStyle::gui(16.0).italic())
                            .color(colors.text),
                    );
                });
            } else {
                // `.addon { margin: 10px 0 }`; the first card's margin collapses to the section top.
                ui.add_space(CARD_GAP);
                self.visible_cards(ui, matches.iter().copied(), store, dirty, platform, colors);
            }
            return;
        }

        for (category, group) in &*CATEGORY_GROUPS {
            let supported = |addon: &&Manifest| store.supported(addon);
            let count = group.iter().copied().filter(supported).count();
            if count == 0 {
                continue;
            }
            let category = *category;
            let open = if category == "danger" {
                self.open_danger
            } else {
                !self.closed_groups.contains(category)
            };
            if self.group_header(ui, category, count, open, colors) {
                if category == "danger" {
                    self.open_danger = !open;
                } else if open {
                    self.closed_groups.insert(category);
                } else {
                    self.closed_groups.remove(category);
                }
            }
            ui.add_space(CARD_GAP);
            if open {
                self.visible_cards(ui, group.iter().copied(), store, dirty, platform, colors);
            }
        }
    }

    /// Draw one `.addon-group-name` row. Returns whether it was clicked.
    fn group_header(
        &mut self,
        ui: &mut Ui,
        category: &'static str,
        count: usize,
        open: bool,
        colors: &Colors<'_>,
    ) -> bool {
        // settings.css:171-201 (UA button padding 1px 6px; 24x24 icon box radius 5px; 16px label;
        // rule starts 16px after the label and ends at the button content edge)
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, GROUP_HEIGHT), Sense::click());
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let icon = Rect::from_min_size(rect.min + vec2(6.0, 1.0), vec2(GROUP_ICON, GROUP_ICON));
        if response.hovered() {
            ui.painter()
                .rect_filled(icon, 5, colors.theme.ui_black_transparent);
        }
        paint_expand(ui, icon, colors.icon, open, GROUP_ICON);
        let key = match category {
            "new" => "groupNew",
            "danger" => "groupDanger",
            _ => "groupOthers",
        };
        let label = self
            .locale
            .label(key)
            .replace("{number}", &count.to_string());
        let x = rect.left() + 38.0;
        let cy = rect.center().y;
        let style = TextStyle::gui(16.0);
        let layout = text::layout(ui.ctx(), &label, style, Overflow::Visible);
        let label_right = x + layout.size.x;
        paint_text_opaque_aligned(
            ui.painter(),
            pos2(x, cy),
            Align2::LEFT_CENTER,
            &layout,
            colors.text,
            colors.page,
        );
        let rule_end = rect.right() - 6.0;
        let rule_start = label_right + 16.0;
        if rule_start < rule_end {
            // `border-top: 1px` occupies exactly one CSS pixel row.
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(rule_start, cy), pos2(rule_end, cy + 1.0)),
                0,
                colors.border_color(),
            );
        }
        response.clicked()
    }

    fn visible_cards(
        &mut self,
        ui: &mut Ui,
        addons: impl IntoIterator<Item = &'static Manifest>,
        store: &mut SettingsStore,
        dirty: &BTreeSet<String>,
        platform: &Platform,
        colors: &Colors<'_>,
    ) {
        const CLOSED_HEIGHT: f32 = CARD_HEADER + 2.0 * CARD_BORDER;
        let shadow = f32::from(colors.shadow.blur) + f32::from(colors.shadow.offset[1].abs());
        let clip = ui.clip_rect();
        let mut skipped = 0.0;
        for addon in addons {
            if !store.supported(addon) {
                continue;
            }
            let enabled = store.enabled_manifest(addon);
            // settings.jsx:624-669 renders details only for enabled addons.
            let height = if enabled {
                self.card_heights.get(addon.id.as_str()).copied()
            } else {
                Some(CLOSED_HEIGHT)
            };
            let top = ui.cursor().top() + skipped;
            if let Some(height) = height
                && (top > clip.bottom() + shadow || top + height < clip.top() - shadow)
            {
                skipped += height + CARD_GAP;
                continue;
            }
            // One layout advance for consecutive clipped cards. Keep their exact CSS
            // margins so the scroll range and the footer position stay stable.
            if skipped > 0.0 {
                ui.add_space(skipped);
                skipped = 0.0;
            }
            let top = ui.cursor().top();
            self.card(ui, addon, enabled, store, dirty, platform, colors);
            if enabled {
                self.card_heights.insert(&addon.id, ui.cursor().top() - top);
            }
            ui.add_space(CARD_GAP);
        }
        if skipped > 0.0 {
            ui.add_space(skipped);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        &mut self,
        ui: &mut Ui,
        addon: &'static Manifest,
        enabled: bool,
        store: &mut SettingsStore,
        dirty: &BTreeSet<String>,
        platform: &Platform,
        colors: &Colors<'_>,
    ) {
        let card_id = ui.scope_id().with(&addon.id);
        ui.scope_builder(UiBuilder::new().scope_id(card_id), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let width = ui.available_width();
            let origin = ui.cursor().min;
            let content_left = origin.x + CARD_BORDER;
            let content_width = (width - CARD_BORDER * 2.0).max(0.0);
            // Paint the card behind its contents once the final height is known.
            let shadow_idx = ui.painter().add(egui::Shape::Noop);
            let frame_idx = ui.painter().add(egui::Shape::Noop);

            let header = Rect::from_min_size(
                pos2(content_left, origin.y + CARD_BORDER),
                vec2(content_width, CARD_HEADER),
            );
            let cy = header.center().y;
            // settings.css:203-212 (`.addon-dirty { background-color: $ui-tertiary }`, otherwise the
            // card keeps the page background). Painted under the border below.
            let fill = if dirty.contains(&addon.id) {
                colors.theme.ui_tertiary
            } else {
                colors.page
            };

            // settings.css:280-316 (switch 40x22, border 1px, radius 12, knob 12px)
            let switch = Rect::from_min_size(
                pos2(header.left() + 10.0, cy - SWITCH_HEIGHT * 0.5),
                vec2(SWITCH_WIDTH, SWITCH_HEIGHT),
            );
            paint_switch(ui, switch, enabled, colors);

            // settings.css:221-233 (16px icon with 8px margins, 14px title)
            let glyph_rect =
                Rect::from_min_size(pos2(switch.right() + 8.0, cy - 8.0), vec2(16.0, 16.0));
            let glyph = if addon.tags.iter().any(|tag| tag == "theme") {
                icon_tinted!("brush", colors.icon)
            } else {
                icon_tinted!("extension", colors.icon)
            };
            paint_icon(ui, glyph, glyph_rect);

            let title_left = glyph_rect.right() + 8.0;
            let title_right = self.paint_card_title(ui, addon, title_left, cy, colors.text, fill);

            // settings.css:252-278 (`.addon-operations` right-aligned; reset icon 16x18, radius 4)
            let ops_left = if enabled && !addon.settings.is_empty() {
                let reset = Rect::from_min_size(
                    pos2(header.right() - 10.0 - 16.0, cy - 9.0),
                    vec2(16.0, 18.0),
                );
                let reset_response =
                    ui.interact(reset, ui.scope_id().with("reset"), Sense::click());
                css_tooltip(ui, &reset_response, self.locale.label("reset"), colors);
                if reset_response.hovered() {
                    ui.painter()
                        .rect_filled(reset, 4, colors.theme.ui_black_transparent);
                }
                paint_icon(
                    ui,
                    icon_tinted!("undo", colors.icon),
                    Rect::from_center_size(reset.center(), vec2(16.0, 16.0)),
                );
                if reset_response.clicked() {
                    let _ = store.reset_addon(&addon.id, false);
                    self.drafts.clear();
                }
                reset.left() - 4.0
            } else {
                header.right() - 10.0 - 4.0
            };

            // settings.css:318-363 (tags), 244-250 (inline description)
            let tag_end = self.tags(ui, addon, title_right, cy, ops_left);
            if !enabled {
                let desc_left = tag_end + 10.0;
                if desc_left < ops_left {
                    let layout = self.card_description(ui, addon, ops_left - desc_left);
                    // settings.css:242-250 (`.inline-description { opacity: 0.7 }`). Chromium drops
                    // the text to grayscale coverage inside a transparent layer, so the reference's
                    // description has no coloured fringes and stays on the grayscale painter.
                    paint_selectable_description(
                        ui,
                        ui.scope_id().with("inline-description"),
                        layout,
                        pos2(desc_left, cy - layout.size.y * 0.5),
                        colors.text.gamma_multiply(0.7),
                    );
                }
            }

            // Clicking the label (switch, icon or title) toggles the addon.
            let label = Rect::from_min_max(
                pos2(header.left() + 10.0, cy - SWITCH_HEIGHT * 0.5),
                pos2(title_right, cy + SWITCH_HEIGHT * 0.5),
            );
            let toggle = ui
                .interact(label, ui.scope_id().with("enabled"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if toggle.clicked() {
                // `addons/settings/settings.jsx:566-574`: `setAddonEnabled` runs only when
                // `!value || !manifest.tags.includes('danger') || confirm(enableDangerous)`.
                // Enabling a `danger` addon therefore asks the browser's blocking `confirm()`;
                // Cancel leaves the switch off and only OK reaches the store. Disabling never asks.
                let value = !enabled;
                let ask = value && addon.tags.iter().any(|tag| tag == "danger");
                let confirmed = if ask {
                    platform.confirm(self.locale.label("enableDangerous"))
                } else {
                    Some(true)
                };
                match confirmed {
                    Some(true) => {
                        let _ = store.set_enabled(&addon.id, Some(value));
                    }
                    Some(false) => {}
                    // The native window has no browser dialog (`Platform::confirm`), so it keeps
                    // the in-page dialog to gate the same decision.
                    None => self.dialog = Some(Dialog::Danger(addon.id.clone())),
                }
            }

            let mut height = CARD_HEADER;
            if enabled {
                height += self.details(
                    ui,
                    addon,
                    store,
                    colors,
                    content_left,
                    content_width,
                    header.bottom(),
                );
            }

            // settings.css:203-212 (`.addon` radius 5px, border 1px, shadow; `.addon-dirty` fill)
            let card = Rect::from_min_size(origin, vec2(width, height + CARD_BORDER * 2.0));
            ui.painter().set(
                shadow_idx,
                box_shadow_shapes(card, f32::from(CARD_RADIUS), &colors.shadow),
            );
            // Chromium paints the card's own background under its translucent 1px border
            // (`background-clip: border-box`), so the border is the flat 15% black over `fill`
            // that the reference shows as `rgb(217,217,217)`. `StrokeKind::Inside` alone would
            // composite it over the shadow behind the card.
            ui.painter().set(
                frame_idx,
                egui::Shape::Vec(vec![
                    egui::Shape::rect_filled(card, CARD_RADIUS, fill),
                    egui::Shape::rect_stroke(
                        card,
                        CARD_RADIUS,
                        colors.border(),
                        StrokeKind::Inside,
                    ),
                ]),
            );
            ui.advance_cursor_after_rect(card);
        });
    }

    fn paint_card_title(
        &mut self,
        ui: &Ui,
        addon: &'static Manifest,
        left: f32,
        cy: f32,
        color: Color32,
        background: Color32,
    ) -> f32 {
        let entry = self.card_text.entry(&addon.id).or_default();
        let style = TextStyle::gui(14.0);
        let title = entry.title.get_or_insert_with(|| {
            let name = self.locale.addon(&addon.id, "name", &addon.name);
            text::layout(ui.ctx(), name, style, Overflow::Visible)
        });
        let paint = |layout: &text::TextLayout, x| {
            paint_text_opaque(
                ui.painter(),
                pos2(x, (cy - layout.size.y * 0.5).round()),
                layout,
                color,
                background,
            );
            x + layout.size.x
        };
        let title_right = paint(title, left);
        if self.debug {
            // settings.css:240-242 (`.addon-id { margin-left: 10px; }`)
            let id = entry.debug_id.get_or_insert_with(|| {
                text::layout(
                    ui.ctx(),
                    &format!("({})", addon.id),
                    style,
                    Overflow::Visible,
                )
            });
            paint(id, title_right + 10.0)
        } else {
            title_right
        }
    }

    fn card_description(
        &mut self,
        ui: &Ui,
        addon: &'static Manifest,
        width: f32,
    ) -> &text::TextLayout {
        let entry = self.card_text.entry(&addon.id).or_default();
        if entry
            .description
            .as_ref()
            .is_none_or(|(available, _)| *available != width)
        {
            let description = self
                .locale
                .addon(&addon.id, "description", &addon.description);
            let layout = text::layout(
                ui.ctx(),
                description,
                TextStyle::gui(14.0),
                Overflow::Ellipsis(width),
            );
            entry.description = Some((width, layout));
        }
        &entry
            .description
            .as_ref()
            .expect("assigned description layout")
            .1
    }

    fn tags(&self, ui: &Ui, addon: &Manifest, mut x: f32, cy: f32, right: f32) -> f32 {
        // settings.css:322-363 (tag palette, padding 2px 5px, radius 4px, 2px darker bottom border,
        // all tags except Beta hidden at max-width 550px)
        for (tag, key, fill, border, text_color) in [
            (
                "recommended",
                "tagRecommended",
                0x175ef8,
                0x0e44b8,
                Color32::WHITE,
            ),
            ("theme", "tagTheme", 0x9ad4cf, 0x628f8c, Color32::BLACK),
            ("beta", "tagBeta", 0xfd662b, 0xd84a12, Color32::WHITE),
            ("new", "tagNew", 0xb117f8, 0x6f0073, Color32::WHITE),
            ("danger", "tagDanger", 0xfd2b2b, 0xd81212, Color32::WHITE),
        ] {
            if !addon.tags.iter().any(|item| item == tag) {
                continue;
            }
            if self.viewport_width <= 550.0 && tag != "beta" {
                continue;
            }
            let message = self.locale.label(key);
            let style = TextStyle::gui(14.0);
            let label = text::layout(ui.ctx(), message, style, Overflow::Visible);
            let width = label.size.x + 10.0;
            let height = label.size.y + 6.0;
            let rect = Rect::from_min_size(pos2(x + 10.0, cy - height * 0.5), vec2(width, height));
            if rect.right() > right {
                break;
            }
            // settings.css:322-328: clip the 2px bottom stripe to the full
            // rounded border box so its corners retain the 4px outer radius.
            let fill = rgb(fill);
            let seam = rect.bottom() - 2.0;
            let top = Rect::from_min_max(rect.min, pos2(rect.right(), seam));
            let bottom = Rect::from_min_max(pos2(rect.left(), seam), rect.max);
            ui.painter().with_clip_rect(top).rect_filled(rect, 4, fill);
            ui.painter()
                .with_clip_rect(bottom)
                .rect_filled(rect, 4, rgb(border));
            paint_text_opaque(
                ui.painter(),
                rect.min + vec2(5.0, 2.0),
                &label,
                text_color,
                fill,
            );
            x = rect.right();
        }
        x
    }

    #[allow(clippy::too_many_arguments)]
    fn details(
        &mut self,
        ui: &mut Ui,
        addon: &Manifest,
        store: &mut SettingsStore,
        colors: &Colors<'_>,
        left: f32,
        width: f32,
        top: f32,
    ) -> f32 {
        // settings.css:365-368 (`.addon-details { padding: 0 20px; margin-bottom: 10px; }`)
        let content_left = left + 20.0;
        let content_width = (width - 40.0).max(0.0);
        let mut y = top;
        let description = self
            .locale
            .addon(&addon.id, "description", &addon.description)
            .to_owned();
        let layout = text::layout(
            ui.ctx(),
            &description,
            TextStyle::gui(14.0),
            Overflow::Wrap(content_width),
        );
        let details_id = ui.scope_id().with(("details-text", addon.id.as_str()));
        paint_selectable_description(
            ui,
            details_id.with("description"),
            &layout,
            pos2(content_left, y),
            colors.text,
        );
        y += layout.size.y;

        if !addon.credits.is_empty() {
            // settings.css:370-378 (credits row: 14px, 5px gap after the title)
            let style = TextStyle::gui(14.0);
            let title = self.locale.label("credits");
            // Inline credits share an alphabetic baseline (settings.jsx:150-174,629-635).
            let title_layout = text::layout(ui.ctx(), title, style, Overflow::Visible);
            let names: Vec<_> = addon
                .credits
                .iter()
                .map(|credit| text::layout(ui.ctx(), &credit.name, style, Overflow::Visible))
                .collect();
            let mut ascent = title_layout.baseline;
            let mut descent = title_layout.size.y - ascent;
            for name in &names {
                ascent = ascent.max(name.baseline);
                descent = descent.max(name.size.y - name.baseline);
            }
            let line_height = ascent + descent;
            let baseline = y + ascent;
            let mut x = content_left;
            text::paint_baseline(ui.painter(), pos2(x, baseline), title, style, colors.text);
            select_text_run(
                ui,
                details_id.with("credits-title"),
                Rect::from_min_size(pos2(x, y), vec2(title_layout.size.x, line_height)),
                title,
            );
            x += title_layout.size.x + 5.0;
            let count = addon.credits.len();
            for (index, (credit, name)) in addon.credits.iter().zip(&names).enumerate() {
                let name_width = name.size.x;
                let name_rect = Rect::from_min_size(pos2(x, y), vec2(name_width, line_height));
                let response = select_text_run(
                    ui,
                    details_id.with(("credit", index)),
                    name_rect,
                    &credit.name,
                );
                if let Some(link) = &credit.link {
                    text::paint_baseline(
                        ui.painter(),
                        pos2(x, baseline),
                        &credit.name,
                        style,
                        colors.theme.link_color,
                    );
                    ui.painter().hline(
                        x..=(x + name_width),
                        baseline + 1.0,
                        Stroke::new(1.0, colors.theme.link_color),
                    );
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(link.as_str()));
                    }
                } else {
                    text::paint_baseline(
                        ui.painter(),
                        pos2(x, baseline),
                        &credit.name,
                        style,
                        colors.text,
                    );
                }
                x += name_width;
                if index + 1 < count {
                    let comma = ", ";
                    text::paint_baseline(
                        ui.painter(),
                        pos2(x, baseline),
                        comma,
                        style,
                        colors.text,
                    );
                    let width = text::measure_width(ui.ctx(), comma, style);
                    select_text_run(
                        ui,
                        details_id.with(("comma", index)),
                        Rect::from_min_size(pos2(x, y), vec2(width, line_height)),
                        comma,
                    );
                    x += width;
                }
            }
            y += line_height;
        }

        for info in &addon.info {
            let message = self
                .locale
                .addon(&addon.id, &format!("info-{}", info.id), &info.text)
                .to_owned();
            // settings.css:384-399 (`.notice { padding: 10px; border-radius: 5px; margin: 10px 0 }`)
            y += 10.0;
            y += notice(ui, content_left, y, content_width, &message);
        }
        if addon.no_compiler {
            y += 10.0;
            y += notice(
                ui,
                content_left,
                y,
                content_width,
                self.locale.label("noCompiler"),
            );
        }

        if !addon.settings.is_empty() || !addon.presets.is_empty() {
            // settings.css:401-406 (`.setting-container { margin-top: 10px; }` plus flex wrap)
            y += 10.0;
            y += self.settings(ui, addon, store, colors, content_left, content_width, y);
        }

        // Vertical margins between notices, the settings flex container, and the
        // details wrapper collapse to 10px (settings.css:365-405).
        y += 10.0;
        y - top
    }

    /// Lay out `.setting` items with CSS flex-wrap semantics; returns the used height.
    #[allow(clippy::too_many_arguments)]
    fn settings(
        &mut self,
        ui: &mut Ui,
        addon: &Manifest,
        store: &mut SettingsStore,
        colors: &Colors<'_>,
        left: f32,
        width: f32,
        top: f32,
    ) -> f32 {
        // settings.css:408-422 (flex wrap, 35px minimum height, 10px margins,
        // 30px right margin and 10px gap after the label).
        const CELL_MARGIN: f32 = 40.0;
        const LABEL_GAP: f32 = 10.0;
        const MIN_SETTING_HEIGHT: f32 = 35.0;
        let label_style = TextStyle::gui(12.0).bold();
        struct Cell<'a> {
            setting: &'a Setting,
            label: text::TextLayout,
            control_width: f32,
            control_height: f32,
            wraps: bool,
        }
        let mut cells: Vec<Cell<'_>> = Vec::new();
        for setting in addon
            .settings
            .iter()
            .filter(|setting| store.condition(&addon.id, setting.condition.as_ref()))
        {
            let label = self
                .locale
                .addon(
                    &addon.id,
                    &format!("settings-name-{}", setting.id),
                    &setting.name,
                )
                .to_uppercase();
            let (control_width, control_height) = match setting.kind {
                // settings.css:436-440 (20x20 checkbox via `.setting input[type="checkbox"]`)
                SettingKind::Boolean => (20.0, 20.0),
                // settings.css:441-475 (75x35 input + 44x35 reset button)
                SettingKind::Integer
                | SettingKind::PositiveInteger
                | SettingKind::Untranslated
                | SettingKind::String
                | SettingKind::Key => (75.0 + RESET_WIDTH, 35.0),
                // settings.css:449-475 (100x30 swatch + 44x30 reset button, see COLOR_RESET_WIDTH)
                SettingKind::Color => (100.0 + COLOR_RESET_WIDTH, 30.0),
                // settings.css:477-509 (10px padding + 1px borders, 14px line box)
                SettingKind::Select => {
                    let mut total = 0.0;
                    for (index, choice) in setting.potential_values.iter().enumerate() {
                        let key = format!(
                            "settings-select-{}-{}",
                            setting.id,
                            display_value(&choice.id)
                        );
                        let name = self.locale.addon(&addon.id, &key, &choice.name);
                        total += text::measure_width(ui.ctx(), name, TextStyle::gui(14.0)) + 21.0;
                        if index + 1 == setting.potential_values.len() {
                            total += 1.0;
                        }
                    }
                    (total, 38.0)
                }
            };
            let natural = text::layout(ui.ctx(), &label, label_style, Overflow::Visible);
            let label_limit = (width - CELL_MARGIN - LABEL_GAP).max(0.0);
            let wraps = natural.size.x + control_width > label_limit;
            let label = if natural.size.x > label_limit {
                text::layout(ui.ctx(), &label, label_style, Overflow::Wrap(label_limit))
            } else {
                natural
            };
            cells.push(Cell {
                setting,
                label,
                control_width,
                control_height,
                wraps,
            });
        }

        let mut lines: Vec<Vec<&Cell<'_>>> = Vec::new();
        let mut line: Vec<&Cell<'_>> = Vec::new();
        let mut line_width = 0.0;
        for cell in &cells {
            let outer = if cell.wraps {
                width
            } else {
                CELL_MARGIN + cell.label.size.x + LABEL_GAP + cell.control_width
            };
            if !line.is_empty() && line_width + outer > width {
                lines.push(std::mem::take(&mut line));
                line_width = 0.0;
            }
            line.push(cell);
            line_width += outer;
        }
        if !line.is_empty() {
            lines.push(line);
        }

        let mut height = 0.0;
        let mut y = top + 10.0;
        for line in lines {
            let line_height = line
                .iter()
                .map(|cell| {
                    if cell.wraps {
                        cell.label.size.y + cell.control_height
                    } else {
                        cell.label.size.y.max(cell.control_height)
                    }
                })
                .fold(MIN_SETTING_HEIGHT, f32::max);
            let cy = y + line_height * 0.5;
            let mut x = left;
            for cell in line {
                let content_x = x + 10.0;
                let (label_y, control_x, control_y) = if cell.wraps {
                    (
                        y,
                        content_x,
                        y + cell.label.size.y + cell.control_height * 0.5,
                    )
                } else {
                    (
                        cy - cell.label.size.y * 0.5,
                        content_x + cell.label.size.x + LABEL_GAP,
                        cy,
                    )
                };
                cell.label.paint(
                    ui.painter(),
                    pos2(content_x, label_y),
                    colors.text.gamma_multiply(0.8),
                );
                let value = store
                    .setting(&addon.id, &cell.setting.id)
                    .unwrap_or(&cell.setting.default)
                    .clone();
                self.control(
                    ui,
                    addon,
                    cell.setting,
                    &value,
                    control_x,
                    control_y,
                    colors,
                    store,
                );
                x += CELL_MARGIN + cell.label.size.x + LABEL_GAP + cell.control_width;
            }
            y += line_height + 20.0;
            height += line_height + 20.0;
        }

        if !addon.presets.is_empty() {
            // settings.css:511-516 (`.presets { width: 100% }`, buttons 10px apart)
            let line_height = 32.0;
            let cy = y + 10.0 + line_height * 0.5;
            let mut x = left + 10.0;
            text::paint_aligned(
                ui.painter(),
                pos2(x, cy),
                Align2::LEFT_CENTER,
                self.locale.label("presets").to_uppercase(),
                label_style,
                colors.text.gamma_multiply(0.8),
            );
            x += text::measure_width(
                ui.ctx(),
                &self.locale.label("presets").to_uppercase(),
                label_style,
            ) + LABEL_GAP;
            for preset in &addon.presets {
                let label = self
                    .locale
                    .addon(
                        &addon.id,
                        &format!("preset-name-{}", preset.id),
                        &preset.name,
                    )
                    .to_owned();
                let tip = self
                    .locale
                    .addon(
                        &addon.id,
                        &format!("preset-description-{}", preset.id),
                        &preset.description,
                    )
                    .to_owned();
                let button_width =
                    text::measure_width(ui.ctx(), &label, TextStyle::gui(14.0)) + 26.0;
                let button = Rect::from_min_size(pos2(x, cy - 16.0), vec2(button_width, 32.0));
                let id = ui
                    .scope_id()
                    .with(("preset", addon.id.as_str(), preset.id.as_str()));
                let response = css_button(ui, button, id, &label, colors);
                css_tooltip(ui, &response, &tip, colors);
                let pressed = response.clicked();
                if pressed {
                    let _ = store.apply_preset(&addon.id, &preset.id);
                    self.drafts.clear();
                }
                x += button_width + 10.0;
            }
            height += line_height + 20.0;
        }
        height
    }

    /// Draw one setting control centred vertically on `cy` starting at `x`.
    #[allow(clippy::too_many_arguments)]
    fn control(
        &mut self,
        ui: &mut Ui,
        addon: &Manifest,
        setting: &Setting,
        value: &Value,
        x: f32,
        cy: f32,
        colors: &Colors<'_>,
        store: &mut SettingsStore,
    ) {
        let mut update: Option<Value> = None;
        let key_id = setting.id.as_str();
        match setting.kind {
            SettingKind::Boolean => {
                let mut checked = value.as_bool().unwrap_or(false);
                let rect = Rect::from_min_size(pos2(x, cy - 10.0), vec2(20.0, 20.0));
                let id = ui.scope_id().with((key_id, "checkbox"));
                if fancy_checkbox(ui, rect, id, &mut checked, colors) {
                    update = Some(json!(checked));
                }
            }
            SettingKind::Select => {
                // settings.css:477-509 (10px padding, 1px borders, radius 4px on the ends)
                let count = setting.potential_values.len();
                let mut option_x = x;
                for (index, choice) in setting.potential_values.iter().enumerate() {
                    let key = format!(
                        "settings-select-{}-{}",
                        setting.id,
                        display_value(&choice.id)
                    );
                    let label = self.locale.addon(&addon.id, &key, &choice.name).to_owned();
                    let width = text::measure_width(ui.ctx(), &label, TextStyle::gui(14.0))
                        + 21.0
                        + if index + 1 == count { 1.0 } else { 0.0 };
                    let radius = CornerRadius {
                        nw: if index == 0 { 4 } else { 0 },
                        sw: if index == 0 { 4 } else { 0 },
                        ne: if index + 1 == count { 4 } else { 0 },
                        se: if index + 1 == count { 4 } else { 0 },
                    };
                    let rect = Rect::from_min_size(pos2(option_x, cy - 19.0), vec2(width, 38.0));
                    let selected = &choice.id == value;
                    let response = ui
                        .interact(
                            rect,
                            ui.scope_id().with((key_id, "select", index)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if selected {
                        colors.theme.looks_secondary
                    } else {
                        colors.theme.ui_secondary
                    };
                    ui.painter().rect_filled(rect, radius, fill);
                    // `border-right-width: 0` on non-last options: the next option's left border
                    // forms the single 1px seam.
                    let border_rect = if index + 1 == count {
                        rect
                    } else {
                        Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, rect.bottom()))
                    };
                    ui.painter().rect_stroke(
                        border_rect,
                        radius,
                        colors.border(),
                        StrokeKind::Inside,
                    );
                    let text_color = if selected {
                        Color32::WHITE
                    } else {
                        colors.text
                    };
                    text::paint_aligned(
                        ui.painter(),
                        rect.center(),
                        Align2::CENTER_CENTER,
                        &label,
                        TextStyle::gui(14.0),
                        text_color,
                    );
                    if response.clicked() {
                        update = Some(choice.id.clone());
                    }
                    option_x += width;
                }
            }
            SettingKind::Color => {
                // settings.css:449-458 (100x30 colour field, left radius 4px)
                let popup_id = ui.scope_id().with((key_id, "color-popup"));
                let hex_id = ui.scope_id().with((key_id, "color-hex"));
                let mut color = color_from_json(value).unwrap_or(Color32::BLACK);
                let [r, g, b, _] = color.to_srgba_unmultiplied();
                let swatch = Rect::from_min_size(pos2(x, cy - 15.0), vec2(100.0, 30.0));
                let swatch_response = ui
                    .interact(
                        swatch,
                        ui.scope_id().with((key_id, "swatch")),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect(
                    swatch,
                    CornerRadius {
                        nw: 4,
                        sw: 4,
                        ne: 0,
                        se: 0,
                    },
                    Color32::from_rgb(r, g, b),
                    Stroke::NONE,
                    StrokeKind::Inside,
                );
                let was_open = self.open_color_popup == Some(popup_id);
                if swatch_response.clicked() {
                    self.open_color_popup = if was_open { None } else { Some(popup_id) };
                    if !was_open {
                        self.drafts.remove(&hex_id);
                    }
                }
                if self.open_color_popup == Some(popup_id) {
                    let area_response = egui::Area::new(popup_id)
                        .order(egui::Order::Foreground)
                        .fixed_pos(swatch.left_bottom() + vec2(0.0, 4.0))
                        .constrain(true)
                        .show(ui.ctx(), |ui| {
                            Frame::popup(ui.style())
                                .fill(colors.page)
                                .stroke(colors.border())
                                .corner_radius(6)
                                .inner_margin(Margin::same(10))
                                .shadow(colors.shadow)
                                .show(ui, |ui| {
                                    // `<input type="color">` opens Chromium's colour chooser,
                                    // not an in-page panel: reproduce its controls in the same
                                    // order and arrangement (see `chrome_color_picker`).
                                    if chrome_color_picker(ui, &mut color, colors) {
                                        let [nr, ng, nb, _] = color.to_srgba_unmultiplied();
                                        let hex = format!("#{nr:02x}{ng:02x}{nb:02x}");
                                        self.drafts.insert(hex_id, hex.clone());
                                        update = Some(json!(hex));
                                    }
                                    ui.add_space(6.0);
                                    let current_hex = format!("#{r:02x}{g:02x}{b:02x}");
                                    let draft = self
                                        .drafts
                                        .entry(hex_id)
                                        .or_insert_with(|| current_hex.clone());
                                    ui.horizontal(|ui| {
                                        // Use Canvas2D `rw_theme::text` so "Hex" renders with the GUI font stack.
                                        ui.add(
                                            text::Label::new("Hex")
                                                .style(TextStyle::gui(12.0))
                                                .color(colors.text),
                                        );
                                        ui.add_space(6.0);
                                        let hex_response = ui.add_sized(
                                            vec2(100.0, 28.0),
                                            TextEdit::singleline(draft)
                                                .id(hex_id)
                                                .font(FontId::monospace(13.0))
                                                .text_color(colors.text),
                                        );
                                        let commit = hex_response.lost_focus()
                                            || (hex_response.has_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                                        if commit || hex_response.changed() {
                                            let candidate = draft.trim();
                                            let normalized = if candidate.starts_with('#') {
                                                candidate.to_owned()
                                            } else {
                                                format!("#{candidate}")
                                            };
                                            if let Some(parsed) =
                                                color_from_json(&json!(normalized))
                                            {
                                                let [pr, pg, pb, _] =
                                                    parsed.to_srgba_unmultiplied();
                                                let hex = format!("#{pr:02x}{pg:02x}{pb:02x}");
                                                if commit {
                                                    *draft = hex.clone();
                                                }
                                                update = Some(json!(hex));
                                            } else if commit {
                                                // Revert invalid hex input so the saved valid color is never corrupted.
                                                *draft = current_hex;
                                            }
                                        }
                                    });
                                });
                        });
                    let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    let clicked_elsewhere = !swatch_response.clicked()
                        && ui.input(|i| {
                            i.pointer.any_click()
                                && i.pointer.interact_pos().is_some_and(|p| {
                                    !area_response.response.rect.contains(p) && !swatch.contains(p)
                                })
                        });
                    if escaped {
                        self.escape_consumed = true;
                        self.open_color_popup = None;
                    } else if clicked_elsewhere {
                        self.open_color_popup = None;
                    }
                }
                // settings.css:460-475 (`border-left-width: 0`, right radius 4px, 30px high)
                let reset_id = ui.scope_id().with((key_id, "reset"));
                if self.reset_control(
                    ui,
                    Rect::from_min_size(pos2(x + 100.0, cy - 15.0), vec2(COLOR_RESET_WIDTH, 30.0)),
                    reset_id,
                    colors,
                    4,
                    10.0,
                ) {
                    self.drafts.remove(&hex_id);
                    update = Some(Value::Null);
                }
            }
            SettingKind::Integer
            | SettingKind::PositiveInteger
            | SettingKind::Untranslated
            | SettingKind::String
            | SettingKind::Key => {
                // settings.css:441-448,460-475 (75x35 input, left radius 20px; 44x35 reset)
                let id = ui.scope_id().with((key_id, "value"));
                let draft = self
                    .drafts
                    .entry(id)
                    .or_insert_with(|| display_value(value).into_owned());
                let input = Rect::from_min_size(pos2(x, cy - 17.5), vec2(75.0, 35.0));
                let numeric = matches!(
                    setting.kind,
                    SettingKind::Integer | SettingKind::PositiveInteger
                );
                let focused = ui.memory(|memory| memory.has_focus(id));
                let corners = CornerRadius {
                    nw: 20,
                    sw: 20,
                    ..CornerRadius::ZERO
                };
                // settings.css:431-435 (3px focus halo and accent border).
                if numeric && focused {
                    ui.painter().rect_filled(
                        input.expand(3.0),
                        CornerRadius {
                            nw: 23,
                            sw: 23,
                            ne: 3,
                            se: 3,
                        },
                        colors.theme.looks_transparent,
                    );
                }
                ui.painter().rect(
                    input,
                    corners,
                    colors.input,
                    if numeric && focused {
                        Stroke::new(1.0, colors.theme.looks_secondary)
                    } else {
                        colors.border()
                    },
                    StrokeKind::Inside,
                );
                // Blink's `::-webkit-inner-spin-button` is 13px wide with a 2px inline margin
                // (`ui/native_theme/native_theme_aura.cc` `PaintSpinButton`: `kArrowWidth = 13`,
                // `kArrowMargin = kArrowHalfHeight = 2`), i.e. it starts 15px before the border
                // box's right edge — the field's own 12px padding plus the 1px border plus that
                // 2px margin. The 35px field has a 33px content box that the two 16px arrow
                // halves fill exactly.
                const SPINNER_WIDTH: f32 = 13.0;
                const SPINNER_INSET: f32 = 15.0;
                let text_rect = Rect::from_min_max(
                    pos2(
                        input.left() + if numeric { 13.0 } else { 12.0 },
                        input.top() + 1.0,
                    ),
                    pos2(
                        if numeric {
                            input.right() - SPINNER_INSET
                        } else {
                            input.right() - 1.0
                        },
                        input.bottom() - 1.0,
                    ),
                );
                let key_step = if numeric && focused {
                    ui.input_mut(|input| {
                        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                            Some(true)
                        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                            Some(false)
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };
                let response = ui.add(
                    rw_theme::TextInput::unframed(
                        &mut *draft,
                        text_rect,
                        TextStyle::gui(14.0),
                        colors.text,
                    )
                    .id(id),
                );
                let escape_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if numeric {
                    let spinner = Rect::from_min_size(
                        pos2(input.right() - SPINNER_INSET, input.top() + 1.0),
                        vec2(SPINNER_WIDTH, 33.0),
                    );
                    let visible = ui.rect_contains_pointer(input) || response.has_focus();
                    let step = number_spinner(ui, id, spinner, visible, colors).or(key_step);
                    // settings.jsx:408-418 supplies step=1 for both manifest kinds.
                    let min = if setting.kind == SettingKind::PositiveInteger {
                        Some(0.0)
                    } else {
                        setting.min
                    };
                    let clamp = |number: f64| {
                        number
                            .max(min.unwrap_or(f64::MIN))
                            .min(setting.max.unwrap_or(f64::MAX))
                    };
                    if let Some(up) = step {
                        let current = draft
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|number| number.is_finite())
                            .unwrap_or(0.0);
                        let base = min.unwrap_or(0.0);
                        let offset = current - base;
                        let next = if up {
                            offset.floor() + 1.0
                        } else {
                            offset.ceil() - 1.0
                        };
                        let number = clamp(base + next);
                        *draft = number.to_string();
                        if !response.has_focus() {
                            update = Some(json!((number + 0.5).floor() as i64));
                        }
                    }
                    if response.lost_focus() && !escape_pressed && step.is_none() {
                        let candidate = draft.trim();
                        if let Ok(number) =
                            (if candidate.is_empty() { "0" } else { candidate }).parse::<f64>()
                            && number.is_finite()
                        {
                            update = Some(json!((clamp(number) + 0.5).floor() as i64));
                        }
                    }
                } else if response.lost_focus() && !escape_pressed {
                    update = Some(json!(draft));
                }
                if response.lost_focus() && escape_pressed {
                    self.escape_consumed = true;
                }
                if !response.has_focus() {
                    self.drafts.remove(&id);
                }
                let reset_id = ui.scope_id().with((key_id, "reset"));
                if self.reset_control(
                    ui,
                    Rect::from_min_size(pos2(x + 75.0, cy - 17.5), vec2(RESET_WIDTH, 35.0)),
                    reset_id,
                    colors,
                    20,
                    11.0,
                ) {
                    self.drafts.remove(&id);
                    update = Some(Value::Null);
                }
            }
        }
        if let Some(value) = update {
            let _ = store.set_setting(&addon.id, &setting.id, value);
        }
    }

    /// `.reset-setting-button`: input-coloured button with no left border and rounded right side.
    fn reset_control(
        &self,
        ui: &mut Ui,
        rect: Rect,
        id: Id,
        colors: &Colors<'_>,
        right_radius: u8,
        icon_inset: f32,
    ) -> bool {
        let response = ui.interact(rect, id, Sense::click());
        css_tooltip(ui, &response, self.locale.label("reset"), colors);
        ui.painter().rect(
            rect,
            CornerRadius {
                nw: 0,
                sw: 0,
                ne: right_radius,
                se: right_radius,
            },
            colors.input,
            colors.border(),
            StrokeKind::Inside,
        );
        // `border-left-width: 0` — clear the seam against the input's own right border.
        ui.painter().rect_filled(
            Rect::from_min_max(rect.left_top(), pos2(rect.left() + 1.0, rect.bottom())),
            0,
            colors.input,
        );
        // `.reset-setting-button img { width: 20px; height: 20px; filter: $filter-icon-black }`
        // (settings.css:467-471). `.button`'s `padding: 8px 12px` (settings.css:70-84) is clamped
        // by the 44px colour column, so Chromium centres the 20px image 11px into the border box.
        paint_icon(
            ui,
            icon_tinted!("undo", colors.icon),
            Rect::from_min_size(
                pos2(rect.left() + icon_inset, rect.center().y - 10.0),
                vec2(20.0, 20.0),
            ),
        );
        response.clicked()
    }

    fn footer(
        &mut self,
        ui: &mut Ui,
        store: &mut SettingsStore,
        colors: &Colors<'_>,
        platform: &Platform,
    ) {
        // settings.css:534-540 (`.footer-buttons` row, 10px gaps) and 70-90 (`.button`: 32px)
        let left = ui.cursor().min.x;
        let top = ui.cursor().min.y;
        let mut x = left;
        let mut clicked = [false; 3];
        for (index, label) in [
            self.locale.label("resetAll"),
            self.locale.label("export"),
            self.locale.label("import"),
        ]
        .into_iter()
        .enumerate()
        {
            let width = width_of(ui, label, 14.0) + 26.0;
            let rect = Rect::from_min_size(pos2(x, top), vec2(width, 32.0));
            let id = ui.scope_id().with(("footer", index, label));
            clicked[index] = css_button(ui, rect, id, label, colors).clicked();
            x += width + 10.0;
        }
        ui.advance_cursor_after_rect(Rect::from_min_size(
            pos2(left, top),
            vec2((x - left - 10.0).max(0.0), 32.0),
        ));
        ui.add_space(10.0);

        if clicked[0] {
            self.confirm_reset_all(store, platform);
        }
        if clicked[1] {
            let data = store.export(colors.theme.mode != Mode::Dark).to_string();
            if !platform.export_file(&data) {
                self.json = data;
                self.dialog = Some(Dialog::Export);
            }
        }
        if clicked[2] && !platform.import_file() {
            self.json.clear();
            self.dialog = Some(Dialog::Import);
        }

        // settings.css:518-532 (`.footer { opacity: 0.8 }`)
        let unsupported: Vec<_> = CATALOG
            .addons
            .iter()
            .filter(|addon| !store.supported(addon))
            .map(|addon| self.locale.addon(&addon.id, "name", &addon.name).to_owned())
            .collect();
        if !unsupported.is_empty() {
            let text = format!(
                "{} {}",
                self.locale.label("unsupported"),
                unsupported.join(", ")
            );
            let layout = text::layout(
                ui.ctx(),
                &text,
                TextStyle::gui(16.0),
                Overflow::Wrap(ui.available_width()),
            );
            // settings.css:518-540 (`.footer { opacity: 0.8 }` over `$page-background`). The opacity
            // layer drops Chromium to grayscale coverage, so this run keeps the grayscale painter.
            layout.paint(
                ui.painter(),
                pos2(left, ui.cursor().min.y),
                colors.text.gamma_multiply(0.8),
            );
            ui.allocate_exact_size(vec2(ui.available_width(), layout.size.y), Sense::hover());
            ui.add_space(10.0);
        }
        let version = if self.debug {
            format!(
                "You have enabled debug mode. (Addons version {})",
                CATALOG.revision
            )
        } else {
            format!("Addons version {}", CATALOG.revision)
        };
        let style = TextStyle::gui(16.0);
        let layout = text::layout(ui.ctx(), &version, style, Overflow::Visible);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), layout.size.y), Sense::click());
        // `.footer { opacity: 0.8 }` (518-532) composites in a layer, so grayscale like above.
        layout.paint(
            ui.painter(),
            pos2(rect.left(), rect.top()),
            colors.text.gamma_multiply(0.8),
        );
        if response.clicked() {
            self.debug = !self.debug;
        }
        // The version is an inline span (settings.jsx:1158-1166), so its
        // vertical margin (settings.css:529-532) adds no space to the line box.
    }

    fn dirty_notice(
        &mut self,
        ui: &mut Ui,
        header: Rect,
        colors: &Colors<'_>,
        modal_open: bool,
    ) -> bool {
        // settings.css:556-581 (floats over the header bottom edge, inner padding 8px, radius 4px)
        let message = self.locale.label("dirty");
        let button = self.locale.label("dirtyButton");
        let width = (width_of(ui, message, 16.0) + width_of(ui, button, 14.0) + 22.0)
            .min((header.width() - 20.0).max(200.0));
        // settings.css:565,583-589 (translateY(-100%) to zero over 0.2s, ease).
        const HEIGHT: f32 = 48.0; // settings.css:569,74-77 (8px padding around a 32px button)
        let now = ui.input(|input| input.time);
        let start = *self.dirty_notice_started.get_or_insert(now);
        let progress = ((now - start) / 0.2).clamp(0.0, 1.0) as f32;
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
        let top = header.bottom() - 8.0 - HEIGHT * (1.0 - rw_theme::css_ease(progress));
        let area = Rect::from_min_size(
            pos2(
                (header.center().x - width * 0.5).max(header.left() + 10.0),
                top,
            ),
            vec2(width, HEIGHT),
        );
        ui.scope_builder(
            UiBuilder::new().max_rect(area).layer_id(egui::LayerId::new(
                egui::Order::Middle,
                ui.scope_id().with("reload"),
            )),
            |ui| {
                if modal_open {
                    ui.disable();
                }
                Frame::new()
                    .fill(colors.theme.ui_tertiary)
                    .shadow(colors.shadow)
                    .corner_radius(4)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_height(32.0);
                            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                            ui.add(
                                text::Label::new(message)
                                    .style(TextStyle::gui(16.0))
                                    .color(colors.text),
                            );
                            let button_rect = Rect::from_min_size(
                                ui.cursor().min,
                                vec2(width_of(ui, button, 14.0) + 26.0, 32.0),
                            );
                            ui.advance_cursor_after_rect(button_rect);
                            let response = css_button(
                                ui,
                                button_rect,
                                ui.scope_id().with("reload-now"),
                                button,
                                colors,
                            );
                            response.clicked() && !modal_open
                        })
                        .inner
                    })
                    .inner
            },
        )
        .inner
    }

    fn import(&self, store: &mut SettingsStore, text: &str) -> Result<(), String> {
        let data = serde_json::from_str::<Value>(text).map_err(|error| error.to_string())?;
        store.import(&data).map_err(|error| error.to_string())
    }

    fn confirm_reset_all(&mut self, store: &mut SettingsStore, platform: &Platform) {
        // scratch-gui addons/settings/settings.jsx:1001-1007 uses window.confirm.
        match platform.confirm(self.locale.label("confirmResetAll")) {
            Some(true) => self.reset_all(store, platform),
            Some(false) => {}
            None => self.dialog = Some(Dialog::ResetAll),
        }
    }

    fn reset_all(&mut self, store: &mut SettingsStore, platform: &Platform) {
        store.reset_all();
        // settings.jsx:937-940 clears the hash when the search changes.
        if !self.search.is_empty() {
            platform.clear_search();
        }
        self.search.clear();
        self.drafts.clear();
        self.card_heights.clear();
        self.open_color_popup = None;
    }

    fn dialogs(
        &mut self,
        ui: &Ui,
        store: &mut SettingsStore,
        platform: &Platform,
        colors: &Colors<'_>,
    ) {
        let modal_frame = Frame::popup(ui.style())
            .fill(colors.page)
            .stroke(colors.border())
            .corner_radius(8)
            .inner_margin(Margin::same(16))
            .shadow(colors.shadow);
        if let Some(error) = &self.error {
            let ok_label = rw_i18n::t("gui.prompt.ok", "OK");
            let outcome = egui::Modal::new(ui.scope_id().with("addon-settings-error"))
                .frame(modal_frame)
                .show(ui.ctx(), |ui| {
                    ui.set_min_width(300.0);
                    ui.add(
                        text::Label::new(error)
                            .style(TextStyle::gui(14.0))
                            .wrap()
                            .color(colors.text),
                    );
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let rect = Rect::from_min_size(
                            ui.cursor().min,
                            vec2(width_of(ui, &ok_label, 14.0) + 26.0, 32.0),
                        );
                        ui.advance_cursor_after_rect(rect);
                        css_button(ui, rect, ui.scope_id().with("error-ok"), &ok_label, colors)
                            .clicked()
                    })
                    .inner
                });
            if outcome.inner || outcome.should_close() {
                self.error = None;
            }
            return;
        }
        let Some(dialog) = &self.dialog else { return };
        let outcome = egui::Modal::new(ui.scope_id().with("addon-settings-confirm"))
            .frame(modal_frame)
            .show(ui.ctx(), |ui| {
                ui.set_min_width(340.0);
                ui.set_max_width(460.0);
                match dialog {
                    Dialog::ResetAll => {
                        ui.add(
                            text::Label::new(self.locale.label("confirmResetAll"))
                                .style(TextStyle::gui(14.0))
                                .wrap()
                                .color(colors.text),
                        );
                    }
                    Dialog::Danger(_) => {
                        // Native fallback for the browser `confirm()`; the web page never sets
                        // this variant because `Platform::confirm` answers it directly.
                        ui.add(
                            text::Label::new(self.locale.label("enableDangerous"))
                                .style(TextStyle::gui(14.0))
                                .wrap()
                                .color(colors.text),
                        );
                    }
                    Dialog::Import | Dialog::Export => {
                        let export = matches!(dialog, Dialog::Export);
                        ui.add(
                            text::Label::new(self.locale.label(if export {
                                "export"
                            } else {
                                "import"
                            }))
                            .style(TextStyle::gui(16.0).bold())
                            .color(colors.text),
                        );
                        ui.add_space(8.0);
                        // The JSON body is monospace in both TurboWarp and the browser's textarea.
                        ui.add(
                            TextEdit::multiline(&mut self.json)
                                .desired_rows(10)
                                .desired_width(420.0)
                                .font(FontId::monospace(13.0))
                                .text_color(colors.text),
                        );
                    }
                }
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    let accept_label = match dialog {
                        Dialog::ResetAll => rw_i18n::t("gui.prompt.ok", "OK"),
                        Dialog::Danger(_) => rw_i18n::t("tw.addons.enable", "Enable"),
                        Dialog::Import => self.locale.label("import").to_owned(),
                        Dialog::Export => rw_i18n::t("tw.addons.copy", "Copy"),
                    };
                    let cancel_label = rw_i18n::t("gui.prompt.cancel", "Cancel");
                    // `Layout::right_to_left` paints the first widget at the right edge, so the
                    // accept button goes first to match TurboWarp's Cancel | OK order.
                    let accept = {
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(width_of(ui, &accept_label, 14.0) + 26.0, 32.0),
                            Sense::hover(),
                        );
                        let response =
                            ui.interact(rect, ui.scope_id().with("dialog-accept"), Sense::click());
                        ui.painter().rect_filled(
                            rect,
                            4,
                            if response.hovered() {
                                colors.theme.looks_secondary_dark
                            } else {
                                colors.theme.looks_secondary
                            },
                        );
                        text::paint_aligned(
                            ui.painter(),
                            rect.center(),
                            Align2::CENTER_CENTER,
                            &accept_label,
                            TextStyle::gui(14.0),
                            Color32::WHITE,
                        );
                        response.clicked()
                    };
                    let cancel = {
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(width_of(ui, &cancel_label, 14.0) + 26.0, 32.0),
                            Sense::hover(),
                        );
                        css_button(
                            ui,
                            rect,
                            ui.scope_id().with("dialog-cancel"),
                            &cancel_label,
                            colors,
                        )
                        .clicked()
                    };
                    (cancel, accept)
                })
                .inner
            });
        let (cancel, accept) = outcome.inner;
        if accept {
            match dialog {
                Dialog::ResetAll => self.reset_all(store, platform),
                Dialog::Danger(id) => {
                    let _ = store.set_enabled(id, Some(true));
                }
                Dialog::Import => match self.import(store, &self.json) {
                    Ok(()) => {
                        self.search.clear();
                        self.drafts.clear();
                    }
                    Err(error) => self.error = Some(error),
                },
                Dialog::Export => ui.ctx().copy_text(self.json.clone()),
            }
        }
        if cancel || accept || outcome.should_close() {
            self.dialog = None;
        }
    }
}

fn rgb(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(crate) fn color_from_json(value: &Value) -> Option<Color32> {
    let color = value.as_str()?.strip_prefix('#')?;
    match color.len() {
        6 => u32::from_str_radix(color, 16).ok().map(rgb),
        8 => {
            let rgba = u32::from_str_radix(color, 16).ok()?;
            Some(Color32::from_rgba_unmultiplied(
                (rgba >> 24) as u8,
                (rgba >> 16) as u8,
                (rgba >> 8) as u8,
                rgba as u8,
            ))
        }
        _ => None,
    }
}

/// Draw a `.button` and return its hover tooltip response.
fn css_button(ui: &mut Ui, rect: Rect, id: Id, label: &str, colors: &Colors<'_>) -> Response {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if response.hovered() {
        colors.theme.ui_tertiary
    } else {
        colors.theme.ui_secondary
    };
    // settings.css:70-90 (`.button`: `background: $ui-secondary`, 1px `$ui-black-transparent`
    // border, radius 4px), painted under the border like Chromium's border-box background.
    paint_bordered_box(ui.painter(), rect, 4, fill, colors.border());
    let layout = text::layout(ui.ctx(), label, TextStyle::gui(14.0), Overflow::Visible);
    paint_text_opaque_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        &layout,
        colors.text,
        fill,
    );
    response
}

fn fancy_checkbox(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    checked: &mut bool,
    colors: &Colors<'_>,
) -> bool {
    // settings.css:436-440 (20x20) + components/tw-fancy-checkbox/checkbox.css:4-20
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *checked = !*checked;
    }
    // settings.css:423-440 overrides the generic checkbox's idle background with
    // $input-background. checkbox.css:15-23 supplies the interaction border and checked fill.
    let theme = colors.theme;
    let focused_or_active = response.has_focus() || response.is_pointer_button_down_on();
    let border = if *checked || response.hovered() || focused_or_active {
        theme.looks_secondary
    } else {
        theme.ui_black_transparent
    };
    let fill = if *checked {
        theme.looks_secondary
    } else {
        theme.input_background
    };
    // settings.css:431-435 and checkbox.css:18-20 (solid 3px focus/active shadow).
    if focused_or_active {
        ui.painter()
            .rect_filled(rect.expand(3.0), 7, theme.looks_transparent);
    }
    paint_bordered_box(ui.painter(), rect, 4, fill, Stroke::new(1.0, border));

    if *checked {
        // checkbox.svg: viewBox 24 scaled to 20px, 2px white stroke with round caps.
        let scale = rect.width() / 24.0;
        let pts = [
            pos2(rect.left() + 4.0 * scale, rect.top() + 12.0 * scale),
            pos2(rect.left() + 10.0 * scale, rect.top() + 18.0 * scale),
            pos2(rect.left() + 20.0 * scale, rect.top() + 6.0 * scale),
        ];
        ui.painter().add(egui::Shape::line(
            pts.to_vec(),
            Stroke::new(2.0 * scale, Color32::WHITE),
        ));
    }
    response.clicked()
}

fn paint_switch(ui: &Ui, rect: Rect, enabled: bool, colors: &Colors<'_>) {
    // settings.css:280-316 (40x22 switch, radius 12px, off #333333, 12px white knob)
    let fill = if enabled {
        colors.theme.looks_secondary
    } else {
        rgb(0x333333)
    };
    // The switch's own background is painted under its translucent 1px border, so the border
    // reads as #2b2b2b (15% black over #333) like the reference, not as 15% black over the page.
    paint_bordered_box(ui.painter(), rect, 12, fill, colors.border());
    let x = if enabled {
        rect.right() - 10.0
    } else {
        rect.left() + 11.0
    };
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), 6.0, Color32::WHITE);
}

fn paint_icon(ui: &Ui, icon: egui::Image<'_>, rect: Rect) {
    let _span = span("addons-icons");
    icon.paint_at(ui, rect);
}

fn paint_expand(ui: &Ui, rect: Rect, color: Color32, expanded: bool, size: f32) {
    let icon = icon_tinted!("expand", color);
    let icon = if expanded {
        icon.uv(Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 0.0)))
    } else {
        icon
    };
    paint_icon(
        ui,
        icon,
        Rect::from_center_size(rect.center(), vec2(size, size)),
    );
}

/// Chromium's colour chooser (`ui/views/color_chooser/color_chooser_view.cc`), which is what
/// TurboWarp's `<input type="color">` opens. It is a separate browser window, so the in-page Rust
/// UI draws the same controls in the same order: a 240x180 hue-saturation field whose bottom
/// quarter ramps to black (`kHueAndSaturationGradientEnd = 0.75`), then the eye-dropper button,
/// the 24x24 current colour and the hue slider, then the R/G/B strips with their value boxes and
/// the Hex row. Returns true while any control changes the colour.
fn chrome_color_picker(ui: &mut Ui, color: &mut Color32, colors: &Colors<'_>) -> bool {
    // `ColorChooserView` metrics in DIPs: `kHueAndSaturationWidth = 240`,
    // `kHueAndSaturationHeight = 180`, a 24px current-colour swatch, a 16px slider row.
    const FIELD_WIDTH: f32 = 240.0;
    const FIELD_HEIGHT: f32 = 180.0;
    const FIELD_GRADIENT: f32 = 0.75; // `kHueAndSaturationGradientEnd`
    const SWATCH: f32 = 24.0;
    const SLIDER_HEIGHT: f32 = 16.0;
    const STRIP_HEIGHT: f32 = 8.0;
    const VALUE_WIDTH: f32 = 50.0;
    let mut hsv = rgb_to_hsv(*color);
    let mut changed = false;
    let block = ui
        .allocate_exact_size(vec2(FIELD_WIDTH, 0.0), Sense::hover())
        .0;
    let left = block.left();
    let top = block.top();
    let mut y = top;

    // `ColorChooserView` hue/saturation field.
    let field = Rect::from_min_size(pos2(left, y), vec2(FIELD_WIDTH, FIELD_HEIGHT));
    let field_response = ui.interact(
        field,
        ui.scope_id().with("color-field"),
        Sense::click_and_drag(),
    );
    paint_hsv_field(ui, field, FIELD_GRADIENT, hsv.h);
    if let Some(pos) = pointer_pos(ui, &field_response).filter(|p| field.contains(*p)) {
        hsv.s = ((pos.x - field.left()) / FIELD_WIDTH).clamp(0.0, 1.0);
        let fy = ((pos.y - field.top()) / FIELD_HEIGHT).clamp(0.0, 1.0);
        hsv.v = if fy < FIELD_GRADIENT {
            1.0
        } else {
            (1.0 - (fy - FIELD_GRADIENT) / (1.0 - FIELD_GRADIENT)).clamp(0.0, 1.0)
        };
        changed = true;
    }
    paint_marker(
        ui,
        pos2(
            field.left() + hsv.s * FIELD_WIDTH,
            field.top() + marker_y(hsv.v, FIELD_GRADIENT) * FIELD_HEIGHT,
        ),
        colors,
    );
    y = field.bottom() + 8.0;

    // Eye-dropper, current colour, hue slider.
    let glass = Rect::from_min_size(pos2(left, y), vec2(SWATCH, SWATCH));
    let glass_response = ui.interact(glass, ui.scope_id().with("color-dropper"), Sense::click());
    paint_eyedropper(ui, glass, colors.icon);
    let swatch = glass.translate(vec2(SWATCH + 8.0, 0.0));
    ui.painter().rect(
        swatch,
        2,
        *color,
        Stroke::new(1.0, colors.theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    let track = Rect::from_min_max(
        pos2(swatch.right() + 24.0, y + (SWATCH - STRIP_HEIGHT) * 0.5),
        pos2(left + FIELD_WIDTH, y + (SWATCH + STRIP_HEIGHT) * 0.5),
    );
    let track_response = ui.interact(
        track,
        ui.scope_id().with("color-hue"),
        Sense::click_and_drag(),
    );
    paint_hue_slider(ui, track);
    if let Some(pos) = pointer_pos(ui, &track_response).filter(|p| track.contains(*p)) {
        hsv.h = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        changed = true;
    }
    paint_knob(
        ui,
        pos2(track.left() + hsv.h * track.width(), track.center().y),
        colors,
    );
    y += SWATCH + 8.0;

    // R / G / B strips with their value boxes.
    let mut channels = [color.r(), color.g(), color.b()];
    for (index, label) in ["R", "G", "B"].iter().enumerate() {
        text::paint_aligned(
            ui.painter(),
            pos2(left + 4.0, y + SLIDER_HEIGHT * 0.5),
            Align2::LEFT_CENTER,
            *label,
            TextStyle::gui(12.0),
            colors.text,
        );
        let strip = Rect::from_min_max(
            pos2(left + 16.0, y + (SLIDER_HEIGHT - STRIP_HEIGHT) * 0.5),
            pos2(
                left + FIELD_WIDTH - VALUE_WIDTH - 8.0,
                y + (SLIDER_HEIGHT + STRIP_HEIGHT) * 0.5,
            ),
        );
        let strip_response = ui.interact(
            strip,
            ui.scope_id().with(("color-channel", index)),
            Sense::click_and_drag(),
        );
        paint_channel_slider(ui, strip, hsv, index);
        if let Some(pos) = pointer_pos(ui, &strip_response).filter(|p| strip.contains(*p)) {
            let t = ((pos.x - strip.left()) / strip.width()).clamp(0.0, 1.0);
            channels[index] = (t * 255.0).round() as u8;
            changed = true;
        }
        paint_knob(
            ui,
            pos2(
                strip.left() + channels[index] as f32 / 255.0 * strip.width(),
                strip.center().y,
            ),
            colors,
        );
        paint_value_box(
            ui,
            Rect::from_min_size(
                pos2(left + FIELD_WIDTH - VALUE_WIDTH, y),
                vec2(VALUE_WIDTH, SLIDER_HEIGHT),
            ),
            &channels[index].to_string(),
            colors,
        );
        y += SLIDER_HEIGHT + 3.0;
    }
    if changed {
        *color = Color32::from_rgb(channels[0], channels[1], channels[2]);
    }

    // Hex row.
    y += 5.0;
    text::paint_aligned(
        ui.painter(),
        pos2(left + 4.0, y + SLIDER_HEIGHT * 0.5),
        Align2::LEFT_CENTER,
        "Hex",
        TextStyle::gui(12.0),
        colors.text,
    );
    paint_value_box(
        ui,
        Rect::from_min_size(
            pos2(left + 32.0, y),
            vec2(FIELD_WIDTH - 40.0, SLIDER_HEIGHT),
        ),
        &format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b()),
        colors,
    );
    y += SLIDER_HEIGHT;
    ui.advance_cursor_after_rect(Rect::from_min_size(
        block.left_top(),
        vec2(FIELD_WIDTH, y - top),
    ));
    // The eye-dropper samples the screen in Chromium; there is no screen sampler behind the wasm
    // canvas, so the button only claims its click.
    let _ = glass_response;
    changed
}

/// `color_tracking_image_view.cc`: the crosshair ring at the current hue/saturation.
fn paint_marker(ui: &Ui, center: Pos2, colors: &Colors<'_>) {
    let painter = ui.painter();
    painter.circle_stroke(center, 5.0, Stroke::new(2.0, Color32::WHITE));
    painter.circle_stroke(center, 5.0, Stroke::new(1.0, colors.theme.page_foreground));
}

fn paint_knob(ui: &Ui, center: Pos2, colors: &Colors<'_>) {
    let painter = ui.painter();
    painter.circle_stroke(center, 7.0, Stroke::new(1.0, colors.theme.page_foreground));
    painter.circle_stroke(center, 6.0, Stroke::new(1.0, Color32::WHITE));
}

/// `ColorChooserView`'s hue/saturation bitmap: saturation along x, value along y, and the bottom
/// `1 - gradient_end` of the field ramping from the full-saturation colour to black.
fn paint_hsv_field(ui: &Ui, rect: Rect, gradient_end: f32, hue: f32) {
    let painter = ui.painter_at(rect);
    const STEPS: usize = 64;
    let cell = rect.height() / STEPS as f32;
    for step in 0..STEPS {
        let t = (step as f32 + 0.5) / STEPS as f32;
        let value = if t < gradient_end {
            1.0
        } else {
            1.0 - (t - gradient_end) / (1.0 - gradient_end)
        };
        let row = Rect::from_min_size(
            pos2(rect.left(), rect.top() + step as f32 * cell),
            vec2(rect.width(), cell + 0.5),
        );
        painter.add(egui::Shape::mesh(gradient_quad(
            row,
            hsv_color(hue, 0.0, value),
            hsv_color(hue, 1.0, value),
        )));
    }
}

fn paint_hue_slider(ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    const STEPS: usize = 96;
    let cell = rect.width() / STEPS as f32;
    for step in 0..STEPS {
        let hue = (step as f32 + 0.5) / STEPS as f32;
        painter.rect_filled(
            Rect::from_min_size(
                pos2(rect.left() + step as f32 * cell, rect.top()),
                vec2(cell + 0.5, rect.height()),
            ),
            0,
            hsv_color(hue, 1.0, 1.0),
        );
    }
}

/// One R/G/B strip: the hue/saturation colour with that channel ramped 0..255.
fn paint_channel_slider(ui: &Ui, rect: Rect, hsv: Hsv, channel: usize) {
    let painter = ui.painter_at(rect);
    let (r, g, b) = hsv_to_rgb(hsv.h, hsv.s, hsv.v);
    let mut rgb = [r, g, b];
    const STEPS: usize = 96;
    let cell = rect.width() / STEPS as f32;
    for step in 0..STEPS {
        rgb[channel] = ((step as f32 + 0.5) / STEPS as f32 * 255.0).round() as u8;
        painter.rect_filled(
            Rect::from_min_size(
                pos2(rect.left() + step as f32 * cell, rect.top()),
                vec2(cell + 0.5, rect.height()),
            ),
            0,
            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
        );
    }
}

fn paint_value_box(ui: &Ui, rect: Rect, value: &str, colors: &Colors<'_>) {
    ui.painter().rect(
        rect,
        2,
        colors.page,
        Stroke::new(1.0, colors.theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    text::paint_aligned(
        ui.painter(),
        pos2(rect.left() + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        value,
        TextStyle::gui(12.0),
        colors.text,
    );
}

/// `vector_icons/eyedropper.icon` at 24px.
fn paint_eyedropper(ui: &Ui, rect: Rect, color: Color32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.5, color);
    let tail = rect.left_bottom() + vec2(4.0, -4.0);
    let head = rect.right_top() + vec2(-2.0, 2.0);
    painter.line_segment([tail, head], stroke);
    painter.line_segment([tail + vec2(0.0, 3.0), head + vec2(0.0, 3.0)], stroke);
}

/// The field's vertical position `0..=1` for a value, with the black band merged below
/// `gradient_end`.
fn marker_y(value: f32, gradient_end: f32) -> f32 {
    if value >= 1.0 {
        0.0
    } else {
        (gradient_end + (1.0 - value) * (1.0 - gradient_end)).clamp(0.0, 1.0)
    }
}

fn pointer_pos(ui: &Ui, response: &Response) -> Option<Pos2> {
    (response.clicked() || response.dragged())
        .then(|| ui.ctx().pointer_interact_pos())
        .flatten()
}

fn hsv_color(hue: f32, saturation: f32, value: f32) -> Color32 {
    let (r, g, b) = hsv_to_rgb(hue, saturation, value);
    Color32::from_rgb(r, g, b)
}

fn gradient_quad(rect: Rect, left: Color32, right: Color32) -> egui::epaint::Mesh {
    let mut mesh = egui::epaint::Mesh::default();
    for (corner, color) in [
        (rect.left_top(), left),
        (rect.right_top(), right),
        (rect.left_bottom(), left),
        (rect.right_bottom(), right),
    ] {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    mesh
}

/// A hue/saturation/value triple with hue in `0..=1`.
#[derive(Clone, Copy)]
struct Hsv {
    h: f32,
    s: f32,
    v: f32,
}

fn rgb_to_hsv(color: Color32) -> Hsv {
    let r = color.r() as f32 / 255.0;
    let g = color.g() as f32 / 255.0;
    let b = color.b() as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta == 0.0 {
        0.0
    } else if max == r {
        (((g - b) / delta) % 6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    Hsv {
        h: if h < 0.0 { h + 1.0 } else { h },
        s: if max == 0.0 { 0.0 } else { delta / max },
        v: max,
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = (h.fract() + 1.0).fract() * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

/// Chromium's `::-webkit-inner-spin-button` (`ui/native_theme/native_theme_aura.cc`
/// `PaintSpinButton`): two `kArrowHeight`-tall (16px) halves filling the 33px content box of the
/// 35px `.setting` field, split by a 1px `kSeparatorLineHeight` line, each with a 4px tall /
/// 2px half-wide triangle centred in it. Blink shows it only while the pointer is over the field.
fn number_spinner(ui: &Ui, id: Id, rect: Rect, visible: bool, colors: &Colors<'_>) -> Option<bool> {
    if !visible {
        return None;
    }
    // `ColorProvider::kColorId_ArrowColor` / `kColorId_SeparatorColor`: the arrow uses the text
    // colour and the separator `$ui-black-transparent`.
    let arrow = colors.text;
    let separator = colors.border_color();
    let middle = rect.center().y;
    let upper = Rect::from_min_max(rect.min, pos2(rect.right(), middle - 0.5));
    let lower = Rect::from_min_max(pos2(rect.left(), middle + 0.5), rect.max);
    // `kSeparatorLineHeight = 1`: the hairline between the two 16px halves.
    ui.painter()
        .hline(rect.x_range(), middle, Stroke::new(1.0, separator));
    let mut direction = None;
    for (half, up) in [(upper, true), (lower, false)] {
        let response = ui.interact(half, id.with(up), Sense::click() - Sense::FOCUSABLE);
        let color = if response.hovered() {
            arrow
        } else {
            arrow.gamma_multiply(0.65)
        };
        let dy = if up { 1.0 } else { -1.0 };
        let tip = half.center() - vec2(0.0, dy);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![tip, tip + vec2(2.0, dy), tip + vec2(-2.0, dy)],
            color,
            Stroke::NONE,
        ));
        if response.clicked() {
            direction = Some(up);
        }
    }
    direction
}

fn paint_selectable_description(
    ui: &Ui,
    id: Id,
    layout: &text::TextLayout,
    position: Pos2,
    color: Color32,
) {
    let mut top = position.y;
    for (index, line) in layout.lines.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(position.x, top), vec2(line.width, line.height));
        select_text_run(ui, id.with(index), rect, &line.text);
        top += line.height;
    }
    layout.paint(ui.painter(), position, color);
}

fn select_text_run(ui: &Ui, id: Id, rect: Rect, value: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click_and_drag() - Sense::FOCUSABLE);
    if ui.is_rect_visible(rect) && !value.is_empty() {
        // Keep the Canvas2D text and its line boxes. egui handles the cursor,
        // highlight and copy using a galley fitted to the painted run.
        let mut galley = ui.painter().layout_no_wrap(
            value.to_owned(),
            FontId::proportional(14.0),
            Color32::TRANSPARENT,
        );
        let geometry = Arc::make_mut(&mut galley);
        let scale = rect.width() / geometry.size().x.max(f32::EPSILON);
        geometry.rect = Rect::from_min_size(Pos2::ZERO, rect.size());
        geometry.mesh_bounds = Rect::NOTHING;
        geometry.num_indices = 0;
        geometry.num_vertices = 0;
        for placed in &mut geometry.rows {
            let row = Arc::make_mut(&mut placed.row);
            row.size = rect.size();
            row.visuals = Default::default();
            for glyph in &mut row.glyphs {
                glyph.pos.x *= scale;
                glyph.advance_width *= scale;
                glyph.first_vertex = 0;
            }
        }
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &response,
            rect.min,
            galley,
            Color32::TRANSPARENT,
            Stroke::NONE,
        );
    }
    response
}

/// Paint a text run with the browser's LCD (subpixel) rasterizer when it sits on an opaque surface.
///
/// The reference settings page is a plain HTML document, so every label Chromium draws on an opaque
/// background carries coloured coverage fringes (`settings.css` `body`/`.addon` `$page-background`
/// and `$ui-secondary` header). `layout.paint` reads coverage back from a transparent canvas, which
/// is always grayscale; `text::paint_opaque` renders the same run on an opaque tile instead.
/// `background` must be the fully opaque colour under the run.
fn paint_text_opaque(
    painter: &egui::Painter,
    position: Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    #[cfg(target_arch = "wasm32")]
    if text::paint_opaque(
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
    #[cfg(not(target_arch = "wasm32"))]
    let _ = background;
    layout.paint(painter, position, color);
}

/// `paint_text_opaque` positioned by its CSS line box, mirroring `text::paint_aligned`'s rounding.
fn paint_text_opaque_aligned(
    painter: &egui::Painter,
    anchor: Pos2,
    align: Align2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    let mut position = align.anchor_size(anchor, layout.size).min;
    if align.y() == egui::Align::Center {
        // Blink flexbox `align-items: center` snaps the line box to a whole CSS pixel.
        position.y = position.y.round();
    }
    paint_text_opaque(painter, position, layout, color, background);
}

/// Error function for the Gaussian CSS shadow falloff. Abramowitz & Stegun 7.1.26,
/// |error| < 1.5e-7 — far below one 8-bit alpha step. `core` has no `erf`.
fn erf(x: f32) -> f32 {
    const A: [f32; 6] = [
        0.070_523_076,   // a1
        0.042_282_01,    // a2
        0.009_270_527,   // a3
        0.000_152_014_3, // a4
        0.000_276_567_2, // a5
        0.000_043_063_8, // a6
    ];
    let ax = x.abs();
    let poly =
        1.0 + ax * (A[0] + ax * (A[1] + ax * (A[2] + ax * (A[3] + ax * (A[4] + ax * A[5])))));
    let value = 1.0 - 1.0 / poly.powi(16);
    if x < 0.0 { -value } else { value }
}

/// Paint `box-shadow: <dx> <dy> <blur> <spread> <color>` the way Chromium composites it under an
/// element with an opaque background: the penumbra only shows outside the border box.
///
/// `epaint::Shadow` blurs *inward* (`RectShape::blur_width` widens the feather ring inside the
/// rect), so its penumbra disappears outside the element and it darkens the inner half of a
/// translucent 1px border — RustWarp drew `rgb(185,185,185)` along a card's bottom border where the
/// reference draws the flat 15% black over white `rgb(217,217,217)`
/// (settings.css:203-212 `box-shadow: 0 2px 5px $shadow`, `$ui-black-transparent` border).
///
/// CSS Backgrounds 3 §7.1 defines the blur radius as twice the standard deviation, so a band `d` px
/// outside the shadow edge has composite alpha `A * Phi(-d / sigma)`. Band `j` is the 1px ring
/// `expand(j)` produces around the shadow box, whose centre sits `j - 0.5` px outside that edge, so
/// one ring per band reproduces the reference along the straight edges and around the rounded
/// corners. For a card's `0 2px 5px` shadow the rows below the border box are
/// 227/233/239/245/249/252/254 (reference.png, y=152..158), exactly what the rings produce.
fn paint_box_shadow(painter: &Painter, border_box: Rect, corner: f32, shadow: &Shadow) {
    painter.add(box_shadow_shapes(border_box, corner, shadow));
}

/// The shapes for `paint_box_shadow`, for callers that reserve their paint slot up front.
fn box_shadow_shapes(border_box: Rect, corner: f32, shadow: &Shadow) -> egui::Shape {
    let blur = f32::from(shadow.blur);
    let alpha = f32::from(shadow.color.a()) / 255.0;
    if blur <= 0.0 || alpha <= 0.0 {
        return egui::Shape::Noop;
    }
    let sigma = blur * 0.5;
    let [dx, dy] = shadow.offset;
    let shadow_box = border_box
        .translate(vec2(f32::from(dx), f32::from(dy)))
        .expand(f32::from(shadow.spread));
    let [r, g, b, _] = shadow.color.to_srgba_unmultiplied();
    // Bands inside the shadow box are only visible where the offset pushes the border box outside
    // it; paint `max(|dx|, |dy|) + 1` of them so those strips are covered too.
    let inside = i32::from(dx).abs().max(i32::from(dy).abs()) + 1;
    // Past five px out the falloff is below one 8-bit step on the reference's blur curve.
    const OUTSIDE: i32 = 5;
    let mut shapes = Vec::new();
    for j in (-inside..=OUTSIDE).rev() {
        // Band `j` is the 1px ring `expand(j)` turns into; an `Inside` stroke on it covers
        // `[edge + j - 1, edge + j]`, whose centre sits `j - 0.5` px outside the shadow edge.
        let distance = j as f32 - 0.5;
        let band = alpha * 0.5 * (1.0 - erf(distance / (sigma * std::f32::consts::SQRT_2)));
        let a = (band * 255.0).round().clamp(0.0, 255.0) as u8;
        if a == 0 {
            continue;
        }
        let radius = (corner + j as f32).max(0.0).round() as u8;
        shapes.push(egui::Shape::rect_stroke(
            shadow_box.expand(j as f32),
            CornerRadius::same(radius),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(r, g, b, a)),
            StrokeKind::Inside,
        ));
    }
    egui::Shape::Vec(shapes)
}

/// Paint a CSS border box: an opaque background over the *whole* border box, then the 1px
/// translucent border on top.
///
/// `epaint`'s `StrokeKind::Inside` shrinks the fill by the stroke width, so a translucent border
/// would otherwise composite over whatever is behind the element (the focus halo, a box-shadow, the
/// page) instead of over the element's own background. Chromium's `background-clip: border-box`
/// paints the background under the border, which is why `$ui-black-transparent` over white is the
/// flat `rgb(217,217,217)` in the reference.
fn paint_bordered_box(
    painter: &Painter,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    fill: Color32,
    border: Stroke,
) {
    let radius = radius.into();
    painter.rect_filled(rect, radius, fill);
    if !border.is_empty() {
        painter.rect_stroke(rect, radius, border, StrokeKind::Inside);
    }
}

/// Draw a `.notice` box and return its height.
fn notice(ui: &Ui, x: f32, y: f32, width: f32, message: &str) -> f32 {
    // settings.css:384-399 (rgba(154,212,207,0.7), radius 5px, padding 10px, 16px icon + 10px gap)
    let text_width = (width - 46.0).max(0.0);
    let layout = text::layout(
        ui.ctx(),
        message,
        TextStyle::gui(14.0).bold(),
        Overflow::Wrap(text_width),
    );
    let height = layout.size.y.max(16.0) + 20.0;
    let rect = Rect::from_min_size(pos2(x, y), vec2(width, height));
    ui.painter()
        .rect_filled(rect, 5, Color32::from_rgba_unmultiplied(154, 212, 207, 179));
    paint_icon(
        ui,
        icon!("info"),
        Rect::from_min_size(
            pos2(rect.left() + 10.0, rect.center().y - 8.0),
            vec2(16.0, 16.0),
        ),
    );
    layout.paint(
        ui.painter(),
        pos2(rect.left() + 36.0, rect.center().y - layout.size.y * 0.5),
        Color32::BLACK,
    );
    height
}

/// Browser native title tooltips use the document font stack, so paint them with
/// `rw_theme::text` (Canvas2D) instead of egui's bundled face.
fn css_tooltip(ui: &Ui, response: &Response, label: &str, colors: &Colors<'_>) {
    // Browser title tooltips wait ~400ms before appearing (Chromium's `TooltipDelayMs`), the same
    // delay `rw_theme` installs on `style.interaction.tooltip_delay`.
    let hover_key = response.id.with("hover-start");
    let now = ui.input(|input| input.time);
    let delay = ui.style().interaction.tooltip_delay as f64;
    if label.is_empty() || !response.hovered() {
        ui.data_mut(|data| data.remove_temp::<f64>(hover_key));
        return;
    }
    let since = ui
        .data(|data| data.get_temp::<f64>(hover_key))
        .unwrap_or_else(|| {
            ui.data_mut(|data| data.insert_temp(hover_key, now));
            now
        });
    if now - since < delay {
        return;
    }
    let style = TextStyle::gui(12.0);
    let layout = text::layout(ui.ctx(), label, style, Overflow::Visible);
    let padding = vec2(8.0, 4.0);
    let anchor = response.rect.left_bottom() + vec2(0.0, 6.0);
    let screen = ui.ctx().content_rect();
    let size = layout.size + padding * 2.0;
    let mut min = anchor;
    if min.x + size.x > screen.right() - 4.0 {
        min.x = (screen.right() - 4.0 - size.x).max(screen.left() + 4.0);
    }
    if min.y + size.y > screen.bottom() - 4.0 {
        min.y = (response.rect.top() - 6.0 - size.y).max(screen.top() + 4.0);
    }
    let rect = Rect::from_min_size(min, size);
    // An `Area` gives the tooltip its own `Order::Tooltip` layer and clip rect.
    egui::Area::new(ui.scope_id().with("css-tooltip"))
        .order(egui::Order::Tooltip)
        .fixed_pos(rect.min)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            let rect = Rect::from_min_size(rect.min, size);
            ui.painter().rect(
                rect,
                4,
                colors.theme.popover_background,
                colors.border(),
                StrokeKind::Inside,
            );
            layout.paint(ui.painter(), rect.min + padding, colors.text);
        });
}

fn width_of(ui: &Ui, label: &str, size: f32) -> f32 {
    text::measure_width(ui.ctx(), label, TextStyle::gui(size))
}

type CategoryGroup = (&'static str, Vec<&'static Manifest>);
static CATEGORY_GROUPS: LazyLock<[CategoryGroup; 3]> = LazyLock::new(|| {
    ["new", "others", "danger"].map(|category| {
        (
            category,
            CATALOG
                .addons
                .iter()
                .filter(|addon| category_for(addon) == category)
                .collect(),
        )
    })
});

fn category_for(addon: &Manifest) -> &'static str {
    if addon.tags.iter().any(|tag| tag == "new") {
        "new"
    } else if addon.no_compiler || addon.tags.iter().any(|tag| tag == "danger") {
        "danger"
    } else {
        "others"
    }
}

fn words(text: &str) -> Vec<String> {
    let normalized: String = text
        .nfd()
        .filter(|c| !matches!(*c, '\u{0300}'..='\u{036f}'))
        .flat_map(char::to_lowercase)
        .map(|ch| if "'\"()-+,./[]".contains(ch) { ' ' } else { ch })
        .collect();
    normalized
        .trim()
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

type SearchFields = Vec<(f32, Vec<String>)>;

impl SearchCache {
    fn results(
        &mut self,
        query: &str,
        locale: &Locale,
        store: &SettingsStore,
    ) -> Arc<[&'static Manifest]> {
        if self.query != query {
            self.query = query.to_owned();
            let terms = words(query);
            if terms.is_empty() {
                self.results = Arc::default();
                return Arc::clone(&self.results);
            }
            if self.fields.is_empty() {
                self.fields = CATALOG
                    .addons
                    .iter()
                    .map(|addon| (addon, search_fields(addon, locale)))
                    .collect();
            }
            let mut matches: Vec<_> = self
                .fields
                .iter()
                .filter(|(addon, _)| store.supported(addon))
                .filter_map(|(addon, fields)| rank(fields, &terms).map(|score| (*addon, score)))
                .collect();
            matches.sort_by(|a, b| b.1.total_cmp(&a.1));
            self.results = matches
                .into_iter()
                .take(20)
                .map(|(addon, _)| addon)
                .collect();
        }
        Arc::clone(&self.results)
    }
}

fn search_fields(addon: &Manifest, locale: &Locale) -> SearchFields {
    let mut fields = Vec::new();
    let mut add = |weight, text: &str| fields.push((weight, words(text)));
    add(1.0, &addon.id);
    add(1.0, &addon.name);
    add(1.0, locale.addon(&addon.id, "name", &addon.name));
    add(0.5, &addon.description);
    add(
        0.5,
        locale.addon(&addon.id, "description", &addon.description),
    );
    for setting in &addon.settings {
        add(0.25, &setting.name);
        add(
            0.25,
            locale.addon(
                &addon.id,
                &format!("settings-name-{}", setting.id),
                &setting.name,
            ),
        );
    }
    for preset in &addon.presets {
        add(0.1, &preset.name);
        add(0.1, &preset.description);
        add(
            0.1,
            locale.addon(
                &addon.id,
                &format!("preset-name-{}", preset.id),
                &preset.name,
            ),
        );
        add(
            0.1,
            locale.addon(
                &addon.id,
                &format!("preset-description-{}", preset.id),
                &preset.description,
            ),
        );
    }
    for info in &addon.info {
        add(0.25, &info.text);
        add(
            0.25,
            locale.addon(&addon.id, &format!("info-{}", info.id), &info.text),
        );
    }
    fields
}

fn rank(fields: &SearchFields, terms: &[String]) -> Option<f32> {
    let mut score = 0.0;
    for term in terms {
        let mut max: f32 = 0.0;
        for (weight, words) in fields {
            for word in words {
                if let Some(index) = word.find(term) {
                    max = max.max(weight * if index == 0 { 1.5 } else { 1.0 });
                }
            }
        }
        if max == 0.0 {
            return None;
        }
        score += max;
    }
    (score > 0.0).then_some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchecked_addon_checkbox_uses_the_input_background() {
        use rw_theme::Accent;

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(20.0, 20.0));
        // settings.css:423-429 and scratch-gui lib/themes/gui/{light.js:64,dark.js:24}.
        for (mode, fill) in [(Mode::Light, 0xffffff), (Mode::Dark, 0x1e1e1e)] {
            let theme = Theme::new(mode, Accent::Red, Default::default());
            let ctx = egui::Context::default();
            let mut checked = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    fancy_checkbox(
                        ui,
                        rect,
                        Id::new("addon-checkbox"),
                        &mut checked,
                        &Colors::new(&theme),
                    );
                },
            );
            output.textures_delta.clear();
            let actual = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Rect(shape)
                    if shape.rect == rect && shape.fill != Color32::TRANSPARENT =>
                {
                    Some(shape.fill)
                }
                _ => None,
            });
            assert_eq!(actual, Some(rgb(fill)), "{mode:?}");
        }
    }

    #[test]
    fn hsv_round_trips_the_reference_colours() {
        // The colour chooser writes back through `Color32::from_rgb`, so every channel must
        // survive rgb -> hsv -> rgb exactly (the report's `#0000ff` at the marker's hue).
        for (r, g, b) in [
            (0u8, 0u8, 255u8),
            (255, 0, 0),
            (18, 90, 210),
            (154, 212, 207),
            (0, 0, 0),
            (255, 255, 255),
            (128, 128, 128),
        ] {
            let hsv = rgb_to_hsv(Color32::from_rgb(r, g, b));
            assert_eq!(hsv_to_rgb(hsv.h, hsv.s, hsv.v), (r, g, b));
        }
    }

    #[test]
    fn hsv_marker_sits_inside_the_gradient_band() {
        // `kHueAndSaturationGradientEnd = 0.75`: full value is the top edge, black the bottom.
        assert_eq!(marker_y(1.0, 0.75), 0.0);
        assert_eq!(marker_y(0.0, 0.75), 1.0);
        assert_eq!(marker_y(0.5, 0.75), 0.875);
    }

    #[test]
    fn settings_draw_at_the_reference_viewport_and_mobile_width() {
        let mut addons = crate::Addons::default();
        let theme = Theme::default();
        for width in [1280.0, 320.0] {
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 720.0))),
                    ..Default::default()
                },
                |ui| addons.show_settings(ui, &theme, "en"),
            );
            output.textures_delta.clear();
            assert!(output.shapes.len() > 20);
        }
    }

    #[test]
    fn settled_settings_without_input_schedule_no_repaint() {
        let mut addons = crate::Addons::default();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        for frame in 0..24 {
            if frame == 2 {
                // Release the initial search-box autofocus so caret blink does not wake the frame.
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f64::from(frame) / 60.0),
                    ..Default::default()
                },
                |ui| addons.show_settings(ui, &theme, "en"),
            );
            // Allow egui's 200ms (`style.animation_time = 0.2`, 12 frames at 60 Hz) built-in
            // ScrollArea `show_bars_factor` transition (started on frame 1) to finish.
            if frame >= 15 {
                assert_eq!(
                    output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
                    std::time::Duration::MAX,
                    "frame {frame} repaint causes: {:?}",
                    ctx.repaint_causes(),
                );
            }
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn box_shadow_bands_match_the_reference_falloff() {
        // settings.css:203-212 `box-shadow: 0 2px 5px $shadow` with
        // `$shadow = hsla(0, 0%, 0%, 0.15)` (lib/themes/gui/light.js:68). The rows directly below a
        // card's border box read 227/233/239/245/249/252/254 in the reference capture
        // (`canonical/addon-settings/reference.png`, y=152..158 at x=400), i.e.
        // `255 - 0.15 * Phi(-d / 2.5)` for each 1px band's centre `d` px outside the shadow edge.
        let shadow = Shadow {
            offset: [0, 2],
            blur: 5,
            spread: 0,
            color: Color32::from_black_alpha(38),
        };
        let card = Rect::from_min_size(pos2(20.0, 100.0), vec2(1240.0, 52.0));
        let egui::Shape::Vec(bands) = box_shadow_shapes(card, 5.0, &shadow) else {
            panic!("a box shadow must paint as a band list");
        };
        let alphas: Vec<u8> = bands
            .iter()
            .map(|shape| match shape {
                egui::Shape::Rect(rect) => rect.stroke.color.a(),
                other => panic!("expected rect bands, got {other:?}"),
            })
            .collect();
        // Bands are emitted outermost first (j = 5 down to -3) so each nearer ring composites over
        // the farther one's feather; the innermost three only cover the strip between the border box
        // and the shadow box, which the card's own background hides.
        assert_eq!(alphas, vec![1, 3, 6, 10, 16, 22, 28, 32, 35]);
        // The first seven rings are the ones outside the border box (rows 152..158), nearest last.
        assert_eq!(
            alphas[..7]
                .iter()
                .rev()
                .map(|a| 255 - i32::from(*a))
                .collect::<Vec<_>>(),
            vec![227, 233, 239, 245, 249, 252, 254]
        );
    }

    #[test]
    fn import_button_triggers_on_first_click_while_search_is_focused() {
        let mut store = SettingsStore::default();
        let dirty = BTreeSet::new();
        let platform = Platform::new();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let mut page = SettingsPage::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));

        let run_frame = |ctx: &egui::Context,
                         page: &mut SettingsPage,
                         store: &mut SettingsStore,
                         events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    page.show(
                        ui,
                        PageState {
                            store,
                            dirty: &dirty,
                            reload_required: false,
                            closable: false,
                            platform: &platform,
                        },
                        &theme,
                        "en",
                    );
                },
            );
            output.textures_delta.clear();
        };

        // Frame 1: initial layout
        run_frame(&ctx, &mut page, &mut store, vec![]);

        // Focus search bar at (100, 27) and type a query with no results
        let search_pos = pos2(100.0, 27.0);
        run_frame(
            &ctx,
            &mut page,
            &mut store,
            vec![
                egui::Event::PointerMoved(search_pos),
                egui::Event::PointerButton {
                    pos: search_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            &ctx,
            &mut page,
            &mut store,
            vec![egui::Event::PointerButton {
                pos: search_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_frame(
            &ctx,
            &mut page,
            &mut store,
            vec![egui::Event::Text("zzzznoresult".to_owned())],
        );
        run_frame(&ctx, &mut page, &mut store, vec![]);
        assert_eq!(page.search, "zzzznoresult");
        assert!(
            ctx.text_edit_focused(),
            "search should be focused before clicking Import"
        );

        // Inspect actual button rects (ui_secondary fill, height >= 30) in the footer row
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                page.show(
                    ui,
                    PageState {
                        store: &mut store,
                        dirty: &dirty,
                        reload_required: false,
                        closable: false,
                        platform: &platform,
                    },
                    &theme,
                    "en",
                );
            },
        );
        out.textures_delta.clear();
        let footer_rects: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == theme.ui_secondary
                        && r.rect.top() > 54.0
                        && r.rect.height() >= 30.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            footer_rects.len(),
            3,
            "expected 3 footer buttons, got {footer_rects:?}"
        );
        let import_pos = footer_rects[2].center();
        run_frame(
            &ctx,
            &mut page,
            &mut store,
            vec![
                egui::Event::PointerMoved(import_pos),
                egui::Event::PointerButton {
                    pos: import_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            !ctx.text_edit_focused(),
            "search must surrender focus immediately on pointerdown outside search"
        );
        run_frame(
            &ctx,
            &mut page,
            &mut store,
            vec![egui::Event::PointerButton {
                pos: import_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            matches!(page.dialog, Some(Dialog::Import)),
            "Import button at {import_pos:?} (rects={footer_rects:?}) should trigger on the very first click while search was focused"
        );
    }

    #[test]
    fn reset_all_requires_confirmation_and_restores_defaults() {
        let id = "tw-remove-backpack";
        for answer in [Some(false), Some(true), None] {
            let mut store = SettingsStore::default();
            store.set_enabled(id, Some(true)).unwrap();
            let mut platform = Platform::new();
            platform.set_confirm_answer(answer);
            let mut page = SettingsPage {
                search: id.to_owned(),
                ..Default::default()
            };

            page.confirm_reset_all(&mut store, &platform);

            let accepted = answer == Some(true);
            assert_eq!(store.enabled(id), !accepted);
            assert_eq!(page.search.is_empty(), accepted);
            assert_eq!(
                matches!(page.dialog, Some(Dialog::ResetAll)),
                answer.is_none()
            );
        }
    }

    #[test]
    fn danger_addon_toggle_requires_the_browser_confirm() {
        // `addons/settings/settings.jsx:566-574` only calls `SettingsStore.setAddonEnabled` when
        // `!value || !manifest.tags.includes('danger') || confirm(enableDangerous)`.
        let theme = Theme::default();
        let dirty = BTreeSet::new();
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));

        for (answer, expected) in [(Some(false), false), (Some(true), true), (None, false)] {
            let mut store = SettingsStore::default();
            assert!(!store.enabled("tw-remove-backpack"));
            let mut platform = Platform::new();
            platform.set_confirm_answer(answer);
            // `SettingsPage` reads the query from the platform every frame, so the list holds
            // only the danger addon's card.
            platform.set_search("tw-remove-backpack".to_owned());
            let mut page = SettingsPage::default();
            let run =
                |page: &mut SettingsPage, store: &mut SettingsStore, events: Vec<egui::Event>| {
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            page.show(
                                ui,
                                PageState {
                                    store,
                                    dirty: &dirty,
                                    reload_required: false,
                                    closable: false,
                                    platform: &platform,
                                },
                                &theme,
                                "en",
                            );
                        },
                    );
                    out.textures_delta.clear();
                    out
                };

            // The search field already holds the id, so the card is the only result and its
            // label sits at the reference switch position (`settings.css:280-291`).
            let out = run(&mut page, &mut store, Vec::new());
            let toggle = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    // The 12px switch knob (`settings.css:280-291`) is the only white circle in
                    // the card's left gutter.
                    egui::Shape::Circle(circle)
                        if circle.fill == Color32::WHITE
                            && (circle.radius - 6.0).abs() < 0.5
                            && circle.center.x < 200.0 =>
                    {
                        Some(circle.center)
                    }
                    _ => None,
                })
                .next()
                .expect("expected the 12px switch knob");

            for pressed in [true, false] {
                run(
                    &mut page,
                    &mut store,
                    vec![
                        egui::Event::PointerMoved(toggle),
                        egui::Event::PointerButton {
                            pos: toggle,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(
                store.enabled("tw-remove-backpack"),
                expected,
                "danger confirm answer {answer:?} must leave the addon {}",
                if expected { "enabled" } else { "disabled" }
            );
            // Without a browser dialog the native path holds the decision in its own modal.
            assert_eq!(
                matches!(page.dialog, Some(Dialog::Danger(_))),
                answer.is_none(),
                "native fallback must show the in-page dialog"
            );
        }
    }

    #[test]
    fn color_picker_commits_valid_hex_and_reverts_invalid_input() {
        let mut store = SettingsStore::default();
        store.set_enabled("editor-theme3", Some(true)).unwrap();
        let dirty = BTreeSet::new();
        let platform = Platform::new();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let mut page = SettingsPage {
            search: "editor-theme3".to_owned(),
            first_frame: true,
            ..Default::default()
        };
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));

        // Frame 1: draw editor-theme3 card so its color swatches exist
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                page.show(
                    ui,
                    PageState {
                        store: &mut store,
                        dirty: &dirty,
                        reload_required: false,
                        closable: false,
                        platform: &platform,
                    },
                    &theme,
                    "en",
                );
            },
        );
        out.textures_delta.clear();

        // Find the first color swatch rect (100x30) rendered on the card
        let motion_color = store
            .color_setting("editor-theme3", "motion-color")
            .unwrap();
        let swatch_rect = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == motion_color
                        && (r.rect.width() - 100.0).abs() < 1.0
                        && (r.rect.height() - 30.0).abs() < 1.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("expected 100x30 motion-color swatch");

        // Click swatch to open color popup
        for pressed in [true, false] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(swatch_rect.center()),
                        egui::Event::PointerButton {
                            pos: swatch_rect.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    page.show(
                        ui,
                        PageState {
                            store: &mut store,
                            dirty: &dirty,
                            reload_required: false,
                            closable: false,
                            platform: &platform,
                        },
                        &theme,
                        "en",
                    );
                },
            );
            out.textures_delta.clear();
        }
        assert!(
            page.open_color_popup.is_some(),
            "color popup should open on swatch click"
        );

        // Render one frame with popup open so hex_id draft is initialized
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                page.show(
                    ui,
                    PageState {
                        store: &mut store,
                        dirty: &dirty,
                        reload_required: false,
                        closable: false,
                        platform: &platform,
                    },
                    &theme,
                    "en",
                );
            },
        );
        out.textures_delta.clear();
        let hex_id = *page.drafts.keys().next().expect("hex draft should exist");

        // Commit valid "#12ab34"
        page.drafts.insert(hex_id, "#12ab34".to_owned());
        ctx.memory_mut(|m| m.request_focus(hex_id));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                page.show(
                    ui,
                    PageState {
                        store: &mut store,
                        dirty: &dirty,
                        reload_required: false,
                        closable: false,
                        platform: &platform,
                    },
                    &theme,
                    "en",
                );
            },
        );
        out.textures_delta.clear();
        assert_eq!(
            store.string_setting("editor-theme3", "motion-color"),
            "#12ab34",
            "valid hex should commit to motion-color"
        );

        // Enter invalid "zzzzzz" and commit -> must keep "#12ab34" and revert draft
        page.drafts.insert(hex_id, "zzzzzz".to_owned());
        ctx.memory_mut(|m| m.request_focus(hex_id));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                page.show(
                    ui,
                    PageState {
                        store: &mut store,
                        dirty: &dirty,
                        reload_required: false,
                        closable: false,
                        platform: &platform,
                    },
                    &theme,
                    "en",
                );
            },
        );
        out.textures_delta.clear();
        assert_eq!(
            store.string_setting("editor-theme3", "motion-color"),
            "#12ab34",
            "invalid hex must not corrupt saved color"
        );
        assert_eq!(
            page.drafts.get(&hex_id).map(String::as_str),
            Some("#12ab34"),
            "invalid hex draft should revert to last valid color"
        );
    }
}
