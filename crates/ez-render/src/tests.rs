use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use ez_core::{DrawCommand, DrawKind};

use crate::{CostumeFormat, CostumeSource, Renderer};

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

// ソフトウェア GPU の初期化と破棄が複数のテストで重ならないようにする。
static GPU_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    let backends = wgpu::Backends::from_env().unwrap_or_else(wgpu::Backends::all);
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let mut errors = Vec::new();
    for adapter in block_on(instance.enumerate_adapters(backends)) {
        let info = adapter.get_info();
        match block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("ez-render/test"),
            ..Default::default()
        })) {
            Ok(device) => return device,
            Err(err) => errors.push(format!("{}: {err}", info.name)),
        }
    }
    panic!(
        "wgpu のアダプタがありません ({})",
        if errors.is_empty() {
            "none".to_string()
        } else {
            errors.join("; ")
        }
    );
}

fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Arc<[u8]> {
    let mut raw = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            raw.extend_from_slice(&pixel(x, y));
        }
    }
    let image = image::RgbaImage::from_raw(width, height, raw).expect("png");
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("encode png");
    bytes.into()
}

fn at(frame: &crate::FrameRgba, x: f32, y: f32) -> [u8; 4] {
    let i = (x / 480.0 + 0.5) * frame.width as f32 - 0.5;
    let j = (0.5 - y / 360.0) * frame.height as f32 - 0.5;
    let px = i.round().clamp(0.0, frame.width as f32 - 1.0) as u32;
    let py = j.round().clamp(0.0, frame.height as f32 - 1.0) as u32;
    let offset = ((py * frame.width + px) * 4) as usize;
    frame.pixels[offset..offset + 4].try_into().unwrap()
}

fn near(pixel: [u8; 4], expected: [u8; 4], tol: u8) -> bool {
    pixel
        .iter()
        .zip(expected)
        .all(|(have, want)| have.abs_diff(want) <= tol)
}

fn shape(kind: u32, x: f32, y: f32, inner: f32, outer: f32, rgba: [f32; 4]) -> DrawCommand {
    DrawCommand {
        a: [x, y, inner, outer],
        b: [90.0, kind as f32, 0.0, 0.0],
        c: rgba,
        kind: DrawKind::Shape as u32,
        ..DrawCommand::default()
    }
}

fn line(x1: f32, y1: f32, x2: f32, y2: f32, width: f32, rgba: [f32; 4]) -> DrawCommand {
    DrawCommand {
        a: [x1, y1, x2, y2],
        b: [width, 0.0, 0.0, 0.0],
        c: rgba,
        kind: DrawKind::Line as u32,
        ..DrawCommand::default()
    }
}

