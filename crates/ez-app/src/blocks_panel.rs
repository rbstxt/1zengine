//! ブロック欄。ez-blocks を文書の履歴とタイムラインへつなぐ。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use egui::{Rect, Ui, UiBuilder, vec2};
use ez_blocks::{BlockSection, BlocksEditor, BlocksEvent};
use ez_core::{Block, BlockId, Builtin, Project, Stmt};
use ez_timeline::TrackId;

use crate::{
    document::{Document, Edit, empty_project},
    panels::{Panel, PanelContext},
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
    section_menu_open: bool,
    section_search: String,
    section_focus_pending: bool,
    section_highlight: usize,
    positions: BlockPositions,
    positions_dirty: bool,
}

impl BlocksPanel {
    pub fn new(target_format: Option<wgpu::TextureFormat>) -> Self {
        Self {
            editor: BlocksEditor::new(empty_project(), target_format),
            generation: None,
            synced_revision: 0,
            selection_from_editor: None,
            pending_positions: Rc::new(RefCell::new(None)),
            group_was_open: false,
            section_menu_open: false,
            section_search: String::new(),
            section_focus_pending: false,
            section_highlight: 0,
            positions: BlockPositions::new(),
            positions_dirty: true,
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

        let sections = self.editor.section_labels();
        let current = self.editor.section();
        let current_label = sections
            .iter()
            .find(|(section, _)| *section == current)
            .map(|(_, label)| label.clone())
            .unwrap_or_default();
        let mut chosen = None;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("block-section-select")
                .max_rect(header.shrink2(vec2(4.0, 3.0))),
            |ui| {
                let button = ui.add(
                    egui::Button::new(current_label).min_size(vec2(header.width() - 8.0, 0.0)),
                );
                if button.clicked() {
                    self.section_menu_open = !self.section_menu_open;
                    if self.section_menu_open {
                        self.section_search.clear();
                        self.section_highlight = 0;
                        self.section_focus_pending = true;
                    }
                }
            },
        );
        if self.section_menu_open {
            chosen = self.show_section_menu(ui.ctx(), header, &sections, current);
        }
        if let Some(section) = chosen {
            self.editor.set_section(section);
        }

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
    fn show_section_menu(
        &mut self,
        ctx: &egui::Context,
        header: Rect,
        sections: &[(ez_blocks::BlockSection, String)],
        current: ez_blocks::BlockSection,
    ) -> Option<ez_blocks::BlockSection> {
        let query = self.section_search.to_lowercase();
        let filtered: Vec<(ez_blocks::BlockSection, String)> = sections
            .iter()
            .filter(|(_, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .cloned()
            .collect();
        if self.section_highlight >= filtered.len() {
            self.section_highlight = filtered.len().saturating_sub(1);
        }
        let mut chosen = None;
        let mut close = false;
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::ArrowDown)) {
            self.section_highlight =
                (self.section_highlight + 1).min(filtered.len().saturating_sub(1));
        }
        if ctx.input(|input| input.key_pressed(egui::Key::ArrowUp)) {
            self.section_highlight = self.section_highlight.saturating_sub(1);
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Enter)) && !filtered.is_empty() {
            chosen = Some(filtered[self.section_highlight].0);
            close = true;
        }
        let area = egui::Area::new(egui::Id::new("block-section-menu"))
            .fixed_pos(header.left_bottom() + vec2(4.0, 2.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(240.0);
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.section_search)
                            .hint_text("Search")
                            .desired_width(232.0),
                    );
                    if self.section_focus_pending {
                        search.request_focus();
                        self.section_focus_pending = false;
                    }
                    if search.changed() {
                        self.section_highlight = 0;
                    }
                    for (index, (section, label)) in filtered.iter().enumerate() {
                        let selected = *section == current || index == self.section_highlight;
                        if ui.selectable_label(selected, label).clicked() {
                            chosen = Some(*section);
                            close = true;
                        }
                    }
                });
            });
        if ctx.input(|input| {
            input.pointer.primary_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !area.response.rect.contains(pos) && !header.contains(pos))
        }) {
            close = true;
        }
        if close {
            self.section_menu_open = false;
        }
        chosen
    }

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
