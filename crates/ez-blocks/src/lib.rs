//! `ez_core::Project` を TurboWarp 風の縦ブロックで編集する egui クレート。
//!
//! 使い方は [`BlocksEditor`] を 1 つ保持し、毎フレーム [`BlocksEditor::show`] を呼ぶだけです。

mod convert;
mod definitions;
mod expand;
mod ops;
mod schema;
mod xml_read;
mod xml_write;

use std::collections::BTreeMap;
use std::sync::Arc;

use ez_core::{Block as ProjectBlock, BlockId, Expr, FunctionRole, Project, Stmt, VarKind};
use rw_blocks::{AddonAction, BlockView, Editor, Hooks, MenuItem};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Event, Target};
use rw_theme::Theme;

pub use convert::{WorkspaceDocument, document_for_project, project_from_workspace};
pub use ops::{
    EditError, create_function, create_variable, delete_function, delete_variable, rename_function,
    rename_variable,
};
pub use schema::{format_time_range, hsva_to_hex, parse_time_range};

use convert::root_positions;
use schema::{block_ref, parse_block_ref, parse_builtin_opcode};

const TARGET_ID: &str = "ez-project";

/// 1 フレーム分の通知。
#[derive(Clone, Debug, PartialEq)]
pub enum BlocksEvent {
    /// rw-blocks の 1 回の undo 単位が確定した。
    Edited,
    /// 選択が変わった。式は内部の番号を持たないので、文だけが選ばれる。
    Selected(Option<BlockId>),
    /// 拍の範囲入力にフォーカスが移った。
    TimeRangeFocused { block: BlockId, param: String },
}

/// `Project` を保持するブロックエディター。
pub struct BlocksEditor {
    editor: Editor,
    state: AppState,
    runtime: CaptureRuntime,
    project: Project,
    loaded: bool,
    reload_needed: bool,
    reset_viewport: bool,
    workspace_to_block: BTreeMap<String, BlockId>,
    selected: Option<BlockId>,
    last_field: Option<(String, String)>,
    reveal_pending: Option<BlockId>,
    pending_events: Vec<BlocksEvent>,
    manage: Option<ManageDialog>,
}

impl BlocksEditor {
    pub fn new(project: Project, format: Option<wgpu::TextureFormat>) -> Self {
        let mut editor = Editor::new(format);
        editor.set_hooks(Some(Arc::new(EzHooks)));
        let mut this = Self {
            editor,
            state: target_state(),
            runtime: CaptureRuntime::default(),
            workspace_to_block: initial_id_map(&project),
            project,
            loaded: false,
            reload_needed: false,
            reset_viewport: false,
            selected: None,
            last_field: None,
            reveal_pending: None,
            pending_events: Vec::new(),
            manage: None,
        };
        this.reload();
        this
    }

    /// 今の `Project`。編集が確定した時点で更新される。
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// 外側で読み直した `Project` に差し替える。エディター内の undo 履歴は捨てる。
    pub fn replace_project(&mut self, project: Project) {
        self.project = project;
        self.reload_needed = true;
        self.reset_viewport = true;
    }

    /// ブロックまでスクロールし、短く点滅させる。
    pub fn reveal(&mut self, block: BlockId) {
        self.reveal_pending = Some(block);
    }

    /// 標準ブロックの時間範囲を、開始拍と長さで書き換える。
    pub fn set_time_range(&mut self, block: BlockId, param: &str, start: f64, length: f64) -> bool {
        if !set_time_range_in_blocks(&mut self.project.init, block, param, start, length)
            && !set_time_range_in_blocks(&mut self.project.frame, block, param, start, length)
        {
            let mut found = false;
            for function in &mut self.project.functions {
                if set_time_range_in_blocks(&mut function.body, block, param, start, length) {
                    found = true;
                    break;
                }
            }
            if !found {
                return false;
            }
        }
        self.reload_needed = true;
        self.pending_events.push(BlocksEvent::Edited);
        true
    }

    /// 既定のテーマで描く。
    pub fn show(&mut self, ui: &mut egui::Ui) -> Vec<BlocksEvent> {
        let theme = Theme::default();
        self.show_with_theme(ui, &theme)
    }