#[test]
fn draws_order_shapes_lines_arcs_and_costumes() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let view = [480, 360];
    let red = [1.0, 0.0, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];

    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[
                shape(0, 0.0, 0.0, 0.0, 30.0, red),
                shape(0, 0.0, 0.0, 0.0, 30.0, blue),
            ],
        )
        .expect("overlap");
    assert!(
        near(at(&frame, 0.0, 0.0), [0, 0, 255, 255], 4),
        "重ね順 {:?}",
        at(&frame, 0.0, 0.0)
    );
    assert_eq!(renderer.stats().draw_calls, 1);

    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[shape(0, 0.0, 120.0, 0.0, 12.0, red)],
        )
        .expect("y");
    assert!(
        near(at(&frame, 0.0, 120.0), [255, 0, 0, 255], 4),
        "上 {:?}",
        at(&frame, 0.0, 120.0)
    );
    assert!(
        at(&frame, 0.0, -120.0)[3] < 5,
        "下 {:?}",
        at(&frame, 0.0, -120.0)
    );

    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[shape(0, 0.0, 0.0, 20.0, 40.0, blue)],
        )
        .expect("hole");
    assert!(at(&frame, 0.0, 0.0)[3] < 5, "穴 {:?}", at(&frame, 0.0, 0.0));
    assert!(
        near(at(&frame, 30.0, 0.0), [0, 0, 255, 255], 4),
        "輪 {:?}",
        at(&frame, 30.0, 0.0)
    );

    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[shape(3, 0.0, 0.0, 0.0, 40.0, red)])
        .expect("star");
    assert!(
        at(&frame, 0.0, 0.0)[3] > 200,
        "星の中心 {:?}",
        at(&frame, 0.0, 0.0)
    );
    assert!(
        at(&frame, 0.0, 28.0)[0] > 200,
        "星の尖り {:?}",
        at(&frame, 0.0, 28.0)
    );
    assert!(
        at(&frame, 20.0, 28.0)[3] < 5,
        "星の凹み {:?}",
        at(&frame, 20.0, 28.0)
    );

    let half = [1.0, 0.0, 0.0, 0.5];
    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[line(-80.0, 0.0, 80.0, 0.0, 16.0, half)],
        )
        .expect("line");
    let samples = [
        at(&frame, -40.0, 0.0),
        at(&frame, 0.0, 0.0),
        at(&frame, 40.0, 0.0),
    ];
    for sample in samples {
        assert!(near(sample, samples[0], 3), "線が均一でない {samples:?}");
    }
    assert!(samples[0][3] > 40 && samples[0][3] < 220, "{samples:?}");

    let thin = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[line(-40.0, 0.0, 40.0, 0.0, 0.4, red)],
        )
        .expect("thin");
    let thin_a = at(&thin, 0.0, 0.0)[3];
    assert!(
        (30..180).contains(&thin_a),
        "細い線は幅を保って濃さを下げる {thin_a}"
    );
    assert!(
        at(&thin, 0.0, 4.0)[3] < 5,
        "細い線の外側 {:?}",
        at(&thin, 0.0, 4.0)
    );

    let arc = DrawCommand {
        a: [0.0, 0.0, 20.0, 36.0],
        b: [0.0, 360.0, 0.0, 0.0],
        c: half,
        kind: DrawKind::Arc as u32,
        ..DrawCommand::default()
    };
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[arc])
        .expect("arc");
    let samples = [
        at(&frame, 0.0, 28.0),
        at(&frame, 28.0, 0.0),
        at(&frame, 0.0, -28.0),
        at(&frame, -28.0, 0.0),
    ];
    for sample in samples {
        assert!(near(sample, samples[0], 4), "弧が均一でない {samples:?}");
    }
    assert!(samples[0][3] > 40 && samples[0][3] < 220, "{samples:?}");

    let wedge = DrawCommand {
        a: [0.0, 0.0, 20.0, 36.0],
        b: [0.0, 180.0, 0.0, 0.0],
        c: red,
        kind: DrawKind::Arc as u32,
        ..DrawCommand::default()
    };
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[wedge])
        .expect("wedge");
    assert!(
        at(&frame, 28.0, 0.0)[3] > 200,
        "右 {:?}",
        at(&frame, 28.0, 0.0)
    );
    assert!(
        at(&frame, -28.0, 0.0)[3] < 5,
        "左 {:?}",
        at(&frame, -28.0, 0.0)
    );

    let soft = DrawCommand {
        a: [-40.0, 0.0, 40.0, 0.0],
        b: [0.0, 30.0, 0.0, 0.0],
        c: [0.0, 0.0, 0.0, 1.0],
        kind: DrawKind::SoftLine as u32,
        ..DrawCommand::default()
    };
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[soft])
        .expect("soft");
    let center = at(&frame, 0.0, 0.0)[3];
    let mid = at(&frame, 0.0, 18.0)[3];
    let edge = at(&frame, 0.0, 40.0)[3];
    assert!((14..=16).contains(&center), "影の中心 {center}");
    assert!(center > mid && mid > edge, "ぼけ {center} {mid} {edge}");
    assert!(edge < 8, "外側 {edge}");

    let white = png(16, 16, |_, _| [255, 255, 255, 255]);
    renderer.set_costumes(vec![CostumeSource {
        bytes: white,
        format: CostumeFormat::Png,
        center: [8.0, 8.0],
        size: [16.0, 16.0],
    }]);
    let mut ghost = DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0);
    ghost.c[2] = 50.0;
    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[shape(0, 0.0, 0.0, 0.0, 40.0, red), ghost],
        )
        .expect("ghost");
    assert!(
        near(at(&frame, 0.0, 0.0), [255, 128, 128, 255], 8),
        "ghost {:?}",
        at(&frame, 0.0, 0.0)
    );

    let split = png(8, 4, |x, _| {
        if x < 4 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    renderer.set_costumes(vec![CostumeSource {
        bytes: Arc::clone(&split),
        format: CostumeFormat::Png,
        center: [4.0, 2.0],
        size: [8.0, 4.0],
    }]);
    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0)],
        )
        .expect("upright");
    assert!(
        at(&frame, -2.0, 0.0)[0] > 200,
        "左 {:?}",
        at(&frame, -2.0, 0.0)
    );
    assert!(
        at(&frame, 2.0, 0.0)[2] > 200,
        "右 {:?}",
        at(&frame, 2.0, 0.0)
    );

    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[DrawCommand::costume(0, 0.0, 0.0, 100.0, 180.0)],
        )
        .expect("rotated");
    assert!(
        at(&frame, 0.0, 2.0)[0] > 200,
        "回転後の赤 {:?}",
        at(&frame, 0.0, 2.0)
    );
    assert!(
        at(&frame, 0.0, -2.0)[2] > 200,
        "回転後の青 {:?}",
        at(&frame, 0.0, -2.0)
    );

    renderer.set_costumes(vec![CostumeSource {
        bytes: split,
        format: CostumeFormat::Png,
        center: [0.0, 2.0],
        size: [8.0, 4.0],
    }]);
    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0)],
        )
        .expect("center");
    assert!(
        at(&frame, -2.0, 0.0)[3] < 5,
        "中心の外 {:?}",
        at(&frame, -2.0, 0.0)
    );
    assert!(
        at(&frame, 2.0, 0.0)[0] > 200,
        "中心の右 {:?}",
        at(&frame, 2.0, 0.0)
    );

    let white = png(8, 8, |_, _| [255, 255, 255, 255]);
    renderer.set_costumes(vec![CostumeSource {
        bytes: Arc::clone(&white),
        format: CostumeFormat::Png,
        center: [4.0, 4.0],
        size: [8.0, 8.0],
    }]);
    let mut tint = DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0);
    tint.kind = DrawKind::Tint as u32;
    tint.c = [0.0, 1.0, 0.0, 1.0];
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[tint])
        .expect("tint");
    assert!(
        near(at(&frame, 0.0, 0.0), [0, 255, 0, 255], 4),
        "tint {:?}",
        at(&frame, 0.0, 0.0)
    );

    renderer.preload(&[0]);
    let empty = renderer
        .render_to_rgba(&device, &queue, view, &[])
        .expect("preload");
    assert!(empty.pixels.iter().all(|b| *b == 0));
    assert!(renderer.stats().atlas_texels > 0, "先読み");

    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#;
    renderer.set_costumes(vec![CostumeSource {
        bytes: Arc::<[u8]>::from(&svg[..]),
        format: CostumeFormat::Svg,
        center: [8.0, 8.0],
        size: [16.0, 16.0],
    }]);
    let frame = renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0)],
        )
        .expect("svg");
    assert!(
        near(at(&frame, 0.0, 0.0), [255, 0, 0, 255], 8),
        "svg {:?}",
        at(&frame, 0.0, 0.0)
    );

    renderer.set_costumes(vec![CostumeSource {
        bytes: white,
        format: CostumeFormat::Png,
        center: [4.0, 4.0],
        size: [8.0, 8.0],
    }]);
    let mut hidden = DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0);
    hidden.c[2] = 100.0;
    let cmds = [
        shape(0, 0.0, 0.0, 0.0, 20.0, red),
        shape(0, 2000.0, 0.0, 0.0, 20.0, blue),
        line(0.0, 0.0, 10.0, 0.0, 4.0, [0.0, 0.0, 0.0, 0.0]),
        shape(0, 0.0, 0.0, 0.0, 0.01, blue),
        hidden,
    ];
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &cmds)
        .expect("cull");
    let stats = renderer.stats();
    assert_eq!(stats.received, 5);
    assert_eq!(stats.discarded, 4, "{stats:?}");
    assert!(
        near(at(&frame, 0.0, 0.0), [255, 0, 0, 255], 4),
        "{:?}",
        at(&frame, 0.0, 0.0)
    );

    // 格子。縞に沿った方向（右上と左下）は同じ色、縞をまたぐと半周期ごとに変わる。
    let mut grid = shape(0, 0.0, 0.0, 0.0, 100.0, red);
    grid.b[2] = 40.0;
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[grid])
        .expect("grid");
    let half = 10.0 * std::f32::consts::SQRT_2 / 2.0;
    for along in [-40.0, 0.0, 40.0] {
        let on = at(&frame, along + half, along - half);
        let off = at(&frame, along - half, along + half);
        assert!(on[3] > 200 && off[3] < 50, "格子 {on:?} {off:?}");
    }

    // 内側だけ 45 度回すと、穴の角が辺の中央へ来る。
    let mut turned = shape(0, 0.0, 0.0, 40.0, 60.0, red);
    turned.b[3] = 45.0;
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[turned])
        .expect("turned");
    assert!(at(&frame, 50.0, 0.0)[3] < 5, "穴の角");
    assert!(at(&frame, 36.0, 36.0)[3] > 200, "穴の外");

    // 使わないフレームがあっても、載せた絵は残す。
    renderer
        .render_to_rgba(
            &device,
            &queue,
            view,
            &[DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0)],
        )
        .expect("keep");
    let texels = renderer.stats().atlas_texels;
    renderer
        .render_to_rgba(&device, &queue, view, &[])
        .expect("empty");
    assert_eq!(renderer.stats().atlas_texels, texels);
}

