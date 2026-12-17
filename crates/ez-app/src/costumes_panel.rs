//! コスチューム一覧と rw-paint の編集画面。

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use egui::{Align2, Rect, Ui, UiBuilder, pos2, vec2};
use ez_core::{BinaryOp, Block, Builtin, Costume, Expr, ParamKind, Project, Stmt};
use ez_render::CostumeFormat;
use rw_paint::{PaintCostume, PaintEdit, PaintEditor, PaintHistory};

use crate::{
    archive::Assets,
    costume_list::{
        self, CostumeListState, CostumeThumbnails, MoveCommand, costume_format, display_rows,
        format_extension, item_order, move_items, name_sorted_indices, new_group_name,
        numbered_batch_names, remap_index, remap_selection, replaced_batch_names,
    },
    document::{Document, Edit},
    panels::{Panel, PanelContext},
    text,
};

const MAX_MEASUREMENTS: usize = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeftTab {
    #[default]
    Code,
    Costumes,
    Sounds,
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

/// 複数件の名前を同時に入れ替える。1件ずつ適用すると参照まで連鎖して変わるため分ける。
struct CostumesRenameEdit {
    changes: Vec<(usize, String, String)>,
}

impl Edit for CostumesRenameEdit {
    fn apply(&mut self, project: &mut Project) {
        for (index, _, after) in &self.changes {
            if let Some(costume) = project.costumes.get_mut(*index) {
                costume.name.clear();
                costume.name.push_str(after);
            }
        }
        let renames: Vec<(String, String)> = self
            .changes
            .iter()
            .map(|(_, before, after)| (before.clone(), after.clone()))
            .collect();
        rename_costume_refs_many(project, &renames);
    }

    fn revert(&mut self, project: &mut Project) {
        for (index, before, _) in &self.changes {
            if let Some(costume) = project.costumes.get_mut(*index) {
                costume.name.clear();
                costume.name.push_str(before);
            }
        }
        let renames: Vec<(String, String)> = self
            .changes
            .iter()
            .map(|(_, before, after)| (after.clone(), before.clone()))
            .collect();
        rename_costume_refs_many(project, &renames);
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

/// コスチューム列全体の差分。一括操作を1回の履歴にするため、並びとグループだけをまとめて持つ。
struct CostumesEdit {
    before: Vec<Costume>,
    after: Vec<Costume>,
    removed_assets: Vec<(String, Arc<[u8]>)>,
}

impl CostumesEdit {
    fn new(project: &Project, assets: &Assets, after: Vec<Costume>) -> Self {
        let after_files: HashSet<&str> = after
            .iter()
            .map(|costume| costume.file.as_str())
            .chain(project.sounds.iter().map(|sound| sound.file.as_str()))
            .collect();
        let mut removed_files = BTreeSet::new();
        for costume in &project.costumes {
            if !after_files.contains(costume.file.as_str()) {
                removed_files.insert(costume.file.clone());
            }
        }
        let removed_assets = removed_files
            .into_iter()
            .filter_map(|file| assets.get(&file).cloned().map(|bytes| (file, bytes)))
            .collect();
        Self {
            before: project.costumes.clone(),
            after,
            removed_assets,
        }
    }
}

impl Edit for CostumesEdit {
    /// グループだけの変更ではステージを作り直さない。
    fn affects_stage(&self) -> bool {
        self.before.len() != self.after.len()
            || self.before.iter().zip(&self.after).any(|(before, after)| {
                before.name != after.name
                    || before.file != after.file
                    || before.center != after.center
                    || before.size != after.size
            })
    }

    fn apply(&mut self, project: &mut Project) {
        project.costumes.clone_from(&self.after);
    }

    fn revert(&mut self, project: &mut Project) {
        project.costumes.clone_from(&self.before);
    }

    fn apply_assets(&mut self, assets: &mut Assets) {
        for (file, _) in &self.removed_assets {
            assets.remove(file);
        }
    }

    fn revert_assets(&mut self, assets: &mut Assets) {
        for (file, bytes) in &self.removed_assets {
            assets.insert(file.clone(), Arc::clone(bytes));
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BatchRenameMode {
    Numbered,
    Replace,
}

struct BatchRenameState {
    indices: Vec<usize>,
    mode: BatchRenameMode,
    prefix: String,
    find: String,
    replace: String,
    confirm_dynamic: bool,
}

struct GroupRenameState {
    before: String,
    name: String,
}

pub struct CostumesPanel {
    paint: PaintEditor,
    selected: Option<usize>,
    /// 前フレーム末尾の (名前, file)。戻す・やり直しのあと選択を同じコスチュームへ写すため。
    tracked_costumes: Vec<(String, String)>,
    generation: Option<u64>,
    measurements: HashMap<String, Option<[f32; 2]>>,
    thumbnails: CostumeThumbnails,
    list: CostumeListState,
    paint_cache_key: Option<(u64, Option<usize>)>,
    paint_costumes: Vec<PaintCostume>,
    inbox: AssetInbox,
    pending_delete: Option<PendingDelete>,
    pending_batch_delete: Option<Vec<usize>>,
    batch_rename: Option<BatchRenameState>,
    group_rename: Option<GroupRenameState>,
    error: Option<String>,
    pending_rename: Option<PendingRename>,
    empty_bytes: Arc<[u8]>,
}

impl Default for CostumesPanel {
    fn default() -> Self {
        Self {
            paint: PaintEditor::default(),
            selected: None,
            tracked_costumes: Vec::new(),
            generation: None,
            measurements: HashMap::new(),
            thumbnails: CostumeThumbnails::default(),
            list: CostumeListState::default(),
            paint_cache_key: None,
            paint_costumes: Vec::new(),
            inbox: AssetInbox::default(),
            pending_delete: None,
            pending_batch_delete: None,
            batch_rename: None,
            group_rename: None,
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

fn costumes_signature(project: &Project) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    project.costumes.len().hash(&mut hasher);
    for costume in &project.costumes {
        costume.name.hash(&mut hasher);
        costume.file.hash(&mut hasher);
        // グループはペイント欄の絵に関係しないため、署名には入れない。
        for value in costume.center.iter().chain(costume.size.iter()) {
            value.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn batch_rename_dynamic(project: &Project, state: &BatchRenameState) -> bool {
    let selected: BTreeSet<usize> = state.indices.iter().copied().collect();
    if selected
        .iter()
        .any(|&index| index >= project.costumes.len())
    {
        return false;
    }
    let names: Vec<String> = project
        .costumes
        .iter()
        .map(|costume| costume.name.clone())
        .collect();
    let renamed = match state.mode {
        BatchRenameMode::Numbered => numbered_batch_names(&names, &selected, &state.prefix),
        BatchRenameMode::Replace => {
            replaced_batch_names(&names, &selected, &state.find, &state.replace)
        }
    };
    renamed.into_iter().any(|(index, after)| {
        let before = &project.costumes[index].name;
        before != &after
            && (costume_prefix_used(project, before) || costume_prefix_used(project, &after))
    })
}

/// 生成専用の素材を一覧から外す。現在の `.1z` には入らないが、将来の印に備える。
fn user_costume(costume: &Costume) -> bool {
    !costume.name.starts_with("__1z") && !costume.file.starts_with("__1z")
}

fn unique_name_except(project: &Project, base: &str, ignore: Option<usize>) -> String {
    let base = if base.trim().is_empty() {
        "costume"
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

fn renamed_value<'a>(renames: &'a [(String, String)], value: &str) -> Option<&'a str> {
    renames
        .iter()
        .find(|(before, _)| before.as_str() == value)
        .map(|(_, after)| after.as_str())
}

fn rename_many_in_args(builtin: Builtin, args: &mut [Option<Expr>], renames: &[(String, String)]) {
    for (param, arg) in builtin.params().iter().zip(args.iter_mut()) {
        if param.kind == ParamKind::Costume
            && let Some(Expr::Text { value }) = arg
            && let Some(after) = renamed_value(renames, value)
        {
            value.clear();
            value.push_str(after);
        }
    }
}

fn rename_many_in_blocks(blocks: &mut [Block], renames: &[(String, String)]) {
    for block in blocks {
        match &mut block.stmt {
            Stmt::Builtin { builtin, args, .. } => rename_many_in_args(*builtin, args, renames),
            Stmt::If {
                then, otherwise, ..
            } => {
                rename_many_in_blocks(then, renames);
                rename_many_in_blocks(otherwise, renames);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                rename_many_in_blocks(body, renames);
            }
            _ => {}
        }
    }
}

/// 複数件の定数参照を1回で入れ替える。`a -> b` と `b -> c` が混ざっても連鎖しない。
fn rename_costume_refs_many(project: &mut Project, renames: &[(String, String)]) {
    rename_many_in_blocks(&mut project.init, renames);
    rename_many_in_blocks(&mut project.frame, renames);
    for function in &mut project.functions {
        rename_many_in_blocks(&mut function.body, renames);
    }
    for lyric in &mut project.timeline.lyrics {
        if let Some(after) = renamed_value(renames, &lyric.costume) {
            lyric.costume.clear();
            lyric.costume.push_str(after);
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

fn unique_name_in_used(used: &mut HashSet<String>, base: &str) -> String {
    let base = if base.trim().is_empty() {
        "costume"
    } else {
        base.trim()
    };
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    for number in 2.. {
        let candidate = format!("{base}{number}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

impl CostumesPanel {
    /// アプリ全体の戻す/やり直しのあと、編集器を文書へ合わせる。
    pub fn reload_paint(&mut self) {
        self.paint.reload_active();
    }

    fn costume_keys(costumes: &[Costume]) -> Vec<(String, String)> {
        costumes
            .iter()
            .map(|costume| (costume.name.clone(), costume.file.clone()))
            .collect()
    }

    /// 前フレームから並びが変わっていたら、選択と編集中のコスチュームを中身で追う。
    fn reconcile_selection(&mut self, costumes: &[Costume]) {
        let keys = Self::costume_keys(costumes);
        if !self.tracked_costumes.is_empty() && self.tracked_costumes != keys {
            let before = std::mem::take(&mut self.tracked_costumes);
            self.list.selection = remap_selection(&before, &self.list.selection, &keys);
            self.selected = remap_index(&before, self.selected, &keys);
            self.list.anchor = remap_index(&before, self.list.anchor, &keys);
        }
        self.tracked_costumes = keys;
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
        if self.measurements.len() >= MAX_MEASUREMENTS {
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
                    self.thumbnails.defer(&before_file, &after_file);
                }
            }
        }
        if reload_for_unique_name {
            self.paint.reload_active();
        }
    }

    fn add_asset(&mut self, document: &mut Document, loaded: LoadedAsset) {
        if !is_costume_file_name(&loaded.name) {
            self.error = Some(format!(
                "Only SVG, PNG and JPEG files can be added: {}",
                loaded.name
            ));
            return;
        }
        let format = costume_format(&loaded.name, &loaded.bytes);
        let options = rw_paint::paint_svg_options();
        let Some(size) = ez_render::measure_costume(&loaded.bytes, format, &options) else {
            self.error = Some(format!("Could not read image: {}", loaded.name));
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
            .unwrap_or_else(|| "costume".into());
        let (index, edit) = {
            let project = document.project();
            let name = unique_name(project, &stem);
            let size = size.map(f64::from);
            let bytes: Arc<[u8]> = Arc::from(loaded.bytes.into_boxed_slice());
            let present_before = document.assets().get(&file).is_some();
            let costume = Costume {
                group: None,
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
        self.list.selection = BTreeSet::from([index]);
        self.list.anchor = Some(index);
        self.list.reveal_selected = true;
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
        self.list.selection = BTreeSet::from([index + 1]);
        self.list.anchor = Some(index + 1);
        self.list.reveal_selected = true;
    }

    fn add_blank(&mut self, document: &mut Document) {
        const EMPTY_COSTUME_SVG: &[u8] = include_bytes!(
            "../../../assets/gui/lib/default-project/cd21514d0531fdffb22204e0ec5ed84a.svg"
        );
        let bytes_vec = EMPTY_COSTUME_SVG.to_vec();
        let options = rw_paint::paint_svg_options();
        let Some(size) = ez_render::measure_costume(&bytes_vec, CostumeFormat::Svg, &options)
        else {
            self.error = Some("Could not create a blank costume".into());
            return;
        };
        let bytes: Arc<[u8]> = Arc::from(bytes_vec.into_boxed_slice());
        let file = ez_file::asset_file_name(bytes.as_ref(), "svg");
        let (index, edit) = {
            let project = document.project();
            let present_before = document.assets().get(&file).is_some();
            let costume = Costume {
                group: None,
                name: unique_name(project, "costume"),
                file: file.clone(),
                center: [0.0, 0.0],
                size: size.map(f64::from),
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
        self.list.selection = BTreeSet::from([index]);
        self.list.anchor = Some(index);
        self.list.reveal_selected = true;
        self.error = None;
    }

    fn export(&mut self, document: &Document, index: usize) {
        let prepared = (|| {
            let costume = document.project().costumes.get(index)?;
            let bytes = document.assets().get(&costume.file)?.clone();
            let extension = costume
                .file
                .rsplit('.')
                .next()
                .filter(|extension| !extension.is_empty())
                .unwrap_or("bin");
            Some((export_file_name(&costume.name, extension), bytes))
        })();
        let Some((file_name, bytes)) = prepared else {
            self.error = Some("Could not export the costume".into());
            return;
        };
        if let Err(error) = save_exported_costume(&file_name, &bytes) {
            self.error = Some(error);
        } else {
            self.error = None;
        }
    }

    fn request_delete(&mut self, document: &mut Document, index: usize) {
        let Some(costume) = document.project().costumes.get(index) else {
            return;
        };
        let name = costume.name.clone();
        let file = costume.file.clone();
        let constant = costume_name_used(document.project(), &name);
        let dynamic = costume_prefix_used(document.project(), &name);
        if constant || dynamic {
            self.pending_delete = Some(PendingDelete {
                name,
                file,
                dynamic: dynamic && !constant,
            });
        } else {
            self.delete(document, index);
        }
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
        self.list.selection = self.selected.into_iter().collect();
        self.list.anchor = self.selected;
        self.pending_delete = None;
    }

    fn affected(&self, index: usize) -> BTreeSet<usize> {
        if self.list.selection.contains(&index) {
            self.list.selection.clone()
        } else {
            BTreeSet::from([index])
        }
    }

    fn display_order(&self, project: &Project) -> Vec<usize> {
        let visible: Vec<usize> = project
            .costumes
            .iter()
            .enumerate()
            .filter_map(|(index, costume)| user_costume(costume).then_some(index))
            .collect();
        let rows = display_rows(&project.costumes, &visible, &self.list.closed_groups, "");
        item_order(&rows)
    }

    /// `order` は変更前の添字を並べたもの。選択中の添字も同じ対応で新しい位置へ写す。
    fn apply_order(&mut self, document: &mut Document, order: Vec<usize>) {
        let prepared = {
            let project = document.project();
            if order.len() != project.costumes.len()
                || order.iter().copied().collect::<HashSet<_>>().len() != order.len()
                || order.iter().any(|&index| index >= project.costumes.len())
            {
                return;
            }
            let after: Vec<Costume> = order
                .iter()
                .map(|&index| project.costumes[index].clone())
                .collect();
            if after == project.costumes {
                return;
            }
            CostumesEdit::new(project, document.assets(), after)
        };
        let old_selection = self.list.selection.clone();
        let old_active = self.selected;
        document.edit(prepared);
        let mut new_position = HashMap::new();
        for (position, old_index) in order.iter().enumerate() {
            new_position.insert(*old_index, position);
        }
        self.list.selection = old_selection
            .iter()
            .filter_map(|index| new_position.get(index).copied())
            .collect();
        self.selected = old_active
            .and_then(|index| new_position.get(&index).copied())
            .or_else(|| self.list.selection.iter().next().copied());
        self.list.anchor = self
            .list
            .anchor
            .and_then(|index| new_position.get(&index).copied());
        self.list.reveal_selected = true;
    }

    fn apply_reorder(
        &mut self,
        document: &mut Document,
        moving: BTreeSet<usize>,
        insertion: usize,
    ) {
        let order = self.display_order(document.project());
        if order.len() != document.project().costumes.len() {
            return;
        }
        let next = move_items(&order, &moving, insertion);
        self.apply_order(document, next);
    }

    fn apply_move(
        &mut self,
        document: &mut Document,
        moving: BTreeSet<usize>,
        command: MoveCommand,
    ) {
        let order = self.display_order(document.project());
        if order.len() != document.project().costumes.len() || moving.is_empty() {
            return;
        }
        let insertion = match command {
            MoveCommand::Top => 0,
            MoveCommand::Bottom => order.len(),
            MoveCommand::Step(step) if step < 0 => moving
                .iter()
                .filter_map(|index| order.iter().position(|item| item == index))
                .min()
                .map_or(0, |position| position.saturating_sub(1)),
            MoveCommand::Step(_) => moving
                .iter()
                .filter_map(|index| order.iter().position(|item| item == index))
                .max()
                .map_or(order.len(), |position| (position + 2).min(order.len())),
        };
        let next = move_items(&order, &moving, insertion);
        self.apply_order(document, next);
    }

    fn duplicate_many(&mut self, document: &mut Document, indices: BTreeSet<usize>) {
        if indices.len() == 1
            && let Some(&index) = indices.iter().next()
        {
            self.duplicate(document, index);
            return;
        }
        let prepared = {
            let project = document.project();
            if indices.iter().any(|&index| index >= project.costumes.len()) {
                return;
            }
            let mut used: HashSet<String> = project
                .costumes
                .iter()
                .map(|costume| costume.name.clone())
                .collect();
            let mut after = Vec::with_capacity(project.costumes.len() + indices.len());
            let mut new_selection = BTreeSet::new();
            for (index, costume) in project.costumes.iter().enumerate() {
                after.push(costume.clone());
                if indices.contains(&index) {
                    let mut copy = costume.clone();
                    copy.name = unique_name_in_used(&mut used, &copy.name);
                    after.push(copy);
                    new_selection.insert(after.len() - 1);
                }
            }
            (
                CostumesEdit::new(project, document.assets(), after),
                new_selection,
            )
        };
        let (edit, new_selection) = prepared;
        document.edit(edit);
        self.list.selection = new_selection;
        self.selected = self.list.selection.iter().next().copied();
        self.list.anchor = self.selected;
        self.list.reveal_selected = true;
    }

    fn request_delete_many(&mut self, document: &mut Document, indices: BTreeSet<usize>) {
        if indices.len() == 1
            && let Some(&index) = indices.iter().next()
        {
            self.request_delete(document, index);
            return;
        }
        let used = indices.iter().any(|&index| {
            document
                .project()
                .costumes
                .get(index)
                .is_some_and(|costume| {
                    costume_name_used(document.project(), &costume.name)
                        || costume_prefix_used(document.project(), &costume.name)
                })
        });
        if used {
            self.pending_batch_delete = Some(indices.iter().copied().collect());
        } else {
            self.delete_many(document, indices);
        }
    }

    fn delete_many(&mut self, document: &mut Document, indices: BTreeSet<usize>) {
        if indices.len() == 1
            && let Some(&index) = indices.iter().next()
        {
            self.delete(document, index);
            return;
        }
        let prepared = {
            let project = document.project();
            let remaining_user = project
                .costumes
                .iter()
                .enumerate()
                .filter(|(index, costume)| !indices.contains(index) && user_costume(costume))
                .count();
            if remaining_user == 0 {
                self.error = Some("At least one costume is required".into());
                return;
            }
            let after: Vec<Costume> = project
                .costumes
                .iter()
                .enumerate()
                .filter(|(index, _)| !indices.contains(index))
                .map(|(_, costume)| costume.clone())
                .collect();
            CostumesEdit::new(project, document.assets(), after)
        };
        document.edit(prepared);
        self.list.selection.clear();
        self.list.anchor = None;
        self.selected = None;
        self.pending_batch_delete = None;
    }

    fn export_many(&mut self, document: &Document, indices: BTreeSet<usize>) {
        if indices.len() == 1
            && let Some(&index) = indices.iter().next()
        {
            self.export(document, index);
            return;
        }
        let mut files = Vec::new();
        let mut used_names = HashSet::new();
        for &index in &indices {
            let Some(costume) = document.project().costumes.get(index) else {
                continue;
            };
            let Some(bytes) = document.assets().get(&costume.file).cloned() else {
                continue;
            };
            let extension = costume
                .file
                .rsplit('.')
                .next()
                .filter(|extension| !extension.is_empty())
                .unwrap_or("bin");
            let mut file_name = export_file_name(&costume.name, extension);
            if !used_names.insert(file_name.clone()) {
                let (stem, extension) = file_name.rsplit_once('.').map_or(
                    (file_name.clone(), "bin".to_owned()),
                    |(stem, extension)| (stem.to_owned(), extension.to_owned()),
                );
                for number in 2.. {
                    file_name = format!("{stem}{number}.{extension}");
                    if used_names.insert(file_name.clone()) {
                        break;
                    }
                }
            }
            files.push((file_name, bytes));
        }
        if files.is_empty() {
            self.error = Some("Could not export the costumes".into());
            return;
        }
        if let Err(error) = save_exported_costumes(&files) {
            self.error = Some(error);
        } else {
            self.error = None;
        }
    }

    fn group_selected(&mut self, document: &mut Document) {
        let indices = self.list.selection.clone();
        let prepared = {
            let project = document.project();
            if indices.is_empty() || indices.iter().any(|&index| index >= project.costumes.len()) {
                return;
            }
            let groups: HashSet<String> = project
                .costumes
                .iter()
                .filter_map(|costume| costume.group.clone())
                .collect();
            let group = new_group_name(&groups);
            let mut after = project.costumes.clone();
            for &index in &indices {
                after[index].group = Some(group.clone());
            }
            (CostumesEdit::new(project, document.assets(), after), group)
        };
        let (edit, group) = prepared;
        document.edit(edit);
        self.list.closed_groups.remove(&group);
    }

    fn ungroup_indices(&mut self, document: &mut Document, indices: &BTreeSet<usize>) {
        let prepared = {
            let project = document.project();
            let mut after = project.costumes.clone();
            let mut changed = false;
            for &index in indices {
                if let Some(costume) = after.get_mut(index) {
                    changed |= costume.group.take().is_some();
                }
            }
            if !changed {
                return;
            }
            CostumesEdit::new(project, document.assets(), after)
        };
        document.edit(prepared);
    }

    fn ungroup_named(&mut self, document: &mut Document, group: &str) {
        let indices: BTreeSet<usize> = document
            .project()
            .costumes
            .iter()
            .enumerate()
            .filter_map(|(index, costume)| {
                (costume.group.as_deref() == Some(group)).then_some(index)
            })
            .collect();
        self.ungroup_indices(document, &indices);
    }

    fn rename_group_confirm(&mut self, document: &mut Document, state: GroupRenameState) {
        let requested = state.name.trim();
        if requested.is_empty() || requested == state.before {
            return;
        }
        let prepared = {
            let project = document.project();
            let used: HashSet<String> = project
                .costumes
                .iter()
                .filter_map(|costume| costume.group.clone())
                .filter(|group| group != &state.before)
                .collect();
            let mut name = requested.to_owned();
            if used.contains(&name) {
                for number in 2.. {
                    let candidate = format!("{requested}{number}");
                    if !used.contains(&candidate) {
                        name = candidate;
                        break;
                    }
                }
            }
            let mut after = project.costumes.clone();
            let mut changed = false;
            for costume in &mut after {
                if costume.group.as_deref() == Some(state.before.as_str()) {
                    costume.group = Some(name.clone());
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            (CostumesEdit::new(project, document.assets(), after), name)
        };
        let (edit, name) = prepared;
        let was_closed = self.list.closed_groups.remove(&state.before);
        document.edit(edit);
        if was_closed {
            self.list.closed_groups.insert(name);
        }
    }

    fn sort_by_name(&mut self, document: &mut Document) {
        let names: Vec<String> = document
            .project()
            .costumes
            .iter()
            .map(|costume| costume.name.clone())
            .collect();
        let order = name_sorted_indices(&names);
        self.apply_order(document, order);
    }

    fn apply_batch_rename(&mut self, document: &mut Document, state: BatchRenameState) {
        let selected: BTreeSet<usize> = state.indices.iter().copied().collect();
        let prepared = {
            let project = document.project();
            if selected
                .iter()
                .any(|&index| index >= project.costumes.len())
            {
                return;
            }
            let names: Vec<String> = project
                .costumes
                .iter()
                .map(|costume| costume.name.clone())
                .collect();
            let renamed = match state.mode {
                BatchRenameMode::Numbered => numbered_batch_names(&names, &selected, &state.prefix),
                BatchRenameMode::Replace => {
                    replaced_batch_names(&names, &selected, &state.find, &state.replace)
                }
            };
            let mut changes = Vec::new();
            for (index, after) in renamed {
                let before = project.costumes[index].name.clone();
                if before != after {
                    changes.push((index, before, after));
                }
            }
            if changes.is_empty() {
                return;
            }
            CostumesRenameEdit { changes }
        };
        document.edit(prepared);
        self.paint.reload_active();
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
                self.error = Some(format!("Only SVG, PNG and JPEG files can be added: {name}"));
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
}

fn export_file_name(name: &str, extension: &str) -> String {
    let mut clean = String::new();
    for ch in name.trim().chars() {
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            clean.push('_');
        } else {
            clean.push(ch);
        }
    }
    if clean.is_empty() {
        clean.push_str("costume");
    }
    format!("{clean}.{extension}")
}

#[cfg(not(target_arch = "wasm32"))]
fn save_exported_costume(file_name: &str, bytes: &[u8]) -> Result<(), String> {
    let Some(path) = rfd::FileDialog::new().set_file_name(file_name).save_file() else {
        return Ok(());
    };
    std::fs::write(&path, bytes).map_err(|error| format!("Could not save the costume: {error}"))
}

#[cfg(target_arch = "wasm32")]
fn save_exported_costume(file_name: &str, bytes: &[u8]) -> Result<(), String> {
    crate::files::download_bytes(file_name, bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn unique_export_path(directory: &std::path::Path, file_name: &str) -> PathBuf {
    let path = directory.join(file_name);
    if !path.exists() {
        return path;
    }
    let (stem, extension) = file_name
        .rsplit_once('.')
        .map_or((file_name, ""), |(stem, extension)| (stem, extension));
    for number in 2.. {
        let candidate = if extension.is_empty() {
            directory.join(format!("{stem}{number}"))
        } else {
            directory.join(format!("{stem}{number}.{extension}"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

#[cfg(not(target_arch = "wasm32"))]
fn save_exported_costumes(files: &[(String, Arc<[u8]>)]) -> Result<(), String> {
    let Some(directory) = rfd::FileDialog::new().pick_folder() else {
        return Ok(());
    };
    for (file_name, bytes) in files {
        let path = unique_export_path(&directory, file_name);
        std::fs::write(&path, bytes)
            .map_err(|error| format!("Could not save the costumes: {error}"))?;
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn save_exported_costumes(files: &[(String, Arc<[u8]>)]) -> Result<(), String> {
    for (file_name, bytes) in files {
        crate::files::download_bytes(file_name, bytes)?;
    }
    Ok(())
}

impl Panel for CostumesPanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        if self.generation != Some(ctx.document_generation) {
            self.paint.reset();
            self.generation = Some(ctx.document_generation);
            self.selected = None;
            self.measurements.clear();
            self.thumbnails.clear();
            self.list.reset();
            self.paint_cache_key = None;
            self.paint_costumes.clear();
            self.pending_delete = None;
            self.pending_batch_delete = None;
            self.batch_rename = None;
            self.group_rename = None;
            self.error = None;
            self.pending_rename = None;
            self.tracked_costumes.clear();
        }
        self.reconcile_selection(&ctx.document.project().costumes);

        let rect = ui.max_rect();
        rw_gui::asset_list::draw_wrapper(ui.painter(), rect, ctx.theme);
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
        self.list.selection.retain(|index| visible.contains(index));
        if self.list.selection.is_empty()
            && let Some(index) = self.selected.filter(|index| visible.contains(index))
        {
            self.list.selection.insert(index);
            self.list.anchor = Some(index);
        }
        if self
            .selected
            .is_some_and(|index| !self.list.selection.contains(&index))
            && !self.list.selection.is_empty()
        {
            self.selected = self.list.selection.iter().next().copied();
        }

        let left_width = rw_gui::asset_list::selector_width_for(
            ui.ctx(),
            rw_gui::asset_list::AssetKind::Costumes,
            rect.width(),
        );
        let list_rect = Rect::from_min_size(rect.min, vec2(left_width, rect.height()));
        let editor_rect =
            Rect::from_min_max(pos2(rect.left() + left_width + 1.0, rect.top()), rect.max);
        rw_gui::asset_list::draw_detail_border(ui.painter(), editor_rect, ctx.theme);

        let outcome = ui
            .scope_builder(
                UiBuilder::new()
                    .id_salt("costume-list-pane")
                    .max_rect(list_rect),
                |ui| {
                    costume_list::show(
                        ui,
                        &mut self.list,
                        &mut self.thumbnails,
                        &ctx.document.project().costumes,
                        ctx.document.assets(),
                        &visible,
                        self.selected,
                        ctx.theme,
                    )
                },
            )
            .inner;
        if let Some(index) = outcome.selected {
            self.selected = Some(index);
        }
        if outcome.upload {
            request_asset_file(self.inbox.clone(), ui.ctx());
        }
        if outcome.paint {
            self.add_blank(ctx.document);
            ui.ctx().request_repaint();
        }
        if let Some(index) = outcome.duplicate {
            let affected = self.affected(index);
            self.duplicate_many(ctx.document, affected);
            ui.ctx().request_repaint();
        }
        if let Some(index) = outcome.export {
            let affected = self.affected(index);
            self.export_many(ctx.document, affected);
        }
        if let Some(index) = outcome.delete {
            let affected = self.affected(index);
            self.request_delete_many(ctx.document, affected);
        }
        if let Some(request) = outcome.reorder {
            self.apply_reorder(ctx.document, request.moving, request.insertion);
        }
        if let Some(request) = outcome.move_request {
            self.apply_move(ctx.document, request.moving, request.command);
        }
        if outcome.group_selection {
            self.group_selected(ctx.document);
        }
        if outcome.ungroup_selection {
            let indices = self.list.selection.clone();
            self.ungroup_indices(ctx.document, &indices);
        }
        if outcome.rename_selection {
            let indices = self.list.selection.iter().copied().collect();
            self.batch_rename = Some(BatchRenameState {
                indices,
                mode: BatchRenameMode::Numbered,
                prefix: "costume".into(),
                find: String::new(),
                replace: String::new(),
                confirm_dynamic: false,
            });
        }
        if let Some(group) = outcome.rename_group {
            self.group_rename = Some(GroupRenameState {
                name: group.clone(),
                before: group,
            });
        }
        if let Some(group) = outcome.ungroup_group {
            self.ungroup_named(ctx.document, &group);
        }
        if outcome.sort_by_name {
            self.sort_by_name(ctx.document);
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
        let costume_revision = costumes_signature(ctx.document.project());
        let cache_key = (costume_revision, self.selected);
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
                        costume_revision,
                    );
                } else {
                    text::paint(
                        ui.painter(),
                        editor_rect.center(),
                        Align2::CENTER_CENTER,
                        "Add a costume",
                        text::NORMAL,
                        false,
                        ctx.theme.text_primary_transparent,
                    );
                }
            },
        );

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
                "may be used by an expression"
            } else {
                "is used by blocks"
            };
            egui::Window::new("Delete Costume")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("\"{}\" {use_text}. Delete it?", pending.name));
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                        if ui.button("Delete").clicked() {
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

        if let Some(indices) = self.pending_batch_delete.clone() {
            let mut open = true;
            let mut cancel = false;
            let mut confirm = false;
            egui::Window::new("Delete Costumes")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label("Some selected costumes are used by blocks or expressions.");
                    ui.label("Delete them?");
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                        if ui.button("Delete").clicked() {
                            confirm = true;
                        }
                    });
                });
            if confirm {
                self.delete_many(ctx.document, indices.iter().copied().collect());
            } else if cancel || !open {
                self.pending_batch_delete = None;
            }
        }

        if self.batch_rename.is_some() {
            let mut open = true;
            let mut cancel = false;
            let mut confirm = false;
            let dynamic = self
                .batch_rename
                .as_ref()
                .is_some_and(|state| batch_rename_dynamic(ctx.document.project(), state));
            if let Some(state) = self.batch_rename.as_mut() {
                egui::Window::new("Rename Costumes")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ui.ctx(), |ui| {
                        ui.label(format!("{} selected", state.indices.len()));
                        ui.radio_value(&mut state.mode, BatchRenameMode::Numbered, "Numbered");
                        ui.horizontal(|ui| {
                            ui.label("Prefix");
                            ui.text_edit_singleline(&mut state.prefix);
                        });
                        ui.radio_value(
                            &mut state.mode,
                            BatchRenameMode::Replace,
                            "Find and replace",
                        );
                        ui.horizontal(|ui| {
                            ui.label("Find");
                            ui.text_edit_singleline(&mut state.find);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Replace");
                            ui.text_edit_singleline(&mut state.replace);
                        });
                        if dynamic {
                            ui.colored_label(
                                egui::Color32::from_rgb(190, 45, 45),
                                "Some names may overlap dynamically joined names.",
                            );
                            ui.checkbox(&mut state.confirm_dynamic, "Rename anyway");
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                            let input_ready =
                                state.mode == BatchRenameMode::Numbered || !state.find.is_empty();
                            if ui
                                .add_enabled(
                                    input_ready && (!dynamic || state.confirm_dynamic),
                                    egui::Button::new("Rename"),
                                )
                                .clicked()
                            {
                                confirm = true;
                            }
                        });
                    });
            }
            if confirm && let Some(state) = self.batch_rename.take() {
                self.apply_batch_rename(ctx.document, state);
            } else if cancel || !open {
                self.batch_rename = None;
            }
        }

        if self.group_rename.is_some() {
            let mut open = true;
            let mut cancel = false;
            let mut confirm = false;
            if let Some(state) = self.group_rename.as_mut() {
                egui::Window::new("Rename Group")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ui.ctx(), |ui| {
                        ui.label("Group name");
                        ui.text_edit_singleline(&mut state.name);
                        ui.horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                            if ui.button("Rename").clicked() {
                                confirm = true;
                            }
                        });
                    });
            }
            if confirm && let Some(state) = self.group_rename.take() {
                self.rename_group_confirm(ctx.document, state);
            } else if cancel || !open {
                self.group_rename = None;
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
                egui::Window::new("Rename Costume")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ui.ctx(), |ui| {
                        ui.label("The new name may overlap a dynamically joined name.");
                        ui.label(format!(
                            "Rename \"{}\" to \"{}\"?",
                            pending.before, pending.after
                        ));
                        ui.horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                            if ui.button("Rename").clicked() {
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
        // このフレームの編集を反映した並びを次フレームの基準にする。
        self.tracked_costumes = Self::costume_keys(&ctx.document.project().costumes);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn request_asset_file(inbox: AssetInbox, ctx: &egui::Context) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Images", &["svg", "png", "jpg", "jpeg"])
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
        Err(error) => log::error!("Could not read image: {error}"),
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
        Err(error) => log::error!("Could not read image: {error}"),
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

    fn keyed_costume(name: &str) -> Costume {
        Costume {
            group: None,
            name: name.into(),
            file: format!("{name}.svg"),
            center: [0.0, 0.0],
            size: [1.0, 1.0],
        }
    }

    #[test]
    fn selection_and_editing_costume_follow_identity_after_undo() {
        let mut panel = CostumesPanel {
            tracked_costumes: CostumesPanel::costume_keys(&[
                keyed_costume("a"),
                keyed_costume("b"),
                keyed_costume("c"),
            ]),
            selected: Some(1),
            ..Default::default()
        };
        panel.list.selection = BTreeSet::from([1, 2]);
        panel.list.anchor = Some(2);
        // グループを動かして戻すと並びだけが変わる。
        panel.reconcile_selection(&[keyed_costume("b"), keyed_costume("a"), keyed_costume("c")]);
        assert_eq!(panel.selected, Some(0));
        assert_eq!(panel.list.selection, BTreeSet::from([0, 2]));
        assert_eq!(panel.list.anchor, Some(2));

        // なくなったコスチュームは選択から外れる。
        panel.reconcile_selection(&[keyed_costume("a"), keyed_costume("c")]);
        assert_eq!(panel.selected, None);
        assert_eq!(panel.list.selection, BTreeSet::from([1]));
        assert_eq!(panel.list.anchor, Some(1));
    }

    #[test]
    fn grouped_paint_edits_keep_only_the_outer_image_state() {
        let mut project = crate::document::empty_project();
        project.costumes.push(Costume {
            group: None,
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
                group: None,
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
            group: None,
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

    fn constant_costume(block: &Block) -> &str {
        let Stmt::Builtin { args, .. } = &block.stmt else {
            panic!("not a builtin block");
        };
        let index = Builtin::Queue.param_index("costume").unwrap();
        let Some(Expr::Text { value }) = &args[index] else {
            panic!("not a costume constant");
        };
        value
    }

    #[test]
    fn batch_rename_updates_references_without_chaining() {
        let mut project = crate::document::empty_project();
        for name in ["x", "costume1"] {
            project.costumes.push(Costume {
                group: None,
                name: name.into(),
                file: format!("{name}.svg"),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
            });
        }
        let mut first = costume_param_block("x");
        first.id = BlockId(10);
        let mut second = costume_param_block("costume1");
        second.id = BlockId(11);
        project.frame.push(first);
        project.frame.push(second);

        let mut edit = CostumesRenameEdit {
            changes: vec![
                (0, "x".into(), "costume1".into()),
                (1, "costume1".into(), "costume2".into()),
            ],
        };
        edit.apply(&mut project);
        assert_eq!(constant_costume(&project.frame[0]), "costume1");
        assert_eq!(constant_costume(&project.frame[1]), "costume2");

        edit.revert(&mut project);
        assert_eq!(constant_costume(&project.frame[0]), "x");
        assert_eq!(constant_costume(&project.frame[1]), "costume1");
    }

    #[test]
    fn batch_delete_is_one_undo_entry_and_restores_assets() {
        let mut project = crate::document::empty_project();
        let mut assets = Assets::default();
        for name in ["a", "b", "c"] {
            project.costumes.push(Costume {
                group: None,
                name: name.into(),
                file: format!("{name}.png"),
                center: [0.0, 0.0],
                size: [1.0, 1.0],
            });
            assets.insert(
                format!("{name}.png"),
                Arc::from(vec![1u8].into_boxed_slice()),
            );
        }
        let mut document = Document::new(project, assets, None);
        let mut panel = CostumesPanel::default();
        panel.delete_many(&mut document, BTreeSet::from([0, 1]));

        assert_eq!(document.project().costumes.len(), 1);
        assert!(document.assets().get("a.png").is_none());
        assert!(document.assets().get("b.png").is_none());
        assert!(document.assets().get("c.png").is_some());
        assert_eq!(document.undo_entry_len(0), 1);

        assert!(document.undo());
        assert_eq!(document.project().costumes.len(), 3);
        assert!(document.assets().get("a.png").is_some());
        assert!(document.assets().get("b.png").is_some());
        assert!(document.redo());
        assert_eq!(document.project().costumes.len(), 1);
        assert!(document.assets().get("a.png").is_none());
    }
}
