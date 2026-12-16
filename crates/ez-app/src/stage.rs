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

/// egui のコールバックとエディター本体で共有する描画状態。
pub struct StageRenderState {
    target_format: Option<wgpu::TextureFormat>,
    renderer: Option<Renderer>,
    commands: Arc<[DrawCommand]>,
    costumes: Option<Vec<CostumeSource>>,
}

impl StageRenderState {
    pub fn new(target_format: Option<wgpu::TextureFormat>) -> Self {
        Self {
            target_format,
            renderer: None,
            commands: Arc::from(Vec::<DrawCommand>::new()),
            costumes: None,
        }
    }

    pub fn set_commands(&mut self, commands: &[DrawCommand]) {
        self.commands = Arc::from(commands.to_vec());
    }

    pub fn set_costumes(&mut self, costumes: Vec<CostumeSource>) {
        self.costumes = Some(costumes);
    }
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
            state.renderer = Some(Renderer::new(device, queue, format));
        }
        if let Some(costumes) = state.costumes.take()
            && let Some(renderer) = state.renderer.as_mut()
        {
            renderer.set_costumes(costumes);
        }
        let commands = Arc::clone(&state.commands);
        if let Some(renderer) = state.renderer.as_mut() {
            renderer.prepare(device, queue, egui_encoder, self.viewport, &commands);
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
