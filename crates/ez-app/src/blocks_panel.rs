//! ブロック欄。ez-blocks を文書の履歴とタイムラインへつなぐ。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use ez_blocks::{BlockSection, BlocksEditor, BlocksEvent};
use ez_core::{Block, BlockId, Builtin, Project, Stmt};
use ez_timeline::TrackId;
use rw_addons::{
    SettingsStore,
    blocks::{BlockAddons, FindItem, Location},
};
use rw_theme::Theme;

use crate::{
    document::{Document, Edit, empty_project},
    panels::{Panel, PanelContext},
    text,
    time_ranges::{RANGE_GROUP_SALT, edit_group, range_param},
};

type BlockPositions = BTreeMap<String, (f32, f32)>;
type PendingPositions = Rc<RefCell<Option<BlockPositions>>>;

enum BlockChange {
    Body(BlockSection, Vec<Block>),
    Project(Box<Project>),
}

impl BlockChange {
    fn swap(&mut self, project: &mut Project) {
        match self {
            Self::Body(section, body) => {
                let destination = match *section {
                    BlockSection::Init => &mut project.init,
                    BlockSection::Frame => &mut project.frame,
                    BlockSection::Function(i) => &mut project.functions[i].body,
                };
                std::mem::swap(destination, body);
            }
            Self::Project(value) => std::mem::swap(project, value),
        }
    }
}

fn body(project: &Project, section: BlockSection) -> &[Block] {
    match section {
        BlockSection::Init => &project.init,
        BlockSection::Frame => &project.frame,
        BlockSection::Function(i) => &project.functions[i].body,
    }
}

/// ブロック編集の差分。ブロックの配置は作品データに入らないので、
/// 作品と別に戻し先へ渡す。
struct BlockProjectEdit {
    value: BlockChange,
    before_positions: BlockPositions,
    after_positions: BlockPositions,
    pending_positions: PendingPositions,
}

impl Edit for BlockProjectEdit {
    fn apply(&mut self, project: &mut Project) {
        self.value.swap(project);
        *self.pending_positions.borrow_mut() = Some(self.after_positions.clone());
    }

