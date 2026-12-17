//! ブロック欄。ez-blocks を文書の履歴とタイムラインへつなぐ。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use egui::{Align2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use ez_blocks::{BlocksEditor, BlocksEvent};
use ez_core::{BlockId, Builtin, Project, Stmt};
use ez_timeline::TrackId;
use rw_theme::Theme;

use crate::{
    document::{Document, Edit, empty_project},
    panels::{Panel, PanelContext},
    text,
    time_ranges::range_param,
};

type BlockPositions = BTreeMap<String, (f32, f32)>;
type PendingPositions = Rc<RefCell<Option<BlockPositions>>>;

/// ブロック編集の差分。ブロックの配置は作品データに入らないので、
/// 作品と別に戻し先へ渡す。
struct BlockProjectEdit {
    value: Project,
    before_positions: BlockPositions,
    after_positions: BlockPositions,
    pending_positions: PendingPositions,
}

impl Edit for BlockProjectEdit {
    fn apply(&mut self, project: &mut Project) {
        std::mem::swap(project, &mut self.value);
        *self.pending_positions.borrow_mut() = Some(self.after_positions.clone());
    }

    fn revert(&mut self, project: &mut Project) {
        std::mem::swap(project, &mut self.value);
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
        }
    }

    fn sync_document(&mut self, document: &Document, generation: u64) {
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
                self.editor.sync_display_project(document.project());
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

    fn accept_editor_project(&mut self, document: &mut Document, before_positions: BlockPositions) {
        let project = self.editor.project().clone();
        if &project != document.project() {
            document.edit(BlockProjectEdit {
                value: project,
                before_positions,
                after_positions: self.editor.root_positions(),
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
        self.sync_document(ctx.document, ctx.document_generation);
        if let Some(positions) = self.pending_positions.borrow_mut().take() {
            self.editor.restore_root_positions(positions);
        }
        let positions_before_frame = self.editor.root_positions();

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
                .id_salt("block-section-tabs")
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
            self.handle_events(events, ctx, positions_before_frame);
        }

        if *ctx.selected_block != self.selection_from_editor {
            self.selection_from_editor = *ctx.selected_block;
            if let Some(block) = *ctx.selected_block {
                self.editor.reveal(block);
            }
        }
    }
}

impl BlocksPanel {
    fn handle_events(
        &mut self,
        events: Vec<BlocksEvent>,
        ctx: &mut PanelContext,
        positions_before_frame: BlockPositions,
    ) {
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
            self.accept_editor_project(ctx.document, positions_before_frame);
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