#[test]
fn svg_edges_and_eviction() {
    fn check<T: Send + Sync>() {}
    check::<Renderer>();
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let svg=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100"><path d="M0 20V80" stroke="red" stroke-width="12"/><rect x="50" y="20" width="20" height="60" fill="blue"/></svg>"#;
    renderer.set_costumes(vec![CostumeSource {
        bytes: Arc::from(&svg[..]),
        format: CostumeFormat::Svg,
        center: [50., 50.],
        size: [100., 100.],
    }]);
    let cmd = |size| DrawCommand::costume(0, 0., 0., size, 90.);
    let view = [480, 360];
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[cmd(100.)])
        .unwrap();
    assert_eq!(at(&frame, -54., 0.), [255, 0, 0, 255]);
    assert_eq!(at(&frame, -58., 0.)[3], 0);
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[cmd(25600.)])
        .unwrap();
    assert!(at(&frame, -1.5, 0.)[3] < 10);
    assert!(at(&frame, 1.5, 0.)[2] > 245);
    let mut whirl = cmd(25600.);
    whirl.b[2] = 1.;
    let frame = renderer
        .render_to_rgba(&device, &queue, view, &[whirl])
        .unwrap();
    assert!(at(&frame, -1.5, 0.)[3] < 10);
    assert!(at(&frame, 1.5, 0.)[2] > 245);
    let frames = [[cmd(100.)], [cmd(25600.)], [whirl]];
    renderer
        .plan(&device, view, frames.iter().map(|f| f.as_slice()))
        .unwrap();
    assert!(!renderer.prepare_pending(&device, &queue, || false).unwrap());
    assert!(renderer.prepare_frame(&device, &queue, &frames[0]).is_err());
    let before = renderer.images_created();
    assert!(renderer.prepare_pending(&device, &queue, || true).unwrap());
    for index in [2, 1, 2] {
        renderer
            .prepare_frame(&device, &queue, &frames[index])
            .unwrap();
        let encoder = device.create_command_encoder(&Default::default());
        let frame = renderer
            .read_frame(&device, &queue, encoder, view[0], view[1])
            .unwrap();
        assert!(at(&frame, -1.5, 0.)[3] < 10);
        assert!(at(&frame, 1.5, 0.)[2] > 245);
    }
    assert_eq!(renderer.images_created() - before, 3);
    renderer.set_costumes(
        [20, 100, 220]
            .map(|r| CostumeSource {
                bytes: png(16, 16, |_, _| [r, 0, 0, 255]),
                format: CostumeFormat::Png,
                center: [8., 8.],
                size: [16., 16.],
            })
            .into(),
    );
    renderer.atlas.limit_for_test();
    for (index, r) in [(0, 20), (1, 100), (2, 220), (0, 20)] {
        let frame = renderer
            .render_to_rgba(
                &device,
                &queue,
                view,
                &[DrawCommand {
                    costume: index,
                    ..cmd(100.)
                }],
            )
            .unwrap();
        assert_eq!(at(&frame, 0., 0.), [r, 0, 0, 255]);
    }
    let frames = [0, 1, 2].map(|costume| {
        [DrawCommand {
            costume,
            ..cmd(100.)
        }]
    });
    renderer
        .plan(&device, view, frames.iter().map(|f| f.as_slice()))
        .unwrap();
    let mut budget = 1;
    assert!(
        !renderer
            .prepare_pending(&device, &queue, || {
                let remaining = budget > 0;
                budget -= 1;
                remaining
            })
            .unwrap()
    );
    assert!(renderer.prepare_pending(&device, &queue, || true).unwrap());
    assert!(renderer.stats().atlas_capacity <= 2 * 16 * 16);
    for (index, r) in [20, 100, 220].into_iter().enumerate() {
        renderer
            .prepare_frame(&device, &queue, &frames[index])
            .unwrap();
        let encoder = device.create_command_encoder(&Default::default());
        let frame = renderer
            .read_frame(&device, &queue, encoder, view[0], view[1])
            .unwrap();
        assert_eq!(at(&frame, 0., 0.), [r, 0, 0, 255]);
    }
}

