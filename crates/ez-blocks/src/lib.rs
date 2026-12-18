//! `ez_core::Project` を TurboWarp 風の縦ブロックで編集する egui クレート。
//!
//! 使い方は [`BlocksEditor`] を 1 つ保持し、毎フレーム [`BlocksEditor::show`] を呼ぶだけです。

mod convert;
mod definitions;
mod expand;
pub mod find;
mod ops;
mod schema;
mod xml_read;
mod xml_write;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ez_core::{Block as ProjectBlock, BlockId, Expr, FunctionRole, Project, Stmt};
use rw_blocks::{AddonAction, BlockView, Editor, Hooks, MenuItem};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Event, Target};
use rw_theme::Theme;

pub use convert::{
    WorkspaceDocument, document_for_project, document_for_section, project_from_section_workspace,
    project_from_workspace,
};
pub use find::find_items;
pub use ops::{
    EditError, create_function, create_variable, delete_function, delete_variable, rename_function,
    rename_variable,
};
pub use schema::{format_time_range, hsva_to_hex, parse_time_range};

use convert::root_positions;
use definitions::{color_field_name, param_input, time_field};
use schema::{
    TIME_BIT, block_ref, builtin_features, color_bit, is_color_start, is_time_pair, number_text,
    parse_block_ref, parse_builtin_opcode, parse_call_opcode,
};
use xml_write::toolbox_xml_with_tmp;

const TARGET_INIT: &str = "ez-init";
const TARGET_FRAME: &str = "ez-frame";
const TARGET_FUNCTION_PREFIX: &str = "ez-fn-";

/// ブロック欄で編集する場所。関数は `Project::functions` の添字で指す。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockSection {
    Init,
    Frame,
    Function(usize),
}

impl BlockSection {
    fn target_id(self) -> String {
        match self {
            Self::Init => TARGET_INIT.to_owned(),
            Self::Frame => TARGET_FRAME.to_owned(),
            Self::Function(index) => format!("{TARGET_FUNCTION_PREFIX}{index}"),
        }
    }
}

/// 1 フレーム分の通知。
#[derive(Clone, Debug, PartialEq)]
pub enum BlocksEvent {
    /// rw-blocks の 1 回の undo 単位が確定した。
    Edited,
    /// 選択が変わった。式は内部の番号を持たないので、文だけが選ばれる。
    Selected(Option<BlockId>),
    /// 拍の範囲入力にフォーカスが移った。
    TimeRangeFocused { block: BlockId, param: String },
    /// 呼び出しから定義へ移った。検索の履歴へ移り元と先を残す。
    JumpedToDefinition {
        source: rw_addons::blocks::Location,
        definition: rw_addons::blocks::Location,
    },
}

// 範囲のドラッグ中は木の構造が変わらない。入れ子の添字だけをたどる。
struct RangePath {
    id: BlockId,
    section: BlockSection,
    steps: Vec<(usize, bool)>,
}

impl RangePath {
    fn find(project: &Project, id: BlockId) -> Option<Self> {
        fn visit(blocks: &[ProjectBlock], id: BlockId, steps: &mut Vec<(usize, bool)>) -> bool {
            for (i, block) in blocks.iter().enumerate() {
                steps.push((i, false));
                if block.id == id {
                    return true;
                }
                match &block.stmt {
                    Stmt::If {
                        then, otherwise, ..
                    } => {
                        if visit(then, id, steps) {
                            return true;
                        }
                        steps.last_mut().unwrap().1 = true;
                        if visit(otherwise, id, steps) {
                            return true;
                        }
                    }
                    Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. }
                        if visit(body, id, steps) =>
                    {
                        return true;
                    }
                    _ => {}
                }
                steps.pop();
            }
            false
        }
        let mut steps = Vec::new();
        let sections = [
            (BlockSection::Init, &project.init),
            (BlockSection::Frame, &project.frame),
        ]
        .into_iter()
        .chain(
            project
                .functions
                .iter()
                .enumerate()
                .map(|(i, f)| (BlockSection::Function(i), &f.body)),
        );
        for (section, blocks) in sections {
            if visit(blocks, id, &mut steps) {
                return Some(Self { id, section, steps });
            }
        }
        None
    }

    fn get<'a>(&self, project: &'a Project) -> Option<&'a ProjectBlock> {
        let mut blocks = match self.section {
            BlockSection::Init => &project.init,
            BlockSection::Frame => &project.frame,
            BlockSection::Function(i) => &project.functions.get(i)?.body,
        };
        for &(i, other) in &self.steps {
            let block = blocks.get(i)?;
            if block.id == self.id {
                return Some(block);
            }
            blocks = match &block.stmt {
                Stmt::If {
                    then, otherwise, ..
                } => {
                    if other {
                        otherwise
                    } else {
                        then
                    }
                }
                Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => body,
                _ => return None,
            };
        }
        None
    }
}

/// `Project` を保持するブロックエディター。
pub struct BlocksEditor {
    editor: Editor,
    state: AppState,
    runtime: CaptureRuntime,
    project: Project,
    section: BlockSection,
    loaded_sections: BTreeSet<BlockSection>,
    loaded: bool,
    body_only: bool,
    next_block_id: u32,
    range_path: Option<RangePath>,
    reload_needed: bool,
    reset_viewport: bool,
    positions_override: Option<BTreeMap<String, (f32, f32)>>,
    workspace_to_block: BTreeMap<String, BlockId>,
    selected: Option<BlockId>,
    last_field: Option<(String, String)>,
    reveal_pending: Option<BlockId>,
    /// 検索から来た内部 id の表示要求。`reveal_pending` と違い、本家と同じ積み木単位でそろえる。
    reveal_find_pending: Option<String>,
    section_switch_pending: bool,
    pending_events: Vec<BlocksEvent>,
    show_tmp_variables: bool,
    pending_function_focus: Option<usize>,
    pending_function_edit: Option<usize>,
    display_seconds: f64,
    report_machine: Option<(Project, ez_vm::Machine)>,
    report_evaluator: Option<ReportEvaluator>,
    temporary_section: Option<usize>,
    hooks_openable: Arc<std::sync::Mutex<BTreeMap<usize, bool>>>,
    jump_requests: Arc<std::sync::Mutex<Vec<(usize, String)>>>,
}

/// 値ブロックの結果表示で式を計算する側。ステージの VM を使い回すためにある。
pub type ReportEvaluator = Arc<dyn Fn(&ez_core::Expr, f64) -> Option<ez_vm::Value> + Send + Sync>;

