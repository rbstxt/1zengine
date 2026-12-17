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
use ez_core::{Block, Builtin, Costume, Expr, ParamKind, Project, Stmt};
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

/// プロジェクトと素材を一緒に入れ替える。`Arc` の画素は複製しない。
struct CostumeDocumentEdit {
    project: Project,
    assets: Assets,
}

impl Edit for CostumeDocumentEdit {
    fn apply(&mut self, project: &mut Project) {
        std::mem::swap(project, &mut self.project);
    }

    fn revert(&mut self, project: &mut Project) {
        std::mem::swap(project, &mut self.project);
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        std::mem::swap(assets, &mut self.assets);
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        std::mem::swap(assets, &mut self.assets);
    }
}

fn commit_costumes(
    document: &mut Document,
    project: Project,
    mut assets: Assets,
    group: Option<u64>,
) {
    // 差し替えや削除で参照がなくなった画像は、履歴側だけに残す。
    assets.retain(|name| {
        !is_costume_file_name(name)
            || project.costumes.iter().any(|costume| costume.file == name)
            || project.sounds.iter().any(|sound| sound.file == name)
    });
    let edit = CostumeDocumentEdit { project, assets };
    if let Some(group) = group {
        document.edit_grouped(group, edit);
    } else {
        document.edit(edit);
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

pub struct CostumesPanel {
    paint: PaintEditor,
    selected: Option<usize>,
    search: String,
    generation: Option<u64>,
    measurements: HashMap<String, Option<[f32; 2]>>,
    thumbnails: HashMap<String, Thumb>,
    inbox: AssetInbox,
    pending_delete: Option<usize>,
    drag_from: Option<usize>,
    drag_target: Option<usize>,
    reveal_selected: bool,
    list_width: Option<f32>,
    error: Option<String>,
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
            inbox: AssetInbox::default(),
            pending_delete: None,
            drag_from: None,
            drag_target: None,
            reveal_selected: false,
            list_width: None,
            error: None,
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

fn unique_name(project: &Project, base: &str) -> String {
    let base = if base.trim().is_empty() {
        "コスチューム"
    } else {
        base.trim()
    };
    if !project.costumes.iter().any(|costume| costume.name == base) {
        return base.to_owned();
    }
    for number in 2.. {
        let name = format!("{base}{number}");
        if !project.costumes.iter().any(|costume| costume.name == name) {
            return name;
        }
    }
    unreachable!()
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

impl CostumesPanel {
    /// アプリ全体の戻す/やり直しのあと、編集器を文書へ合わせる。
    pub fn reload_paint(&mut self) {
        self.paint.reload_active();
    }

    pub fn leave(&mut self, document: &mut Document) {
        self.paint.hide();
        let edits = self.paint.take_edits();
        self.apply_paint_edits(document, edits);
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

    fn apply_paint_edits(&mut self, document: &mut Document, edits: Vec<PaintEdit>) {
        if edits.is_empty() {
            return;
        }
        let options = rw_paint::paint_svg_options();
        let mut project = document.project().clone();
        let mut assets = document.assets().clone();
        let mut changed = false;
        let mut group = None;
        let mut mixed_groups = false;
        for edit in edits {
            match edit {
                PaintEdit::Rename { index, name } => {
                    let trimmed = name.trim();
                    if trimmed.is_empty()
                        || project
                            .costumes
                            .get(index)
                            .is_none_or(|c| c.name == trimmed)
                    {
                        continue;
                    }
                    let old = project.costumes[index].name.clone();
                    project.costumes[index].name.clear();
                    project.costumes[index].name.push_str(trimmed);
                    rename_costume_refs(&mut project, &old, trimmed);
                    changed = true;
                    mixed_groups = true;
                }
                PaintEdit::Replace {
                    index,
                    bytes,
                    format,
                    center,
                    bitmap_resolution,
                    group: edit_group,
                } => {
                    if index >= project.costumes.len() {
                        continue;
                    }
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
                    assets.insert(file.clone(), Arc::clone(&bytes));
                    let costume = &mut project.costumes[index];
                    costume.file = file;
                    if format == CostumeFormat::Svg {
                        costume.center = center;
                        costume.size = natural.map(f64::from);
                    } else {
                        let resolution = bitmap_resolution.max(0.000001);
                        costume.center = [center[0] / resolution, center[1] / resolution];
                        costume.size = [
                            f64::from(natural[0]) / resolution,
                            f64::from(natural[1]) / resolution,
                        ];
                    }
                    changed = true;
                    match (group, edit_group) {
                        (None, Some(new_group)) => group = Some(new_group),
                        (Some(old), Some(new_group)) if old == new_group => {}
                        (Some(_), Some(_)) => mixed_groups = true,
                        _ => mixed_groups = true,
                    }
                }
            }
        }
        if changed {
            commit_costumes(
                document,
                project,
                assets,
                (!mixed_groups).then_some(group).flatten(),
            );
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
        let mut project = document.project().clone();
        let mut assets = document.assets().clone();
        let extension = loaded
            .name
            .rsplit('.')
            .next()
            .unwrap_or(format_extension(format));
        let file = ez_file::asset_file_name(&loaded.bytes, extension);
        assets.insert(file.clone(), Arc::from(loaded.bytes.into_boxed_slice()));
        let stem = PathBuf::from(&loaded.name)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "コスチューム".into());
        let name = unique_name(&project, &stem);
        let size = size.map(f64::from);
        project.costumes.push(Costume {
            name,
            file,
            center: [size[0] / 2.0, size[1] / 2.0],
            size,
        });
        let index = project.costumes.len() - 1;
        commit_costumes(document, project, assets, None);
        self.selected = Some(index);
        self.reveal_selected = true;
        self.error = None;
    }

    fn duplicate(&mut self, document: &mut Document, index: usize) {
        let mut project = document.project().clone();
        let Some(costume) = project.costumes.get(index).cloned() else {
            return;
        };
        let mut copy = costume;
        copy.name = unique_name(&project, &copy.name);
        project.costumes.insert(index + 1, copy);
        let assets = document.assets().clone();
        commit_costumes(document, project, assets, None);
        self.selected = Some(index + 1);
        self.reveal_selected = true;
    }

    fn delete(&mut self, document: &mut Document, index: usize) {
        let mut project = document.project().clone();
        if index >= project.costumes.len() {
            return;
        }
        project.costumes.remove(index);
        let remaining = project.costumes.len();
        let assets = document.assets().clone();
        commit_costumes(document, project, assets, None);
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
        let mut project = document.project().clone();
        if from >= project.costumes.len() || to >= project.costumes.len() {
            return;
        }
        let costume = project.costumes.remove(from);
        project.costumes.insert(to, costume);
        let assets = document.assets().clone();
        commit_costumes(document, project, assets, None);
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

    fn measurement_thumb(
        &mut self,
        ui: &Ui,
        rect: Rect,
        source: ThumbSource<'_>,
        options: &resvg::usvg::Options,
        deadline: f64,
    ) {
        let file = source.file;
        if let Some(thumb) = self.thumbnails.get(file) {
            match thumb {
                Thumb::Ready(texture) => {
                    ui.painter().image(
                        texture.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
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
                ui.painter().rect(
                    image_rect,
                    2.0,
                    theme.input_background,
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                let bytes = assets
                    .get(&costume.file)
                    .cloned()
                    .unwrap_or_else(|| self.empty_bytes.clone());
                let format = costume_format(&costume.file, &bytes);
                self.measurement_thumb(
                    ui,
                    image_rect.shrink(1.0),
                    ThumbSource {
                        file: &costume.file,
                        bytes: bytes.clone(),
                        format,
                    },
                    &options,
                    deadline,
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
            self.pending_delete = None;
            self.drag_from = None;
            self.drag_target = None;
            self.error = None;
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
        if delete_requested && let Some(index) = self.selected {
            if ctx
                .document
                .project()
                .costumes
                .get(index)
                .is_some_and(|costume| costume_name_used(ctx.document.project(), &costume.name))
            {
                self.pending_delete = Some(index);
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
        let paint_costumes = {
            let project = ctx.document.project();
            let assets = ctx.document.assets();
            self.paint_costumes(project, assets, self.selected, &options)
        };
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
                        &paint_costumes,
                        self.selected,
                        stage_size,
                        ctx.theme,
                        can_undo,
                        can_redo,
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
                ctx.document.undo();
                self.paint.reload_active();
            }
            Some(PaintHistory::Redo) => {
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

        if let Some(index) = self.pending_delete {
            let mut open = true;
            let mut cancel = false;
            let mut confirm = false;
            let name = ctx
                .document
                .project()
                .costumes
                .get(index)
                .map(|costume| costume.name.clone())
                .unwrap_or_default();
            egui::Window::new("コスチュームを消す")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label(format!(
                        "「{name}」はブロックで使われています。消しますか？"
                    ));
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
    use ez_core::{BlockId, Expr};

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
