//! リリースビルドで初期化と 1 フレームの時間を出す。CI のテストには入れない。
//!
//! `cargo run -p ez-vm --release --example bench`

use std::sync::Arc;
use std::time::Instant;

use ez_core::{
    Assign, Block, BlockId, Builtin, Expr, FORMAT, Output, Place, Project, Stage, Stmt, Timeline,
    Var, VarKind,
};
use ez_vm::{Machine, Program};

const FIXTURE_JSON: &str = include_str!("../tests/data/project.json");

fn main() {
    let synthetic = synthetic_project();
    measure("synthetic", &synthetic);

    let fixture = Project::from_json(FIXTURE_JSON).expect("fixture project");
    measure("fixture", &fixture);
}

fn measure(name: &str, project: &Project) {
    let compile_start = Instant::now();
    let compile_times = 20;
    let mut program = None;
    for _ in 0..compile_times {
        program = Some(Arc::new(
            Program::compile(project).expect("計測用のプロジェクト"),
        ));
    }
    let compile_ms = compile_start.elapsed().as_secs_f64() * 1.0e3 / f64::from(compile_times);
    let program = program.expect("コンパイル");

    let mut init_ms = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        let machine = Machine::new(Arc::clone(&program)).expect("初期化");
        init_ms.push(start.elapsed().as_secs_f64() * 1.0e3);
        drop(machine);
    }

    let mut machine = Machine::new(program).expect("初期化");
    let mut out = Vec::new();
    #[cfg(feature = "op-counts")]
    {
        let init_total: u64 = machine.op_counts().values().sum();
        println!("{name} init_op_total={init_total}");
        machine.clear_op_counts();
    }
    machine.frame(0.0, &mut out).expect("準備");
    let times = 120;
    #[cfg(feature = "op-counts")]
    {
        machine.clear_op_counts();
        for index in 0..times {
            machine
                .frame(index as f64 * 0.05, &mut out)
                .expect("命令数用のフレーム");
        }
        let total: u64 = machine.op_counts().values().sum();
        let average = total as f64 / times as f64;
        let mut entries: Vec<_> = machine.op_counts().iter().collect();
        entries.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        let top = entries
            .iter()
            .take(24)
            .map(|(name, count)| format!("{name}:{}", **count as f64 / times as f64))
            .collect::<Vec<_>>()
            .join(",");
        println!("{name} frame_op_avg={average:.1} frame_op_top={top}");
        let hotspots = machine
            .op_hotspots(24)
            .into_iter()
            .map(|item| {
                let mut parts = item.rsplitn(2, ':');
                let count =
                    parts.next().unwrap_or("0").parse::<f64>().unwrap_or(0.0) / times as f64;
                let place = parts.next().unwrap_or("");
                format!("{place}:{count:.2}")
            })
            .collect::<Vec<_>>()
            .join(",");
        println!("{name} frame_ip_top={hotspots}");
        machine.clear_op_counts();
    }
    let mut frames = Vec::with_capacity(times);
    let mut draws = 0_usize;
    for index in 0..times {
        let seconds = index as f64 * 0.05;
        let start = Instant::now();
        machine.frame(seconds, &mut out).expect("フレーム");
        frames.push(start.elapsed().as_secs_f64() * 1.0e6);
        draws += out.len();
    }
    let average = frames.iter().sum::<f64>() / frames.len() as f64;
    frames.sort_by(f64::total_cmp);
    let p95 = frames[((frames.len() - 1) as f64 * 0.95) as usize];
    init_ms.sort_by(f64::total_cmp);
    let init_mid = init_ms[init_ms.len() / 2];
    println!(
        "{name} compile_ms={compile_ms:.3} init_ms={init_mid:.3} frame_us_avg={average:.1} frame_us_p95={p95:.1} draws_avg={:.1} value={}",
        draws as f64 / times as f64,
        out_value(&machine),
    );
    println!("{name} diagnostics={}", machine.diagnostics().len());
    for diagnostic in machine.diagnostics().iter().take(3) {
        println!("{name} diagnostic={}", diagnostic.message);
    }
}

fn synthetic_project() -> Project {
    let frame = vec![
        Block {
            id: BlockId(1),
            stmt: Stmt::Assign {
                to: Place {
                    var: "i".into(),
                    index: None,
                },
                how: Assign::Set,
                value: Expr::Num { value: 0.0 },
            },
        },
        Block {
            id: BlockId(2),
            stmt: Stmt::Repeat {
                times: Expr::Num { value: 300.0 },
                body: vec![
                    Block {
                        id: BlockId(3),
                        stmt: Stmt::Assign {
                            to: Place {
                                var: "i".into(),
                                index: None,
                            },
                            how: Assign::Add,
                            value: Expr::Num { value: 1.0 },
                        },
                    },
                    Block {
                        id: BlockId(4),
                        stmt: Stmt::Builtin {
                            builtin: Builtin::Queue,
                            args: vec![
                                Some(Expr::Read {
                                    place: Place {
                                        var: "i".into(),
                                        index: None,
                                    },
                                }),
                                Some(Expr::Read {
                                    place: Place {
                                        var: "i".into(),
                                        index: None,
                                    },
                                }),
                                Some(Expr::Num { value: 90.0 }),
                                Some(Expr::Num { value: 80.0 }),
                                Some(Expr::Text {
                                    value: "dot".into(),
                                }),
                                Some(Expr::Num { value: 1.0 }),
                            ],
                            outputs: vec![],
                        },
                    },
                    Block {
                        id: BlockId(5),
                        stmt: Stmt::Builtin {
                            builtin: Builtin::Easing,
                            args: vec![
                                Some(Expr::Text { value: "In".into() }),
                                Some(Expr::Num { value: 0.0 }),
                                Some(Expr::Num { value: 1.0 }),
                                Some(Expr::Num { value: 0.0 }),
                                Some(Expr::Read {
                                    place: Place {
                                        var: "i".into(),
                                        index: None,
                                    },
                                }),
                                Some(Expr::Num { value: 0.0 }),
                                Some(Expr::Num { value: 2.0 }),
                                Some(Expr::Num { value: 1.0 }),
                            ],
                            outputs: vec![Output {
                                to: Place {
                                    var: "e".into(),
                                    index: None,
                                },
                                how: Assign::Set,
                            }],
                        },
                    },
                ],
            },
        },
    ];
    Project {
        format: FORMAT,
        name: "bench".into(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 30.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 64.0,
            music: None,
            sync: vec![],
            sections: vec![],
            lyrics: vec![],
        },
        vars: vec![
            Var {
                name: "i".into(),
                kind: VarKind::Scalar,
            },
            Var {
                name: "e".into(),
                kind: VarKind::Scalar,
            },
        ],
        functions: vec![],
        init: vec![],
        frame,
        // 計測CIはこの例をmain側へ写して動かす。`group` の有無に左右されないようJSONから作る。
        costumes: vec![
            serde_json::from_value(serde_json::json!({
                "name": "dot",
                "file": "dot.svg",
                "center": [0.0, 0.0],
                "size": [8.0, 8.0],
            }))
            .unwrap(),
        ],
        sounds: vec![],
    }
}

fn out_value(machine: &Machine) -> f64 {
    match machine.value("e", None) {
        Some(ez_vm::Value::Num(value)) => value,
        _ => 0.0,
    }
}