impl BlocksEditor {
    pub fn new(project: Project, format: Option<wgpu::TextureFormat>) -> Self {
        let mut editor = Editor::new(format);
        let hooks_openable: Arc<std::sync::Mutex<BTreeMap<usize, bool>>> =
            Arc::new(std::sync::Mutex::new(BTreeMap::new()));
        let jump_requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        editor.set_hooks(Some(Arc::new(EzHooks {
            openable: hooks_openable.clone(),
            jump_requests: jump_requests.clone(),
        })));
        editor.set_external_history(true);
        editor.set_procedure_outputs_enabled(true);
        editor.enable_local_edits();
        editor.set_extension_button_visible(false);
        let section = BlockSection::Frame;
        let mut this = Self {
            editor,
            state: target_state(&project, section),
            runtime: CaptureRuntime::default(),
            workspace_to_block: BTreeMap::new(),
            project,
            section,
            loaded_sections: BTreeSet::new(),
            loaded: false,
            body_only: false,
            next_block_id: 1,
            range_path: None,
            reload_needed: false,
            reset_viewport: false,
            positions_override: None,
            selected: None,
            last_field: None,
            reveal_pending: None,
            reveal_find_pending: None,
            section_switch_pending: false,
            pending_events: Vec::new(),
            show_tmp_variables: false,
            pending_function_focus: None,
            pending_function_edit: None,
            display_seconds: 0.0,
            report_machine: None,
            report_evaluator: None,
            temporary_section: None,
            hooks_openable,
            jump_requests,
        };
        this.reload();
        this
    }

    /// 今表示している時刻。値ブロックを押したときの結果表示に使う。
    pub fn set_display_seconds(&mut self, seconds: f64) {
        self.display_seconds = seconds;
    }

    /// 結果表示の計算を外側の VM に任せる。未設定なら自分で組み立てる。
    pub fn set_report_evaluator(&mut self, evaluator: ReportEvaluator) {
        self.report_evaluator = Some(evaluator);
    }

    /// 直前のフレームで、開いている本文だけを更新した場合の履歴用。
    pub fn edited_body(&self) -> Option<BlockSection> {
        self.body_only.then_some(self.section)
    }

    /// 今の `Project`。編集が確定した時点で更新される。
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// 外側で読み直した `Project` に差し替える。エディター内の undo 履歴は捨てる。
    pub fn replace_project(&mut self, project: Project) {
        self.project = project;
        self.temporary_section = None;
        self.section = BlockSection::Frame;
        self.reload_needed = true;
        self.reset_viewport = true;
        self.positions_override = None;
    }

    /// タイムラインなどから来た変更に合わせる。見える位置は保つ。
    pub fn update_project(&mut self, project: Project) {
        self.project = project;
        self.temporary_section = None;
        self.reload_needed = true;
    }

    /// 開いている場所にあるルートブロックの位置。undo の画面状態に使う。
    pub fn root_positions(&self) -> BTreeMap<String, (f32, f32)> {
        if self.loaded {
            let workspace = self
                .editor
                .drag_before_workspace()
                .unwrap_or_else(|| self.editor.workspace());
            root_positions(workspace)
                .into_iter()
                .map(|(internal, at)| {
                    let stable = self
                        .project_block_id(&internal)
                        .map(block_ref)
                        .unwrap_or(internal);
                    (stable, at)
                })
                .collect()
        } else {
            BTreeMap::new()
        }
    }

    /// 次の再読み込みで使うルートブロックの位置を戻す。
    pub fn restore_root_positions(&mut self, positions: BTreeMap<String, (f32, f32)>) {
        self.positions_override = Some(positions);
    }

    /// 確定までは表示だけを差し替え、本文と入力欄の幅は確定時に同期する。
    pub fn preview_time_range(&mut self, project: &Project, id: BlockId, param: usize) -> bool {
        if self
            .range_path
            .as_ref()
            .is_none_or(|path| path.id != id || path.get(project).is_none())
        {
            self.range_path = RangePath::find(project, id);
        }
        let Some(path) = &self.range_path else {
            return false;
        };
        let Some(ProjectBlock {
            stmt: Stmt::Builtin { builtin, args, .. },
            ..
        }) = path.get(project)
        else {
            return false;
        };
        let params = builtin.params();
        if !is_time_pair(params, param) {
            return false;
        }
        let (Some(start), Some(length)) = (
            schema::effective_num(args, params, param),
            schema::effective_num(args, params, param + 1),
        ) else {
            return false;
        };
        let internal = self.internal_id(id);
        // 入力を個別にした形には範囲欄が無い。数値を止めず、通常の更新へ戻す。
        if let Some(block) = self.editor.workspace().blocks.get(&internal)
            && let Some((_, bits)) = parse_builtin_opcode(&block.opcode)
            && bits & TIME_BIT == 0
        {
            return false;
        }
        self.editor.preview_field(
            internal,
            time_field(&params[param]),
            format_time_range(start, length),
        );
        true
    }

    /// ドラッグ中の数値だけを、ワークスペースを作り直さずに表示へ写す。
    pub fn sync_display_project(&mut self, project: &Project) {
        self.editor.clear_field_preview();
        self.project.clone_from(project);
        let section = self.section;
        self.editor.patch_workspace(|workspace| {
            patch_workspace_display(workspace, project, section);
        });
    }

    /// 開いている編集場所。
    pub fn section(&self) -> BlockSection {
        self.section
    }

    /// タブに出す編集場所。補助関数は一時的に開いたときだけ右端に出す。
    pub fn section_labels(&self) -> impl Iterator<Item = (BlockSection, &str)> {
        let temporary = self.temporary_section.and_then(|index| {
            self.project
                .functions
                .get(index)
                .filter(|function| is_openable_function(function))
                .map(|function| (BlockSection::Function(index), function.name.as_str()))
        });
        [(BlockSection::Init, "init"), (BlockSection::Frame, "frame")]
            .into_iter()
            .chain(
                self.project
                    .functions
                    .iter()
                    .enumerate()
                    .filter(|(_, function)| function.role == FunctionRole::User)
                    .map(|(i, function)| (BlockSection::Function(i), function.name.as_str())),
            )
            .chain(temporary)
    }

    fn refresh_hooks_openable(&self) {
        let mut openable = self
            .hooks_openable
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        openable.clear();
        for (index, function) in self.project.functions.iter().enumerate() {
            openable.insert(index, is_openable_function(function));
        }
    }

    pub fn sections(&self) -> Vec<(BlockSection, String)> {
        let mut sections = vec![
            (BlockSection::Init, "init".to_owned()),
            (BlockSection::Frame, "frame".to_owned()),
        ];
        sections.extend(
            self.project
                .functions
                .iter()
                .enumerate()
                .filter(|(_, function)| function.role == FunctionRole::User)
                .map(|(index, function)| {
                    (
                        BlockSection::Function(index),
                        function_display_name(function),
                    )
                }),
        );
        if let Some(index) = self.temporary_section
            && let Some(function) = self.project.functions.get(index)
            && is_openable_function(function)
            && function.role != FunctionRole::User
        {
            sections.push((
                BlockSection::Function(index),
                function_display_name(function),
            ));
        }
        sections
    }

