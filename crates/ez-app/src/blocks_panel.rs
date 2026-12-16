//! ブロック欄。ez-blocks を文書の履歴とタイムラインへつなぐ。

use egui::{Rect, Ui, UiBuilder, vec2};
use ez_blocks::{BlocksEditor, BlocksEvent};
use ez_core::{BlockId, Builtin, Project, Stmt};
use ez_timeline::TrackId;

use crate::{
    document::{Document, ProjectSwap, empty_project},
    panels::{Panel, PanelContext},
    time_ranges::range_param,
};

pub struct BlocksPanel {
    editor: BlocksEditor,
    generation: Option<u64>,
    synced_revision: u64,
    selection_from_editor: Option<BlockId>,
}

impl BlocksPanel {
    pub fn new(target_format: Option<wgpu::TextureFormat>) -> Self {
        Self {
            editor: BlocksEditor::new(empty_project(), target_format),
            generation: None,
            synced_revision: 0,
            selection_from_editor: None,
        }
    }

    fn sync_document(&mut self, document: &Document, generation: u64) {
        let revision = document.revision();
        if self.generation != Some(generation) {
            self.editor.replace_project(document.project().clone());
            self.generation = Some(generation);
            self.synced_revision = revision;
            self.selection_from_editor = None;
            return;
        }
        if self.synced_revision != revision {
            if document.group_open() {
                self.editor.sync_display_project(document.project());
            } else {
                self.editor.update_project(document.project().clone());
            }
            self.synced_revision = revision;
        }
    }

    fn accept_editor_project(&mut self, document: &mut Document) {
        let project = self.editor.project().clone();
        if &project != document.project() {
            document.edit(ProjectSwap::new(project));
        }
        self.synced_revision = document.revision();
    }
}

impl Panel for BlocksPanel {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut PanelContext) {
        self.sync_document(ctx.document, ctx.document_generation);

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
                                if ui.selectable_label(section == current, label).clicked() {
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
            self.handle_events(events, ctx);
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
