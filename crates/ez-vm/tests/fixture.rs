use std::sync::Arc;

use ez_core::{DrawCommand, DrawKind, Project};
use ez_vm::{Machine, Program};

const PROJECT_JSON: &str = include_str!("data/project.json");
const FRAMES_JSON: &str = include_str!("data/frames.json");
const FRAMES_BIN: &[u8] = include_bytes!("data/frames.bin");

fn reference_frames() -> Vec<(f64, Vec<DrawCommand>)> {
    let index: Vec<(f64, usize)> = serde_json::from_str(FRAMES_JSON).expect("frames.json");
    assert_eq!(FRAMES_BIN.len() % 64, 0);
    let mut at = 0_usize;
    let mut frames = Vec::new();
    for (seconds, count) in index {
        let mut commands = Vec::new();
        for _ in 0..count {
            commands.push(read_command(at));
            at += 64;
        }
        frames.push((seconds, commands));
    }
    assert_eq!(at, FRAMES_BIN.len());
    frames
}

fn read_command(at: usize) -> DrawCommand {
    let mut floats = [0.0_f32; 12];
    for (index, value) in floats.iter_mut().enumerate() {
        let from = at + index * 4;
        *value = f32::from_le_bytes(FRAMES_BIN[from..from + 4].try_into().unwrap());
    }
    let word = |index: usize| {
        let from = at + 48 + index * 4;
        u32::from_le_bytes(FRAMES_BIN[from..from + 4].try_into().unwrap())
    };
    DrawCommand {
        a: floats[0..4].try_into().unwrap(),
        b: floats[4..8].try_into().unwrap(),
        c: floats[8..12].try_into().unwrap(),
        kind: word(0),
        costume: word(1),
        block: word(2),
        reserved: word(3),
    }
}

fn close(got: f32, want: f32, base: f64) -> bool {
    let diff = f64::from((got - want).abs());
    diff <= base + f64::from(want.abs()) * 2e-6
}

fn tolerance(kind: u32, group: usize) -> f64 {
    // 参照値も VM の結果も f32。残る差は、丸める前の f64 の計算順だけに由来するものに限る。
    // 座標、角度、効果量は数百から数千まで大きくなるので、小さな絶対値に相対分を足す。
    // 色だけは 0..1 に正規化済みなので、絶対値だけで見る。
    match kind {
        x if x == DrawKind::Costume as u32 => {
            // a は座標と拡大率と向き、b/c は Scratch の効果量。
            2e-3
        }
        x if x == DrawKind::Tint as u32 => {
            // a はコスチュームと同じ、c は色。
            if group == 2 { 2e-6 } else { 2e-3 }
        }
        x if x == DrawKind::Line as u32 || x == DrawKind::SoftLine as u32 => {
            // a/b は端点と太さ、c は色。
            if group == 2 { 2e-6 } else { 2e-3 }
        }
        x if x == DrawKind::Arc as u32 || x == DrawKind::Shape as u32 => {
            // a/b は半径、角度、格子の周期、c は色。
            if group == 2 { 2e-6 } else { 2e-3 }
        }
        _ => 2e-3,
    }
}

fn compare_frame(seconds: f64, got: &[DrawCommand], want: &[DrawCommand]) {
    assert_eq!(got.len(), want.len(), "時刻 {seconds} の命令数が違います");
    for (index, (got, want)) in got.iter().zip(want).enumerate() {
        assert_eq!(
            got.kind, want.kind,
            "時刻 {seconds} の {index} 番目の種類が違います"
        );
        assert_eq!(
            got.costume, want.costume,
            "時刻 {seconds} の {index} 番目のコスチュームが違います"
        );
        assert_eq!(
            got.block, want.block,
            "時刻 {seconds} の {index} 番目のブロックが違います"
        );
        for (group, (got4, want4)) in [(got.a, want.a), (got.b, want.b), (got.c, want.c)]
            .into_iter()
            .enumerate()
        {
            for item in 0..4 {
                let base = tolerance(want.kind, group);
                assert!(
                    close(got4[item], want4[item], base),
                    "時刻 {seconds} の {index} 番目、{group}.{item} が違います: got={:?} want={:?} kind={} block={}",
                    got4[item],
                    want4[item],
                    want.kind,
                    want.block
                );
            }
        }
    }
}

fn check(machine: &mut Machine, seconds: f64, want: &[DrawCommand]) {
    let mut out = Vec::new();
    machine.frame(seconds, &mut out).expect("frame");
    compare_frame(seconds, &out, want);
}

#[test]
fn matches_reference_project() {
    let project = Project::from_json(PROJECT_JSON).expect("project.json");
    let program = Program::compile(&project).expect("compile");
    let mut machine = Machine::new(Arc::new(program)).expect("init");
    let frames = reference_frames();

    // frames.json の時刻は秒。順行、逆行、同じ時刻の繰り返しで、状態の戻し方も確かめる。
    for (seconds, want) in &frames {
        check(&mut machine, *seconds, want);
    }
    for (seconds, want) in frames.iter().rev() {
        check(&mut machine, *seconds, want);
    }
    let (seconds, want) = &frames[0];
    for _ in 0..3 {
        check(&mut machine, *seconds, want);
    }
}