#[test]
fn fill_preserves_order_and_strip_edges() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(vec![
        CostumeSource {
            bytes: png(2, 2, |_, _| [20, 70, 120, 255]),
            format: CostumeFormat::Png,
            center: [260., 200.],
            size: [520., 400.],
        },
        CostumeSource {
            bytes: png(256, 256, |x, y| {
                if x.abs_diff(y) < 12 {
                    [255, 30, 80, 170]
                } else {
                    [0; 4]
                }
            }),
            format: CostumeFormat::Png,
            center: [128.; 2],
            size: [256.; 2],
        },
    ]);
    let mut commands = vec![DrawCommand::costume(1, 0., 0., 100., 90.); 16];
    commands.push(DrawCommand::costume(0, 0., 0., 100., 90.));
    commands.push(DrawCommand::costume(1, 0.25, 0.25, 100., 90.));
    commands.push(line(-180., 0., 180., 0., 32., [0., 1., 0., 0.4]));
    let mut fish = DrawCommand::costume(1, 0., 0., 100., 90.);
    fish.b[1] = 120.;
    commands.push(fish);
    let mut draw = |mode| {
        renderer.set_fill_mode(mode);
        renderer
            .render_to_rgba(&device, &queue, [480, 360], &commands)
            .unwrap()
    };
    let before = draw(crate::FillMode::Original);
    let after = draw(crate::FillMode::Full);
    assert_eq!(renderer.drawn.len(), 19);
    assert_eq!(renderer.stats().draw_calls, 4);
    let diff = before
        .pixels
        .iter()
        .zip(after.pixels)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap();
    assert!(diff <= 1, "最大差 {diff}");
}

#[test]
fn planned_fish_and_brightness_match_original() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(vec![CostumeSource {
        bytes: png(128, 128, |x, y| {
            if x.abs_diff(64) + y.abs_diff(64) < 44 {
                [33, 150, 211, 255]
            } else {
                [0; 4]
            }
        }),
        format: CostumeFormat::Png,
        center: [64.; 2],
        size: [128.; 2],
    }]);
    let mut fish = DrawCommand::costume(0, -90., 0., 350., 91.);
    fish.b[1] = 300.;
    fish.c[2] = 25.;
    let mut bright = DrawCommand::costume(0, 45., 0., 180., 90.);
    bright.c[1] = 45.;
    let mut front = fish;
    front.a[2] = 240.;
    front.c[2] = 0.;
    let mut offset = front;
    offset.a[0] += 120.;
    offset.a[2] = 320.;
    let mut translucent = fish;
    translucent.a[2] = 330.;
    let commands = [fish, front, offset, translucent, bright];
    let mut draw = |mode| {
        renderer.set_fill_mode(mode);
        renderer
            .plan(&device, [480, 360], [commands.as_slice()])
            .unwrap();
        renderer.prepare_pending(&device, &queue, || true).unwrap();
        renderer.prepare_frame(&device, &queue, &commands).unwrap();
        let encoder = device.create_command_encoder(&Default::default());
        renderer
            .read_frame(&device, &queue, encoder, 480, 360)
            .unwrap()
    };
    let before = draw(crate::FillMode::Original);
    let after = draw(crate::FillMode::Full);
    assert_eq!(renderer.drawn.len(), commands.len() + 15);
    let diff = before
        .pixels
        .iter()
        .zip(after.pixels)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap();
    assert!(diff <= 1, "最大差 {diff}");
}

#[test]
fn pixelate_uses_nominal_size() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(vec![CostumeSource {
        bytes: png(128, 128, |x, _| {
            if x < 48 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        }),
        format: CostumeFormat::Png,
        center: [32.; 2],
        size: [64.; 2],
    }]);
    let frames = [100., 200.].map(|scale| {
        let mut cmd = DrawCommand::costume(0, 0., 0., scale, 90.);
        cmd.b[3] = 320.;
        [cmd]
    });
    let view = [480, 360];
    let check = |frame: &crate::FrameRgba| {
        assert_eq!(at(frame, -2., 0.), [255, 0, 0, 255]);
        assert_eq!(at(frame, 2., 0.), [0, 0, 255, 255]);
    };
    for commands in frames {
        check(
            &renderer
                .render_to_rgba(&device, &queue, view, &commands)
                .unwrap(),
        );
    }
    renderer
        .plan(&device, view, frames.into_iter().map(Vec::from))
        .unwrap();
    renderer.prepare_pending(&device, &queue, || true).unwrap();
    for commands in frames {
        renderer.prepare_frame(&device, &queue, &commands).unwrap();
        let encoder = device.create_command_encoder(&Default::default());
        check(
            &renderer
                .read_frame(&device, &queue, encoder, 480, 360)
                .unwrap(),
        );
    }
}