    /// 編集場所を切り替える。ワークスペースは rw-blocks の対象キャッシュに任せる。
    pub fn set_section(&mut self, section: BlockSection) -> bool {
        if !section_valid(&self.project, section, self.temporary_section) {
            return false;
        }
        if self.section == section {
            return true;
        }
        // 一時タブは、別の場所へ移ったら消える。
        if self
            .temporary_section
            .is_some_and(|index| section != BlockSection::Function(index))
        {
            self.temporary_section = None;
        }
        if let BlockSection::Function(index) = section
            && self.temporary_section == Some(index)
            && !self
                .state
                .targets
                .iter()
                .any(|target| target.id == section.target_id())
            && let Some(function) = self.project.functions.get(index)
        {
            self.state.targets.push(Target {
                id: section.target_id(),
                name: function.name.clone(),
                is_stage: true,
                ..Target::default()
            });
        }
        self.section = section;
        self.section_switch_pending = true;
        self.state.editing_target = Some(section.target_id());
        self.send_section_if_needed();
        true
    }

    /// ブロックまでスクロールし、短く点滅させる。別の関数にあるときは先にその場所へ移る。
    pub fn reveal(&mut self, block: BlockId) {
        if let Some(section) = section_containing_block(&self.project, block) {
            self.set_section(section);
            self.reveal_pending = Some(block);
        }
    }

    /// 修飾クリックで検索欄へ送る指定を取り出す。
    pub fn take_find_focus(&mut self) -> Option<rw_addons::blocks::FindFocus> {
        self.editor.take_find_focus()
    }

