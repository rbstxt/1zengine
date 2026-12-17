//! `ez-vm` をステージの `FrameSource` へつなぐ。

use std::sync::{Arc, Mutex, MutexGuard};

use ez_core::{BlockId, DrawCommand, Project};
#[cfg(target_arch = "wasm32")]
use ez_vm::WasmFrame;
use ez_vm::{Machine, Program, RuntimeError};

use crate::stage::{FrameSource, StageRenderState, clock_seconds, perf};

const PLAN_QUIET_SECONDS: f64 = 0.4;
const INIT_QUIET_SECONDS: f64 = 0.15;
const INIT_CHUNK_SECONDS: f64 = 0.006;
const INIT_CHUNK_OPS: u32 = 500;
const MAX_PLAN_FRAMES: usize = 100_000;

/// 実行する VM と、描画側の準備状況。UI と描画コールバックで共有する。
pub(crate) struct VmShared {
    pub(crate) machine: Option<Machine>,
    pub(crate) program: Option<Arc<Program>>,
    pub(crate) machine_version: u64,
    pub(crate) program_current: bool,
    pub(crate) end_seconds: f64,
    pub(crate) fps: f64,
    pub(crate) preparing: bool,
    pub(crate) plan_error: Option<String>,
    pub(crate) plan_settled: bool,
    pub(crate) last_frame_seconds: f64,
    #[cfg(target_arch = "wasm32")]
    pub(crate) wasm: Option<WasmFrame>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) wasm_version: u64,
    #[cfg(target_arch = "wasm32")]
    pub(crate) wasm_compiling: Option<u64>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) wasm_failed: Option<u64>,
}

impl Default for VmShared {
    fn default() -> Self {
        Self {
            machine: None,
            program: None,
            machine_version: 0,
            program_current: false,
            end_seconds: 0.0,
            fps: 60.0,
            preparing: false,
            plan_error: None,
            plan_settled: false,
            last_frame_seconds: 0.0,
            #[cfg(target_arch = "wasm32")]
            wasm: None,
            #[cfg(target_arch = "wasm32")]
            wasm_version: 0,
            #[cfg(target_arch = "wasm32")]
            wasm_compiling: None,
            #[cfg(target_arch = "wasm32")]
            wasm_failed: None,
        }
    }
}

impl VmShared {
    /// 生成した wasm があれば使い、なければ解釈実行する。
    pub(crate) fn frame_at(
        &mut self,
        seconds: f64,
        out: &mut Vec<DrawCommand>,
    ) -> Result<(), RuntimeError> {
        let Some(machine) = self.machine.as_mut() else {
            out.clear();
            return Ok(());
        };
        #[cfg(target_arch = "wasm32")]
        let result = if self.wasm_version == self.machine_version
            && let Some(wasm) = self.wasm.as_mut()
        {
            wasm.frame(machine, seconds, out)
        } else {
            machine.frame(seconds, out)
        };
        #[cfg(not(target_arch = "wasm32"))]
        let result = machine.frame(seconds, out);
        machine.restore_after_frame();
        result
    }
}

pub(crate) fn lock_vm(shared: &Mutex<VmShared>) -> MutexGuard<'_, VmShared> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn problem_text(block: Option<BlockId>, message: &str) -> String {
    if let Some(BlockId(id)) = block {
        format!("Block {id}: {message}")
    } else {
        message.to_owned()
    }
}

/// コスチュームの画像と回転中心は VM の結果へ入らないので、変換前に揃える。
/// これで画像だけの変更では `init` の再利用判定が変わらない。
fn program_input(project: &Project) -> Project {
    let mut input = project.clone();
    for costume in &mut input.costumes {
        costume.file.clear();
        costume.center = [0.0; 2];
        // グループは一覧の表示だけの情報で、絵には関係しない。
        costume.group = None;
    }
    input
}

