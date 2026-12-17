//! コスチューム一覧。見た目は scratch-gui の asset-panel/selector に合わせる。

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use egui::load::SizedTexture;
use egui::{
    CursorIcon, ImageSource, Rect, Response, Sense, Stroke, TextureHandle, TextureOptions, Ui,
    Vec2, pos2, vec2,
};
use ez_core::Costume;
use ez_render::CostumeFormat;
use rw_gui::target_pane::selector_item::{self, ItemOptions};
use rw_theme::Theme;

use crate::archive::Assets;

/// `selector.css` の `.list-item`: 80x80、上下 8px。
const TILE_SIZE: f32 = 80.0;
const NARROW_TILE_WIDTH: f32 = 64.0;
const TILE_MARGIN_Y: f32 = 8.0;
const TILE_STRIDE: f32 = TILE_SIZE + TILE_MARGIN_Y * 2.0;
const THUMBNAIL_SIDE: u32 = 64;
const THUMBNAIL_BUDGET_SECONDS: f64 = 0.004;
const MAX_THUMBNAILS: usize = 512;
const MAIN_BUTTON: f32 = 44.0;
const MORE_BUTTON: f32 = 36.0;
const NEW_BUTTONS_PADDING: f32 = 12.0;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn now_seconds() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn now_seconds() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |clock| clock.now() / 1000.0)
}

pub(crate) fn unpremultiply(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(px[3]);
        if alpha == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if alpha != 255 {
            for channel in &mut px[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

pub(crate) fn costume_format(file: &str, bytes: &[u8]) -> CostumeFormat {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return CostumeFormat::Png;
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        return CostumeFormat::Jpeg;
    }
    let head_len = bytes.len().min(256);
    if bytes[..head_len]
        .windows(4)
        .any(|part| part.eq_ignore_ascii_case(b"<svg"))
    {
        return CostumeFormat::Svg;
    }
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".svg") {
        CostumeFormat::Svg
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        CostumeFormat::Jpeg
    } else {
        CostumeFormat::Png
    }
}

pub(crate) fn format_extension(format: CostumeFormat) -> &'static str {
    match format {
        CostumeFormat::Svg => "svg",
        CostumeFormat::Png => "png",
        CostumeFormat::Jpeg => "jpg",
    }
}

enum Thumb {
    Ready(TextureHandle),
    Failed,
}

/// 縮小版の生成を時間 budget つきで行う cache。原本は毎フレーム decode しない。
#[derive(Default)]
pub struct CostumeThumbnails {
    thumbnails: HashMap<String, Thumb>,
    thumbnail_hold: HashMap<String, (String, f64)>,
}

impl CostumeThumbnails {
    pub fn clear(&mut self) {
        self.thumbnails.clear();
        self.thumbnail_hold.clear();
    }

    /// 編集で素材が入れ替わった直後は、古い絵を短時間だけ表示してちらつきを避ける。
    pub fn defer(&mut self, before: &str, after: &str) {
        if before == after {
            return;
        }
        let origin = self
            .thumbnail_hold
            .get(before)
            .map_or_else(|| before.to_owned(), |(origin, _)| origin.clone());
        if self.thumbnail_hold.len() >= MAX_THUMBNAILS {
            self.thumbnail_hold.clear();
        }
        self.thumbnail_hold
            .insert(after.to_owned(), (origin, now_seconds() + 0.2));
    }

    fn texture(
        &mut self,
        ctx: &egui::Context,
        file: &str,
        bytes: Arc<[u8]>,
        format: CostumeFormat,
        options: &resvg::usvg::Options,
        deadline: f64,
    ) -> Option<TextureHandle> {
        if let Some((origin, until)) = self.thumbnail_hold.get(file).cloned() {
            let now = now_seconds();
            if now < until {
                let texture = match self.thumbnails.get(&origin) {
                    Some(Thumb::Ready(texture)) => Some(texture.clone()),
                    _ => None,
                };
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    (until - now).max(0.01),
                ));
                return texture;
            }
            self.thumbnail_hold.remove(file);
        }
        if let Some(thumb) = self.thumbnails.get(file) {
            return match thumb {
                Thumb::Ready(texture) => Some(texture.clone()),
                Thumb::Failed => None,
            };
        }
        if now_seconds() > deadline {
            return None;
        }
        let thumb = match ez_render::costume_preview(bytes, format, THUMBNAIL_SIDE, options) {
            Some(mut image) => {
                unpremultiply(&mut image.pixels);
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.pixels,
                );
                let texture = ctx.load_texture(
                    format!("costume-thumb/{file}"),
                    color,
                    TextureOptions::LINEAR,
                );
                Thumb::Ready(texture)
            }
            None => Thumb::Failed,
        };
        if self.thumbnails.len() >= MAX_THUMBNAILS {
            self.thumbnails.clear();
        }
        let ready = match &thumb {
            Thumb::Ready(texture) => Some(texture.clone()),
            Thumb::Failed => None,
        };
        self.thumbnails.insert(file.to_owned(), thumb);
        ctx.request_repaint();
        ready
    }
}