    /// 検索で選んだ位置を開く。1zengine では target が編集する section を指す。
    pub fn reveal_find_location(&mut self, location: &rw_addons::blocks::Location) -> bool {
        let rw_addons::blocks::Location::Block { target, block } = location else {
            return false;
        };
        if block.is_empty() {
            return false;
        }
        let Some(section) = section_from_target_id(target) else {
            return false;
        };
        if let BlockSection::Function(index) = section
            && self
                .project
                .functions
                .get(index)
                .is_some_and(|function| function.role != FunctionRole::User)
        {
            if !self
                .project
                .functions
                .get(index)
                .is_some_and(is_openable_function)
            {
                return false;
            }
            self.temporary_section = Some(index);
        }
        if !self.set_section(section) {
            return false;
        }
        self.reveal_find_pending = Some(block.clone());
        true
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
        self.loaded_sections.clear();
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
        self.finish_pending_function_action();
        self.runtime.begin();
        self.editor
            .show(ui, &mut self.state, &mut self.runtime, theme);
        rw_gui::modals::show(ui.ctx(), &mut self.state, &mut self.runtime, theme);
        let edited = self.editor.take_local_edit() || self.runtime.edited;
        self.body_only = false;
        let extension_actions = self.runtime.finish();
        let var_renames = self.runtime.take_var_renames();
        let var_deletions = self.runtime.take_var_deletions();

        let mut events = std::mem::take(&mut self.pending_events);
        if edited {
            let signatures_before = user_function_signatures(&self.project);
            let vars = self.project.vars.clone();
            let functions_before = self.project.functions.len();
            let forms_before = definitions::builtin_forms(&self.project);
            for (old, new) in var_renames {
                let _ = rename_variable(&mut self.project, &old, new);
            }
            for name in var_deletions {
                delete_variable_references(&mut self.project, &name);
            }
            self.apply_workspace();
            self.refresh_hooks_openable();
            let signatures_changed = signatures_before != user_function_signatures(&self.project);
            self.body_only = events.is_empty() && !signatures_changed && vars == self.project.vars;
            // 貼り付けなどで今まで無かった形のブロックが来たら、その定義も送る。
            let forms_changed = forms_before != definitions::builtin_forms(&self.project);
            if signatures_changed || vars != self.project.vars || forms_changed {
                self.state.targets = section_targets(&self.project);
                self.editor.set_toolbox_xml(Some(toolbox_xml_with_tmp(
                    &self.project,
                    self.show_tmp_variables,
                )));
                self.send_definitions();
            }
            // 作られたばかりの関数があれば、その定義へ移る。
            // frame 側に残った定義ブロックは、戻ったときに作り直して消す。
            if signatures_changed && self.project.functions.len() > functions_before {
                let index = self.project.functions.len() - 1;
                if self.project.functions[index].role == FunctionRole::User {
                    self.loaded_sections.remove(&BlockSection::Frame);
                    self.loaded_sections.remove(&BlockSection::Init);
                    self.open_function(index, false);
                }
            }
            events.push(BlocksEvent::Edited);
        }

        for (clicked, from_flyout) in self.runtime.take_stackclicks() {
            let report = if from_flyout {
                self.flyout_report(&clicked)
            } else {
                self.workspace_report(&clicked)
            };
            if let Some((id, value)) = report {
                self.editor.on_event(&Event::VisualReport { id, value });
            }
        }

        for action in extension_actions {
            if action.as_str() == "EZ_TOGGLE_TMP_VARIABLES" {
                self.show_tmp_variables = !self.show_tmp_variables;
                self.editor.set_toolbox_xml(Some(toolbox_xml_with_tmp(
                    &self.project,
                    self.show_tmp_variables,
                )));
            }
        }
        for AddonAction { id, block_id, .. } in self.editor.take_addon_actions() {
            match id.as_str() {
                "ez_expand_inputs" => {
                    if let Some(block_id) = block_id {
                        self.expand_inputs(&block_id);
                    }
                }
                "ez_edit_function" => {
                    if let Some(index) = block_id
                        .as_deref()
                        .and_then(|block| self.call_function_index(block))
                    {
                        self.open_function(index, true);
                    }
                }
                "ez_go_to_function_definition" => {
                    if let Some(block) = block_id
                        && let Some(index) = self.call_function_index(&block)
                    {
                        self.open_function_jump(index, block, &mut events);
                    }
                }
                _ => {
                    if let Some(color) = id.strip_prefix("ez_expand_color:")
                        && let Some(block_id) = block_id
                    {
                        self.change_color_input(&block_id, color, true);
                    } else if let Some(color) = id.strip_prefix("ez_collapse_color:")
                        && let Some(block_id) = block_id
                    {
                        self.change_color_input(&block_id, color, false);
                    }
                }
            }
        }

        let jumps = std::mem::take(
            &mut *self
                .jump_requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for (index, source_block) in jumps {
            self.open_function_jump(index, source_block, &mut events);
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

        if self.section_switch_pending {
            // 新しい対象の配置とスクロール範囲ができてから合わせる。
            self.section_switch_pending = false;
        } else {
            let pending = if let Some(internal) = &self.reveal_find_pending {
                Some((internal.clone(), true))
            } else {
                self.reveal_pending
                    .map(|reveal| (self.internal_id(reveal), false))
            };
            if let Some((internal, from_find)) = pending {
                let internal = if from_find {
                    parse_block_ref(&internal)
                        .map(|block| self.internal_id(block))
                        .unwrap_or(internal)
                } else {
                    internal
                };
                let focused = if from_find {
                    self.editor.focus_block(&internal)
                } else {
                    self.editor.focus_block_start(&internal)
                };
                if focused {
                    if from_find {
                        self.reveal_find_pending = None;
                    } else {
                        self.reveal_pending = None;
                    }
                }
            }
        }

        events
    }

    fn call_function_index(&self, internal: &str) -> Option<usize> {
        let block = self
            .editor
            .workspace()
            .blocks
            .get(internal)
            .or_else(|| self.editor.flyout_workspace().blocks.get(internal))?;
        let index = parse_call_opcode(&block.opcode)?;
        self.project
            .functions
            .get(index)
            .filter(|function| is_openable_function(function))
            .map(|_| index)
    }

    /// 呼び出し元から関数定義へ移り、find-bar の履歴へ残せるようにイベントへ載せる。
    fn open_function_jump(
        &mut self,
        index: usize,
        source_block: String,
        events: &mut Vec<BlocksEvent>,
    ) {
        let source = rw_addons::blocks::Location::Block {
            target: self.section.target_id(),
            block: source_block,
        };
        let definition = rw_addons::blocks::Location::Block {
            target: BlockSection::Function(index).target_id(),
            block: schema::root_function(index),
        };
        if self.open_function(index, false) {
            events.push(BlocksEvent::JumpedToDefinition { source, definition });
        }
    }

    fn open_function(&mut self, index: usize, edit: bool) -> bool {
        if self
            .project
            .functions
            .get(index)
            .is_some_and(|function| function.role != FunctionRole::User)
        {
            self.temporary_section = Some(index);
        }
        if !self.set_section(BlockSection::Function(index)) {
            return false;
        }
        if edit {
            self.pending_function_edit = Some(index);
        } else {
            self.pending_function_focus = Some(index);
        }
        true
    }

    fn workspace_report(&mut self, clicked: &str) -> Option<(String, String)> {
        let (anchor, expr) = {
            let workspace = self.editor.workspace();
            let block = workspace.blocks.get(clicked)?;
            if !is_reporter_opcode(&block.opcode) {
                return None;
            }
            // 内側が押されたら、その塊の一番外の値ブロックを見る。
            let mut anchor = clicked.to_owned();
            while let Some(rw_blocks::blocks_model::Socket::Input(parent, _)) =
                workspace.parent_of(&anchor)
            {
                if !workspace
                    .blocks
                    .get(&parent)
                    .is_some_and(|block| is_reporter_opcode(&block.opcode))
                {
                    break;
                }
                anchor = parent;
            }
            let expr = xml_read::parse_expr(workspace, workspace.blocks.get(&anchor)?);
            (anchor, expr)
        };
        let value = self.eval_report(&expr);
        Some((anchor, value))
    }

    fn flyout_report(&mut self, clicked: &str) -> Option<(String, String)> {
        let (anchor, expr) = {
            let workspace = self.editor.flyout_workspace();
            let start = workspace
                .blocks
                .get(clicked)
                .filter(|block| is_reporter_opcode(&block.opcode))
                .map(|_| clicked.to_owned())
                .or_else(|| {
                    workspace
                        .blocks
                        .iter()
                        .find(|(_, block)| flyout_template_matches(block, clicked))
                        .map(|(id, _)| id.clone())
                })?;
            // 内側が押されたら、その塊の一番外の値ブロックを見る。
            let mut anchor = start;
            while let Some(rw_blocks::blocks_model::Socket::Input(parent, _)) =
                workspace.parent_of(&anchor)
            {
                if !workspace
                    .blocks
                    .get(&parent)
                    .is_some_and(|block| is_reporter_opcode(&block.opcode))
                {
                    break;
                }
                anchor = parent;
            }
            let expr = xml_read::parse_expr(workspace, workspace.blocks.get(&anchor)?);
            (anchor, expr)
        };
        let value = self.eval_report(&expr);
        Some((anchor, value))
    }

    fn eval_report(&mut self, expr: &ez_core::Expr) -> String {
        let seconds = self.display_seconds;
        if let Some(evaluator) = &self.report_evaluator {
            return evaluator(expr, seconds)
                .map(format_report_value)
                .unwrap_or_default();
        }
        let machine = match self.report_machine() {
            Some(machine) => machine,
            None => return String::new(),
        };
        let mut out = Vec::new();
        if machine.frame(seconds, &mut out).is_err() {
            return String::new();
        }
        match machine.eval_expr(expr) {
            Some(value) => format_report_value(value),
            None => String::new(),
        }
    }

    fn report_machine(&mut self) -> Option<&mut ez_vm::Machine> {
        let stale = self
            .report_machine
            .as_ref()
            .is_none_or(|(project, _)| *project != self.project);
        if stale {
            let program = ez_vm::Program::compile(&self.project).ok()?;
            let machine = ez_vm::Machine::new(Arc::new(program)).ok()?;
            self.report_machine = Some((self.project.clone(), machine));
        }
        self.report_machine.as_mut().map(|(_, machine)| machine)
    }

    fn finish_pending_function_action(&mut self) {
        for (edit, pending) in [
            (false, self.pending_function_focus),
            (true, self.pending_function_edit),
        ] {
            let Some(index) = pending else {
                continue;
            };
            if self.section != BlockSection::Function(index) {
                continue;
            }
            let root = schema::root_function(index);
            let focused = if edit {
                self.editor.focus_block_start(&root)
            } else {
                // jump-to-def は本家と同じく、積み木の先頭を基準に画面へ入れる。
                self.editor.focus_block(&root)
            };
            if focused {
                if edit {
                    self.editor.edit_procedure_definition(&root);
                    self.pending_function_edit = None;
                } else {
                    self.pending_function_focus = None;
                }
            }
        }
    }

    fn expand_inputs(&mut self, internal: &str) {
        let Some(block) = self.project_block_id(internal) else {
            return;
        };
        let changed = {
            let project = &self.project;
            let mut expanded = false;
            self.editor
                .update_workspace(&mut self.runtime, |workspace| {
                    expanded = expand::expand_builtin_inputs(workspace, project, internal, block);
                });
            expanded
        };
        if changed {
            let forms_before = definitions::builtin_forms(&self.project);
            self.editor.take_local_edit();
            self.apply_workspace();
            if forms_before != definitions::builtin_forms(&self.project) {
                self.send_definitions();
            }
            self.pending_events.push(BlocksEvent::Edited);
        }
    }

    fn change_color_input(&mut self, internal: &str, color: &str, expand: bool) {
        let Some(block) = self.project_block_id(internal) else {
            return;
        };
        // 色の値を作品側から読むので、切り替え前にワークスペースの編集を取り込む。
        self.editor.take_local_edit();
        self.apply_workspace();
        let changed = {
            let project = &self.project;
            let mut changed = false;
            self.editor
                .update_workspace(&mut self.runtime, |workspace| {
                    changed = if expand {
                        expand::expand_builtin_color(workspace, project, internal, block, color)
                    } else {
                        expand::collapse_builtin_color(workspace, project, internal, block, color)
                    };
                });
            changed
        };
        if changed {
            let forms_before = definitions::builtin_forms(&self.project);
            self.editor.take_local_edit();
            self.apply_workspace();
            if forms_before != definitions::builtin_forms(&self.project) {
                self.send_definitions();
            }
            self.pending_events.push(BlocksEvent::Edited);
        }
    }

    fn apply_workspace(&mut self) {
        let id_map = xml_read::apply_workspace(
            self.editor.workspace(),
            &mut self.project,
            &self.workspace_to_block,
            Some(self.section),
            &mut self.next_block_id,
        );
        self.workspace_to_block.extend(
            id_map
                .into_iter()
                .filter(|(key, _)| parse_block_ref(key).is_none()),
        );
    }

    fn internal_id(&self, id: BlockId) -> String {
        let stable = block_ref(id);
        let blocks = &self.editor.workspace().blocks;
        if blocks.contains_key(&stable) {
            return stable;
        }
        self.workspace_to_block
            .iter()
            .find(|(key, value)| **value == id && blocks.contains_key(*key))
            .map_or(stable, |(key, _)| key.clone())
    }

    fn project_block_id(&self, internal: &str) -> Option<BlockId> {
        self.workspace_to_block
            .get(internal)
            .copied()
            .or_else(|| parse_block_ref(internal))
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
        self.next_block_id = xml_read::next_block_id(&self.project);
        self.range_path = None;
        self.editor.clear_field_preview();
        let positions = self.positions_override.take().unwrap_or_else(|| {
            if self.loaded && !self.reset_viewport {
                self.root_positions()
            } else {
                BTreeMap::new()
            }
        });
        let viewport = (self.loaded && !self.reset_viewport).then(|| self.editor.pan_zoom());
        self.reset_viewport = false;
        self.editor.on_event(&Event::ProjectLoaded);
        if let Some((pan, zoom)) = viewport {
            self.editor.set_pan_zoom(pan, zoom);
        }
        if self.temporary_section.is_some_and(|index| {
            !self
                .project
                .functions
                .get(index)
                .is_some_and(is_openable_function)
        }) {
            self.temporary_section = None;
        }
        if !section_valid(&self.project, self.section, self.temporary_section) {
            self.section = BlockSection::Init;
        }
        self.refresh_hooks_openable();
        self.state = target_state(&self.project, self.section);
        self.loaded_sections.clear();
        self.editor.set_toolbox_xml(Some(toolbox_xml_with_tmp(
            &self.project,
            self.show_tmp_variables,
        )));
        self.send_definitions();
        self.send_section_workspace(&positions);
        self.workspace_to_block.clear();
        self.loaded = true;
        self.last_field = None;
    }

    fn send_section_if_needed(&mut self) {
        if !self.loaded || self.reload_needed {
            return;
        }
        let target = self.section.target_id();
        let available = self.editor.current_target() == Some(target.as_str())
            || self.editor.target_cached(&target);
        if !self.loaded_sections.contains(&self.section) || !available {
            if self.loaded_sections.contains(&self.section) {
                // 退避先から外れた本文は、編集後の値に合わせて入力欄の形が変わり得る。
                self.send_definitions();
            }
            self.send_section_workspace(&BTreeMap::new());
        }
    }

    fn send_definitions(&mut self) {
        self.editor.on_event(&Event::ToolboxUpdate {
            target: None,
            xml: String::new(),
            blocks_json: definitions::definitions_json(&self.project),
        });
    }

    fn send_section_workspace(&mut self, positions: &BTreeMap<String, (f32, f32)>) {
        self.editor.set_toolbox_xml(Some(toolbox_xml_with_tmp(
            &self.project,
            self.show_tmp_variables,
        )));
        self.editor.on_event(&Event::WorkspaceUpdate {
            target: self.section.target_id(),
            xml: xml_write::section_workspace_xml(&self.project, self.section, positions),
        });
        self.loaded_sections.insert(self.section);
    }
}

fn target_state(project: &Project, section: BlockSection) -> AppState {
    AppState {
        targets: section_targets(project),
        editing_target: Some(section.target_id()),
        ..AppState::default()
    }
}

fn section_targets(project: &Project) -> Vec<Target> {
    let target = |id: String, name: String| Target {
        id,
        name,
        is_stage: true,
        ..Target::default()
    };
    let mut targets = vec![
        target(TARGET_INIT.to_owned(), "init".to_owned()),
        target(TARGET_FRAME.to_owned(), "frame".to_owned()),
    ];
    targets.extend(
        project
            .functions
            .iter()
            .enumerate()
            .filter(|(_, function)| function.role == FunctionRole::User)
            .map(|(index, function)| {
                target(
                    BlockSection::Function(index).target_id(),
                    function.name.clone(),
                )
            }),
    );
    targets
}

fn section_from_target_id(target: &str) -> Option<BlockSection> {
    match target {
        TARGET_INIT => Some(BlockSection::Init),
        TARGET_FRAME => Some(BlockSection::Frame),
        _ => target
            .strip_prefix(TARGET_FUNCTION_PREFIX)
            .and_then(|index| index.parse::<usize>().ok())
            .map(BlockSection::Function),
    }
}

fn section_valid(project: &Project, section: BlockSection, temporary: Option<usize>) -> bool {
    match section {
        BlockSection::Init | BlockSection::Frame => true,
        BlockSection::Function(index) => project.functions.get(index).is_some_and(|function| {
            function.role == FunctionRole::User
                || (temporary == Some(index) && is_openable_function(function))
        }),
    }
}

/// 編集してよい関数か。本体がない固定のものは開けない。
fn is_openable_function(function: &ez_core::Function) -> bool {
    function.role == FunctionRole::User || !function.body.is_empty()
}

#[derive(Default)]
struct CaptureRuntime {
    edited: bool,
    extension_actions: Vec<String>,
    var_renames: Vec<(String, String)>,
    var_deletions: Vec<String>,
    stackclicks: Vec<(String, bool)>,
}

impl CaptureRuntime {
    fn begin(&mut self) {
        self.edited = false;
        self.extension_actions.clear();
        self.var_renames.clear();
        self.var_deletions.clear();
        self.stackclicks.clear();
    }

    fn take_stackclicks(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.stackclicks)
    }

    fn finish(&mut self) -> Vec<String> {
        std::mem::take(&mut self.extension_actions)
    }

    fn take_var_renames(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.var_renames)
    }

