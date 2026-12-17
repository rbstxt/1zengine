//! VM とレンダラーの速さを測る Web ページの中身。
//!
//! `replay` は記録済みの描画命令を流す。1 周目はウォームアップとして捨て、2 周目以降の
//! CPU 時間と GPU が描き終えるまでの時間を返す。

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use ez_core::{DrawCommand, Project, VarKind};
use ez_file::EzFile;
use ez_render::Renderer;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[cfg(feature = "vm")]
use ez_vm::{Machine, Program, WasmFrame};

type Error = Box<dyn std::error::Error>;

thread_local! {
    static FILL: Cell<ez_render::FillMode> = Cell::new(ez_render::FillMode::Full);
    static GPU_ERRORS: RefCell<Vec<String>> = RefCell::new(Vec::new());
}

#[wasm_bindgen]
pub fn variant(name: &str) {
    FILL.set(match name {
        "original" => ez_render::FillMode::Original,
        _ => ez_render::FillMode::Full,
    });
}

struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    size: [u32; 2],
}

struct TimestampSet {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    buffer: wgpu::Buffer,
    frames: u32,
    period: f32,
}

enum Timestamps {
    Ready(TimestampSet),
    Unavailable(&'static str),
}

fn now() -> f64 {
    if let Some(clock) = web_sys::window().and_then(|window| window.performance()) {
        return clock.now();
    }
    // Node には window がないので、globalThis.performance を使う。
    let global = js_sys::global();
    let Ok(performance) = js_sys::Reflect::get(&global, &JsValue::from_str("performance")) else {
        return 0.0;
    };
    if performance.is_undefined() {
        return 0.0;
    }
    let Ok(function) = js_sys::Reflect::get(&performance, &JsValue::from_str("now"))
        .and_then(|function| function.dyn_into::<js_sys::Function>())
    else {
        return 0.0;
    };
    function
        .call0(&performance)
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0)
}

fn clear_gpu_errors() {
    GPU_ERRORS.with(|errors| errors.borrow_mut().clear());
}

fn gpu_errors() -> Vec<String> {
    GPU_ERRORS.with(|errors| errors.borrow().clone())
}

fn install_error_hook(device: &wgpu::Device) {
    device.on_uncaptured_error(Arc::new(|error: wgpu::Error| {
        let text = format!("WebGPU: {error}");
        web_sys::console::error_1(&JsValue::from_str(&text));
        GPU_ERRORS.with(|errors| errors.borrow_mut().push(text));
    }));
}

async fn setup_gpu(canvas: web_sys::HtmlCanvasElement) -> Result<Gpu, Error> {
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
    let timestamp = wgpu::Features::TIMESTAMP_QUERY;
    let required_features = if adapter.features().contains(timestamp) {
        timestamp
    } else {
        wgpu::Features::empty()
    };
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_features,
            required_limits: adapter.limits(),
            ..Default::default()
        })
        .await?;
    install_error_hook(&device);
    let config = surface
        .get_default_config(&adapter, size[0], size[1])
        .ok_or("この画面には描けません")?;
    surface.configure(&device, &config);
    Ok(Gpu {
        surface,
        device,
        queue,
        format: config.format,
        size,
    })
}

fn current_target(
    surface: &wgpu::Surface<'_>,
) -> Result<(wgpu::SurfaceTexture, wgpu::TextureView), Error> {
    let target = match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(target)
        | wgpu::CurrentSurfaceTexture::Suboptimal(target) => target,
        _ => return Err("画面を取得できません".into()),
    };
    let view = target.texture.create_view(&Default::default());
    Ok((target, view))
}

fn encode_frame(
    gpu: &Gpu,
    renderer: &Renderer,
    view: &wgpu::TextureView,
    timestamp: Option<(&wgpu::QuerySet, u32)>,
) -> wgpu::CommandBuffer {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ez-bench/frame"),
        });

    let timestamp_writes = timestamp.map(|(query_set, frame)| wgpu::RenderPassTimestampWrites {
        query_set,
        beginning_of_pass_write_index: Some(frame * 2),
        end_of_pass_write_index: Some(frame * 2 + 1),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ez-bench/pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.paint(&mut pass);
    }
    encoder.finish()
}

/// `target` へ描いて submit する。戻り値は submit までの CPU 時間。
fn submit_frame(
    gpu: &Gpu,
    renderer: &mut Renderer,
    target: wgpu::SurfaceTexture,
    view: &wgpu::TextureView,
    commands: &[DrawCommand],
    timestamp: Option<(&wgpu::QuerySet, u32)>,
) -> Result<f64, Error> {
    let started = now();
    renderer.prepare_frame(&gpu.device, &gpu.queue, commands)?;
    let buffer = encode_frame(gpu, renderer, view, timestamp);
    gpu.queue.submit([buffer]);
    let cpu = now() - started;
    gpu.queue.present(target);
    Ok(cpu)
}

