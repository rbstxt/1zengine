//! `ez-vm` をステージの `FrameSource` へつなぐ。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

use ez_core::{BlockId, DrawCommand, Project};
use ez_render::Renderer;
use ez_vm::{Machine, Program};

use crate::stage::{FrameSource, StageRenderState};

const COMPILE_QUIET_SECONDS: f64 = 0.05;
const COMPILE_INTERVAL_SECONDS: f64 = 0.1;
const MAX_PLAN_FRAMES: usize = 100_000;

/// 実行する VM と、描画側の準備状況。UI と描画コールバックで共有する。
pub(crate) struct VmShared {
    pub(crate) machine: Option<Machine>,
    pub(crate) machine_version: u64,
    pub(crate) end_seconds: f64,
    pub(crate) fps: f64,
    pub(crate) preparing: bool,
    pub(crate) plan_error: Option<String>,
}

impl Default for VmShared {
    fn default() -> Self {
        Self {
            machine: None,
            machine_version: 0,
            end_seconds: 0.0,
            fps: 60.0,
            preparing: false,
            plan_error: None,
        }
    }
}

pub(crate) fn lock_vm(shared: &Mutex<VmShared>) -> MutexGuard<'_, VmShared> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn problem_text(block: Option<BlockId>, message: &str) -> String {
    if let Some(BlockId(id)) = block {
        format!("Block {id}: {message}")
    } else {
        message.to_owned()
    }
}

/// VM の実行と再コンパイルの調整。描画命令のキャッシュだけを持ち、Project は持たない。
pub struct VmFrameSource {
    shared: Arc<Mutex<VmShared>>,
    document_key: Option<(u64, u64)>,
    pending_compile: bool,
    pending_since: f64,
    last_change: f64,
    last_compile: Option<f64>,
    version: u64,
    wakeups: u8,
    cache: Vec<DrawCommand>,
    cache_key: Option<(u64, u64)>,
    compile_error: Option<String>,
    runtime_error: Option<String>,
    plan_error: Option<String>,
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
            pending_compile: false,
            pending_since: 0.0,
            last_change: 0.0,
            last_compile: None,
            version: 0,
            wakeups: 0,
            cache: Vec::new(),
            cache_key: None,
            compile_error: None,
            runtime_error: None,
            plan_error: None,
        }
    }

    fn compile_due(&self, now: f64) -> bool {
        if self.last_compile.is_none() {
            return true;
        }
        now - self.last_change >= COMPILE_QUIET_SECONDS
            || now - self.pending_since >= COMPILE_INTERVAL_SECONDS
    }

    fn compile(&mut self, project: &Project) {
        let result = Program::compile(project)
            .map_err(|errors| {
                errors
                    .first()
                    .map(|error| problem_text(error.block, &error.message))
                    .unwrap_or_else(|| "Could not compile the project".to_owned())
            })
            .and_then(|program| {
                Machine::new(Arc::new(program))
                    .map_err(|error| problem_text(error.block, &error.message))
            });
        match result {
            Ok(machine) => {
                let mut end_seconds = project.timeline.beat_to_seconds(project.timeline.end);
                if !end_seconds.is_finite() {
                    end_seconds = 0.0;
                }
                let mut shared = lock_vm(&self.shared);
                shared.machine = Some(machine);
                shared.machine_version = shared.machine_version.wrapping_add(1);
                shared.end_seconds = end_seconds.max(0.0);
                shared.fps = project.stage.fps;
                shared.plan_error = None;
                drop(shared);
                self.compile_error = None;
                self.runtime_error = None;
            }
            Err(error) => {
                self.compile_error = Some(error);
            }
        }
        self.version = self.version.wrapping_add(1);
        self.wakeups = 2;
    }
}

impl FrameSource for VmFrameSource {
    fn frame(&mut self, seconds: f64, out: &mut Vec<DrawCommand>) -> Result<(), String> {
        let mut shared = lock_vm(&self.shared);
        let seconds = if shared.fps.is_finite() && shared.fps > 0.0 {
            (seconds * shared.fps).floor() / shared.fps
        } else {
            seconds
        };
        let key = (shared.machine_version, seconds.to_bits());
        if self.cache_key == Some(key) {
            out.clone_from(&self.cache);
            return Ok(());
        }
        let Some(machine) = shared.machine.as_mut() else {
            out.clear();
            self.cache.clear();
            self.cache_key = None;
            return Ok(());
        };
        match machine.frame(seconds, out) {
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
            if !self.pending_compile {
                self.pending_since = now;
            }
            self.pending_compile = true;
            self.last_change = now;
        }
        if self.pending_compile && self.compile_due(now) {
            self.pending_compile = false;
            self.last_compile = Some(now);
            self.compile(project);
        }
        let wake = if self.wakeups == 0 {
            false
        } else {
            self.wakeups -= 1;
            true
        };
        let shared = lock_vm(&self.shared);
        self.plan_error = shared.plan_error.clone();
        wake || self.pending_compile || shared.preparing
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

/// 計画へ流すフレームをその場で計算する。命令列は 1 フレーム分だけ持つ。
struct PlanFrames<'a> {
    machine: &'a mut Machine,
    frames: usize,
    next: usize,
    fps: f64,
    commands: Vec<DrawCommand>,
    error: Rc<RefCell<Option<String>>>,
}

impl Iterator for PlanFrames<'_> {
    type Item = Vec<DrawCommand>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.frames || self.error.borrow().is_some() {
            return None;
        }
        let seconds = self.next as f64 / self.fps;
        self.next += 1;
        match self.machine.frame(seconds, &mut self.commands) {
            Ok(()) => Some(std::mem::take(&mut self.commands)),
            Err(error) => {
                *self.error.borrow_mut() = Some(problem_text(error.block, &error.message));
                None
            }
        }
    }
}

/// 再生区間全体を VM で走らせ、`renderer` の計画を作る。
pub(crate) fn plan_machine_frames(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    viewport: [u32; 2],
    machine: &mut Machine,
    end_seconds: f64,
    fps: f64,
) -> Result<(), String> {
    if !end_seconds.is_finite() || end_seconds < 0.0 {
        return Err("Could not determine the playback range".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err("Could not determine the frame rate".into());
    }
    let frames = if end_seconds == 0.0 {
        1
    } else {
        let frames = (end_seconds * fps).ceil() + 1.0;
        if frames > MAX_PLAN_FRAMES as f64 {
            return Err("The playback range is too long".into());
        }
        frames as usize
    };
    let error = Rc::new(RefCell::new(None));
    let plan_frames = PlanFrames {
        machine,
        frames,
        next: 0,
        fps,
        commands: Vec::new(),
        error: Rc::clone(&error),
    };
    renderer
        .plan(device, viewport, plan_frames)
        .map_err(str::to_owned)?;
    if let Some(error) = error.borrow_mut().take() {
        return Err(error);
    }
    Ok(())
}