/// VM の実行と再コンパイルの調整。描画命令のキャッシュだけを持ち、Project は持たない。
pub struct VmFrameSource {
    shared: Arc<Mutex<VmShared>>,
    document_key: Option<(u64, u64)>,
    last_change: f64,
    version: u64,
    wakeups: u8,
    cache: Vec<DrawCommand>,
    cache_key: Option<(u64, u64)>,
    compile_error: Option<String>,
    runtime_error: Option<String>,
    plan_error: Option<String>,
    program_input: Option<Project>,
    pending_program: Option<(Arc<Program>, Project)>,
    building_init: Option<InitBuild>,
}

struct InitBuild {
    machine: Machine,
    program: Arc<Program>,
    input: Project,
}

enum CompileOutcome {
    Applied,
    Building,
    Deferred,
    Failed,
}

impl VmFrameSource {
    pub fn new(render_state: &Arc<Mutex<StageRenderState>>) -> Self {
        let shared = Arc::new(Mutex::new(VmShared::default()));
        let mut state = render_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.set_vm(Arc::clone(&shared));
        drop(state);
        Self {
            shared,
            document_key: None,
            last_change: 0.0,
            version: 0,
            wakeups: 0,
            cache: Vec::new(),
            cache_key: None,
            compile_error: None,
            runtime_error: None,
            plan_error: None,
            program_input: None,
            pending_program: None,
            building_init: None,
        }
    }

    fn install_completed_machine(
        &mut self,
        input: Project,
        program: Arc<Program>,
        machine: Machine,
    ) {
        let mut end_seconds = input.timeline.beat_to_seconds(input.timeline.end);
        if !end_seconds.is_finite() {
            end_seconds = 0.0;
        }
        let mut shared = lock_vm(&self.shared);
        shared.machine = Some(machine);
        shared.program = Some(program);
        shared.machine_version = shared.machine_version.wrapping_add(1);
        shared.program_current = true;
        shared.end_seconds = end_seconds.max(0.0);
        shared.fps = input.stage.fps;
        shared.plan_error = None;
        #[cfg(target_arch = "wasm32")]
        {
            shared.wasm = None;
            shared.wasm_version = 0;
            shared.wasm_compiling = None;
            shared.wasm_failed = None;
        }
        drop(shared);
        self.compile_error = None;
        self.runtime_error = None;
        self.program_input = Some(input);
        self.version = self.version.wrapping_add(1);
        self.wakeups = 2;
    }

    fn fail_init(&mut self, error: RuntimeError) {
        self.compile_error = Some(problem_text(error.block, &error.message));
        let mut shared = lock_vm(&self.shared);
        shared.machine = None;
        shared.program_current = false;
        drop(shared);
        self.version = self.version.wrapping_add(1);
        self.wakeups = 2;
    }

    fn install_machine(&mut self, input: Project, program: Arc<Program>) -> bool {
        let previous = {
            let mut shared = lock_vm(&self.shared);
            shared.machine.take()
        };
        let init_measure = perf::measure("1z:vm-init");
        let machine = match previous {
            Some(previous) => Machine::with_program(previous, Arc::clone(&program)),
            None => Machine::new(Arc::clone(&program)),
        };
        drop(init_measure);
        match machine {
            Ok(machine) => {
                self.install_completed_machine(input, program, machine);
                true
            }
            Err(error) => {
                self.fail_init(error);
                false
            }
        }
    }

    fn start_init_build(&mut self, input: Project, program: Arc<Program>) {
        self.building_init = Some(InitBuild {
            machine: Machine::start_init(Arc::clone(&program)),
            program,
            input,
        });
        self.compile_error = None;
        self.wakeups = 2;
    }

    fn advance_init_build(&mut self) {
        if self.building_init.is_none() {
            return;
        }
        let deadline = clock_seconds() + INIT_CHUNK_SECONDS;
        let _measure = perf::measure("1z:vm-init");
        for _ in 0..512 {
            let Some(build) = self.building_init.as_mut() else {
                break;
            };
            match build.machine.run_init_chunk(INIT_CHUNK_OPS) {
                Ok(true) => {
                    let build = self.building_init.take().expect("init build");
                    self.install_completed_machine(build.input, build.program, build.machine);
                    break;
                }
                Ok(false) => {
                    if clock_seconds() >= deadline {
                        break;
                    }
                }
                Err(error) => {
                    self.building_init = None;
                    self.fail_init(error);
                    break;
                }
            }
        }
    }