/// 一覧に出す行。グループは実際の順序でばらばらでも、最初の位置へ集めて表示する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayRow {
    Item {
        index: usize,
        group: Option<String>,
    },
    Group {
        name: String,
        members: Vec<usize>,
        open: bool,
    },
}

impl DisplayRow {
    pub fn item_index(&self) -> Option<usize> {
        match self {
            Self::Item { index, .. } => Some(*index),
            Self::Group { .. } => None,
        }
    }
}

/// 検索と折りたたみを反映した表示順を作る。描画ではなく計算だけをここへ置く。
pub fn display_rows(
    costumes: &[Costume],
    visible: &[usize],
    closed_groups: &HashSet<String>,
    query: &str,
) -> Vec<DisplayRow> {
    let query = query.to_lowercase();
    let matches =
        |index: usize| query.is_empty() || costumes[index].name.to_lowercase().contains(&query);
    let mut rows = Vec::new();
    let mut emitted_groups = HashSet::new();
    for &index in visible {
        let Some(group) = costumes[index].group.as_deref() else {
            if matches(index) {
                rows.push(DisplayRow::Item { index, group: None });
            }
            continue;
        };
        if !emitted_groups.insert(group.to_owned()) {
            continue;
        }
        let members: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|&member| costumes[member].group.as_deref() == Some(group) && matches(member))
            .collect();
        if members.is_empty() {
            continue;
        }
        let open = !closed_groups.contains(group);
        rows.push(DisplayRow::Group {
            name: group.to_owned(),
            members: members.clone(),
            open,
        });
        if open {
            rows.extend(members.into_iter().map(|index| DisplayRow::Item {
                index,
                group: Some(group.to_owned()),
            }));
        }
    }
    rows
}

/// 表示順に並んだコスチュームの添字。グループの見出しは含まない。
pub fn item_order(rows: &[DisplayRow]) -> Vec<usize> {
    rows.iter().filter_map(DisplayRow::item_index).collect()
}

/// `order` の `insertion` へ、`moving` の項目を元の相対順のまま入れる。
/// `insertion` は移動前の位置で数え、移動分を除いた配列へはその分だけ手前へ直す。
pub fn move_items(order: &[usize], moving: &BTreeSet<usize>, insertion: usize) -> Vec<usize> {
    let moving_items: Vec<usize> = order
        .iter()
        .copied()
        .filter(|index| moving.contains(index))
        .collect();
    if moving_items.is_empty() {
        return order.to_owned();
    }
    let insertion = insertion.min(order.len());
    let before_insertion = order
        .iter()
        .take(insertion)
        .filter(|index| moving.contains(index))
        .count();
    let target = insertion - before_insertion;
    let mut remaining: Vec<usize> = order
        .iter()
        .copied()
        .filter(|index| !moving.contains(index))
        .collect();
    let target = target.min(remaining.len());
    remaining.splice(target..target, moving_items);
    remaining
}

fn digit_run(chars: &[char], start: usize) -> (usize, String) {
    let mut end = start;
    while end < chars.len() && chars[end].is_ascii_digit() {
        end += 1;
    }
    (end, chars[start..end].iter().collect())
}

