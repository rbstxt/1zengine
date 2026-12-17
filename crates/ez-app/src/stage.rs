//! ステージの描画。VM とレンダラーの間を小さな trait で区切る。

use std::{
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

use ez_core::{DrawCommand, Project};
use ez_render::{CostumeFormat, CostumeSource, PlanSession, Renderer};

use crate::{
    archive::Assets,
    stage_quality::{Quality, QualityControl, StageSurface},
};

/// ブラウザーの performance へ入れる計測。ネイティブでは何もしない。
pub(crate) mod perf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    pub(crate) struct Measure {
        label: &'static str,
        id: u64,
    }

    pub(crate) fn measure(label: &'static str) -> Measure {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        if let Some(performance) = web_sys::window().and_then(|window| window.performance()) {
            let _ = performance.mark(&format!("{label}-start-{id}"));
        }
        Measure { label, id }
    }

    impl Drop for Measure {
        fn drop(&mut self) {
            #[cfg(target_arch = "wasm32")]
            if let Some(performance) = web_sys::window().and_then(|window| window.performance()) {
                let start = format!("{}-start-{}", self.label, self.id);
                let end = format!("{}-end-{}", self.label, self.id);
                let _ = performance.mark(&end);
                let _ = performance.measure_with_start_mark_and_end_mark(self.label, &start, &end);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = (self.label, self.id);
        }
    }
}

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

    /// ステージの VM 状態共有。値ブロックの結果表示で使い回すためにある。
    fn vm_shared(&self) -> Option<std::sync::Arc<std::sync::Mutex<crate::stage_vm::VmShared>>> {
        None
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
    texture: [u32; 2],
}

/// 1回の表示に使う組。計画とテクスチャがずれたまま残らないようにする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameBundle {
    plan: Option<PlanKey>,
    texture: [u32; 2],
    commands: u64,
    seconds: u64,
}

impl FrameBundle {
    fn matches_input(&self, commands: u64, seconds: f64) -> bool {
        self.commands == commands && self.seconds == seconds.to_bits()
    }
}