    fn take_var_deletions(&mut self) -> Vec<String> {
        std::mem::take(&mut self.var_deletions)
    }
}

impl Runtime for CaptureRuntime {
    fn send(&mut self, cmd: Command) {
        match cmd {
            Command::BlockEvent { json } => {
                if let Ok(event) = serde_json::from_str::<serde_json::Value>(&json) {
                    let kind = event.get("type").and_then(|kind| kind.as_str());
                    if kind == Some("var_rename")
                        && let (Some(old), Some(new)) = (
                            event.get("oldName").and_then(|name| name.as_str()),
                            event.get("newName").and_then(|name| name.as_str()),
                        )
                    {
                        self.var_renames.push((old.to_owned(), new.to_owned()));
                    }
                    if kind == Some("var_delete")
                        && let Some(name) = event.get("varName").and_then(|name| name.as_str())
                    {
                        self.var_deletions.push(name.to_owned());
                    }
                    if kind == Some("ui")
                        && event.get("element").and_then(|v| v.as_str()) == Some("stackclick")
                        && let Some(block_id) = event.get("blockId").and_then(|v| v.as_str())
                    {
                        let from_flyout =
                            event.get("listener").and_then(|v| v.as_str()) == Some("flyout");
                        self.stackclicks.push((block_id.to_owned(), from_flyout));
                    }
                    if matches!(
                        kind,
                        Some(
                            "create"
                                | "delete"
                                | "move"
                                | "change"
                                | "var_create"
                                | "var_rename"
                                | "var_delete"
                        )
                    ) {
                        self.edited = true;
                    }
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

struct EzHooks {
    openable: Arc<std::sync::Mutex<BTreeMap<usize, bool>>>,
    jump_requests: Arc<std::sync::Mutex<Vec<(usize, String)>>>,
}

impl Hooks for EzHooks {
    fn jump_to_definition(&self, block: BlockView<'_>) -> bool {
        let Some(index) = parse_call_opcode(block.opcode) else {
            return false;
        };
        let openable = self
            .openable
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&index)
            .copied()
            .unwrap_or(false);
        if !openable {
            return false;
        }
        self.jump_requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((index, block.id.to_owned()));
        true
    }

    fn context_menu(&self, block: Option<BlockView<'_>>, items: &mut Vec<MenuItem>) {
        if let Some(block) = &block
            && let Some((builtin, bits)) = parse_builtin_opcode(block.opcode)
        {
            let params = builtin.params();
            let color_field_clicked = block.field.as_deref().is_some_and(|field| {
                field.strip_prefix("C_").is_some_and(|color| {
                    builtin
                        .param_index(color)
                        .is_some_and(|index| is_color_start(params, index))
                })
            });
            if bits != 0 && !color_field_clicked {
                items.push(MenuItem {
                    id: "ez_expand_inputs".to_owned(),
                    label: "Use separate inputs".to_owned(),
                    enabled: true,
                });
            }
            for (index, param) in params.iter().enumerate() {
                if !is_color_start(params, index) {
                    continue;
                }
                let bit = color_bit(params, index);
                let color = param.name;
                if bits & bit != 0 {
                    let field_name = color_field_name(param);
                    if block.field.as_deref() == Some(field_name.as_str()) {
                        items.push(MenuItem {
                            id: format!("ez_expand_color:{color}"),
                            label: "Use separate inputs".to_owned(),
                            enabled: true,
                        });
                    }
                } else {
                    items.push(MenuItem {
                        id: format!("ez_collapse_color:{color}"),
                        label: "Use color picker".to_owned(),
                        enabled: true,
                    });
                }
            }
        }
        let call_openable = block.and_then(|block| {
            let index = parse_call_opcode(block.opcode)?;
            self.openable
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&index)
                .copied()
                .unwrap_or(false)
                .then_some(index)
        });
        if call_openable.is_some() {
            items.push(MenuItem {
                id: "ez_edit_function".to_owned(),
                label: "Edit".to_owned(),
                enabled: true,
            });
            items.push(MenuItem {
                id: "ez_go_to_function_definition".to_owned(),
                label: "Go to definition".to_owned(),
                enabled: true,
            });
        }
    }
}

type FunctionSignature = (
    String,
    Vec<String>,
    Option<String>,
    Vec<String>,
    Vec<String>,
);

fn function_display_name(function: &ez_core::Function) -> String {
    if let Some(template) = &function.template {
        let first_label =
            schema::parse_proccode(template)
                .into_iter()
                .find_map(|part| match part {
                    schema::ProcPart::Label(label) => Some(label),
                    schema::ProcPart::Arg(_) => None,
                });
        return first_label
            .map(|label| {
                label
                    .trim_end_matches(|c: char| c.is_whitespace() || c == '(' || c == ',')
                    .to_owned()
            })
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| function.name.clone());
    }
    let mut name = function.name.as_str();
    for param in function.params.iter().rev() {
        if let Some(stripped) = name.strip_suffix(param.as_str()) {
            name = stripped.trim_end();
        }
    }
    name.to_owned()
}

fn is_reporter_opcode(opcode: &str) -> bool {
    matches!(
        opcode,
        "math_number"
            | "math_positive_number"
            | "math_whole_number"
            | "math_integer"
            | "text"
            | "ez_bool"
            | "ez_var"
            | "data_variable"
            | "data_listcontents"
            | "ez_var_at"
            | "argument_reporter_string_number"
            | "argument_reporter_boolean"
            | "ez_arg"
            | "ez_clock"
            | "ez_clock_beat"
            | "ez_clock_seconds"
            | "ez_clock_section"
            | "ez_clock_lyric"
            | "ez_not"
            | "ez_round"
            | "ez_math"
            | "ez_length"
            | "ez_list_length"
    ) || schema::parse_binary_opcode(opcode).is_some()
}

fn flyout_template_matches(block: &rw_blocks::blocks_model::Block, vm_id: &str) -> bool {
    if block.opcode == vm_id {
        return true;
    }
    let field = match block.opcode.as_str() {
        "data_variable" => "VARIABLE",
        "data_listcontents" => "LIST",
        _ => return false,
    };
    block
        .fields
        .get(field)
        .and_then(|field| field.id.as_deref())
        == Some(vm_id)
}

fn format_report_value(value: ez_vm::Value) -> String {
    match value {
        ez_vm::Value::Num(value) => {
            if value.is_nan() {
                "NaN".to_owned()
            } else if value == f64::INFINITY {
                "Infinity".to_owned()
            } else if value == f64::NEG_INFINITY {
                "-Infinity".to_owned()
            } else if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
                format!("{}", value as i64)
            } else {
                format!("{value}")
            }
        }
        ez_vm::Value::Text(value) => value,
        ez_vm::Value::Bool(value) => value.to_string(),
    }
}

fn delete_variable_references(project: &mut Project, name: &str) {
    delete_variable_in_blocks(&mut project.init, name, false);
    delete_variable_in_blocks(&mut project.frame, name, false);
    for function in &mut project.functions {
        let shadowed = function.locals.iter().any(|local| local == name)
            || function.outputs.iter().any(|output| output == name);
        delete_variable_in_blocks(&mut function.body, name, shadowed);
    }
}

fn delete_variable_in_blocks(blocks: &mut Vec<ProjectBlock>, name: &str, shadowed: bool) {
    blocks.retain_mut(|block| match &mut block.stmt {
        Stmt::Assign { to, value, .. } => {
            scrub_deleted_variable(value, name, shadowed);
            scrub_place_index(&mut to.index, name, shadowed);
            shadowed || to.var.as_str() != name
        }
        Stmt::Push { list, value } => {
            scrub_deleted_variable(value, name, shadowed);
            shadowed || list.as_str() != name
        }
        Stmt::Clear { list } => shadowed || list.as_str() != name,
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            scrub_deleted_variable(cond, name, shadowed);
            delete_variable_in_blocks(then, name, shadowed);
            delete_variable_in_blocks(otherwise, name, shadowed);
            true
        }
        Stmt::Repeat { times, body } => {
            scrub_deleted_variable(times, name, shadowed);
            delete_variable_in_blocks(body, name, shadowed);
            true
        }
        Stmt::RepeatUntil { cond, body } => {
            scrub_deleted_variable(cond, name, shadowed);
            delete_variable_in_blocks(body, name, shadowed);
            true
        }
        Stmt::Call { args, outputs, .. } => {
            for arg in args {
                scrub_deleted_variable(arg, name, shadowed);
            }
            for output in &mut *outputs {
                scrub_place_index(&mut output.to.index, name, shadowed);
            }
            shadowed || outputs.iter().all(|output| output.to.var.as_str() != name)
        }
        Stmt::Builtin { args, outputs, .. } => {
            for arg in args.iter_mut().flatten() {
                scrub_deleted_variable(arg, name, shadowed);
            }
            for output in &mut *outputs {
                scrub_place_index(&mut output.to.index, name, shadowed);
            }
            shadowed || outputs.iter().all(|output| output.to.var.as_str() != name)
        }
        Stmt::Return | Stmt::Comment { .. } => true,
    });
}