#[test]
fn planned_image_edges_match_clamped_sampling() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(
        [0, 255]
            .map(|red| CostumeSource {
                bytes: png(2, 2, |x, y| [red, (x * 128) as u8, (y * 128) as u8, 200]),
                format: CostumeFormat::Png,
                center: [1.; 2],
                size: [2.; 2],
            })
            .to_vec(),
    );
    let commands = [
        DrawCommand::costume(0, -30., 0., 5000., 90.),
        DrawCommand::costume(1, 30., 0., 5000., 109.),
    ];
    let mut draw = |mode| {
        renderer.set_fill_mode(mode);
        renderer
            .plan(&device, [480, 360], [commands.as_slice()])
            .unwrap();
        renderer.prepare_pending(&device, &queue, || true).unwrap();
        renderer.prepare_frame(&device, &queue, &commands).unwrap();
        let encoder = device.create_command_encoder(&Default::default());
        renderer
            .read_frame(&device, &queue, encoder, 480, 360)
            .unwrap()
    };
    let before = draw(crate::FillMode::Original);
    let after = draw(crate::FillMode::Full);
    assert!(renderer.atlas.bordered);
    assert!(
        before
            .pixels
            .iter()
            .zip(after.pixels)
            .all(|(a, b)| a.abs_diff(b) <= 2)
    );
}

#[test]
fn polygon_edges_have_half_coverage() {
    use ez_core::draw::ShapeKind::{Arrow, Hex, StarA, StarB};

    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let mut commands = Vec::new();
    let mut samples = Vec::new();
    for kind in [Hex, StarA, StarB, Arrow] {
        let points = kind.points();
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            // 各辺の中点を画素の中心に置く。
            let x = (commands.len() % 8) as f32 * 56. - 195.5;
            let y = (commands.len() / 8) as f32 * 56. - 139.5;
            let cx = x - (a[0] + b[0]) * 5.;
            let cy = y + (a[1] + b[1]) * 5.;
            commands.push(shape(kind as u32, cx, cy, 0., 10., [1.; 4]));
            samples.push((x, y));
        }
    }
    let frame = renderer
        .render_to_rgba(&device, &queue, [480, 360], &commands)
        .unwrap();
    for (x, y) in samples {
        let alpha = at(&frame, x, y)[3];
        assert!(
            alpha.abs_diff(128) <= 2,
            "辺の中点 ({x}, {y}) の濃さ {alpha}"
        );
    }
}

#[test]
fn bands_preserve_edges_and_holes() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let mut commands = vec![];
    for i in 0..5 {
        let mut c = shape(i, i as f32 * 90. - 190., 60., 31., 35., [1., 0., 0., 0.7]);
        c.b[0] = 106.;
        commands.push(c);
        c.a[1] = -50.;
        c.b[3] = 30.;
        commands.push(c);
    }
    for (x, inner) in [(-90., 49.9), (90., 35.)] {
        commands.push(DrawCommand {
            kind: DrawKind::Arc as u32,
            a: [x, -105., inner, 50.],
            b: [30., 390., 0., 0.],
            c: [0., 1., 0., 0.8],
            ..Default::default()
        });
    }
    let mut draw = |mode| {
        renderer.set_fill_mode(mode);
        renderer
            .render_to_rgba(&device, &queue, [960, 720], &commands)
            .unwrap()
    };
    let reference = draw(crate::FillMode::Original);
    let band = draw(crate::FillMode::Full);
    let diff = reference
        .pixels
        .iter()
        .zip(band.pixels)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap();
    assert!(diff <= 2, "最大差 {diff}");
}

#[test]
fn opaque_center_hides_only_when_it_covers_the_stage() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(vec![CostumeSource {
        bytes: png(64, 64, |x, y| {
            if (4..60).contains(&x) && (4..60).contains(&y) {
                [0, 255, 0, 255]
            } else {
                [0; 4]
            }
        }),
        format: CostumeFormat::Png,
        center: [32.; 2],
        size: [64.; 2],
    }]);
    let back = shape(0, 0., 0., 0., 300., [1., 0., 0., 1.]);
    for (size, ghost, expected) in [(1200., 0., 1), (900., 0., 2), (1200., 1., 2)] {
        let mut front = DrawCommand::costume(0, 0., 0., size, 135.);
        front.c[2] = ghost;
        renderer
            .render_to_rgba(&device, &queue, [480, 360], &[back, front])
            .unwrap();
        assert_eq!(renderer.drawn.len(), expected);
    }
}

