//! ステージの描画。VM とレンダラーの間を小さな trait で区切る。

use std::{
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

use ez_core::{DrawCommand, Project};
use ez_render::{CostumeFormat, CostumeSource, Renderer};

use crate::archive::Assets;

/// 時刻から描画命令を作る境界。`ez-vm` へつなぐときは、この trait を実装した側だけ差し替える。
pub trait FrameSource {
    fn frame(&mut self, seconds: f64, out: &mut Vec<DrawCommand>) -> Result<(), String>;

    /// 毎回の描画前に文書を知らせる。返り値が true なら、待つ処理がある。
    fn update_document(
        &mut self,
        _project: &Project,
        _generation: u64,
        _revision: u64,
        _now: f64,
    ) -> bool {
        false
    }

    /// 実行や変換で出した最新の問題。
    fn error(&self) -> Option<&str> {
        None
    }

    /// 中身が変わるたびに増える番号。描画キャッシュを無効にする。
    fn version(&self) -> u64 {
        0
    }
}

/// VM が入るまでの空の実装。
#[derive(Default)]
pub struct EmptyFrameSource;

impl FrameSource for EmptyFrameSource {
    fn frame(&mut self, _seconds: f64, out: &mut Vec<DrawCommand>) -> Result<(), String> {
        out.clear();
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlanKey {
    machine: u64,
    costumes: u64,
    viewport: [u32; 2],
}

struct RenderPlanner {
    renderer: Renderer,
    key: PlanKey,
}

/// egui のコールバックとエディター本体で共有する描画状態。
pub struct StageRenderState {
    target_format: Option<wgpu::TextureFormat>,
    renderer: Option<Renderer>,
    active_plan: Option<PlanKey>,
    planner: Option<RenderPlanner>,
    failed_plan: Option<PlanKey>,
    commands: Arc<[DrawCommand]>,
    costumes: Option<Vec<CostumeSource>>,
    costume_sources: Vec<CostumeSource>,
    costumes_generation: u64,
    vm: Option<Arc<Mutex<crate::stage_vm::VmShared>>>,
    viewport_seen: Option<[u32; 2]>,
    viewport_changed_at: f64,
}

fn renderer_with_paint_fonts(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
) -> Renderer {
    let mut renderer = Renderer::new(device, queue, format);
    renderer.set_svg_options(rw_paint::paint_svg_options());
    renderer
}

impl StageRenderState {
    pub fn new(target_format: Option<wgpu::TextureFormat>) -> Self {
        Self {
            target_format,
            renderer: None,
            active_plan: None,
            planner: None,
            failed_plan: None,
            commands: Arc::from(Vec::<DrawCommand>::new()),
            costumes: None,
            costume_sources: Vec::new(),
            costumes_generation: 0,
            vm: None,
            viewport_seen: None,
            viewport_changed_at: 0.0,
        }
    }

    pub fn set_commands(&mut self, commands: &[DrawCommand]) {
        self.commands = Arc::from(commands.to_vec());
    }

    pub fn set_costumes(&mut self, costumes: Vec<CostumeSource>) {
        self.costumes = Some(costumes);
        self.costumes_generation = self.costumes_generation.wrapping_add(1);
    }

    pub(crate) fn set_vm(&mut self, vm: Arc<Mutex<crate::stage_vm::VmShared>>) {
        self.vm = Some(vm);
    }

    fn desired_plan_key(&self, viewport: [u32; 2]) -> Option<PlanKey> {
        let vm = self.vm.as_ref()?;
        let shared = crate::stage_vm::lock_vm(vm);
        shared.machine.as_ref()?;
        Some(PlanKey {
            machine: shared.machine_version,
            costumes: self.costumes_generation,
            viewport,
        })
    }

    fn set_vm_preparing(&self, preparing: bool) {
        if let Some(vm) = &self.vm {
            crate::stage_vm::lock_vm(vm).preparing = preparing;
        }
    }

    fn set_vm_plan_error(&self, error: Option<String>) {
        if let Some(vm) = &self.vm {
            let mut shared = crate::stage_vm::lock_vm(vm);
            shared.preparing = false;
            shared.plan_error = error;
        }
    }

    fn start_planner(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, key: PlanKey) {
        let (Some(vm), Some(format)) = (self.vm.clone(), self.target_format) else {
            return;
        };
        let outcome = {
            let mut shared = crate::stage_vm::lock_vm(&vm);
            let end_seconds = shared.end_seconds;
            let fps = shared.fps;
            if shared.machine_version != key.machine {
                None
            } else if let Some(machine) = shared.machine.as_mut() {
                let mut renderer = renderer_with_paint_fonts(device, queue, format);
                renderer.set_costumes(self.costume_sources.clone());
                let result = crate::stage_vm::plan_machine_frames(
                    &mut renderer,
                    device,
                    key.viewport,
                    machine,
                    end_seconds,
                    fps,
                );
                Some((result, renderer))
            } else {
                None
            }
        };
        match outcome {
            Some((Ok(()), renderer)) => {
                self.planner = Some(RenderPlanner { renderer, key });
                if let Some(vm) = &self.vm {
                    let mut shared = crate::stage_vm::lock_vm(vm);
                    shared.preparing = true;
                    shared.plan_error = None;
                }
            }
            Some((Err(error), _)) => {
                self.failed_plan = Some(key);
                self.set_vm_plan_error(Some(error));
            }
            None => {}
        }
    }

    fn advance_planner(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, viewport: [u32; 2]) {
        let now = clock_seconds();
        let viewport_stable = if self.viewport_seen == Some(viewport) {
            now - self.viewport_changed_at >= 0.1
        } else {
            let first = self.viewport_seen.is_none();
            self.viewport_seen = Some(viewport);
            self.viewport_changed_at = now;
            first
        };
        let desired = self.desired_plan_key(viewport);
        if self
            .planner
            .as_ref()
            .is_some_and(|planner| Some(planner.key) != desired)
        {
            self.planner = None;
            self.set_vm_preparing(false);
        }
        let needs_plan =
            desired.is_some() && self.active_plan != desired && self.failed_plan != desired;
        self.set_vm_preparing(needs_plan);
        if self.planner.is_none()
            && viewport_stable
            && needs_plan
            && let Some(key) = desired
        {
            self.start_planner(device, queue, key);
        }

        enum Step {
            Working,
            Ready,
            Failed(String),
        }
        let step = match self.planner.as_mut() {
            Some(planner) => {
                let deadline = clock_seconds() + 0.004;
                match planner
                    .renderer
                    .prepare_pending(device, queue, || clock_seconds() < deadline)
                {
                    Ok(true) => Step::Ready,
                    Ok(false) => Step::Working,
                    Err(error) => Step::Failed(error.to_owned()),
                }
            }
            None => Step::Working,
        };
        match step {
            Step::Ready => {
                if let Some(planner) = self.planner.take() {
                    self.renderer = Some(planner.renderer);
                    self.active_plan = Some(planner.key);
                }
                self.set_vm_preparing(false);
            }
            Step::Failed(error) => {
                if let Some(planner) = self.planner.take() {
                    self.failed_plan = Some(planner.key);
                }
                self.set_vm_plan_error(Some(error));
            }
            Step::Working => {}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn clock_seconds() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

#[cfg(target_arch = "wasm32")]
fn clock_seconds() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |clock| clock.now() / 1000.0)
}

struct StageCallback {
    state: Arc<Mutex<StageRenderState>>,
    viewport: [u32; 2],
}

impl eframe::egui_wgpu::CallbackTrait for StageCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &eframe::egui_wgpu::ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        _callback_resources: &mut eframe::egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.renderer.is_none()
            && let Some(format) = state.target_format
        {
            state.renderer = Some(renderer_with_paint_fonts(device, queue, format));
        }
        if let Some(costumes) = state.costumes.take() {
            state.costume_sources = costumes.clone();
            if let Some(renderer) = state.renderer.as_mut() {
                renderer.set_costumes(costumes);
            }
            state.planner = None;
            state.active_plan = None;
            state.set_vm_preparing(false);
        }

        state.advance_planner(device, queue, self.viewport);
        let desired = state.desired_plan_key(self.viewport);
        let commands = Arc::clone(&state.commands);
        let active_plan = state.active_plan;
        let mut plan_error = None;
        if let Some(renderer) = state.renderer.as_mut() {
            if desired.is_some() && active_plan == desired {
                if let Err(error) = renderer.prepare_frame(device, queue, &commands) {
                    plan_error = Some(error.to_owned());
                    renderer.prepare(device, queue, egui_encoder, self.viewport, &commands);
                }
            } else {
                renderer.prepare(device, queue, egui_encoder, self.viewport, &commands);
            }
        }
        if let Some(error) = plan_error {
            state.failed_plan = active_plan;
            state.active_plan = None;
            state.set_vm_plan_error(Some(error));
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        _callback_resources: &eframe::egui_wgpu::CallbackResources,
    ) {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(renderer) = &state.renderer {
            renderer.paint(render_pass);
        }
    }
}

/// `rect` の中にステージを描くコールバックを作る。
pub fn stage_paint_callback(
    rect: egui::Rect,
    state: Arc<Mutex<StageRenderState>>,
    viewport: [u32; 2],
) -> egui::PaintCallback {
    eframe::egui_wgpu::Callback::new_paint_callback(rect, StageCallback { state, viewport })
}

/// `.1z` の素材を、コスチュームの添字が変わらない順でレンダラーへ渡せる形にする。
pub fn costume_sources(project: &Project, assets: &Assets) -> Vec<CostumeSource> {
    project
        .costumes
        .iter()
        .map(|costume| {
            let bytes = assets
                .get(&costume.file)
                .cloned()
                .unwrap_or_else(|| Arc::from(Vec::<u8>::new()));
            CostumeSource {
                format: costume_format(&costume.file, &bytes),
                bytes,
                center: [costume.center[0] as f32, costume.center[1] as f32],
                size: [costume.size[0] as f32, costume.size[1] as f32],
            }
        })
        .collect()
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
    if file.eq_ignore_ascii_case("svg") || file.to_ascii_lowercase().ends_with(".svg") {
        CostumeFormat::Svg
    } else if file.to_ascii_lowercase().ends_with(".jpg")
        || file.to_ascii_lowercase().ends_with(".jpeg")
    {
        CostumeFormat::Jpeg
    } else {
        CostumeFormat::Png
    }
}

/// 素材は不変なので、内容ではなく参照先と長さを見る。
pub fn costumes_key(project: &Project, assets: &Assets) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for costume in &project.costumes {
        costume.name.hash(&mut hasher);
        costume.file.hash(&mut hasher);
        costume.center[0].to_bits().hash(&mut hasher);
        costume.center[1].to_bits().hash(&mut hasher);
        costume.size[0].to_bits().hash(&mut hasher);
        costume.size[1].to_bits().hash(&mut hasher);
        if let Some(bytes) = assets.get(&costume.file) {
            Arc::as_ptr(bytes).hash(&mut hasher);
            bytes.len().hash(&mut hasher);
        }
    }
    hasher.finish()
}