fn scrub_place_index(index: &mut Option<Box<Expr>>, name: &str, shadowed: bool) {
    if let Some(index) = index {
        scrub_deleted_variable(index, name, shadowed);
    }
}

fn scrub_deleted_variable(expr: &mut Expr, name: &str, shadowed: bool) {
    if !shadowed
        && match expr {
            Expr::Read { place } => place.var == name,
            Expr::ListLength { list } => list == name,
            _ => false,
        }
    {
        *expr = Expr::Num { value: 0.0 };
        return;
    }
    match expr {
        Expr::Read { place } => scrub_place_index(&mut place.index, name, shadowed),
        Expr::Binary { a, b, .. } => {
            scrub_deleted_variable(a, name, shadowed);
            scrub_deleted_variable(b, name, shadowed);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            scrub_deleted_variable(a, name, shadowed);
        }
        Expr::Num { .. }
        | Expr::Text { .. }
        | Expr::Bool { .. }
        | Expr::Arg { .. }
        | Expr::Clock { .. }
        | Expr::ListLength { .. } => {}
    }
}

fn user_function_signatures(project: &Project) -> Vec<FunctionSignature> {
    project
        .functions
        .iter()
        .filter(|function| function.role == FunctionRole::User)
        .map(|function| {
            (
                function.name.clone(),
                function.params.clone(),
                function.template.clone(),
                function.outputs.clone(),
                function.locals.clone(),
            )
        })
        .collect()
}

