#[test]
#[ignore = "CI で変更前と変更後を同じ環境で測る"]
fn edit_frames() {
    use std::time::Instant;
    fn measure(label: &str, mut sample: impl FnMut(usize)) {
        let mut times = Vec::new();
        for i in 0..43 {
            let start = Instant::now();
            sample(i);
            if i >= 3 {
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        times.sort_by(f64::total_cmp);
        eprintln!("EDIT {label} p50={:.3} p95={:.3} ms", times[19], times[37]);
    }

    let ctx = Context::default();
    let theme = Theme::default();
    theme.install(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
    let (mut project, id) = reveal_test_project();
    let template = project.functions[0].clone();
    for i in 1..16 {
        project.functions.push(Function {
            name: format!("f{i}"),
            body: Vec::new(),
            ..template.clone()
        });
    }
    for (i, function) in project.functions.iter_mut().enumerate() {
        function.body.extend((2..=201).map(|n| ProjectBlock {
            id: BlockId(i as u32 * 201 + n),
            stmt: Stmt::Comment { text: format!("項目{n}") },
        }));
    }
    let mut editor = BlocksEditor::new(project.clone(), Some(wgpu::TextureFormat::Rgba8Unorm));
    let draw = |editor: &mut BlocksEditor| frame(&ctx, editor, &theme, screen);
    draw(&mut editor);
    let mut cold = Vec::new();
    for i in (0..16).rev() {
        let start = Instant::now();
        editor.set_section(BlockSection::Function(i));
        draw(&mut editor);
        cold.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    cold.sort_by(f64::total_cmp);
    eprintln!("EDIT 初回切替 p50={:.3} p95={:.3} ms", cold[7], cold[15]);
    measure("再切替", |i| {
        editor.set_section(BlockSection::Function((i+1)%2));
        draw(&mut editor);
    });
    editor.set_section(BlockSection::Function(0));
    draw(&mut editor);
    measure("カメラ", |i| {
        editor.editor.set_pan_zoom(vec2(0.0, -((i*5) as f32)), 0.675);
        draw(&mut editor);
    });
    measure("一文編集", |i| {
        editor.editor.update_workspace(&mut editor.runtime, |workspace| {
            workspace.blocks.get_mut("b2").unwrap().fields.get_mut("TEXT").unwrap().text = format!("変更{i}");
        });
        // 旧版の VM 通知は show の開始時に消えるため、ここで本文に反映する。
        if editor.runtime.edited {
            (editor.project, editor.workspace_to_block) = project_from_section_workspace(
                editor.editor.workspace(), &editor.project, &editor.workspace_to_block, editor.section);
        }
        draw(&mut editor);
        assert!(matches!(&editor.project.functions[0].body[1].stmt, Stmt::Comment {text} if text == &format!("変更{i}")));
    });
    let param = Builtin::Easing.param_index("start").unwrap();
    measure("範囲ドラッグ", |i| {
        assert!(set_time_range_in_blocks(&mut project.functions[0].body, id, "start", i as f64 / 4.0, 4.0));
        assert!(editor.preview_time_range(&project, id, param));
        draw(&mut editor);
    });

    // ブロック600個の1本で、真ん中より手前の塊をつかんで動かし、離すまでの時間。
    {
        let (mut drag_project, _) = reveal_test_project();
        drag_project.functions[0].body = (0..600)
            .map(|n| ProjectBlock {
                id: BlockId(1000 + n),
                stmt: Stmt::Comment {
                    text: format!("項目{n}"),
                },
            })
            .collect();
        let mut drag_editor =
            BlocksEditor::new(drag_project, Some(wgpu::TextureFormat::Rgba8Unorm));
        drag_editor.set_section(BlockSection::Function(0));
        let button = |at: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        fn drag_frame(
            ctx: &Context,
            editor: &mut BlocksEditor,
            theme: &Theme,
            screen: Rect,
            events: Vec<egui::Event>,
        ) {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = editor.show_with_theme(ui, theme);
                },
            )
            .drop_without_applying_deltas();
        }
        for _ in 0..2 {
            draw(&mut drag_editor);
        }
        drag_editor.editor.set_pan_zoom(vec2(0.0, 0.0), 0.675);
        for _ in 0..2 {
            draw(&mut drag_editor);
        }
        let target = BlockId(1100);
        let internal = drag_editor.internal_id(target);
        assert!(
            drag_editor.editor.focus_block_start(&internal),
            "対象ブロックが配置されていない"
        );
        for _ in 0..2 {
            draw(&mut drag_editor);
        }
        // 画面の下端にそろった対象を、クリックで選べる位置から探す（計測には入れない）。
        let mut grab_at = None;
        for x in (340..=560).step_by(16) {
            for y in [681.0, 695.0] {
                let at = egui::pos2(x as f32, y);
                drag_frame(
                    &ctx,
                    &mut drag_editor,
                    &theme,
                    screen,
                    vec![egui::Event::PointerMoved(at), button(at, true)],
                );
                drag_frame(
                    &ctx,
                    &mut drag_editor,
                    &theme,
                    screen,
                    vec![button(at, false)],
                );
                if drag_editor.editor.selected_block() == Some(internal.as_str()) {
                    grab_at = Some(at);
                    break;
                }
            }
            if grab_at.is_some() {
                break;
            }
        }
        let grab_at = grab_at.expect("対象ブロックをクリックで選べなかった");
        if drag_editor.editor.editing_field().is_some() {
            drag_frame(
                &ctx,
                &mut drag_editor,
                &theme,
                screen,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            for _ in 0..2 {
                draw(&mut drag_editor);
            }
        }
        let grab_start = Instant::now();
        drag_frame(
            &ctx,
            &mut drag_editor,
            &theme,
            screen,
            vec![egui::Event::PointerMoved(grab_at), button(grab_at, true)],
        );
        let moved_at = grab_at + vec2(80.0, 0.0);
        drag_frame(
            &ctx,
            &mut drag_editor,
            &theme,
            screen,
            vec![egui::Event::PointerMoved(moved_at)],
        );
        let grab_ms = grab_start.elapsed().as_secs_f64() * 1000.0;
        assert!(
            drag_editor.editor.dragging_script(),
            "ドラッグが始まらなかった"
        );
        let mut move_ms = Vec::new();
        let mut at = moved_at;
        for _ in 0..60 {
            at += vec2(2.0, 0.0);
            let start = Instant::now();
            drag_frame(
                &ctx,
                &mut drag_editor,
                &theme,
                screen,
                vec![egui::Event::PointerMoved(at)],
            );
            move_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let drop_start = Instant::now();
        drag_frame(
            &ctx,
            &mut drag_editor,
            &theme,
            screen,
            vec![button(at, false)],
        );
        let drop_ms = drop_start.elapsed().as_secs_f64() * 1000.0;
        assert!(!drag_editor.editor.dragging_script());
        assert_eq!(drag_editor.editor.selected_block(), Some(internal.as_str()));
        assert!(
            drag_editor.project().functions[0]
                .body
                .iter()
                .any(|b| b.id == target)
        );
        move_ms.sort_by(f64::total_cmp);
        eprintln!(
            "EDIT ブロックドラッグ つかむ={:.3}ms 移動p50={:.3}ms 移動p95={:.3}ms 移動最大={:.3}ms 離す={:.3}ms",
            grab_ms, move_ms[29], move_ms[56], move_ms[59], drop_ms
        );
    }

    // 引数20個の関数呼び出し300個で、真ん中より手前の塊をつかんで動かし、離すまでの時間。
    {
        let (mut drag_project, _) = reveal_test_project();
        drag_project.functions[0].name = "big".to_owned();
        drag_project.functions[0].params = (0..20).map(|i| format!("p{i}")).collect();
        drag_project.functions[0].body = vec![ProjectBlock {
            id: BlockId(9000),
            stmt: Stmt::Comment {
                text: "big".to_owned(),
            },
        }];
        drag_project.functions.push(Function {
            name: "Effects".to_owned(),
            params: Vec::new(),
            template: None,
            outputs: Vec::new(),
            locals: Vec::new(),
            body: (0..300)
                .map(|n| ProjectBlock {
                    id: BlockId(2000 + n),
                    stmt: Stmt::Call {
                        function: "big".to_owned(),
                        args: (0..20)
                            .map(|a| {
                                if a % 2 == 0 {
                                    Expr::Text {
                                        value: format!("値{n}-{a}のはんい"),
                                    }
                                } else {
                                    Expr::Num {
                                        value: f64::from(n * a),
                                    }
                                }
                            })
                            .collect(),
                        outputs: Vec::new(),
                    },
                })
                .collect(),
            role: FunctionRole::User,
        });
        let mut drag_editor =
            BlocksEditor::new(drag_project, Some(wgpu::TextureFormat::Rgba8Unorm));
        drag_editor.set_section(BlockSection::Function(1));
        let button = |at: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        fn drag_frame(
            ctx: &Context,
            editor: &mut BlocksEditor,
            theme: &Theme,
            screen: Rect,
            events: Vec<egui::Event>,
        ) {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = editor.show_with_theme(ui, theme);
                },
            )
            .drop_without_applying_deltas();
        }
        for _ in 0..2 {
            draw(&mut drag_editor);
        }
        drag_editor.editor.set_pan_zoom(vec2(0.0, 0.0), 0.675);
        for _ in 0..2 {
            draw(&mut drag_editor);
        }
        let target = BlockId(2100);
        let internal = drag_editor.internal_id(target);
        assert!(
            drag_editor.editor.focus_block_start(&internal),
            "対象ブロックが配置されていない"
        );
        for _ in 0..2 {
            draw(&mut drag_editor);
        }
        // 画面の下端にそろった対象を、クリックで選べる位置から探す（計測には入れない）。
        let mut grab_at = None;
        for x in (340..=900).step_by(24) {
            for y in [681.0, 695.0] {
                let at = egui::pos2(x as f32, y);
                drag_frame(
                    &ctx,
                    &mut drag_editor,
                    &theme,
                    screen,
                    vec![egui::Event::PointerMoved(at), button(at, true)],
                );
                drag_frame(
                    &ctx,
                    &mut drag_editor,
                    &theme,
                    screen,
                    vec![button(at, false)],
                );
                if drag_editor.editor.selected_block() == Some(internal.as_str()) {
                    grab_at = Some(at);
                    break;
                }
                if drag_editor.editor.editing_field().is_some() {
                    drag_frame(
                        &ctx,
                        &mut drag_editor,
                        &theme,
                        screen,
                        vec![egui::Event::Key {
                            key: egui::Key::Escape,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                }
            }
            if grab_at.is_some() {
                break;
            }
        }
        let grab_at = grab_at.expect("対象ブロックをクリックで選べなかった");
        if drag_editor.editor.editing_field().is_some() {
            drag_frame(
                &ctx,
                &mut drag_editor,
                &theme,
                screen,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            for _ in 0..2 {
                draw(&mut drag_editor);
            }
        }
        let grab_start = Instant::now();
        drag_frame(
            &ctx,
            &mut drag_editor,
            &theme,
            screen,
            vec![egui::Event::PointerMoved(grab_at), button(grab_at, true)],
        );
        let moved_at = grab_at + vec2(80.0, 0.0);
        drag_frame(
            &ctx,
            &mut drag_editor,
            &theme,
            screen,
            vec![egui::Event::PointerMoved(moved_at)],
        );
        let grab_ms = grab_start.elapsed().as_secs_f64() * 1000.0;
        assert!(
            drag_editor.editor.dragging_script(),
            "ドラッグが始まらなかった"
        );
        let mut move_ms = Vec::new();
        let mut at = moved_at;
        for _ in 0..60 {
            at += vec2(2.0, 0.0);
            let start = Instant::now();
            drag_frame(
                &ctx,
                &mut drag_editor,
                &theme,
                screen,
                vec![egui::Event::PointerMoved(at)],
            );
            move_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let drop_start = Instant::now();
        drag_frame(
            &ctx,
            &mut drag_editor,
            &theme,
            screen,
            vec![button(at, false)],
        );
        let drop_ms = drop_start.elapsed().as_secs_f64() * 1000.0;
        assert!(!drag_editor.editor.dragging_script());
        assert_eq!(drag_editor.editor.selected_block(), Some(internal.as_str()));
        assert!(
            drag_editor.project().functions[1]
                .body
                .iter()
                .any(|b| b.id == target)
        );
        move_ms.sort_by(f64::total_cmp);
        eprintln!(
            "EDIT ブロックドラッグ（引数20個） つかむ={:.3}ms 移動p50={:.3}ms 移動p95={:.3}ms 移動最大={:.3}ms 離す={:.3}ms",
            grab_ms, move_ms[29], move_ms[56], move_ms[59], drop_ms
        );
    }
}
