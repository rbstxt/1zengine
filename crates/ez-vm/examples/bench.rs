//! リリースビルドで 1 フレームの時間を出す。CI のテストには入れない。
//!
//! `cargo run -p ez-vm --release --example bench`

use std::sync::Arc;
use std::time::Instant;

use ez_core::{
    Assign, Block, BlockId, Builtin, Expr, FORMAT, Output, Place, Project, Stage, Stmt, Timeline,
    Var, VarKind,
};
use ez_vm::{Machine, Program};

fn main() {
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
    let project = Project {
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
        costumes: vec![ez_core::Costume {
            name: "dot".into(),
            file: "dot.svg".into(),
            center: [0.0, 0.0],
            size: [8.0, 8.0],
        }],
        sounds: vec![],
    };
    let program = Arc::new(Program::compile(&project).expect("計測用のプロジェクト"));
    let mut machine = Machine::new(program).expect("初期化");
    let mut out = Vec::new();
    machine.frame(0.0, &mut out).expect("準備");
    let start = Instant::now();
    let times = 20;
    for index in 0..times {
        machine
            .frame(index as f64 * 0.05, &mut out)
            .expect("フレーム");
    }
    let micros = start.elapsed().as_secs_f64() * 1.0e6 / f64::from(times);
    println!(
        "1フレーム {micros:.1} us  描画 {}  変数 {}",
        out.len(),
        out_value(&machine)
    );
}

fn out_value(machine: &Machine) -> f64 {
    match machine.value("e", None) {
        Some(ez_vm::Value::Num(value)) => value,
        _ => 0.0,
    }
}