    fn revert(&mut self, project: &mut Project) {
        self.value.swap(project);
        *self.pending_positions.borrow_mut() = Some(self.before_positions.clone());
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct BlocksPanel {
    editor: BlocksEditor,
    generation: Option<u64>,
    synced_revision: u64,
    selection_from_editor: Option<BlockId>,
    pending_positions: PendingPositions,
    group_was_open: bool,
    positions: BlockPositions,
    positions_dirty: bool,
    find_settings: Arc<SettingsStore>,
    find_addons: BlockAddons,
    find_items: Option<(u64, u64, Rc<Vec<FindItem>>)>,
}

impl BlocksPanel {
    pub fn new(target_format: Option<wgpu::TextureFormat>) -> Self {
        Self::with_vm_shared(target_format, None)
    }

    pub fn with_vm_shared(
        target_format: Option<wgpu::TextureFormat>,
        vm_shared: Option<std::sync::Arc<std::sync::Mutex<crate::stage_vm::VmShared>>>,
    ) -> Self {
        let mut editor = BlocksEditor::new(empty_project(), target_format);
        if let Some(shared) = vm_shared {
            // ステージが組み立て済みの Machine を借りて1フレームだけ進め、式を計算する。
            editor.set_report_evaluator(std::sync::Arc::new(move |expr, seconds| {
                let mut shared = crate::stage_vm::lock_vm(&shared);
                if !shared.program_current {
                    return None;
                }
                let fps = shared.fps;
                let seconds = if fps.is_finite() && fps > 0.0 {
                    (seconds * fps).floor() / fps
                } else {
                    seconds
                };
                let machine = shared.machine.as_mut()?;
                let mut out = Vec::new();
                machine.frame(seconds, &mut out).ok()?;
                let value = machine.eval_expr(expr);
                machine.restore_after_frame();
                value
            }));
        }
        Self {
            editor,
            generation: None,
            synced_revision: 0,
            selection_from_editor: None,
            pending_positions: Rc::new(RefCell::new(None)),
            group_was_open: false,
            positions: BlockPositions::new(),
            positions_dirty: true,
            find_settings: Arc::new({
                let mut settings = SettingsStore::default();
                // rw-blocks のアドオン機構へ渡すのはこの2つだけに絞る。
                settings.force_enabled("find-bar,jump-to-def");
                settings
            }),
            find_addons: BlockAddons::default(),
            find_items: None,
        }
    }

    /// rw-blocks が参照するアドオン設定をこのフレームの Context へ置く。
    pub fn publish_find_settings(&self, ctx: &egui::Context) {
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-active-addons"),
                Arc::clone(&self.find_settings),
            );
        });
    }

    /// Code タブの見出しにある検索欄。選ばれた位置はブロック側へそのまま渡す。
    pub fn find_bar_ui(
        &mut self,
        ui: &mut Ui,
        document: &Document,
        generation: u64,
        theme: &Theme,
        allow_shortcuts: bool,
    ) {
        if let Some(focus) = self.editor.take_find_focus() {
            self.find_addons.focus_find_on(focus);
        }
        self.find_addons
            .pre_handle_find_escape(ui.ctx(), &self.find_settings, allow_shortcuts);
        let items = self.cached_find_items(document, generation);
        let history = self.find_addons.find_history(ui.ctx(), &self.find_settings);
        if let Some(location) = history {
            self.reveal_find_location(location);
        }
        let chosen = self.find_addons.show_find_themed(
            ui,
            &self.find_settings,
            theme,
            &items,
            allow_shortcuts,
        );
        if let Some(location) = chosen {
            self.reveal_find_location(location);
        }
    }

    fn cached_find_items(&mut self, document: &Document, generation: u64) -> Rc<Vec<FindItem>> {
        if self
            .find_items
            .as_ref()
            .is_some_and(|(cached_generation, _, _)| *cached_generation != generation)
        {
            // 開き直した作品の位置を古い履歴へ混ぜない。
            self.find_addons = BlockAddons::default();
        }
        let revision = document.revision();
        if let Some((cached_generation, cached_revision, items)) = &self.find_items
            && *cached_generation == generation
            && *cached_revision == revision
        {
            return items.clone();
        }
        let items = Rc::new(ez_blocks::find_items(document.project()));
        self.find_items = Some((generation, revision, items.clone()));
        items
    }

    fn reveal_find_location(&mut self, location: Location) {
        if self.editor.reveal_find_location(&location) {
            self.positions_dirty = true;
        }
    }

    fn sync_document(
        &mut self,
        document: &Document,
        generation: u64,
        selected: Option<(BlockId, usize)>,
    ) {
        let revision = document.revision();
        let group_open = document.group_open();
        if self.generation != Some(generation) {
            self.editor.replace_project(document.project().clone());
            self.generation = Some(generation);
            self.synced_revision = revision;
            self.selection_from_editor = None;
            self.pending_positions.replace(None);
            self.group_was_open = group_open;
            return;
        }
        if self.synced_revision != revision {
            if group_open {
                let previewed = selected.is_some_and(|(block, param)| {
                    document.editing_group(edit_group(TrackId { block, param }, RANGE_GROUP_SALT))
                        && self
                            .editor
                            .preview_time_range(document.project(), block, param)
                });
                if !previewed {
                    self.editor.sync_display_project(document.project());
                }
            } else {
                self.editor.update_project(document.project().clone());
            }
            self.synced_revision = revision;
        } else if self.group_was_open && !group_open {
            // ドラッグ中は表示値だけを直す。省略されていた入力が増えることがあるので、
            // 終わったところで一度だけ形まで読み直す。
            self.editor.update_project(document.project().clone());
        }
        self.group_was_open = group_open;
    }

    fn accept_editor_project(&mut self, document: &mut Document) {
        let project = self.editor.project();
        let change = if let Some(section) = self.editor.edited_body() {
            let next = body(project, section);
            (next != body(document.project(), section))
                .then(|| BlockChange::Body(section, next.to_vec()))
        } else {
            (project != document.project()).then(|| BlockChange::Project(Box::new(project.clone())))
        };
        let before_positions = std::mem::replace(&mut self.positions, self.editor.root_positions());
        if let Some(value) = change {
            document.edit(BlockProjectEdit {
                value,
                before_positions,
                after_positions: self.positions.clone(),
                pending_positions: self.pending_positions.clone(),
            });
            // いま適用したばかりの位置は、すでに画面へ出ている。
            self.pending_positions.replace(None);
        }
        self.synced_revision = document.revision();
    }
}

fn section_tab(ui: &mut Ui, label: &str, selected: bool, theme: &Theme) -> bool {
    let width = text::width(ui.ctx(), label, text::NORMAL, false) + 18.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(42.0), 22.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            4.0,
            if selected {
                theme.looks_light_transparent
            } else {
                theme.ui_black_transparent
            },
        );
    }
    text::paint(
        ui.painter(),
        pos2(rect.center().x, rect.center().y),
        Align2::CENTER_CENTER,
        label,
        text::NORMAL,
        false,
        if selected {
            theme.looks_secondary
        } else {
            theme.text_primary
        },
    );
    response.clicked()
}