fn patch_workspace_display(
    workspace: &mut rw_blocks::blocks_model::Workspace,
    project: &Project,
    section: BlockSection,
) {
    let blocks: &[ProjectBlock] = match section {
        BlockSection::Init => &project.init,
        BlockSection::Frame => &project.frame,
        BlockSection::Function(index) => project
            .functions
            .get(index)
            .filter(|function| function.role == FunctionRole::User)
            .map_or(&[], |function| function.body.as_slice()),
    };
    patch_chain_display(workspace, blocks);
}

fn patch_chain_display(
    workspace: &mut rw_blocks::blocks_model::Workspace,
    blocks: &[ProjectBlock],
) {
    for block in blocks {
        if let Stmt::Builtin { builtin, args, .. } = &block.stmt {
            patch_builtin_display(workspace, block.id, *builtin, args);
        }
        match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                patch_chain_display(workspace, then);
                patch_chain_display(workspace, otherwise);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                patch_chain_display(workspace, body);
            }
            _ => {}
        }
    }
}

fn patch_builtin_display(
    workspace: &mut rw_blocks::blocks_model::Workspace,
    id: BlockId,
    builtin: ez_core::Builtin,
    args: &[Option<Expr>],
) {
    let internal = block_ref(id);
    let params = builtin.params();
    let bits = builtin_features(builtin, args);
    let mut index = 0;
    while index < params.len() {
        let param = &params[index];
        if bits & TIME_BIT != 0 && is_time_pair(params, index) {
            let start = args.get(index).and_then(Option::as_ref).and_then(num_expr);
            let length = args
                .get(index + 1)
                .and_then(Option::as_ref)
                .and_then(num_expr);
            if let (Some(start), Some(length)) = (start, length)
                && let Some(field) = workspace
                    .blocks
                    .get_mut(&internal)
                    .and_then(|block| block.fields.get_mut(&time_field(param)))
            {
                field.text = schema::format_time_range(start, length);
            }
            index += 2;
            continue;
        }
        if let Some(value) = args.get(index).and_then(Option::as_ref).and_then(num_expr) {
            patch_number_input(workspace, &internal, &param_input(param), value);
        }
        index += 1;
    }
}

fn patch_number_input(
    workspace: &mut rw_blocks::blocks_model::Workspace,
    parent: &str,
    input: &str,
    value: f64,
) {
    let Some(input_id) = workspace
        .blocks
        .get(parent)
        .and_then(|block| block.inputs.get(input))
        .and_then(|input| input.visible().cloned())
    else {
        return;
    };
    if let Some(field) = workspace
        .blocks
        .get_mut(&input_id)
        .and_then(|block| block.fields.get_mut("NUM"))
    {
        field.text = number_text(value);
    }
}

fn num_expr(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Num { value } => Some(*value),
        _ => None,
    }
}

fn section_containing_block(project: &Project, id: BlockId) -> Option<BlockSection> {
    if chain_contains(&project.init, id) {
        return Some(BlockSection::Init);
    }
    if chain_contains(&project.frame, id) {
        return Some(BlockSection::Frame);
    }
    project
        .functions
        .iter()
        .enumerate()
        .find(|(_, function)| {
            function.role == FunctionRole::User && chain_contains(&function.body, id)
        })
        .map(|(index, _)| BlockSection::Function(index))
}

fn chain_contains(blocks: &[ProjectBlock], id: BlockId) -> bool {
    blocks.iter().any(|block| {
        block.id == id
            || match &block.stmt {
                Stmt::If {
                    then, otherwise, ..
                } => chain_contains(then, id) || chain_contains(otherwise, id),
                Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                    chain_contains(body, id)
                }
                _ => false,
            }
    })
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

