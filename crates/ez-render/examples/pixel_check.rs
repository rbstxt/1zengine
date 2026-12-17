//! ソフトウェア Vulkan などで `ez-workloads` の 6 題材を描画し、
//! base と head の画素差を調べるためのツール。
//!
//! 使い方:
//!   描画: cargo run -p ez-render --release --example pixel_check -- --out <dir> [--scale 0.25]
//!   比較: cargo run -p ez-render --release --example pixel_check -- --compare <base_dir> <head_dir> --diff-out <dir> [--max-diff 2]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use ez_core::DrawCommand;
use ez_render::{CostumeFormat, CostumeSource, FrameRgba, Renderer};
use ez_vm::{Machine, Program};
use ez_workloads::Workload;
use image::RgbaImage;
use serde_json::{Value, json};

const VIEWPORT: [u32; 2] = [480, 360];
/// タイムライン（20秒、3区間）から複数時刻を選ぶ。
const SAMPLE_TIMES: [f64; 4] = [0.0, 2.5, 8.0, 15.0];
const DEFAULT_SCALE: f64 = 0.25;
const DEFAULT_MAX_DIFF: u8 = 2;

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut out_dir: Option<PathBuf> = None;
    let mut compare: Option<(PathBuf, PathBuf)> = None;
    let mut diff_out: Option<PathBuf> = None;
    let mut scale = DEFAULT_SCALE;
    let mut max_diff = DEFAULT_MAX_DIFF;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                let value = args.get(i).ok_or("--out の引数が必要です")?;
                out_dir = Some(PathBuf::from(value));
            }
            "--scale" => {
                i += 1;
                let value = args.get(i).ok_or("--scale の引数が必要です")?;
                scale = value
                    .parse::<f64>()
                    .map_err(|e| format!("--scale の値が不正です: {e}"))?;
                if !scale.is_finite() || scale <= 0.0 {
                    return Err("--scale は正の有限値にしてください".into());
                }
            }
            "--compare" => {
                let base = args
                    .get(i + 1)
                    .ok_or("--compare <base_dir> <head_dir> の引数が必要です")?;
                let head = args
                    .get(i + 2)
                    .ok_or("--compare <base_dir> <head_dir> の引数が必要です")?;
                compare = Some((PathBuf::from(base), PathBuf::from(head)));
                i += 2;
            }
            "--diff-out" => {
                i += 1;
                let value = args.get(i).ok_or("--diff-out の引数が必要です")?;
                diff_out = Some(PathBuf::from(value));
            }
            "--max-diff" => {
                i += 1;
                let value = args.get(i).ok_or("--max-diff の引数が必要です")?;
                max_diff = value
                    .parse::<u8>()
                    .map_err(|e| format!("--max-diff の値が不正です: {e}"))?;
            }
            "--help" | "-h" => {
                print_usage();
                return Ok(true);
            }
            other => {
                return Err(format!("不明な引数です: {other}"));
            }
        }
        i += 1;
    }

    match (out_dir, compare) {
        (Some(out), None) => {
            render_all(&out, scale)?;
            Ok(true)
        }
        (None, Some((base, head))) => {
            let diff_out = diff_out.ok_or("--compare では --diff-out <dir> が必要です")?;
            compare_dirs(&base, &head, &diff_out, max_diff)
        }
        (Some(_), Some(_)) => Err("--out と --compare は同時に指定できません".into()),
        (None, None) => {
            print_usage();
            Err("--out または --compare を指定してください".into())
        }
    }
}

fn print_usage() {
    eprintln!(
        "使い方:\n  \
         pixel_check --out <dir> [--scale 0.25]\n  \
         pixel_check --compare <base_dir> <head_dir> --diff-out <dir> [--max-diff 2]"
    );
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
            label: Some("ez-render/pixel-check"),
            ..Default::default()
        })) {
            Ok((device, queue)) => {
                let adapter_desc =
                    format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type);
                return Ok((device, queue, adapter_desc));
            }
            Err(err) => errors.push(format!("{}: {err}", info.name)),
        }
    }
    Err(format!(
        "wgpu のアダプタが見つかりません ({})",
        if errors.is_empty() {
            "none".to_string()
        } else {
            errors.join("; ")
        }
    ))
}

fn frame_filename(workload: &str, time: f64) -> String {
    let centis = (time * 100.0).round() as u64;
    format!("{workload}_t{:02}_{:02}.png", centis / 100, centis % 100)
}