fn frame_bundle(
    plan: Option<PlanKey>,
    texture: [u32; 2],
    commands: u64,
    seconds: f64,
) -> Option<FrameBundle> {
    if plan.is_some_and(|key| key.texture != texture) {
        return None;
    }
    Some(FrameBundle {
        plan,
        texture,
        commands,
        seconds: seconds.to_bits(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenderChoice {
    Planned(PlanKey),
    Fallback { texture: [u32; 2] },
}

fn same_frame_input(a: PlanKey, b: PlanKey) -> bool {
    a.machine == b.machine && a.costumes == b.costumes
}

/// 画質だけが違うときは、差し替えが終わるまで古い段の計画を使う。
fn choose_render(
    active_plan: Option<PlanKey>,
    desired_plan: Option<PlanKey>,
    fallback_texture: [u32; 2],
) -> RenderChoice {
    if let (Some(active), Some(desired)) = (active_plan, desired_plan)
        && same_frame_input(active, desired)
    {
        return RenderChoice::Planned(active);
    }
    RenderChoice::Fallback {
        texture: fallback_texture,
    }
}

struct RenderPlanner {
    renderer: Renderer,
    key: PlanKey,
    session: Option<PlanSession>,
    next_frame: usize,
    start_frame: usize,
    frames: usize,
    scanning: bool,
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
    quality: QualityControl,
    surface: Option<StageSurface>,
    commands_version: u64,
    frame_seconds: f64,
    presented: Option<FrameBundle>,
    raster_cache: ez_render::RasterCache,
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

/// 計画を作り始めたあとの入力番号と、今必要な番号が離れたか。
fn plan_key_outdated(planner: PlanKey, desired: Option<PlanKey>) -> bool {
    Some(planner) != desired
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
            quality: QualityControl::default(),
            surface: None,
            commands_version: 0,
            frame_seconds: 0.0,
            presented: None,
            raster_cache: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        }
    }

    pub fn set_commands(&mut self, commands: &[DrawCommand], seconds: f64) {
        self.commands = Arc::from(commands.to_vec());
        self.commands_version = self.commands_version.wrapping_add(1);
        self.frame_seconds = seconds;
    }

    pub fn set_costumes(&mut self, costumes: Vec<CostumeSource>) {
        self.costumes = Some(costumes);
    }

    pub(crate) fn set_vm(&mut self, vm: Arc<Mutex<crate::stage_vm::VmShared>>) {
        self.vm = Some(vm);
    }

    fn desired_plan_key(&self, texture: [u32; 2]) -> Option<PlanKey> {
        let vm = self.vm.as_ref()?;
        let shared = crate::stage_vm::lock_vm(vm);
        if !shared.program_current {
            return None;
        }
        shared.machine.as_ref()?;
        Some(PlanKey {
            machine: shared.machine_version,
            costumes: self.costumes_generation,
            texture,
        })
    }

    fn vm_plan_settled(&self) -> bool {
        self.vm
            .as_ref()
            .is_some_and(|vm| crate::stage_vm::lock_vm(vm).plan_settled)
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
        let outcome = (|| {
            let shared = crate::stage_vm::lock_vm(&vm);
            if shared.machine_version != key.machine || !shared.plan_settled {
                return None;
            }
            shared.machine.as_ref()?;
            let frames = match crate::stage_vm::plan_frame_count(shared.end_seconds, shared.fps) {
                Ok(frames) => frames,
                Err(error) => return Some(Err(error)),
            };
            let mut renderer = renderer_with_paint_fonts(device, queue, format);
            renderer.set_raster_cache(Arc::clone(&self.raster_cache));
            renderer.set_costumes(self.costume_sources.clone());
            let session = renderer.begin_plan(key.texture);
            let start_frame = if frames <= 1 {
                0
            } else {
                ((shared.last_frame_seconds.max(0.0) * shared.fps).floor() as usize).min(frames - 1)
            };
            Some(Ok(RenderPlanner {
                renderer,
                key,
                session: Some(session),
                next_frame: 0,
                start_frame,
                frames,
                scanning: true,
            }))
        })();
        match outcome {
            Some(Ok(planner)) => {
                self.planner = Some(planner);
                if let Some(vm) = &self.vm {
                    let mut shared = crate::stage_vm::lock_vm(vm);
                    shared.preparing = true;
                    shared.plan_error = None;
                }
            }
            Some(Err(error)) => {
                self.failed_plan = Some(key);
                self.set_vm_plan_error(Some(error));
            }
            None => {}
        }
    }

    fn advance_active_plan(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, deadline: f64) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        if !renderer.plan_needs_preparation() {
            return;
        }
        let _measure = perf::measure("1z:plan-prepare");
        if let Err(error) = renderer.prepare_pending(device, queue, || clock_seconds() < deadline) {
            let key = self.active_plan.take();
            self.failed_plan = key;
            self.set_vm_plan_error(Some(error.to_owned()));
        }
    }

    fn step_planner(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, deadline: f64) {
        enum Step {
            Working,
            Ready,
            Failed(String),
            Discard,
        }
        let Some(mut planner) = self.planner.take() else {
            return;
        };
        let step = if planner.scanning {
            let mut stale = false;
            let mut frame_error = None;
            {
                let _measure = perf::measure("1z:plan-scan");
                if let Some(vm) = &self.vm {
                    let mut shared = crate::stage_vm::lock_vm(vm);
                    if shared.machine_version != planner.key.machine || shared.machine.is_none() {
                        stale = true;
                    } else {
                        let mut commands = Vec::new();
                        while clock_seconds() < deadline {
                            if planner.next_frame >= planner.frames {
                                break;
                            }
                            let frame = (planner.start_frame + planner.next_frame) % planner.frames;
                            let seconds = frame as f64 / shared.fps;
                            if let Err(error) = shared.frame_at(seconds, &mut commands) {
                                frame_error = Some(crate::stage_vm::problem_text(
                                    error.block,
                                    &error.message,
                                ));
                                break;
                            }
                            planner.renderer.plan_frame(
                                planner.session.as_mut().expect("scan session"),
                                &commands,
                            );
                            planner.next_frame += 1;
                        }
                    }
                } else {
                    stale = true;
                }
            }
            if stale {
                Step::Discard
            } else if let Some(error) = frame_error {
                Step::Failed(error)
            } else if planner.next_frame >= planner.frames {
                let session = planner.session.take().expect("scan session");
                let _measure = perf::measure("1z:plan-finish");
                match planner.renderer.finish_plan(device, session) {
                    Ok(()) => {
                        planner.scanning = false;
                        Step::Working
                    }
                    Err(error) => Step::Failed(error.to_owned()),
                }
            } else {
                Step::Working
            }
        } else {
            let _measure = perf::measure("1z:plan-prepare");
            match planner
                .renderer
                .prepare_pending(device, queue, || clock_seconds() < deadline)
            {
                Ok(true) => Step::Ready,
                Ok(false) => Step::Working,
                Err(error) => Step::Failed(error.to_owned()),
            }
        };
        match step {
            Step::Working => {
                self.planner = Some(planner);
            }
            Step::Ready => {
                self.renderer = Some(planner.renderer);
                self.active_plan = Some(planner.key);
                self.set_vm_preparing(false);
            }
            Step::Failed(error) => {
                self.failed_plan = Some(planner.key);
                self.set_vm_plan_error(Some(error));
            }
            Step::Discard => {
                self.set_vm_preparing(false);
            }
        }
    }

    fn advance_planner(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, texture: [u32; 2]) {
        let desired = self.desired_plan_key(texture);
        if self
            .planner
            .as_ref()
            .is_some_and(|planner| plan_key_outdated(planner.key, desired))
        {
            self.planner = None;
        }
        let needs_plan =
            desired.is_some() && self.active_plan != desired && self.failed_plan != desired;
        if self.planner.is_none()
            && needs_plan
            && self.vm_plan_settled()
            && let Some(key) = desired
        {
            self.start_planner(device, queue, key);
        }

        let deadline = clock_seconds() + 0.0035;
        self.advance_active_plan(device, queue, deadline);
        self.step_planner(device, queue, deadline);
        let active_needs = self
            .renderer
            .as_ref()
            .is_some_and(Renderer::plan_needs_preparation);
        self.set_vm_preparing(needs_plan || active_needs || self.planner.is_some());
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn clock_seconds() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn clock_seconds() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |clock| clock.now() / 1000.0)
}

struct StageCallback {
    state: Arc<Mutex<StageRenderState>>,
    viewport: [u32; 2],
    stage: [u32; 2],
    quality: Quality,
    resizing: bool,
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
        enum PrepareOutcome {
            Skip,
            Frame {
                texture: [u32; 2],
                bundle: FrameBundle,
            },
            PlanError {
                key: Option<PlanKey>,
                error: String,
            },
        }

        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = &mut *guard;
        if state.renderer.is_none()
            && let Some(format) = state.target_format
        {
            let mut renderer = renderer_with_paint_fonts(device, queue, format);
            renderer.set_raster_cache(Arc::clone(&state.raster_cache));
            state.renderer = Some(renderer);
        }
        if state.surface.is_none()
            && let Some(format) = state.target_format
        {
            state.surface = Some(StageSurface::new(device, format));
        }
        if let Some(costumes) = state.costumes.take() {
            state.costume_sources = costumes.clone();
            let mut geometry_kept = true;
            if let Some(renderer) = state.renderer.as_mut() {
                geometry_kept &= renderer.set_costumes(costumes.clone());
            }
            if let Some(planner) = state.planner.as_mut() {
                geometry_kept &= planner.renderer.set_costumes(costumes);
            }
            if !geometry_kept {
                state.planner = None;
                state.active_plan = None;
                state.costumes_generation = state.costumes_generation.wrapping_add(1);
                state.set_vm_preparing(false);
            }
        }

        let desired_texture = state.quality.desired_size(
            self.quality,
            self.stage,
            self.viewport,
            self.resizing,
            clock_seconds(),
        );
        state.advance_planner(device, queue, desired_texture);
        let desired = state.desired_plan_key(desired_texture);
        let choice = choose_render(state.active_plan, desired, desired_texture);
        let commands = Arc::clone(&state.commands);
        let commands_version = state.commands_version;
        let frame_seconds = state.frame_seconds;
        let active_plan = state.active_plan;
        let mut clear_active_plan = false;
        let prepared = if let Some(renderer) = state.renderer.as_mut() {
            match choice {
                RenderChoice::Planned(key) => {
                    let bundle =
                        frame_bundle(Some(key), key.texture, commands_version, frame_seconds)
                            .expect("計画とテクスチャは同じ大きさ");
                    match renderer.prepare_frame(device, queue, &commands) {
                        Ok(()) => PrepareOutcome::Frame {
                            texture: key.texture,
                            bundle,
                        },
                        Err(error) => PrepareOutcome::PlanError {
                            key: Some(key),
                            error: error.to_owned(),
                        },
                    }
                }
                RenderChoice::Fallback { texture } => {
                    let bundle = frame_bundle(None, texture, commands_version, frame_seconds)
                        .expect("計画がないときは大きさだけあればよい");
                    let _measure = perf::measure("1z:prepare");
                    renderer.prepare(device, queue, egui_encoder, texture, &commands);
                    clear_active_plan = true;
                    PrepareOutcome::Frame { texture, bundle }
                }
            }
        } else {
            PrepareOutcome::Skip
        };
        if clear_active_plan {
            state.active_plan = None;
        }
        match prepared {
            PrepareOutcome::Skip => {}
            PrepareOutcome::Frame { texture, bundle } => {
                if bundle.matches_input(commands_version, frame_seconds)
                    && let (Some(surface), Some(renderer)) =
                        (state.surface.as_mut(), state.renderer.as_ref())
                {
                    let in_place = surface.draw(device, egui_encoder, texture, renderer);
                    surface.commit(in_place);
                    state.presented = Some(bundle);
                }
            }
            PrepareOutcome::PlanError { key, error } => {
                state.failed_plan = key.or(active_plan);
                state.active_plan = None;
                state.set_vm_plan_error(Some(error));
            }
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
        if let Some(surface) = &state.surface
            && state
                .presented
                .is_some_and(|bundle| surface.shown_size() == Some(bundle.texture))
        {
            surface.paint(render_pass);
        }
    }
}

/// `rect` の中にステージを描くコールバックを作る。
pub fn stage_paint_callback(
    rect: egui::Rect,
    state: Arc<Mutex<StageRenderState>>,
    viewport: [u32; 2],
    stage: [u32; 2],
    quality: Quality,
    resizing: bool,
) -> egui::PaintCallback {
    eframe::egui_wgpu::Callback::new_paint_callback(
        rect,
        StageCallback {
            state,
            viewport,
            stage,
            quality,
            resizing,
        },
    )
}

fn empty_costume_bytes() -> Arc<[u8]> {
    static EMPTY: std::sync::OnceLock<Arc<[u8]>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(|| Arc::from(Vec::<u8>::new())).clone()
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
                .unwrap_or_else(empty_costume_bytes);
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

fn costume_signature(project: &Project, assets: &Assets, index: usize) -> u64 {
    let costume = &project.costumes[index];
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    costume.file.hash(&mut hasher);
    costume.center[0].to_bits().hash(&mut hasher);
    costume.center[1].to_bits().hash(&mut hasher);
    costume.size[0].to_bits().hash(&mut hasher);
    costume.size[1].to_bits().hash(&mut hasher);
    if let Some(bytes) = assets.get(&costume.file) {
        Arc::as_ptr(bytes).hash(&mut hasher);
        bytes.len().hash(&mut hasher);
    }
    hasher.finish()
}

/// 描画に効くコスチュームの状態。名前は VM だけが使うので入れない。
pub fn costume_signatures(project: &Project, assets: &Assets) -> Vec<u64> {
    (0..project.costumes.len())
        .map(|index| costume_signature(project, assets, index))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_progress_plan_is_discarded_when_input_changes() {
        let key = PlanKey {
            machine: 1,
            costumes: 2,
            texture: [480, 360],
        };
        assert!(!plan_key_outdated(key, Some(key)));

        let changed_machine = PlanKey { machine: 2, ..key };
        assert!(plan_key_outdated(key, Some(changed_machine)));
        assert!(plan_key_outdated(key, None));
    }

    #[test]
    fn drag_does_not_change_the_plan_key() {
        let mut quality = QualityControl::default();
        let before_texture =
            quality.desired_size(Quality::Auto, [480, 360], [480, 360], false, 1.0);
        let before = PlanKey {
            machine: 1,
            costumes: 2,
            texture: before_texture,
        };
        let during_texture =
            quality.desired_size(Quality::Auto, [480, 360], [960, 720], true, 1.05);
        let during = PlanKey {
            texture: during_texture,
            ..before
        };
        assert_eq!(during, before);

        let released_texture =
            quality.desired_size(Quality::Auto, [480, 360], [960, 720], false, 1.08);
        let released = PlanKey {
            texture: released_texture,
            ..before
        };
        assert_ne!(released, before);
    }

    #[test]
    fn quality_only_change_reuses_the_old_plan_until_replacement() {
        let old = PlanKey {
            machine: 1,
            costumes: 2,
            texture: [480, 360],
        };
        let desired = PlanKey {
            texture: [960, 720],
            ..old
        };
        assert_eq!(
            choose_render(Some(old), Some(desired), [480, 360]),
            RenderChoice::Planned(old)
        );
    }

    #[test]
    fn changed_input_does_not_mix_another_plan() {
        let old = PlanKey {
            machine: 1,
            costumes: 2,
            texture: [480, 360],
        };
        let desired = PlanKey { machine: 2, ..old };
        assert_eq!(
            choose_render(Some(old), Some(desired), [480, 360]),
            RenderChoice::Fallback {
                texture: [480, 360]
            }
        );
    }

    #[test]
    fn replacement_bundle_requires_matching_texture_and_time() {
        let key = PlanKey {
            machine: 1,
            costumes: 2,
            texture: [480, 360],
        };
        let before = frame_bundle(Some(key), [480, 360], 7, 1.25).expect("同じ大きさ");
        assert!(before.matches_input(7, 1.25));
        assert!(!before.matches_input(8, 1.25));
        assert!(!before.matches_input(7, 1.5));
        assert!(frame_bundle(Some(key), [960, 720], 7, 1.25).is_none());

        let replacement_key = PlanKey {
            texture: [960, 720],
            ..key
        };
        let after = frame_bundle(Some(replacement_key), [960, 720], 7, 1.25)
            .expect("入れ替え後も同じ大きさ");
        assert!(after.matches_input(7, 1.25));
        assert_ne!(before, after);
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, Waker};

        let mut cx = Context::from_waker(Waker::noop());
        let mut future = std::pin::pin!(future);
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                return value;
            }
            std::thread::yield_now();
        }
    }

    fn gpu() -> (wgpu::Device, wgpu::Queue) {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        let backends = wgpu::Backends::from_env().unwrap_or_else(wgpu::Backends::all);
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let mut errors = Vec::new();
        for adapter in block_on(instance.enumerate_adapters(backends)) {
            let info = adapter.get_info();
            match block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("ez-app/stage-test"),
                ..Default::default()
            })) {
                Ok(device) => return device,
                Err(err) => errors.push(format!("{}: {err}", info.name)),
            }
        }
        panic!("wgpu のアダプタがありません ({})", errors.join("; "));
    }

    #[test]
    fn fallback_prepare_clears_active_plan() {
        static GPU_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let (device, queue) = gpu();
        let state = Arc::new(Mutex::new(StageRenderState::new(Some(
            wgpu::TextureFormat::Rgba8Unorm,
        ))));
        let key = PlanKey {
            machine: 1,
            costumes: 2,
            texture: [480, 360],
        };
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_plan = Some(key);
        let callback = StageCallback {
            state: Arc::clone(&state),
            viewport: [480, 360],
            stage: [480, 360],
            quality: Quality::Auto,
            resizing: false,
        };
        let screen = eframe::egui_wgpu::ScreenDescriptor {
            size_in_pixels: [480, 360],
            pixels_per_point: 1.0,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut resources = eframe::egui_wgpu::CallbackResources::default();
        <StageCallback as eframe::egui_wgpu::CallbackTrait>::prepare(
            &callback,
            &device,
            &queue,
            &screen,
            &mut encoder,
            &mut resources,
        );

        assert_eq!(
            state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .active_plan,
            None
        );
    }

    #[test]
    fn missing_costume_bytes_are_shared() {
        let mut project = crate::document::empty_project();
        project.costumes.push(ez_core::Costume {
            name: "missing".to_owned(),
            file: "missing.png".to_owned(),
            center: [8.0, 8.0],
            size: [16.0, 16.0],
            group: None,
        });
        let assets = Assets::default();
        let first = costume_sources(&project, &assets);
        let second = costume_sources(&project, &assets);
        assert!(Arc::ptr_eq(&first[0].bytes, &second[0].bytes));
    }
}