    /// 指定したテーマで描き、そのフレームの通知を返す。
    pub fn show_with_theme(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Vec<BlocksEvent> {
        self.ensure_loaded();
        self.runtime.begin();
        self.editor
            .show(ui, &mut self.state, &mut self.runtime, theme);
        let edited = self.runtime.edited;
        let extension_actions = self.runtime.finish();

        let mut events = std::mem::take(&mut self.pending_events);
        if edited {
            let signatures_before = user_function_signatures(&self.project);
            let (project, id_map) = project_from_workspace(
                self.editor.workspace(),
                &self.project,
                &self.workspace_to_block,
            );
            let signatures_changed = signatures_before != user_function_signatures(&project);
            self.project = project;
            self.workspace_to_block = id_map;
            if signatures_changed {
                self.editor.on_event(&Event::ToolboxUpdate {
                    target: Some(TARGET_ID.to_owned()),
                    xml: String::new(),
                    blocks_json: definitions::definitions_json(&self.project),
                });
            }
            events.push(BlocksEvent::Edited);
        }

        for action in extension_actions {
            match action.as_str() {
                "EZ_MANAGE_VARIABLES" => self.open_manage(ManageKind::Variables),
                "EZ_MANAGE_FUNCTIONS" => self.open_manage(ManageKind::Functions),
                _ => {}
            }
        }
        for AddonAction { id, block_id, .. } in self.editor.take_addon_actions() {
            match id.as_str() {
                "ez_manage_variables" => self.open_manage(ManageKind::Variables),
                "ez_manage_functions" => self.open_manage(ManageKind::Functions),
                "ez_expand_inputs" => {
                    if let Some(block_id) = block_id {
                        self.expand_inputs(&block_id);
                    }
                }
                _ => {}
            }
        }

        let selected = self
            .editor
            .selected_block()
            .and_then(|internal| self.project_block_id(internal));
        if selected != self.selected {
            self.selected = selected;
            events.push(BlocksEvent::Selected(selected));
        }

        let field = self
            .editor
            .editing_field()
            .map(|(block, field)| (block.to_owned(), field.to_owned()));
        if field != self.last_field {
            if let Some((block, field_name)) = &field
                && let Some(param) = field_name.strip_prefix("T_")
                && let Some(block) = self.project_block_id(block)
            {
                events.push(BlocksEvent::TimeRangeFocused {
                    block,
                    param: param.to_owned(),
                });
            }
            self.last_field = field;
        }

        if let Some(reveal) = self.reveal_pending {
            let internal = self
                .workspace_to_block
                .iter()
                .find(|(_, project_id)| **project_id == reveal)
                .map(|(internal, _)| internal.clone())
                .unwrap_or_else(|| block_ref(reveal));
            if self.editor.focus_block(&internal) {
                self.reveal_pending = None;
            }
        }

        if self.show_manage_window(ui) {
            self.workspace_to_block = initial_id_map(&self.project);
            self.reload_needed = true;
            events.push(BlocksEvent::Edited);
        }
        events
    }

    fn expand_inputs(&mut self, internal: &str) {
        let Some(block) = self.project_block_id(internal) else {
            return;
        };
        let changed = {
            let project = self.project.clone();
            let mut expanded = false;
            self.editor
                .update_workspace(&mut self.runtime, |workspace| {
                    expanded = expand::expand_builtin_inputs(workspace, &project, internal, block);
                });
            expanded
        };
        if changed {
            let (project, id_map) = project_from_workspace(
                self.editor.workspace(),
                &self.project,
                &self.workspace_to_block,
            );
            self.project = project;
            self.workspace_to_block = id_map;
            self.pending_events.push(BlocksEvent::Edited);
        }
    }

    fn project_block_id(&self, internal: &str) -> Option<BlockId> {
        self.workspace_to_block
            .get(internal)
            .copied()
            .or_else(|| parse_block_ref(internal))
    }

    fn open_manage(&mut self, kind: ManageKind) {
        self.manage = Some(ManageDialog::new(kind));
    }

    fn ensure_loaded(&mut self) {
        if self.reload_needed {
            self.reload_needed = false;
            self.reload();
        } else if !self.loaded {
            self.reload();
        }
    }

    fn reload(&mut self) {
        let positions = if self.loaded {
            root_positions(self.editor.workspace())
        } else {
            BTreeMap::new()
        };
        let viewport = (self.loaded && !self.reset_viewport).then(|| self.editor.viewport());
        self.reset_viewport = false;
        let document = document_for_project(&self.project, &positions);
        self.editor.on_event(&Event::ProjectLoaded);
        if let Some((pan, zoom)) = viewport {
            self.editor.set_viewport(pan, zoom);
        }
        self.editor
            .set_toolbox_xml(Some(document.toolbox_xml.clone()));
        self.editor.on_event(&Event::WorkspaceUpdate {
            target: TARGET_ID.to_owned(),
            xml: document.workspace_xml,
        });
        self.editor.on_event(&Event::ToolboxUpdate {
            target: Some(TARGET_ID.to_owned()),
            xml: String::new(),
            blocks_json: document.definitions_json,
        });
        self.state = target_state();
        self.workspace_to_block = initial_id_map(&self.project);
        self.loaded = true;
        self.last_field = None;
    }

    fn show_manage_window(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(mut dialog) = self.manage.take() else {
            return false;
        };
        let mut open = true;
        let mut changed = false;
        let title = match dialog.kind {
            ManageKind::Variables => "変数の管理",
            ManageKind::Functions => "関数の管理",
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(true)
            .open(&mut open)
            .show(ui.ctx(), |window| {
                changed = dialog.show(window, &mut self.project);
            });
        if open {
            self.manage = Some(dialog);
        }
        changed
    }
}

fn target_state() -> AppState {
    AppState {
        targets: vec![Target {
            id: TARGET_ID.to_owned(),
            name: "プロジェクト".to_owned(),
            is_stage: true,
            ..Target::default()
        }],
        editing_target: Some(TARGET_ID.to_owned()),
        ..AppState::default()
    }
}

#[derive(Default)]
struct CaptureRuntime {
    edited: bool,
    extension_actions: Vec<String>,
}

impl CaptureRuntime {
    fn begin(&mut self) {
        self.edited = false;
        self.extension_actions.clear();
    }

    fn finish(&mut self) -> Vec<String> {
        std::mem::take(&mut self.extension_actions)
    }
}

impl Runtime for CaptureRuntime {
    fn send(&mut self, cmd: Command) {
        match cmd {
            Command::BlockEvent { json } => {
                if serde_json::from_str::<serde_json::Value>(&json)
                    .ok()
                    .and_then(|event| {
                        event
                            .get("type")
                            .and_then(|kind| kind.as_str())
                            .map(str::to_owned)
                    })
                    .is_some_and(|kind| {
                        matches!(
                            kind.as_str(),
                            "create"
                                | "delete"
                                | "move"
                                | "change"
                                | "var_create"
                                | "var_rename"
                                | "var_delete"
                        )
                    })
                {
                    self.edited = true;
                }
            }
            Command::Raw { method, args_json } if method == "handleExtensionButtonPress" => {
                if let Ok(args) = serde_json::from_str::<Vec<String>>(&args_json)
                    && let Some(action) = args.into_iter().next()
                {
                    self.extension_actions.push(action);
                }
            }
            _ => {}
        }
    }

    fn poll(&mut self) -> Vec<Event> {
        Vec::new()
    }

    fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
}

struct EzHooks;

impl Hooks for EzHooks {
    fn context_menu(&self, block: Option<BlockView<'_>>, items: &mut Vec<MenuItem>) {
        if block.is_some_and(|block| {
            parse_builtin_opcode(block.opcode).is_some_and(|(_, bits)| bits != 0)
        }) {
            items.push(MenuItem {
                id: "ez_expand_inputs".to_owned(),
                label: "時間・色・選択肢を式の入力にする".to_owned(),
                enabled: true,
            });
        }
        items.push(MenuItem {
            id: "ez_manage_variables".to_owned(),
            label: "変数の管理".to_owned(),
            enabled: true,
        });
        items.push(MenuItem {
            id: "ez_manage_functions".to_owned(),
            label: "関数の管理".to_owned(),
            enabled: true,
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ManageKind {
    Variables,
    Functions,
}

struct ManageDialog {
    kind: ManageKind,
    selected: Option<String>,
    name: String,
    variable_kind: usize,
    array_len: usize,
    error: Option<String>,
}

impl ManageDialog {
    fn new(kind: ManageKind) -> Self {
        Self {
            kind,
            selected: None,
            name: String::new(),
            variable_kind: 0,
            array_len: 4,
            error: None,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, project: &mut Project) -> bool {
        match self.kind {
            ManageKind::Variables => self.show_variables(ui, project),
            ManageKind::Functions => self.show_functions(ui, project),
        }
    }

    fn show_variables(&mut self, ui: &mut egui::Ui, project: &mut Project) -> bool {
        let mut changed = false;
        ui.label("変数");
        for var in &project.vars {
            let kind = match var.kind {
                VarKind::Scalar => "値".to_owned(),
                VarKind::Array { len } => format!("配列 {len}"),
                VarKind::List => "リスト".to_owned(),
            };
            let selected = self.selected.as_deref() == Some(var.name.as_str());
            if ui
                .selectable_label(selected, format!("{}（{kind}）", var.name))
                .clicked()
            {
                self.selected = Some(var.name.clone());
                self.name = var.name.clone();
                self.error = None;
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("名前");
            ui.text_edit_singleline(&mut self.name);
        });
        egui::ComboBox::from_id_salt("ez-new-variable-kind")
            .selected_text(match self.variable_kind {
                1 => "配列",
                2 => "リスト",
                _ => "値",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.variable_kind, 0, "値");
                ui.selectable_value(&mut self.variable_kind, 1, "配列");
                ui.selectable_value(&mut self.variable_kind, 2, "リスト");
            });
        if self.variable_kind == 1 {
            ui.add(
                egui::DragValue::new(&mut self.array_len)
                    .range(1..=1024)
                    .prefix("長さ "),
            );
        }
        ui.horizontal(|ui| {
            if ui.button("作る").clicked() {
                let kind = match self.variable_kind {
                    1 => VarKind::Array {
                        len: self.array_len,
                    },
                    2 => VarKind::List,
                    _ => VarKind::Scalar,
                };
                match create_variable(project, self.name.clone(), kind) {
                    Ok(()) => {
                        changed = true;
                        self.error = None;
                        self.selected = Some(self.name.clone());
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            let camera = self.selected.as_deref().is_some_and(|name| {
                ez_core::builtin::CAMERA_VARS
                    .iter()
                    .any(|(camera, _)| *camera == name)
            });
            if ui
                .add_enabled(
                    self.selected.is_some() && !camera,
                    egui::Button::new("名前を変える"),
                )
                .clicked()
                && let Some(old) = self.selected.clone()
            {
                match rename_variable(project, &old, self.name.clone()) {
                    Ok(()) => {
                        changed = true;
                        self.error = None;
                        self.selected = Some(self.name.clone());
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if ui
                .add_enabled(
                    self.selected.is_some() && !camera,
                    egui::Button::new("削除"),
                )
                .clicked()
                && let Some(old) = self.selected.clone()
            {
                match delete_variable(project, &old) {
                    Ok(()) => {
                        changed = true;
                        self.error = None;
                        self.selected = None;
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        changed
    }

    fn show_functions(&mut self, ui: &mut egui::Ui, project: &mut Project) -> bool {
        let mut changed = false;
        ui.label("関数");
        for function in &project.functions {
            if function.role != FunctionRole::User {
                continue;
            }
            let selected = self.selected.as_deref() == Some(function.name.as_str());
            if ui.selectable_label(selected, &function.name).clicked() {
                self.selected = Some(function.name.clone());
                self.name = function.name.clone();
                self.error = None;
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("名前");
            ui.text_edit_singleline(&mut self.name);
        });
        ui.horizontal(|ui| {
            if ui.button("作る").clicked() {
                match create_function(project, self.name.clone(), Vec::new()) {
                    Ok(()) => {
                        changed = true;
                        self.error = None;
                        self.selected = Some(self.name.clone());
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if ui
                .add_enabled(self.selected.is_some(), egui::Button::new("名前を変える"))
                .clicked()
                && let Some(old) = self.selected.clone()
            {
                match rename_function(project, &old, self.name.clone()) {
                    Ok(()) => {
                        changed = true;
                        self.error = None;
                        self.selected = Some(self.name.clone());
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if ui
                .add_enabled(self.selected.is_some(), egui::Button::new("削除"))
                .clicked()
                && let Some(old) = self.selected.clone()
            {
                match delete_function(project, &old) {
                    Ok(()) => {
                        changed = true;
                        self.error = None;
                        self.selected = None;
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        changed
    }
}

type FunctionSignature = (String, Vec<String>, Vec<String>, Vec<String>);

fn user_function_signatures(project: &Project) -> Vec<FunctionSignature> {
    project
        .functions
        .iter()
        .filter(|function| function.role == FunctionRole::User)
        .map(|function| {
            (
                function.name.clone(),
                function.params.clone(),
                function.outputs.clone(),
                function.locals.clone(),
            )
        })
        .collect()
}

fn initial_id_map(project: &Project) -> BTreeMap<String, BlockId> {
    let mut map = BTreeMap::new();
    collect_id_map(&project.init, &mut map);
    collect_id_map(&project.frame, &mut map);
    for function in &project.functions {
        collect_id_map(&function.body, &mut map);
    }
    map
}

fn collect_id_map(blocks: &[ProjectBlock], map: &mut BTreeMap<String, BlockId>) {
    for block in blocks {
        map.insert(block_ref(block.id), block.id);
        match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                collect_id_map(then, map);
                collect_id_map(otherwise, map);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                collect_id_map(body, map);
            }
            _ => {}
        }
    }
}

fn set_time_range_in_blocks(
    blocks: &mut [ProjectBlock],
    id: BlockId,
    param: &str,
    start: f64,
    length: f64,
) -> bool {
    for block in blocks {
        if block.id == id
            && let Stmt::Builtin { builtin, args, .. } = &mut block.stmt
        {
            let params = builtin.params();
            for index in 0..params.len() {
                if params[index].name == param && schema::is_time_pair(params, index) {
                    if args.len() < params.len() {
                        args.resize(params.len(), None);
                    }
                    args[index] = Some(Expr::Num { value: start });
                    args[index + 1] = Some(Expr::Num { value: length });
                    return true;
                }
            }
        }
        match &mut block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                if set_time_range_in_blocks(then, id, param, start, length)
                    || set_time_range_in_blocks(otherwise, id, param, start, length)
                {
                    return true;
                }
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                if set_time_range_in_blocks(body, id, param, start, length) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}