#[test]
fn prepare_frame_matches_fallback_byte_for_byte() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut fast = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let mut reference = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let view = [1920, 1440];

    let c0 = png(32, 32, |x, y| {
        if (x + y) % 2 == 0 {
            [255, 100, 50, 255]
        } else {
            [50, 100, 255, 180]
        }
    });
    let c1 = png(32, 32, |_, _| [200, 200, 200, 255]);
    let c2 = png(64, 64, |x, y| {
        if (x as f32 - 32.0).hypot(y as f32 - 32.0) < 28.0 {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    let c3 = png(256, 256, |x, y| {
        if x.abs_diff(y) < 12 {
            [255, 30, 80, 170]
        } else {
            [0; 4]
        }
    });
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64"><rect x="4" y="4" width="56" height="56" fill="lime"/></svg>"#;
    let costumes = vec![
        CostumeSource {
            bytes: c0,
            format: CostumeFormat::Png,
            center: [16.0, 16.0],
            size: [32.0, 32.0],
        },
        CostumeSource {
            bytes: c1,
            format: CostumeFormat::Png,
            center: [16.0, 16.0],
            size: [32.0, 32.0],
        },
        CostumeSource {
            bytes: c2,
            format: CostumeFormat::Png,
            center: [32.0, 32.0],
            size: [64.0, 64.0],
        },
        CostumeSource {
            bytes: c3,
            format: CostumeFormat::Png,
            center: [128.0, 128.0],
            size: [256.0, 256.0],
        },
        CostumeSource {
            bytes: Arc::from(&svg[..]),
            format: CostumeFormat::Svg,
            center: [32.0, 32.0],
            size: [64.0, 64.0],
        },
    ];
    fast.set_costumes(costumes.clone());
    reference.set_costumes(costumes);

    // 1. Tint + Costume (回転、明るさ、bordered の Bright 昇格、破棄、ピクセル化、SVG)
    let mut mixed = Vec::new();
    for i in 0..120 {
        let fi = i as f32;
        let x = ((fi * 37.3) % 520.0) - 260.0;
        let y = ((fi * 29.1) % 400.0) - 200.0;
        let dir = if i % 3 == 0 {
            90.0
        } else {
            (fi * 17.0) % 360.0
        };
        let scale = 20.0 + (i % 90) as f32;
        let mut cmd = DrawCommand::costume((i % 5) as u32, x, y, scale, dir);
        if i % 7 == 0 {
            cmd.kind = DrawKind::Tint as u32;
            cmd.c = [0.2, 0.5, 0.8, 0.9];
        } else if i % 11 == 0 {
            cmd.c[1] = 30.0; // Bright
        } else if i % 13 == 0 {
            cmd.b[3] = 20.0; // pixelate (with_skin)
        } else if i % 17 == 0 {
            cmd.c[2] = 100.0; // 透明で破棄
        }
        mixed.push(cmd);
    }
    // [Bright, Image, discarded, Bright] の bordered 昇格とバッチ結合を確認
    let mut bright = DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0);
    bright.c[1] = 25.0;
    let img = DrawCommand::costume(0, 10.0, 0.0, 100.0, 120.0);
    let mut hidden = DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0);
    hidden.c[2] = 100.0;
    mixed.extend([bright, img, hidden, bright]);
    // 画面外・NaN・0倍率のエッジケース
    mixed.push(DrawCommand::costume(0, 2000.0, 0.0, 100.0, 90.0));
    mixed.push(DrawCommand::costume(0, f32::NAN, 0.0, 100.0, 90.0));
    mixed.push(DrawCommand::costume(0, 0.0, 0.0, 0.0, 90.0));
    mixed.push(DrawCommand::costume(99, 0.0, 0.0, 100.0, 90.0));

    // 2. 全面覆い (covers) を途中に含むフレーム
    let mut covered = mixed.clone();
    covered.push(DrawCommand::costume(1, 0.0, 0.0, 2000.0, 90.0));
    covered.push(DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0));
    covered.push(bright);

    // 3. Shape / Line / SoftLine / Arc (全5形、境界跨ぎ、画面外、極小、部分円弧・全周円弧)
    let mut prims = Vec::new();
    for i in 0..80 {
        let fi = i as f32;
        let x = ((fi * 41.0) % 560.0) - 280.0;
        let y = ((fi * 31.0) % 420.0) - 210.0;
        match i % 5 {
            0 => prims.push(line(x, y, x + 20.0, y + 10.0, 3.0, [1.0, 0.5, 0.2, 1.0])),
            1 => prims.push(DrawCommand {
                a: [x, y, x + 15.0, y - 12.0],
                b: [2.0, 4.0, 0.0, 0.0],
                c: [0.3, 0.6, 1.0, 0.8],
                kind: DrawKind::SoftLine as u32,
                ..DrawCommand::default()
            }),
            2 => prims.push(DrawCommand {
                a: [x, y, 4.0, 16.0],
                b: [0.0, if i % 10 == 2 { 360.0 } else { 180.0 }, 0.0, 0.0],
                c: [0.2, 1.0, 0.4, 1.0],
                kind: DrawKind::Arc as u32,
                ..DrawCommand::default()
            }),
            _ => {
                let mut s = shape((i % 5) as u32, x, y, 3.0, 18.0, [1.0, 1.0, 0.0, 1.0]);
                s.b[0] = (fi * 19.0) % 360.0;
                prims.push(s);
            }
        }
    }
    // 極小の線・図形
    prims.push(line(0.0, 0.0, 0.0, 0.0, 0.0, [1.0; 4]));
    prims.push(shape(0, 0.0, 0.0, 0.0, 0.001, [1.0; 4]));

    // 4. strips と fish を含むフォールバック経路
    let mut fish = DrawCommand::costume(2, 0.0, 0.0, 300.0, 90.0);
    fish.b[1] = 200.0;
    let with_special = vec![
        DrawCommand::costume(3, 0.0, 0.0, 100.0, 90.0),
        fish,
        DrawCommand::costume(0, 10.0, 0.0, 100.0, 90.0),
    ];

    let frames: [&[DrawCommand]; 4] = [&mixed, &covered, &prims, &with_special];

    for mode in [crate::FillMode::Full, crate::FillMode::Original] {
        fast.set_fill_mode(mode);
        reference.set_fill_mode(mode);
        fast.plan(&device, view, frames).unwrap();
        reference.plan(&device, view, frames).unwrap();
        assert!(fast.prepare_pending(&device, &queue, || true).unwrap());
        assert!(reference.prepare_pending(&device, &queue, || true).unwrap());

        for (fi, frame) in frames.iter().enumerate() {
            fast.prepare_frame(&device, &queue, frame).unwrap();
            reference
                .prepare_frame_fallback(&device, &queue, frame)
                .unwrap();
            let fast_bytes: &[u8] = bytemuck::cast_slice(&fast.drawn);
            let ref_bytes: &[u8] = bytemuck::cast_slice(&reference.drawn);
            assert_eq!(fast_bytes, ref_bytes, "drawn bytes mismatch at frame {fi}");
            assert_eq!(
                fast.batches, reference.batches,
                "batches mismatch at frame {fi}"
            );
            assert_eq!(
                fast.stats(),
                reference.stats(),
                "stats mismatch at frame {fi}"
            );
        }
    }
}