/// 戻り値は、計測を始めた時刻と、submit までの CPU 時間。
fn draw_frame(
    gpu: &Gpu,
    renderer: &mut Renderer,
    commands: &[DrawCommand],
    timestamp: Option<(&wgpu::QuerySet, u32)>,
) -> Result<(f64, f64), Error> {
    let (target, view) = current_target(&gpu.surface)?;
    let started = now();
    let cpu = submit_frame(gpu, renderer, target, &view, commands, timestamp)?;
    Ok((started, cpu))
}

fn make_timestamps(gpu: &Gpu, frames: usize) -> Timestamps {
    if !gpu
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        return Timestamps::Unavailable("ブラウザーが timestamp-query に対応していません");
    }
    let queries = frames.saturating_mul(2);
    if frames == 0 || queries > wgpu::QUERY_SET_MAX_QUERIES as usize {
        return Timestamps::Unavailable("フレーム数が timestamp-query の上限を超えています");
    }
    Timestamps::Ready(TimestampSet {
        query_set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("ez-bench/timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: queries as u32,
        }),
        resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-bench/timestamp-resolve"),
            size: (frames * 16) as u64,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }),
        buffer: gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-bench/timestamp-buffer"),
            size: (frames * 16) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }),
        frames: frames as u32,
        period: gpu.queue.get_timestamp_period(),
    })
}

async fn read_timestamps(set: &TimestampSet, gpu: &Gpu) -> Result<Vec<f64>, Error> {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ez-bench/resolve-timestamps"),
        });
    encoder.resolve_query_set(&set.query_set, 0..set.frames * 2, &set.resolve, 0);
    encoder.copy_buffer_to_buffer(&set.resolve, 0, &set.buffer, 0, set.buffer.size());
    gpu.queue.submit([encoder.finish()]);
    let bytes = read_buffer(&set.buffer).await?;
    let mut values = Vec::with_capacity(set.frames as usize);
    for frame in 0..set.frames as usize {
        let at = frame * 16;
        let start = u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8バイト"));
        let end = u64::from_le_bytes(bytes[at + 8..at + 16].try_into().expect("8バイト"));
        values.push(end.wrapping_sub(start) as f64 * f64::from(set.period) / 1_000_000.0);
    }
    Ok(values)
}

async fn finish_preparing(gpu: &Gpu, renderer: &mut Renderer) -> Result<(f64, u64), Error> {
    let start = now();
    loop {
        let deadline = now() + 8.;
        let ready = renderer.prepare_pending(&gpu.device, &gpu.queue, || now() < deadline)?;
        gpu.queue.submit([]);
        finish(&gpu.queue).await?;
        if ready {
            break;
        }
    }
    Ok((now() - start, renderer.images_created()))
}

async fn prepare_frames(
    gpu: &Gpu,
    renderer: &mut Renderer,
    frames: &[&[DrawCommand]],
) -> Result<(f64, f64, u64), Error> {
    let start = now();
    renderer.set_fill_mode(FILL.get());
    renderer.plan(&gpu.device, gpu.size, frames)?;
    let planned = now();
    let (prepare_ms, created) = finish_preparing(gpu, renderer).await?;
    Ok((planned - start, prepare_ms, created))
}

async fn measure_batched(
    gpu: &Gpu,
    renderer: &mut Renderer,
    frames: &[&[DrawCommand]],
) -> Result<f64, Error> {
    let started = now();
    for commands in frames {
        draw_frame(gpu, renderer, commands, None)?;
    }
    finish(&gpu.queue).await?;
    Ok((now() - started) / frames.len() as f64)
}

