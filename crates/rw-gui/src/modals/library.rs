//! `components/library/` + `components/library-item/` + `components/tag-button/` の再現。
//!
//! グリッド・検索・タグ・お気に入り・ホバーでのコスチューム切り替え・サウンドの再生ボタン
//! までを 1 つのフルスクリーンモーダルとして描く。

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use crate::target_pane::thumbnails;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, emath::GuiRounding,
    pos2, vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, LibraryKind, LibraryUiState, ModalKind, VariableScope};
use rw_theme::{
    TextInput, Theme,
    text::{self, Overflow, TextStyle},
};

use super::data::{self, Credit, Item};
use super::extension_gallery::{self, GalleryStatus};
use super::frame::{self, Palette, SPACE};

// scratch-gui components/library-item/library-item.css:9,11-12 (.library-item 160px x 160px)
const ITEM_SIZE: f32 = 160.0;
// scratch-gui components/library-item/library-item.css:107-108 (.featured-item flex-basis/max-width: 300px)
const FEATURED_WIDTH: f32 = 300.0;
// scratch-gui components/library/library.css:27 (.filter-bar height: calc($library-filter-bar-height + 2rem) = 40 + 32 = 72px)
const FILTER_BAR_HEIGHT: f32 = 72.0;
// scratch-gui css/units.css:14 ($library-filter-bar-height: 2.5rem = 40px)
const FILTER_HEIGHT: f32 = 40.0;
// scratch-gui components/tag-button/tag-button.css:9 (height: $library-filter-bar-height = 40px)
const TAG_HEIGHT: f32 = 40.0;
// scratch-gui components/tag-button/tag-button.css:5 (padding: .625rem 1rem -> 16px horizontal)
const TAG_PAD_X: f32 = 16.0;
// scratch-gui components/library/library.css:30 (.filter-bar font-size: .875rem = 14px)
const TAG_FONT_SIZE: f32 = 14.0;
// scratch-gui components/library/library.css:34 (.filter-bar-item margin-right: .75rem = 12px)
const TAG_GAP_X: f32 = 12.0;
// scratch-gui css/colors.css:42 ($sound-primary: hsla(300, 53%, 60%, 1) = #CF63CF)
const SOUND_PRIMARY: Color32 = Color32::from_rgb(0xCF, 0x63, 0xCF);
// scratch-gui components/library-item/library-item.css:18-20 (border-width: 2px)
const ITEM_BORDER_WIDTH: f32 = 2.0;
// scratch-gui components/play-button/play-button.css:11-12 (width/height: 2.5rem = 40px)
const PLAY_BUTTON_SIZE: f32 = 40.0;
// scratch-gui components/play-button/play-button.css:24,36-37 (top / right: .5rem = 8px)
const PLAY_BUTTON_INSET: f32 = 8.0;
// scratch-gui components/play-button/play-button.css:32-34 (`.play-icon { width: 50% }` = 20px).
// The icon keeps its own aspect ratio (`icon--play.svg:2` is 49x52 -> 20 x 21.224px,
// `icon--stop.svg:2` is 52x52 -> 20 x 20px).
const PLAY_ICON_WIDTH: f32 = PLAY_BUTTON_SIZE * 0.5;
// scratch-gui components/library-item/library-item.css:232-234 (`top: .5rem; left: .5rem`)
const FAVORITE_INSET: f32 = 8.0;
// scratch-gui components/library-item/library-item.css:235-238 (`.favorite-icon` 32x32)
const FAVORITE_SIZE: f32 = 32.0;

thread_local! {
    /// Library card art and icons whose decoded textures stay cached across library opens.
    ///
    /// Closing the library used to `forget_image` every one of them, so reopening the same tab
    /// re-fetched and re-decoded the whole screenful (and every row scrolled past) from scratch.
    /// Upstream keeps the browser's decoded `<img>` objects alive for the page, so a reopen is
    /// instant. The entries are retained in an MRU list capped at [`LIBRARY_URI_BUDGET`]; the
    /// oldest tile is forgotten when the cap is exceeded, which bounds GPU memory while keeping a
    /// reopened tab and its scroll-back warm. The thumbnail loader's own LRU still bounds the
    /// textures themselves.
    static LOADED_LIBRARY_URIS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// How many library image URIs stay decoded across library opens/closes.
///
/// One screenful of the 160px grid is 28 cards plus featured art; the biggest gallery
/// (extensions, ~120 cards) is four screens. Four screens' worth means a reopened tab and its
/// scroll-back never re-fetch, without keeping the whole multi-thousand-card catalogue resident.
const LIBRARY_URI_BUDGET: usize = 4 * 7 * 4 * 2;

fn track_library_uri(ctx: &egui::Context, uri: &str) {
    LOADED_LIBRARY_URIS.with(|set| {
        let mut set = set.borrow_mut();
        if let Some(index) = set.iter().position(|tracked| tracked == uri) {
            // Move to the most-recently-used end so an actively painted tile stays warm.
            if index + 1 != set.len() {
                let uri = set.remove(index);
                set.push(uri);
            }
            return;
        }
        while set.len() >= LIBRARY_URI_BUDGET {
            let oldest = set.remove(0);
            ctx.forget_image(&oldest);
        }
        set.push(uri.to_owned());
    });
}

fn scratch_cdn_url(md5: &str) -> String {
    let ext = md5.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("png");
    format!("https://cdn.assets.scratch.mit.edu/internalapi/asset/{md5}/get/?x=.{ext}")
}

/// 75% opacity `$text-primary` (adapts cleanly to Light and Dark Mode).
fn muted_text_color(pal: &Palette) -> Color32 {
    Color32::from_rgba_unmultiplied(
        pal.text_primary.r(),
        pal.text_primary.g(),
        pal.text_primary.b(),
        191,
    )
}

#[derive(Clone, Debug)]
enum Action {
    Select(usize),
    Favorite(usize),
    Play(usize),
    Stop,
    OpenUrl(String),
}

struct Cell {
    kind: CellKind,
    outer: Rect,
    row_bottom: f32,
}

enum CellKind {
    Item {
        data_index: usize,
        favorite_copy: bool,
    },
    Separator,
}

/// ライブラリモーダルを 1 フレーム描く。
pub fn show(
    ctx: &egui::Context,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    kind: LibraryKind,
) {
    let _perf = crate::scroll_span(match kind {
        LibraryKind::Sprite => "library:sprite",
        LibraryKind::Costume => "library:costume",
        LibraryKind::Backdrop => "library:backdrop",
        LibraryKind::Sound => "library:sound",
        LibraryKind::Extension => "library:extension",
    });
    // 初回フレームで localStorage からお気に入りを読み込む（pixeltest 時は空のまま）。
    if state.modals.library.frames_waited == 0
        && !crate::is_pixel_state(ctx, "library-sprite")
        && !crate::is_pixel_state(ctx, "library-costume")
        && !crate::is_pixel_state(ctx, "library-backdrop")
        && !crate::is_pixel_state(ctx, "library-sound")
        && !crate::is_pixel_state(ctx, "library-extension")
        && let Some(stored) = extension_gallery::load_favorites(kind)
    {
        state.modals.library.favorites = stored.clone();
        state.modals.library.initial_favorites = stored.clone();
        state.modals.library_favorites_by_kind.insert(kind, stored);
    }

    // 拡張機能ライブラリはギャラリーメタデータをフェッチしつつ組み立てる。
    let data_perf = crate::scroll_span("library-data");
    let mut items_version = 0;
    let extension_items;
    let items: &[Item] = match kind {
        LibraryKind::Sprite => data::sprites(),
        LibraryKind::Costume => data::costumes(),
        LibraryKind::Backdrop => data::backdrops(),
        LibraryKind::Sound => data::sounds(),
        LibraryKind::Extension => {
            let pixels = crate::is_pixel_state(ctx, "library-extension");
            let status = (!pixels).then(|| extension_gallery::poll_gallery(ctx));
            items_version = match status {
                None => 1,
                Some(GalleryStatus::Waiting) => 0,
                Some(GalleryStatus::TimedOutLoading) => 2,
                Some(GalleryStatus::Loaded(_)) => 3,
                Some(GalleryStatus::Error) => 4,
            };
            if items_version == 3 {
                let _ready = crate::scroll_span("library-gallery-ready");
            }
            extension_items = extension_cards(ctx, status, items_version);
            &extension_items
        }
    };
    let gallery_waiting = kind == LibraryKind::Extension && items_version == 0;

    drop(data_perf);

    // 互換性の確認ダイアログの結果を先に処理する。
    if let Some(outcome) = state.modals.take_confirm_result() {
        if outcome.confirmed {
            if let Some(index) = state.modals.pending_library_select.take()
                && let Some(item) = items.get(index)
            {
                let item = item.clone();
                // Confirm はダイアログ側で閉じている。select がライブラリを閉じる。
                select(ctx, state, rt, theme, kind, &item);
                return;
            }
        } else {
            state.modals.pending_library_select = None;
        }
    }

    let title = title_for(kind);
    let tags = tags_for(kind);
    let spec = frame::ModalSpec::new(title).fullscreen();
    let pal = frame::palette(theme);

    let is_top = state.modals.top() == Some(ModalKind::Library(kind));
    let escape_pressed = is_top
        && !ctx.any_popup_open()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

    let mut action: Option<Action> = None;

    let frame = {
        let lib = &mut state.modals.library;
        lib.frames_waited = lib.frames_waited.saturating_add(1);
        if lib.frames_waited >= 1 {
            lib.can_display = true;
        }

        frame::modal(ctx, theme, "library-modal", &spec, |ui, body| {
            let (filter_changed, bar_height) = {
                let _perf = crate::scroll_span("library-filter-bar");
                filter_bar(ui, body, tags, lib, &pal, &mut action)
            };
            if lib.can_display && !gallery_waiting {
                grid(
                    ui,
                    body,
                    bar_height,
                    items,
                    items_version,
                    kind,
                    lib,
                    &pal,
                    filter_changed,
                    &mut action,
                );
            } else {
                let grid_rect =
                    Rect::from_min_max(pos2(body.left(), body.top() + bar_height), body.max);
                super::paint_spinner(
                    ui.painter(),
                    grid_rect.center(),
                    // scratch-gui components/library/library.jsx:354-359 and
                    // components/spinner/spinner.css:10,43-50,86-90 (40px plus two 3px borders).
                    46.0,
                    pal.looks_transparent,
                    pal.looks_secondary,
                );
            }
        })
    };

    if frame.close || escape_pressed {
        if state.modals.library.playing.is_some()
            || (kind == LibraryKind::Sound && state.modals.library.last_hovered_sound.is_some())
        {
            rt.send(Command::Raw {
                method: "stopSoundPreview".into(),
                args_json: "[]".into(),
            });
        }
        if kind == LibraryKind::Extension {
            extension_gallery::on_extension_library_closed();
        }
        // Decoded card art stays cached so reopening the tab is instant; [`LOADED_LIBRARY_URIS`]
        // caps it. Upstream keeps the browser's `<img>` objects for the page as well.
        state.modals.close();
        return;
    }

    match action {
        Some(Action::Select(index)) => {
            if let Some(item) = items.get(index) {
                let item = item.clone();
                if item.incompatible_with_scratch
                    && !is_favorite(&state.modals.library, &item)
                    && !ctx.input(|i| i.modifiers.shift)
                {
                    state.modals.pending_library_select = Some(index);
                    state.modals.request_confirm(rw_core::ConfirmRequest {
                        id: 0,
                        title: rw_i18n::t("tw.confirmIncompatibleExtension.title", "Are you sure?"),
                        message: rw_i18n::t(
                            "tw.confirmIncompatibleExtension",
                            "This extension is incompatible with Scratch. Projects made with it cannot be uploaded to the Scratch website. Are you sure you want to enable it?",
                        ),
                        confirm_label: rw_i18n::t("gui.prompt.ok", "OK"),
                        danger: true,
                    });
                } else {
                    select(ctx, state, rt, theme, kind, &item);
                }
            }
        }
        Some(Action::Favorite(index)) => {
            if let Some(item) = items.get(index) {
                toggle_favorite(&mut state.modals.library, item);
                state
                    .modals
                    .library_favorites_by_kind
                    .insert(kind, state.modals.library.favorites.clone());
                extension_gallery::save_favorites(kind, &state.modals.library.favorites);
            }
        }
        Some(Action::Play(index)) => {
            if let Some(sound) = items.get(index).and_then(|item| item.sound.as_ref()) {
                rt.send(Command::Raw {
                    method: "playSoundPreview".into(),
                    args_json: serde_json::json!([sound.md5ext]).to_string(),
                });
                state.modals.library.playing = Some(index);
            }
        }
        Some(Action::Stop) => {
            rt.send(Command::Raw {
                method: "stopSoundPreview".into(),
                args_json: "[]".into(),
            });
            state.modals.library.playing = None;
        }
        Some(Action::OpenUrl(url)) => {
            open_url(rt, &url);
        }
        None => {}
    }
}

struct ExtensionCards {
    locale_revision: usize,
    version: u8,
    items: Arc<[Item]>,
}

fn extension_cards(ctx: &egui::Context, status: Option<GalleryStatus>, version: u8) -> Arc<[Item]> {
    let id = egui::Id::new("library-extension-cards");
    let locale_revision = rw_i18n::revision();
    if let Some(cached) = ctx.data(|data| data.get_temp::<Arc<ExtensionCards>>(id))
        && cached.locale_revision == locale_revision
        && cached.version == version
    {
        return cached.items.clone();
    }
    let items = match status {
        None => data::extensions(),
        Some(GalleryStatus::Waiting) => Vec::new(),
        Some(status) => {
            let mut items = data::builtin_extensions();
            items.push(Item::separator_item());
            match status {
                GalleryStatus::TimedOutLoading => items.push(data::gallery_loading_item()),
                GalleryStatus::Loaded(gallery) => {
                    items.push(data::gallery_more_item());
                    let locale = rw_i18n::locale_code();
                    items.extend(gallery.iter().map(|extension| extension.to_item(locale)));
                }
                GalleryStatus::Error => items.push(data::gallery_error_item()),
                GalleryStatus::Waiting => {}
            }
            items
        }
    };
    let items: Arc<[Item]> = items.into();
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            Arc::new(ExtensionCards {
                locale_revision,
                version,
                items: items.clone(),
            }),
        )
    });
    items
}