    fn compile(&mut self, input: &Project) -> CompileOutcome {
        let compile_measure = perf::measure("1z:vm-compile");
        let program = Program::compile(input).map_err(|errors| {
            errors
                .first()
                .map(|error| problem_text(error.block, &error.message))
                .unwrap_or_else(|| "Could not compile the project".to_owned())
        });
        drop(compile_measure);
        let program = match program {
            Ok(program) => Arc::new(program),
            Err(error) => {
                self.pending_program = None;
                self.building_init = None;
                self.compile_error = Some(error);
                self.version = self.version.wrapping_add(1);
                self.wakeups = 2;
                return CompileOutcome::Failed;
            }
        };

        let (has_machine, same_init) = {
            let shared = lock_vm(&self.shared);
            (
                shared.machine.is_some(),
                shared
                    .program
                    .as_ref()
                    .is_some_and(|current| current.same_init(&program)),
            )
        };
        if has_machine && !same_init {
            self.building_init = None;
            self.pending_program = Some((program, input.clone()));
            self.compile_error = None;
            self.wakeups = 2;
            return CompileOutcome::Deferred;
        }
        self.pending_program = None;
        self.building_init = None;
        if has_machine {
            if self.install_machine(input.clone(), program) {
                CompileOutcome::Applied
            } else {
                CompileOutcome::Failed
            }
        } else {
            self.start_init_build(input.clone(), program);
            CompileOutcome::Building
        }
    }

    fn apply_pending_init(&mut self, now: f64) {
        if now - self.last_change < INIT_QUIET_SECONDS {
            return;
        }
        let Some((program, input)) = self.pending_program.take() else {
            return;
        };
        self.start_init_build(input, program);
    }