fn costume_sources(
    costumes: &[ez_core::Costume],
    assets: &BTreeMap<String, Arc<[u8]>>,
) -> Result<Vec<CostumeSource>, String> {
    costumes
        .iter()
        .map(|costume| {
            let bytes = assets
                .get(&costume.file)
                .ok_or_else(|| format!("素材が見つかりません: {}", costume.file))?;
            let ext = costume.file.rsplit('.').next().unwrap_or_default();
            let format = match ext {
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
        .collect()
}

/// `Renderer::paint` でオフスクリーンに描き、乗算済み RGBA8 を読み戻す。
fn read_frame_via_paint(
    renderer: &Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
) -> Result<FrameRgba, String> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ez-render/pixel-check-target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ez-render/pixel-check-encoder"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ez-render/pixel-check-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    }),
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
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = unpadded.div_ceil(align) * align;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ez-render/pixel-check-readback"),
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
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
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

fn render_all(out_dir: &Path, scale: f64) -> Result<(), String> {
    fs::create_dir_all(out_dir).map_err(|e| {
        format!(
            "出力ディレクトリを作成できません ({}): {e}",
            out_dir.display()
        )
    })?;

    let (device, queue, adapter_desc) = gpu()?;
    println!("adapter: {adapter_desc}");
    println!("viewport: {}x{}, scale: {scale}", VIEWPORT[0], VIEWPORT[1]);

    let mut frame_timings = serde_json::Map::new();
    let mut workload_timings = serde_json::Map::new();

    for workload in Workload::ALL {
        let name = workload.name();
        let file = workload.build(scale);
        let costumes = costume_sources(&file.project.costumes, &file.assets)?;
        let program = Arc::new(
            Program::compile(&file.project)
                .map_err(|e| format!("{name} のコンパイルに失敗しました: {e:?}"))?,
        );
        let mut machine =
            Machine::new(program).map_err(|e| format!("{name} の初期化に失敗しました: {e:?}"))?;

        let mut frames_cmds: Vec<(f64, Vec<DrawCommand>)> = Vec::with_capacity(SAMPLE_TIMES.len());
        for &t in &SAMPLE_TIMES {
            let mut cmds = Vec::new();
            machine
                .frame(t, &mut cmds)
                .map_err(|e| format!("{name} (t={t:.2}) の実行に失敗しました: {e:?}"))?;
            frames_cmds.push((t, cmds));
        }

        let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
        renderer.set_costumes(costumes);

        let plan_start = Instant::now();
        renderer
            .plan(
                &device,
                VIEWPORT,
                frames_cmds.iter().map(|(_, cmds)| cmds.as_slice()),
            )
            .map_err(|e| format!("{name} の plan に失敗しました: {e}"))?;
        let plan_ms = plan_start.elapsed().as_secs_f64() * 1000.0;

        let pending_start = Instant::now();
        let finished = renderer
            .prepare_pending(&device, &queue, || true)
            .map_err(|e| format!("{name} の prepare_pending に失敗しました: {e}"))?;
        if !finished {
            return Err(format!("{name} の prepare_pending が完了しませんでした"));
        }
        let prepare_pending_ms = pending_start.elapsed().as_secs_f64() * 1000.0;

        for (t, cmds) in &frames_cmds {
            let filename = frame_filename(name, *t);
            let prepare_start = Instant::now();
            renderer
                .prepare_frame(&device, &queue, cmds)
                .map_err(|e| format!("{name} (t={t:.2}) の prepare_frame に失敗しました: {e}"))?;
            let prepare_ms = prepare_start.elapsed().as_secs_f64() * 1000.0;

            let render_start = Instant::now();
            let frame = read_frame_via_paint(&renderer, &device, &queue, VIEWPORT[0], VIEWPORT[1])?;
            let render_ms = render_start.elapsed().as_secs_f64() * 1000.0;

            let image = RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
                .ok_or_else(|| format!("{filename} の画像変換に失敗しました"))?;
            let path = out_dir.join(&filename);
            image
                .save(&path)
                .map_err(|e| format!("{filename} の保存に失敗しました: {e}"))?;

            let stats = renderer.stats();
            let total_ms = prepare_ms + render_ms;
            println!(
                "  {filename}: cmds={} draw_calls={} prepare={prepare_ms:.2}ms render={render_ms:.2}ms",
                cmds.len(),
                stats.draw_calls
            );
            frame_timings.insert(
                filename,
                json!({
                    "workload": name,
                    "time": t,
                    "commands": cmds.len(),
                    "draw_calls": stats.draw_calls,
                    "prepare_ms": round2(prepare_ms),
                    "render_ms": round2(render_ms),
                    "total_ms": round2(total_ms),
                }),
            );
        }

        workload_timings.insert(
            name.to_string(),
            json!({
                "plan_ms": round2(plan_ms),
                "prepare_pending_ms": round2(prepare_pending_ms),
            }),
        );
    }

    let timings = json!({
        "adapter": adapter_desc,
        "viewport": VIEWPORT,
        "scale": scale,
        "sample_times": SAMPLE_TIMES,
        "workloads": workload_timings,
        "frames": frame_timings,
    });
    let timings_path = out_dir.join("timings.json");
    let text = serde_json::to_string_pretty(&timings)
        .map_err(|e| format!("timings.json の生成に失敗しました: {e}"))?;
    fs::write(&timings_path, text)
        .map_err(|e| format!("timings.json の保存に失敗しました: {e}"))?;
    Ok(())
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn list_pngs(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("ディレクトリを読めません ({}): {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("ディレクトリ項目を読めません: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".png") {
            names.insert(name);
        }
    }
    Ok(names)
}

fn load_frame_ms(dir: &Path) -> BTreeMap<String, f64> {
    let mut map = BTreeMap::new();
    let Ok(text) = fs::read_to_string(dir.join("timings.json")) else {
        return map;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return map;
    };
    let Some(frames) = value.get("frames").and_then(Value::as_object) else {
        return map;
    };
    for (name, info) in frames {
        if let Some(ms) = info.get("total_ms").and_then(Value::as_f64) {
            map.insert(name.clone(), ms);
        }
    }
    map
}

fn compare_dirs(
    base_dir: &Path,
    head_dir: &Path,
    diff_out: &Path,
    max_allowed: u8,
) -> Result<bool, String> {
    fs::create_dir_all(diff_out)
        .map_err(|e| format!("差分出力先を作成できません ({}): {e}", diff_out.display()))?;

    let base_files = list_pngs(base_dir)?;
    let head_files = list_pngs(head_dir)?;
    if base_files.is_empty() {
        return Err(format!(
            "base 側に PNG がありません: {}",
            base_dir.display()
        ));
    }
    if base_files != head_files {
        let only_base: Vec<_> = base_files.difference(&head_files).cloned().collect();
        let only_head: Vec<_> = head_files.difference(&base_files).cloned().collect();
        return Err(format!(
            "画像の一覧が一致しません (baseのみ: {only_base:?}, headのみ: {only_head:?})"
        ));
    }

    let base_ms = load_frame_ms(base_dir);
    let head_ms = load_frame_ms(head_dir);

    let mut all_ok = true;
    let mut overall_max_diff: u8 = 0;
    let mut total_exceeded_pixels: u64 = 0;
    let mut reports = Vec::new();
    let mut summary = String::new();
    summary.push_str("### 画素一致チェック（ソフトウェア Vulkan）\n\n");
    summary.push_str(&format!(
        "許容する最大チャンネル差: ±{max_allowed}（時間は参考値で合否には使いません）\n\n"
    ));
    summary.push_str("| ファイル | 判定 | 最大差 | 違う画素数 (>0) | 超過画素数 (>±");
    summary.push_str(&max_allowed.to_string());
    summary.push_str(") | base ms (参考) | head ms (参考) |\n");
    summary.push_str("| --- | --- | ---: | ---: | ---: | ---: | ---: |\n");

    for name in &base_files {
        let base_img = image::open(base_dir.join(name))
            .map_err(|e| format!("base 画像を読めません ({name}): {e}"))?
            .to_rgba8();
        let head_img = image::open(head_dir.join(name))
            .map_err(|e| format!("head 画像を読めません ({name}): {e}"))?
            .to_rgba8();
        if base_img.dimensions() != head_img.dimensions() {
            return Err(format!(
                "画像サイズが異なります ({name}: {:?} vs {:?})",
                base_img.dimensions(),
                head_img.dimensions()
            ));
        }

        let (width, height) = base_img.dimensions();
        let total_pixels = u64::from(width) * u64::from(height);
        let base_raw = base_img.as_raw();
        let head_raw = head_img.as_raw();
        let mut diff_raw = vec![0u8; base_raw.len()];

        let mut frame_max_diff: u8 = 0;
        let mut nonzero_pixels: u64 = 0;
        let mut exceeded_pixels: u64 = 0;

        for idx in (0..base_raw.len()).step_by(4) {
            let dr = base_raw[idx].abs_diff(head_raw[idx]);
            let dg = base_raw[idx + 1].abs_diff(head_raw[idx + 1]);
            let db = base_raw[idx + 2].abs_diff(head_raw[idx + 2]);
            let da = base_raw[idx + 3].abs_diff(head_raw[idx + 3]);
            let pdiff = dr.max(dg).max(db).max(da);
            frame_max_diff = frame_max_diff.max(pdiff);

            if pdiff == 0 {
                // 差がない画素は暗くして背景の位置だけ見えるようにする。
                let luma = (u16::from(base_raw[idx])
                    + u16::from(base_raw[idx + 1])
                    + u16::from(base_raw[idx + 2]))
                    / 12;
                let g = luma as u8;
                diff_raw[idx] = g;
                diff_raw[idx + 1] = g;
                diff_raw[idx + 2] = g;
                diff_raw[idx + 3] = 255;
            } else {
                nonzero_pixels += 1;
                if pdiff > max_allowed {
                    exceeded_pixels += 1;
                    let intensity = 128u8.saturating_add(pdiff.saturating_mul(16));
                    diff_raw[idx] = intensity;
                    diff_raw[idx + 1] = 0;
                    diff_raw[idx + 2] = intensity;
                    diff_raw[idx + 3] = 255;
                } else {
                    diff_raw[idx] = 255;
                    diff_raw[idx + 1] = 192;
                    diff_raw[idx + 2] = 0;
                    diff_raw[idx + 3] = 255;
                }
            }
        }

        let diff_name = format!("{}_diff.png", name.trim_end_matches(".png"));
        let diff_img = RgbaImage::from_raw(width, height, diff_raw)
            .ok_or_else(|| format!("差分画像の生成に失敗しました ({diff_name})"))?;
        diff_img
            .save(diff_out.join(&diff_name))
            .map_err(|e| format!("差分画像の保存に失敗しました ({diff_name}): {e}"))?;

        let ok = frame_max_diff <= max_allowed;
        if !ok {
            all_ok = false;
        }
        overall_max_diff = overall_max_diff.max(frame_max_diff);
        total_exceeded_pixels += exceeded_pixels;

        let bms = base_ms
            .get(name)
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "-".to_string());
        let hms = head_ms
            .get(name)
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "-".to_string());
        let status = if ok { "OK" } else { "NG" };

        println!(
            "[{status}] {name}: max_diff={frame_max_diff} nonzero={nonzero_pixels}/{total_pixels} exceeded={exceeded_pixels} base_ms={bms} head_ms={hms}"
        );
        summary.push_str(&format!(
            "| `{name}` | {status} | {frame_max_diff} | {nonzero_pixels} | {exceeded_pixels} | {bms} | {hms} |\n"
        ));

        reports.push(json!({
            "file": name,
            "diff_file": diff_name,
            "ok": ok,
            "max_diff": frame_max_diff,
            "nonzero_pixels": nonzero_pixels,
            "exceeded_pixels": exceeded_pixels,
            "total_pixels": total_pixels,
            "base_ms": base_ms.get(name).copied(),
            "head_ms": head_ms.get(name).copied(),
        }));
    }

    summary.push_str(&format!(
        "\n結果: **{}**（全体の最大差: {overall_max_diff}、超過画素合計: {total_exceeded_pixels}）\n",
        if all_ok { "一致" } else { "不一致" }
    ));

    let report = json!({
        "ok": all_ok,
        "max_allowed": max_allowed,
        "overall_max_diff": overall_max_diff,
        "total_exceeded_pixels": total_exceeded_pixels,
        "frames": reports,
    });
    fs::write(
        diff_out.join("report.json"),
        serde_json::to_string_pretty(&report)
            .map_err(|e| format!("report.json の生成に失敗しました: {e}"))?,
    )
    .map_err(|e| format!("report.json の保存に失敗しました: {e}"))?;
    fs::write(diff_out.join("summary.md"), summary)
        .map_err(|e| format!("summary.md の保存に失敗しました: {e}"))?;

    Ok(all_ok)
}
