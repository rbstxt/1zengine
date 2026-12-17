//! `.1z` を指定の時刻で `ez-render` に描かせ、白地に重ねた PNG を書き出す。
//! 書き出した `.sb3` を TurboWarp で描いた絵と比べるため（`.github/workflows/sb3-pixels.yml`）。
//!
//! 使い方:
//!   cargo run -p ez-render --example render_1z -- <file.1z> <out_dir> <秒>...
//!
//! 出力は `t<秒>.png`（例: 1.02 秒なら `t1.02.png`）。大きさはステージと同じ。

use std::env;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;
use std::task::{Context, Poll, Waker};

use ez_render::{CostumeFormat, CostumeSource, FrameRgba, Renderer};
use ez_vm::{Machine, Program};
use image::RgbaImage;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let file = PathBuf::from(args.next().ok_or("1z のパスが必要です")?);
    let out_dir = PathBuf::from(args.next().ok_or("出力先が必要です")?);
    let times = args
        .map(|value| {
            let time = value
                .parse::<f64>()
                .map_err(|e| format!("時刻が読めません ({value}): {e}"))?;
            Ok((value, time))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if times.is_empty() {
        return Err("時刻を 1 つ以上指定してください".into());
    }

    let bytes = fs::read(&file).map_err(|e| format!("{} を読めません: {e}", file.display()))?;
    let ez = ez_file::EzFile::read(&bytes).map_err(|e| format!("1z を読めません: {e:?}"))?;
    let stage = &ez.project.stage;
    let viewport = [stage.width, stage.height];

    let costumes = ez
        .project
        .costumes
        .iter()
        .map(|costume| {
            let bytes = ez
                .assets
                .get(&costume.file)
                .ok_or_else(|| format!("素材が見つかりません: {}", costume.file))?;
            let format = match costume.file.rsplit('.').next().unwrap_or_default() {
                "svg" => CostumeFormat::Svg,
                "png" => CostumeFormat::Png,
                _ => CostumeFormat::Jpeg,
            };
            Ok(CostumeSource {
                bytes: bytes.clone(),
                format,
                center: costume.center.map(|v| v as f32),
                size: costume.size.map(|v| v as f32),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let program = std::sync::Arc::new(
        Program::compile(&ez.project).map_err(|e| format!("コンパイルに失敗しました: {e:?}"))?,
    );
    let mut machine = Machine::new(program).map_err(|e| format!("初期化に失敗しました: {e:?}"))?;
    let mut frames = Vec::with_capacity(times.len());
    for (label, time) in &times {
        let mut commands = Vec::new();
        machine
            .frame(*time, &mut commands)
            .map_err(|e| format!("t={label} の実行に失敗しました: {e:?}"))?;
        frames.push((label, commands));
    }

    let (device, queue, adapter) = gpu()?;
    println!("adapter: {adapter}");
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(costumes);
    renderer
        .plan(
            &device,
            viewport,
            frames.iter().map(|(_, commands)| commands.as_slice()),
        )
        .map_err(|e| format!("plan に失敗しました: {e}"))?;
    if !renderer
        .prepare_pending(&device, &queue, || true)
        .map_err(|e| format!("prepare_pending に失敗しました: {e}"))?
    {
        return Err("prepare_pending が終わりませんでした".into());
    }

    fs::create_dir_all(&out_dir).map_err(|e| format!("{} を作れません: {e}", out_dir.display()))?;
    for (label, commands) in &frames {
        renderer
            .prepare_frame(&device, &queue, commands)
            .map_err(|e| format!("t={label} の prepare_frame に失敗しました: {e}"))?;
        let frame = read_frame(&renderer, &device, &queue, viewport)?;
        let path = out_dir.join(format!("t{label}.png"));
        over_white(frame)
            .save(&path)
            .map_err(|e| format!("{} を保存できません: {e}", path.display()))?;
        println!("  {}: {} commands", path.display(), commands.len());
    }
    Ok(())
}

/// 乗算済みの絵を白地に重ねる。TurboWarp 側も白いステージの上に描かれる。
fn over_white(frame: FrameRgba) -> RgbaImage {
    let mut pixels = frame.pixels;
    for px in pixels.as_chunks_mut::<4>().0 {
        let rest = 255 - u16::from(px[3]);
        for channel in &mut px[..3] {
            *channel = (u16::from(*channel) + rest).min(255) as u8;
        }
        px[3] = 255;
    }
    RgbaImage::from_raw(frame.width, frame.height, pixels).expect("大きさは描いた絵と同じ")
}

fn block_on<F: Future>(future: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

fn gpu() -> Result<(wgpu::Device, wgpu::Queue, String), String> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    let backends = wgpu::Backends::from_env().unwrap_or_else(wgpu::Backends::all);
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let mut errors = Vec::new();
    for adapter in block_on(instance.enumerate_adapters(backends)) {
        let info = adapter.get_info();
        match block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("ez-render/render-1z"),
            ..Default::default()
        })) {
            Ok((device, queue)) => {
                let desc = format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type);
                return Ok((device, queue, desc));
            }
            Err(err) => errors.push(format!("{}: {err}", info.name)),
        }
    }
    Err(format!(
        "wgpu のアダプタが見つかりません ({})",
        errors.join("; ")
    ))
}

fn read_frame(
    renderer: &Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    [width, height]: [u32; 2],
) -> Result<FrameRgba, String> {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ez-render/render-1z-target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ez-render/render-1z-encoder"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ez-render/render-1z-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        renderer.paint(&mut pass);
    }

    let unpadded = width * 4;
    let padded =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ez-render/render-1z-readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);

    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|err| format!("device poll: {err}"))?;
    rx.recv()
        .map_err(|err| format!("readback channel: {err}"))?
        .map_err(|err| format!("buffer map: {err}"))?;
    let data = slice
        .get_mapped_range()
        .map_err(|err| format!("mapped range: {err}"))?;
    let mut pixels = Vec::with_capacity((unpadded * height) as usize);
    for row in 0..height {
        let start = (row * padded) as usize;
        pixels.extend_from_slice(&data[start..start + unpadded as usize]);
    }
    drop(data);
    buffer.unmap();
    Ok(FrameRgba {
        width,
        height,
        pixels,
    })
}
