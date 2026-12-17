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
}