#[cfg(test)]
mod tests {
    include!("edit_bench.rs");
    use super::*;
    use egui::{Context, Pos2, Rect, vec2};
    use ez_core::{
        Assign, BinaryOp, Builtin, FORMAT, Function, Output, Place, Stage, Timeline, Var, VarKind,
    };

    fn frame(ctx: &Context, editor: &mut BlocksEditor, theme: &Theme, screen: Rect) {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let _ = editor.show_with_theme(ui, theme);
            },
        )
        .drop_without_applying_deltas();
    }

    fn reveal_test_project() -> (Project, BlockId) {
        let mut args = vec![None; Builtin::Easing.params().len()];
        let text = |value: &str| Expr::Text {
            value: value.to_owned(),
        };
        let num = |value| Expr::Num { value };
        let long = "とても長い値でブロックを画面より広くする".repeat(12);
        let wide = Expr::Binary {
            kind: BinaryOp::Join,
            a: Box::new(text(&long)),
            b: Box::new(text(&long)),
        };
        for (name, value) in [
            ("kind", text("In")),
            ("start", num(4.0)),
            ("length", num(4.0)),
            ("from", num(0.0)),
            ("to", wide),
        ] {
            let index = Builtin::Easing.param_index(name).unwrap();
            args[index] = Some(value);
        }
        let block = BlockId(1);
        let project = Project {
            format: FORMAT,
            name: "reveal".to_owned(),
            stage: Stage {
                width: 1280,
                height: 720,
                fps: 60.0,
            },
            timeline: Timeline {
                bpm: 120.0,
                offset: 0.0,
                end: 32.0,
                music: None,
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: vec![Var {
                name: "camera.x".to_owned(),
                kind: VarKind::Scalar,
            }],
            functions: vec![Function {
                name: "Camera".to_owned(),
                params: Vec::new(),
                template: None,
                outputs: Vec::new(),
                locals: Vec::new(),
                body: vec![ProjectBlock {
                    id: block,
                    stmt: Stmt::Builtin {
                        builtin: Builtin::Easing,
                        args,
                        outputs: vec![Output {
                            to: Place {
                                var: "camera.x".to_owned(),
                                index: None,
                            },
                            how: Assign::Set,
                        }],
                    },
                }],
                role: FunctionRole::User,
            }],
            init: Vec::new(),
            frame: Vec::new(),
            costumes: Vec::new(),
            sounds: Vec::new(),
        };
        (project, block)
    }

    #[test]
    fn range_preview_keeps_the_committed_body_and_handles_nested_blocks() {
        let (mut project, id) = reveal_test_project();
        let body = std::mem::take(&mut project.functions[0].body);
        project.functions[0].body.push(ProjectBlock {
            id: BlockId(2),
            stmt: Stmt::If {
                cond: Expr::Num { value: 1.0 },
                then: vec![],
                otherwise: body,
            },
        });
        let mut editor = BlocksEditor::new(project.clone(), None);
        let param = Builtin::Easing.param_index("start").unwrap();
        let original = project.clone();
        assert!(set_time_range_in_blocks(
            &mut project.functions[0].body,
            id,
            "start",
            9.0,
            3.0
        ));
        assert!(editor.preview_time_range(&project, id, param));
        assert_eq!(editor.project(), &original);
        assert_eq!(
            editor
                .range_path
                .as_ref()
                .unwrap()
                .get(&project)
                .unwrap()
                .id,
            id
        );
    }

    #[test]
    fn range_preview_falls_back_when_inputs_are_expanded() {
        let (project, id) = reveal_test_project();
        let mut editor = BlocksEditor::new(project.clone(), None);
        editor.editor.patch_workspace(|workspace| {
            workspace.blocks.insert(
                block_ref(id),
                rw_blocks::blocks_model::Block {
                    opcode: crate::schema::builtin_opcode(Builtin::Easing, 0),
                    ..Default::default()
                },
            );
        });
        let param = Builtin::Easing.param_index("start").unwrap();
        assert!(!editor.preview_time_range(&project, id, param));
    }

    #[test]
    fn reveal_after_switching_tabs_places_the_block_start_in_the_code_area() {
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let (project, block) = reveal_test_project();
        let mut editor = BlocksEditor::new(project, None);
        frame(&ctx, &mut editor, &theme, screen);

        assert!(editor.set_section(BlockSection::Function(0)));
        frame(&ctx, &mut editor, &theme, screen);
        frame(&ctx, &mut editor, &theme, screen);
        let (_, zoom) = editor.editor.pan_zoom();
        editor.editor.set_pan_zoom(vec2(-300.0, 0.0), zoom);

        assert!(editor.set_section(BlockSection::Frame));
        frame(&ctx, &mut editor, &theme, screen);
        frame(&ctx, &mut editor, &theme, screen);

        editor.reveal(block);
        for _ in 0..4 {
            frame(&ctx, &mut editor, &theme, screen);
        }

        assert_eq!(editor.section(), BlockSection::Function(0));
        let (pan, zoom) = editor.editor.pan_zoom();
        let expected = 32.0 - 40.0 * zoom;
        assert!(
            (pan.x - expected).abs() < 2.0,
            "ブロックの左端がコード欄の内側にそろうはず: pan.x={}, expected={}",
            pan.x,
            expected
        );
    }

    #[test]
    fn flyout_variable_report_uses_the_frame_value() {
        let project = Project {
            format: FORMAT,
            name: "report".to_owned(),
            stage: Stage {
                width: 480,
                height: 360,
                fps: 60.0,
            },
            timeline: Timeline {
                bpm: 120.0,
                offset: 0.0,
                end: 10.0,
                music: None,
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: vec![
                Var {
                    name: "score".to_owned(),
                    kind: VarKind::Scalar,
                },
                Var {
                    name: "camera.x".to_owned(),
                    kind: VarKind::Scalar,
                },
            ],
            functions: Vec::new(),
            init: Vec::new(),
            frame: vec![ProjectBlock {
                id: BlockId(1),
                stmt: Stmt::Assign {
                    to: Place {
                        var: "score".to_owned(),
                        index: None,
                    },
                    how: Assign::Set,
                    value: Expr::Num { value: 5.0 },
                },
            }],
            costumes: Vec::new(),
            sounds: Vec::new(),
        };
        let mut editor = BlocksEditor::new(project, None);
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 640.0));
        frame(&ctx, &mut editor, &theme, screen);
        let clicked = editor
            .editor
            .flyout_workspace()
            .blocks
            .iter()
            .find(|(_, block)| {
                block.opcode == "data_variable"
                    && block
                        .fields
                        .get("VARIABLE")
                        .and_then(|field| field.id.as_deref())
                        == Some("v0")
            })
            .map(|(id, _)| id.clone())
            .expect("score reporter in the flyout");
        assert_eq!(
            editor.flyout_report(&clicked),
            Some((clicked, "5".to_owned()))
        );
    }
}
