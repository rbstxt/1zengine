//! コスチューム一覧。見た目は scratch-gui の asset-panel/selector に合わせる。

use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::{Arc, mpsc},
};

use egui::load::SizedTexture;
use egui::{
    CursorIcon, ImageSource, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions,
    Ui, Vec2, pos2, vec2,
};
use ez_core::Costume;
use ez_render::CostumeFormat;
use rw_gui::target_pane::{
    ContextMenuItem,
    action_menu::{self, ActionMenuClick, TooltipPlace},
    open_context_menu,
    selector_item::{self, ItemOptions},
    show_context_menu_local,
};
use rw_theme::Theme;

use crate::archive::Assets;

/// `selector.css` の `.list-item`: 80x80、上下 8px。
const TILE_SIZE: f32 = 80.0;
const NARROW_TILE_WIDTH: f32 = 64.0;
const TILE_MARGIN_Y: f32 = 8.0;
const TILE_STRIDE: f32 = TILE_SIZE + TILE_MARGIN_Y * 2.0;
const THUMBNAIL_SIDE: u32 = 64;
/// これより大きい SVG は wasm では先に小さい絵を作る（1枚でフレームを止めないため）。
const HEAVY_SVG_BYTES: usize = 256 * 1024;
const SMALL_THUMBNAIL_SIDE: u32 = 16;
const THUMBNAIL_BUDGET_SECONDS: f64 = 0.004;
const MAX_THUMBNAILS: usize = 512;
const MAX_THUMB_THREADS: usize = 2;
const SEARCH_MARGIN: f32 = 6.0;
/// 本家の入力欄（高さ32px）と上下の余白。
const SEARCH_HEIGHT: f32 = 32.0 + SEARCH_MARGIN * 2.0;
const MAIN_BUTTON: f32 = 44.0;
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

struct ThumbJob {
    file: String,
    bytes: Arc<[u8]>,
    format: CostumeFormat,
}

/// 縮小版の cache。ネイティブでは生成を別スレッドへ出すため、
/// 1枚の decode がフレームを止めない。用意できるまでは空の枠になる。
/// wasm ではスレッドを使えないため、時間 budget の中だけで同期生成する。
#[derive(Default)]
pub struct CostumeThumbnails {
    thumbnails: HashMap<String, Thumb>,
    thumbnail_hold: HashMap<String, (String, f64)>,
    pending: HashSet<String>,
    queue: VecDeque<ThumbJob>,
    in_flight: usize,
    thumb_sender: Option<mpsc::Sender<(String, Option<ez_render::FrameRgba>)>>,
    thumb_receiver: Option<mpsc::Receiver<(String, Option<ez_render::FrameRgba>)>>,
}

impl CostumeThumbnails {
    pub fn clear(&mut self) {
        self.thumbnails.clear();
        self.thumbnail_hold.clear();
        self.pending.clear();
        self.queue.clear();
        self.in_flight = 0;
    }