/// `bytes` は `.1z`、`frames` は記録した描画命令。結果は JSON。
#[wasm_bindgen]
pub async fn replay(
    bytes: Vec<u8>,
    frames: Vec<u8>,
    canvas: web_sys::HtmlCanvasElement,
    rounds: u32,
) -> Result<String, JsValue> {
    measure_replay(&bytes, &frames, canvas, rounds)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

async fn measure_replay(
    bytes: &[u8],
    recording: &[u8],
    canvas: web_sys::HtmlCanvasElement,
    rounds: u32,
) -> Result<String, Error> {
    if rounds < 2 {
        return Err("rounds は 2 以上にしてください".into());
    }
    clear_gpu_errors();
    let started = now();
    let file = EzFile::read(bytes)?;
    let frames = read_frames(recording)?;
    if frames.is_empty() {
        return Err("記録ファイルにフレームがありません".into());
    }
    let costumes = ez_bench_costumes(&file)?;
    let gpu = setup_gpu(canvas).await?;
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, gpu.format);
    renderer.set_costumes(costumes);
    let loaded = now();
    let (plan_ms, prepare_ms, created) = prepare_frames(&gpu, &mut renderer, &frames).await?;

    let timestamps = make_timestamps(&gpu, frames.len());
    let measured = frames.len() * (rounds as usize - 1);
    let mut cpu_ms = Vec::with_capacity(measured);
    let mut gpu_ms = Vec::with_capacity(measured);
    let mut pass_gpu_ms = Vec::with_capacity(measured);
    let mut most = 0;
    let mut calls = 0u64;
    let mut fill = [0.; 5];
    for round in 0..rounds {
        let measuring = round != 0;
        for (index, commands) in frames.iter().enumerate() {
            let timestamp = match &timestamps {
                Timestamps::Ready(set) if measuring => Some((&set.query_set, index as u32)),
                _ => None,
            };
            let (frame_started, cpu) = draw_frame(&gpu, &mut renderer, commands, timestamp)?;
            if !measuring {
                calls += u64::from(renderer.stats().draw_calls);
                for (sum, area) in fill.iter_mut().zip(renderer.frame_fill()) {
                    *sum += area;
                }
            }
            most = most.max(commands.len());
            if measuring {
                cpu_ms.push(cpu);
                finish(&gpu.queue).await?;
                gpu_ms.push(now() - frame_started);
            }
        }
        if measuring {
            if let Timestamps::Ready(set) = &timestamps {
                pass_gpu_ms.extend(read_timestamps(set, &gpu).await?);
            }
        } else {
            finish(&gpu.queue).await?;
        }
    }

    let batched = measure_batched(&gpu, &mut renderer, &frames).await?;
    let pass_gpu_available = matches!(&timestamps, Timestamps::Ready(_));
    let pass_gpu_note = match &timestamps {
        Timestamps::Ready(_) => None,
        Timestamps::Unavailable(reason) => Some(*reason),
    };
    Ok(serde_json::json!({
        "mode": "replay",
        "fillGeneralImageFishSolidBright":fill.map(|n|n/frames.len() as f64),
        "meanDrawCalls": calls as f64 / frames.len() as f64,
        "frames": frames.len(),
        "rounds": rounds,
        "measuredRounds": rounds - 1,
        "resolution": gpu.size,
        "planMs":plan_ms,
        "prepareMs":prepare_ms,
        "preparedImages":created,
        "atlasBytes":renderer.stats().atlas_capacity*4,
        "atlasUsedBytes":renderer.stats().atlas_texels*4,
        "newImages":renderer.images_created()-created,
        "loadMs": loaded - started,
        "mostCommands": most,
        "stats": format!("{:?}", renderer.stats()),
        "cpu": summary(&mut cpu_ms),
        "withGpu": summary(&mut gpu_ms),
        "passGpu": if pass_gpu_available { summary(&mut pass_gpu_ms) } else { serde_json::Value::Null },
        "passGpuAvailable": pass_gpu_available,
        "passGpuNote": pass_gpu_note,
        "batched": { "frames": frames.len(), "mean": batched },
        "gpuErrors": gpu_errors(),
    })
    .to_string())
}

/// `index` のフレームだけを描く。見た目の確認用。
#[wasm_bindgen]
pub async fn shot(
    bytes: Vec<u8>,
    frames: Vec<u8>,
    canvas: web_sys::HtmlCanvasElement,
    index: u32,
) -> Result<String, JsValue> {
    measure_shot(&bytes, &frames, canvas, index)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

async fn measure_shot(
    bytes: &[u8],
    recording: &[u8],
    canvas: web_sys::HtmlCanvasElement,
    index: u32,
) -> Result<String, Error> {
    clear_gpu_errors();
    let file = EzFile::read(bytes)?;
    let frames = read_frames(recording)?;
    let commands = frames
        .get(index as usize)
        .ok_or("その番号のフレームはありません")?;
    let costumes = ez_bench_costumes(&file)?;
    let gpu = setup_gpu(canvas).await?;
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, gpu.format);
    renderer.set_costumes(costumes);
    let (plan_ms, prepare_ms, created) =
        prepare_frames(&gpu, &mut renderer, std::slice::from_ref(commands)).await?;
    draw_frame(&gpu, &mut renderer, commands, None)?;
    finish(&gpu.queue).await?;
    Ok(serde_json::json!({
        "shot": index,
        "commands": commands.len(),
        "resolution": gpu.size,
        "planMs":plan_ms,
        "prepareMs":prepare_ms,
        "preparedImages":created,
        "atlasBytes":renderer.stats().atlas_capacity*4,
        "atlasUsedBytes":renderer.stats().atlas_texels*4,
        "newImages":renderer.images_created()-created,
        "gpuErrors": gpu_errors(),
    })
    .to_string())
}