/// 数字の並びは数として比べる名前順。`item2` は `item10` より前。
pub fn natural_name_compare(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let (mut ai, mut bi) = (0, 0);
    let mut digit_tie = Ordering::Equal;
    while ai < a.len() && bi < b.len() {
        if a[ai].is_ascii_digit() && b[bi].is_ascii_digit() {
            let (aend, arun) = digit_run(&a, ai);
            let (bend, brun) = digit_run(&b, bi);
            let anum = arun.trim_start_matches('0');
            let bnum = brun.trim_start_matches('0');
            let anum = if anum.is_empty() { "0" } else { anum };
            let bnum = if bnum.is_empty() { "0" } else { bnum };
            let order = anum.len().cmp(&bnum.len()).then_with(|| anum.cmp(bnum));
            if order != Ordering::Equal {
                return order;
            }
            if digit_tie == Ordering::Equal {
                digit_tie = arun.len().cmp(&brun.len());
            }
            ai = aend;
            bi = bend;
        } else {
            let order = a[ai].cmp(&b[bi]);
            if order != Ordering::Equal {
                return order;
            }
            ai += 1;
            bi += 1;
        }
    }
    a.len()
        .cmp(&b.len())
        .then(digit_tie)
        .then_with(|| a.cmp(&b))
}

/// 名前順に並ぶ添字。同じ名前では元の順を保つ。
pub fn name_sorted_indices(names: &[String]) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..names.len()).collect();
    indices.sort_by(|&a, &b| natural_name_compare(&names[a], &names[b]).then_with(|| a.cmp(&b)));
    indices
}