/// `components/filter/filter.css:18-24` (`height/width: 1rem` = 16px) の箱に
/// `components/filter/icon--filter.svg` をそのまま描く。
///
/// 手描きで近似すると svg の輪郭（外径 5.4・内径 3.3 のリングと `2.1` 幅の持ち手）から
/// 0.5px 以上ずれるので、`lib/tw-recolor` と同じく `#855CD6` をアクセント色へ置換した実 svg を使う。
fn draw_filter_icon(ui: &Ui, rect: Rect, color: Color32, rtl: bool) {
    let source = crate::target_pane::widgets::recolored_svg_from(
        include_bytes!("../../../../assets/gui/components/filter/icon--filter.svg"),
        "icon--filter",
        "#855CD6",
        color,
    );
    if rtl {
        crate::stage_header::icons::paint_image_flipped(ui, egui::Image::new(source), rect, color);
    } else {
        egui::Image::new(source).paint_at(ui, rect);
    }
}

fn title_for(kind: LibraryKind) -> String {
    match kind {
        LibraryKind::Sprite => rw_i18n::t("gui.spriteLibrary.chooseASprite", "Choose a Sprite"),
        LibraryKind::Costume => rw_i18n::t("gui.costumeLibrary.chooseACostume", "Choose a Costume"),
        LibraryKind::Backdrop => {
            rw_i18n::t("gui.costumeLibrary.chooseABackdrop", "Choose a Backdrop")
        }
        LibraryKind::Sound => rw_i18n::t("gui.soundLibrary.chooseASound", "Choose a Sound"),
        LibraryKind::Extension => rw_i18n::t(
            "gui.extensionLibrary.chooseAnExtension",
            "Choose an Extension",
        ),
    }
}

fn tags_for(kind: LibraryKind) -> &'static [data::Tag] {
    match kind {
        LibraryKind::Sprite | LibraryKind::Costume => data::SPRITE_TAGS,
        LibraryKind::Backdrop => data::BACKDROP_TAGS,
        LibraryKind::Sound => data::SOUND_TAGS,
        LibraryKind::Extension => data::EXTENSION_TAGS,
    }
}

fn favorite_key(item: &Item) -> &str {
    item.extension_id.as_deref().unwrap_or(&item.name)
}

fn is_favorite(lib: &LibraryUiState, item: &Item) -> bool {
    lib.favorites.iter().any(|f| f == favorite_key(item))
}

fn is_initial_favorite(lib: &LibraryUiState, item: &Item) -> bool {
    lib.initial_favorites
        .iter()
        .any(|f| f == favorite_key(item))
}

fn toggle_favorite(lib: &mut LibraryUiState, item: &Item) {
    let key = favorite_key(item).to_string();
    if let Some(pos) = lib.favorites.iter().position(|f| *f == key) {
        lib.favorites.remove(pos);
    } else {
        lib.favorites.push(key);
    }
}

fn open_url(rt: &mut dyn Runtime, url: &str) {
    rt.send(Command::Raw {
        method: "openURL".into(),
        args_json: serde_json::to_string(&[url]).unwrap_or_default(),
    });
}

/// フィルタ後のセル一覧。`None` は区切り線。
fn cells(items: &[Item], lib: &LibraryUiState) -> Vec<Option<(usize, bool)>> {
    let mut result = Vec::new();
    let favorites_only_section = lib.selected_tag == "all" && lib.filter_query.is_empty();

    if favorites_only_section {
        let favorites: Vec<(usize, bool)> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.separator && is_initial_favorite(lib, item))
            .map(|(index, _)| (index, true))
            .collect();
        if !favorites.is_empty() {
            result.extend(favorites.into_iter().map(Some));
            result.push(None);
        }
        result.extend(items.iter().enumerate().map(|(index, item)| {
            if item.separator {
                None
            } else {
                Some((index, false))
            }
        }));
        return result;
    }

    let mut favorites = Vec::new();
    let mut others = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.separator || !item.has_tag(&lib.selected_tag) || !item.matches(&lib.filter_query) {
            continue;
        }
        if is_initial_favorite(lib, item) {
            favorites.push(Some((index, true)));
        } else {
            others.push(Some((index, false)));
        }
    }
    result.extend(favorites);
    result.extend(others);
    result
}

// ---------------------------------------------------------------------------
// フィルターバー
// ---------------------------------------------------------------------------

/// Wrap tag pills across rows within `available_width` (matching `.tag-wrapper` `flex-wrap: wrap`).
/// Returns `(row_index, x_offset)` for every tag plus total row count (>= 1).
fn layout_tag_rows(widths: &[f32], available_width: f32) -> (Vec<(usize, f32)>, usize) {
    let mut positions = Vec::with_capacity(widths.len());
    let mut row = 0usize;
    let mut row_x = 0.0f32;
    for &w in widths {
        if row_x > 0.0 && row_x + w > available_width + 0.01 {
            row += 1;
            row_x = 0.0;
        }
        positions.push((row, row_x));
        row_x += w + TAG_GAP_X;
    }
    let rows = if widths.is_empty() { 1 } else { row + 1 };
    (positions, rows)
}