/// 記録形式: u32 のフレーム数、フレームごとの u32 の命令数、全命令。
fn read_frames(bytes: &[u8]) -> Result<Vec<&[DrawCommand]>, Error> {
    let frame_count = read_u32(bytes, 0)? as usize;
    if frame_count > bytes.len().saturating_sub(4) / 4 {
        return Err("記録ファイルが短すぎます".into());
    }
    let mut counts = Vec::with_capacity(frame_count);
    let mut total = 0_u64;
    for frame in 0..frame_count {
        let count = read_u32(bytes, 4 + frame * 4)?;
        total += u64::from(count);
        counts.push(count as usize);
    }
    let data_start = 4 + frame_count * 4;
    let expected = data_start as u64 + total * 64;
    if expected != bytes.len() as u64 {
        return Err("記録ファイルの長さが合いません".into());
    }
    let commands: &[DrawCommand] =
        bytemuck::try_cast_slice(&bytes[data_start..]).map_err(|_| "命令の位置が合いません")?;
    let mut frames = Vec::with_capacity(frame_count);
    let mut at = 0;
    for count in counts {
        let end = at + count;
        frames.push(&commands[at..end]);
        at = end;
    }
    Ok(frames)
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let end = offset.checked_add(4).ok_or("記録ファイルが短すぎます")?;
    let bytes = bytes.get(offset..end).ok_or("記録ファイルが短すぎます")?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("4バイト")))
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
    JsFuture::from(promise)
        .await
        .map_err(|error| format!("{error:?}"))?;
    if done.get() {
        Ok(())
    } else {
        Err("GPU の完了を待てません".into())
    }
}

async fn read_buffer(buffer: &wgpu::Buffer) -> Result<Vec<u8>, Error> {
    let slice = buffer.slice(..);
    let done = Rc::new(Cell::new(false));
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let done = SendCell(done.clone());
        let resolve = SendCell(resolve);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let (done, resolve) = (done, resolve);
            done.0.set(result.is_ok());
            let _ = resolve.0.call0(&JsValue::NULL);
        });
    });
    JsFuture::from(promise)
        .await
        .map_err(|error| format!("{error:?}"))?;
    if !done.get() {
        return Err("GPU の結果を読めません".into());
    }
    let bytes = {
        let data = slice
            .get_mapped_range()
            .map_err(|error| format!("mapped range: {error}"))?;
        data.to_vec()
    };
    buffer.unmap();
    Ok(bytes)
}

/// wasm32 はスレッドを使わないので、`on_submitted_work_done` の `Send` を満たすためだけに包む。
struct SendCell<T>(T);
// SAFETY: このcrateは共有メモリーのない wasm32 だけで動き、値が別のスレッドへ渡ることはない。
unsafe impl<T> Send for SendCell<T> {}

