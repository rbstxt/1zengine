//! コスチューム一覧と rw-paint の編集画面。

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use egui::{
    Align2, Color32, CursorIcon, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions,
    Ui, UiBuilder, pos2, vec2,
};
use ez_core::{BinaryOp, Block, Builtin, Costume, Expr, ParamKind, Project, Stmt};
use ez_render::CostumeFormat;
use rw_paint::{PaintCostume, PaintEdit, PaintEditor, PaintHistory};

use crate::{
    archive::Assets,
    document::{Document, Edit},
    panels::{Panel, PanelContext},
    text,
};

const ROW_HEIGHT: f32 = 38.0;
const THUMBNAIL_SIDE: u32 = 64;
const THUMBNAIL_BUDGET_SECONDS: f64 = 0.004;
const MAX_THUMBNAILS: usize = 512;
const THUMBNAIL_CHECKER_CELL: f32 = 4.0;

fn clamp_list_width(total: f32, width: f32) -> f32 {
    let min = 140.0;
    let max = (total - 320.0).max(min);
    width.clamp(min, max)
}

fn list_button(ui: &mut Ui, label: &str, theme: &rw_theme::Theme) -> bool {
    let width = (text::width(ui.ctx(), label, text::NORMAL, false) + 12.0).max(36.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if response.hovered() {
        theme.ui_tertiary
    } else {
        theme.input_background
    };
    ui.painter().rect(
        rect,
        4.0,
        fill,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    text::paint(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        text::NORMAL,
        false,
        theme.text_primary,
    );
    response.clicked()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeftTab {
    #[default]
    Code,
    Costumes,
}

#[derive(Clone, PartialEq)]
struct CostumeImageState {
    file: String,
    center: [f64; 2],
    size: [f64; 2],
}

impl From<&Costume> for CostumeImageState {
    fn from(costume: &Costume) -> Self {
        Self {
            file: costume.file.clone(),
            center: costume.center,
            size: costume.size,
        }
    }
}

fn set_image_state(project: &mut Project, index: usize, state: &CostumeImageState) {
    if let Some(costume) = project.costumes.get_mut(index) {
        costume.file.clone_from(&state.file);
        costume.center = state.center;
        costume.size = state.size;
    }
}

fn costume_file_used(project: &Project, file: &str, ignore_costume: Option<usize>) -> bool {
    project
        .costumes
        .iter()
        .enumerate()
        .any(|(index, costume)| Some(index) != ignore_costume && costume.file == file)
        || project.sounds.iter().any(|sound| sound.file == file)
}

/// 編集で入れ替わる1枚分の差分。同じまとまりへ畳むときは、最初と最後だけを残す。
struct CostumeImageEdit {
    index: usize,
    before: CostumeImageState,
    after: CostumeImageState,
    after_bytes: Arc<[u8]>,
    after_present_before: bool,
    after_used_elsewhere: bool,
    remove_after_on_revert: bool,
    before_detached: bool,
    before_bytes: Option<Arc<[u8]>>,
    presence_before: HashMap<String, bool>,
}

impl CostumeImageEdit {
    fn new(
        project: &Project,
        assets: &Assets,
        index: usize,
        after: CostumeImageState,
        after_bytes: Arc<[u8]>,
    ) -> Option<Self> {
        let before = CostumeImageState::from(project.costumes.get(index)?);
        if before == after {
            return None;
        }
        let before_present = assets.get(&before.file).is_some();
        let after_present_before = assets.get(&after.file).is_some();
        let before_detached =
            before.file != after.file && !costume_file_used(project, &before.file, Some(index));
        let before_bytes = if before_detached {
            assets.get(&before.file).cloned()
        } else {
            None
        };
        let after_used_elsewhere = costume_file_used(project, &after.file, Some(index));
        let mut presence_before = HashMap::new();
        presence_before.insert(before.file.clone(), before_present);
        presence_before.insert(after.file.clone(), after_present_before);
        let mut edit = Self {
            index,
            before,
            after,
            after_bytes,
            after_present_before,
            after_used_elsewhere,
            remove_after_on_revert: false,
            before_detached,
            before_bytes,
            presence_before,
        };
        edit.refresh_after_cleanup();
        Some(edit)
    }

    fn refresh_after_cleanup(&mut self) {
        self.remove_after_on_revert = !self.after_present_before
            && self.after.file != self.before.file
            && !self.after_used_elsewhere;
    }
}

impl Edit for CostumeImageEdit {
    fn apply(&mut self, project: &mut Project) {
        set_image_state(project, self.index, &self.after);
    }

    fn revert(&mut self, project: &mut Project) {
        set_image_state(project, self.index, &self.before);
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        assets.insert(self.after.file.clone(), Arc::clone(&self.after_bytes));
        if self.before.file != self.after.file && self.before_detached {
            assets.remove(&self.before.file);
        }
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        if self.before.file != self.after.file
            && self.before_detached
            && let Some(bytes) = &self.before_bytes
        {
            assets.insert(self.before.file.clone(), Arc::clone(bytes));
        }
        if self.remove_after_on_revert {
            assets.remove(&self.after.file);
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn merge_grouped(&mut self, next: &mut dyn Edit) -> bool {
        let Some(next) = next.as_any_mut().downcast_mut::<Self>() else {
            return false;
        };
        if self.index != next.index || self.after != next.before {
            return false;
        }
        let after_present_before = self
            .presence_before
            .get(&next.after.file)
            .copied()
            .unwrap_or(next.after_present_before);
        self.after = next.after.clone();
        self.after_bytes = Arc::clone(&next.after_bytes);
        self.after_present_before = after_present_before;
        self.after_used_elsewhere = next.after_used_elsewhere;
        self.presence_before
            .insert(self.after.file.clone(), after_present_before);
        self.refresh_after_cleanup();
        true
    }
}

/// 名前と、その名前を使う定数の参照を入れ替える差分。
struct CostumeRenameEdit {
    index: usize,
    before: String,
    after: String,
}

impl Edit for CostumeRenameEdit {
    fn apply(&mut self, project: &mut Project) {
        if let Some(costume) = project.costumes.get_mut(self.index) {
            costume.name.clear();
            costume.name.push_str(&self.after);
        }
        rename_costume_refs(project, &self.before, &self.after);
    }

    fn revert(&mut self, project: &mut Project) {
        if let Some(costume) = project.costumes.get_mut(self.index) {
            costume.name.clear();
            costume.name.push_str(&self.before);
        }
        rename_costume_refs(project, &self.after, &self.before);
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct InsertedAsset {
    file: String,
    bytes: Arc<[u8]>,
    remove_on_revert: bool,
}

/// コスチューム1件の追加。複製では素材を増やさない。
struct CostumeInsertEdit {
    index: usize,
    costume: Costume,
    asset: Option<InsertedAsset>,
}

impl Edit for CostumeInsertEdit {
    fn apply(&mut self, project: &mut Project) {
        let index = self.index.min(project.costumes.len());
        project.costumes.insert(index, self.costume.clone());
    }

    fn revert(&mut self, project: &mut Project) {
        if self.index < project.costumes.len() {
            project.costumes.remove(self.index);
        }
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        if let Some(asset) = &self.asset {
            assets.insert(asset.file.clone(), Arc::clone(&asset.bytes));
        }
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        if let Some(asset) = &self.asset
            && asset.remove_on_revert
        {
            assets.remove(&asset.file);
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// コスチューム1件の削除。参照がなくなる素材だけを履歴へ残す。
struct CostumeDeleteEdit {
    index: usize,
    costume: Costume,
    detached_asset: Option<(String, Arc<[u8]>)>,
}

impl CostumeDeleteEdit {
    fn new(project: &Project, assets: &Assets, index: usize) -> Option<Self> {
        let costume = project.costumes.get(index)?.clone();
        let detached_asset = if costume_file_used(project, &costume.file, Some(index)) {
            None
        } else {
            assets
                .get(&costume.file)
                .cloned()
                .map(|bytes| (costume.file.clone(), bytes))
        };
        Some(Self {
            index,
            costume,
            detached_asset,
        })
    }
}

impl Edit for CostumeDeleteEdit {
    fn apply(&mut self, project: &mut Project) {
        if self.index < project.costumes.len() {
            project.costumes.remove(self.index);
        }
    }

    fn revert(&mut self, project: &mut Project) {
        let index = self.index.min(project.costumes.len());
        project.costumes.insert(index, self.costume.clone());
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        if let Some((file, _)) = &self.detached_asset {
            assets.remove(file);
        }
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        if let Some((file, bytes)) = &self.detached_asset {
            assets.insert(file.clone(), Arc::clone(bytes));
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct CostumeReorderEdit {
    from: usize,
    to: usize,
}

impl Edit for CostumeReorderEdit {
    fn apply(&mut self, project: &mut Project) {
        if self.from < project.costumes.len() && self.to < project.costumes.len() {
            let costume = project.costumes.remove(self.from);
            project.costumes.insert(self.to, costume);
        }
    }

    fn revert(&mut self, project: &mut Project) {
        if self.to < project.costumes.len() && self.from < project.costumes.len() {
            let costume = project.costumes.remove(self.to);
            project.costumes.insert(self.from, costume);
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone)]
struct LoadedAsset {
    name: String,
    bytes: Vec<u8>,
}

#[derive(Clone, Default)]
struct AssetInbox(Arc<Mutex<Vec<LoadedAsset>>>);

impl AssetInbox {
    fn push(&self, asset: LoadedAsset) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(asset);
    }

    fn take(&self) -> Vec<LoadedAsset> {
        std::mem::take(
            &mut *self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

enum Thumb {
    Ready(TextureHandle),
    Failed,
}

struct ThumbSource<'a> {
    file: &'a str,
    bytes: Arc<[u8]>,
    format: CostumeFormat,
}

#[derive(Clone)]
struct PendingDelete {
    name: String,
    file: String,
    dynamic: bool,
}

#[derive(Clone)]
struct PendingRename {
    index: usize,
    file: String,
    before: String,
    requested: String,
    after: String,
}

pub struct CostumesPanel {
    paint: PaintEditor,
    selected: Option<usize>,
    search: String,
    generation: Option<u64>,
    measurements: HashMap<String, Option<[f32; 2]>>,
    thumbnails: HashMap<String, Thumb>,
    thumbnail_hold: HashMap<String, (String, f64)>,
    paint_cache_key: Option<(u64, Option<usize>)>,
    paint_costumes: Vec<PaintCostume>,
    inbox: AssetInbox,
    pending_delete: Option<PendingDelete>,
    drag_from: Option<usize>,
    drag_target: Option<usize>,
    reveal_selected: bool,
    list_width: Option<f32>,
    error: Option<String>,
    pending_rename: Option<PendingRename>,
    empty_bytes: Arc<[u8]>,
}

impl Default for CostumesPanel {
    fn default() -> Self {
        Self {
            paint: PaintEditor::default(),
            selected: None,
            search: String::new(),
            generation: None,
            measurements: HashMap::new(),
            thumbnails: HashMap::new(),
            thumbnail_hold: HashMap::new(),
            paint_cache_key: None,
            paint_costumes: Vec::new(),
            inbox: AssetInbox::default(),
            pending_delete: None,
            drag_from: None,
            drag_target: None,
            reveal_selected: false,
            list_width: None,
            error: None,
            pending_rename: None,
            empty_bytes: Arc::from(Vec::<u8>::new().into_boxed_slice()),
        }
    }
}

/// 画像ファイルを開くときの見た目の選択肢。プロジェクトを開く欄とは別にする。
pub fn is_costume_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".svg")
        || lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
}

fn costume_format(file: &str, bytes: &[u8]) -> CostumeFormat {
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

fn format_extension(format: CostumeFormat) -> &'static str {
    match format {
        CostumeFormat::Svg => "svg",
        CostumeFormat::Png => "png",
        CostumeFormat::Jpeg => "jpg",
    }
}

/// 生成専用の素材を一覧から外す。現在の `.1z` には入らないが、将来の印に備える。
fn user_costume(costume: &Costume) -> bool {
    !costume.name.starts_with("__1z") && !costume.file.starts_with("__1z")
}

fn unique_name_except(project: &Project, base: &str, ignore: Option<usize>) -> String {
    let base = if base.trim().is_empty() {
        "コスチューム"
    } else {
        base.trim()
    };
    let available = |name: &str| {
        project
            .costumes
            .iter()
            .enumerate()
            .all(|(index, costume)| Some(index) == ignore || costume.name != name)
    };
    if available(base) {
        return base.to_owned();
    }
    for number in 2.. {
        let name = format!("{base}{number}");
        if available(&name) {
            return name;
        }
    }
    unreachable!()
}

fn unique_name(project: &Project, base: &str) -> String {
    unique_name_except(project, base, None)
}

fn rename_in_args(builtin: Builtin, args: &mut [Option<Expr>], old: &str, new: &str) {
    for (param, arg) in builtin.params().iter().zip(args.iter_mut()) {
        if param.kind == ParamKind::Costume
            && let Some(Expr::Text { value }) = arg
            && value == old
        {
            value.clear();
            value.push_str(new);
        }
    }
}

fn rename_in_blocks(blocks: &mut [Block], old: &str, new: &str) {
    for block in blocks {
        match &mut block.stmt {
            Stmt::Builtin { builtin, args, .. } => rename_in_args(*builtin, args, old, new),
            Stmt::If {
                then, otherwise, ..
            } => {
                rename_in_blocks(then, old, new);
                rename_in_blocks(otherwise, old, new);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                rename_in_blocks(body, old, new);
            }
            _ => {}
        }
    }
}

/// コスチューム名の定数だけを追う。実行時に組み立てる名前は変えない。
pub(crate) fn rename_costume_refs(project: &mut Project, old: &str, new: &str) {
    rename_in_blocks(&mut project.init, old, new);
    rename_in_blocks(&mut project.frame, old, new);
    for function in &mut project.functions {
        rename_in_blocks(&mut function.body, old, new);
    }
    for lyric in &mut project.timeline.lyrics {
        if lyric.costume == old {
            lyric.costume.clear();
            lyric.costume.push_str(new);
        }
    }
}

fn args_use_costume(builtin: Builtin, args: &[Option<Expr>], name: &str) -> bool {
    builtin
        .params()
        .iter()
        .zip(args.iter())
        .any(|(param, arg)| {
            param.kind == ParamKind::Costume
                && matches!(arg, Some(Expr::Text { value }) if value == name)
        })
}

fn blocks_use_costume(blocks: &[Block], name: &str) -> bool {
    blocks.iter().any(|block| match &block.stmt {
        Stmt::Builtin { builtin, args, .. } => args_use_costume(*builtin, args, name),
        Stmt::If {
            then, otherwise, ..
        } => blocks_use_costume(then, name) || blocks_use_costume(otherwise, name),
        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
            blocks_use_costume(body, name)
        }
        _ => false,
    })
}

pub(crate) fn costume_name_used(project: &Project, name: &str) -> bool {
    blocks_use_costume(&project.init, name)
        || blocks_use_costume(&project.frame, name)
        || project
            .functions
            .iter()
            .any(|function| blocks_use_costume(&function.body, name))
        || project
            .timeline
            .lyrics
            .iter()
            .any(|lyric| lyric.costume == name)
}

/// 文字列をつなぐ式の先頭で、実行前に確定している部分を取り出す。
fn joined_text_prefix(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Text { value } => Some(value.clone()),
        Expr::Binary {
            kind: BinaryOp::Join,
            a,
            b,
        } => {
            let mut prefix = joined_text_prefix(a)?;
            if let Some(rest) = joined_text_prefix(b) {
                prefix.push_str(&rest);
            }
            Some(prefix)
        }
        _ => None,
    }
}

fn dynamic_costume_prefix(expr: &Expr) -> Option<String> {
    if matches!(expr, Expr::Text { .. }) {
        return None;
    }
    joined_text_prefix(expr).filter(|prefix| !prefix.is_empty())
}

fn args_use_costume_prefix(builtin: Builtin, args: &[Option<Expr>], name: &str) -> bool {
    builtin
        .params()
        .iter()
        .zip(args.iter())
        .any(|(param, arg)| {
            param.kind == ParamKind::Costume
                && arg
                    .as_ref()
                    .and_then(dynamic_costume_prefix)
                    .is_some_and(|prefix| name.starts_with(&prefix))
        })
}

fn blocks_use_costume_prefix(blocks: &[Block], name: &str) -> bool {
    blocks.iter().any(|block| match &block.stmt {
        Stmt::Builtin { builtin, args, .. } => args_use_costume_prefix(*builtin, args, name),
        Stmt::If {
            then, otherwise, ..
        } => blocks_use_costume_prefix(then, name) || blocks_use_costume_prefix(otherwise, name),
        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
            blocks_use_costume_prefix(body, name)
        }
        _ => false,
    })
}

pub(crate) fn costume_prefix_used(project: &Project, name: &str) -> bool {
    blocks_use_costume_prefix(&project.init, name)
        || blocks_use_costume_prefix(&project.frame, name)
        || project
            .functions
            .iter()
            .any(|function| blocks_use_costume_prefix(&function.body, name))
}

fn unpremultiply(pixels: &mut [u8]) {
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

#[cfg(not(target_arch = "wasm32"))]
fn now_seconds() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

#[cfg(target_arch = "wasm32")]
fn now_seconds() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |clock| clock.now() / 1000.0)
}

fn thumbnail_dest_rect(frame: Rect, pixels: [usize; 2]) -> Rect {
    let width = pixels[0].max(1) as f32;
    let height = pixels[1].max(1) as f32;
    let scale = (frame.width() / width).min(frame.height() / height);
    let size = vec2((width * scale).max(1.0), (height * scale).max(1.0));
    Rect::from_center_size(frame.center(), size)
}

fn thumbnail_checker_colors(mode: rw_theme::Mode) -> (Color32, Color32) {
    match mode {
        // Dark mode uses neutral mid-light grays so both dark and light artwork stay readable
        // without flashing pure white against the dark list panel.
        rw_theme::Mode::Dark => (
            Color32::from_rgb(176, 180, 188),
            Color32::from_rgb(144, 148, 156),
        ),
        // Light mode aligns with rw-paint's cool light checkerboard palette.
        rw_theme::Mode::Light => (Color32::WHITE, Color32::from_rgb(222, 230, 242)),
    }
}

fn paint_thumbnail_checkerboard(painter: &egui::Painter, rect: Rect, mode: rw_theme::Mode) {
    if !rect.is_positive() {
        return;
    }
    let (light, dark) = thumbnail_checker_colors(mode);
    painter.rect_filled(rect, 0.0, light);
    let cols = (rect.width() / THUMBNAIL_CHECKER_CELL).ceil() as usize;
    let rows = (rect.height() / THUMBNAIL_CHECKER_CELL).ceil() as usize;
    for row in 0..rows {
        let top = rect.top() + row as f32 * THUMBNAIL_CHECKER_CELL;
        let bottom = (top + THUMBNAIL_CHECKER_CELL).min(rect.bottom());
        for col in 0..cols {
            if (row + col) % 2 == 0 {
                continue;
            }
            let left = rect.left() + col as f32 * THUMBNAIL_CHECKER_CELL;
            let right = (left + THUMBNAIL_CHECKER_CELL).min(rect.right());
            painter.rect_filled(
                Rect::from_min_max(pos2(left, top), pos2(right, bottom)),
                0.0,
                dark,
            );
        }
    }
}

fn paint_thumbnail(ui: &Ui, frame: Rect, texture: &TextureHandle) {
    ui.painter().image(
        texture.id(),
        thumbnail_dest_rect(frame, texture.size()),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

impl CostumesPanel {
    /// アプリ全体の戻す/やり直しのあと、編集器を文書へ合わせる。
    pub fn reload_paint(&mut self) {
        self.paint.reload_active();
    }

    pub fn leave(&mut self, document: &mut Document) {
        self.paint.hide();
        let edits = self.paint.take_edits();
        self.apply_paint_edits(document, edits);
        document.end_group();
        if self.pending_rename.take().is_some() {
            self.paint.reload_active();
        }
    }

    fn measure(
        &mut self,
        file: &str,
        bytes: &[u8],
        format: CostumeFormat,
        options: &resvg::usvg::Options,
    ) -> Option<[f32; 2]> {
        if let Some(size) = self.measurements.get(file) {
            return *size;
        }
        let size = ez_render::measure_costume(bytes, format, options);
        if self.measurements.len() >= MAX_THUMBNAILS {
            self.measurements.clear();
        }
        self.measurements.insert(file.to_owned(), size);
        size
    }

    fn paint_costumes(
        &mut self,
        project: &Project,
        assets: &Assets,
        selected: Option<usize>,
        options: &resvg::usvg::Options,
    ) -> Vec<PaintCostume> {
        project
            .costumes
            .iter()
            .enumerate()
            .map(|(index, costume)| {
                let bytes = assets
                    .get(&costume.file)
                    .cloned()
                    .unwrap_or_else(|| self.empty_bytes.clone());
                let format = costume_format(&costume.file, &bytes);
                let is_selected = Some(index) == selected;
                let natural = if is_selected {
                    self.measure(&costume.file, &bytes, format, options)
                } else {
                    None
                };
                let fallback = costume.size.map(|v| v as f32);
                let (center, resolution, size) = if format == CostumeFormat::Svg {
                    let size = natural.unwrap_or(fallback);
                    (costume.center, 1.0, size.map(f64::from))
                } else if is_selected {
                    let natural = natural.unwrap_or(fallback);
                    let logical_w = costume.size[0].max(0.000001) as f32;
                    let logical_h = costume.size[1].max(0.000001) as f32;
                    let rx = natural[0] / logical_w;
                    let ry = natural[1] / logical_h;
                    let resolution = f64::from(((rx + ry) * 0.5).max(0.000001));
                    (
                        [
                            costume.center[0] * resolution,
                            costume.center[1] * resolution,
                        ],
                        resolution,
                        natural.map(f64::from),
                    )
                } else {
                    ([costume.center[0], costume.center[1]], 1.0, costume.size)
                };
                PaintCostume {
                    name: costume.name.clone(),
                    asset_id: costume.file.clone(),
                    format: format_extension(format).to_owned(),
                    bytes,
                    center,
                    bitmap_resolution: resolution,
                    size,
                }
            })
            .collect()
    }

    fn confirm_rename(&mut self, document: &mut Document, pending: PendingRename) {
        let prepared = {
            let project = document.project();
            let Some(costume) = project.costumes.get(pending.index) else {
                return;
            };
            if costume.file != pending.file || costume.name != pending.before {
                return;
            }
            let unique = unique_name_except(project, &pending.after, Some(pending.index));
            if unique == costume.name {
                return;
            }
            (
                CostumeRenameEdit {
                    index: pending.index,
                    before: costume.name.clone(),
                    after: unique.clone(),
                },
                unique != pending.requested,
            )
        };
        let (edit, reload_for_unique_name) = prepared;
        document.edit(edit);
        if reload_for_unique_name {
            self.paint.reload_active();
        }
    }

    fn apply_paint_edits(&mut self, document: &mut Document, edits: Vec<PaintEdit>) {
        if edits.is_empty() {
            return;
        }
        let options = rw_paint::paint_svg_options();
        let mut reload_for_unique_name = false;
        for edit in edits {
            match edit {
                PaintEdit::Rename { index, name } => {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let prepared = {
                        let project = document.project();
                        let Some(costume) = project.costumes.get(index) else {
                            continue;
                        };
                        if costume.name == trimmed {
                            continue;
                        }
                        let unique = unique_name_except(project, trimmed, Some(index));
                        let collided = unique != trimmed;
                        if costume_prefix_used(project, &costume.name)
                            || costume_prefix_used(project, &unique)
                        {
                            self.pending_rename = Some(PendingRename {
                                index,
                                file: costume.file.clone(),
                                before: costume.name.clone(),
                                requested: trimmed.to_owned(),
                                after: unique,
                            });
                            continue;
                        }
                        reload_for_unique_name |= collided;
                        CostumeRenameEdit {
                            index,
                            before: costume.name.clone(),
                            after: unique,
                        }
                    };
                    document.edit(prepared);
                }
                PaintEdit::Replace {
                    index,
                    bytes,
                    format,
                    center,
                    bitmap_resolution,
                    group,
                } => {
                    let format = if format == "svg" {
                        CostumeFormat::Svg
                    } else {
                        CostumeFormat::Png
                    };
                    let Some(natural) = ez_render::measure_costume(&bytes, format, &options) else {
                        continue;
                    };
                    let extension = format_extension(format);
                    let file = ez_file::asset_file_name(&bytes, extension);
                    let logical_size = if format == CostumeFormat::Svg {
                        natural.map(f64::from)
                    } else {
                        let resolution = bitmap_resolution.max(0.000001);
                        [
                            f64::from(natural[0]) / resolution,
                            f64::from(natural[1]) / resolution,
                        ]
                    };
                    let logical_center = if format == CostumeFormat::Svg {
                        center
                    } else {
                        let resolution = bitmap_resolution.max(0.000001);
                        [center[0] / resolution, center[1] / resolution]
                    };
                    let after = CostumeImageState {
                        file,
                        center: logical_center,
                        size: logical_size,
                    };
                    let prepared = CostumeImageEdit::new(
                        document.project(),
                        document.assets(),
                        index,
                        after,
                        bytes,
                    );
                    let Some(prepared) = prepared else {
                        continue;
                    };
                    let before_file = prepared.before.file.clone();
                    let after_file = prepared.after.file.clone();
                    if let Some(group) = group {
                        document.edit_grouped(group, prepared);
                    } else {
                        document.edit(prepared);
                    }
                    self.defer_thumbnail(&before_file, &after_file);
                }
            }
        }
        if reload_for_unique_name {
            self.paint.reload_active();
        }
    }

    fn add_asset(&mut self, document: &mut Document, loaded: LoadedAsset) {
        if !is_costume_file_name(&loaded.name) {
            self.error = Some(format!("SVG、PNG、JPEGだけ追加できます: {}", loaded.name));
            return;
        }
        let format = costume_format(&loaded.name, &loaded.bytes);
        let options = rw_paint::paint_svg_options();
        let Some(size) = ez_render::measure_costume(&loaded.bytes, format, &options) else {
            self.error = Some(format!("画像を読めませんでした: {}", loaded.name));
            return;
        };
        let extension = loaded
            .name
            .rsplit('.')
            .next()
            .unwrap_or(format_extension(format));
        let file = ez_file::asset_file_name(&loaded.bytes, extension);
        let stem = PathBuf::from(&loaded.name)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "コスチューム".into());
        let (index, edit) = {
            let project = document.project();
            let name = unique_name(project, &stem);
            let size = size.map(f64::from);
            let bytes: Arc<[u8]> = Arc::from(loaded.bytes.into_boxed_slice());
            let present_before = document.assets().get(&file).is_some();
            let costume = Costume {
                name,
                file: file.clone(),
                center: [size[0] / 2.0, size[1] / 2.0],
                size,
            };
            let index = project.costumes.len();
            (
                index,
                CostumeInsertEdit {
                    index,
                    costume,
                    asset: Some(InsertedAsset {
                        file,
                        bytes,
                        remove_on_revert: !present_before,
                    }),
                },
            )
        };
        document.edit(edit);
        self.selected = Some(index);
        self.reveal_selected = true;
        self.error = None;
    }

    fn duplicate(&mut self, document: &mut Document, index: usize) {
        let edit = {
            let project = document.project();
            let Some(costume) = project.costumes.get(index).cloned() else {
                return;
            };
            let mut copy = costume;
            copy.name = unique_name(project, &copy.name);
            CostumeInsertEdit {
                index: index + 1,
                costume: copy,
                asset: None,
            }
        };
        document.edit(edit);
        self.selected = Some(index + 1);
        self.reveal_selected = true;
    }

    fn delete(&mut self, document: &mut Document, index: usize) {
        let Some(edit) = CostumeDeleteEdit::new(document.project(), document.assets(), index)
        else {
            return;
        };
        let remaining = document.project().costumes.len().saturating_sub(1);
        document.edit(edit);
        self.selected = if remaining == 0 {
            None
        } else {
            Some(index.min(remaining - 1))
        };
        self.pending_delete = None;
    }

    fn reorder(&mut self, document: &mut Document, from: usize, to: usize) {
        if from == to {
            return;
        }
        if from >= document.project().costumes.len() || to >= document.project().costumes.len() {
            return;
        }
        document.edit(CostumeReorderEdit { from, to });
        self.selected = Some(to);
    }

    fn receive_files(
        &mut self,
        document: &mut Document,
        files: Vec<egui::DroppedFileHandle>,
        ctx: &egui::Context,
    ) {
        for file in files {
            let name = file
                .path()
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !is_costume_file_name(&name) {
                self.error = Some(format!("SVG、PNG、JPEGだけ追加できます: {name}"));
                continue;
            }
            receive_dropped_file(self.inbox.clone(), file, name, ctx);
        }
        let loaded = self.inbox.take();
        for asset in loaded {
            self.add_asset(document, asset);
            ctx.request_repaint();
        }
    }

    fn defer_thumbnail(&mut self, before: &str, after: &str) {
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

    fn measurement_thumb(
        &mut self,
        ui: &Ui,
        rect: Rect,
        source: ThumbSource<'_>,
        options: &resvg::usvg::Options,
        deadline: f64,
    ) {
        let file = source.file;
        if let Some((origin, until)) = self.thumbnail_hold.get(file).cloned() {
            let now = now_seconds();
            if now < until {
                if let Some(Thumb::Ready(texture)) = self.thumbnails.get(&origin) {
                    paint_thumbnail(ui, rect, texture);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        (until - now).max(0.01),
                    ));
                return;
            }
            self.thumbnail_hold.remove(file);
        }
        if let Some(thumb) = self.thumbnails.get(file) {
            match thumb {
                Thumb::Ready(texture) => paint_thumbnail(ui, rect, texture),
                Thumb::Failed => {}
            }
            return;
        }
        if now_seconds() > deadline {
            return;
        }
        let thumb = match ez_render::costume_preview(
            source.bytes,
            source.format,
            THUMBNAIL_SIDE,
            options,
        ) {
            Some(mut image) => {
                unpremultiply(&mut image.pixels);
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width as usize, image.height as usize],
                    &image.pixels,
                );
                let texture = ui.ctx().load_texture(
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
        self.thumbnails.insert(file.to_owned(), thumb);
        ui.ctx().request_repaint();
    }

    fn list_ui(
        &mut self,
        ui: &mut Ui,
        ctx: &mut PanelContext,
        visible: &[usize],
    ) -> (Option<usize>, Option<usize>, bool, bool) {
        let mut add = false;
        let mut duplicate = false;
        let mut delete = false;
        let mut selected = None;
        let theme = ctx.theme;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let width = (ui.available_width() - 8.0).max(40.0);
            ui.add_sized(
                vec2(width, 24.0),
                egui::TextEdit::singleline(&mut self.search).hint_text("検索"),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(6.0);
            add = list_button(ui, "追加", theme);
            duplicate = list_button(ui, "複製", theme);
            delete = list_button(ui, "削除", theme);
        });
        ui.add_space(4.0);
        ui.painter().line_segment(
            [ui.max_rect().left_top(), ui.max_rect().right_top()],
            Stroke::new(1.0, theme.ui_black_transparent),
        );

        let project = ctx.document.project();
        let assets = ctx.document.assets();
        let options = rw_paint::paint_svg_options();
        let deadline = now_seconds() + THUMBNAIL_BUDGET_SECONDS;
        let query = self.search.to_lowercase();
        let filtered: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|&index| {
                query.is_empty() || project.costumes[index].name.to_lowercase().contains(&query)
            })
            .collect();
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("costume-list")
            .auto_shrink([false, false]);
        if self.reveal_selected {
            if let Some(row) = self
                .selected
                .and_then(|selected| filtered.iter().position(|&index| index == selected))
            {
                let center = (ui.available_height() - ROW_HEIGHT).max(0.0) * 0.5;
                let offset = (row as f32 * ROW_HEIGHT - center).max(0.0);
                scroll = scroll.vertical_scroll_offset(offset);
            }
            self.reveal_selected = false;
        }
        scroll.show_rows(ui, ROW_HEIGHT, filtered.len(), |ui, range| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            for row in range {
                let index = filtered[row];
                let costume = &project.costumes[index];
                let width = ui.available_width();
                let (rect, response) =
                    ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::click_and_drag());
                if response.drag_started() {
                    self.drag_from = Some(index);
                    self.drag_target = Some(index);
                }
                if self.drag_from.is_some() && response.hovered() {
                    self.drag_target = Some(index);
                }
                if response.clicked() {
                    selected = Some(index);
                }
                let is_selected = self.selected == Some(index);
                if is_selected || response.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        3.0,
                        if is_selected {
                            theme.looks_transparent
                        } else {
                            theme.ui_black_transparent
                        },
                    );
                }
                let image_rect = Rect::from_center_size(
                    pos2(rect.left() + 23.0, rect.center().y),
                    vec2(30.0, 30.0),
                );
                let thumb_rect = image_rect.shrink(1.0);
                paint_thumbnail_checkerboard(ui.painter(), thumb_rect, theme.mode);
                let bytes = assets
                    .get(&costume.file)
                    .cloned()
                    .unwrap_or_else(|| self.empty_bytes.clone());
                let format = costume_format(&costume.file, &bytes);
                self.measurement_thumb(
                    ui,
                    thumb_rect,
                    ThumbSource {
                        file: &costume.file,
                        bytes: bytes.clone(),
                        format,
                    },
                    &options,
                    deadline,
                );
                ui.painter().rect_stroke(
                    image_rect,
                    2.0,
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                text::paint(
                    ui.painter(),
                    pos2(rect.left() + 44.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &costume.name,
                    text::NORMAL,
                    false,
                    theme.text_primary,
                );
            }
        });
        (
            selected,
            if add { Some(0) } else { None },
            duplicate,
            delete,
        )
    }
}

impl Panel for CostumesPanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        if self.generation != Some(ctx.document_generation) {
            self.paint.reset();
            self.generation = Some(ctx.document_generation);
            self.selected = None;
            self.measurements.clear();
            self.thumbnails.clear();
            self.thumbnail_hold.clear();
            self.paint_cache_key = None;
            self.paint_costumes.clear();
            self.pending_delete = None;
            self.drag_from = None;
            self.drag_target = None;
            self.error = None;
            self.pending_rename = None;
        }

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, ctx.theme.ui_white);
        let visible: Vec<usize> = ctx
            .document
            .project()
            .costumes
            .iter()
            .enumerate()
            .filter_map(|(index, costume)| user_costume(costume).then_some(index))
            .collect();
        if self.selected.is_none_or(|index| !visible.contains(&index)) {
            self.selected = visible.first().copied();
        }

        let default_width = (rect.width() * 0.3).clamp(140.0, 180.0);
        let left_width = clamp_list_width(rect.width(), self.list_width.unwrap_or(default_width));
        let list_rect = Rect::from_min_size(rect.min, vec2(left_width, rect.height()));
        let editor_rect =
            Rect::from_min_max(pos2(rect.left() + left_width + 1.0, rect.top()), rect.max);
        ui.painter().line_segment(
            [
                pos2(list_rect.right(), rect.top()),
                pos2(list_rect.right(), rect.bottom()),
            ],
            Stroke::new(1.0, ctx.theme.ui_black_transparent),
        );

        let mut selection = None;
        let mut add_requested = false;
        let mut duplicate_requested = false;
        let mut delete_requested = false;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("costume-list-pane")
                .max_rect(list_rect),
            |ui| {
                let (chosen, add, duplicate, delete) = self.list_ui(ui, ctx, &visible);
                selection = chosen;
                add_requested = add.is_some();
                duplicate_requested = duplicate;
                delete_requested = delete;
            },
        );
        if let Some(index) = selection {
            self.selected = Some(index);
        }
        if add_requested {
            request_asset_file(self.inbox.clone(), ui.ctx());
        }
        if duplicate_requested && let Some(index) = self.selected {
            self.duplicate(ctx.document, index);
            ui.ctx().request_repaint();
        }
        if delete_requested
            && let Some(index) = self.selected
            && let Some(costume) = ctx.document.project().costumes.get(index)
        {
            let constant = costume_name_used(ctx.document.project(), &costume.name);
            let dynamic = costume_prefix_used(ctx.document.project(), &costume.name);
            if constant || dynamic {
                self.pending_delete = Some(PendingDelete {
                    name: costume.name.clone(),
                    file: costume.file.clone(),
                    dynamic: dynamic && !constant,
                });
            } else {
                self.delete(ctx.document, index);
            }
        }

        if !ctx.costume_drops.is_empty() {
            let files = std::mem::take(&mut *ctx.costume_drops);
            self.receive_files(ctx.document, files, ui.ctx());
        } else {
            let loaded = self.inbox.take();
            for asset in loaded {
                self.add_asset(ctx.document, asset);
                ui.ctx().request_repaint();
            }
        }

        let options = rw_paint::paint_svg_options();
        let revision = ctx.document.revision();
        let cache_key = (revision, self.selected);
        if self.paint_cache_key != Some(cache_key) {
            let project = ctx.document.project();
            let assets = ctx.document.assets();
            self.paint_costumes = self.paint_costumes(project, assets, self.selected, &options);
            self.paint_cache_key = Some(cache_key);
        }
        let stage_size = [
            ctx.document.project().stage.width as f32,
            ctx.document.project().stage.height as f32,
        ];
        let can_undo = ctx.document.can_undo();
        let can_redo = ctx.document.can_redo();
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("costume-editor-pane")
                .max_rect(editor_rect),
            |ui| {
                if self.selected.is_some() {
                    self.paint.show(
                        ui,
                        &self.paint_costumes,
                        self.selected,
                        stage_size,
                        ctx.theme,
                        can_undo,
                        can_redo,
                        revision,
                    );
                } else {
                    text::paint(
                        ui.painter(),
                        editor_rect.center(),
                        Align2::CENTER_CENTER,
                        "コスチュームを追加してください",
                        text::NORMAL,
                        false,
                        ctx.theme.text_primary_transparent,
                    );
                }
            },
        );

        // 行や編集画面よりあとに登録し、境目の近くでは幅変更を優先する。
        let splitter = Rect::from_center_size(
            pos2(list_rect.right(), rect.center().y),
            vec2(7.0, rect.height()),
        );
        let splitter_response = ui.interact(
            splitter,
            egui::Id::unique("costume-list-splitter"),
            Sense::drag(),
        );
        if splitter_response.hovered() || splitter_response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if splitter_response.dragged()
            && let Some(pointer) = ui.ctx().pointer_interact_pos()
        {
            self.list_width = Some(clamp_list_width(rect.width(), pointer.x - rect.left()));
        }

        let edits = self.paint.take_edits();
        self.apply_paint_edits(ctx.document, edits);
        match self.paint.take_history() {
            Some(PaintHistory::Undo) => {
                self.pending_rename = None;
                ctx.document.undo();
                self.paint.reload_active();
            }
            Some(PaintHistory::Redo) => {
                self.pending_rename = None;
                ctx.document.redo();
                self.paint.reload_active();
            }
            None => {}
        }

        if self.drag_from.is_some() && ui.input(|input| input.pointer.primary_released()) {
            if let (Some(from), Some(to)) = (self.drag_from.take(), self.drag_target.take()) {
                self.reorder(ctx.document, from, to);
            } else {
                self.drag_from = None;
                self.drag_target = None;
            }
        }

        if let Some(pending) = self.pending_delete.clone() {
            let index =
                ctx.document.project().costumes.iter().position(|costume| {
                    costume.name == pending.name && costume.file == pending.file
                });
            let Some(index) = index else {
                self.pending_delete = None;
                return;
            };
            let mut open = true;
            let mut cancel = false;
            let mut confirm = false;
            let use_text = if pending.dynamic {
                "式から使われている可能性があります"
            } else {
                "ブロックで使われています"
            };
            egui::Window::new("コスチュームを消す")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("「{}」は{use_text}。消しますか？", pending.name));
                    ui.horizontal(|ui| {
                        if ui.button("やめる").clicked() {
                            cancel = true;
                        }
                        if ui.button("消す").clicked() {
                            confirm = true;
                        }
                    });
                });
            if confirm {
                self.delete(ctx.document, index);
            } else if cancel || !open {
                self.pending_delete = None;
            }
        }

        if let Some(pending) = self.pending_rename.clone() {
            let valid = ctx
                .document
                .project()
                .costumes
                .get(pending.index)
                .is_some_and(|costume| {
                    costume.file == pending.file && costume.name == pending.before
                });
            if !valid {
                self.pending_rename = None;
                self.paint.reload_active();
            } else {
                let mut open = true;
                let mut cancel = false;
                let mut confirm = false;
                egui::Window::new("コスチューム名の確認")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ui.ctx(), |ui| {
                        ui.label("式で組み立てる名前と重なる可能性があります。");
                        ui.label(format!(
                            "「{}」から「{}」へ改名しますか？",
                            pending.before, pending.after
                        ));
                        ui.horizontal(|ui| {
                            if ui.button("やめる").clicked() {
                                cancel = true;
                            }
                            if ui.button("改名する").clicked() {
                                confirm = true;
                            }
                        });
                    });
                if confirm {
                    self.pending_rename = None;
                    self.confirm_rename(ctx.document, pending);
                } else if cancel || !open {
                    self.pending_rename = None;
                    self.paint.reload_active();
                }
            }
        }

        if let Some(error) = self.error.as_deref().or_else(|| self.paint.error()) {
            text::paint(
                ui.painter(),
                pos2(rect.left() + 8.0, rect.bottom() - 4.0),
                Align2::LEFT_BOTTOM,
                error,
                text::SMALL,
                false,
                ctx.theme.error_primary,
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn request_asset_file(inbox: AssetInbox, ctx: &egui::Context) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("画像", &["svg", "png", "jpg", "jpeg"])
        .pick_file()
    else {
        return;
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match std::fs::read(&path) {
        Ok(bytes) => inbox.push(LoadedAsset { name, bytes }),
        Err(error) => log::error!("画像を読めませんでした: {error}"),
    }
    ctx.request_repaint();
}

#[cfg(not(target_arch = "wasm32"))]
fn receive_dropped_file(
    inbox: AssetInbox,
    file: egui::DroppedFileHandle,
    name: String,
    ctx: &egui::Context,
) {
    match file.bytes() {
        Ok(bytes) => inbox.push(LoadedAsset { name, bytes }),
        Err(error) => log::error!("画像を読めませんでした: {error}"),
    }
    ctx.request_repaint();
}

#[cfg(target_arch = "wasm32")]
fn request_asset_file(inbox: AssetInbox, ctx: &egui::Context) {
    use wasm_bindgen::{JsCast, closure::Closure};

    let ctx = ctx.clone();

    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Some(body) = document.body() else {
        return;
    };
    let Ok(input) = document.create_element("input") else {
        return;
    };
    let Ok(input) = input.dyn_into::<web_sys::HtmlInputElement>() else {
        return;
    };
    input.set_type("file");
    input.set_accept(".svg,.png,.jpg,.jpeg,image/svg+xml,image/png,image/jpeg");
    input.set_hidden(true);
    let _ = body.append_child(&input);
    let on_change = Closure::once(move |event: web_sys::Event| {
        let input = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok());
        let Some(input) = input else {
            return;
        };
        let file = input.files().and_then(|files| files.item(0));
        input.remove();
        let Some(file) = file else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                inbox.push(LoadedAsset {
                    name: file.name(),
                    bytes: js_sys::Uint8Array::new(&buffer).to_vec(),
                });
                ctx.request_repaint();
            }
        });
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    input.click();
}