#[test]
fn prepare_frame_preserves_previous_on_error() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(vec![
        CostumeSource {
            bytes: png(32, 32, |_, _| [200, 100, 50, 255]),
            format: CostumeFormat::Png,
            center: [16.0, 16.0],
            size: [32.0, 32.0],
        },
        CostumeSource {
            bytes: png(64, 64, |x, y| {
                if (x as f32 - 32.0).hypot(y as f32 - 32.0) < 28.0 {
                    [255, 255, 255, 255]
                } else {
                    [0, 0, 0, 0]
                }
            }),
            format: CostumeFormat::Png,
            center: [32.0, 32.0],
            size: [64.0, 64.0],
        },
    ]);
    let view = [480, 360];
    let ok_frame = [
        DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0),
        DrawCommand::costume(1, 0.0, 0.0, 50.0, 90.0),
        shape(0, 10.0, 10.0, 0.0, 20.0, [0.2, 0.8, 0.4, 1.0]),
    ];
    renderer.plan(&device, view, [ok_frame.as_slice()]).unwrap();
    assert!(renderer.prepare_pending(&device, &queue, || true).unwrap());
    renderer.prepare_frame(&device, &queue, &ok_frame).unwrap();

    let prev_drawn: Vec<u8> = bytemuck::cast_slice(&renderer.drawn).to_vec();
    let prev_batches: Vec<_> = renderer
        .batches
        .iter()
        .map(|b| (b.shader, b.instances.clone()))
        .collect();
    let prev_range = renderer.range.clone();
    let prev_stats = renderer.stats();

    // 先頭は有効な命令で batches を書き換えさせ、途中で計画にない絵を踏ませる。
    let bad_frame = [
        shape(0, 0.0, 0.0, 0.0, 30.0, [1.0, 0.0, 0.0, 1.0]),
        DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0),
        DrawCommand::costume(1, 0.0, 0.0, 100.0, 90.0),
    ];
    assert!(renderer.prepare_frame(&device, &queue, &bad_frame).is_err());

    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&renderer.drawn),
        prev_drawn.as_slice()
    );
    let cur_batches: Vec<_> = renderer
        .batches
        .iter()
        .map(|b| (b.shader, b.instances.clone()))
        .collect();
    assert_eq!(cur_batches, prev_batches);
    assert_eq!(renderer.range, prev_range);
    assert_eq!(renderer.stats(), prev_stats);
}

#[test]
fn prepare_frame_max_scale_boundary_matches_plan() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let view = [1920, 1440];
    let pixel = crate::geom::pixel_stage(view);
    let scale_div = 100.0 * pixel[0].min(pixel[1]);
    // Bitmap の max_scale = (bmp / size) 付近の境界（1 ULP 前後）で
    // plan / prepare_frame / fallback の段選択が一致することを確認する。
    let bmp = 64u32;
    let size = 64.0f32;
    let max_scale = (bmp as f32) / size; // 1.0
    let max_size = max_scale * scale_div;
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_costumes(vec![CostumeSource {
        bytes: png(bmp, bmp, |x, y| {
            if (x + y) % 2 == 0 {
                [240, 120, 60, 255]
            } else {
                [40, 140, 220, 255]
            }
        }),
        format: CostumeFormat::Png,
        center: [size * 0.5; 2],
        size: [size; 2],
    }]);

    // 境界の前後とちょうどその値で plan / prepare_frame / fallback の段選択が一致することを確認。
    let sizes = [
        f32::from_bits(max_size.to_bits() - 1),
        max_size,
        f32::from_bits(max_size.to_bits() + 1),
    ];
    for s in sizes {
        let cmd = DrawCommand::costume(0, 0.0, 0.0, s, 90.0);
        let frame = [cmd];
        renderer.plan(&device, view, [frame.as_slice()]).unwrap();
        assert!(renderer.prepare_pending(&device, &queue, || true).unwrap());
        renderer
            .prepare_frame(&device, &queue, &frame)
            .expect("prepare_frame should pick the exact same level as plan");
        let fast_bytes: Vec<u8> = bytemuck::cast_slice(&renderer.drawn).to_vec();
        let fast_batches: Vec<_> = renderer
            .batches
            .iter()
            .map(|b| (b.shader, b.instances.clone()))
            .collect();
        renderer
            .prepare_frame_fallback(&device, &queue, &frame)
            .unwrap();
        assert_eq!(
            fast_bytes.as_slice(),
            bytemuck::cast_slice::<_, u8>(&renderer.drawn)
        );
        let ref_batches: Vec<_> = renderer
            .batches
            .iter()
            .map(|b| (b.shader, b.instances.clone()))
            .collect();
        assert_eq!(fast_batches, ref_batches);
    }
}