impl Panel for BlocksPanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        let refresh = self.positions_dirty
            || self.generation != Some(ctx.document_generation)
            || (!ctx.document.group_open() && self.synced_revision != ctx.document.revision())
            || (self.group_was_open && !ctx.document.group_open());
        let section_before = self.editor.section();
        self.sync_document(
            ctx.document,
            ctx.document_generation,
            *ctx.selected_time_arg,
        );
        if let Some(positions) = self.pending_positions.borrow_mut().take() {
            self.editor.restore_root_positions(positions);
        }

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, ctx.theme.ui_white);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 28.0));
        ui.painter().rect_filled(header, 0.0, ctx.theme.ui_tertiary);
        ui.painter().line_segment(
            [header.left_bottom(), header.right_bottom()],
            egui::Stroke::new(1.0, ctx.theme.ui_black_transparent),
        );

        let sections = self.editor.sections();
        let current = self.editor.section();
        let theme = ctx.theme;
        let mut chosen = None;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("block-section-select")
                .max_rect(header.shrink2(vec2(4.0, 3.0))),
            |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("block-section-scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (section, label) in sections {
                                if section_tab(ui, &label, section == current, theme) {
                                    chosen = Some(section);
                                }
                            }
                        });
                    });
            },
        );
        if let Some(section) = chosen {
            self.editor.set_section(section);
        }

        self.editor.set_display_seconds(ctx.transport.seconds());
        let editor_rect = Rect::from_min_max(egui::pos2(rect.left(), header.bottom()), rect.max);
        if editor_rect.is_positive() {
            let events = ui
                .scope_builder(
                    UiBuilder::new()
                        .id_salt("block-workspace")
                        .max_rect(editor_rect),
                    |ui| self.editor.show_with_theme(ui, ctx.theme),
                )
                .inner;
            if refresh || section_before != self.editor.section() {
                self.positions = self.editor.root_positions();
                self.positions_dirty = false;
            }
            self.handle_events(events, ctx);
        }

        if *ctx.selected_block != self.selection_from_editor {
            self.selection_from_editor = *ctx.selected_block;
            if let Some(block) = *ctx.selected_block {
                self.editor.reveal(block);
                self.positions_dirty = true;
            }
        }
    }
}

impl BlocksPanel {
    fn handle_events(&mut self, events: Vec<BlocksEvent>, ctx: &mut PanelContext) {
        let mut edited = false;
        for event in events {
            match event {
                BlocksEvent::Edited => edited = true,
                BlocksEvent::Selected(selected) => {
                    self.selection_from_editor = selected;
                    *ctx.selected_block = selected;
                    if let Some(block) = selected
                        && let Some(id) = easing_track(self.editor.project(), block)
                    {
                        *ctx.selected_time_arg = Some((id.block, id.param));
                    }
                }
                BlocksEvent::TimeRangeFocused { block, param } => {
                    if let Some(param) = time_param_index(self.editor.project(), block, &param) {
                        let id = TrackId { block, param };
                        *ctx.selected_time_arg = Some((block, param));
                        *ctx.selected_block = Some(block);
                        *ctx.timeline_reveal = Some(id);
                        self.selection_from_editor = Some(block);
                    }
                }
                BlocksEvent::JumpedToDefinition { source, definition } => {
                    self.find_addons.visit(source);
                    self.find_addons.visit(definition);
                }
            }
        }
        if edited {
            self.accept_editor_project(ctx.document);
        }
    }
}

fn easing_track(project: &Project, block: BlockId) -> Option<TrackId> {
    let block = crate::time_ranges::find_block(project, block)?;
    let Stmt::Builtin { builtin, .. } = &block.stmt else {
        return None;
    };
    if !matches!(builtin, Builtin::Easing | Builtin::BatchEasing) {
        return None;
    }
    let param = range_param(*builtin)?;
    Some(TrackId {
        block: block.id,
        param,
    })
}

fn time_param_index(project: &Project, block: BlockId, name: &str) -> Option<usize> {
    let block = crate::time_ranges::find_block(project, block)?;
    let Stmt::Builtin { builtin, .. } = &block.stmt else {
        return None;
    };
    let param = builtin.param_index(name)?;
    (range_param(*builtin) == Some(param)).then_some(param)
}