#[cfg(target_arch = "wasm32")]
fn receive_dropped_file(
    inbox: AssetInbox,
    file: egui::DroppedFileHandle,
    name: String,
    ctx: &egui::Context,
) {
    let ctx = ctx.clone();
    wasm_bindgen_futures::spawn_local(async move {
        if let Ok(bytes) = file.bytes_async().await {
            inbox.push(LoadedAsset { name, bytes });
            ctx.request_repaint();
        }
    });
}

#[cfg(target_arch = "wasm32")]
pub fn install_paint_fonts() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for (name, bytes) in [
            (
                "Sans Serif",
                include_bytes!("../../rw-paint/assets/fonts/NotoSans-Medium.ttf").as_slice(),
            ),
            (
                "Serif",
                include_bytes!("../../rw-paint/assets/fonts/SourceSerifPro-Regular.ttf").as_slice(),
            ),
            (
                "Handwriting",
                include_bytes!("../../rw-paint/assets/fonts/handlee-regular.ttf").as_slice(),
            ),
            (
                "Marker",
                include_bytes!("../../rw-paint/assets/fonts/Knewave.ttf").as_slice(),
            ),
            (
                "Curly",
                include_bytes!("../../rw-paint/assets/fonts/Griffy-Regular.ttf").as_slice(),
            ),
            (
                "Pixel",
                include_bytes!("../../rw-paint/assets/fonts/Grand9K-Pixel.ttf").as_slice(),
            ),
            (
                "Scratch",
                include_bytes!("../../rw-paint/assets/fonts/ScratchSavers_b2.ttf").as_slice(),
            ),
        ] {
            rw_paint::install_paint_font(name, bytes.to_vec());
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub fn install_paint_fonts() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use ez_core::{BinaryOp, BlockId, Costume, Expr};
    use rw_paint::PaintEdit;

    use crate::{archive::Assets, document::Document};

    fn costume_param_block(name: &str) -> Block {
        let index = Builtin::Queue.param_index("costume").unwrap();
        let mut args = vec![None; Builtin::Queue.params().len()];
        args[index] = Some(Expr::Text {
            value: name.to_owned(),
        });
        Block {
            id: BlockId(1),
            stmt: Stmt::Builtin {
                builtin: Builtin::Queue,
                args,
                outputs: Vec::new(),
            },
        }
    }

    fn svg_bytes(width: u32, shade: &str) -> Arc<[u8]> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="10" viewBox="0 0 {width} 10"><rect width="{width}" height="10" fill="{shade}"/></svg>"#
        );
        Arc::from(svg.into_bytes().into_boxed_slice())
    }

    fn replace_edit(index: usize, bytes: Arc<[u8]>, width: f64, group: Option<u64>) -> PaintEdit {
        PaintEdit::Replace {
            index,
            bytes,
            format: "svg".into(),
            center: [width / 2.0, 5.0],
            bitmap_resolution: 1.0,
            group,
        }
    }

    #[test]
    fn thumbnail_destination_keeps_aspect_and_minimum_thickness() {
        let frame = Rect::from_min_size(pos2(10.0, 20.0), vec2(30.0, 30.0));
        let wide = thumbnail_dest_rect(frame, [64, 16]);
        assert!((wide.width() - 30.0).abs() < 0.001);
        assert!((wide.height() - 7.5).abs() < 0.001);
        assert_eq!(wide.center(), frame.center());

        let thin = thumbnail_dest_rect(frame, [64, 1]);
        assert!((thin.width() - 30.0).abs() < 0.001);
        assert!((thin.height() - 1.0).abs() < 0.001);
        assert_eq!(thin.center(), frame.center());
    }

    #[test]
    fn thumbnail_checker_colors_contrast_with_black_and_white() {
        let luminance = |c: Color32| {
            0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b())
        };
        for mode in [rw_theme::Mode::Light, rw_theme::Mode::Dark] {
            let (light, dark) = thumbnail_checker_colors(mode);
            let l_light = luminance(light);
            let l_dark = luminance(dark);
            assert!(
                l_light > l_dark,
                "{mode:?}: light tile should be brighter than dark tile"
            );
            assert!(
                l_light - l_dark >= 15.0,
                "{mode:?}: checker contrast too low"
            );
            assert!(
                l_dark >= 100.0,
                "{mode:?}: dark tile too dark for black artwork"
            );
        }
        let (dark_light, _) = thumbnail_checker_colors(rw_theme::Mode::Dark);
        assert!(
            luminance(dark_light) <= 210.0,
            "Dark mode checker should stay noticeably dimmer than pure white"
        );
    }

    #[test]
    fn grouped_paint_edits_keep_only_the_outer_image_state() {
        let mut project = crate::document::empty_project();
        project.costumes.push(Costume {
            name: "base".into(),
            file: "base.svg".into(),
            center: [5.0, 5.0],
            size: [10.0, 10.0],
        });
        let mut assets = Assets::default();
        assets.insert("base.svg".into(), svg_bytes(10, "black"));
        let mut document = Document::new(project, assets, None);
        let mut panel = CostumesPanel::default();

        let first = svg_bytes(11, "red");
        let first_file = ez_file::asset_file_name(&first, "svg");
        panel.apply_paint_edits(
            &mut document,
            vec![replace_edit(0, Arc::clone(&first), 11.0, Some(7))],
        );
        let second = svg_bytes(12, "blue");
        let second_file = ez_file::asset_file_name(&second, "svg");
        panel.apply_paint_edits(
            &mut document,
            vec![replace_edit(0, Arc::clone(&second), 12.0, Some(7))],
        );

        assert_eq!(document.project().costumes[0].file, second_file);
        assert_eq!(document.undo_entry_len(0), 1);
        assert!(document.assets().get("base.svg").is_none());
        assert!(document.assets().get(&first_file).is_none());
        assert!(document.assets().get(&second_file).is_some());

        assert!(document.undo());
        assert_eq!(document.project().costumes[0].file, "base.svg");
        assert!(document.assets().get("base.svg").is_some());
        assert!(document.assets().get(&second_file).is_none());
        assert!(!document.undo());

        assert!(document.redo());
        assert_eq!(document.project().costumes[0].file, second_file);
        assert!(document.assets().get(&second_file).is_some());
    }

    #[test]
    fn paint_rename_makes_names_unique() {
        let mut project = crate::document::empty_project();
        for name in ["one", "two"] {
            project.costumes.push(Costume {
                name: name.into(),
                file: format!("{name}.svg"),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
            });
        }
        let mut document = Document::new(project, Assets::default(), None);
        let mut panel = CostumesPanel::default();
        panel.apply_paint_edits(
            &mut document,
            vec![PaintEdit::Rename {
                index: 0,
                name: "two".into(),
            }],
        );
        assert_eq!(document.project().costumes[0].name, "two2");
        assert_eq!(document.project().costumes[1].name, "two");
    }

    fn dynamic_costume_block() -> Block {
        let index = Builtin::Queue.param_index("costume").unwrap();
        let mut args = vec![None; Builtin::Queue.params().len()];
        args[index] = Some(Expr::Binary {
            kind: BinaryOp::Join,
            a: Box::new(Expr::Text {
                value: "Text//".into(),
            }),
            b: Box::new(Expr::Num { value: 1.0 }),
        });
        Block {
            id: BlockId(2),
            stmt: Stmt::Builtin {
                builtin: Builtin::Queue,
                args,
                outputs: Vec::new(),
            },
        }
    }

    #[test]
    fn dynamic_costume_rename_waits_for_confirmation() {
        let mut project = crate::document::empty_project();
        project.costumes.push(Costume {
            name: "Text//0".into(),
            file: "text.svg".into(),
            center: [0.0, 0.0],
            size: [1.0, 1.0],
        });
        project.frame.push(dynamic_costume_block());
        let mut document = Document::new(project, Assets::default(), None);
        let mut panel = CostumesPanel::default();
        panel.apply_paint_edits(
            &mut document,
            vec![PaintEdit::Rename {
                index: 0,
                name: "still".into(),
            }],
        );
        assert_eq!(document.project().costumes[0].name, "Text//0");
        let pending = panel.pending_rename.take().expect("rename confirmation");
        panel.confirm_rename(&mut document, pending);
        assert_eq!(document.project().costumes[0].name, "still");
    }

    #[test]
    fn costume_prefix_detection_follows_constant_joins() {
        let mut project = crate::document::empty_project();
        project.frame.push(dynamic_costume_block());
        assert!(costume_prefix_used(&project, "Text//0"));
        assert!(costume_prefix_used(&project, "Text//anything"));
        assert!(!costume_prefix_used(&project, "Other"));
    }

    #[test]
    fn rename_follows_costume_constants() {
        let mut project = crate::document::empty_project();
        project.frame.push(costume_param_block("wave"));
        project.timeline.lyrics.push(ez_core::Lyric {
            beat: 1.0,
            costume: "wave".into(),
        });
        assert!(costume_name_used(&project, "wave"));
        rename_costume_refs(&mut project, "wave", "ring");
        assert!(!costume_name_used(&project, "wave"));
        assert!(costume_name_used(&project, "ring"));
    }
}