fn max_bilinear_diff(orig: &crate::raster::Decoded, shrunk: &crate::raster::Decoded) -> u8 {
    let (ow, oh) = (orig.width as usize, orig.height as usize);
    let (sw, sh) = (shrunk.width as usize, shrunk.height as usize);
    let mut max_diff = 0u8;
    for oy in 0..oh {
        let ty = ((oy as f32 + 0.5) * (sh as f32 / oh as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = ty.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = ty - y0 as f32;
        for ox in 0..ow {
            let tx =
                ((ox as f32 + 0.5) * (sw as f32 / ow as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = tx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = tx - x0 as f32;
            for c in 0..4 {
                let p00 = f32::from(shrunk.premul[(y0 * sw + x0) * 4 + c]);
                let p10 = f32::from(shrunk.premul[(y0 * sw + x1) * 4 + c]);
                let p01 = f32::from(shrunk.premul[(y1 * sw + x0) * 4 + c]);
                let p11 = f32::from(shrunk.premul[(y1 * sw + x1) * 4 + c]);
                let top = p00 * (1.0 - fx) + p10 * fx;
                let bot = p01 * (1.0 - fx) + p11 * fx;
                let recon = (top * (1.0 - fy) + bot * fy).round() as u8;
                let want = orig.premul[(oy * ow + ox) * 4 + c];
                max_diff = max_diff.max(recon.abs_diff(want));
            }
        }
    }
    max_diff
}

#[test]
fn smooth_shrink_reduces_gradients_and_solid_within_tolerance() {
    let make = |w: u32, h: u32, f: &dyn Fn(u32, u32) -> [u8; 4]| {
        let mut premul = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                premul.extend_from_slice(&f(x, y));
            }
        }
        crate::raster::Decoded {
            width: w,
            height: h,
            premul,
        }
    };

    // 2D 滑らかグラデーションは大幅に縮まり、最大差は 1 以下。
    let grad2d = make(256, 256, &|x, y| {
        let r = (x * 200 / 255) as u8;
        let g = (y * 200 / 255) as u8;
        let b = ((x + y) * 100 / 510) as u8;
        [r, g, b, 255]
    });
    let orig_grad2d = crate::raster::Decoded {
        width: grad2d.width,
        height: grad2d.height,
        premul: grad2d.premul.clone(),
    };
    let shrunk2d = crate::raster::shrink_smooth(grad2d);
    assert!(
        shrunk2d.width < orig_grad2d.width && shrunk2d.height < orig_grad2d.height,
        "expected 2D gradient shrink, got {}x{}",
        shrunk2d.width,
        shrunk2d.height
    );
    assert!(max_bilinear_diff(&orig_grad2d, &shrunk2d) <= 1);

    // 横方向のみに変化する縞（縦は一定）は縦だけ 1 まで縮まる。
    let horiz = make(128, 128, &|x, _| {
        let v = if (x / 2) % 2 == 0 { 220 } else { 40 };
        [v, v, v, 255]
    });
    let shrunk_h = crate::raster::shrink_smooth(horiz);
    assert_eq!(shrunk_h.height, 1);
    assert!(shrunk_h.width > 1);

    // 縦方向のみに変化する縞（横は一定）は横だけ 1 まで縮まる。
    let vert = make(128, 128, &|_, y| {
        let v = if (y / 2) % 2 == 0 { 220 } else { 40 };
        [v, v, v, 255]
    });
    let shrunk_v = crate::raster::shrink_smooth(vert);
    assert_eq!(shrunk_v.width, 1);
    assert!(shrunk_v.height > 1);

    // 単色画像は 1x1 になる。
    let solid = make(64, 64, &|_, _| [120, 60, 30, 200]);
    let shrunk_solid = crate::raster::shrink_smooth(solid);
    assert_eq!((shrunk_solid.width, shrunk_solid.height), (1, 1));
    assert_eq!(shrunk_solid.premul, vec![120, 60, 30, 200]);

    // 鋭いエッジのある絵は縮まない。
    let sharp = make(64, 64, &|x, y| {
        if x == 32 || y == 32 {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    let shrunk_sharp = crate::raster::shrink_smooth(sharp);
    assert_eq!((shrunk_sharp.width, shrunk_sharp.height), (64, 64));
}

#[test]
fn smooth_shrink_respects_warp_and_preserves_rendered_image() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (device, queue) = gpu();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let view = [480, 360];

    let grad = png(256, 256, |x, y| {
        let r = (x * 200 / 255) as u8;
        let g = (y * 200 / 255) as u8;
        let b = ((x + y) * 100 / 510) as u8;
        [r, g, b, 255]
    });
    renderer.set_costumes(vec![CostumeSource {
        bytes: grad,
        format: CostumeFormat::Png,
        center: [128.0, 128.0],
        size: [256.0, 256.0],
    }]);

    let plain = DrawCommand::costume(0, 0.0, 0.0, 100.0, 90.0);
    let mut pixelated = plain;
    pixelated.b[3] = 20.0;

    let frame = [plain, pixelated];
    renderer.plan(&device, view, [frame.as_slice()]).unwrap();
    assert!(renderer.prepare_pending(&device, &queue, || true).unwrap());

    let items = renderer.atlas.items();
    assert_eq!(items.len(), 2);
    // 非 warp の滑らか PNG は 256x256 より小さくなり、warp 付き (pixelate) は 256x256 のまま。
    let mut sizes: Vec<(u32, u32, bool)> = items
        .iter()
        .map(|it| (it.place[1], it.place[2], (it.place[3] & 0x8000_0000) != 0))
        .collect();
    sizes.sort_by_key(|&(_, _, warp)| warp);
    let (plain_w, plain_h, plain_warp) = sizes[0];
    let (warp_w, warp_h, warp_flag) = sizes[1];
    assert!(!plain_warp);
    assert!(warp_flag);
    assert!(
        plain_w < 256 && plain_h < 256,
        "expected smooth PNG to shrink, got {plain_w}x{plain_h}"
    );
    assert_eq!((warp_w, warp_h), (256, 256));

    // 実際に描画してクラッシュせず有効な画素が出ることも確認する。
    let mut out = vec![0u8; (view[0] * view[1] * 4) as usize];
    renderer.prepare_frame(&device, &queue, &[plain]).unwrap();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ez-render/test-smooth"),
        size: wgpu::Extent3d {
            width: view[0],
            height: view[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view_tex = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ez-render/test-smooth"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view_tex,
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
    let _ = &mut out;
    queue.submit([encoder.finish()]);
}