fn summary(values: &mut [f64]) -> serde_json::Value {
    values.sort_by(f64::total_cmp);
    let at = |p: f64| {
        values
            .get((values.len() as f64 * p) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
    let max = values.last().copied().unwrap_or(0.0);
    serde_json::json!({ "mean": mean, "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": max })
}

#[cfg(feature = "vm")]
struct Runner {
    machine: Machine,
    wasm: Option<WasmFrame>,
    compile_ms: f64,
    init_ms: f64,
    wasm_ms: f64,
}

#[cfg(feature = "vm")]
impl Runner {
    async fn new(project: &Project, generate: bool, force: bool) -> Result<Self, Error> {
        let started = now();
        let program = Arc::new(Program::compile(project).map_err(|errors| {
            errors
                .iter()
                .map(|error| error.message.clone())
                .collect::<Vec<_>>()
                .join("\n")
        })?);
        let compiled = now();
        let machine = Machine::new(program.clone())?;
        let initialized = now();
        let wasm = if generate {
            if force {
                WasmFrame::compile_forced(project, program).await
            } else {
                WasmFrame::compile(project, program).await
            }
        } else {
            None
        };
        Ok(Self {
            machine,
            wasm,
            compile_ms: compiled - started,
            init_ms: initialized - compiled,
            wasm_ms: if generate { now() - initialized } else { 0. },
        })
    }

    fn frame(
        &mut self,
        seconds: f64,
        out: &mut Vec<DrawCommand>,
    ) -> Result<(), ez_vm::RuntimeError> {
        match &mut self.wasm {
            Some(wasm) => wasm.frame(&mut self.machine, seconds, out),
            None => self.machine.frame(seconds, out),
        }
    }

    fn mode(&self) -> &'static str {
        if self.wasm.as_ref().is_some_and(WasmFrame::active) {
            "wasm"
        } else {
            "interp"
        }
    }
}

#[cfg(feature = "vm")]
fn parse_project(bytes: &[u8], json: bool) -> Result<Project, Error> {
    if json {
        Ok(serde_json::from_slice(bytes)?)
    } else {
        Ok(EzFile::read(bytes)?.project)
    }
}

#[cfg(feature = "vm")]
#[wasm_bindgen(js_name = compareVm)]
pub async fn compare_vm(bytes: Vec<u8>, json: bool) -> Result<usize, JsValue> {
    let project = parse_project(&bytes, json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    compare_frames(&project, true, 0, 0)
        .await
        .map_err(|e| JsValue::from_str(&e.to_string()))
}

#[cfg(feature = "vm")]
#[wasm_bindgen(js_name = compareVmFallback)]
pub async fn compare_vm_fallback(
    bytes: Vec<u8>,
    json: bool,
    step_limit: u32,
    fail_after: u32,
) -> Result<usize, JsValue> {
    let project = parse_project(&bytes, json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    compare_frames(&project, false, step_limit, fail_after)
        .await
        .map_err(|e| JsValue::from_str(&e.to_string()))
}

#[cfg(feature = "vm")]
#[wasm_bindgen(js_name = wasmCompiles)]
pub async fn wasm_compiles(bytes: Vec<u8>, json: bool) -> Result<bool, JsValue> {
    let project = parse_project(&bytes, json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let program = Program::compile(&project).map_err(|errors| {
        JsValue::from_str(
            &errors
                .iter()
                .map(|error| error.message.clone())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    })?;
    Ok(WasmFrame::compile(&project, Arc::new(program))
        .await
        .is_some())
}

#[cfg(feature = "vm")]
thread_local! {
    static VM_BENCH: RefCell<Option<Runner>> = RefCell::new(None);
}

/// Node から VM だけを測るための準備。時間は呼び出し側が `vmBenchRun` の前後で測る。
#[cfg(feature = "vm")]
#[wasm_bindgen(js_name = vmBenchSetup)]
pub async fn vm_bench_setup(bytes: Vec<u8>, json: bool, generate: bool) -> Result<String, JsValue> {
    let project = parse_project(&bytes, json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let runner = Runner::new(&project, generate, false)
        .await
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    let result = serde_json::json!({
        "mode": runner.mode(),
        "compileMs": runner.compile_ms,
        "initMs": runner.init_ms,
        "wasmMs": runner.wasm_ms,
        "wasmBytes": runner.wasm.as_ref().map_or(0, WasmFrame::byte_len),
    })
    .to_string();
    VM_BENCH.with(|bench| {
        *bench.borrow_mut() = Some(runner);
    });
    Ok(result)
}

/// 準備した作品を `frames` 回だけ進める。戻り値は描画命令の合計。
#[cfg(feature = "vm")]
#[wasm_bindgen(js_name = vmBenchRun)]
pub fn vm_bench_run(start: f64, fps: f64, frames: u32) -> Result<usize, JsValue> {
    if !start.is_finite() || start < 0.0 || !fps.is_finite() || fps <= 0.0 {
        return Err(JsValue::from_str("start と fps が正しくありません"));
    }
    VM_BENCH.with(|bench| {
        let mut bench = bench.borrow_mut();
        let Some(runner) = bench.as_mut() else {
            return Err(JsValue::from_str("先に vmBenchSetup を呼んでください"));
        };
        let mut commands = Vec::new();
        let mut total = 0_usize;
        for frame in 0..frames {
            runner
                .frame(start + f64::from(frame) / fps, &mut commands)
                .map_err(|error| JsValue::from_str(&error.to_string()))?;
            total += commands.len();
        }
        Ok(total)
    })
}

#[cfg(feature = "vm")]
async fn compare_frames(
    project: &Project,
    require_wasm: bool,
    step_limit: u32,
    fail_after: u32,
) -> Result<usize, Error> {
    let mut reference = Runner::new(project, false, false).await?;
    let mut generated = Runner::new(project, true, true).await?;
    if generated.wasm.is_none() {
        return Err("wasm を生成できませんでした".into());
    }
    if step_limit != 0 {
        reference.machine.set_frame_step_limit_for_test(step_limit);
        generated.machine.set_frame_step_limit_for_test(step_limit);
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut count = 0;
    for (index, time) in [0., 1. / 60., 1., 3.125, 5.75, 9., 4., 0., 3.125]
        .into_iter()
        .enumerate()
    {
        if index == 0 && fail_after != 0 {
            let Some(wasm) = generated.wasm.as_mut() else {
                return Err("失敗させる wasm がありません".into());
            };
            wasm.fail_next_for_test_after(fail_after);
        }
        let result_a = reference.frame(time, &mut a);
        let result_b = generated.frame(time, &mut b);
        if result_a != result_b {
            return Err(
                format!("{time} 秒の実行結果が違います: {result_a:?} / {result_b:?}").into(),
            );
        }
        if require_wasm && generated.mode() != "wasm" {
            return Err("wasm を実行できませんでした".into());
        }
        if bytemuck::cast_slice::<_, u8>(&a) != bytemuck::cast_slice::<_, u8>(&b) {
            let detail = if a.len() != b.len() {
                format!("個数 {} / {}", a.len(), b.len())
            } else {
                let index = a
                    .iter()
                    .zip(&b)
                    .position(|(x, y)| x != y)
                    .unwrap_or_default();
                format!("{index} 番目: {:?} / {:?}", a[index], b[index])
            };
            return Err(format!("{time} 秒の描画命令が違います: {detail}").into());
        }
        if reference.machine.diagnostics() != generated.machine.diagnostics() {
            return Err(format!("{time} 秒の診断が違います").into());
        }
        compare_state(project, &reference.machine, &generated.machine, time)?;
        count += a.len();
    }
    Ok(count)
}

#[cfg(feature = "vm")]
fn compare_state(
    project: &Project,
    reference: &Machine,
    generated: &Machine,
    time: f64,
) -> Result<(), Error> {
    for var in &project.vars {
        match &var.kind {
            VarKind::Scalar => compare_value(reference, generated, &var.name, None, time)?,
            VarKind::Array { len } => {
                for index in 1..=*len {
                    compare_value(reference, generated, &var.name, Some(index), time)?;
                }
            }
            VarKind::List => {
                for index in 1usize.. {
                    let a = reference.value(&var.name, Some(index));
                    let b = generated.value(&var.name, Some(index));
                    if a.is_none() && b.is_none() {
                        break;
                    }
                    if !same_value_opt(a.as_ref(), b.as_ref()) {
                        return Err(format!(
                            "{time} 秒の {name}[{index}] が違います: {a:?} / {b:?}",
                            name = var.name
                        )
                        .into());
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(feature = "vm")]
fn compare_value(
    reference: &Machine,
    generated: &Machine,
    name: &str,
    index: Option<usize>,
    time: f64,
) -> Result<(), Error> {
    let a = reference.value(name, index);
    let b = generated.value(name, index);
    if !same_value_opt(a.as_ref(), b.as_ref()) {
        let at = index.map_or(String::new(), |index| format!("[{index}]"));
        return Err(format!("{time} 秒の {name}{at} が違います: {a:?} / {b:?}").into());
    }
    Ok(())
}

#[cfg(feature = "vm")]
fn same_value_opt(a: Option<&ez_vm::Value>, b: Option<&ez_vm::Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_value(a, b),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(feature = "vm")]
fn same_value(a: &ez_vm::Value, b: &ez_vm::Value) -> bool {
    match (a, b) {
        (ez_vm::Value::Num(a), ez_vm::Value::Num(b)) => a.to_bits() == b.to_bits(),
        (ez_vm::Value::Text(a), ez_vm::Value::Text(b)) => a == b,
        (ez_vm::Value::Bool(a), ez_vm::Value::Bool(b)) => a == b,
        _ => false,
    }
}

#[cfg(feature = "vm")]
fn vm_frame_count(seconds: f64, fps: f64) -> Result<usize, Error> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err("seconds は 0 より大きい有限の値にしてください".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err("fps は 0 より大きい有限の値にしてください".into());
    }
    let frames = (seconds * fps).floor();
    if !(1.0..=100_000.0).contains(&frames) {
        return Err("フレーム数は 1 から 100000 にしてください".into());
    }
    Ok(frames as usize)
}

/// 計画へ流すフレームをその場で計算する。命令列は 1 フレーム分だけ持つ。
#[cfg(feature = "vm")]
struct PlanFrames<'a> {
    machine: &'a mut Runner,
    start: f64,
    fps: f64,
    frames: usize,
    next: usize,
    commands: Vec<DrawCommand>,
    error: Rc<RefCell<Option<String>>>,
}

#[cfg(feature = "vm")]
impl Iterator for PlanFrames<'_> {
    type Item = Vec<DrawCommand>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.frames || self.error.borrow().is_some() {
            return None;
        }
        let seconds = self.start + self.next as f64 / self.fps;
        self.next += 1;
        match self.machine.frame(seconds, &mut self.commands) {
            Ok(()) => Some(std::mem::take(&mut self.commands)),
            Err(error) => {
                *self.error.borrow_mut() = Some(error.to_string());
                None
            }
        }
    }
}

#[cfg(feature = "vm")]
fn measure_vm_stream(
    machine: &mut Runner,
    start: f64,
    fps: f64,
    frames: usize,
) -> Result<f64, Error> {
    let mut commands = Vec::new();
    let started = now();
    for frame in 0..frames {
        machine.frame(start + frame as f64 / fps, &mut commands)?;
    }
    Ok((now() - started) / frames as f64)
}

#[cfg(feature = "vm")]
async fn measure_vm_batched(
    gpu: &Gpu,
    renderer: &mut Renderer,
    machine: &mut Runner,
    start: f64,
    fps: f64,
    frames: usize,
) -> Result<f64, Error> {
    let mut commands = Vec::new();
    let started = now();
    for frame in 0..frames {
        machine.frame(start + frame as f64 / fps, &mut commands)?;
        draw_frame(gpu, renderer, &commands, None)?;
    }
    finish(&gpu.queue).await?;
    Ok((now() - started) / frames as f64)
}

/// `bytes` は `.1z`。`start` から `seconds` 秒を `fps` で測り、結果は JSON。
#[cfg(feature = "vm")]
#[wasm_bindgen]
pub async fn run(
    bytes: Vec<u8>,
    canvas: web_sys::HtmlCanvasElement,
    start: f64,
    seconds: f64,
    fps: f64,
    rounds: u32,
    generate: bool,
) -> Result<String, JsValue> {
    measure_vm(&bytes, canvas, start, seconds, fps, rounds, generate)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

#[cfg(feature = "vm")]
async fn measure_vm(
    bytes: &[u8],
    canvas: web_sys::HtmlCanvasElement,
    start: f64,
    seconds: f64,
    fps: f64,
    rounds: u32,
    generate: bool,
) -> Result<String, Error> {
    if rounds < 2 {
        return Err("rounds は 2 以上にしてください".into());
    }
    if !start.is_finite() || start < 0.0 {
        return Err("start は 0 以上の有限の値にしてください".into());
    }
    let frames = vm_frame_count(seconds, fps)?;
    clear_gpu_errors();
    let started = now();
    let file = EzFile::read(bytes)?;
    let load_ms = now() - started;
    let mut machine = Runner::new(&file.project, generate, false).await?;

    let gpu = setup_gpu(canvas).await?;
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, gpu.format);
    renderer.set_costumes(ez_bench_costumes(&file)?);
    renderer.set_fill_mode(FILL.get());

    let plan_error = Rc::new(RefCell::new(None));
    let plan_started = now();
    let plan_frames = PlanFrames {
        machine: &mut machine,
        start,
        fps,
        frames,
        next: 0,
        commands: Vec::new(),
        error: Rc::clone(&plan_error),
    };
    renderer.plan(&gpu.device, gpu.size, plan_frames)?;
    let plan_ms = now() - plan_started;
    if let Some(error) = plan_error.borrow_mut().take() {
        return Err(error.into());
    }
    let (prepare_ms, created) = finish_preparing(&gpu, &mut renderer).await?;

    let timestamps = make_timestamps(&gpu, frames);
    let measured = frames * (rounds as usize - 1);
    let mut vm_ms = Vec::with_capacity(measured);
    let mut render_cpu_ms = Vec::with_capacity(measured);
    let mut cpu_ms = Vec::with_capacity(measured);
    let mut gpu_ms = Vec::with_capacity(measured);
    let mut pass_gpu_ms = Vec::with_capacity(measured);
    let mut most = 0;
    let mut command_total = 0_u64;
    let mut calls = 0_u64;
    let mut fill = [0.; 5];
    let mut commands = Vec::new();

    for round in 0..rounds {
        let measuring = round != 0;
        for index in 0..frames {
            let frame_started = now();
            machine.frame(start + index as f64 / fps, &mut commands)?;
            let computed = now();
            most = most.max(commands.len());
            if round == 1 {
                command_total += commands.len() as u64;
            }
            let timestamp = match &timestamps {
                Timestamps::Ready(set) if measuring => Some((&set.query_set, index as u32)),
                _ => None,
            };
            let (target, view) = current_target(&gpu.surface)?;
            let render_cpu =
                submit_frame(&gpu, &mut renderer, target, &view, &commands, timestamp)?;
            if round == 0 {
                calls += u64::from(renderer.stats().draw_calls);
                for (sum, area) in fill.iter_mut().zip(renderer.frame_fill()) {
                    *sum += area;
                }
            }
            if measuring {
                let vm = computed - frame_started;
                vm_ms.push(vm);
                render_cpu_ms.push(render_cpu);
                cpu_ms.push(vm + render_cpu);
                finish(&gpu.queue).await?;
                gpu_ms.push(now() - frame_started);
            }
        }
        if measuring {
            if let Timestamps::Ready(set) = &timestamps {
                pass_gpu_ms.extend(read_timestamps(set, &gpu).await?);
            }
        } else {
            finish(&gpu.queue).await?;
        }
    }

    let vm_stream_mean = measure_vm_stream(&mut machine, start, fps, frames)?;
    let batched = measure_vm_batched(&gpu, &mut renderer, &mut machine, start, fps, frames).await?;
    let pass_gpu_available = matches!(&timestamps, Timestamps::Ready(_));
    let pass_gpu_note = match &timestamps {
        Timestamps::Ready(_) => None,
        Timestamps::Unavailable(reason) => Some(*reason),
    };
    Ok(serde_json::json!({
        "mode": "vm",
        "frames": frames,
        "rounds": rounds,
        "measuredRounds": rounds - 1,
        "start": start,
        "seconds": seconds,
        "fps": fps,
        "resolution": gpu.size,
        "loadMs": load_ms,
        "compileMs": machine.compile_ms,
        "initMs": machine.init_ms,
        "vmMode": machine.mode(),
        "wasmMs": machine.wasm_ms,
        "wasmBytes": machine.wasm.as_ref().map_or(0,WasmFrame::byte_len),
        "planMs": plan_ms,
        "prepareMs": prepare_ms,
        "preparedImages": created,
        "atlasBytes": renderer.stats().atlas_capacity * 4,
        "atlasUsedBytes": renderer.stats().atlas_texels * 4,
        "newImages": renderer.images_created() - created,
        "mostCommands": most,
        "meanCommands": command_total as f64 / frames as f64,
        "fillGeneralImageFishSolidBright": fill.map(|n| n / frames as f64),
        "meanDrawCalls": calls as f64 / frames as f64,
        "stats": format!("{:?}", renderer.stats()),
        "vm": summary(&mut vm_ms),
        "vmStreamMean": vm_stream_mean,
        "renderCpu": summary(&mut render_cpu_ms),
        "cpu": summary(&mut cpu_ms),
        "withGpu": summary(&mut gpu_ms),
        "passGpu": if pass_gpu_available { summary(&mut pass_gpu_ms) } else { serde_json::Value::Null },
        "passGpuAvailable": pass_gpu_available,
        "passGpuNote": pass_gpu_note,
        "batched": { "frames": frames, "mean": batched },
        "gpuErrors": gpu_errors(),
    })
    .to_string())
}

/// `seconds` の時刻だけを VM で計算して描く。見た目の確認用。
#[cfg(feature = "vm")]
#[wasm_bindgen(js_name = vmShot)]
pub async fn vm_shot(
    bytes: Vec<u8>,
    canvas: web_sys::HtmlCanvasElement,
    seconds: f64,
    generate: bool,
) -> Result<String, JsValue> {
    measure_vm_shot(&bytes, canvas, seconds, generate)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

#[cfg(feature = "vm")]
async fn measure_vm_shot(
    bytes: &[u8],
    canvas: web_sys::HtmlCanvasElement,
    seconds: f64,
    generate: bool,
) -> Result<String, Error> {
    if !seconds.is_finite() || seconds < 0.0 {
        return Err("shot は 0 以上の有限の値にしてください".into());
    }
    clear_gpu_errors();
    let started = now();
    let file = EzFile::read(bytes)?;
    let load_ms = now() - started;
    let mut machine = Runner::new(&file.project, generate, false).await?;

    let gpu = setup_gpu(canvas).await?;
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, gpu.format);
    renderer.set_costumes(ez_bench_costumes(&file)?);
    renderer.set_fill_mode(FILL.get());

    let mut commands = Vec::new();
    machine.frame(seconds, &mut commands)?;
    let plan_started = now();
    renderer.plan(&gpu.device, gpu.size, [commands.as_slice()])?;
    let plan_ms = now() - plan_started;
    let (prepare_ms, created) = finish_preparing(&gpu, &mut renderer).await?;
    draw_frame(&gpu, &mut renderer, &commands, None)?;
    finish(&gpu.queue).await?;
    Ok(serde_json::json!({
        "mode": "vm-shot",
        "shot": seconds,
        "commands": commands.len(),
        "resolution": gpu.size,
        "loadMs": load_ms,
        "compileMs": machine.compile_ms,
        "initMs": machine.init_ms,
        "vmMode": machine.mode(),
        "wasmMs": machine.wasm_ms,
        "wasmBytes": machine.wasm.as_ref().map_or(0,WasmFrame::byte_len),
        "planMs": plan_ms,
        "prepareMs": prepare_ms,
        "preparedImages": created,
        "atlasBytes": renderer.stats().atlas_capacity * 4,
        "atlasUsedBytes": renderer.stats().atlas_texels * 4,
        "newImages": renderer.images_created() - created,
        "gpuErrors": gpu_errors(),
    })
    .to_string())
}