    fn intern(
        &mut self,
        ctx: &egui::Context,
        file: &str,
        decoded: Option<ez_render::FrameRgba>,
    ) -> Option<TextureHandle> {
        let thumb = match decoded {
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

    /// 別スレッドの結果を取り込み、空いた枠へ次の仕事を出す。
    fn poll_thumbnails(&mut self, ctx: &egui::Context) {
        let mut results = Vec::new();
        if let Some(receiver) = &self.thumb_receiver {
            while let Ok(result) = receiver.try_recv() {
                results.push(result);
            }
        }
        for (file, decoded) in results {
            self.pending.remove(&file);
            self.in_flight = self.in_flight.saturating_sub(1);
            self.intern(ctx, &file, decoded);
        }
        self.start_thumbs();
    }

    fn start_thumbs(&mut self) {
        while self.in_flight < MAX_THUMB_THREADS
            && let Some(job) = self.queue.pop_front()
        {
            if self.thumb_receiver.is_none() {
                let (sender, receiver) = mpsc::channel();
                self.thumb_sender = Some(sender);
                self.thumb_receiver = Some(receiver);
            }
            let Some(sender) = self.thumb_sender.clone() else {
                break;
            };
            self.in_flight += 1;
            std::thread::spawn(move || {
                let options = rw_paint::paint_svg_options();
                let decoded =
                    ez_render::costume_preview(job.bytes, job.format, THUMBNAIL_SIDE, &options);
                let _ = sender.send((job.file, decoded));
            });
        }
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
        self.poll_thumbnails(ctx);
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
        if cfg!(target_arch = "wasm32") {
            // wasm では別スレッドにできないため、budget を過ぎていたら空の枠でよい。
            if now_seconds() > deadline {
                return None;
            }
            // 重い SVG は低い解像度で先に作り、タイルが空のまま止まらないようにする。
            let side = if format == CostumeFormat::Svg && bytes.len() > HEAVY_SVG_BYTES {
                SMALL_THUMBNAIL_SIDE
            } else {
                THUMBNAIL_SIDE
            };
            let decoded = ez_render::costume_preview(bytes, format, side, options);
            self.intern(ctx, file, decoded)
        } else {
            if self.pending.contains(file) || self.pending.len() >= MAX_THUMBNAILS {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                return None;
            }
            self.pending.insert(file.to_owned());
            self.queue.push_back(ThumbJob {
                file: file.to_owned(),
                bytes,
                format,
            });
            self.start_thumbs();
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            None
        }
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

/// 検索と折りたたみを反映した表示順を作る。描画ではなく計算だけをここへ置く。
pub fn display_rows(
    costumes: &[Costume],
    visible: &[usize],
    closed_groups: &HashSet<String>,
    query: &str,
) -> Vec<DisplayRow> {
    let query = query.to_lowercase();
    let matches = |index: usize| {
        query.is_empty()
            || costumes[index].name.to_lowercase().contains(&query)
            || costumes[index].file.to_lowercase().contains(&query)
            || costume_details(&costumes[index])
                .to_lowercase()
                .contains(&query)
    };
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
/// 開いたグループのメンバーは直後の行に現れるため、見出しからは重ねない。
pub fn item_order(rows: &[DisplayRow]) -> Vec<usize> {
    let mut order = Vec::new();
    for row in rows {
        match row {
            DisplayRow::Item { index, .. } => order.push(*index),
            DisplayRow::Group { members, open, .. } => {
                if !*open {
                    order.extend(members.iter().copied());
                }
            }
        }
    }
    order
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
    let remaining: Vec<usize> = order
        .iter()
        .copied()
        .filter(|index| !moving.contains(index))
        .collect();
    let target = target.min(remaining.len());
    let mut next = Vec::with_capacity(order.len());
    next.extend_from_slice(&remaining[..target]);
    next.extend(moving_items);
    next.extend_from_slice(&remaining[target..]);
    next
}

/// 戻す・やり直しで並びが変わっても、選択は同じコスチューム（名前と file）を追う。
/// 名前か file が変わっただけのものは同じ番号で追い、なくなったものは外す。
pub fn remap_selection(
    before: &[(String, String)],
    selection: &BTreeSet<usize>,
    after: &[(String, String)],
) -> BTreeSet<usize> {
    let mut claimed = HashSet::new();
    let mut out = BTreeSet::new();
    for &index in selection {
        let Some(key) = before.get(index) else {
            continue;
        };
        let exact = after
            .iter()
            .enumerate()
            .find(|(position, candidate)| !claimed.contains(position) && *candidate == key)
            .map(|(position, _)| position);
        let position = exact.or_else(|| {
            (index < after.len()
                && !claimed.contains(&index)
                && (after[index].0 == key.0 || after[index].1 == key.1))
                .then_some(index)
        });
        if let Some(position) = position {
            claimed.insert(position);
            out.insert(position);
        }
    }
    out
}

/// 単一の選択を [`remap_selection`] と同じ規則で写す。
pub fn remap_index(
    before: &[(String, String)],
    index: Option<usize>,
    after: &[(String, String)],
) -> Option<usize> {
    let index = index?;
    remap_selection(before, &BTreeSet::from([index]), after)
        .into_iter()
        .next()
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
    if find.is_empty() {
        return selected
            .iter()
            .filter_map(|&index| names.get(index).map(|name| (index, name.clone())))
            .collect();
    }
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
    drag_moving: Option<BTreeSet<usize>>,
    drag_insertion: Option<usize>,
    rubber_start: Option<Pos2>,
    rubber_current: Option<Pos2>,
    rubber_base: BTreeSet<usize>,
    scroll_offset: f32,
    scroll_target: Option<f32>,
    keys_active: bool,
}

impl CostumeListState {
    pub fn reset(&mut self) {
        self.search.clear();
        self.reveal_selected = false;
        self.selection.clear();
        self.anchor = None;
        self.closed_groups.clear();
        self.drag_moving = None;
        self.drag_insertion = None;
        self.rubber_start = None;
        self.rubber_current = None;
        self.rubber_base.clear();
        self.scroll_offset = 0.0;
        self.scroll_target = None;
        self.keys_active = false;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderRequest {
    pub moving: BTreeSet<usize>,
    pub insertion: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveCommand {
    Step(isize),
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveRequest {
    pub moving: BTreeSet<usize>,
    pub command: MoveCommand,
}

#[derive(Default)]
pub struct ListOutcome {
    pub selected: Option<usize>,
    pub upload: bool,
    pub paint: bool,
    pub duplicate: Option<usize>,
    pub export: Option<usize>,
    pub delete: Option<usize>,
    pub reorder: Option<ReorderRequest>,
    pub move_request: Option<MoveRequest>,
    pub group_selection: bool,
    pub ungroup_selection: bool,
    pub rename_selection: bool,
    pub rename_group: Option<String>,
    pub ungroup_group: Option<String>,
    pub sort_by_name: bool,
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
    // 1zengineにはライブラリとSurpriseがない。本家の先頭ボタンの代わりに、
    // 実装済みのUploadを主ボタンへ置く。
    let more = [
        (
            "Paint",
            rw_theme::gui_asset!("components/action-menu/icon--paint.svg"),
        ),
        (
            "Duplicate Costume",
            rw_theme::gui_asset!("components/action-menu/icon--duplicate.svg"),
        ),
    ];
    let place = if rw_i18n::is_rtl() {
        TooltipPlace::Left
    } else {
        TooltipPlace::Right
    };
    match action_menu::show_visual(
        ui,
        egui::Id::unique("costume-add-menu"),
        main_rect,
        "Upload Costume",
        rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
        more.len(),
        |index| more[index].0,
        |index| more[index].1.clone(),
        place,
        theme,
    ) {
        Some(ActionMenuClick::Main) => outcome.upload = true,
        Some(ActionMenuClick::More(0)) => outcome.paint = true,
        Some(ActionMenuClick::More(1)) => {
            if let Some(index) = selected {
                outcome.duplicate = Some(index);
            }
        }
        Some(ActionMenuClick::More(_)) | None => {}
    }
}

fn range_selection(order: &[usize], anchor: usize, target: usize) -> BTreeSet<usize> {
    let Some(a) = order.iter().position(|&index| index == anchor) else {
        return BTreeSet::from([target]);
    };
    let Some(b) = order.iter().position(|&index| index == target) else {
        return BTreeSet::from([target]);
    };
    order[a.min(b)..=a.max(b)].iter().copied().collect()
}

fn affected_indices(selection: &BTreeSet<usize>, index: usize) -> BTreeSet<usize> {
    if selection.contains(&index) {
        selection.clone()
    } else {
        BTreeSet::from([index])
    }
}

fn insertion_for_row(
    rows: &[DisplayRow],
    order: &[usize],
    row_index: usize,
    after: bool,
) -> Option<usize> {
    match rows.get(row_index)? {
        DisplayRow::Item { index, .. } => order
            .iter()
            .position(|item| item == index)
            .map(|position| position + usize::from(after)),
        DisplayRow::Group { members, .. } => {
            let anchor = if after {
                members.last()
            } else {
                members.first()
            }?;
            order
                .iter()
                .position(|item| item == anchor)
                .map(|position| position + usize::from(after))
        }
    }
}

fn tile_rect_for_row(
    scroll_rect: Rect,
    row_index: usize,
    scroll_offset: f32,
    tile_width: f32,
) -> Rect {
    let row_top = scroll_rect.top() + row_index as f32 * TILE_STRIDE - scroll_offset;
    Rect::from_center_size(
        pos2(
            scroll_rect.center().x,
            row_top + TILE_MARGIN_Y + TILE_SIZE * 0.5,
        ),
        vec2(tile_width, TILE_SIZE),
    )
}

/// タイルの右クリックメニュー。選ばれた項目の名前を返す。
fn tile_menu(
    ui: &Ui,
    response: &egui::Response,
    tile: egui::Id,
    theme: &Theme,
    items: impl FnOnce() -> Vec<ContextMenuItem>,
) -> Option<String> {
    let id = tile.with("menu");
    if response.secondary_clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        open_context_menu(ui, id, pointer, items());
    }
    show_context_menu_local(ui, id, theme)
}

/// egui の `consume_key` は余分な Shift/Alt を無視するので、ここでは完全一致で消費する。
fn consume_exact_key(
    input: &mut egui::InputState,
    modifiers: egui::Modifiers,
    key: egui::Key,
) -> bool {
    let mut count = 0usize;
    input.events.retain(|event| {
        let matches = matches!(
            event,
            egui::Event::Key {
                key: event_key,
                modifiers: event_modifiers,
                pressed: true,
                ..
            } if *event_key == key && event_modifiers.matches_exact(modifiers)
        );
        count += usize::from(matches);
        !matches
    });
    count > 0
}

/// セレクタ列を描く。タイル自体は rw-gui の sprite-selector-item 移植を使う。
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    state: &mut CostumeListState,
    thumbnails: &mut CostumeThumbnails,
    costumes: &[Costume],
    assets: &Assets,
    visible: &[usize],
    selected: Option<usize>,
    theme: &Theme,
    keys_enabled: bool,
) -> ListOutcome {
    let mut outcome = ListOutcome::default();
    let rect = ui.max_rect();
    if rect.width() < 20.0 || rect.height() < 20.0 {
        return outcome;
    }
    ui.painter().rect_filled(rect, 0.0, theme.ui_tertiary);

    let search_rect = Rect::from_min_size(
        rect.min + vec2(SEARCH_MARGIN, SEARCH_MARGIN),
        vec2(
            (rect.width() - SEARCH_MARGIN * 2.0).max(30.0),
            SEARCH_HEIGHT - SEARCH_MARGIN * 2.0,
        ),
    );
    ui.put(
        search_rect,
        rw_theme::TextInput::singleline(&mut state.search, theme)
            .width(search_rect.width())
            .id(egui::Id::unique("costume-search"))
            .hint_text("Search"),
    );
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.top() + SEARCH_HEIGHT),
            pos2(rect.right(), rect.top() + SEARCH_HEIGHT),
        ],
        Stroke::new(1.0, theme.ui_black_transparent),
    );

    let rows = display_rows(costumes, visible, &state.closed_groups, &state.search);
    let order = item_order(&rows);
    let positions: HashMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(position, &index)| (index, position))
        .collect();
    let modifiers = ui.ctx().input(|input| input.modifiers);
    let text_editing = ui.ctx().text_edit_focused();
    // 一覧の独自ショートカットは、最後に一覧を選んだときだけにする。
    // 絵を編集中の Ctrl+A/Ctrl+G/Escape と取り合わないよう、使ったキーは消費する。
    if ui.ctx().input(|input| input.pointer.primary_pressed()) {
        state.keys_active = ui
            .ctx()
            .input(|input| input.pointer.interact_pos())
            .is_some_and(|pos| rect.contains(pos));
    }
    if keys_enabled && !text_editing && state.keys_active {
        ui.ctx().input_mut(|input| {
            if state.selection.len() > 1
                && consume_exact_key(input, egui::Modifiers::NONE, egui::Key::Escape)
            {
                let keep = selected
                    .filter(|index| state.selection.contains(index))
                    .or_else(|| state.selection.iter().next().copied());
                state.selection = keep.into_iter().collect();
                outcome.selected = keep;
            }
            if !order.is_empty() && consume_exact_key(input, egui::Modifiers::COMMAND, egui::Key::A)
            {
                state.selection = order.iter().copied().collect();
            }
            if !state.selection.is_empty()
                && consume_exact_key(input, egui::Modifiers::COMMAND, egui::Key::G)
            {
                outcome.group_selection = true;
            }
            if !state.selection.is_empty()
                && (consume_exact_key(input, egui::Modifiers::NONE, egui::Key::Delete)
                    || consume_exact_key(input, egui::Modifiers::NONE, egui::Key::Backspace))
            {
                outcome.delete = selected
                    .filter(|index| state.selection.contains(index))
                    .or_else(|| state.selection.iter().next().copied());
            }
            if !state.selection.is_empty() {
                let step = if consume_exact_key(input, egui::Modifiers::ALT, egui::Key::ArrowUp) {
                    Some(-1)
                } else if consume_exact_key(input, egui::Modifiers::ALT, egui::Key::ArrowDown) {
                    Some(1)
                } else {
                    None
                };
                if let Some(step) = step {
                    outcome.move_request = Some(MoveRequest {
                        moving: state.selection.clone(),
                        command: MoveCommand::Step(step),
                    });
                }
            }
        });
    }

    let scroll_rect = Rect::from_min_max(
        pos2(rect.left(), rect.top() + SEARCH_HEIGHT + 1.0),
        pos2(rect.right(), rect.bottom()),
    );
    let narrow = rect.width() <= rw_gui::asset_list::NARROW_WIDTH + 1.0;
    let tile_width = if narrow { NARROW_TILE_WIDTH } else { TILE_SIZE };
    let options = rw_paint::paint_svg_options();
    let deadline = now_seconds() + THUMBNAIL_BUDGET_SECONDS;
    let row_count = rows.len();
    // 最後のタイルが追加ボタンの下に隠れないよう、upstream の `list-area:after` に相当する空行を足す。
    let virtual_rows = row_count + 1;

    let background = ui.interact(
        scroll_rect,
        egui::Id::unique("costume-list-rubber-band"),
        Sense::drag(),
    );
    if background.drag_started()
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
    {
        state.rubber_start = Some(pointer);
        state.rubber_current = Some(pointer);
        state.rubber_base = state.selection.clone();
    }
    if background.dragged()
        && let (Some(start), Some(pointer)) = (state.rubber_start, ui.ctx().pointer_interact_pos())
    {
        state.rubber_current = Some(pointer);
        let band = Rect::from_two_pos(start, pointer);
        let mut hits = if modifiers.command {
            state.rubber_base.clone()
        } else {
            BTreeSet::new()
        };
        for (row_index, row) in rows.iter().enumerate() {
            let tile_rect =
                tile_rect_for_row(scroll_rect, row_index, state.scroll_offset, tile_width);
            if !band.intersects(tile_rect) {
                continue;
            }
            match row {
                DisplayRow::Item { index, .. } => {
                    hits.insert(*index);
                }
                DisplayRow::Group { members, .. } => {
                    hits.extend(members.iter().copied());
                }
            }
        }
        state.selection = hits;
    }
    if background.drag_stopped() {
        outcome.selected = selected
            .filter(|index| state.selection.contains(index))
            .or_else(|| state.selection.iter().next().copied());
        state.rubber_start = None;
        state.rubber_current = None;
        state.rubber_base.clear();
    }

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("costume-list")
        .auto_shrink([false, false]);
    if state.reveal_selected {
        if let Some(row) = selected.and_then(|index| {
            rows.iter().position(
                |row| matches!(row, DisplayRow::Item { index: item, .. } if *item == index),
            )
        }) {
            let visible_height = (scroll_rect.height() - TILE_STRIDE).max(0.0);
            let offset = (row as f32 * TILE_STRIDE - visible_height * 0.5).max(0.0);
            scroll = scroll.vertical_scroll_offset(offset);
        }
        state.reveal_selected = false;
    } else if let Some(target) = state.scroll_target.take() {
        scroll = scroll.vertical_scroll_offset(target.max(0.0));
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let scroll_output = scroll.show_rows(ui, TILE_STRIDE, virtual_rows, |ui, range| {
            let painter = ui.painter().with_clip_rect(scroll_rect);
            for row_index in range {
                let (row_rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), TILE_STRIDE), Sense::hover());
                let pointer = ui.ctx().pointer_hover_pos();
                if row_index >= row_count {
                    if state.drag_moving.is_some()
                        && pointer.is_some_and(|pos| row_rect.contains(pos))
                    {
                        state.drag_insertion = Some(order.len());
                        painter.line_segment(
                            [
                                pos2(row_rect.left() + 8.0, row_rect.top()),
                                pos2(row_rect.right() - 8.0, row_rect.top()),
                            ],
                            Stroke::new(2.0, theme.looks_secondary),
                        );
                    }
                    continue;
                }
                let row = &rows[row_index];
                let tile_rect = Rect::from_center_size(
                    pos2(
                        row_rect.center().x,
                        row_rect.top() + TILE_MARGIN_Y + TILE_SIZE * 0.5,
                    ),
                    vec2(tile_width, TILE_SIZE),
                );
                if state.drag_moving.is_some()
                    && pointer.is_some_and(|pos| row_rect.contains(pos))
                    && let Some(insertion) = insertion_for_row(
                        &rows,
                        &order,
                        row_index,
                        pointer.is_some_and(|pos| pos.y > row_rect.center().y),
                    )
                {
                    state.drag_insertion = Some(insertion);
                    let line_y = if pointer.is_some_and(|pos| pos.y > row_rect.center().y) {
                        row_rect.bottom()
                    } else {
                        row_rect.top()
                    };
                    painter.line_segment(
                        [
                            pos2(row_rect.left() + 8.0, line_y),
                            pos2(row_rect.right() - 8.0, line_y),
                        ],
                        Stroke::new(2.0, theme.looks_secondary),
                    );
                }

                match row {
                    DisplayRow::Group {
                        name,
                        members,
                        open,
                    } => {
                        let mut collage = [None, None, None, None];
                        let thumbnail = if *open {
                            Some(rw_addons::folders::folder_icon())
                        } else {
                            for (slot, &member) in collage.iter_mut().zip(members.iter().take(4)) {
                                let costume = &costumes[member];
                                let bytes =
                                    assets.get(&costume.file).cloned().unwrap_or_else(|| {
                                        Arc::from(Vec::<u8>::new().into_boxed_slice())
                                    });
                                let format = costume_format(&costume.file, &bytes);
                                *slot = thumbnails
                                    .texture(
                                        ui.ctx(),
                                        &costume.file,
                                        bytes,
                                        format,
                                        &options,
                                        deadline,
                                    )
                                    .as_ref()
                                    .map(thumbnail_source);
                            }
                            None
                        };
                        let details = if *open { "Opened" } else { "Folder" };
                        let item_options = ItemOptions {
                            name,
                            details: Some(details),
                            number: None,
                            selected: false,
                            show_delete: false,
                            thumbnail,
                            placeholder: None,
                            has_preview: true,
                            background_tint: Some(rw_addons::folders::folder_color(name)),
                            collage: (!*open).then_some(collage),
                            thumbnail_backdrop: None,
                            thumbnail_checkerboard: false,
                            hover_fill: None,
                            pane_background: Some(theme.ui_tertiary),
                        };
                        let item_id = egui::Id::unique(("costume-group", name));
                        let item = selector_item::draw(
                            ui,
                            &painter,
                            tile_rect,
                            item_id,
                            &item_options,
                            theme,
                        );
                        if item.response.drag_started() {
                            state.drag_moving = Some(members.iter().copied().collect());
                            state.drag_insertion = members
                                .first()
                                .and_then(|first| positions.get(first).copied());
                        }
                        if item.response.dragged() {
                            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                        }
                        if item.response.drag_stopped()
                            && let (Some(moving), Some(insertion)) =
                                (state.drag_moving.take(), state.drag_insertion.take())
                        {
                            outcome.reorder = Some(ReorderRequest { moving, insertion });
                        }
                        if item.response.clicked() {
                            if modifiers.command {
                                let all_selected = members
                                    .iter()
                                    .all(|member| state.selection.contains(member));
                                if all_selected {
                                    for member in members {
                                        state.selection.remove(member);
                                    }
                                } else {
                                    state.selection.extend(members.iter().copied());
                                }
                                outcome.selected = members.first().copied();
                            } else if state.closed_groups.contains(name) {
                                state.closed_groups.remove(name);
                            } else {
                                state.closed_groups.insert(name.clone());
                            }
                        }
                        let members_set: BTreeSet<usize> = members.iter().copied().collect();
                        let group_name = name.clone();
                        let items = || {
                            vec![
                                ContextMenuItem::local("rename group", false, "rename"),
                                ContextMenuItem::local("ungroup", false, "ungroup"),
                                ContextMenuItem::local("move to top", true, "top"),
                                ContextMenuItem::local("move to bottom", false, "bottom"),
                            ]
                        };
                        let chosen = tile_menu(ui, &item.response, item_id, theme, items);
                        match chosen.as_deref() {
                            Some("rename") => outcome.rename_group = Some(group_name),
                            Some("ungroup") => outcome.ungroup_group = Some(group_name),
                            Some("top") => {
                                outcome.move_request = Some(MoveRequest {
                                    moving: members_set,
                                    command: MoveCommand::Top,
                                });
                            }
                            Some("bottom") => {
                                outcome.move_request = Some(MoveRequest {
                                    moving: members_set,
                                    command: MoveCommand::Bottom,
                                });
                            }
                            _ => {}
                        }
                    }
                    DisplayRow::Item { index, group } => {
                        let index = *index;
                        let costume = &costumes[index];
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
                        let is_selected = state.selection.contains(&index)
                            || (state.selection.is_empty() && selected == Some(index));
                        let number = positions.get(&index).copied().unwrap_or(index) + 1;
                        let item_options = ItemOptions {
                            name: &costume.name,
                            details: Some(&details),
                            number: Some(number),
                            selected: is_selected,
                            show_delete: visible.len() > 1,
                            thumbnail,
                            placeholder: None,
                            has_preview: true,
                            background_tint: group.as_deref().map(rw_addons::folders::folder_color),
                            collage: None,
                            thumbnail_backdrop: None,
                            thumbnail_checkerboard: true,
                            hover_fill: None,
                            pane_background: Some(theme.ui_tertiary),
                        };
                        let item_id = egui::Id::unique(("costume-tile", index, &costume.file));
                        let item = selector_item::draw(
                            ui,
                            &painter,
                            tile_rect,
                            item_id,
                            &item_options,
                            theme,
                        );

                        if item.response.drag_started() {
                            let moving = affected_indices(&state.selection, index);
                            state.drag_insertion = positions.get(&index).copied();
                            if !state.selection.contains(&index) {
                                state.selection = BTreeSet::from([index]);
                                state.anchor = Some(index);
                                outcome.selected = Some(index);
                            }
                            state.drag_moving = Some(moving);
                        }
                        if item.response.dragged() {
                            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                        }
                        if item.response.drag_stopped()
                            && let (Some(moving), Some(insertion)) =
                                (state.drag_moving.take(), state.drag_insertion.take())
                        {
                            outcome.reorder = Some(ReorderRequest { moving, insertion });
                        }
                        if item.response.clicked() {
                            if modifiers.shift
                                && let Some(anchor) = state.anchor
                            {
                                state.selection = range_selection(&order, anchor, index);
                            } else if modifiers.command {
                                if state.selection.contains(&index) {
                                    state.selection.remove(&index);
                                } else {
                                    state.selection.insert(index);
                                    state.anchor = Some(index);
                                }
                            } else {
                                state.selection = BTreeSet::from([index]);
                                state.anchor = Some(index);
                            }
                            let next = if state.selection.contains(&index) {
                                Some(index)
                            } else {
                                state.selection.iter().next().copied()
                            };
                            outcome.selected = next;
                        }
                        if item.delete_clicked {
                            outcome.delete = Some(index);
                        }
                        if item.response.secondary_clicked() && !state.selection.contains(&index) {
                            state.selection = BTreeSet::from([index]);
                            state.anchor = Some(index);
                            outcome.selected = Some(index);
                        }

                        let affected = affected_indices(&state.selection, index);
                        let in_group = group.is_some();
                        let items = || {
                            let mut items = vec![
                                ContextMenuItem::local("duplicate", false, "duplicate"),
                                ContextMenuItem::local("export", false, "export"),
                                ContextMenuItem::local("rename", false, "rename"),
                                ContextMenuItem::local("group", true, "group"),
                            ];
                            if in_group {
                                items.push(ContextMenuItem::local("ungroup", false, "ungroup"));
                            }
                            items.extend([
                                ContextMenuItem::local("move to top", true, "top"),
                                ContextMenuItem::local("move to bottom", false, "bottom"),
                                ContextMenuItem::local("sort by name", false, "sort"),
                            ]);
                            if visible.len() > 1 {
                                items.push(ContextMenuItem::local_dangerous(
                                    "delete", true, "delete",
                                ));
                            }
                            items
                        };
                        let chosen = tile_menu(ui, &item.response, item_id, theme, items);
                        match chosen.as_deref() {
                            Some("duplicate") => outcome.duplicate = Some(index),
                            Some("export") => outcome.export = Some(index),
                            Some("rename") => outcome.rename_selection = true,
                            Some("group") => outcome.group_selection = true,
                            Some("ungroup") => outcome.ungroup_selection = true,
                            Some("top") => {
                                outcome.move_request = Some(MoveRequest {
                                    moving: affected,
                                    command: MoveCommand::Top,
                                });
                            }
                            Some("bottom") => {
                                outcome.move_request = Some(MoveRequest {
                                    moving: affected,
                                    command: MoveCommand::Bottom,
                                });
                            }
                            Some("sort") => outcome.sort_by_name = true,
                            Some("delete") => outcome.delete = Some(index),
                            _ => {}
                        }
                    }
                }
            }
        });
        state.scroll_offset = scroll_output.state.clamped_offset().y;
    });