fn filter_bar(
    ui: &mut Ui,
    body: Rect,
    tags: &'static [data::Tag],
    lib: &mut LibraryUiState,
    pal: &Palette,
    action: &mut Option<Action>,
) -> (bool, f32) {
    let mut filter_changed = false;
    let rtl = rw_i18n::is_rtl();

    // 検索フィールド (`library.css:41-48`: width 11.5rem = 184px -> 18.75rem = 300px, `transition: .2s`)
    let focused = ui.memory(|m| m.has_focus(egui::Id::unique("library-search")));
    let expanded = focused || !lib.filter_query.is_empty();
    // `.filter-input { width: 11.5rem; transition: .2s }` (default `ease` timing function) and
    // `.filter-input:focus, .filter-input:not([value=""]) { width: 18.75rem }`
    // (scratch-gui components/library/library.css:41-48). This transition exists in the reference,
    // so its 0.2 s and CSS `ease` are kept; only the two CSS widths are interpolated.
    let progress = rw_theme::css_ease(ui.ctx().animate_value_with_time(
        egui::Id::unique("library-search-width"),
        if expanded { 1.0 } else { 0.0 },
        0.2,
    ));
    const FILTER_INPUT_WIDTH: f32 = 11.5 * rw_theme::REM;
    const FILTER_INPUT_FOCUS_WIDTH: f32 = 18.75 * rw_theme::REM;
    let width = egui::lerp(FILTER_INPUT_WIDTH..=FILTER_INPUT_FOCUS_WIDTH, progress)
        .min((body.width() - 32.0).max(80.0));

    // タグボタン（`library.css` `.filter-bar { font-size: .875rem; }` = 14px、`tag-button.css` `color: white`）
    //
    // `components/library/library.jsx:264-299` lays the bar out as a flex row of
    // `.filter-bar-item` children with `margin-right: .75rem` (12px, `library.css:33-35`):
    // the filter pill, then `<Divider>` (a 1px dashed `border-right`, `divider.css:3`), then the
    // `.tag-wrapper`. So the divider box starts 12px after the pill and the tags 12px after the
    // divider's single-pixel box.
    // scratch-gui components/divider/divider.css:3 (border-right: 1px dashed)
    const DIVIDER_WIDTH: f32 = 1.0;
    let divider_x = if rtl {
        body.right() - 16.0 - width - TAG_GAP_X - DIVIDER_WIDTH
    } else {
        body.left() + 16.0 + width + TAG_GAP_X
    };
    let tag_start_x = if rtl {
        divider_x - TAG_GAP_X
    } else {
        divider_x + DIVIDER_WIDTH + TAG_GAP_X
    };
    let tag_area_width = if rtl {
        (tag_start_x - (body.left() + 16.0)).max(0.0)
    } else {
        ((body.right() - 16.0) - tag_start_x).max(0.0)
    };

    // `components/tag-button/tag-button.jsx:18-24` renders a `Button`
    // (`components/button/button.css:6` `font-weight: bold`) whose label comes from
    // `library.css:30` (`font-size: .875rem` = 14px). The bold weight is what makes the
    // reference's pills 1-4px wider than a regular run of the same text.
    let font = TextStyle::gui(TAG_FONT_SIZE).bold();
    let measured_tags: Vec<(&'static data::Tag, Arc<text::TextLayout>, f32)> =
        std::iter::once(&data::ALL_TAG)
            .chain(tags.iter())
            .map(|tag| {
                let label = if tag.tag == "tw" {
                    rw_i18n::t(tag.id, "RustWarp")
                } else {
                    rw_i18n::t(tag.id, tag.default)
                };
                let natural = text::cached_gui_layout(ui.ctx(), &label, font, Overflow::Visible);
                // The nowrap flex child (button.css:6-9,27-29) sizes to its DOM text
                // advance, plus the two 16px insets from tag-button.css:5.
                let label_width = text::dom_width(&label, font).unwrap_or(natural.size.x);
                let natural_w = label_width + TAG_PAD_X * 2.0;
                if tag_area_width >= 48.0 && natural_w > tag_area_width {
                    let elided = text::cached_gui_layout(
                        ui.ctx(),
                        &label,
                        font,
                        Overflow::Ellipsis((tag_area_width - TAG_PAD_X * 2.0).max(16.0)),
                    );
                    let w = (elided.size.x + TAG_PAD_X * 2.0).min(tag_area_width);
                    (tag, elided, w)
                } else {
                    (tag, natural, natural_w)
                }
            })
            .collect();
    let tag_widths: Vec<f32> = measured_tags.iter().map(|(_, _, w)| *w).collect();
    let (tag_positions, _) = layout_tag_rows(&tag_widths, tag_area_width);
    // library.css:22-30,56-62 fixes the bar height and clips wrapped tag rows.
    let bar_height = FILTER_BAR_HEIGHT;

    let bar = Rect::from_min_size(body.min, vec2(body.width(), bar_height));
    ui.painter().rect_filled(bar, 0, pal.looks_transparent);

    let y = bar.center().y - FILTER_HEIGHT / 2.0;
    let filter_rect = if rtl {
        Rect::from_min_size(
            pos2(bar.right() - 16.0 - width, y),
            vec2(width, FILTER_HEIGHT),
        )
    } else {
        Rect::from_min_size(pos2(bar.left() + 16.0, y), vec2(width, FILTER_HEIGHT))
    };
    if focused {
        // `filter.css`: `.filter:focus-within { box-shadow: 0 0 0 .25rem $looks-transparent; }`
        ui.painter().rect_filled(
            filter_rect.expand(4.0),
            FILTER_HEIGHT / 2.0 + 4.0,
            pal.looks_transparent,
        );
    }
    ui.painter()
        .rect_filled(filter_rect, FILTER_HEIGHT / 2.0, pal.ui_white);

    let icon_rect = if rtl {
        Rect::from_center_size(
            pos2(filter_rect.right() - 16.0 - 8.0, filter_rect.center().y),
            vec2(16.0, 16.0),
        )
    } else {
        Rect::from_center_size(
            pos2(filter_rect.left() + 16.0 + 8.0, filter_rect.center().y),
            vec2(16.0, 16.0),
        )
    };
    draw_filter_icon(ui, icon_rect, pal.looks_secondary, rtl);

    // `components/filter/filter.css:104-123`: the input is `0.75rem` (12px) with
    // `.filter-input::placeholder { font-size: 0.875rem }` (14px) and `padding-left: 3rem`
    // (48px) in LTR / `padding-right: 3rem` in RTL (the icon side stays at 2rem = 32px).
    let input_rect = if rtl {
        Rect::from_min_max(
            pos2(filter_rect.left() + 32.0, filter_rect.top()),
            pos2(filter_rect.right() - 48.0, filter_rect.bottom()),
        )
    } else {
        Rect::from_min_max(
            pos2(filter_rect.left() + 48.0, filter_rect.top()),
            pos2(filter_rect.right() - 32.0, filter_rect.bottom()),
        )
    };
    let response = ui.add(
        TextInput::unframed(
            &mut lib.filter_query,
            input_rect,
            TextStyle::gui(12.0).letter_spacing(0.15), // filter.css:112-113
            pal.text_primary,
        )
        .id(egui::Id::unique("library-search"))
        .right_aligned(rtl)
        // `filter.css:125-134` (.filter-input::placeholder font-size: 0.875rem = 14px,
        // `opacity: .5`, `padding: 0 0 0 0.25rem` = 4px inset in LTR / `0 0.25rem 0 0` in RTL)
        // scratch-gui components/library/library.jsx:20-22,274.
        .hint_text_styled(
            rw_i18n::t("gui.library.filterPlaceholder", "Search"),
            TextStyle::gui(14.0).letter_spacing(0.15), // filter.css:128-129
        )
        .hint_when_focused() // filter.jsx:29-35 uses a native input placeholder.
        .hint_inset(4.0)
        .hint_alpha(0.5)
        // `.filter-input` sits on the opaque `$ui-white` pill painted above; the placeholder
        // keeps its grayscale run because `opacity: .5` composites it on a translucent layer.
        .background(pal.ui_white),
    );
    if response.changed() {
        filter_changed = true;
        lib.scroll_to_top = true;
        lib.selected_tag = "all".to_string();
        // scratch-gui components/library/library.jsx:156-169 stops the preview
        // before replacing the results. Cancel any pending hover load as well.
        if lib.playing.is_some() || lib.last_hovered_sound.is_some() {
            *action = Some(Action::Stop);
        }
    }

    if !lib.filter_query.is_empty() {
        // `components/filter/filter.css:44-70`: `.x-icon-wrapper` is a `1.25rem` (20px) box at
        // `margin: 0.625rem` (10px) from the pill's right edge (LTR) / left edge (RTL).
        let x_rect = if rtl {
            Rect::from_min_size(
                pos2(filter_rect.left() + 10.0, filter_rect.top() + 10.0),
                vec2(20.0, 20.0),
            )
        } else {
            Rect::from_min_size(
                pos2(filter_rect.right() - 10.0 - 20.0, filter_rect.top() + 10.0),
                vec2(20.0, 20.0),
            )
        };
        let resp = ui
            .interact(
                x_rect,
                ui.scope_id().with("library-search-clear"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        // `.x-icon` is the 9x8 `icon--x.svg` with `margin: 0.25rem` = 4px inside the wrapper
        // (`filter.css:89-95`, `components/filter/icon--x.svg:1`), recolored like the filter icon.
        let icon_rect = x_rect.shrink(4.0);
        egui::Image::new(crate::target_pane::widgets::recolored_svg_from(
            include_bytes!("../../../../assets/gui/components/filter/icon--x.svg"),
            "icon--x",
            "#855CD6",
            pal.looks_secondary,
        ))
        .paint_at(ui, icon_rect);
        if resp.clicked() {
            filter_changed = true;
            lib.filter_query.clear();
            lib.scroll_to_top = true;
            if lib.playing.is_some() {
                lib.playing = None;
                *action = Some(Action::Stop);
            }
        }
    }

    // library.css:51-54 scales the 40px divider after Blink paints its 1px
    // dashed border (divider.css:3). Use butt-ended quads and keep fractional
    // endpoints after scaling so the last dash ends at the bottom edge.
    const DIVIDER_SCALE: f32 = 1.39;
    use crate::border::{DASH_LENGTH, fit_dash_gap};

    let (count, gap) = fit_dash_gap(FILTER_HEIGHT, false);
    let divider_height = FILTER_HEIGHT * DIVIDER_SCALE;
    let divider_top = bar.center().y - divider_height / 2.0;
    let mut dashes = egui::Mesh::default();
    for index in 0..count {
        let y = divider_top + index as f32 * (DASH_LENGTH + gap) * DIVIDER_SCALE;
        dashes.add_colored_rect(
            Rect::from_min_size(
                pos2(divider_x, y),
                vec2(DIVIDER_WIDTH, DASH_LENGTH * DIVIDER_SCALE),
            ),
            pal.ui_black_transparent,
        );
    }
    ui.painter().add(dashes);

    let tags_top = bar.top() + 16.0;
    for ((tag, galley, btn_w), (_, offset_x)) in measured_tags
        .into_iter()
        .zip(tag_positions)
        .take_while(|(_, (row, _))| *row == 0)
    {
        let button = if rtl {
            Rect::from_min_size(
                pos2(tag_start_x - offset_x - btn_w, tags_top),
                vec2(btn_w, TAG_HEIGHT),
            )
        } else {
            Rect::from_min_size(
                pos2(tag_start_x + offset_x, tags_top),
                vec2(btn_w, TAG_HEIGHT),
            )
        };
        let active = lib.selected_tag.eq_ignore_ascii_case(tag.tag);
        let resp = ui
            .interact(
                button,
                ui.scope_id().with(("library-tag", tag.tag)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let fill = if active {
            pal.data_primary
        } else {
            pal.looks_secondary
        };
        ui.painter().rect_filled(button, TAG_HEIGHT / 2.0, fill);
        // `tag-button.css:4-10` paints white text on an opaque `$looks-secondary`/`$data-primary`
        // pill, so Blink rasterizes the label with LCD (subpixel) coverage.
        let text_pos = pos2(
            button.left() + TAG_PAD_X,
            button.center().y - galley.size.y / 2.0,
        );
        #[cfg(target_arch = "wasm32")]
        if text::paint_opaque(
            ui.ctx(),
            ui.painter(),
            Rect::from_min_size(text_pos, galley.size),
            &galley,
            Color32::WHITE,
            fill,
        )
        .is_some()
        {
            // 描画済み
        } else {
            galley.paint(ui.painter(), text_pos, Color32::WHITE);
        }
        #[cfg(not(target_arch = "wasm32"))]
        galley.paint(ui.painter(), text_pos, Color32::WHITE);
        if resp.clicked() {
            filter_changed = true;
            lib.selected_tag = tag.tag.to_string();
            lib.filter_query.clear();
            lib.scroll_to_top = true;
            lib.hovered = None;
            lib.last_sprite_tex_url = None;
            if lib.playing.is_some() {
                lib.playing = None;
                *action = Some(Action::Stop);
            }
        }
    }
    (filter_changed, bar_height)
}

// ---------------------------------------------------------------------------
// グリッド
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn grid(
    ui: &mut Ui,
    body: Rect,
    filter_bar_height: f32,
    items: &[Item],
    items_version: u8,
    kind: LibraryKind,
    lib: &mut LibraryUiState,
    pal: &Palette,
    filter_changed: bool,
    action: &mut Option<Action>,
) {
    let grid_rect = Rect::from_min_max(pos2(body.left(), body.top() + filter_bar_height), body.max);
    let width = grid_rect.width();

    let layout_perf = crate::scroll_span("library-grid-layout");
    let placed = cached_grid(ui, items, items_version, kind, lib, width);
    drop(layout_perf);

    // `.library-scroll-grid { overflow-y: auto }` (scratch-gui components/library/library.css:13)
    // is a plain CSS scroller: a cut-off row stops at the padding edge with full opacity.
    // egui 0.37 `ScrollArea` adds a bottom fade over the last 20px at `strength: 0.5`
    // (`egui-0.37.0/src/style.rs` `ScrollFadeStyle::default`), which tinted the partly visible
    // third row of featured cards with `$ui-secondary` and is pure extra ink here.
    let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if lib.scroll_to_top {
        scroll = scroll.vertical_scroll_offset(0.0);
        lib.scroll_to_top = false;
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(grid_rect), |ui| {
        // `.library-scroll-grid` is a plain `overflow-y: auto` box
        // (`components/library/library.css:4-16`); TurboWarp paints no fade over its edges.
        // egui 0.37 does: `ScrollFadeStyle` defaults to `strength 0.5, size 20.0`
        // (`egui-0.37 src/style.rs:804-812`) and `paint_fade_areas_impl`
        // (`src/containers/scroll_area.rs:1706-1750`) lays a 20px gradient of the scroll area's
        // background (`$ui-secondary` here) over the bottom edge whenever content overflows.
        // In the canonical `library-backdrop` capture that washed the last 20px of row 4 toward
        // `$ui-secondary` (measured alpha 0.502 on the final row) — 11063 of the scenario's
        // 39561 mismatched pixels.
        ui.spacing_mut().scroll.fade = egui::style::ScrollFadeStyle {
            strength: 0.0,
            size: 0.0,
        };
        let output = scroll.show_viewport(ui, |ui, viewport| {
            let _perf = crate::scroll_span("library-grid-paint");
            ui.set_min_width(width);
            let rtl = rw_i18n::is_rtl();
            let has_note = matches!(kind, LibraryKind::Sprite | LibraryKind::Costume);
            let note_sep_height = if has_note && !placed.cells.is_empty() {
                20.0
            } else {
                0.0
            };
            let note_height = if has_note {
                note_sep_height + 44.0
            } else {
                0.0
            };
            let (_, _) =
                ui.allocate_exact_size(vec2(width, placed.height + note_height), Sense::hover());
            // library.css:14 puts grid padding inside the scroller. Add it to the
            // unrounded scroll origin before the painter snaps the card edges.
            // Keep the initial CSS layout phase as the scroller moves. The browser
            // composites the overflow layer (library.css:4-16), and both the LCD text
            // and SVG raster caches key on the device-pixel phase of their content.
            let translation = if kind == LibraryKind::Extension {
                library_scroll_translation(viewport.min, ui.pixels_per_point())
            } else {
                viewport.min.to_vec2()
            };
            let origin = grid_rect.min - translation;
            let clip = ui.clip_rect();
            let time = ui.input(|i| i.time);
            let mut any_hovered = false;
            let mut hovered_sound_now: Option<usize> = None;

            for cell in placed.visible_cells(clip.translate(-origin.to_vec2())) {
                let rect = cell.outer.translate(origin.to_vec2());
                if !clip.intersects(rect) {
                    continue;
                }
                match &cell.kind {
                    CellKind::Separator => {
                        // scratch-gui components/tw-extension-separator/separator.css:3-8:
                        // `.separator { width: 100%; border: none; border-top: 2px solid
                        // $ui-black-transparent; margin: 0.5rem 0; }`. As a full-width flex item it
                        // occupies 8px top margin + the 2px border + 8px bottom margin (18px), and
                        // the border spans the grid's content width (padding 8px each side). Fill
                        // the 2px band so the gap above and below matches the reference.
                        ui.painter()
                            .rect_filled(rect, 0.0, pal.ui_black_transparent);
                    }
                    CellKind::Item {
                        data_index,
                        favorite_copy,
                    } => {
                        let item = &items[*data_index];
                        if item.featured {
                            if featured_item(
                                ui,
                                rect,
                                item,
                                *data_index,
                                *favorite_copy,
                                lib,
                                pal,
                                action,
                            ) {
                                lib.hovered = Some(*data_index);
                                any_hovered = true;
                            }
                        } else if ordinary_item(
                            ui,
                            rect,
                            item,
                            *data_index,
                            *favorite_copy,
                            kind,
                            lib,
                            pal,
                            time,
                            filter_changed,
                            &mut hovered_sound_now,
                            action,
                        ) {
                            any_hovered = true;
                        }
                    }
                }
            }

            // Prefetch the rows just past the viewport edge. A CSS `<img>` that enters the
            // scrollport has already finished decoding (`loading="lazy"`, but the browser starts
            // the fetch roughly a screen ahead), so a wheel notch never reveals a dark
            // placeholder card. The cache keeps prefetched tiles hot for two passes, and the
            // stale-texture fallback in `thumbnails::load` covers the row that scrolls in before
            // its decode lands.
            // It runs after the visible cards, so their decodes are queued first.
            prefetch_cells(
                ui,
                &placed,
                items,
                kind,
                clip,
                origin,
                prefetch_margin(clip),
            );

            if !any_hovered {
                lib.hovered = None;
                lib.icon_index = 0;
                lib.last_sprite_tex_url = None;
            }

            if kind == LibraryKind::Sound {
                if action.is_none()
                    && lib.last_hovered_sound.is_some()
                    && hovered_sound_now != lib.last_hovered_sound
                    && lib.playing.is_some()
                {
                    *action = Some(Action::Stop);
                }
                lib.last_hovered_sound = hovered_sound_now;
            }

            // 商標の注意書き（スプライト / コスチューム。検索結果が空でも表示する）
            if has_note && clip.bottom() >= origin.y + placed.height {
                let mut note_top = origin.y + placed.height;
                if !placed.cells.is_empty() {
                    let sep_y = note_top + 10.0;
                    ui.painter().line_segment(
                        [
                            pos2(origin.x + 8.0, sep_y),
                            pos2(origin.x + width - 24.0, sep_y),
                        ],
                        Stroke::new(2.0, pal.ui_black_transparent),
                    );
                    note_top += note_sep_height;
                }
                let note_text = data::removed_trademarks();
                let note_style = TextStyle::gui(16.0);
                let note_layout = text::cached_gui_layout(
                    ui.ctx(),
                    &note_text,
                    note_style,
                    Overflow::Wrap((width - 32.0).max(40.0)),
                );
                let note_bounds = Rect::from_min_max(
                    pos2(origin.x + 16.0, note_top + 8.0),
                    pos2(origin.x + width - 16.0, note_top + 44.0),
                );
                // `tw-removed-trademarks/removed-trademarks.css:1-3` only sets `opacity: .75`;
                // the text is HTML on the opaque `$ui-secondary` grid (`library.css:9`), so Blink
                // still uses LCD (subpixel) coverage, composited at 75% by the layer.
                #[cfg(target_arch = "wasm32")]
                if !rtl
                    && text::paint_opaque(
                        ui.ctx(),
                        ui.painter(),
                        Rect::from_min_size(note_bounds.min, note_layout.size),
                        &note_layout,
                        muted_text_color(pal),
                        pal.ui_secondary,
                    )
                    .is_some()
                {
                    // 描画済み
                } else {
                    paint_layout_aligned(
                        ui.painter(),
                        &note_layout,
                        note_bounds,
                        note_style,
                        muted_text_color(pal),
                        rtl,
                    );
                }
                #[cfg(not(target_arch = "wasm32"))]
                paint_layout_aligned(
                    ui.painter(),
                    &note_layout,
                    note_bounds,
                    note_style,
                    muted_text_color(pal),
                    rtl,
                );
            }
        });
        crate::perf::scroll_offset("library", output.state.clamped_offset().y);
    });
}

fn paint_layout_aligned(
    painter: &egui::Painter,
    layout: &text::TextLayout,
    bounds: Rect,
    style: TextStyle,
    color: Color32,
    rtl: bool,
) {
    if !rtl {
        layout.paint(painter, bounds.min, color);
        return;
    }
    let mut y = bounds.top();
    for line in &layout.lines {
        let x = bounds.right() - line.width;
        text::paint_baseline(
            painter,
            pos2(x, y + line.baseline),
            &line.text,
            style,
            color,
        );
        y += line.height;
    }
}

/// Paint a card run on the card's opaque `$ui-white` fill with the browser's LCD rasterizer.
///
/// Every library card is `.library-item { background: $ui-white }`
/// (scratch-gui components/library-item/library-item.css:15), so the reference browsers rasterize
/// `.library-item-name` / `.featured-description` with LCD (subpixel) coverage: the reference crop
/// carries RGB channel spread up to ~96 on glyph edges, while the grayscale painter leaves
/// `G == B` on every text pixel. Rows that upstream wraps in `opacity: .75`
/// (`.extension-links`, `.featured-extension-metadata`, library-item.css:154-160,186-192) are
/// composited into their own layer and stay grayscale, so they keep using
/// [`paint_layout_aligned`].
///
/// Falls back to the grayscale painter on native builds, in RTL (the per-line baseline path) and
/// whenever a tile cannot be built.
fn paint_card_text(
    painter: &egui::Painter,
    layout: &text::TextLayout,
    bounds: Rect,
    style: TextStyle,
    color: Color32,
    background: Color32,
    rtl: bool,
) {
    #[cfg(target_arch = "wasm32")]
    if !rtl
        && text::paint_opaque(
            painter.ctx(),
            painter,
            Rect::from_min_size(bounds.min, layout.size),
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
    paint_layout_aligned(painter, layout, bounds, style, color, rtl);
}

struct CachedGrid {
    layout_key: egui::Id,
    placed: Arc<Placed>,
}

fn cached_grid(
    ui: &Ui,
    items: &[Item],
    version: u8,
    kind: LibraryKind,
    lib: &LibraryUiState,
    width: f32,
) -> Arc<Placed> {
    let id = egui::Id::new("library-grid-cache");
    let layout_key = egui::Id::new((
        kind,
        version,
        rw_i18n::revision(),
        rw_i18n::is_rtl(),
        ui.pixels_per_point().to_bits(),
        width.to_bits(),
        &lib.selected_tag,
        &lib.filter_query,
        &lib.initial_favorites,
    ));
    if let Some(cached) = ui.data(|data| data.get_temp::<Arc<CachedGrid>>(id))
        && cached.layout_key == layout_key
    {
        return cached.placed.clone();
    }
    let cells = cells(items, lib);
    let placed = Arc::new(place_cells(ui, &cells, items, width));
    ui.data_mut(|data| {
        data.insert_temp(
            id,
            Arc::new(CachedGrid {
                layout_key,
                placed: placed.clone(),
            }),
        )
    });
    placed
}

struct Placed {
    cells: Vec<Cell>,
    height: f32,
}

fn library_scroll_translation(offset: egui::Pos2, pixels_per_point: f32) -> egui::Vec2 {
    (offset.to_vec2() * pixels_per_point).round() / pixels_per_point
}

impl Placed {
    // Library rows use flex-wrap (scratch-gui components/library/library.css:4-12).
    // A short card can share a row with a featured card, so use the shared row bottom.
    fn visible_cells(&self, viewport: Rect) -> &[Cell] {
        if !viewport.is_positive() {
            return &[];
        }
        let start = self
            .cells
            .partition_point(|cell| cell.row_bottom < viewport.top());
        let end = self
            .cells
            .partition_point(|cell| cell.outer.top() <= viewport.bottom());
        &self.cells[start..end]
    }

    /// Cells inside `margin` but not inside `viewport`, i.e. the rows immediately above and below
    /// the scrollport. Used to enqueue their thumbnails one screen ahead of the wheel.
    fn cells_between(&self, viewport: Rect, margin: Rect) -> Vec<&Cell> {
        if !margin.is_positive() {
            return Vec::new();
        }
        let start = self
            .cells
            .partition_point(|cell| cell.row_bottom < margin.top());
        let end = self
            .cells
            .partition_point(|cell| cell.outer.top() <= margin.bottom());
        self.cells[start..end]
            .iter()
            .filter(|cell| !cell.outer.intersects(viewport))
            .collect()
    }
}

fn finish_row(placed: &mut [Cell], items: &[Item], row_start: usize, row_height: f32) {
    if row_height <= 0.0 {
        return;
    }
    for cell in &mut placed[row_start..] {
        cell.row_bottom = cell.outer.top() + row_height;
        if let CellKind::Item { data_index, .. } = cell.kind
            && items[data_index].featured
        {
            cell.outer.max.y = cell.outer.min.y + row_height;
        }
    }
}

fn place_cells(ui: &Ui, cells: &[Option<(usize, bool)>], items: &[Item], width: f32) -> Placed {
    let rtl = rw_i18n::is_rtl();
    let mut placed = Vec::new();
    let mut x = 8.0;
    let mut y = 8.0;
    let mut row_height: f32 = 0.0;
    let mut row_start: usize = 0;
    let right = width - 8.0;

    for cell in cells {
        match cell {
            None => {
                if x > 8.0 {
                    finish_row(&mut placed, items, row_start, row_height);
                    x = 8.0;
                    y += row_height;
                    row_height = 0.0;
                }
                // `separator.css:3-8`: `border-top: 2px solid; margin: 0.5rem 0` → the row is
                // 8px + 2px + 8px = 18px tall and the border spans the grid's 8px padding inset.
                const SEPARATOR_BORDER: f32 = 2.0;
                const SEPARATOR_MARGIN: f32 = 8.0;
                let height = SEPARATOR_BORDER + SEPARATOR_MARGIN * 2.0;
                let border_rect = Rect::from_min_size(
                    pos2(8.0, y + SEPARATOR_MARGIN),
                    vec2(width - 16.0, SEPARATOR_BORDER),
                );
                placed.push(Cell {
                    kind: CellKind::Separator,
                    row_bottom: border_rect.bottom() + SEPARATOR_MARGIN,
                    outer: border_rect,
                });
                y += height;
                row_start = placed.len();
            }
            Some((data_index, favorite_copy)) => {
                let item = &items[*data_index];
                let (item_width, item_height) = if item.featured {
                    (FEATURED_WIDTH, featured_height(ui, item))
                } else {
                    (ITEM_SIZE, ITEM_SIZE)
                };
                let cell_width = item_width + SPACE * 2.0;
                let cell_height = item_height + SPACE * 2.0;
                if x + cell_width > right && x > 8.0 {
                    finish_row(&mut placed, items, row_start, row_height);
                    x = 8.0;
                    y += row_height;
                    row_height = 0.0;
                    row_start = placed.len();
                }
                let cell_x = if rtl { width - x - cell_width } else { x };
                placed.push(Cell {
                    kind: CellKind::Item {
                        data_index: *data_index,
                        favorite_copy: *favorite_copy,
                    },
                    row_bottom: 0.0,
                    outer: Rect::from_min_size(pos2(cell_x, y), vec2(cell_width, cell_height)),
                });
                x += cell_width;
                row_height = row_height.max(cell_height);
            }
        }
    }
    finish_row(&mut placed, items, row_start, row_height);
    Placed {
        cells: placed,
        height: y + row_height + 8.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn ordinary_item(
    ui: &mut Ui,
    cell: Rect,
    item: &Item,
    data_index: usize,
    favorite_copy: bool,
    kind: LibraryKind,
    lib: &mut LibraryUiState,
    pal: &Palette,
    time: f64,
    filter_changed: bool,
    hovered_sound_now: &mut Option<usize>,
    action: &mut Option<Action>,
) -> bool {
    let inner = cell.shrink(SPACE);
    let rtl = rw_i18n::is_rtl();
    let id = ui
        .scope_id()
        .with(("library-item", kind as u8, favorite_copy, data_index));
    let resp = ui
        .interact(inner, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    // `.library-item:hover` (library-item.css:24-27) lights the border for the whole card,
    // including the absolutely positioned `PlayButton` child (`play-button.css:22-27`), so the
    // pointer test must not depend on which widget won egui's hit test.
    let hovered = resp.hovered() || ui.rect_contains_pointer(inner);
    let border = if hovered {
        pal.looks_secondary
    } else {
        pal.ui_black_transparent
    };
    // library-item.css:17-21 paints the background under the border. Draw
    // the outer and padding-box edges explicitly, as for featured cards.
    let padding_box = inner.shrink(ITEM_BORDER_WIDTH);
    ui.painter().rect_filled(inner, SPACE, pal.ui_white);
    ui.painter().rect_filled(inner, SPACE, border);
    ui.painter()
        .rect_filled(padding_box, SPACE - ITEM_BORDER_WIDTH, pal.ui_white);

    // 画像コンテナ（100px 高、幅は内容幅いっぱい）
    let content = Rect::from_min_max(
        // library-item.css:14,18 (1rem padding inside the border).
        padding_box.min + vec2(rw_theme::REM, rw_theme::REM),
        padding_box.max - vec2(rw_theme::REM, rw_theme::REM),
    );
    let image_container = Rect::from_min_size(content.min, vec2(content.width(), 100.0));

    if hovered && item.icons.len() > 1 {
        if lib.hovered != Some(data_index) {
            lib.hovered = Some(data_index);
            lib.icon_index = 1;
            lib.next_rotate_at = time + 0.3;
            lib.last_sprite_tex_url = item
                .md5ext
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(scratch_cdn_url);
        } else if time >= lib.next_rotate_at {
            lib.icon_index = (lib.icon_index + 1) % item.icons.len();
            lib.next_rotate_at = time + 0.3;
        }
        let wait = (lib.next_rotate_at - time).clamp(0.016, 0.3);
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(wait));
    } else if hovered && lib.hovered != Some(data_index) {
        lib.hovered = Some(data_index);
        lib.icon_index = 0;
        lib.last_sprite_tex_url = None;
    }

    if let Some(icon) = item.raw_icon {
        let asset = if kind == LibraryKind::Sound && rtl {
            data::sound_icon_rtl()
        } else {
            icon
        };
        track_library_uri(ui.ctx(), asset.uri);
        paint_library_thumbnail(ui, image_container, asset.source(), None);
    } else {
        let base_url = item
            .md5ext
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(scratch_cdn_url);
        let is_hovered_card = lib.hovered == Some(data_index);
        let primary_url = if is_hovered_card && !item.icons.is_empty() {
            scratch_cdn_url(&item.icons[lib.icon_index % item.icons.len()])
        } else {
            base_url.clone().unwrap_or_default()
        };
        if !primary_url.is_empty() {
            track_library_uri(ui.ctx(), &primary_url);
            if let Some(base) = base_url.as_deref() {
                track_library_uri(ui.ctx(), base);
            }
            let fallback_url = if is_hovered_card {
                lib.last_sprite_tex_url.as_deref().or(base_url.as_deref())
            } else {
                None
            };
            let ready = paint_library_thumbnail(
                ui,
                image_container,
                egui::ImageSource::Uri(primary_url.as_str().into()),
                fallback_url,
            );
            if ready && is_hovered_card {
                lib.last_sprite_tex_url = Some(primary_url);
            }
        }
    }

    // 名前（幅 80%、省略記号）
    let name_rect = Rect::from_center_size(
        pos2(content.center().x, image_container.bottom() + 4.0 + 9.0),
        vec2(content.width() * 0.8, 18.0),
    );
    // `text-overflow: ellipsis` keeps the last retained character (`library-item.css:91-104`), so a
    // space that fits stays in front of the `…` and pushes it one word gap to the right. The line is
    // truncated to the whole 80% box, which leaves `text-align: center` no slack, so an elided name
    // is inked from the name box's left edge. Measured in the TurboWarp capture: elided labels all
    // start at tile.x + 31, the box at tile.x + 30.3 (content width 124 × 80% centered), plus the
    // "A" left side bearing — e.g. "Anina Pop …" at x=399 for the tile at x=368.
    let name = text::cached_gui_layout(
        ui.ctx(),
        &item.name,
        TextStyle::gui(16.0),
        Overflow::EllipsisKeepingSpace(name_rect.width()),
    );
    let name_pos = if name.elided {
        pos2(
            if rtl {
                name_rect.right() - name.size.x
            } else {
                name_rect.left()
            },
            name_rect.center().y - name.size.y / 2.0,
        )
    } else {
        // CSS hangs trailing spaces at the end of a line (CSS Text 3 §4.1; Blink trims them from
        // the line box in `NGLineBreaker`), so `text-align: center` ignores them.
        // `backdrops.json:13` is `"Blue Sky 2 "` with a trailing space: measuring it with the
        // space pushed the label 2px left of the capture.
        // `text-align: center` centres the *DOM* line box, which keeps the `kern` pairs that
        // straddle a space; `measureText` drops them, so a canvas-centred label lands half a
        // kern left of the capture (`A Bass` is 50.37px through the canvas and 49.49px as DOM
        // text with Helvetica's (`A`, space) = -112/2048 em). Names with trailing whitespace
        // keep the canvas advance: the DOM probe would count the hung space.
        let advance = name_centring_advance(ui.ctx(), &item.name, &name);
        pos2(
            name_rect.center().x - advance / 2.0,
            name_rect.center().y - name.size.y / 2.0,
        )
    };
    // `.library-item-name` is HTML text inside a `$ui-white` card (library-item.css:17,91-104), so
    // Chromium paints it with LCD (subpixel) coverage. The reference capture shows the coloured
    // glyph fringes (`max chroma 110`); the grayscale painter only reaches 30.
    paint_card_name(ui, name_pos, &name, pal.text_primary, pal.ui_white, rtl);

    // サウンドの再生ボタン (`play-button.css:11-13,24,33,37`: 2.5rem = 40px circle, top/right .5rem = 8px, icon 50% = 20px)
    if kind == LibraryKind::Sound {
        let image_resp = ui
            .interact(
                image_container,
                ui.scope_id()
                    .with(("sound-hover", favorite_copy, data_index)),
                Sense::hover(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let playing = lib.playing == Some(data_index);
        let button = sound_play_button_rect(inner, rtl);
        let play_resp = ui
            .interact(
                button,
                ui.scope_id()
                    .with(("sound-play", favorite_copy, data_index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        ui.painter()
            .circle_filled(button.center(), PLAY_BUTTON_SIZE / 2.0, SOUND_PRIMARY);
        // `components/play-button/play-button.jsx:53-57` swaps only the `<img src>`; nothing is
        // drawn on or around the circle while a preview plays (no progress ring: `ProgressRing`,
        // `components/progress-ring/progress-ring.jsx`, is used only by
        // `components/connection-modal/update-peripheral-step.jsx`, and neither `play-button.*` nor
        // `library-item.*` matches it).
        let (icon, icon_size) = if playing {
            (
                rw_theme::gui_asset!("components/play-button/icon--stop.svg"),
                play_icon_size(true),
            )
        } else {
            (
                rw_theme::gui_asset!("components/play-button/icon--play.svg"),
                play_icon_size(false),
            )
        };
        frame::image_fit(ui, Rect::from_center_size(button.center(), icon_size), icon);
        // Both halves of the card start the preview on hover, like upstream: the art through
        // `.library-item-image-container`'s `onMouseEnter` (library-item.jsx:225-230) and the circle
        // through `PlayButton.handleMouseEnter` (containers/play-button.jsx:71-77), which calls the
        // same `onPlay`. `play-button.css:22-27` floats the circle over the art, so egui hit-tests
        // the circle first and the art stops being hovered there; the old `else if` guard only kept
        // an *already playing* sound alive on the circle, so pointing at the visible play button
        // never started anything (the reporter's video: idle circle, no sound until the art is
        // entered). Neither the art nor the circle replays a sound that is already playing.
        if image_resp.hovered() || play_resp.hovered() {
            *hovered_sound_now = Some(data_index);
            if !filter_changed && action.is_none() && lib.last_hovered_sound != Some(data_index) {
                *action = Some(Action::Play(data_index));
            }
        }
        if play_resp.clicked() {
            *action = Some(if playing {
                Action::Stop
            } else {
                Action::Play(data_index)
            });
            return hovered;
        }
    }

    let favorite = is_favorite(lib, item);
    if favorite || hovered {
        // `components/library-item/library-item.css:225-238`: `.favorite-container` is
        // `position: absolute; top: 0.5rem; left: 0.5rem` with no `[dir="rtl"]` override, and
        // `.favorite-icon { width: 32px; height: 32px }`. Absolute offsets are measured from the
        // padding box of the containing block, so the 2px `.library-item` border
        // (`library-item.css:18-20`) sits outside the 8px inset.
        let star = favorite_star_rect(inner);
        let star_tooltip = if favorite {
            rw_i18n::t("tw.unfavorite", "Unfavorite")
        } else {
            rw_i18n::t("tw.favorite", "Favorite")
        };
        let star_resp = ui
            .interact(
                star,
                ui.scope_id().with(("favorite", favorite_copy, data_index)),
                Sense::click(),
            )
            // `.library-item { cursor: pointer }` (library-item.css:22) is inherited by the
            // `<button>` (the UA sheet does not change the cursor for buttons).
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(star_tooltip);
        let icon = if favorite {
            rw_theme::gui_asset!("components/library-item/favorite-active.svg")
        } else {
            rw_theme::gui_asset!("components/library-item/favorite-inactive.svg")
        };
        frame::image_fit(ui, star, icon);
        if star_resp.clicked() {
            *action = Some(Action::Favorite(data_index));
            return hovered;
        }
    }

    if resp.clicked() {
        *action = Some(Action::Select(data_index));
    }
    hovered
}

/// Paint a card label at the positions the reference's DOM text uses.
///
/// Chromium's canvas text shapes a run word by word and drops the `kern` pairs that straddle a
/// space, while `.library-item-name` (library-item.css:91-104) is DOM text and keeps them: with
/// Helvetica's (`A`, space) = -112/2048 em, every `A …` name in the `library-sound` capture is
/// 0.88px narrower than the same string painted through `fillText`. [`text::word_offsets`] reads
/// Blink's caret positions for the run, so each word lands where the reference puts it while the
/// canvas keeps the advances inside a word (which already match). Falls back to painting the
/// whole run when the label is a single word or the document cannot be measured.
fn paint_card_name(
    ui: &Ui,
    position: egui::Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
    rtl: bool,
) {
    if !rtl
        && let Some(line) = layout.lines.first()
        && let Some(offsets) = text::word_offsets(&line.text, layout.style)
    {
        let words: Vec<&str> = line
            .text
            .split(' ')
            .filter(|word| !word.is_empty())
            .collect();
        if offsets.len() >= 2 && words.len() == offsets.len() {
            for (word, offset) in words.into_iter().zip(offsets) {
                let word_layout =
                    text::cached_gui_layout(ui.ctx(), word, layout.style, Overflow::Visible);
                paint_text_on_card(
                    ui,
                    egui::pos2(position.x + offset, position.y),
                    &word_layout,
                    color,
                    background,
                );
            }
            return;
        }
    }
    paint_text_on_card(ui, position, layout, color, background);
}

/// Paint a label that sits on an opaque `$ui-white` library card through Blink's LCD rasterizer.
///
/// `.library-item` fills `$ui-white` (scratch-gui components/library-item/library-item.css:17) and
/// `.library-item-name` (library-item.css:91-104) is HTML text on top of it, so Chromium paints it
/// with subpixel coverage: the reference capture of `library-sound` reaches `max chroma 110` on the
/// tile name, while the grayscale painter (`text::TextLayout::paint`) only reaches 30.
///
/// The library modal is `.modal-content.full-screen` (`components/modal/modal.css:30-46`), i.e.
/// outside the blocks workspace, so the workspace zoom never drops Chromium to grayscale here —
/// unlike the target-pane labels, this deliberately skips [`text::lcd_text_enabled`].
fn paint_text_on_card(
    ui: &Ui,
    position: egui::Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    #[cfg(target_arch = "wasm32")]
    if text::paint_opaque_raw(
        ui.painter(),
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
    layout.paint(ui.painter(), position, color);
}

/// The advance `text-align: center` uses for a `.library-item-name`.
///
/// CSS hangs trailing spaces at the end of a line (CSS Text 3 §4.1; Blink drops them from the
/// line box in `NGLineBreaker`), so the reference centres `"Blue Sky 2 "` (`backdrops.json:13`)
/// on the visible `Blue Sky 2`. Measuring the raw string with
/// `CanvasRenderingContext2D.measureText`, which does count the space, pushed the label half a
/// space to the left. The label is still painted with its full string; only this advance skips the
/// hanging whitespace.
fn name_centring_advance(ctx: &egui::Context, name: &str, layout: &text::TextLayout) -> f32 {
    let style = TextStyle::gui(16.0);
    let trimmed = name.trim_end_matches(|c: char| c == ' ' || c == '\t');
    if trimmed.len() != name.len() {
        return text::measure_width(ctx, trimmed, style);
    }
    // Blink's own line box, which keeps the kerning that crosses a space; the canvas width is
    // the fallback off the web.
    text::dom_width(trimmed, style).unwrap_or(layout.size.x)
}

/// The `PlayButton` circle inside a sound-library card.
///
/// `components/library-item/library-item.jsx:238-245` renders `<PlayButton>` as the card's last
/// child, and `components/play-button/play-button.css:22-26,32-38` positions it absolutely at
/// `top: .5rem` / `right: .5rem` (LTR). `.library-item` is `box-sizing: border-box` (inherited from
/// `.modal-content *`, `components/modal/modal.css:17`) with a 2px border
/// (`library-item.css:11-12`), so those offsets are measured from the *padding* box: for a card
/// spanning x=16..176 the reference circle spans x=126..165, not x=128..167.
fn sound_play_button_rect(card: Rect, rtl: bool) -> Rect {
    let padding_box = card.shrink(ITEM_BORDER_WIDTH);
    let min = if rtl {
        pos2(
            padding_box.left() + PLAY_BUTTON_INSET,
            padding_box.top() + PLAY_BUTTON_INSET,
        )
    } else {
        pos2(
            padding_box.right() - PLAY_BUTTON_INSET - PLAY_BUTTON_SIZE,
            padding_box.top() + PLAY_BUTTON_INSET,
        )
    };
    Rect::from_min_size(min, vec2(PLAY_BUTTON_SIZE, PLAY_BUTTON_SIZE))
}

/// The `.play-icon` box inside the play circle.
///
/// `components/play-button/play-button.css:32-34` sets only `width: 50%` (= 20px); the height is
/// the icon's own aspect ratio. `icon--play.svg:2` is a 49x52 viewBox and `icon--stop.svg:2` a
/// 52x52 one, so the stop glyph is square while the play glyph is 20 x 21.224px. The circle is a
/// flex row (`play-button.css:6-8`), so the image is centred in both axes.
fn play_icon_size(playing: bool) -> egui::Vec2 {
    if playing {
        vec2(PLAY_ICON_WIDTH, PLAY_ICON_WIDTH * 52.0 / 52.0)
    } else {
        vec2(PLAY_ICON_WIDTH, PLAY_ICON_WIDTH * 52.0 / 49.0)
    }
}

/// The `.favorite-container` box inside a library card.
///
/// `components/library-item/library-item.css:225-238` pins it at `top: 0.5rem; left: 0.5rem` with
/// `.favorite-icon { width: 32px; height: 32px }`. The rule has no `[dir="rtl"]` counterpart, so
/// the star stays on the physical left in both directions, and the inset is measured from the
/// padding box (the 2px `border` of `library-item.css:18-20` is outside it).
fn favorite_star_rect(card: Rect) -> Rect {
    let padding_box = card.shrink(ITEM_BORDER_WIDTH);
    Rect::from_min_size(
        pos2(
            padding_box.left() + FAVORITE_INSET,
            padding_box.top() + FAVORITE_INSET,
        ),
        vec2(FAVORITE_SIZE, FAVORITE_SIZE),
    )
}

fn paint_sized_texture(ui: &Ui, rect: Rect, texture: egui::load::SizedTexture, baseline: f32) {
    let dest = if texture.size == rect.size() {
        // The boxed texture already contains the fractional image placement.
        rect.round_to_pixels(ui.pixels_per_point())
    } else {
        thumbnails::library_image_rect(rect, texture.size, baseline)
    };
    ui.painter().image(
        texture.id,
        dest,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// Returns `true` if the primary texture was ready and painted.
fn paint_library_thumbnail(
    ui: &Ui,
    rect: Rect,
    source: egui::ImageSource<'_>,
    fallback_url: Option<&str>,
) -> bool {
    let baseline = featured_inline_metrics(ui).baseline.round();
    if let Ok(egui::load::TexturePoll::Ready { texture }) =
        thumbnails::load_boxed(ui.ctx(), source, rect, baseline)
    {
        paint_sized_texture(ui, rect, texture, baseline);
        return true;
    }
    if let Some(fallback) = fallback_url
        && let Ok(egui::load::TexturePoll::Ready { texture }) = thumbnails::load_boxed(
            ui.ctx(),
            egui::ImageSource::Uri(fallback.into()),
            rect,
            baseline,
        )
    {
        paint_sized_texture(ui, rect, texture, baseline);
    }
    false
}

/// Extra scrolling distance past each edge of the viewport that is decoded ahead of the wheel.
///
/// `components/library/library.css:4-16` is a plain CSS scroller, and Chromium's lazy `<img>`
/// (`library-item.jsx:226` `loading="lazy"`) starts fetching one viewport ahead of the scrollport,
/// so a fast wheel never shows an empty card. egui's `ScrollArea` has no such prefetch; this is the
/// equivalent margin for the thumbnail loader. One row of 176px plus a little keeps the decode
/// queue a wheel notch ahead without decoding the whole 11-row extension gallery.
const PREFETCH_MARGIN: f32 = 200.0;

fn prefetch_margin(viewport: Rect) -> Rect {
    viewport.expand2(vec2(0.0, PREFETCH_MARGIN))
}

/// Enqueue the thumbnails of cards in `margin` but outside the visible `viewport`.
///
/// A prefetched tile goes through the same [`thumbnails::load`] queue as a visible one, so it is
/// decoded at its displayed device-pixel size and counted as used this pass (eviction keeps it).
/// Painting is skipped: the card itself draws only when the scrollport reaches it.
fn prefetch_cells(
    ui: &Ui,
    placed: &Placed,
    items: &[Item],
    kind: LibraryKind,
    clip: Rect,
    origin: Pos2,
    margin: Rect,
) {
    let visible = clip.translate(-origin.to_vec2());
    let ahead = margin.translate(-origin.to_vec2());
    if ahead == visible {
        return;
    }
    let baseline = featured_inline_metrics(ui).baseline.round();
    for cell in placed.cells_between(visible, ahead) {
        let CellKind::Item { data_index, .. } = &cell.kind else {
            continue;
        };
        let item = &items[*data_index];
        // Decode into the exact box the visible paint will use at this scroll offset, so the
        // prefetched key matches when the card scrolls in. Mirror `ordinary_item` /
        // `featured_item`'s loader choice (featured cards call `thumbnails::load`, regular cards
        // `load_boxed`) so both share one cache key and `ready_by_uri` alias.
        let rect = prefetch_image_rect(cell.outer, item).translate(origin.to_vec2());
        if let Some(icon) = item.raw_icon {
            let asset = if kind == LibraryKind::Sound && rw_i18n::is_rtl() {
                data::sound_icon_rtl()
            } else {
                icon
            };
            track_library_uri(ui.ctx(), asset.uri);
            prefetch_one(ui.ctx(), item, asset.source(), rect, baseline);
            continue;
        }
        let base_url = item
            .md5ext
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(scratch_cdn_url);
        let md5_url = item
            .icon_url
            .is_none()
            .then(|| item.thumbnail_url())
            .flatten();
        let uri = item
            .icon_url
            .as_deref()
            .or(md5_url.as_deref())
            .map(str::to_owned)
            .or(base_url);
        let Some(uri) = uri else { continue };
        track_library_uri(ui.ctx(), &uri);
        prefetch_one(
            ui.ctx(),
            item,
            egui::ImageSource::Uri(uri.as_str().into()),
            rect,
            baseline,
        );
    }
}

/// Load one prefetched tile through the same loader its card will use, so the cache key matches.
fn prefetch_one(
    ctx: &egui::Context,
    item: &Item,
    source: egui::ImageSource<'_>,
    rect: Rect,
    baseline: f32,
) {
    if item.featured {
        let _ = thumbnails::load(ctx, source, rect);
    } else {
        let _ = thumbnails::load_boxed(ctx, source, rect, baseline);
    }
}

/// The box a card's image will occupy, matching the geometry [`ordinary_item`] and [`featured_item`]
/// use for the real paint, so the prefetch decodes at exactly the size that is drawn later.
fn prefetch_image_rect(cell: Rect, item: &Item) -> Rect {
    if item.featured {
        let inner = Rect::from_min_size(
            cell.min + vec2(SPACE, SPACE),
            vec2(FEATURED_WIDTH, cell.height() - SPACE * 2.0),
        );
        let content = inner.shrink(FEATURED_BORDER);
        Rect::from_min_size(content.min, vec2(content.width(), FEATURED_IMAGE_HEIGHT))
    } else {
        let inner = cell.shrink(SPACE);
        let padding_box = inner.shrink(ITEM_BORDER_WIDTH);
        let content = Rect::from_min_max(
            padding_box.min + vec2(rw_theme::REM, rw_theme::REM),
            padding_box.max - vec2(rw_theme::REM, rw_theme::REM),
        );
        Rect::from_min_size(content.min, vec2(content.width(), 100.0))
    }
}

// scratch-gui components/library-item/library-item.css:18-21 (2px border, radius $space).
const FEATURED_BORDER: f32 = 2.0;
// scratch-gui components/library-item/library-item.css:119-122, library-item.jsx:62-78.
// The inline image sits on the baseline of a normal 16px line box.
const FEATURED_IMAGE_HEIGHT: f32 = (FEATURED_WIDTH - 2.0 * FEATURED_BORDER) / 2.0;
// scratch-gui components/library-item/library-item.css:65,68-71.
const INSET_RISE: f32 = 2.5 * rw_theme::REM;
const INSET_SIZE: f32 = 3.5 * rw_theme::REM;
// scratch-gui components/library-item/library-item.css:126,133 (.featured-text padding: 10px; padding-left: 1.25rem = 20px)
const FEATURED_TEXT_WIDTH: f32 = FEATURED_WIDTH - 30.0;
const FEATURED_TEXT_PADDING_Y: f32 = 10.0;
// scratch-gui components/library-item/library-item.css:194 (.extension-links padding: 0 1.25rem 1rem 1.25rem = 20px each side)
const FEATURED_LINKS_WIDTH: f32 = FEATURED_WIDTH - 40.0;
// scratch-gui components/library-item/library-item.css:144 (.featured-description line-height: 1.375rem = 22px)
const FEATURED_DESCRIPTION_STYLE: TextStyle = TextStyle::gui(16.0).line_height(22.0);
// scratch-gui components/library-item/library-item.css:145-146.
const DESCRIPTION_PADDING_TOP: f32 = 5.0;
const DESCRIPTION_PADDING_BOTTOM: f32 = 4.0;
// scratch-gui components/library-item/library-item.css:151,155,182,189 (12px label + 0.4rem = 6.4px pad + 20px icon + 1rem = 16px bottom pad)
const FEATURED_METADATA_HEIGHT: f32 = 14.0 + 6.4 + 23.0 + 16.0;
// scratch-gui components/library-item/library-item.css:124-129,192-203.
const FEATURED_NAME_STYLE: TextStyle = TextStyle::gui(16.0).bold();
const FEATURED_LINK_STYLE: TextStyle = TextStyle::gui(16.0);
const FEATURED_LINK_PADDING: f32 = rw_theme::REM;

fn featured_inline_metrics(ui: &Ui) -> Arc<text::TextLayout> {
    text::cached_gui_layout(ui.ctx(), "Mg", FEATURED_LINK_STYLE, Overflow::Visible)
}

struct PlacedCreditToken {
    line: usize,
    offset_x: f32,
    width: f32,
    text: String,
    credit_index: Option<usize>,
    link: Option<String>,
}

struct CreditLayout {
    tokens: Vec<PlacedCreditToken>,
    lines: usize,
}

fn layout_credits(ctx: &egui::Context, credits: &[Credit], max_width: f32) -> CreditLayout {
    let style = TextStyle::gui(16.0);
    let mut tokens = Vec::new();
    let mut line: usize = 0;
    let mut cursor: f32 = 0.0;

    let prefix = format!("{} ", rw_i18n::t("tw.createdBy", "Created by:"));
    let prefix_w = text::cached_gui_layout(ctx, &prefix, style, Overflow::Visible)
        .size
        .x;
    tokens.push(PlacedCreditToken {
        line: 0,
        offset_x: 0.0,
        width: prefix_w,
        text: prefix,
        credit_index: None,
        link: None,
    });
    cursor += prefix_w;

    for (idx, credit) in credits.iter().enumerate() {
        let name_w = text::cached_gui_layout(ctx, &credit.name, style, Overflow::Visible)
            .size
            .x;
        let has_sep = idx + 1 < credits.len();
        let sep = ", ";
        let sep_w = if has_sep {
            text::cached_gui_layout(ctx, sep, style, Overflow::Visible)
                .size
                .x
        } else {
            0.0
        };
        if cursor > 0.0 && cursor + name_w > max_width {
            line += 1;
            cursor = 0.0;
        }
        tokens.push(PlacedCreditToken {
            line,
            offset_x: cursor,
            width: name_w.min(max_width),
            text: credit.name.clone(),
            credit_index: Some(idx),
            link: credit.link.clone(),
        });
        cursor += name_w;
        if has_sep {
            if cursor + sep_w <= max_width {
                tokens.push(PlacedCreditToken {
                    line,
                    offset_x: cursor,
                    width: sep_w,
                    text: sep.to_owned(),
                    credit_index: None,
                    link: None,
                });
                cursor += sep_w;
            } else {
                line += 1;
                cursor = 0.0;
            }
        }
    }

    CreditLayout {
        tokens,
        lines: line + 1,
    }
}

fn featured_height(ui: &Ui, item: &Item) -> f32 {
    let inline = featured_inline_metrics(ui);
    let name =
        text::cached_gui_layout(ui.ctx(), &item.name, FEATURED_NAME_STYLE, Overflow::Visible);
    let description = text::cached_gui_layout(
        ui.ctx(),
        &item.description,
        FEATURED_DESCRIPTION_STYLE,
        Overflow::Wrap(FEATURED_TEXT_WIDTH),
    );
    let mut height = 2.0 * FEATURED_BORDER + FEATURED_IMAGE_HEIGHT;
    height += inline.size.y - inline.baseline;
    if item.inset_icon.is_some() {
        height += INSET_SIZE - INSET_RISE;
    }
    height += 2.0 * FEATURED_TEXT_PADDING_Y
        + name.size.y
        + description.size.y
        + DESCRIPTION_PADDING_TOP
        + DESCRIPTION_PADDING_BOTTOM;
    if item.docs_uri.is_some() || !item.samples.is_empty() {
        height += inline.size.y + FEATURED_LINK_PADDING;
    }
    if !item.credits.is_empty() {
        let credits = layout_credits(ui.ctx(), &item.credits, FEATURED_LINKS_WIDTH);
        height += credits.lines as f32 * inline.size.y + FEATURED_LINK_PADDING;
    }
    if item.bluetooth_required || item.internet_required || item.collaborator.is_some() {
        height += FEATURED_METADATA_HEIGHT;
    }
    height.max(160.0)
}

#[allow(clippy::too_many_arguments)]
fn featured_item(
    ui: &mut Ui,
    cell: Rect,
    item: &Item,
    data_index: usize,
    favorite_copy: bool,
    lib: &mut LibraryUiState,
    pal: &Palette,
    action: &mut Option<Action>,
) -> bool {
    let inner = Rect::from_min_size(
        cell.min + vec2(SPACE, SPACE),
        vec2(FEATURED_WIDTH, cell.height() - SPACE * 2.0),
    );
    let id = ui
        .scope_id()
        .with(("featured-item", favorite_copy, &item.name));
    let mut resp = ui.interact(inner, id, Sense::click());
    if !item.disabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let hovered = resp.hovered() || ui.rect_contains_pointer(inner);
    let border = if hovered && !item.disabled {
        pal.looks_secondary
    } else {
        pal.ui_black_transparent
    };
    // library-item.css:18-21,30-33,106-111. Paint the two CSS border edges
    // explicitly. egui's stroked rectangles expand their corner radii.
    let content = inner.shrink(FEATURED_BORDER);
    let padding_radius = (SPACE - FEATURED_BORDER) as u8;
    if hovered && !item.disabled {
        ui.painter().rect_filled(inner, SPACE, border);
    } else {
        ui.painter().rect_filled(inner, SPACE, pal.ui_white);
        ui.painter().rect_filled(inner, SPACE, border);
    }
    ui.painter()
        .rect_filled(content, padding_radius, pal.ui_white);

    let image_rect = Rect::from_min_size(content.min, vec2(content.width(), FEATURED_IMAGE_HEIGHT));
    let image_radius = CornerRadius {
        nw: padding_radius,
        ne: padding_radius,
        sw: 0,
        se: 0,
    };
    let md5_url = item
        .icon_url
        .is_none()
        .then(|| item.thumbnail_url())
        .flatten();
    let source = item.raw_icon.map(|icon| icon.source()).or_else(|| {
        item.icon_url
            .as_deref()
            .or(md5_url.as_deref())
            .map(|uri| egui::ImageSource::Uri(uri.into()))
    });
    let mut painted_image = false;
    if let Some(source) = source {
        if let Some(uri) = source.uri() {
            track_library_uri(ui.ctx(), uri);
        }
        match thumbnails::load(ui.ctx(), source, image_rect) {
            Ok(egui::load::TexturePoll::Ready { texture }) => {
                ui.painter().add(
                    egui::epaint::RectShape::filled(image_rect, image_radius, Color32::WHITE)
                        .with_texture(
                            texture.id,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        ),
                );
                painted_image = true;
            }
            Err(_) if item.raw_icon.is_none() => {
                let fallback = data::sprite_icon();
                track_library_uri(ui.ctx(), fallback.uri);
                painted_image = paint_library_thumbnail(ui, image_rect, fallback.source(), None);
            }
            _ => {}
        }
    }
    if !painted_image {
        ui.painter()
            .rect_filled(image_rect, image_radius, pal.ui_tertiary);
    }

    let rtl = rw_i18n::is_rtl();
    let inline = featured_inline_metrics(ui);
    let mut y = image_rect.bottom() + inline.size.y - inline.baseline;
    if let Some(inset) = item.inset_icon {
        track_library_uri(ui.ctx(), inset.uri);
        // library-item.css:65-71 places the badge before the text in flex flow.
        let inset_top = y - INSET_RISE;
        let inset_outer = if rtl {
            Rect::from_min_size(
                pos2(content.right() - 16.0 - INSET_SIZE, inset_top),
                vec2(INSET_SIZE, INSET_SIZE),
            )
        } else {
            Rect::from_min_size(
                pos2(content.left() + 16.0, inset_top),
                vec2(INSET_SIZE, INSET_SIZE),
            )
        };
        ui.painter()
            .rect_filled(inset_outer, CornerRadius::same(8), pal.ui_white);
        ui.painter().rect_filled(
            inset_outer.shrink(4.0),
            CornerRadius::same(4),
            Color32::from_rgb(0x0F, 0xBD, 0x8C),
        );
        egui::Image::new(inset.source()).paint_at(ui, inset_outer.shrink(8.0));
        y = inset_outer.bottom();
    }

    let text_x = if rtl {
        inner.right() - 20.0 - FEATURED_TEXT_WIDTH
    } else {
        inner.left() + 20.0
    };
    let name_layout =
        text::cached_gui_layout(ui.ctx(), &item.name, FEATURED_NAME_STYLE, Overflow::Visible);
    let name_rect = Rect::from_min_size(
        pos2(text_x, y + FEATURED_TEXT_PADDING_Y),
        vec2(FEATURED_TEXT_WIDTH, name_layout.size.y),
    );
    paint_card_text(
        ui.painter(),
        &name_layout,
        name_rect,
        FEATURED_NAME_STYLE,
        pal.text_primary,
        pal.ui_white,
        rtl,
    );
    let description = text::cached_gui_layout(
        ui.ctx(),
        &item.description,
        FEATURED_DESCRIPTION_STYLE,
        Overflow::Wrap(FEATURED_TEXT_WIDTH),
    );
    let description_top = name_rect.bottom() + DESCRIPTION_PADDING_TOP;
    paint_card_text(
        ui.painter(),
        &description,
        Rect::from_min_max(
            pos2(text_x, description_top),
            pos2(name_rect.right(), description_top + description.size.y),
        ),
        FEATURED_DESCRIPTION_STYLE,
        pal.text_primary,
        pal.ui_white,
        rtl,
    );
    let mut bottom =
        description_top + description.size.y + DESCRIPTION_PADDING_BOTTOM + FEATURED_TEXT_PADDING_Y;
    let muted = muted_text_color(pal);
    let mut link_clicked = false;
    let links_left = inner.left() + 20.0;
    let links_right = inner.right() - 20.0;

    // Section 2 (upstream library-item.jsx:98-130): Documentation <-> Sample project
    if item.docs_uri.is_some() || !item.samples.is_empty() {
        let docs_label = item
            .docs_uri
            .as_ref()
            .map(|_| rw_i18n::t("tw.documentation", "Documentation"));
        let docs_w = docs_label
            .as_deref()
            .map(|l| {
                text::cached_gui_layout(ui.ctx(), l, FEATURED_LINK_STYLE, Overflow::Visible)
                    .size
                    .x
            })
            .unwrap_or(0.0);
        let sample_label = item
            .samples
            .first()
            .map(|_| rw_i18n::t("tw.sample", "Sample project"));
        let sample_w = sample_label
            .as_deref()
            .map(|l| {
                text::cached_gui_layout(ui.ctx(), l, FEATURED_LINK_STYLE, Overflow::Visible)
                    .size
                    .x
            })
            .unwrap_or(0.0);

        if let (Some(url), Some(label)) = (item.docs_uri.as_deref(), docs_label.as_deref()) {
            let x = if rtl {
                links_right - docs_w
            } else {
                links_left
            };
            let rect = Rect::from_min_size(pos2(x, bottom), vec2(docs_w, inline.size.y));
            let resp = ui
                .interact(
                    rect,
                    ui.scope_id().with(("docs-link", favorite_copy, data_index)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            paint_featured_link(ui, rect, inline.baseline, label, muted, true);
            if resp.clicked() {
                link_clicked = true;
                *action = Some(Action::OpenUrl(url.to_string()));
            }
        }
        if let (Some((href, _)), Some(label)) = (item.samples.first(), sample_label.as_deref()) {
            let has_docs = item.docs_uri.is_some();
            let x = if rtl {
                if has_docs {
                    links_left.min(links_right - docs_w - 8.0 - sample_w)
                } else {
                    links_right - sample_w
                }
            } else if has_docs {
                (links_right - sample_w).max(links_left + docs_w + 8.0)
            } else {
                links_left
            };
            let rect = Rect::from_min_size(pos2(x, bottom), vec2(sample_w, inline.size.y));
            let resp = ui
                .interact(
                    rect,
                    ui.scope_id()
                        .with(("sample-link", favorite_copy, data_index)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            paint_featured_link(ui, rect, inline.baseline, label, muted, true);
            if resp.clicked() {
                link_clicked = true;
                *action = Some(Action::OpenUrl(href.clone()));
            }
        }
        bottom += inline.size.y + FEATURED_LINK_PADDING;
    }

    // Section 3 (upstream library-item.jsx:132-151): Created by: ... (16px, 75% alpha, wrapped)
    if !item.credits.is_empty() {
        let credits = layout_credits(ui.ctx(), &item.credits, FEATURED_LINKS_WIDTH);
        for token in &credits.tokens {
            let y = bottom + token.line as f32 * inline.size.y;
            let x = if rtl {
                links_right - token.offset_x - token.width
            } else {
                links_left + token.offset_x
            };
            let rect = Rect::from_min_size(pos2(x, y), vec2(token.width, inline.size.y));
            paint_featured_link(
                ui,
                rect,
                inline.baseline,
                &token.text,
                muted,
                token.link.is_some(),
            );
            if let (Some(idx), Some(link)) = (token.credit_index, token.link.as_deref()) {
                let resp = ui
                    .interact(
                        rect,
                        ui.scope_id()
                            .with(("credit-link", favorite_copy, data_index, idx)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    link_clicked = true;
                    *action = Some(Action::OpenUrl(link.to_string()));
                }
            }
        }
        bottom += credits.lines as f32 * inline.size.y + FEATURED_LINK_PADDING;
    }

    // Section 4 (upstream library-item.jsx:153-203): Requires / Collaboration with
    if item.bluetooth_required || item.internet_required || item.collaborator.is_some() {
        let rect = Rect::from_min_size(
            pos2(content.left() + 20.0, bottom),
            vec2(content.width() - 40.0, FEATURED_METADATA_HEIGHT),
        );
        let column_width = rect.width() / 2.0;
        let mut y = rect.top();
        let req_x = if rtl { rect.right() } else { rect.left() };
        let req_align = if rtl {
            Align2::RIGHT_TOP
        } else {
            Align2::LEFT_TOP
        };
        if item.bluetooth_required || item.internet_required {
            text::paint_aligned(
                ui.painter(),
                pos2(req_x, y),
                req_align,
                rw_i18n::t("gui.extensionLibrary.requires", "Requires"),
                TextStyle::gui(12.0),
                muted,
            );
            y += 14.0 + 6.4;
            let mut x = if rtl {
                rect.right() - 20.0
            } else {
                rect.left()
            };
            if item.bluetooth_required {
                frame::image_fit(
                    ui,
                    Rect::from_min_size(pos2(x, y), vec2(20.0, 20.0)),
                    rw_theme::gui_asset!("components/library-item/bluetooth.svg"),
                );
                if rtl {
                    x -= 24.0;
                } else {
                    x += 24.0;
                }
            }
            if item.internet_required {
                frame::image_fit(
                    ui,
                    Rect::from_min_size(pos2(x, y), vec2(20.0, 20.0)),
                    rw_theme::gui_asset!("components/library-item/internet-connection.svg"),
                );
            }
        }
        if let Some(collaborator) = item.collaborator.as_deref() {
            let col_x = if rtl {
                rect.right() - column_width
            } else {
                rect.left() + column_width
            };
            text::paint_aligned(
                ui.painter(),
                pos2(col_x, rect.top()),
                req_align,
                rw_i18n::t("gui.extensionLibrary.collaboration", "Collaboration with"),
                TextStyle::gui(12.0),
                muted,
            );
            text::paint_aligned(
                ui.painter(),
                pos2(col_x, rect.top() + 14.0 + 6.4),
                req_align,
                collaborator,
                TextStyle::gui(12.0).bold(),
                muted,
            );
        }
    }

    let favorite = is_favorite(lib, item);
    if favorite || hovered {
        let star = if rtl {
            Rect::from_min_size(
                pos2(inner.right() - 8.0 - 32.0, inner.top() + 8.0),
                vec2(32.0, 32.0),
            )
        } else {
            Rect::from_min_size(
                pos2(inner.left() + 8.0, inner.top() + 8.0),
                vec2(32.0, 32.0),
            )
        };
        let star_tooltip = if favorite {
            rw_i18n::t("tw.unfavorite", "Unfavorite")
        } else {
            rw_i18n::t("tw.favorite", "Favorite")
        };
        let star_resp = ui
            .interact(
                star,
                ui.scope_id()
                    .with(("featured-favorite", favorite_copy, data_index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(star_tooltip);
        let icon = if favorite {
            rw_theme::gui_asset!("components/library-item/favorite-active.svg")
        } else {
            rw_theme::gui_asset!("components/library-item/favorite-inactive.svg")
        };
        frame::image_fit(ui, star, icon);
        if star_resp.clicked() {
            *action = Some(Action::Favorite(data_index));
            return hovered;
        }
    }

    if !link_clicked && !item.disabled && resp.clicked() {
        *action = Some(Action::Select(data_index));
    }
    hovered
}

fn paint_featured_link(
    ui: &Ui,
    rect: Rect,
    baseline_offset: f32,
    label: &str,
    color: Color32,
    underline: bool,
) {
    let baseline = rect.top() + baseline_offset;
    text::paint_baseline(
        ui.painter(),
        pos2(rect.left(), baseline),
        label,
        FEATURED_LINK_STYLE,
        color,
    );
    if underline {
        // library-item.css:201-204 uses the font underline. At 16px the GUI
        // font places it 2px below the baseline (see project_load_error.rs).
        let y = baseline + 2.0;
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, color),
        );
    }
}

// ---------------------------------------------------------------------------
// 選択
// ---------------------------------------------------------------------------

/// ライブラリの項目を選んだときの処理。scratch-vm のメソッド名は modals.rs 冒頭に一覧がある。
fn select(
    _ctx: &egui::Context,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    kind: LibraryKind,
    item: &Item,
) {
    let _ = theme;
    if let Some(href) = item.href.as_deref() {
        open_url(rt, href);
        state.modals.close();
        return;
    }

    match kind {
        LibraryKind::Extension => {
            let extension_id = item.extension_id.as_deref().unwrap_or("");
            if extension_id == "custom_extension" {
                state.modals.close();
                state.modals.open(ModalKind::CustomExtension);
                return;
            }
            if extension_id == "procedures_enable_return" {
                state.pending_select_category = Some("myBlocks".to_owned());
                rt.send(Command::Raw {
                    method: "procedures.enableReturn".into(),
                    args_json: "[]".into(),
                });
            } else {
                if !extension_id.is_empty() {
                    state.pending_select_category = Some(extension_id.to_owned());
                }
                let url = item.extension_url.as_deref().unwrap_or(extension_id);
                rt.send(Command::Raw {
                    method: "extensionManager.loadExtensionURL".into(),
                    args_json: serde_json::to_string(&[url]).unwrap_or_default(),
                });
                if super::connection::is_hardware_extension(extension_id) {
                    state.modals.close();
                    super::connection::open_for_extension(state, rt, extension_id);
                    return;
                }
            }
        }
        LibraryKind::Sprite => {
            if let Some(raw) = &item.raw_sprite {
                let mut sprite = raw.clone();
                let (x, y) = random_sprite_position();
                if let Some(object) = sprite.as_object_mut() {
                    object.insert("x".into(), serde_json::json!(x));
                    object.insert("y".into(), serde_json::json!(y));
                }
                let json = serde_json::to_string(&sprite).unwrap_or_default();
                rt.send(Command::Raw {
                    method: "addSprite".into(),
                    args_json: serde_json::to_string(&[json]).unwrap_or_default(),
                });
            }
        }
        LibraryKind::Costume => {
            if let Some(costume) = &item.costume {
                let vm_costume = serde_json::json!({
                    "name": costume.name,
                    "rotationCenterX": costume.rotation_center_x,
                    "rotationCenterY": costume.rotation_center_y,
                    "bitmapResolution": costume.bitmap_resolution,
                    "skinId": serde_json::Value::Null,
                });
                rt.send(Command::Raw {
                    method: "addCostumeFromLibrary".into(),
                    args_json: serde_json::to_string(&serde_json::json!([
                        costume.md5ext,
                        vm_costume
                    ]))
                    .unwrap_or_default(),
                });
            }
        }
        LibraryKind::Backdrop => {
            if let Some(costume) = &item.costume {
                let vm_backdrop = serde_json::json!({
                    "name": costume.name,
                    "rotationCenterX": costume.rotation_center_x,
                    "rotationCenterY": costume.rotation_center_y,
                    "bitmapResolution": costume.bitmap_resolution,
                    "skinId": serde_json::Value::Null,
                });
                rt.send(Command::Raw {
                    method: "addBackdrop".into(),
                    args_json: serde_json::to_string(&serde_json::json!([
                        costume.md5ext,
                        vm_backdrop
                    ]))
                    .unwrap_or_default(),
                });
            }
        }
        LibraryKind::Sound => {
            if state.modals.library.playing.is_some()
                || state.modals.library.last_hovered_sound.is_some()
            {
                rt.send(Command::Raw {
                    method: "stopSoundPreview".into(),
                    args_json: "[]".into(),
                });
            }
            if let Some(sound) = &item.sound {
                let vm_sound = serde_json::json!({
                    "format": sound.data_format,
                    "md5": sound.md5ext,
                    "rate": sound.rate,
                    "sampleCount": sound.sample_count,
                    "name": sound.name,
                });
                rt.send(Command::Raw {
                    method: "addSound".into(),
                    args_json: serde_json::to_string(&[vm_sound]).unwrap_or_default(),
                });
            }
        }
    }
    // Keep the decoded card art: the next open of this tab reuses it (upstream's `<img>` objects
    // stay alive for the page too), and [`LOADED_LIBRARY_URIS`] bounds the cache.
    state.modals.close();
}

/// `lib/randomize-sprite-position.js`（乱数はプロセス内で簡易 LCG）。
fn random_sprite_position() -> (i64, i64) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);
    let mut x = SEED.fetch_add(0x9E3779B97F4A7C15, Ordering::Relaxed);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 27;
    let rx = (x & 0xFFFF) as f64 / 65535.0;
    let ry = ((x >> 16) & 0xFFFF) as f64 / 65535.0;
    (
        ((200.0 * rx) - 100.0).floor() as i64,
        ((100.0 * ry) - 50.0).floor() as i64,
    )
}

/// 変数プロンプトの結果を `addVariable` 相当のコマンドにするためのヘルパ。
/// ブロックエディタ側が結果を受け取って使う。
pub fn variable_prompt_command(
    outcome: &rw_core::PromptOutcome,
    is_list: bool,
    target: &str,
) -> Command {
    let method = if is_list {
        "createList"
    } else {
        "createVariable"
    };
    let scope = match outcome.scope {
        VariableScope::Global => "global",
        VariableScope::Local => "local",
    };
    Command::Raw {
        method: method.into(),
        args_json: serde_json::to_string(&[
            serde_json::json!(outcome.value),
            serde_json::json!(scope),
            serde_json::json!(target),
            serde_json::json!(outcome.is_cloud),
        ])
        .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_core::Event;
    use rw_theme::{Accent, Mode, blocks::BlockTheme};

    #[test]
    fn library_search_paints_its_hint_while_focused() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let pal = frame::palette(&theme);
        let mut lib = LibraryUiState::default();
        for (query, visible) in [("", true), ("cat", false)] {
            lib.filter_query = query.into();
            let out = ctx.run_ui(Default::default(), |ui| {
                ui.memory_mut(|memory| memory.request_focus(egui::Id::unique("library-search")));
                let bounds = ui.max_rect();
                filter_bar(ui, bounds, &[], &mut lib, &pal, &mut None);
            });
            let hint_is_visible = out.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(run)
                    if run.galley.text() == "Search"
                        && shape.clip_rect.intersects(run.visual_bounding_rect())
                        && shape.clip_rect.is_positive())
            });
            out.drop_without_applying_deltas();
            assert_eq!(hint_is_visible, visible);
        }
    }

    #[test]
    fn library_separator_matches_the_reference_flex_line() {
        // `separator.css:3-8`: `border-top: 2px; margin: 0.5rem 0` inside an 8px-padded grid.
        // The separator is its own 18px flex line between the favorite row and the full list.
        let ui = egui::Ui::new(
            egui::Context::default(),
            egui::Id::new("sep"),
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 600.0)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let items = [Item::default()];
        // One favorite copy, then the separator, then the full list (two entries).
        let cells = [Some((0, true)), None, Some((0, false))];
        let placed = place_cells(&ui, &cells, &items, 600.0);
        let separator = placed
            .cells
            .iter()
            .find(|c| matches!(c.kind, CellKind::Separator))
            .expect("separator cell");
        // The 2px border spans the grid's content width (600 - 2*8 = 584) and is 2px tall.
        assert_eq!(separator.outer.width(), 600.0 - 16.0);
        assert_eq!(separator.outer.height(), 2.0);
        assert_eq!(separator.outer.left(), 8.0);
        // Above: 8px padding + one 176px card row (160 + 2*8) + the separator's own 8px top margin.
        assert_eq!(separator.outer.top(), 8.0 + 176.0 + 8.0);
    }

    #[test]
    fn library_virtualizes_mixed_height_rows_and_separators() {
        let rect = |top, bottom| Rect::from_min_max(pos2(0.0, top), pos2(30.0, bottom));
        let cell = |top, bottom, row_bottom, kind| Cell {
            kind,
            outer: rect(top, bottom),
            row_bottom,
        };
        let card = |data_index| CellKind::Item {
            data_index,
            favorite_copy: false,
        };
        let placed = Placed {
            cells: vec![
                cell(0.0, 20.0, 40.0, card(0)),
                cell(0.0, 40.0, 40.0, card(1)),
                cell(48.0, 52.0, 52.0, CellKind::Separator),
                cell(60.0, 100.0, 100.0, card(2)),
            ],
            height: 100.0,
        };
        // Keep the whole first row available until the last card leaves view.
        assert_eq!(placed.visible_cells(rect(30.0, 45.0)).len(), 2);
        assert!(matches!(
            placed.visible_cells(rect(45.0, 55.0)),
            [Cell {
                kind: CellKind::Separator,
                ..
            }]
        ));
        assert!(placed.visible_cells(rect(53.0, 59.0)).is_empty());
        assert!(matches!(
            placed.visible_cells(rect(62.0, 72.0)),
            [Cell {
                kind: CellKind::Item { data_index: 2, .. },
                ..
            }]
        ));
        assert!(placed.visible_cells(rect(101.0, 120.0)).is_empty());
    }

    #[test]
    fn library_scroll_translation_preserves_texture_phase() {
        for dpr in [1.0, 1.5, 2.0] {
            let shift = library_scroll_translation(pos2(0.0, 13.125), dpr);
            let pixels = shift.y * dpr;
            assert_eq!(pixels, pixels.round());
        }
    }

    #[test]
    fn muted_text_adapts_to_dark_mode() {
        let light = frame::palette(&Theme::new(Mode::Light, Accent::Red, BlockTheme::Three));
        let dark = frame::palette(&Theme::new(Mode::Dark, Accent::Red, BlockTheme::Three));
        let light_muted = muted_text_color(&light);
        let dark_muted = muted_text_color(&dark);
        assert_eq!(light_muted.a(), 191);
        assert_eq!(dark_muted.a(), 191);
        let [dr, dg, db, _] = dark_muted.to_srgba_unmultiplied();
        let [lr, _, _, _] = light_muted.to_srgba_unmultiplied();
        assert!(dr >= 220 && dg >= 220 && db >= 220);
        assert!(lr < 120);
    }

    #[test]
    fn featured_row_stretches_sibling_cards_to_equal_height() {
        let items = vec![
            Item {
                name: "Short".into(),
                featured: true,
                ..Default::default()
            },
            Item {
                name: "Tall".into(),
                featured: true,
                ..Default::default()
            },
        ];
        let mut placed = vec![
            Cell {
                kind: CellKind::Item {
                    data_index: 0,
                    favorite_copy: false,
                },
                outer: Rect::from_min_size(pos2(8.0, 8.0), vec2(316.0, 260.0)),
                row_bottom: 0.0,
            },
            Cell {
                kind: CellKind::Item {
                    data_index: 1,
                    favorite_copy: false,
                },
                outer: Rect::from_min_size(pos2(324.0, 8.0), vec2(316.0, 380.0)),
                row_bottom: 0.0,
            },
        ];
        finish_row(&mut placed, &items, 0, 380.0);
        assert_eq!(placed[0].outer.height(), 380.0);
        assert_eq!(placed[1].outer.height(), 380.0);
        assert_eq!(placed[0].row_bottom, 388.0);
        assert_eq!(placed[1].row_bottom, 388.0);
    }

    #[test]
    fn name_centring_ignores_a_hanging_trailing_space() {
        let ctx = egui::Context::default();
        Theme::default().install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx();
            let style = TextStyle::gui(16.0);
            let padded = text::layout(ctx, "Blue Sky 2 ", style, Overflow::Visible);
            let trimmed = text::layout(ctx, "Blue Sky 2", style, Overflow::Visible);
            // `backdrops.json:13` has a trailing space; CSS hangs it, so the centring advance
            // matches the trimmed run. `measureText` (and egui's fallback) still counts it, which
            // is what `padded` carries.
            assert!(
                (name_centring_advance(ctx, "Blue Sky 2 ", &padded)
                    - name_centring_advance(ctx, "Blue Sky 2", &trimmed))
                .abs()
                    < 0.01
            );
            // A name without trailing whitespace keeps its own layout width.
            assert!(
                (name_centring_advance(ctx, "Blue Sky 2", &trimmed) - trimmed.size.x).abs() < 0.01
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn sound_play_button_measures_from_the_card_padding_box() {
        // Canonical 1280x720 layout: the first sound card spans x=16..176, y=138..298
        // (components/library/library.css:13 grid padding 8px + library-item.css:9 margin 8px).
        let card = Rect::from_min_size(pos2(16.0, 138.0), vec2(ITEM_SIZE, ITEM_SIZE));
        let ltr = sound_play_button_rect(card, false);
        assert_eq!(ltr.width(), PLAY_BUTTON_SIZE);
        assert_eq!(ltr.height(), PLAY_BUTTON_SIZE);
        // `right: .5rem` from the 2px-border padding box: 174 - 8 - 40 = 126.
        assert_eq!(ltr.left(), 126.0);
        // `top: .5rem` from the border-box top: 138 + 2 + 8 = 148.
        assert_eq!(ltr.top(), 148.0);
        assert_eq!(ltr.right(), 166.0);
        assert_eq!(ltr.bottom(), 188.0);

        let rtl = sound_play_button_rect(card, true);
        assert_eq!(rtl.left(), 26.0);
        assert_eq!(rtl.top(), 148.0);
    }

    #[test]
    fn sound_play_icon_boxes_match_each_svg_aspect_ratio() {
        // `.play-icon { width: 50% }` (play-button.css:32-34) only sets the width; the flex row
        // gives the `<img>` its natural aspect ratio. `icon--play.svg:2` is 49x52 and
        // `icon--stop.svg:2` is 52x52, so the stop glyph is square while the play glyph is
        // slightly taller. Drawing both in one 20 x 21.224 box squashes the stop square.
        let play = play_icon_size(false);
        assert_eq!(play.x, PLAY_ICON_WIDTH);
        assert!((play.y - PLAY_ICON_WIDTH * 52.0 / 49.0).abs() < 1e-4);
        let stop = play_icon_size(true);
        assert_eq!(stop, vec2(PLAY_ICON_WIDTH, PLAY_ICON_WIDTH));
    }

    #[test]
    fn favorite_star_sits_in_the_padding_box_corner_in_both_directions() {
        // `.favorite-container { position: absolute; top: .5rem; left: .5rem }` with no rtl
        // override (library-item.css:225-234) and `.favorite-icon { width/height: 32px }`
        // (:235-238). Absolute offsets resolve against the padding box, so the 2px
        // `.library-item` border (library-item.css:18-20) is outside the 8px inset and the star
        // stays on the physical left in RTL (matching the reference, which has no `[dir="rtl"]`
        // rule for it).
        let card = Rect::from_min_size(pos2(16.0, 138.0), vec2(ITEM_SIZE, ITEM_SIZE));
        let star = favorite_star_rect(card);
        assert_eq!(star.min, pos2(26.0, 148.0));
        assert_eq!(star.size(), vec2(32.0, 32.0));
    }

    #[test]
    fn sound_play_circle_overlaps_the_art_so_the_art_stops_being_hovered() {
        // `play-button.css:22-27` floats the circle with `position: absolute`, so it covers the
        // art's top-right corner rather than sitting in its own band: the first sound card spans
        // x=16..176, y=138..298 and its 100px art starts at (34,156). The circle (126..166 x,
        // 148..188 y) overlaps it, and the circle is registered *after* the art
        // (`library-item.jsx:239-245` renders the button last), so egui hit-tests the circle first
        // and the art is no longer hovered there. That is why the old `else if` branch left the
        // visible play button inert.
        let card = Rect::from_min_size(pos2(16.0, 138.0), vec2(ITEM_SIZE, ITEM_SIZE));
        let button = sound_play_button_rect(card, false);
        let art = Rect::from_min_size(pos2(34.0, 156.0), vec2(124.0, 100.0));
        assert!(card.contains_rect(button));
        assert!(art.intersects(button));
        assert!(art.contains(button.center()));
        // The name band below the art is plain card: hovering it neither previews nor selects.
        let name = pos2(card.center().x, card.bottom() - 30.0);
        assert!(!art.contains(name));
        assert!(!button.contains(name));
    }

    #[derive(Default)]
    struct PreviewRuntime {
        commands: Vec<Command>,
    }

    impl Runtime for PreviewRuntime {
        fn send(&mut self, cmd: Command) {
            self.commands.push(cmd);
        }
        fn poll(&mut self) -> Vec<Event> {
            Vec::new()
        }
        fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
    }

    /// Run one library session, driving the pointer (and optionally a click) at `pos`, then return
    /// the `Raw` methods sent and the interactive rects of the last frame.
    fn run_sound_library(pos: egui::Pos2, click: bool) -> (Vec<String>, Vec<Rect>) {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        state.modals.open_library(LibraryKind::Sound);
        let mut rt = PreviewRuntime::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));

        let mut frame = |events: Vec<egui::Event>| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(screen);
            input.events = events;
            ctx.run_pass(input, |ctx| {
                show(ctx, &mut state, &mut rt, &theme, LibraryKind::Sound);
            })
            .drop_without_applying_deltas();
        };

        // The modal `Area` needs one frame to learn its rect and the grid a frame after that, so the
        // first few passes have no hoverable widget under the pointer yet. Run several: the preview
        // fires once and the `last_hovered_sound` guard keeps it from repeating.
        for _ in 0..8 {
            frame(vec![egui::Event::PointerMoved(pos)]);
        }
        if click {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos), button(true)]);
            frame(vec![egui::Event::PointerMoved(pos), button(false)]);
        }
        let methods = rt
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::Raw { method, .. } => Some(method.clone()),
                _ => None,
            })
            .collect();
        (methods, ctx.interactive_rects_last_pass())
    }

    #[test]
    fn hovering_the_play_circle_starts_the_sound_preview() {
        // The reference starts the preview from `PlayButton.handleMouseEnter`
        // (containers/play-button.jsx:71-77), so the circle in the card's top-right corner must
        // preview the same way the art does. Learn where the grid actually put the cards from the
        // frames themselves, then point at the top-right circle of the first card.
        let (_, rects) = run_sound_library(pos2(0.0, 0.0), false);
        let card = first_sound_card(&rects).expect("the sound grid must register its first card");
        let button = sound_play_button_rect(card, false);
        let (methods, _) = run_sound_library(button.center(), false);
        assert!(
            methods.iter().any(|m| m == "playSoundPreview"),
            "hovering the play circle must preview the sound, got {methods:?}"
        );
    }

    #[test]
    fn hovering_the_card_name_does_not_preview_the_sound() {
        // Only the art and the circle preview. The name band at the card's bottom is plain card:
        // hovering it must neither start a preview nor stop one.
        let (_, rects) = run_sound_library(pos2(0.0, 0.0), false);
        let card = first_sound_card(&rects).expect("the sound grid must register its first card");
        let name = pos2(card.center().x, card.bottom() - 30.0);
        assert!(!sound_play_button_rect(card, false).contains(name));
        let (methods, _) = run_sound_library(name, false);
        assert!(
            !methods.iter().any(|m| m == "playSoundPreview"),
            "hovering the name band must not preview, got {methods:?}"
        );
    }

    #[test]
    fn clicking_the_play_circle_previews_and_does_not_add_the_sound() {
        // `PlayButton.handleClick` stops the click from bubbling to the card (`containers/
        // play-button.jsx:39-42`), and `handleMouseDown` calls `onPlay` rather than `onSelect`
        // (:43-58). Clicking the circle must preview and must never add the sound.
        let (_, rects) = run_sound_library(pos2(0.0, 0.0), false);
        let card = first_sound_card(&rects).expect("the sound grid must register its first card");
        let button = sound_play_button_rect(card, false);
        let (methods, _) = run_sound_library(button.center(), true);
        assert!(
            methods.iter().any(|m| m == "playSoundPreview"),
            "clicking the play circle must preview the sound, got {methods:?}"
        );
        assert!(
            !methods.iter().any(|m| m == "addSound"),
            "clicking the play circle must not add the sound, got {methods:?}"
        );
    }

    #[test]
    fn clicking_the_card_name_still_selects_the_sound() {
        // Clicking anywhere off the circle keeps selecting the item (`LibraryItem.handleClick`,
        // `containers/library-item.jsx:76-84`), so the fix must not swallow the card's click.
        let (_, rects) = run_sound_library(pos2(0.0, 0.0), false);
        let card = first_sound_card(&rects).expect("the sound grid must register its first card");
        let name = pos2(card.center().x, card.bottom() - 30.0);
        let (methods, _) = run_sound_library(name, true);
        assert!(
            methods.iter().any(|m| m == "addSound"),
            "clicking the card must still add the sound, got {methods:?}"
        );
    }

    /// The first 160px sound card, recovered from the interactive rects the library registered.
    /// Every card is registered as a `Sense::click()` widget the size of `.library-item`.
    fn first_sound_card(rects: &[Rect]) -> Option<Rect> {
        rects
            .iter()
            .copied()
            .filter(|r| (r.width() - ITEM_SIZE).abs() < 0.5 && (r.height() - ITEM_SIZE).abs() < 0.5)
            .min_by(|a, b| {
                a.top()
                    .total_cmp(&b.top())
                    .then(a.left().total_cmp(&b.left()))
            })
    }

    #[test]
    fn credits_wrap_across_multiple_lines() {
        let ctx = egui::Context::default();
        Theme::default().install(&ctx);
        let credits = vec![
            Credit {
                name: "VeryLongAuthorNameOne".into(),
                link: Some("https://example.com/1".into()),
            },
            Credit {
                name: "VeryLongAuthorNameTwo".into(),
                link: Some("https://example.com/2".into()),
            },
            Credit {
                name: "VeryLongAuthorNameThree".into(),
                link: None,
            },
        ];
        ctx.run_ui(Default::default(), |ui| {
            let layout = layout_credits(ui.ctx(), &credits, FEATURED_LINKS_WIDTH);
            assert!(
                layout.lines >= 2,
                "expected multi-line credit wrapping, got {} lines",
                layout.lines
            );
            let credit_tokens = layout
                .tokens
                .iter()
                .filter(|t| t.credit_index.is_some())
                .count();
            assert_eq!(credit_tokens, 3);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn tag_bar_stays_single_row_when_all_tags_fit() {
        let widths = [52.0, 86.0, 74.0, 84.0, 78.0, 68.0];
        let (positions, rows) = layout_tag_rows(&widths, 1000.0);
        assert_eq!(rows, 1);
        assert_eq!(positions.len(), widths.len());
        assert!(positions.iter().all(|(row, _)| *row == 0));
        assert_eq!(positions[0].1, 0.0);
        assert_eq!(positions[1].1, 52.0 + TAG_GAP_X);
    }

    #[test]
    fn tag_layout_identifies_rows_beyond_the_visible_first_row() {
        // Simulates 1024px viewport with 10 verbose German sprite tags (~900px total > ~760px available).
        let widths = [62.0, 68.0, 96.0, 88.0, 98.0, 80.0, 76.0, 84.0, 92.0, 114.0];
        let (positions, rows) = layout_tag_rows(&widths, 760.0);
        assert_eq!(positions.len(), widths.len());
        assert!(rows >= 2, "expected multi-row wrap, got {rows}");
        assert!(positions.last().unwrap().0 >= 1);
        for ((row, x), &w) in positions.iter().zip(&widths) {
            assert!(
                *x + w <= 760.01,
                "tag on row {row} at x={x} w={w} overflowed 760px"
            );
        }
    }
}