    #[cfg(target_arch = "wasm32")]
    fn schedule_wasm_compile(&mut self, now: f64) {
        if now - self.last_change < PLAN_QUIET_SECONDS || self.compile_error.is_some() {
            return;
        }
        let Some(project) = self.program_input.clone() else {
            return;
        };
        let Some((version, program)) = ({
            let mut shared = lock_vm(&self.shared);
            let version = shared.machine_version;
            let ready = shared.wasm_version == version;
            let compiling = shared.wasm_compiling == Some(version);
            let failed = shared.wasm_failed == Some(version);
            if !shared.program_current || ready || compiling || failed {
                None
            } else {
                let program = shared.program.clone();
                if program.is_some() {
                    shared.wasm_compiling = Some(version);
                }
                program.map(|program| (version, program))
            }
        }) else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        wasm_bindgen_futures::spawn_local(async move {
            let measure = perf::measure("1z:wasm-compile");
            let compiled = WasmFrame::compile(&project, program).await;
            drop(measure);
            let mut shared = lock_vm(&shared);
            if shared.wasm_compiling != Some(version) {
                return;
            }
            shared.wasm_compiling = None;
            if shared.machine_version != version {
                return;
            }
            match compiled {
                Some(wasm) => {
                    shared.wasm = Some(wasm);
                    shared.wasm_version = version;
                }
                None => {
                    shared.wasm_failed = Some(version);
                }
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn schedule_wasm_compile(&mut self, _now: f64) {}
}

impl FrameSource for VmFrameSource {
    fn vm_shared(&self) -> Option<Arc<Mutex<VmShared>>> {
        Some(self.shared.clone())
    }

    fn frame(&mut self, seconds: f64, out: &mut Vec<DrawCommand>) -> Result<(), String> {
        let mut shared = lock_vm(&self.shared);
        let seconds = if shared.fps.is_finite() && shared.fps > 0.0 {
            (seconds * shared.fps).floor() / shared.fps
        } else {
            seconds
        };
        shared.last_frame_seconds = seconds;
        let key = (shared.machine_version, seconds.to_bits());
        if self.cache_key == Some(key) {
            out.clone_from(&self.cache);
            return Ok(());
        }
        if shared.machine.is_none() {
            out.clone_from(&self.cache);
            return Ok(());
        }
        let _measure = perf::measure("1z:frame");
        match shared.frame_at(seconds, out) {
            Ok(()) => {
                self.cache.clone_from(out);
                self.cache_key = Some(key);
                self.runtime_error = None;
            }
            Err(error) => {
                out.clone_from(&self.cache);
                self.runtime_error = Some(problem_text(error.block, &error.message));
            }
        }
        Ok(())
    }

    fn update_document(
        &mut self,
        project: &Project,
        generation: u64,
        revision: u64,
        now: f64,
    ) -> bool {
        let key = (generation, revision);
        if self.document_key != Some(key) {
            self.document_key = Some(key);
            self.last_change = now;
            let input = program_input(project);
            let reuse_current = self.program_input.as_ref() == Some(&input)
                && lock_vm(&self.shared).machine.is_some();
            if reuse_current {
                self.pending_program = None;
                self.building_init = None;
                self.compile_error = None;
                let mut shared = lock_vm(&self.shared);
                shared.program_current = true;
            } else {
                {
                    let mut shared = lock_vm(&self.shared);
                    shared.program_current = false;
                }
                if matches!(self.compile(&input), CompileOutcome::Applied) {
                    self.program_input = Some(input);
                }
            }
        }
        self.apply_pending_init(now);
        self.advance_init_build();
        self.schedule_wasm_compile(now);
        let wake = if self.wakeups == 0 {
            false
        } else {
            self.wakeups -= 1;
            true
        };
        let building_init = self.building_init.is_some();
        let mut shared = lock_vm(&self.shared);
        shared.plan_settled = now - self.last_change >= PLAN_QUIET_SECONDS;
        self.plan_error = shared.plan_error.clone();
        wake || building_init || !shared.plan_settled || shared.preparing
    }

    fn error(&self) -> Option<&str> {
        self.compile_error
            .as_deref()
            .or(self.runtime_error.as_deref())
            .or(self.plan_error.as_deref())
    }

    fn version(&self) -> u64 {
        self.version
    }
}

/// 計画対象のフレーム数。両端を含める。
pub(crate) fn plan_frame_count(end_seconds: f64, fps: f64) -> Result<usize, String> {
    if !end_seconds.is_finite() || end_seconds < 0.0 {
        return Err("Could not determine the playback range".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err("Could not determine the frame rate".into());
    }
    if end_seconds == 0.0 {
        return Ok(1);
    }
    let frames = (end_seconds * fps).ceil() + 1.0;
    if frames > MAX_PLAN_FRAMES as f64 {
        return Err("The playback range is too long".into());
    }
    Ok(frames as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::empty_project;
    use ez_core::{Assign, Block, BlockId, Costume, Expr, Stmt, Var, VarKind};

    fn costume(name: &str, file: &str) -> Costume {
        Costume {
            name: name.to_owned(),
            file: file.to_owned(),
            center: [4.0, 5.0],
            size: [10.0, 20.0],
            group: None,
        }
    }

    fn source() -> (VmFrameSource, Arc<Mutex<StageRenderState>>) {
        let render_state = Arc::new(Mutex::new(StageRenderState::new(None)));
        let source = VmFrameSource::new(&render_state);
        (source, render_state)
    }

    fn machine_version(source: &VmFrameSource) -> u64 {
        lock_vm(&source.shared).machine_version
    }

    #[test]
    fn continuous_changes_leave_the_latest_program() {
        let (mut source, _) = source();
        let mut project = empty_project();
        assert!(source.update_document(&project, 0, 0, 0.0));
        project.timeline.bpm = 60.0;
        source.update_document(&project, 0, 1, 0.01);
        project.timeline.bpm = 30.0;
        source.update_document(&project, 0, 2, 0.02);

        let shared = lock_vm(&source.shared);
        assert!(shared.program_current);
        assert!((shared.end_seconds - 128.0).abs() < 1e-9);
    }

    #[test]
    fn program_change_advances_the_plan_epoch() {
        let (mut source, _) = source();
        let mut project = empty_project();
        source.update_document(&project, 0, 0, 0.0);
        let first = machine_version(&source);
        project.timeline.bpm = 90.0;
        source.update_document(&project, 0, 1, 0.01);
        let second = machine_version(&source);
        assert_ne!(first, second, "計画は古い番号のまま使えない");
    }

    fn set_number(id: u32, name: &str, value: f64) -> Block {
        Block {
            id: BlockId(id),
            stmt: Stmt::Assign {
                to: ez_core::Place {
                    var: name.to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: Expr::Num { value },
            },
        }
    }

    fn block_repeat(id: u32, times: f64) -> Block {
        Block {
            id: BlockId(id),
            stmt: Stmt::Repeat {
                times: Expr::Num { value: times },
                body: vec![Block {
                    id: BlockId(id + 1),
                    stmt: Stmt::Assign {
                        to: ez_core::Place {
                            var: "x".to_owned(),
                            index: None,
                        },
                        how: Assign::Add,
                        value: Expr::Num { value: 1.0 },
                    },
                }],
            },
        }
    }

    #[test]
    fn init_change_waits_for_quiet_input() {
        let (mut source, _) = source();
        let mut project = empty_project();
        project.vars.push(Var {
            name: "x".to_owned(),
            kind: VarKind::Scalar,
        });
        project.init.push(set_number(1, "x", 1.0));
        source.update_document(&project, 0, 0, 0.0);
        let first = machine_version(&source);

        project.init[0] = set_number(1, "x", 2.0);
        source.update_document(&project, 0, 1, 0.1);
        assert_eq!(machine_version(&source), first);

        source.update_document(&project, 0, 1, 0.2);
        assert_eq!(machine_version(&source), first);
        source.update_document(&project, 0, 1, 0.26);
        assert_ne!(machine_version(&source), first);

        let shared = lock_vm(&source.shared);
        let machine = shared.machine.as_ref().expect("machine");
        assert!(matches!(
            machine.value("x", None),
            Some(ez_vm::Value::Num(value)) if value == 2.0
        ));
    }

    #[test]
    fn long_init_keeps_the_previous_machine_while_building() {
        let (mut source, _) = source();
        let mut project = empty_project();
        project.vars.push(Var {
            name: "x".to_owned(),
            kind: VarKind::Scalar,
        });
        project.init.push(set_number(1, "x", 1.0));
        source.update_document(&project, 0, 0, 0.0);
        assert!(matches!(
            lock_vm(&source.shared)
                .machine
                .as_ref()
                .and_then(|machine| machine.value("x", None)),
            Some(ez_vm::Value::Num(value)) if value == 1.0
        ));

        project.init[0] = set_number(1, "x", 2.0);
        project.init.push(block_repeat(2, 50_000_000.0));
        source.update_document(&project, 0, 1, 0.1);
        source.update_document(&project, 0, 1, 0.26);

        assert!(source.building_init.is_some());
        assert!(matches!(
            lock_vm(&source.shared)
                .machine
                .as_ref()
                .and_then(|machine| machine.value("x", None)),
            Some(ez_vm::Value::Num(value)) if value == 1.0
        ));
    }

    #[test]
    fn same_input_compiles_again_when_machine_is_missing() {
        let (mut source, _) = source();
        let mut project = empty_project();
        project.vars.push(Var {
            name: "x".to_owned(),
            kind: VarKind::Scalar,
        });
        project.init.push(set_number(1, "x", 1.0));
        source.update_document(&project, 0, 0, 0.0);
        assert!(lock_vm(&source.shared).machine.is_some());

        lock_vm(&source.shared).machine = None;
        source.update_document(&project, 0, 1, 0.01);

        assert!(
            lock_vm(&source.shared).machine.is_some(),
            "initに失敗したあと同じ入力へ戻ってもVMが残りません"
        );
    }

    #[test]
    fn costume_image_change_does_not_rebuild_the_vm() {
        let (mut source, _) = source();
        let mut project = empty_project();
        project.costumes.push(costume("one", "one.svg"));
        source.update_document(&project, 0, 0, 0.0);
        let version = machine_version(&source);

        project.costumes[0].file = "edited.svg".to_owned();
        project.costumes[0].center = [5.0, 6.0];
        source.update_document(&project, 0, 1, 0.01);

        assert_eq!(machine_version(&source), version);
        assert!(lock_vm(&source.shared).program_current);
    }
}