fn unique_in_used(base: &str, used: &HashSet<String>) -> String {
    let base = if base.trim().is_empty() {
        "costume"
    } else {
        base.trim()
    };
    if !used.contains(base) {
        return base.to_owned();
    }
    for number in 2.. {
        let candidate = format!("{base}{number}");
        if !used.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// 一括改名の連番。選んでいない名前を使わず、選んだ中でも重ねない。
pub fn numbered_batch_names(
    names: &[String],
    selected: &BTreeSet<usize>,
    prefix: &str,
) -> Vec<(usize, String)> {
    let prefix = if prefix.trim().is_empty() {
        "costume"
    } else {
        prefix.trim()
    };
    let mut used: HashSet<String> = names
        .iter()
        .enumerate()
        .filter(|(index, _)| !selected.contains(index))
        .map(|(_, name)| name.clone())
        .collect();
    let mut out = Vec::new();
    let mut number = 1usize;
    for &index in selected {
        loop {
            let candidate = format!("{prefix}{number}");
            number += 1;
            if used.insert(candidate.clone()) {
                out.push((index, candidate));
                break;
            }
        }
    }
    out
}

/// 検索と置換の一括改名。空や重複は既存の連番ルールで避ける。
pub fn replaced_batch_names(
    names: &[String],
    selected: &BTreeSet<usize>,
    find: &str,
    replace: &str,
) -> Vec<(usize, String)> {
    let mut used: HashSet<String> = names
        .iter()
        .enumerate()
        .filter(|(index, _)| !selected.contains(index))
        .map(|(_, name)| name.clone())
        .collect();
    let mut out = Vec::new();
    for &index in selected {
        let original = &names[index];
        let base = if find.is_empty() {
            original.clone()
        } else {
            original.replace(find, replace)
        };
        let candidate = unique_in_used(&base, &used);
        used.insert(candidate.clone());
        out.push((index, candidate));
    }
    out
}

/// 既存と重ならないグループ名。
pub fn new_group_name(groups: &HashSet<String>) -> String {
    if !groups.contains("Group") {
        return "Group".into();
    }
    for number in 2.. {
        let candidate = format!("Group{number}");
        if !groups.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

#[derive(Default)]
pub struct CostumeListState {
    pub search: String,
    pub reveal_selected: bool,
    pub selection: BTreeSet<usize>,
    pub anchor: Option<usize>,
    pub closed_groups: HashSet<String>,
    drag_from: Option<usize>,
    drag_target: Option<usize>,
}

impl CostumeListState {
    pub fn reset(&mut self) {
        self.search.clear();
        self.reveal_selected = false;
        self.selection.clear();
        self.anchor = None;
        self.closed_groups.clear();
        self.drag_from = None;
        self.drag_target = None;
    }
}

#[derive(Default)]
pub struct ListOutcome {
    pub selected: Option<usize>,
    pub upload: bool,
    pub paint: bool,
    pub duplicate: Option<usize>,
    pub export: Option<usize>,
    pub delete: Option<usize>,
    pub reorder: Option<(usize, usize)>,
}

fn costume_details(costume: &Costume) -> String {
    format!(
        "{} x {}",
        costume.size[0].ceil() as i64,
        costume.size[1].ceil() as i64
    )
}

fn thumbnail_source(texture: &TextureHandle) -> ImageSource<'static> {
    ImageSource::Texture(SizedTexture::from_handle(texture))
}

fn circle_button(
    ui: &mut Ui,
    rect: Rect,
    icon: ImageSource<'static>,
    tooltip: &str,
    theme: &Theme,
    main: bool,
) -> Response {
    let response = ui.interact(
        rect,
        egui::Id::unique(("costume-add-button", tooltip)),
        Sense::click(),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if response.hovered() {
        theme.extensions_primary
    } else if main {
        theme.looks_secondary
    } else {
        theme.looks_secondary_dark
    };
    if main {
        ui.painter().circle_filled(
            rect.center(),
            rect.width() * 0.5 + if response.hovered() { 6.0 } else { 4.0 },
            theme.looks_transparent,
        );
    }
    ui.painter()
        .circle_filled(rect.center(), rect.width() * 0.5, fill);
    let icon_side = if main { 28.0 } else { 20.0 };
    egui::Image::new(icon).paint_at(
        ui,
        Rect::from_center_size(rect.center(), Vec2::splat(icon_side)),
    );
    response.on_hover_text(tooltip)
}

fn paint_add_menu(
    ui: &mut Ui,
    rect: Rect,
    selected: Option<usize>,
    theme: &Theme,
    outcome: &mut ListOutcome,
) {
    let main_rect = Rect::from_center_size(
        pos2(
            rect.center().x,
            rect.bottom() - NEW_BUTTONS_PADDING - MAIN_BUTTON * 0.5,
        ),
        Vec2::splat(MAIN_BUTTON),
    );
    let paint_rect = Rect::from_center_size(
        pos2(main_rect.center().x, main_rect.top() - MORE_BUTTON * 0.5),
        Vec2::splat(MORE_BUTTON),
    );
    let upload_rect = Rect::from_center_size(
        pos2(main_rect.center().x, paint_rect.top() - MORE_BUTTON),
        Vec2::splat(MORE_BUTTON),
    );
    let duplicate_rect = Rect::from_center_size(
        pos2(main_rect.center().x, upload_rect.top() - MORE_BUTTON),
        Vec2::splat(MORE_BUTTON),
    );
    let pointer = ui.ctx().pointer_hover_pos();
    let drawer_rect = Rect::from_min_max(
        pos2(duplicate_rect.left(), duplicate_rect.top()),
        pos2(upload_rect.right(), main_rect.top() + MAIN_BUTTON * 0.5),
    );
    let open_id = egui::Id::unique("costume-add-menu-open");
    let was_open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(open_id))
        .unwrap_or(false);
    let open = pointer.is_some_and(|pos| main_rect.contains(pos))
        || (was_open && pointer.is_some_and(|pos| drawer_rect.contains(pos)));
    ui.ctx().data_mut(|data| data.insert_temp(open_id, open));
    if open {
        ui.painter().rect_filled(
            Rect::from_min_max(
                duplicate_rect.min,
                pos2(duplicate_rect.right(), main_rect.center().y),
            ),
            egui::CornerRadius {
                nw: 18,
                ne: 18,
                sw: 0,
                se: 0,
            },
            theme.looks_secondary_dark,
        );
        if circle_button(
            ui,
            duplicate_rect,
            rw_theme::gui_asset!("components/action-menu/icon--duplicate.svg"),
            "Duplicate Costume",
            theme,
            false,
        )
        .clicked()
            && let Some(index) = selected
        {
            outcome.duplicate = Some(index);
        }
        if circle_button(
            ui,
            upload_rect,
            rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
            "Upload Costume",
            theme,
            false,
        )
        .clicked()
        {
            outcome.upload = true;
        }
        if circle_button(
            ui,
            paint_rect,
            rw_theme::gui_asset!("components/action-menu/icon--paint.svg"),
            "Paint",
            theme,
            false,
        )
        .clicked()
        {
            outcome.paint = true;
        }
    }
    if circle_button(
        ui,
        main_rect,
        rw_theme::gui_asset!("components/asset-panel/icon--add-costume-lib.svg"),
        "Add Costume",
        theme,
        true,
    )
    .clicked()
    {
        outcome.upload = true;
    }
}

/// セレクタ列を描く。タイル自体は rw-gui の sprite-selector-item 移植を使う。
pub fn show(
    ui: &mut Ui,
    state: &mut CostumeListState,
    thumbnails: &mut CostumeThumbnails,
    costumes: &[Costume],
    assets: &Assets,
    visible: &[usize],
    selected: Option<usize>,
    theme: &Theme,
) -> ListOutcome {
    let mut outcome = ListOutcome::default();
    let rect = ui.max_rect();
    if rect.width() < 20.0 || rect.height() < 20.0 {
        return outcome;
    }
    ui.painter().rect_filled(rect, 0.0, theme.ui_tertiary);

    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("costume-search")
            .max_rect(Rect::from_min_max(
                rect.min,
                pos2(rect.right(), rect.top() + 34.0),
            )),
        |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                let width = (rect.width() - 18.0).max(30.0);
                ui.add_sized(
                    vec2(width, 24.0),
                    egui::TextEdit::singleline(&mut state.search).hint_text("Search"),
                );
            });
        },
    );
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.top() + 34.0),
            pos2(rect.right(), rect.top() + 34.0),
        ],
        Stroke::new(1.0, theme.ui_black_transparent),
    );

    let query = state.search.to_lowercase();
    let filtered: Vec<usize> = visible
        .iter()
        .copied()
        .filter(|&index| query.is_empty() || costumes[index].name.to_lowercase().contains(&query))
        .collect();

    let scroll_rect = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 35.0),
        pos2(rect.right(), rect.bottom()),
    );
    let narrow = rect.width() <= rw_gui::asset_list::NARROW_WIDTH + 1.0;
    let tile_width = if narrow { NARROW_TILE_WIDTH } else { TILE_SIZE };
    let options = rw_paint::paint_svg_options();
    let deadline = now_seconds() + THUMBNAIL_BUDGET_SECONDS;
    let item_count = filtered.len();
    // 最後のタイルが追加ボタンの下に隠れないよう、upstream の `list-area:after` に相当する空行を足す。
    let virtual_rows = item_count + 1;

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("costume-list")
        .auto_shrink([false, false]);
    if state.reveal_selected {
        if let Some(row) =
            selected.and_then(|index| filtered.iter().position(|&item| item == index))
        {
            let visible_height = (scroll_rect.height() - TILE_STRIDE).max(0.0);
            let offset = (row as f32 * TILE_STRIDE - visible_height * 0.5).max(0.0);
            scroll = scroll.vertical_scroll_offset(offset);
        }
        state.reveal_selected = false;
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        scroll.show_rows(ui, TILE_STRIDE, virtual_rows, |ui, range| {
            let painter = ui.painter().with_clip_rect(scroll_rect);
            for row in range {
                if row >= item_count {
                    ui.allocate_exact_size(vec2(ui.available_width(), TILE_STRIDE), Sense::hover());
                    continue;
                }
                let index = filtered[row];
                let costume = &costumes[index];
                let (row_rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), TILE_STRIDE), Sense::hover());
                let tile_rect = Rect::from_center_size(
                    pos2(
                        row_rect.center().x,
                        row_rect.top() + TILE_MARGIN_Y + TILE_SIZE * 0.5,
                    ),
                    vec2(tile_width, TILE_SIZE),
                );
                let bytes = assets
                    .get(&costume.file)
                    .cloned()
                    .unwrap_or_else(|| Arc::from(Vec::<u8>::new().into_boxed_slice()));
                let format = costume_format(&costume.file, &bytes);
                let thumbnail = thumbnails
                    .texture(ui.ctx(), &costume.file, bytes, format, &options, deadline)
                    .as_ref()
                    .map(thumbnail_source);
                let details = costume_details(costume);
                let item_options = ItemOptions {
                    name: &costume.name,
                    details: Some(&details),
                    number: Some(index + 1),
                    selected: selected == Some(index),
                    show_delete: visible.len() > 1,
                    thumbnail,
                    placeholder: None,
                    has_preview: true,
                    background_tint: None,
                    collage: None,
                    thumbnail_backdrop: None,
                    thumbnail_checkerboard: true,
                    hover_fill: None,
                    pane_background: Some(theme.ui_tertiary),
                };
                let item_id = egui::Id::unique(("costume-tile", index, &costume.file));
                let item =
                    selector_item::draw(ui, &painter, tile_rect, item_id, &item_options, theme);

                if item.response.drag_started() {
                    state.drag_from = Some(index);
                    state.drag_target = Some(index);
                }
                if state.drag_from.is_some() && item.response.hovered() {
                    state.drag_target = Some(index);
                }
                if item.response.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                }
                if item.response.drag_stopped()
                    && let (Some(from), Some(to)) = (state.drag_from, state.drag_target)
                {
                    outcome.reorder = Some((from, to));
                    state.drag_from = None;
                    state.drag_target = None;
                }
                if item.response.clicked() {
                    outcome.selected = Some(index);
                }
                if item.delete_clicked {
                    outcome.delete = Some(index);
                }
                item.response.context_menu(|ui| {
                    if ui.button("duplicate").clicked() {
                        outcome.duplicate = Some(index);
                        ui.close();
                    }
                    if ui.button("export").clicked() {
                        outcome.export = Some(index);
                        ui.close();
                    }
                    if visible.len() > 1 && ui.button("delete").clicked() {
                        outcome.delete = Some(index);
                        ui.close();
                    }
                });
            }
        });
    });

    paint_add_menu(ui, rect, selected, theme, &mut outcome);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn display_rows_collects_group_members_at_first_group_row() {
        let costumes = vec![
            Costume {
                name: "a".into(),
                file: "a".into(),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
                group: Some("g".into()),
            },
            Costume {
                name: "b".into(),
                file: "b".into(),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
                group: None,
            },
            Costume {
                name: "c".into(),
                file: "c".into(),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
                group: Some("g".into()),
            },
        ];
        let rows = display_rows(&costumes, &[0, 1, 2], &HashSet::new(), "");
        assert_eq!(
            rows,
            vec![
                DisplayRow::Group {
                    name: "g".into(),
                    members: vec![0, 2],
                    open: true,
                },
                DisplayRow::Item {
                    index: 0,
                    group: Some("g".into()),
                },
                DisplayRow::Item {
                    index: 2,
                    group: Some("g".into()),
                },
                DisplayRow::Item {
                    index: 1,
                    group: None,
                },
            ]
        );
        assert_eq!(item_order(&rows), vec![0, 2, 1]);

        let closed = HashSet::from(["g".to_owned()]);
        let rows = display_rows(&costumes, &[0, 1, 2], &closed, "");
        assert_eq!(item_order(&rows), vec![1]);
    }

    #[test]
    fn move_items_keeps_moving_items_together_in_display_order() {
        let order = vec![0, 1, 2, 3, 4];
        let moving = BTreeSet::from([1, 3]);
        assert_eq!(move_items(&order, &moving, 4), vec![0, 2, 1, 3, 4]);
        assert_eq!(move_items(&order, &moving, 0), vec![1, 3, 0, 2, 4]);
        assert_eq!(move_items(&order, &moving, 5), vec![0, 2, 4, 1, 3]);
    }

    #[test]
    fn natural_name_order_compares_number_runs_as_numbers() {
        let mut values = names(&["item10", "item2", "item1a", "item1"]);
        let indices = name_sorted_indices(&values);
        values.sort_by(|a, b| natural_name_compare(a, b));
        assert_eq!(values, names(&["item1", "item1a", "item2", "item10"]));
        assert_eq!(indices, vec![3, 2, 1, 0]);
    }

    #[test]
    fn batch_numbering_and_replacement_avoid_unselected_names() {
        let all = names(&["a", "costume1", "b", "costume2"]);
        let selected = BTreeSet::from([0, 2]);
        assert_eq!(
            numbered_batch_names(&all, &selected, "costume"),
            vec![(0, "costume3".into()), (2, "costume4".into())]
        );
        assert_eq!(
            replaced_batch_names(&all, &selected, "a", "costume1"),
            vec![(0, "costume12".into()), (2, "b".into())]
        );
    }
}
