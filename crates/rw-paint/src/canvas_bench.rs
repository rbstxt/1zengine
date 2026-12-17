#[test]
#[ignore = "manual native CPU frame benchmark"]
fn costume_canvas_frame_benchmark() {
    measure_costume_frames(false);
    measure_view_changes("empty", None);
    measure_view_changes("compact", Some("M190 130H290V230H190Z"));
    measure_view_changes("large", Some("M20 20H460V340H20Z"));
}

fn measure_costume_frames(assert_partial: bool) {
    use std::time::Instant;

    for (bitmap, mode) in [
        (false, Mode::Select),
        (false, Mode::Brush),
        (false, Mode::Eraser),
        (false, Mode::Line),
        (false, Mode::Rectangle),
        (false, Mode::Oval),
        (false, Mode::Reshape),
        (true, Mode::Brush),
        (true, Mode::Eraser),
        (true, Mode::Line),
        (true, Mode::Rectangle),
        (true, Mode::Oval),
        (true, Mode::Select),
    ] {
        for drag in [false, true] {
            if !drag && mode != Mode::Select {
                continue;
            }
            let ctx = egui::Context::default();
            let mut editor = Editor::default();
            let outer = egui::Rect::from_min_size(Pos2::ZERO, vec2(740.0, 540.0));
            let mut svg =
                String::from("<svg xmlns='http://www.w3.org/2000/svg' width='480' height='360'>");
            for y in 0..15 {
                for x in 0..20 {
                    svg.push_str(&format!(
                        "<path fill='#c14541' d='M{} {}h14v12h-14Z'/>",
                        x * 24 + 2,
                        y * 24 + 2
                    ));
                }
            }
            svg.push_str("</svg>");
            if bitmap {
                let mut doc = crate::bitmap::Bitmap::new(editor.board);
                doc.brush(&[editor.board.center()], 22.0, Some(Color32::RED), false);
                editor.document = Document::Bitmap(doc);
            } else {
                editor.document = Document::Vector(
                    vector::Vector::import(&svg, Point::new(240.0, 180.0), editor.board).unwrap(),
                );
            }
            editor.view.zoom = 2.0;
            editor.mode = mode;
            editor.invalidate();
            if mode == Mode::Reshape {
                editor.reshape_target = editor.hit_leaf(Point::new(485.0, 341.0));
                assert!(editor.reshape_target.is_some());
            }
            let theme = Theme::default();
            let origin = outer.center()
                + match (bitmap, mode) {
                    (true, _) => ScreenVec::ZERO,
                    (false, Mode::Select) => vec2(28.0, -16.0),
                    (false, Mode::Reshape) => vec2(8.0, -40.0),
                    _ => vec2(20.0, 20.0),
                };
            let mut previous_layers = Vec::new();
            let mut reused_layers = 0;
            let mut frame = |events| {
                let mut input = egui::RawInput {
                    screen_rect: Some(outer),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&input.viewport_id)
                    .unwrap()
                    .native_pixels_per_point = Some(2.0);
                let start = Instant::now();
                let output = ctx.run_ui(input, |ui| show(&mut editor, ui, outer, &theme));
                let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                let mut full = 0;
                let mut pixels = 0;
                if let Some(texture) = &editor.texture {
                    if let Some(deltas) = output.textures_delta.set.get(&texture.handle.id()) {
                        for delta in deltas {
                            pixels += delta.image.width() * delta.image.height();
                            full += usize::from(delta.image.size() == texture.pixel_size);
                        }
                    }
                }
                if !bitmap && mode == Mode::Select && drag
                    && let Some(scene) = &editor.drag_scene
                {
                    let layers: Vec<_> = scene.textures.iter().flatten().map(|tex| tex.handle.id()).collect();
                    if !layers.is_empty() && previous_layers == layers {
                        assert!(layers.iter().all(|id| !output.textures_delta.set.contains_key(id)));
                        reused_layers += 1;
                    }
                    previous_layers = layers;
                }
                output.drop_without_applying_deltas();
                let gesture = editor.gesture.as_ref().map(|gesture| &gesture.kind);
                let active = match mode {
                    Mode::Select => matches!(
                        gesture,
                        Some(GestureKind::Transform { .. } | GestureKind::Marquee { .. })
                    ),
                    Mode::Reshape => matches!(gesture, Some(GestureKind::Anchor { .. })),
                    _ => matches!(gesture, Some(GestureKind::Paint { .. })),
                };
                (elapsed, full, pixels, active)
            };
            frame(vec![]);
            frame(vec![egui::Event::PointerMoved(origin)]);
            if drag {
                frame(vec![egui::Event::PointerButton {
                    pos: origin,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            let mut timings = Vec::new();
            let mut full = 0;
            let mut pixels = 0;
            let frames = if assert_partial { 12 } else { 100 };
            for i in 0..frames {
                let p = origin + vec2(12.0 + (i % 31) as f32 * 2.0, 10.0 + i as f32 * 0.8);
                let (ms, uploads, area, active) = frame(vec![egui::Event::PointerMoved(p)]);
                assert_eq!(active, drag, "{bitmap:?} {mode:?}");
                if assert_partial {
                    assert_eq!(uploads, 0, "{bitmap:?} {mode:?}");
                    assert!(
                        area < 256 * 256,
                        "{bitmap:?} {mode:?}: uploaded {area} pixels"
                    );
                }
                timings.push(ms);
                full += uploads;
                pixels += area;
            }
            if assert_partial {
                if !bitmap && mode == Mode::Select && drag {
                    assert!(reused_layers > 0);
                }
                continue;
            }
            timings.sort_by(f64::total_cmp);
            eprintln!(
                "{bitmap:?} {mode:?} drag={drag}: p50 {:.3} ms, p95 {:.3} ms, full {full}, pixels {pixels}",
                timings[49], timings[94]
            );
        }
    }
}

fn measure_view_changes(fixture: &str, path: Option<&str>) {
    use std::time::Instant;

    for zoom in [false, true] {
        let ctx = egui::Context::default();
        let mut editor = Editor::default();
        let outer = egui::Rect::from_min_size(Pos2::ZERO, vec2(740.0, 540.0));
        if let Some(path) = path {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='480' height='360'><path fill='#c14541' d='{path}'/></svg>"
            );
            editor.document = Document::Vector(
                vector::Vector::import(&svg, Point::new(240.0, 180.0), editor.board).unwrap(),
            );
        }
        editor.view.zoom = 2.0;
        editor.invalidate();
        let theme = Theme::default();
        let mut frame = |events| {
            let mut input = egui::RawInput {
                screen_rect: Some(outer),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&input.viewport_id)
                .unwrap()
                .native_pixels_per_point = Some(2.0);
            let start = Instant::now();
            let output = ctx.run_ui(input, |ui| show(&mut editor, ui, outer, &theme));
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let pixels: usize = output
                .textures_delta
                .set
                .values()
                .flatten()
                .map(|delta| delta.image.width() * delta.image.height())
                .sum();
            output.drop_without_applying_deltas();
            (ms, pixels, editor.view.zoom, editor.view.center)
        };
        frame(vec![]);
        let center = outer.center();
        let (_, _, start_zoom, start_center) = frame(vec![egui::Event::PointerMoved(center)]);
        if !zoom {
            frame(vec![egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Middle,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        let mut timings = Vec::new();
        let mut total_pixels = 0;
        for i in 0..100 {
            let event = if zoom {
                egui::Event::Zoom(if i % 2 == 0 { 1.02 } else { 0.98 })
            } else {
                egui::Event::PointerMoved(center + vec2(0.73 * (i + 1) as f32, 0.2 * i as f32))
            };
            let (ms, pixels, view_zoom, view_center) = frame(vec![event]);
            if zoom {
                assert_ne!(view_zoom, start_zoom);
            } else {
                assert_ne!(view_center, start_center);
            }
            timings.push(ms);
            total_pixels += pixels;
        }
        timings.sort_by(f64::total_cmp);
        eprintln!(
            "{} fixture={fixture}: p50 {:.3} ms, p95 {:.3} ms, total texture pixels {total_pixels}",
            if zoom { "Zoom" } else { "Pan" },
            timings[49],
            timings[94]
        );
    }
}