    // ドラッグ中に端へ寄ったら少しずつスクロールする。次のフレームの初期位置として渡す。
    let dragging = state.drag_moving.is_some() || state.rubber_start.is_some();
    if dragging && let Some(pointer) = ui.ctx().pointer_hover_pos() {
        let delta = if pointer.y < scroll_rect.top() + 24.0 {
            Some(-10.0)
        } else if pointer.y > scroll_rect.bottom() - 72.0 {
            Some(10.0)
        } else {
            None
        };
        if let Some(delta) = delta {
            state.scroll_target = Some((state.scroll_offset + delta).max(0.0));
            ui.ctx().request_repaint();
        }
    }
    if state.drag_moving.is_some()
        && ui.input(|input| input.pointer.primary_released())
        && let (Some(moving), Some(insertion)) =
            (state.drag_moving.take(), state.drag_insertion.take())
    {
        outcome.reorder = Some(ReorderRequest { moving, insertion });
    }

    if let (Some(start), Some(current)) = (state.rubber_start, state.rubber_current) {
        let band = Rect::from_two_pos(start, current);
        ui.painter()
            .rect_filled(band, 0.0, theme.looks_secondary.gamma_multiply(0.18));
        ui.painter().rect_stroke(
            band,
            0.0,
            Stroke::new(1.0, theme.looks_secondary),
            StrokeKind::Inside,
        );
    }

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
        assert_eq!(item_order(&rows), vec![0, 2, 1]);
    }

    #[test]
    fn display_rows_search_matches_names_and_details() {
        let costumes = vec![
            Costume {
                name: "hero".into(),
                file: "hero.png".into(),
                center: [0.0, 0.0],
                size: [12.0, 8.0],
                group: None,
            },
            Costume {
                name: "plain".into(),
                file: "plain.svg".into(),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
                group: None,
            },
        ];
        let rows = display_rows(&costumes, &[0, 1], &HashSet::new(), "12 x 8");
        assert_eq!(item_order(&rows), vec![0]);
        let rows = display_rows(&costumes, &[0, 1], &HashSet::new(), "svg");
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

    fn keys(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(name, file)| ((*name).to_owned(), (*file).to_owned()))
            .collect()
    }

    #[test]
    fn remap_selection_follows_costumes_after_reorder_undo() {
        let before = keys(&[
            ("a", "a.svg"),
            ("b", "b.svg"),
            ("c", "c.svg"),
            ("d", "d.svg"),
        ]);
        // グループを動かして戻した並び。選択は番号でなく中身を追う。
        let after = keys(&[
            ("b", "b.svg"),
            ("a", "a.svg"),
            ("d", "d.svg"),
            ("c", "c.svg"),
        ]);
        let selection = BTreeSet::from([1, 3]);
        assert_eq!(
            remap_selection(&before, &selection, &after),
            BTreeSet::from([0, 2])
        );
        assert_eq!(remap_index(&before, Some(3), &after), Some(2));
        assert_eq!(remap_index(&before, None, &after), None);
    }

    #[test]
    fn remap_selection_drops_gone_and_keeps_renamed_or_replaced() {
        let before = keys(&[("a", "a.svg"), ("b", "b.svg"), ("c", "c.svg")]);
        // b が消えて c が前に詰まった場合、番号だけ残して c を選ばない。
        let after = keys(&[("a", "a.svg"), ("c", "c.svg")]);
        assert!(remap_selection(&before, &BTreeSet::from([1]), &after).is_empty());
        assert_eq!(
            remap_selection(&before, &BTreeSet::from([2]), &after),
            BTreeSet::from([1])
        );
        // 改名（file は同じ）と素材入替（名前は同じ）は同じ番号で追う。
        let renamed = keys(&[("a2", "a.svg"), ("b", "b.svg"), ("c", "c.svg")]);
        assert_eq!(
            remap_selection(&before, &BTreeSet::from([0]), &renamed),
            BTreeSet::from([0])
        );
        let replaced = keys(&[("a", "a2.svg"), ("b", "b.svg"), ("c", "c.svg")]);
        assert_eq!(
            remap_selection(&before, &BTreeSet::from([0]), &replaced),
            BTreeSet::from([0])
        );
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
