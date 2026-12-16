//! VM とレンダラーの速さを測る Web ページの中身。
//!
//! `tools/bench/turbowarp.html` と同じく、仮想の時計で 1 フレームずつ進める。1 周目は素材の
//! 読み込みのため捨て、2 周目の計算時間と、GPU が描き終えるまでの時間を返す。

#![cfg(target_arch = "wasm32")]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use ez_file::EzFile;
use ez_render::Renderer;
use ez_vm::{Machine, Program};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

type Error = Box<dyn std::error::Error>;

fn now() -> f64 {
    web_sys::window().and_then(|window| window.performance()).map_or(0.0, |clock| clock.now())
}

/// `bytes` は `.1z`。結果は JSON。
#[wasm_bindgen]
pub async fn run(
    bytes: Vec<u8>,
    canvas: web_sys::HtmlCanvasElement,
    seconds: f64,
) -> Result<String, JsValue> {
    measure(&bytes, canvas, seconds).await.map_err(|error| JsValue::from_str(&error.to_string()))
}

async fn measure(
    bytes: &[u8],
    canvas: web_sys::HtmlCanvasElement,
    seconds: f64,
) -> Result<String, Error> {
    let started = now();
    let file = EzFile::read(bytes)?;
    let project = &file.project;
    let program = Program::compile(project)
        .map_err(|errors| errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("\n"))?;
    let mut machine = Machine::new(Arc::new(program)).map_err(|error| format!("{error:?}"))?;
    let compiled = now();

    let size = [canvas.width(), canvas.height()];
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas))?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        })
        .await?;
    let config = surface
        .get_default_config(&adapter, size[0], size[1])
        .ok_or("この画面には描けません")?;
    surface.configure(&device, &config);

    let mut renderer = Renderer::new(&device, &queue, config.format);
    renderer.set_costumes(ez_bench_costumes(&file)?);

    let fps = project.stage.fps;
    let frames = (seconds * fps) as u32;
    let mut commands = Vec::new();
    let mut vm_ms = Vec::with_capacity(frames as usize);
    let mut cpu_ms = Vec::with_capacity(frames as usize);
    let mut gpu_ms = Vec::with_capacity(frames as usize);
    let mut most = 0;
    let mut total = 0.0;
    for pass in 0..2 {
        vm_ms.clear();
        cpu_ms.clear();
        gpu_ms.clear();
        let pass_started = now();
        for frame in 0..frames {
            let start = now();
            machine
                .frame(f64::from(frame) / fps, &mut commands)
                .map_err(|error| format!("{error:?}"))?;
            let computed = now();
            most = most.max(commands.len());
            let target = match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(target)
                | wgpu::CurrentSurfaceTexture::Suboptimal(target) => target,
                _ => return Err("画面を取得できません".into()),
            };
            let view = target.texture.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer.prepare(&device, &queue, &mut encoder, size, &commands);
            {
                let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                renderer.paint(&mut render_pass);
            }
            queue.submit([encoder.finish()]);
            queue.present(target);
            let submitted = now();
            finish(&queue).await?;
            vm_ms.push(computed - start);
            cpu_ms.push(submitted - start);
            gpu_ms.push(now() - start);
        }
        if pass == 1 {
            total = now() - pass_started;
        }
    }

    Ok(serde_json::json!({
        "frames": frames,
        "resolution": size,
        "loadMs": compiled - started,
        "mostCommands": most,
        "stats": format!("{:?}", renderer.stats()),
        "vm": summary(&mut vm_ms),
        "cpu": summary(&mut cpu_ms),
        "withGpu": summary(&mut gpu_ms),
        "total": total,
    })
    .to_string())
}

fn ez_bench_costumes(file: &EzFile) -> Result<Vec<ez_render::CostumeSource>, Error> {
    file.project
        .costumes
        .iter()
        .map(|costume| {
            let bytes = file.assets.get(&costume.file).ok_or("素材がありません")?;
            let extension = costume.file.rsplit('.').next().unwrap_or_default();
            Ok(ez_render::CostumeSource {
                bytes: bytes.clone(),
                format: match extension {
                    "svg" => ez_render::CostumeFormat::Svg,
                    "png" => ez_render::CostumeFormat::Png,
                    _ => ez_render::CostumeFormat::Jpeg,
                },
                center: costume.center.map(|v| v as f32),
                size: costume.size.map(|v| v as f32),
            })
        })
        .collect()
}

/// 送った仕事を GPU が終えるまで待つ。
async fn finish(queue: &wgpu::Queue) -> Result<(), Error> {
    let done = Rc::new(Cell::new(false));
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let done = SendCell(done.clone());
        let resolve = SendCell(resolve);
        queue.on_submitted_work_done(move || {
            let (done, resolve) = (done, resolve);
            done.0.set(true);
            let _ = resolve.0.call0(&JsValue::NULL);
        });
    });
    JsFuture::from(promise).await.map_err(|error| format!("{error:?}"))?;
    if done.get() { Ok(()) } else { Err("GPU の完了を待てません".into()) }
}

/// wasm32 はスレッドを使わないので、`on_submitted_work_done` の `Send` を満たすためだけに包む。
struct SendCell<T>(T);
// SAFETY: このcrateは共有メモリーのない wasm32 だけで動き、値が別のスレッドへ渡ることはない。
unsafe impl<T> Send for SendCell<T> {}

fn summary(values: &mut [f64]) -> serde_json::Value {
    values.sort_by(f64::total_cmp);
    let at = |p: f64| values.get((values.len() as f64 * p) as usize).copied().unwrap_or(0.0);
    let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
    serde_json::json!({ "mean": mean, "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": at(0.9999) })
}
