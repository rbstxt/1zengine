//! テスト用の小さなプロジェクトを作り、素直な解釈の結果と一緒に書き出す。
//!
//! CI で `.sb3` を TurboWarp の VM に読ませ、ペンのスタンプを比べるために使う。

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ez_core::builtin::CAMERA_VARS;
use ez_core::cast;
use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Costume, Expr, Function, Lyric, MathOp,
    Output, Place, Project, Section, Stage, Stmt, Timeline, Var, VarKind,
};
use ez_file::EzFile;
use serde::Serialize;

fn num(v: f64) -> Expr {
    Expr::Num { value: v }
}
fn txt(s: &str) -> Expr {
    Expr::Text {
        value: s.to_owned(),
    }
}
fn boolean(v: bool) -> Expr {
    Expr::Bool { value: v }
}
fn read(name: &str) -> Expr {
    Expr::Read {
        place: Place {
            var: name.to_owned(),
            index: None,
        },
    }
}
fn arg(name: &str) -> Expr {
    Expr::Arg {
        name: name.to_owned(),
    }
}
fn read_idx(name: &str, index: Expr) -> Expr {
    Expr::Read {
        place: Place {
            var: name.to_owned(),
            index: Some(Box::new(index)),
        },
    }
}
fn bin(op: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind: op,
        a: Box::new(a),
        b: Box::new(b),
    }
}
fn blk(id: u32, stmt: Stmt) -> Block {
    Block {
        id: BlockId(id),
        stmt,
    }
}
fn out(name: &str, how: Assign) -> Output {
    Output {
        to: Place {
            var: name.to_owned(),
            index: None,
        },
        how,
    }
}
fn out_idx(name: &str, index: f64, how: Assign) -> Output {
    Output {
        to: Place {
            var: name.to_owned(),
            index: Some(Box::new(num(index))),
        },
        how,
    }
}
fn builtin(id: u32, b: Builtin, args: Vec<Option<Expr>>, outputs: Vec<Output>) -> Block {
    blk(
        id,
        Stmt::Builtin {
            builtin: b,
            args,
            outputs,
        },
    )
}
#[allow(clippy::too_many_arguments)]
fn queue(
    id: u32,
    x: Expr,
    y: Expr,
    dir: Expr,
    size: Expr,
    costume: Expr,
    no_cam: bool,
    no_color: bool,
) -> Block {
    builtin(
        id,
        Builtin::Queue,
        vec![
            Some(x),
            Some(y),
            Some(dir),
            Some(size),
            Some(costume),
            Some(boolean(no_cam)),
            Some(boolean(no_color)),
        ],
        Vec::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn line_expr(
    id: u32,
    x1: Expr,
    y1: Expr,
    x2: Expr,
    y2: Expr,
    width: Expr,
    weighted: bool,
    shadow: bool,
    no_cam: bool,
) -> Block {
    builtin(
        id,
        Builtin::Line,
        vec![
            Some(x1),
            Some(y1),
            Some(x2),
            Some(y2),
            Some(width),
            Some(num(20.0)),
            Some(num(80.0)),
            Some(num(90.0)),
            Some(num(0.0)),
            Some(boolean(weighted)),
            Some(boolean(shadow)),
            Some(boolean(no_cam)),
        ],
        Vec::new(),
    )
}

fn base_project(name: &str, vars: Vec<Var>) -> Project {
    let mut all_vars = vars;
    for (n, _) in CAMERA_VARS {
        if !all_vars.iter().any(|v| v.name == *n) {
            all_vars.push(Var {
                name: (*n).to_owned(),
                kind: VarKind::Scalar,
            });
        }
    }
    Project {
        format: ez_core::FORMAT,
        name: name.to_owned(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 30.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 1.0,
            music: None,
            sync: Vec::new(),
            sections: Vec::new(),
            lyrics: Vec::new(),
        },
        vars: all_vars,
        functions: Vec::new(),
        init: Vec::new(),
        frame: Vec::new(),
        costumes: vec![
            Costume {
                group: None,
                name: "Red".to_owned(),
                file: "red.svg".to_owned(),
                center: [50.0, 50.0],
                size: [100.0, 100.0],
            },
            Costume {
                group: None,
                name: "Blue".to_owned(),
                file: "blue.svg".to_owned(),
                center: [50.0, 50.0],
                size: [100.0, 100.0],
            },
        ],
        sounds: Vec::new(),
    }
}

fn scalar(name: &str) -> Var {
    Var {
        name: name.to_owned(),
        kind: VarKind::Scalar,
    }
}

fn queue_case() -> Project {
    let mut project = base_project("queue", vec![scalar("a")]);
    project.timeline.sections = vec![Section {
        name: "A".to_owned(),
        start: 0.0,
        end: 0.5,
        fps: Some(10.0),
    }];
    project.frame = vec![
        builtin(
            1,
            Builtin::Effect,
            vec![
                Some(num(10.0)),
                Some(num(5.0)),
                Some(num(20.0)),
                Some(num(3.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
            ],
            Vec::new(),
        ),
        builtin(
            2,
            Builtin::Easing,
            vec![
                Some(txt("InOut")),
                Some(num(0.0)),
                Some(num(1.0)),
                Some(num(0.0)),
                Some(num(100.0)),
                None,
                Some(num(3.0)),
                None,
            ],
            vec![out("a", Assign::Set)],
        ),
        queue(
            3,
            read("a"),
            num(10.0),
            num(45.0),
            num(150.0),
            txt("Red"),
            false,
            false,
        ),
        builtin(
            4,
            Builtin::Cbg,
            vec![Some(num(0.0)), Some(num(-10.0)), Some(num(30.0))],
            Vec::new(),
        ),
        queue(
            5,
            num(0.0),
            num(-20.0),
            num(90.0),
            num(80.0),
            txt("Blue"),
            true,
            false,
        ),
        builtin(
            6,
            Builtin::HsvaQueue,
            vec![
                Some(num(20.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(70.0)),
                Some(txt("Red")),
                Some(boolean(false)),
                Some(boolean(false)),
                Some(num(30.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(20.0)),
            ],
            Vec::new(),
        ),
        builtin(
            7,
            Builtin::Easing,
            vec![
                Some(txt("Out")),
                Some(num(0.0)),
                Some(num(0.5)),
                Some(num(0.0)),
                Some(num(50.0)),
                None,
                Some(num(2.0)),
                None,
            ],
            vec![out("camera.x", Assign::Set)],
        ),
        queue(
            8,
            num(0.0),
            num(0.0),
            num(90.0),
            num(60.0),
            txt("Red"),
            false,
            false,
        ),
    ];
    project
}

fn shapes_case() -> Project {
    let mut project = base_project("shapes", vec![]);
    project.frame = vec![
        builtin(
            1,
            Builtin::Line,
            vec![
                Some(num(-100.0)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(20.0)),
                Some(num(6.0)),
                Some(num(120.0)),
                Some(num(70.0)),
                Some(num(80.0)),
                Some(num(10.0)),
                Some(boolean(false)),
                Some(boolean(false)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            2,
            Builtin::Line,
            vec![
                Some(num(0.0)),
                Some(num(-50.0)),
                Some(num(80.0)),
                Some(num(50.0)),
                Some(num(10.0)),
                Some(num(200.0)),
                Some(num(60.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(true)),
                Some(boolean(false)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            3,
            Builtin::Line,
            vec![
                Some(num(-50.0)),
                Some(num(-80.0)),
                Some(num(50.0)),
                Some(num(80.0)),
                Some(num(4.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(boolean(false)),
                Some(boolean(true)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            4,
            Builtin::Arc,
            vec![
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(30.0)),
                Some(num(200.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(10.0)),
                Some(num(90.0)),
                Some(num(70.0)),
                Some(num(15.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            5,
            Builtin::Arc,
            vec![
                Some(num(50.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(num(60.0)),
                Some(num(250.0)),
                Some(num(50.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            6,
            Builtin::Shape,
            vec![
                Some(txt("Rect")),
                Some(num(-80.0)),
                Some(num(50.0)),
                Some(num(20.0)),
                Some(num(70.0)),
                Some(num(30.0)),
                Some(num(300.0)),
                Some(num(80.0)),
                Some(num(60.0)),
                Some(num(25.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            7,
            Builtin::Shape,
            vec![
                Some(txt("StarA")),
                Some(num(80.0)),
                Some(num(-60.0)),
                Some(num(0.0)),
                Some(num(50.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
    ];
    project
}

fn math_case() -> Project {
    let mut project = base_project(
        "math",
        vec![
            scalar("x"),
            scalar("y"),
            scalar("d1"),
            scalar("d2"),
            scalar("c1"),
            scalar("bx"),
            scalar("by"),
            scalar("cnt"),
            scalar("idx"),
            Var {
                name: "arr".to_owned(),
                kind: VarKind::Array { len: 3 },
            },
            Var {
                name: "dyn".to_owned(),
                kind: VarKind::Array { len: 5 },
            },
            Var {
                name: "batcharr".to_owned(),
                kind: VarKind::Array { len: 4 },
            },
            Var {
                name: "lst".to_owned(),
                kind: VarKind::List,
            },
        ],
    );
    project.init = vec![blk(
        1,
        Stmt::Assign {
            to: Place {
                var: "cnt".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: num(0.0),
        },
    )];
    project.frame = vec![
        blk(
            1,
            Stmt::Assign {
                to: Place {
                    var: "idx".to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: num(2.0),
            },
        ),
        blk(
            2,
            Stmt::Assign {
                to: Place {
                    var: "dyn".to_owned(),
                    index: Some(Box::new(read("idx"))),
                },
                how: Assign::Set,
                value: num(42.0),
            },
        ),
        blk(
            3,
            Stmt::Assign {
                to: Place {
                    var: "arr".to_owned(),
                    index: Some(Box::new(num(2.0))),
                },
                how: Assign::Set,
                value: num(7.0),
            },
        ),
        blk(
            4,
            Stmt::Assign {
                to: Place {
                    var: "arr".to_owned(),
                    index: Some(Box::new(num(3.0))),
                },
                how: Assign::Set,
                value: read_idx("dyn", read("idx")),
            },
        ),
        blk(
            5,
            Stmt::Push {
                list: "lst".to_owned(),
                value: num(10.0),
            },
        ),
        blk(
            6,
            Stmt::Push {
                list: "lst".to_owned(),
                value: num(20.0),
            },
        ),
        builtin(
            7,
            Builtin::Rotate,
            vec![
                Some(num(10.0)),
                Some(num(20.0)),
                Some(num(30.0)),
                Some(num(2.0)),
            ],
            vec![out("x", Assign::Set), out("y", Assign::Set)],
        ),
        queue(
            8,
            read("x"),
            read("y"),
            num(90.0),
            num(100.0),
            txt("Red"),
            false,
            false,
        ),
        builtin(
            9,
            Builtin::Distance,
            vec![
                Some(num(0.0)),
                Some(num(0.0)),
                Some(read("x")),
                Some(read("y")),
            ],
            vec![out("d1", Assign::Set)],
        ),
        builtin(
            10,
            Builtin::Direction,
            vec![
                Some(num(0.0)),
                Some(num(0.0)),
                Some(read("x")),
                Some(read("y")),
            ],
            vec![out("d2", Assign::Set)],
        ),
        builtin(
            11,
            Builtin::Clamp,
            vec![Some(read("d1")), Some(num(0.0)), Some(num(50.0))],
            vec![out("c1", Assign::Set)],
        ),
        queue(
            12,
            num(0.0),
            num(0.0),
            read("d2"),
            read("c1"),
            txt("Blue"),
            false,
            false,
        ),
        builtin(
            13,
            Builtin::BatchEasing,
            vec![
                Some(num(3.0)),
                Some(txt("In")),
                Some(num(0.0)),
                Some(num(1.0)),
                Some(num(0.0)),
                Some(num(10.0)),
                Some(num(0.0)),
                Some(num(0.1)),
                Some(num(2.0)),
                None,
                Some(txt("forward")),
                None,
            ],
            vec![out_idx("batcharr", 1.0, Assign::Set)],
        ),
        queue(
            14,
            read_idx("batcharr", num(2.0)),
            num(50.0),
            num(90.0),
            num(100.0),
            txt("Red"),
            false,
            false,
        ),
        builtin(
            15,
            Builtin::Bezier,
            vec![Some(txt("0,0,50,80,100,0,")), Some(num(0.25))],
            vec![out("bx", Assign::Set), out("by", Assign::Set)],
        ),
        queue(
            16,
            read("bx"),
            read("by"),
            num(90.0),
            num(80.0),
            txt("Blue"),
            false,
            false,
        ),
        blk(
            17,
            Stmt::Repeat {
                times: num(3.0),
                body: vec![
                    blk(
                        18,
                        Stmt::Assign {
                            to: Place {
                                var: "cnt".to_owned(),
                                index: None,
                            },
                            how: Assign::Add,
                            value: num(1.0),
                        },
                    ),
                    queue(
                        19,
                        bin(BinaryOp::Mul, read("cnt"), num(10.0)),
                        num(0.0),
                        num(90.0),
                        num(50.0),
                        txt("Red"),
                        false,
                        false,
                    ),
                ],
            },
        ),
        queue(
            20,
            bin(
                BinaryOp::Add,
                read_idx("arr", num(2.0)),
                Expr::ListLength {
                    list: "lst".to_owned(),
                },
            ),
            num(-30.0),
            num(90.0),
            num(40.0),
            txt("Red"),
            false,
            false,
        ),
    ];
    project
}

fn funcs_case() -> Project {
    let mut project = base_project("funcs", vec![scalar("g"), scalar("cnt")]);
    project.timeline.lyrics = vec![
        Lyric {
            beat: 0.2,
            costume: "Red".to_owned(),
        },
        Lyric {
            beat: 0.6,
            costume: "Blue".to_owned(),
        },
    ];
    project.init = vec![blk(
        1,
        Stmt::Assign {
            to: Place {
                var: "cnt".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: num(0.0),
        },
    )];
    project.functions = vec![Function {
        name: "stamp".to_owned(),
        params: vec!["xx".to_owned(), "yy".to_owned(), "costume".to_owned()],
        template: None,
        outputs: vec!["result".to_owned()],
        locals: vec!["tmp".to_owned()],
        body: vec![
            blk(
                1,
                Stmt::Assign {
                    to: Place {
                        var: "tmp".to_owned(),
                        index: None,
                    },
                    how: Assign::Set,
                    value: bin(
                        BinaryOp::Mul,
                        Expr::Arg {
                            name: "xx".to_owned(),
                        },
                        num(2.0),
                    ),
                },
            ),
            blk(
                2,
                Stmt::Assign {
                    to: Place {
                        var: "xx".to_owned(),
                        index: None,
                    },
                    how: Assign::Add,
                    value: num(5.0),
                },
            ),
            builtin(
                3,
                Builtin::Queue,
                vec![
                    Some(read("tmp")),
                    Some(Expr::Arg {
                        name: "yy".to_owned(),
                    }),
                    Some(num(90.0)),
                    Some(num(100.0)),
                    Some(Expr::Arg {
                        name: "costume".to_owned(),
                    }),
                    Some(boolean(false)),
                    Some(boolean(false)),
                ],
                Vec::new(),
            ),
            blk(
                4,
                Stmt::Assign {
                    to: Place {
                        var: "result".to_owned(),
                        index: None,
                    },
                    how: Assign::Set,
                    value: read("tmp"),
                },
            ),
        ],
        role: Default::default(),
    }];
    project.frame = vec![
        builtin(
            1,
            Builtin::Effect,
            vec![
                Some(num(20.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
            ],
            Vec::new(),
        ),
        blk(
            2,
            Stmt::Call {
                function: "stamp".to_owned(),
                args: vec![num(21.0), num(10.0), txt("Red")],
                outputs: vec![out("g", Assign::Set)],
            },
        ),
        queue(
            3,
            read("g"),
            num(0.0),
            num(90.0),
            bin(
                BinaryOp::Add,
                bin(
                    BinaryOp::Mul,
                    Expr::Clock {
                        clock: Clock::Lyric,
                    },
                    num(40.0),
                ),
                num(60.0),
            ),
            txt("Blue"),
            false,
            false,
        ),
        blk(
            4,
            Stmt::RepeatUntil {
                cond: bin(BinaryOp::Gt, read("cnt"), num(2.0)),
                body: vec![
                    blk(
                        5,
                        Stmt::Assign {
                            to: Place {
                                var: "cnt".to_owned(),
                                index: None,
                            },
                            how: Assign::Add,
                            value: num(1.0),
                        },
                    ),
                    queue(
                        6,
                        bin(BinaryOp::Mul, read("cnt"), num(20.0)),
                        num(-10.0),
                        num(90.0),
                        num(50.0),
                        txt("Red"),
                        false,
                        false,
                    ),
                ],
            },
        ),
    ];
    project
}

fn shock_case() -> Project {
    let mut project = base_project("shock", vec![]);
    let shock = |id: u32,
                 shape: &str,
                 x: f64,
                 y: f64,
                 dir: f64,
                 size: f64,
                 h: f64,
                 s: f64,
                 v: f64,
                 a: f64,
                 no_shadow: bool,
                 sw: f64|
     -> Block {
        builtin(
            id,
            Builtin::Shockwave,
            vec![
                Some(txt(shape)),
                Some(num(0.0)),
                Some(num(1.0)),
                Some(num(x)),
                Some(num(y)),
                Some(num(dir)),
                Some(num(size)),
                Some(num(0.0)),
                Some(num(h)),
                Some(num(s)),
                Some(num(v)),
                Some(num(a)),
                Some(boolean(no_shadow)),
                Some(num(sw)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        )
    };
    project.frame = vec![
        shock(
            1, "Circle", 0.0, 0.0, 90.0, 100.0, 10.0, 90.0, 70.0, 0.0, false, 0.0,
        ),
        shock(
            2, "Rect", -50.0, 20.0, 30.0, 80.0, 200.0, 80.0, 80.0, 10.0, true, 5.0,
        ),
        shock(
            3, "RB", 60.0, -30.0, 0.0, 90.0, 0.0, 0.0, 100.0, 0.0, false, 0.0,
        ),
        shock(
            4, "Quarter", 30.0, 40.0, 45.0, 70.0, 300.0, 60.0, 90.0, 20.0, true, 0.0,
        ),
    ];
    project
}

fn assign(id: u32, name: &str, how: Assign, value: Expr) -> Block {
    blk(
        id,
        Stmt::Assign {
            to: Place {
                var: name.to_owned(),
                index: None,
            },
            how,
            value,
        },
    )
}

fn assign_idx(id: u32, name: &str, index: Expr, how: Assign, value: Expr) -> Block {
    blk(
        id,
        Stmt::Assign {
            to: Place {
                var: name.to_owned(),
                index: Some(Box::new(index)),
            },
            how,
            value,
        },
    )
}

fn if_block(id: u32, cond: Expr, then: Vec<Block>) -> Block {
    blk(
        id,
        Stmt::If {
            cond,
            then,
            otherwise: Vec::new(),
        },
    )
}

fn reset_case() -> Project {
    let mut project = base_project(
        "reset",
        vec![
            scalar("n"),
            scalar("z"),
            Var {
                name: "lst".to_owned(),
                kind: VarKind::List,
            },
            Var {
                name: "cls".to_owned(),
                kind: VarKind::List,
            },
        ],
    );
    project.functions = vec![Function {
        name: "empty_output".to_owned(),
        params: Vec::new(),
        template: None,
        outputs: vec!["result".to_owned()],
        locals: Vec::new(),
        body: Vec::new(),
        role: Default::default(),
    }];
    project.init = vec![
        assign(1, "n", Assign::Set, num(5.0)),
        blk(
            2,
            Stmt::Push {
                list: "lst".to_owned(),
                value: num(5.0),
            },
        ),
        blk(
            5,
            Stmt::Push {
                list: "cls".to_owned(),
                value: num(4.0),
            },
        ),
        assign(3, "camera.x", Assign::Set, num(10.0)),
        assign(4, "hue", Assign::Set, num(10.0)),
    ];
    project.frame = vec![
        assign(1, "n", Assign::Add, num(1.0)),
        assign_idx(2, "lst", num(1.0), Assign::Add, num(1.0)),
        assign_idx(15, "lst", num(1.0), Assign::Add, num(1.0)),
        assign(3, "camera.x", Assign::Add, num(1.0)),
        assign(4, "hue", Assign::Add, num(1.0)),
        assign(5, "z", Assign::Set, num(7.0)),
        assign_idx(16, "cls", num(1.0), Assign::Add, num(2.0)),
        blk(
            6,
            Stmt::Call {
                function: "empty_output".to_owned(),
                args: Vec::new(),
                outputs: vec![out("z", Assign::Set)],
            },
        ),
        queue(
            7,
            bin(
                BinaryOp::Add,
                bin(
                    BinaryOp::Add,
                    bin(BinaryOp::Mul, read("n"), num(10.0)),
                    bin(BinaryOp::Mul, read_idx("lst", num(1.0)), num(2.0)),
                ),
                read("camera.x"),
            ),
            bin(
                BinaryOp::Mul,
                Expr::ListLength {
                    list: "lst".to_owned(),
                },
                num(10.0),
            ),
            num(90.0),
            num(50.0),
            txt("Red"),
            true,
            false,
        ),
        blk(
            8,
            Stmt::Push {
                list: "lst".to_owned(),
                value: num(99.0),
            },
        ),
        queue(
            9,
            num(120.0),
            bin(
                BinaryOp::Mul,
                Expr::ListLength {
                    list: "lst".to_owned(),
                },
                num(10.0),
            ),
            num(90.0),
            num(40.0),
            txt("Blue"),
            true,
            false,
        ),
        queue(
            10,
            bin(
                BinaryOp::Sub,
                bin(BinaryOp::Mul, read("z"), num(10.0)),
                num(120.0),
            ),
            num(-40.0),
            num(90.0),
            num(40.0),
            txt("Red"),
            true,
            false,
        ),
        queue(
            12,
            num(-160.0),
            bin(BinaryOp::Mul, read_idx("cls", num(1.0)), num(10.0)),
            num(90.0),
            num(30.0),
            txt("Blue"),
            true,
            false,
        ),
        blk(
            13,
            Stmt::Clear {
                list: "cls".to_owned(),
            },
        ),
        blk(
            14,
            Stmt::Push {
                list: "cls".to_owned(),
                value: num(99.0),
            },
        ),
        builtin(
            11,
            Builtin::HsvaQueue,
            vec![
                Some(num(150.0)),
                Some(num(-40.0)),
                Some(num(90.0)),
                Some(num(40.0)),
                Some(txt("Blue")),
                Some(boolean(true)),
                Some(boolean(false)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
            ],
            Vec::new(),
        ),
    ];
    project
}

fn costume_case() -> Project {
    let mut project = base_project("costume", vec![scalar("missing"), scalar("number")]);
    project.costumes.push(Costume {
        group: None,
        name: "1".to_owned(),
        file: "blue.svg".to_owned(),
        center: [50.0, 50.0],
        size: [100.0, 100.0],
    });
    project.init = vec![
        assign(1, "missing", Assign::Set, txt("Missing")),
        assign(2, "number", Assign::Set, num(1.0)),
    ];
    project.frame = vec![
        queue(
            1,
            num(0.0),
            num(0.0),
            num(90.0),
            num(60.0),
            read("number"),
            true,
            false,
        ),
        queue(
            2,
            num(80.0),
            num(0.0),
            num(90.0),
            num(60.0),
            read("missing"),
            true,
            false,
        ),
    ];
    project
}

fn costume_internal_case() -> Project {
    let mut project = base_project("costumeinternal", vec![scalar("i")]);
    project.init = vec![assign(1, "i", Assign::Set, num(0.0))];
    // size//0 は作者のコスチュームではないため、近道で描いてはいけない。
    project.frame = vec![queue(
        1,
        num(0.0),
        num(0.0),
        num(90.0),
        num(60.0),
        bin(
            BinaryOp::Join,
            txt("size//"),
            bin(BinaryOp::Mod, read("i"), num(3.0)),
        ),
        true,
        false,
    )];
    project
}

fn cast_clock_case() -> Project {
    let mut project = base_project(
        "castclock",
        vec![scalar("t"), scalar("zero"), scalar("false_text")],
    );
    project.stage.fps = 10.0;
    project.timeline.end = 2.0;
    project.timeline.sections = vec![
        Section {
            name: "A".to_owned(),
            start: 0.0,
            end: 0.6,
            fps: Some(4.0),
        },
        Section {
            name: "B".to_owned(),
            start: 0.0,
            end: 2.0,
            fps: Some(8.0),
        },
    ];
    project.timeline.lyrics = vec![
        Lyric {
            beat: 1.5,
            costume: "Red".to_owned(),
        },
        Lyric {
            beat: 0.0,
            costume: "Blue".to_owned(),
        },
    ];
    project.init = vec![
        assign(1, "t", Assign::Set, txt("00")),
        assign(2, "zero", Assign::Set, txt("0")),
        assign(3, "false_text", Assign::Set, txt("false")),
    ];
    project.frame = vec![
        if_block(
            1,
            read("t"),
            vec![queue(
                2,
                num(-120.0),
                num(60.0),
                num(90.0),
                num(30.0),
                txt("Red"),
                true,
                false,
            )],
        ),
        if_block(
            3,
            read("zero"),
            vec![queue(
                4,
                num(-80.0),
                num(60.0),
                num(90.0),
                num(30.0),
                txt("Red"),
                true,
                false,
            )],
        ),
        if_block(
            5,
            read("false_text"),
            vec![queue(
                6,
                num(-40.0),
                num(60.0),
                num(90.0),
                num(30.0),
                txt("Red"),
                true,
                false,
            )],
        ),
        if_block(
            7,
            txt("abc"),
            vec![queue(
                8,
                num(0.0),
                num(60.0),
                num(90.0),
                num(30.0),
                txt("Red"),
                true,
                false,
            )],
        ),
        queue(
            9,
            bin(BinaryOp::Mul, Expr::Clock { clock: Clock::Beat }, num(80.0)),
            bin(
                BinaryOp::Add,
                bin(
                    BinaryOp::Mul,
                    Expr::Clock {
                        clock: Clock::Lyric,
                    },
                    num(20.0),
                ),
                bin(
                    BinaryOp::Mul,
                    Expr::Clock {
                        clock: Clock::Section,
                    },
                    num(5.0),
                ),
            ),
            num(90.0),
            num(35.0),
            txt("Blue"),
            true,
            false,
        ),
    ];
    project
}

fn shapes_parity_case() -> Project {
    let mut project = base_project("shapesparity", vec![]);
    let clock_seconds = Expr::Clock {
        clock: Clock::Seconds,
    };
    project.frame = vec![
        builtin(
            1,
            Builtin::Line,
            vec![
                Some(num(-140.0)),
                Some(num(0.0)),
                Some(num(-130.0)),
                Some(num(0.0)),
                Some(num(20.0)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(false)),
                Some(boolean(false)),
                Some(boolean(true)),
            ],
            Vec::new(),
        ),
        builtin(
            5,
            Builtin::Line,
            vec![
                Some(num(-100.0)),
                Some(num(80.0)),
                Some(bin(BinaryOp::Add, txt("0x10"), num(-100.0))),
                Some(num(80.0)),
                Some(num(16.0)),
                Some(num(40.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(false)),
                Some(boolean(false)),
                Some(boolean(true)),
            ],
            Vec::new(),
        ),
        builtin(
            2,
            Builtin::Arc,
            vec![
                Some(num(-30.0)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.001)),
                Some(num(0.0)),
                Some(num(80.0)),
                Some(num(20.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(true)),
            ],
            Vec::new(),
        ),
        builtin(
            3,
            Builtin::Shockwave,
            vec![
                Some(txt("Circle")),
                Some(num(0.0)),
                None,
                Some(num(80.0)),
                Some(num(20.0)),
                Some(num(90.0)),
                Some(bin(
                    BinaryOp::Add,
                    num(80.0),
                    bin(BinaryOp::Mul, clock_seconds, num(40.0)),
                )),
                Some(num(20.0)),
                Some(num(10.0)),
                Some(num(90.0)),
                Some(num(80.0)),
                Some(num(0.0)),
                Some(boolean(true)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(true)),
            ],
            Vec::new(),
        ),
        builtin(
            4,
            Builtin::Shockwave,
            vec![
                Some(txt("Circle")),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(80.0)),
                Some(num(-70.0)),
                Some(num(90.0)),
                Some(num(60.0)),
                Some(num(0.0)),
                Some(num(10.0)),
                Some(num(90.0)),
                Some(num(80.0)),
                Some(num(0.0)),
                Some(boolean(true)),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(boolean(true)),
            ],
            Vec::new(),
        ),
    ];
    project
}

/// 時間の外にある衝撃波は何も描かない。そこで設定するはずだった効果に、次の描画が頼らないことを確かめる。
fn shock_gap_case() -> Project {
    let mut project = base_project("shockgap", vec![]);
    let shock = |id: u32, x: f64, start: f64, length: f64| {
        let values = [
            start, length, x, 10.0, 90.0, 70.0, 0.0, 0.0, 0.0, 100.0, 0.0,
        ];
        let mut args = vec![Some(txt("Circle"))];
        args.extend(values.map(|value| Some(num(value))));
        args.push(Some(boolean(false)));
        args.extend([0.0; 5].map(|value| Some(num(value))));
        args.push(Some(boolean(true)));
        builtin(id, Builtin::Shockwave, args, Vec::new())
    };
    // 細い輪は魚眼を自分の値に書き換える。
    let ring = |id: u32| {
        let values = [0.0, 60.0, 0.0, 90.0, 60.0, 80.0, 20.0, 80.0, 90.0, 0.0];
        let mut args = values.map(|value| Some(num(value))).to_vec();
        args.push(Some(boolean(true)));
        builtin(id, Builtin::Arc, args, Vec::new())
    };
    let plain = |id: u32| {
        queue(
            id,
            num(0.0),
            num(0.0),
            num(90.0),
            num(50.0),
            txt("Red"),
            true,
            false,
        )
    };
    let effects = [0.0, 0.0, 0.0, 15.0, 0.0, 0.0, 0.0];
    project.frame = vec![
        builtin(
            1,
            Builtin::Effect,
            effects.map(|value| Some(num(value))).to_vec(),
            Vec::new(),
        ),
        ring(2),
        shock(3, -60.0, 0.0, 0.5),
        plain(4),
        shock(5, 60.0, 0.3, 1.0),
        shock(6, 0.0, 1.0, 0.9),
        ring(7),
        shock(8, 30.0, 0.8, 0.4),
        plain(9),
    ];
    project
}

fn shared_effect_case() -> Project {
    let mut project = base_project("sharedeffect", vec![]);
    project.functions = vec![Function {
        name: "dirty fish".to_owned(),
        params: Vec::new(),
        template: None,
        outputs: Vec::new(),
        locals: Vec::new(),
        body: vec![builtin(
            1,
            Builtin::Arc,
            vec![
                Some(num(-100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        )],
        role: Default::default(),
    }];
    let valid_line = |id| {
        line_expr(
            id,
            num(-40.0),
            num(0.0),
            num(40.0),
            num(0.0),
            num(6.0),
            false,
            false,
            false,
        )
    };
    project.init = vec![
        blk(
            1,
            Stmt::Call {
                function: "dirty fish".to_owned(),
                args: Vec::new(),
                outputs: Vec::new(),
            },
        ),
        valid_line(2),
        valid_line(3),
    ];
    project
}

fn hsva_state_case() -> Project {
    let mut project = base_project("hsvastate", vec![]);
    let hsva = |id: u32, x: f64, h: f64| {
        builtin(
            id,
            Builtin::HsvaQueue,
            vec![
                Some(num(x)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(40.0)),
                Some(txt("Red")),
                Some(boolean(true)),
                Some(boolean(false)),
                Some(num(h)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(num(0.0)),
            ],
            Vec::new(),
        )
    };
    // 元のエンジンの赤紫は、前に描いた色で色相が変わる。ここではエディターと同じ色になることを確かめる。
    project.init = vec![hsva(1, -40.0, 20.0), hsva(2, 40.0, 90.0)];
    project
}

/// 図形やHSVAが書き換えた効果を、関数や繰り返しの中でも次の描画の前に戻す。
fn effect_state_case() -> Project {
    let mut project = base_project("effectstate", vec![scalar("n")]);
    // 細い輪は魚眼を使う。
    let ring = |id: u32, x: f64| {
        builtin(
            id,
            Builtin::Arc,
            vec![
                Some(num(x)),
                Some(num(60.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(60.0)),
                Some(num(80.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        )
    };
    let hsva = |id: u32, h: Expr| {
        builtin(
            id,
            Builtin::HsvaQueue,
            vec![
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(40.0)),
                Some(txt("Red")),
                Some(boolean(true)),
                Some(boolean(false)),
                Some(h),
                Some(num(70.0)),
                Some(num(80.0)),
                Some(num(10.0)),
            ],
            Vec::new(),
        )
    };
    let plain = |id: u32, x: f64| {
        queue(
            id,
            num(x),
            num(0.0),
            num(90.0),
            num(50.0),
            txt("Red"),
            true,
            false,
        )
    };
    let line = |id: u32, width: f64| {
        line_expr(
            id,
            num(-40.0),
            num(0.0),
            num(40.0),
            num(0.0),
            num(width),
            false,
            false,
            false,
        )
    };
    let effect = |id: u32, color: Expr, ghost: Expr, fisheye: Expr| {
        builtin(
            id,
            Builtin::Effect,
            vec![
                Some(color),
                Some(num(5.0)),
                Some(ghost),
                Some(fisheye),
                Some(num(0.0)),
                Some(num(0.0)),
                Some(num(0.0)),
            ],
            Vec::new(),
        )
    };
    let function = |name: &str, body: Vec<Block>| Function {
        name: name.to_owned(),
        params: Vec::new(),
        template: None,
        outputs: Vec::new(),
        locals: Vec::new(),
        body,
        role: Default::default(),
    };
    let call = |id: u32, name: &str| {
        blk(
            id,
            Stmt::Call {
                function: name.to_owned(),
                args: Vec::new(),
                outputs: Vec::new(),
            },
        )
    };
    project.functions = vec![
        function(
            "shapes",
            vec![
                ring(1, -80.0),
                hsva(2, num(30.0)),
                ring(3, 80.0),
                line(4, 6.0),
                ring(5, 0.0),
                hsva(6, read("n")),
                plain(7, 100.0),
                blk(
                    8,
                    Stmt::Repeat {
                        times: num(2.0),
                        body: vec![
                            plain(9, 40.0),
                            line(10, 9.0),
                            hsva(11, num(60.0)),
                            ring(12, 20.0),
                        ],
                    },
                ),
                plain(13, -100.0),
            ],
        ),
        function(
            "set effect",
            vec![effect(14, read("n"), num(20.0), num(15.0))],
        ),
    ];
    project.frame = vec![
        assign(15, "n", Assign::Set, num(12.0)),
        plain(16, -20.0),
        call(17, "shapes"),
        plain(18, 20.0),
        // Effect のあとで変数を変えても、効果は変わらない。
        effect(19, num(7.0), read("n"), num(0.0)),
        assign(20, "n", Assign::Set, num(33.0)),
        plain(21, 60.0),
        call(22, "shapes"),
        call(23, "set effect"),
        assign(24, "hue", Assign::Set, num(9.0)),
        plain(25, 80.0),
        call(26, "shapes"),
        blk(
            27,
            Stmt::Repeat {
                times: num(3.0),
                body: vec![
                    plain(28, 10.0),
                    effect(29, num(3.0), read("n"), num(4.0)),
                    assign(30, "n", Assign::Add, num(1.0)),
                    ring(31, 30.0),
                ],
            },
        ),
        plain(32, 90.0),
    ];
    project
}

fn hsva_alpha_text_case() -> Project {
    let mut project = base_project("hsvaalpha", vec![]);
    let hsva = |id: u32, x: f64, alpha: Expr| {
        builtin(
            id,
            Builtin::HsvaQueue,
            vec![
                Some(num(x)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(40.0)),
                Some(txt("Red")),
                Some(boolean(true)),
                Some(boolean(false)),
                Some(num(20.0)),
                Some(num(100.0)),
                Some(num(100.0)),
                Some(alpha),
            ],
            Vec::new(),
        )
    };
    // 数値に読める文字列の100も、数値の100と同じく透明にする。
    project.init = vec![
        hsva(1, -120.0, txt("100")),
        hsva(2, -40.0, txt("1e2")),
        hsva(3, 40.0, txt(" 100 ")),
        hsva(4, 120.0, txt("0")),
    ];
    project
}

fn camera_cache_case() -> Project {
    let mut project = base_project("cameracache", vec![]);
    project.init = vec![
        assign(1, "camera.direction", Assign::Set, num(10.0)),
        assign(2, "shake.direction", Assign::Set, num(5.0)),
    ];
    project.frame = vec![
        queue(
            1,
            num(-120.0),
            num(0.0),
            num(0.0),
            num(35.0),
            txt("Red"),
            false,
            false,
        ),
        assign(2, "camera.direction", Assign::Set, num(30.0)),
        queue(
            3,
            num(-60.0),
            num(0.0),
            num(0.0),
            num(35.0),
            txt("Red"),
            false,
            false,
        ),
        if_block(
            4,
            boolean(true),
            vec![assign(5, "shake.direction", Assign::Set, num(20.0))],
        ),
        queue(
            6,
            num(0.0),
            num(0.0),
            num(0.0),
            num(35.0),
            txt("Red"),
            false,
            false,
        ),
        blk(
            7,
            Stmt::Repeat {
                times: num(2.0),
                body: vec![assign(8, "camera.direction", Assign::Add, num(5.0))],
            },
        ),
        queue(
            9,
            num(60.0),
            num(0.0),
            num(0.0),
            num(35.0),
            txt("Red"),
            false,
            false,
        ),
    ];
    project
}

fn draw_edges_case() -> Project {
    let mut project = base_project("drawedges", vec![]);
    project.init = vec![
        line_expr(
            1,
            num(-100.0),
            num(100.0),
            num(-50.0),
            num(100.0),
            num(0.0),
            false,
            false,
            false,
        ),
        line_expr(
            2,
            num(0.0),
            num(100.0),
            num(0.0),
            num(100.0),
            num(5.0),
            true,
            false,
            false,
        ),
        line_expr(
            3,
            num(50.0),
            num(100.0),
            num(100.0),
            num(100.0),
            num(-5.0),
            false,
            true,
            false,
        ),
        line_expr(
            4,
            num(-100.0),
            num(40.0),
            num(-50.0),
            num(40.0),
            Expr::Clock { clock: Clock::Beat },
            false,
            true,
            false,
        ),
        line_expr(
            5,
            Expr::Clock { clock: Clock::Beat },
            num(0.0),
            Expr::Clock { clock: Clock::Beat },
            num(0.0),
            num(5.0),
            false,
            false,
            false,
        ),
        builtin(
            6,
            Builtin::Arc,
            vec![
                Some(num(100.0)),
                Some(num(40.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(30.0)),
                Some(num(30.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            7,
            Builtin::Shape,
            vec![
                Some(txt("Rect")),
                Some(num(100.0)),
                Some(num(0.0)),
                Some(num(-20.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            8,
            Builtin::Arc,
            vec![
                Some(num(100.0)),
                Some(num(-40.0)),
                Some(num(0.0)),
                Some(num(90.0)),
                Some(Expr::Clock { clock: Clock::Beat }),
                Some(Expr::Clock { clock: Clock::Beat }),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        builtin(
            9,
            Builtin::Shape,
            vec![
                Some(txt("Rect")),
                Some(num(-100.0)),
                Some(num(-40.0)),
                Some(Expr::Clock { clock: Clock::Beat }),
                Some(Expr::Clock { clock: Clock::Beat }),
                Some(num(90.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(boolean(false)),
            ],
            Vec::new(),
        ),
        line_expr(
            10,
            num(-30.0),
            num(-80.0),
            num(30.0),
            num(-80.0),
            num(6.0),
            false,
            false,
            false,
        ),
    ];
    project
}

fn flag_line_function(name: &str, y: f64, first_id: u32) -> Function {
    let line = |id: u32, dx1: f64, dx2: f64, dy: f64| {
        builtin(
            id,
            Builtin::Line,
            vec![
                Some(bin(BinaryOp::Add, arg("x"), num(dx1))),
                Some(num(y + dy)),
                Some(bin(BinaryOp::Add, arg("x"), num(dx2))),
                Some(num(y + dy + 18.0)),
                Some(num(7.0)),
                Some(num(20.0)),
                Some(num(80.0)),
                Some(num(90.0)),
                Some(num(0.0)),
                Some(arg("weighted")),
                Some(arg("shadow")),
                Some(arg("no_cam")),
            ],
            Vec::new(),
        )
    };
    Function {
        name: name.to_owned(),
        params: vec![
            "weighted".to_owned(),
            "shadow".to_owned(),
            "no_cam".to_owned(),
            "x".to_owned(),
        ],
        template: None,
        outputs: Vec::new(),
        locals: Vec::new(),
        body: vec![
            line(first_id + 1, 0.0, 25.0, 0.0),
            line(first_id + 2, 35.0, 60.0, 8.0),
        ],
        role: Default::default(),
    }
}

fn flag_lines_case() -> Project {
    let mut project = base_project("flaglines", vec![]);
    project.functions = vec![
        flag_line_function("line a", 40.0, 100),
        flag_line_function("line b", -30.0, 200),
        flag_line_function("line dynamic", -80.0, 300),
    ];
    let call = |id: u32, function: &str, weighted: Expr, no_cam: Expr, x: f64| {
        blk(
            id,
            Stmt::Call {
                function: function.to_owned(),
                args: vec![weighted, boolean(false), no_cam, num(x)],
                outputs: Vec::new(),
            },
        )
    };
    project.frame = vec![
        call(1, "line a", boolean(false), boolean(false), -180.0),
        call(2, "line b", boolean(false), boolean(false), -80.0),
        call(
            3,
            "line dynamic",
            bin(BinaryOp::Gt, Expr::Clock { clock: Clock::Beat }, num(0.5)),
            bin(BinaryOp::Gt, Expr::Clock { clock: Clock::Beat }, num(0.75)),
            60.0,
        ),
    ];
    project
}

fn assets() -> BTreeMap<String, Arc<[u8]>> {
    let mut map = BTreeMap::new();
    map.insert(
        "red.svg".to_owned(),
        Arc::from(
            b"<svg width=\"100\" height=\"100\" viewBox=\"0 0 100 100\" xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"100\" height=\"100\" fill=\"#ff0000\"/></svg>"
                .to_vec()
                .into_boxed_slice(),
        ),
    );
    map.insert(
        "blue.svg".to_owned(),
        Arc::from(
            b"<svg width=\"100\" height=\"100\" viewBox=\"0 0 100 100\" xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"100\" height=\"100\" fill=\"#0000ff\"/></svg>"
                .to_vec()
                .into_boxed_slice(),
        ),
    );
    map
}

// ---------- 素直な解釈 ----------

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Num(f64),
    Text(String),
    Bool(bool),
}

impl Value {
    fn to_number(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Value::Text(s) => cast::number_or_zero(cast::parse_number(s)),
        }
    }
    fn to_scratch_string(&self) -> String {
        match self {
            Value::Num(n) => format_num(*n),
            Value::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
            Value::Text(s) => s.clone(),
        }
    }
    fn to_bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Num(n) => !n.is_nan() && *n != 0.0,
            Value::Text(s) => cast::truth_text(s),
        }
    }
}

fn scratch_log10(value: f64) -> f64 {
    value.ln() / std::f64::consts::LN_10
}

fn format_num(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_owned()
    } else if v.is_infinite() {
        if v > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        }
    } else if v == 0.0 {
        "0".to_owned()
    } else if v.fract() == 0.0 && v.abs() <= 9.0e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn scratch_cmp_text(a: &Value, b: &Value) -> std::cmp::Ordering {
    fn as_num(v: &Value) -> Option<f64> {
        match v {
            Value::Num(n) if !n.is_nan() => Some(*n),
            Value::Text(s) => {
                if s.trim().is_empty() {
                    None
                } else {
                    Some(cast::parse_number(s)).filter(|n| !n.is_nan())
                }
            }
            Value::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
    if let (Some(x), Some(y)) = (as_num(a), as_num(b)) {
        return x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
    }
    a.to_scratch_string()
        .to_lowercase()
        .cmp(&b.to_scratch_string().to_lowercase())
}

fn scratch_mod(a: f64, b: f64) -> f64 {
    let mut result = a % b;
    if result / b < 0.0 {
        result += b;
    }
    result
}

fn eval_binary(op: BinaryOp, a: &Value, b: &Value) -> Value {
    let na = a.to_number();
    let nb = b.to_number();
    match op {
        BinaryOp::Add => Value::Num(na + nb),
        BinaryOp::Sub => Value::Num(na - nb),
        BinaryOp::Mul => Value::Num(na * nb),
        BinaryOp::Div => Value::Num(na / nb),
        BinaryOp::Mod => Value::Num(scratch_mod(na, nb)),
        BinaryOp::Lt => Value::Bool(scratch_cmp_text(a, b) == std::cmp::Ordering::Less),
        BinaryOp::Gt => Value::Bool(scratch_cmp_text(a, b) == std::cmp::Ordering::Greater),
        BinaryOp::Eq => Value::Bool(scratch_cmp_text(a, b) == std::cmp::Ordering::Equal),
        BinaryOp::And => Value::Bool(a.to_bool() && b.to_bool()),
        BinaryOp::Or => Value::Bool(a.to_bool() || b.to_bool()),
        BinaryOp::Join => Value::Text(format!(
            "{}{}",
            a.to_scratch_string(),
            b.to_scratch_string()
        )),
        BinaryOp::Contains => Value::Bool(
            a.to_scratch_string()
                .to_lowercase()
                .contains(&b.to_scratch_string().to_lowercase()),
        ),
        BinaryOp::LetterOf => {
            let chars: Vec<char> = b.to_scratch_string().chars().collect();
            let idx = na as i64;
            if idx >= 1 && (idx as usize) <= chars.len() {
                Value::Text(chars[(idx - 1) as usize].to_string())
            } else {
                Value::Text(String::new())
            }
        }
    }
}

fn eval_math(op: MathOp, v: &Value) -> f64 {
    let n = v.to_number();
    let d = std::f64::consts::PI / 180.0;
    match op {
        MathOp::Abs => n.abs(),
        MathOp::Floor => n.floor(),
        MathOp::Ceiling => n.ceil(),
        MathOp::Round => n.round(),
        MathOp::Sqrt => n.sqrt(),
        MathOp::Sin => (n * d).sin(),
        MathOp::Cos => (n * d).cos(),
        MathOp::Tan => (n * d).tan(),
        MathOp::Asin => n.asin() / d,
        MathOp::Acos => n.acos() / d,
        MathOp::Atan => n.atan() / d,
        MathOp::Ln => n.ln(),
        MathOp::Log => scratch_log10(n),
        MathOp::Exp => n.exp(),
        MathOp::Exp10 => 10f64.powf(n),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Stamp {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub direction: f64,
    pub costume: String,
    pub color: f64,
    pub brightness: f64,
    pub ghost: f64,
    pub fisheye: f64,
    pub whirl: f64,
    pub pixelate: f64,
    pub mosaic: f64,
}

#[derive(Clone, Debug, Default)]
struct Env {
    params: HashMap<String, Value>,
    locals: HashMap<String, Value>,
    outputs: HashMap<String, Value>,
}

enum Flow {
    Normal,
    Return,
}

const LOG2_10: f64 = 3.321928094887363;

struct Interp {
    project: Project,
    scalars: HashMap<String, Value>,
    arrays: HashMap<String, Vec<Value>>,
    effects: [f64; 7],
    stamps: Vec<Stamp>,
    beat: f64,
    seconds: f64,
    section: f64,
    lyric: f64,
    steps: usize,
}

fn normalize_dir(d: f64) -> f64 {
    let mut v = (d + 180.0) % 360.0;
    if v < 0.0 {
        v += 360.0;
    }
    v - 180.0
}

impl Interp {
    fn new(project: Project) -> Self {
        Self {
            project,
            scalars: HashMap::new(),
            arrays: HashMap::new(),
            effects: [0.0; 7],
            stamps: Vec::new(),
            beat: 0.0,
            seconds: 0.0,
            section: 0.0,
            lyric: 0.0,
            steps: 0,
        }
    }

    fn var_kind(&self, name: &str) -> Option<VarKind> {
        self.project
            .vars
            .iter()
            .find(|v| v.name == name)
            .map(|v| v.kind.clone())
    }

    fn reset_frame_state(&mut self) {
        self.effects = [0.0; 7];
        for (name, default) in CAMERA_VARS {
            self.scalars.insert(name.to_string(), Value::Num(*default));
        }
    }

    fn set_clocks(&mut self, sec_raw: f64) {
        let tl = &self.project.timeline;
        let beat_raw = (sec_raw - tl.offset) * tl.bpm / 60.0;
        self.section = 0.0;
        let mut secfps = 0.0f64;
        for (i, section) in tl.sections.iter().enumerate() {
            if beat_raw >= section.start && beat_raw < section.end {
                self.section = (i + 1) as f64;
                secfps = section
                    .fps
                    .filter(|fps| fps.is_finite() && *fps > 0.0)
                    .unwrap_or(0.0);
                break;
            }
        }
        self.seconds = if secfps != 0.0 {
            (sec_raw * secfps).floor() / secfps
        } else {
            sec_raw
        };
        self.beat = (self.seconds - tl.offset) * tl.bpm / 60.0;
        self.lyric = 0.0;
        let mut lyrics: Vec<(usize, &Lyric)> = tl.lyrics.iter().enumerate().collect();
        lyrics.sort_by(|a, b| a.1.beat.total_cmp(&b.1.beat));
        for (i, lyric) in lyrics {
            if self.beat >= lyric.beat {
                self.lyric = (i + 1) as f64;
            }
        }
    }

    fn get_place(&mut self, env: Option<&Env>, place: &Place) -> Value {
        if let Some(env) = env
            && place.index.is_none()
        {
            if let Some(v) = env.params.get(&place.var) {
                return v.clone();
            }
            if let Some(v) = env.locals.get(&place.var) {
                return v.clone();
            }
            if let Some(v) = env.outputs.get(&place.var) {
                return v.clone();
            }
        }
        match self.var_kind(&place.var) {
            Some(VarKind::Array { .. }) | Some(VarKind::List) => {
                let index = match &place.index {
                    Some(idx) => self.eval(idx, env).to_number() as i64,
                    None => 1,
                };
                if let Some(vec) = self.arrays.get(&place.var)
                    && index >= 1
                    && (index as usize) <= vec.len()
                {
                    return vec[(index - 1) as usize].clone();
                }
                Value::Text(String::new())
            }
            _ => self
                .scalars
                .get(&place.var)
                .cloned()
                .unwrap_or(Value::Text(String::new())),
        }
    }

    fn set_place(&mut self, env: Option<&mut Env>, place: &Place, how: Assign, value: Value) {
        let current = self.get_place(env.as_deref(), place);
        let combined = match how {
            Assign::Set => value,
            Assign::Add => Value::Num(current.to_number() + value.to_number()),
            Assign::Mul => Value::Num(current.to_number() * value.to_number()),
            Assign::Join => Value::Text(format!(
                "{}{}",
                current.to_scratch_string(),
                value.to_scratch_string()
            )),
        };
        if let Some(env) = env
            && place.index.is_none()
        {
            if env.params.contains_key(&place.var) {
                env.params.insert(place.var.clone(), combined);
                return;
            }
            if env.locals.contains_key(&place.var) {
                env.locals.insert(place.var.clone(), combined);
                return;
            }
            if env.outputs.contains_key(&place.var) {
                env.outputs.insert(place.var.clone(), combined);
                return;
            }
        }
        match self.var_kind(&place.var) {
            Some(VarKind::Array { .. }) | Some(VarKind::List) => {
                // 添字は先に評価しておく必要があるため、呼び出し側で変換済みの値を使う。
                // ここでは place の添字を数値として扱う。動的な添字は eval 済みでないと読めない，
                // そのため set_place_value を使う。
                let _ = combined;
                unreachable!("set_place は添字なしで使う");
            }
            _ => {
                self.scalars.insert(place.var.clone(), combined);
            }
        }
    }

    fn set_place_value(
        &mut self,
        env: Option<&mut Env>,
        place: &Place,
        index: Option<f64>,
        how: Assign,
        value: Value,
    ) {
        let matrix = matches!(
            self.var_kind(&place.var),
            Some(VarKind::Array { .. }) | Some(VarKind::List)
        );
        if !matrix {
            self.set_place(env, place, how, value);
            return;
        }
        let env_ref = env.as_deref();
        let current = {
            let idx = index.unwrap_or(1.0) as i64;
            if let Some(vec) = self.arrays.get(&place.var) {
                if idx >= 1 && (idx as usize) <= vec.len() {
                    vec[(idx - 1) as usize].clone()
                } else {
                    Value::Text(String::new())
                }
            } else {
                Value::Text(String::new())
            }
        };
        let _ = env_ref;
        let combined = match how {
            Assign::Set => value,
            Assign::Add => Value::Num(current.to_number() + value.to_number()),
            Assign::Mul => Value::Num(current.to_number() * value.to_number()),
            Assign::Join => Value::Text(format!(
                "{}{}",
                current.to_scratch_string(),
                value.to_scratch_string()
            )),
        };
        let idx = index.unwrap_or(1.0) as usize;
        let vec = self.arrays.entry(place.var.clone()).or_default();
        if idx >= 1 && idx <= vec.len() {
            vec[idx - 1] = combined;
        }
        let _ = env;
    }

    fn eval(&mut self, expr: &Expr, env: Option<&Env>) -> Value {
        match expr {
            Expr::Num { value } => Value::Num(*value),
            Expr::Text { value } => Value::Text(value.clone()),
            Expr::Bool { value } => Value::Bool(*value),
            Expr::Read { place } => self.get_place(env, place),
            Expr::Arg { name } => env
                .and_then(|e| e.params.get(name))
                .cloned()
                .unwrap_or(Value::Text(String::new())),
            Expr::Clock { clock } => Value::Num(match clock {
                Clock::Beat => self.beat,
                Clock::Seconds => self.seconds,
                Clock::Section => self.section,
                Clock::Lyric => self.lyric,
            }),
            Expr::Binary { kind, a, b } => {
                let x = self.eval(a, env);
                let y = self.eval(b, env);
                eval_binary(*kind, &x, &y)
            }
            Expr::Not { a } => {
                let x = self.eval(a, env);
                Value::Bool(!x.to_bool())
            }
            Expr::Math { kind, a } => {
                let x = self.eval(a, env);
                Value::Num(eval_math(*kind, &x))
            }
            Expr::Length { a } => {
                let x = self.eval(a, env);
                Value::Num(x.to_scratch_string().encode_utf16().count() as f64)
            }
            Expr::ListLength { list } => {
                Value::Num(self.arrays.get(list).map(|v| v.len() as f64).unwrap_or(0.0))
            }
        }
    }

    fn eval_args(
        &mut self,
        args: &[Option<Expr>],
        builtin: Builtin,
        env: Option<&Env>,
    ) -> Vec<Value> {
        let mut out = Vec::new();
        for (i, param) in builtin.params().iter().enumerate() {
            match args.get(i).cloned().flatten() {
                Some(expr) => out.push(self.eval(&expr, env)),
                None if builtin == Builtin::Shockwave && param.name == "length" => {
                    out.push(Value::Num(1.2 * self.project.timeline.bpm / 60.0));
                }
                None => out.push(match param.default {
                    ez_core::builtin::DefaultValue::Num(n) => Value::Num(n),
                    ez_core::builtin::DefaultValue::Text(s) => Value::Text(s.to_owned()),
                    ez_core::builtin::DefaultValue::Flag(b) => Value::Bool(b),
                }),
            }
        }
        out
    }

    fn record(&mut self, x: f64, y: f64, dir: f64, size: f64, costume: String, eff: [f64; 7]) {
        self.stamps.push(Stamp {
            x,
            y,
            size: size.max(0.0),
            direction: normalize_dir(dir),
            costume,
            color: eff[0],
            brightness: eff[1].clamp(-100.0, 100.0),
            ghost: eff[2].clamp(0.0, 100.0),
            fisheye: eff[3],
            whirl: eff[4],
            pixelate: eff[5],
            mosaic: eff[6],
        });
    }

    fn camera(&self, x: f64, y: f64, dir: f64, size: f64) -> (f64, f64, f64, f64) {
        let get = |name: &str, default: f64| match self.scalars.get(name) {
            Some(Value::Num(n)) => *n,
            Some(v) => v.to_number(),
            None => default,
        };
        let rotate = |x: f64, y: f64, angle: f64, scale: f64, ax: f64, ay: f64| {
            let a = angle * std::f64::consts::PI / 180.0;
            (
                scale * (x * a.cos() + y * a.sin()) + ax,
                scale * (y * a.cos() - x * a.sin()) + ay,
            )
        };
        let (x1, y1) = rotate(
            x,
            y,
            get("camera.direction", 0.0),
            get("camera.zoom", 1.0),
            get("camera.x", 0.0),
            get("camera.y", 0.0),
        );
        let (x2, y2) = rotate(
            x1,
            y1,
            get("shake.direction", 0.0),
            get("shake.zoom", 1.0),
            get("shake.x", 0.0),
            get("shake.y", 0.0),
        );
        (
            x2,
            y2,
            dir + get("camera.direction", 0.0) + get("shake.direction", 0.0),
            size * get("camera.zoom", 1.0) * get("shake.zoom", 1.0),
        )
    }

    fn project_costume_exists(&self, name: &str) -> bool {
        self.project
            .costumes
            .iter()
            .any(|costume| costume.name == name)
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_stamp(
        &mut self,
        x: f64,
        y: f64,
        dir: f64,
        size: f64,
        costume: String,
        no_cam: bool,
        no_color: bool,
        brightness_override: Option<f64>,
        ghost_override: Option<f64>,
        fisheye_override: Option<f64>,
    ) {
        let (x, y, dir, size) = if no_cam {
            (x, y, dir, size)
        } else {
            self.camera(x, y, dir, size)
        };
        let mut eff = self.effects;
        eff[0] = if no_color {
            0.0
        } else {
            let hue = self
                .scalars
                .get("hue")
                .map(|v| v.to_number())
                .unwrap_or(0.0);
            scratch_mod((eff[0] + hue) * 2.0, 200.0)
        };
        if let Some(v) = brightness_override {
            eff[1] = v;
        }
        if let Some(v) = ghost_override {
            eff[2] = v;
        }
        if let Some(v) = fisheye_override {
            eff[3] = v;
        }
        if eff[2] >= 100.0 {
            return;
        }
        self.record(x, y, dir, size, costume, eff);
    }

    #[allow(clippy::too_many_arguments)]
    fn hsva_stamp(
        &mut self,
        x: f64,
        y: f64,
        dir: f64,
        size: f64,
        costume: String,
        h: f64,
        s: f64,
        v: f64,
        a: f64,
        no_cam: bool,
        no_hue: bool,
        fisheye_override: Option<f64>,
    ) {
        if a >= 100.0 {
            return;
        }
        let (x, y, dir, size) = if no_cam {
            (x, y, dir, size)
        } else {
            self.camera(x, y, dir, size)
        };
        let hue = if no_hue {
            0.0
        } else {
            self.scalars
                .get("hue")
                .map(|v| v.to_number())
                .unwrap_or(0.0)
        };
        let hdeg = (h + hue) * 3.6;
        let s1 = s * 0.01;
        let v1 = v * 0.01;
        let c = s1 * v1;
        let xch = c * (1.0 - (((hdeg * (1.0 / 60.0)) % 2.0) - 1.0).abs());
        let m = v1 - c;
        let sector = (hdeg * (1.0 / 60.0)).floor();
        let channel = |offset: f64, m: f64, c: f64, xch: f64, sector: f64| -> f64 {
            let idx = ((sector + offset) % 6.0 + 6.0) % 6.0;
            let term = if idx == 0.0 || idx == 5.0 {
                c
            } else if idx == 1.0 || idx == 4.0 {
                xch
            } else {
                0.0
            };
            255.0 * (m + term)
        };
        let r = channel(0.0, m, c, xch, sector);
        let g = channel(4.0, m, c, xch, sector);
        let b = channel(2.0, m, c, xch, sector);
        let alpha = (100.0 - a) * 0.01;

        let (v163, v164, v165, v166, v167);
        if r < g || r < b {
            if g < r || g < b {
                v163 = b;
                v166 = 400.0 / 3.0;
                if r > g {
                    v164 = r;
                    v165 = g;
                    v167 = 100.0 / 3.0;
                } else {
                    v164 = g;
                    v165 = r;
                    v167 = -100.0 / 3.0;
                }
            } else {
                v163 = g;
                v166 = 200.0 / 3.0;
                if r > b {
                    v164 = r;
                    v165 = b;
                    v167 = -100.0 / 3.0;
                } else {
                    v164 = b;
                    v165 = r;
                    v167 = 100.0 / 3.0;
                }
            }
        } else {
            v163 = r;
            if g > b {
                v166 = 0.0;
                v164 = g;
                v165 = b;
                v167 = 100.0 / 3.0;
            } else {
                v166 = 200.0;
                v164 = b;
                v165 = g;
                v167 = -100.0 / 3.0;
            }
        }

        let (mut v169, v170, mut v172, v168);
        if v163 < 128.0 {
            v170 = 100.0;
            let raw = 255.0 * (v163 - v165) / (255.0 - v165);
            v168 =
                v166 + v167 * (((255.0 * (v164 - v165)) / (255.0 - v165) + (255.0 - raw)) / 255.0);
            v169 = 0.39215686274509803 * raw - 100.0;
            v172 = 100.0 - 0.39215686274509803 * v165;
        } else {
            v170 = -100.0;
            v169 = 100.0 * (v165 / v163);
            v168 = v166 + v167 * ((v164 - v165) / v163);
            v172 = 0.39215686274509803 * v163;
        }
        let mut v171: f64;
        if alpha == 0.0 || alpha.partial_cmp(&1.0) != Some(std::cmp::Ordering::Less) {
            v171 = 0.0;
        } else if alpha > 0.0 {
            v171 = 100.0 - 100.0 * ((alpha * v172) / (100.0 - alpha * (100.0 - v172)));
            v172 = 100.0 - alpha * (100.0 - v172);
        } else {
            v171 = 100.0;
            v172 = 100.0;
        }
        if v172.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            v171 = 100.0;
        }
        let _ = &mut v169;
        let _ = &mut v172;
        let mut eff1 = self.effects;
        eff1[0] = v168;
        eff1[1] = v169;
        eff1[2] = v171;
        if let Some(f) = fisheye_override {
            eff1[3] = f;
        }
        self.record(x, y, dir, size, costume.clone(), eff1);
        let mut eff2 = self.effects;
        eff2[0] = v168;
        eff2[1] = v170;
        eff2[2] = v172;
        if let Some(f) = fisheye_override {
            eff2[3] = f;
        }
        self.record(x, y, dir, size, costume, eff2);
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_arc(
        &mut self,
        x: f64,
        y: f64,
        start: f64,
        end: f64,
        inn: f64,
        out: f64,
        hp: (f64, f64, f64, f64),
        no_cam: bool,
    ) {
        if inn == out {
            return;
        }
        let inn2 = inn.min(out).max(0.0);
        let out2 = inn.max(out);
        if out2 <= 0.0 {
            return;
        }
        let (mut s2, mut e2) = if start > end {
            (end, start)
        } else {
            (start, end)
        };
        if (s2 - e2).abs() > 360.0 {
            s2 = 0.0;
            e2 = 360.0;
        }
        let n = scratch_log10(360.0 / (e2 - s2)) * LOG2_10;
        let n_ceil = n.ceil().clamp(0.0, 16.0);
        let end2 = (e2 + 90.0) - 360.0 / (n_ceil * std::f64::consts::LN_2).exp();
        let (prefix, fish) = if inn2 > 0.0 {
            let f = ((-std::f64::consts::LN_2) / (inn2 / out2).ln()).abs();
            ("Shapes//ArcB", Some((f - 1.0) * 100.0))
        } else {
            ("Shapes//ArcA", Some(0.0))
        };
        let _ = fish;
        let fish_val = if inn2 > 0.0 {
            (((-std::f64::consts::LN_2) / (inn2 / out2).ln()).abs() - 1.0) * 100.0
        } else {
            0.0
        };
        let costume = format!("{prefix}{}", format_num(n_ceil));
        self.hsva_stamp(
            x,
            y,
            s2 + 90.0,
            out2 * 0.3333,
            costume.clone(),
            hp.0,
            hp.1,
            hp.2,
            hp.3,
            no_cam,
            false,
            Some(fish_val),
        );
        if format_num(n).contains('.') {
            self.hsva_stamp(
                x,
                y,
                end2,
                out2 * 0.3333,
                costume,
                hp.0,
                hp.1,
                hp.2,
                hp.3,
                no_cam,
                false,
                Some(fish_val),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_shape(
        &mut self,
        shape: String,
        x: f64,
        y: f64,
        inn: f64,
        out: f64,
        dir: f64,
        hp: (f64, f64, f64, f64),
        no_cam: bool,
        inner_angle: f64,
    ) {
        let mut inn = inn.max(0.0);
        let mut out = out.max(0.0);
        if inn > out {
            std::mem::swap(&mut inn, &mut out);
        }
        if inn == out {
            return;
        }
        let n = (scratch_log10((inn / out).ln() * -499.74995831248634) * LOG2_10).ceil();
        if n > 13.0 {
            self.hsva_stamp(
                x,
                y,
                dir,
                out * 0.3333,
                format!("Shapes//{shape}13"),
                hp.0,
                hp.1,
                hp.2,
                hp.3,
                no_cam,
                false,
                None,
            );
        } else {
            let costume = format!("Shapes//{shape}{}", format_num(n));
            self.hsva_stamp(
                x,
                y,
                dir,
                out * 0.3333,
                costume.clone(),
                hp.0,
                hp.1,
                hp.2,
                hp.3,
                no_cam,
                false,
                None,
            );
            let inner_size =
                (inn / (0.999f64.ln() * (n * std::f64::consts::LN_2).exp()).exp()) * 0.3333;
            self.hsva_stamp(
                x,
                y,
                dir + inner_angle,
                inner_size,
                costume,
                hp.0,
                hp.1,
                hp.2,
                hp.3,
                no_cam,
                false,
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_shockwave_draw(
        &mut self,
        kind: &str,
        x: f64,
        y: f64,
        dir: f64,
        inn: f64,
        out: f64,
        hp: (f64, f64, f64, f64),
        no_cam: bool,
        inner_angle: f64,
    ) {
        match kind {
            "Circle" | "Half" | "Quarter" | "Eighth" => {
                let spread = match kind {
                    "Half" => 180.0,
                    "Quarter" => 90.0,
                    "Eighth" => 45.0,
                    _ => 360.0,
                };
                self.exec_arc(x, y, dir - 90.0, dir - 90.0 + spread, inn, out, hp, no_cam);
            }
            "RB" => {
                self.exec_shape(
                    "Rect".to_owned(),
                    x,
                    y,
                    inn,
                    out,
                    dir,
                    hp,
                    no_cam,
                    inner_angle,
                );
            }
            "Rect" | "Hex" | "StarA" | "StarB" => {
                self.exec_shape(kind.to_owned(), x, y, inn, out, dir, hp, no_cam, 0.0);
            }
            _ => {}
        }
    }

    fn powf(a: f64, b: f64) -> f64 {
        (a.ln() * b).exp()
    }

    fn easing_t(&self, start: f64, length: f64, offset: f64) -> f64 {
        let raw = ((self.beat - offset) - start) / length;
        raw.clamp(0.0, 1.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn easing_value(
        &self,
        kind: &str,
        start: f64,
        length: f64,
        from: f64,
        to: f64,
        offset: f64,
        power: f64,
    ) -> f64 {
        let t = self.easing_t(start, length, offset);
        let e = match kind {
            "Out" => 1.0 - Self::powf(1.0 - t, power),
            "CircIn" => 1.0 - (1.0 - Self::powf(t, power)).sqrt(),
            "CircOut" => (1.0 - Self::powf(1.0 - t, power)).sqrt(),
            _ => Self::powf(t, power),
        };
        e * (to - from) + from
    }

    #[allow(clippy::too_many_arguments)]
    fn assign_with_easing(
        &mut self,
        mut env: Option<&mut Env>,
        place: &Place,
        index: Option<f64>,
        how: Assign,
        kind: &str,
        start: f64,
        length: f64,
        from: f64,
        to: f64,
        offset: f64,
        power: f64,
        speed: f64,
    ) {
        let _ = speed;
        match kind {
            "InOut" => {
                let mid = (from + to) / 2.0;
                let front = self.easing_value("In", start, length / 2.0, from, mid, offset, power);
                self.set_place_value(env.as_deref_mut(), place, index, how, front_value(front));
                let back = self.easing_value(
                    "Out",
                    start + length / 2.0,
                    length / 2.0,
                    0.0,
                    mid - from,
                    offset,
                    power,
                );
                let env2 = env;
                self.set_place_value(env2, place, index, Assign::Add, Value::Num(back));
            }
            "Elastic" => {
                let t = self.easing_t(start, length, offset);
                let k = Self::powf(1.0 - t, power);
                let mut p = (self.beat - offset - start) * 360.0 * speed;
                if p < 0.0 {
                    p = 0.0;
                }
                let value = cos_deg(p) * (from - to) * k + to;
                self.set_place_value(env, place, index, how, Value::Num(value));
            }
            _ => {
                let value = self.easing_value(kind, start, length, from, to, offset, power);
                self.set_place_value(env, place, index, how, Value::Num(value));
            }
        }
    }

    fn const_expr(expr: &Expr) -> Option<Value> {
        match expr {
            Expr::Num { value } => Some(Value::Num(*value)),
            Expr::Text { value } => Some(Value::Text(value.clone())),
            Expr::Bool { value } => Some(Value::Bool(*value)),
            Expr::Binary { kind, a, b } => {
                let x = Self::const_expr(a)?;
                let y = Self::const_expr(b)?;
                Some(eval_binary(*kind, &x, &y))
            }
            Expr::Not { a } => {
                let x = Self::const_expr(a)?;
                Some(Value::Bool(!x.to_bool()))
            }
            Expr::Math { kind, a } => {
                let x = Self::const_expr(a)?;
                Some(Value::Num(eval_math(*kind, &x)))
            }
            Expr::Length { a } => {
                let x = Self::const_expr(a)?;
                Some(Value::Num(
                    x.to_scratch_string().encode_utf16().count() as f64
                ))
            }
            _ => None,
        }
    }

    fn const_arg(raw_args: &[Option<Expr>], index: usize) -> Option<Value> {
        raw_args
            .get(index)
            .and_then(|e| e.as_ref())
            .and_then(Self::const_expr)
    }

    fn shock_prefix(kind: &str, grid: f64, frames: u32, ratio: f64) -> String {
        let round = |v: f64| (v * 1.0e9).round() / 1.0e9;
        format!(
            "Shock//{}_g{}_f{}_s{}",
            kind,
            format_num(round(grid)),
            frames,
            format_num(round(ratio))
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_shockwave_sequence(
        &mut self,
        _block_id: u32,
        kind: &str,
        start: f64,
        length: f64,
        x: f64,
        y: f64,
        dir: f64,
        size: f64,
        grid: f64,
        hp: (f64, f64, f64, f64),
        no_shadow: bool,
        sw: f64,
        hp_stroke: (f64, f64, f64, f64),
        no_cam: bool,
        frames: u32,
        ratio: f64,
        fps: f64,
    ) {
        let progress = (self.beat - start) / length;
        let out5 = 1.0 - (1.0 - progress).powf(5.0);
        let outer = size * out5;
        let inner = if kind == "RB" {
            outer * (1.0 - (1.0 - progress.sqrt()).powi(2))
        } else {
            size * (1.0 - (1.0 - progress).powf(3.6)) * out5
        };
        let frame = (progress * f64::from(frames) + 1.0e-9)
            .floor()
            .min(f64::from(frames - 1)) as u32;
        let base = Self::shock_prefix(kind, grid, frames, ratio);
        let outer_costume = format!("{base}_o{frame}");
        let body_costume = if ratio == 0.0 {
            outer_costume.clone()
        } else {
            format!("{base}_b{frame}")
        };
        let _ = fps;
        let stamp_size = size / 3.0;
        if !no_shadow {
            self.hsva_stamp(
                x + 5.0,
                y - 5.0,
                dir,
                stamp_size,
                outer_costume.clone(),
                0.0,
                0.0,
                0.0,
                90.0,
                no_cam,
                false,
                None,
            );
        }
        if ratio > 0.0 {
            self.hsva_stamp(
                x,
                y,
                dir,
                stamp_size,
                outer_costume,
                hp_stroke.0,
                hp_stroke.1,
                hp_stroke.2,
                hp_stroke.3,
                no_cam,
                false,
                None,
            );
        }
        if inner + sw < outer - sw {
            self.hsva_stamp(
                x,
                y,
                dir,
                stamp_size,
                body_costume,
                hp.0,
                hp.1,
                hp.2,
                hp.3,
                no_cam,
                false,
                None,
            );
        }
    }

    fn exec_builtin(
        &mut self,
        builtin: Builtin,
        raw_args: &[Option<Expr>],
        outputs: &[Output],
        mut env: Option<&mut Env>,
        block_id: u32,
    ) {
        let args: Vec<Value> = {
            let env_ref = env.as_deref();
            self.eval_args(raw_args, builtin, env_ref)
        };
        let num = |i: usize| args[i].to_number();
        let txt = |i: usize| args[i].to_scratch_string();
        let boo = |i: usize| args[i].to_bool();
        let write_out = |interp: &mut Interp, env: Option<&mut Env>, idx: usize, value: Value| {
            if let Some(output) = outputs.get(idx) {
                let index = output.to.index.as_ref().map(|idx_expr| {
                    let env_ref = env.as_deref();
                    interp.eval(idx_expr, env_ref).to_number()
                });
                interp.set_place_value(env, &output.to, index, output.how, value);
            }
        };

        match builtin {
            Builtin::Queue => {
                if self.project_costume_exists(&txt(4)) {
                    self.queue_stamp(
                        num(0),
                        num(1),
                        num(2),
                        num(3),
                        txt(4),
                        boo(5),
                        boo(6),
                        None,
                        None,
                        None,
                    );
                }
            }
            Builtin::HsvaQueue => {
                if self.project_costume_exists(&txt(4)) {
                    self.hsva_stamp(
                        num(0),
                        num(1),
                        num(2),
                        num(3),
                        txt(4),
                        num(7),
                        num(8),
                        num(9),
                        num(10),
                        boo(5),
                        boo(6),
                        None,
                    );
                }
            }
            Builtin::Effect | Builtin::Cbg => {
                self.effects[0] = num(0);
                self.effects[1] = num(1);
                self.effects[2] = num(2);
                if builtin == Builtin::Effect {
                    self.effects[3] = num(3);
                    self.effects[4] = num(4);
                    self.effects[5] = num(5);
                    self.effects[6] = num(6);
                }
            }
            Builtin::Easing => {
                if let Some(output) = outputs.first() {
                    let index = match &output.to.index {
                        Some(idx) => {
                            let env_ref = env.as_deref();
                            Some(self.eval(idx, env_ref).to_number())
                        }
                        None => None,
                    };
                    let place = output.to.clone();
                    let how = output.how;
                    self.assign_with_easing(
                        env,
                        &place,
                        index,
                        how,
                        &txt(0),
                        num(1),
                        num(2),
                        num(3),
                        num(4),
                        num(5),
                        num(6),
                        num(7),
                    );
                }
            }
            Builtin::BatchEasing => {
                if let Some(output) = outputs.first() {
                    let count = num(0);
                    let iterations = if count > 0.0 { count.floor() as i64 } else { 0 };
                    let first_idx = match &output.to.index {
                        Some(idx) => {
                            let env_ref = env.as_deref();
                            self.eval(idx, env_ref).to_number()
                        }
                        None => 1.0,
                    };
                    let place = output.to.clone();
                    let how = output.how;
                    let kind = txt(1);
                    let order = txt(10);
                    for n in 0..iterations {
                        let nf = n as f64;
                        let offset_n = match order.as_str() {
                            "backward" => num(6) + (count - 1.0 - nf) * num(7),
                            "curve_in" => {
                                num(6) + Self::powf(nf / (count - 1.0), num(11)) * (num(7) - num(6))
                            }
                            "curve_out" => {
                                num(6)
                                    + (1.0 - Self::powf(1.0 - nf / (count - 1.0), num(11)))
                                        * (num(7) - num(6))
                            }
                            _ => num(6) + nf * num(7),
                        };
                        self.assign_with_easing(
                            env.as_deref_mut(),
                            &place,
                            Some(first_idx + nf),
                            how,
                            &kind,
                            num(2),
                            num(3),
                            num(4),
                            num(5),
                            offset_n,
                            num(8),
                            num(9),
                        );
                    }
                }
            }
            Builtin::Line => {
                let (x1, y1, x2, y2) = (num(0), num(1), num(2), num(3));
                let w = num(4);
                let hp = (num(5), num(6), num(7), num(8));
                let weighted = boo(9);
                let shadow = boo(10);
                let no_cam = boo(11);
                if w <= 0.0 {
                    return;
                }
                let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
                if len == 0.0 {
                    return;
                }
                if weighted {
                    let ang = atan_deg(w / len);
                    let dir = direction_deg(x1, y1, x2, y2);
                    let hyp = (w * w + len * len).sqrt();
                    self.exec_arc(x1, y1, dir - ang, dir + ang, 0.0, hyp, hp, no_cam);
                    self.exec_arc(
                        x2,
                        y2,
                        dir + 180.0 - ang,
                        dir + 180.0 + ang,
                        0.0,
                        hyp,
                        hp,
                        no_cam,
                    );
                } else if shadow {
                    let ghost = if w < 5.0 { (5.0 - w) * 20.0 } else { 0.0 };
                    let count = (len / ((w + 5.0) * 0.5)).ceil();
                    let mut t = 0.0f64;
                    let times = count as i64 + 1;
                    for _ in 0..times {
                        self.queue_stamp(
                            x1 + (x2 - x1) * t,
                            y1 + (y2 - y1) * t,
                            90.0,
                            w + 5.0,
                            "Tools//Shadow".to_owned(),
                            no_cam,
                            true,
                            Some(0.0),
                            Some(ghost),
                            None,
                        );
                        t += 1.0 / count;
                    }
                } else {
                    let n = (scratch_log10(len / w) * LOG2_10).floor().max(-9.0);
                    if n < 10.0 {
                        let f = w * (std::f64::consts::LN_2 * (n - 1.0)).exp() / len;
                        let dxf = (x2 - x1) * f;
                        let dyf = (y2 - y1) * f;
                        let ang = atan_deg((x2 - x1) / (y2 - y1));
                        let mut w2 = w;
                        if n > 5.0 {
                            w2 *= (std::f64::consts::LN_2 * (n - 5.0)).exp();
                        }
                        let costume = format!("Shapes//Line{}", format_num(n));
                        self.hsva_stamp(
                            x1 + dxf,
                            y1 + dyf,
                            ang,
                            w2,
                            costume.clone(),
                            hp.0,
                            hp.1,
                            hp.2,
                            hp.3,
                            no_cam,
                            false,
                            None,
                        );
                        self.hsva_stamp(
                            x2 - dxf,
                            y2 - dyf,
                            ang,
                            w2,
                            costume,
                            hp.0,
                            hp.1,
                            hp.2,
                            hp.3,
                            no_cam,
                            false,
                            None,
                        );
                    }
                }
            }
            Builtin::Arc => {
                let hp = (num(6), num(7), num(8), num(9));
                self.exec_arc(num(0), num(1), num(2), num(3), num(4), num(5), hp, boo(10));
            }
            Builtin::Shape => {
                let hp = (num(6), num(7), num(8), num(9));
                self.exec_shape(
                    txt(0),
                    num(1),
                    num(2),
                    num(3),
                    num(4),
                    num(5),
                    hp,
                    boo(10),
                    0.0,
                );
            }
            Builtin::Shockwave => {
                let kind = txt(0);
                let start = num(1);
                let length = num(2);
                let x = num(3);
                let y = num(4);
                let dir = num(5);
                let size = num(6);
                let hp = (num(8), num(9), num(10), num(11));
                let no_shadow = boo(12);
                let sw = num(13);
                let hp_stroke = (num(14), num(15), num(16), num(17));
                let no_cam = boo(18);
                if length <= 0.0 || size <= 0.0 {
                    return;
                }
                let sequence_plan = (|| {
                    let shape_v = Self::const_arg(raw_args, 0)?;
                    let start_v = Self::const_arg(raw_args, 1)?;
                    let length_c = if raw_args.get(2).is_none_or(Option::is_none) {
                        length
                    } else {
                        Self::const_arg(raw_args, 2)?.to_number()
                    };
                    let grid_v = Self::const_arg(raw_args, 7)?;
                    let stroke_v = Self::const_arg(raw_args, 13)?;
                    let start_c = start_v.to_number();
                    let grid_c = grid_v.to_number();
                    let stroke_c = stroke_v.to_number();
                    if length_c <= 0.0 {
                        return Some((
                            shape_v.to_scratch_string(),
                            grid_c,
                            1,
                            0.0,
                            self.project.stage.fps,
                        ));
                    }
                    let mut fps = self.project.stage.fps;
                    for section in &self.project.timeline.sections {
                        if section.start <= start_c && start_c < section.end {
                            if let Some(value) = section.fps
                                && value.is_finite()
                                && value > 0.0
                            {
                                fps = value;
                            }
                            break;
                        }
                    }
                    let frame_value = length_c * 60.0 / self.project.timeline.bpm * fps;
                    if !frame_value.is_finite() || frame_value <= 0.0 {
                        return None;
                    }
                    let frames = (frame_value.ceil().max(1.0) as u32).min(240);
                    let ratio = if stroke_c <= 0.0 {
                        0.0
                    } else {
                        let size_v = Self::const_arg(raw_args, 6)?;
                        let size_c = size_v.to_number();
                        if size_c == 0.0 {
                            0.0
                        } else {
                            stroke_c / size_c
                        }
                    };
                    Some((shape_v.to_scratch_string(), grid_c, frames, ratio, fps))
                })();
                if start < self.beat && self.beat < start + length {
                    if let Some((kind_c, grid_c, frames, ratio, fps)) = sequence_plan {
                        self.exec_shockwave_sequence(
                            block_id, &kind_c, start, length, x, y, dir, size, grid_c, hp,
                            no_shadow, sw, hp_stroke, no_cam, frames, ratio, fps,
                        );
                    } else {
                        let progress = (self.beat - start) / length;
                        let out5 = 1.0 - (1.0 - progress).powf(5.0);
                        let outer = size * out5;
                        let inner = if kind == "RB" {
                            outer * (1.0 - (1.0 - progress.sqrt()).powi(2))
                        } else {
                            size * (1.0 - (1.0 - progress).powf(3.6)) * out5
                        };
                        let inner_angle = -30.0 * (1.0 - progress.sqrt());
                        if !no_shadow {
                            self.exec_shockwave_draw(
                                &kind,
                                x + 5.0,
                                y - 5.0,
                                dir,
                                inner,
                                outer,
                                (0.0, 0.0, 0.0, 90.0),
                                no_cam,
                                inner_angle,
                            );
                        }
                        if sw > 0.0 {
                            self.exec_shockwave_draw(
                                &kind,
                                x,
                                y,
                                dir,
                                inner,
                                outer,
                                hp_stroke,
                                no_cam,
                                inner_angle,
                            );
                        }
                        if inner + sw < outer - sw {
                            self.exec_shockwave_draw(
                                &kind,
                                x,
                                y,
                                dir,
                                inner + sw,
                                outer - sw,
                                hp,
                                no_cam,
                                inner_angle,
                            );
                        }
                    }
                }
            }
            Builtin::Rotate => {
                let (x, y, angle, scale) = (num(0), num(1), num(2), num(3));
                let a = angle * std::f64::consts::PI / 180.0;
                let rx = scale * (x * a.cos() + y * a.sin());
                let ry = scale * (y * a.cos() - x * a.sin());
                write_out(self, env.as_deref_mut(), 0, Value::Num(rx));
                write_out(self, env, 1, Value::Num(ry));
            }
            Builtin::Distance => {
                let v = ((num(2) - num(0)).powi(2) + (num(3) - num(1)).powi(2)).sqrt();
                write_out(self, env, 0, Value::Num(v));
            }
            Builtin::Direction => {
                let v = direction_deg(num(0), num(1), num(2), num(3));
                write_out(self, env, 0, Value::Num(v));
            }
            Builtin::Clamp => {
                let mut v = num(0);
                if v < num(1) {
                    v = num(1);
                } else if num(2) < v {
                    v = num(2);
                }
                write_out(self, env, 0, Value::Num(v));
            }
            Builtin::Bezier => {
                let points = txt(0);
                let t = num(1);
                let (x, y) = bezier_eval(&points, t);
                write_out(self, env.as_deref_mut(), 0, Value::Num(x));
                write_out(self, env, 1, Value::Num(y));
            }
        }
    }

    fn exec_stmts(&mut self, stmts: &[Block], mut env: Option<&mut Env>) -> Flow {
        for block in stmts {
            self.steps += 1;
            if self.steps > 2_000_000 {
                panic!("解釈の回数が多すぎます");
            }
            match self.exec_stmt(block, env.as_deref_mut()) {
                Flow::Return => return Flow::Return,
                Flow::Normal => {}
            }
        }
        Flow::Normal
    }

    fn exec_stmt(&mut self, block: &Block, mut env: Option<&mut Env>) -> Flow {
        match &block.stmt {
            Stmt::Assign { to, how, value } => {
                let v = self.eval(value, env.as_deref());
                let index = to
                    .index
                    .as_ref()
                    .map(|idx| self.eval(idx, env.as_deref()).to_number());
                self.set_place_value(env, to, index, *how, v);
                Flow::Normal
            }
            Stmt::Push { list, value } => {
                let v = self.eval(value, env.as_deref());
                self.arrays.entry(list.clone()).or_default().push(v);
                Flow::Normal
            }
            Stmt::Clear { list } => {
                self.arrays.insert(list.clone(), Vec::new());
                Flow::Normal
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                let c = self.eval(cond, env.as_deref()).to_bool();
                if c {
                    self.exec_stmts(then, env)
                } else {
                    self.exec_stmts(otherwise, env)
                }
            }
            Stmt::Repeat { times, body } => {
                let n = self.eval(times, env.as_deref()).to_number();
                let count = if n > 0.0 { n.floor() as i64 } else { 0 };
                for _ in 0..count {
                    if matches!(self.exec_stmts(body, env.as_deref_mut()), Flow::Return) {
                        return Flow::Return;
                    }
                }
                Flow::Normal
            }
            Stmt::RepeatUntil { cond, body } => {
                loop {
                    let c = self.eval(cond, env.as_deref()).to_bool();
                    if c {
                        break;
                    }
                    if matches!(self.exec_stmts(body, env.as_deref_mut()), Flow::Return) {
                        return Flow::Return;
                    }
                    self.steps += 1;
                    if self.steps > 2_000_000 {
                        panic!("解釈の回数が多すぎます");
                    }
                }
                Flow::Normal
            }
            Stmt::Call {
                function,
                args,
                outputs,
            } => {
                let Some(func) = self
                    .project
                    .functions
                    .iter()
                    .find(|f| f.name == *function)
                    .cloned()
                else {
                    panic!("関数が見つかりません: {function}");
                };
                let mut arg_values = Vec::new();
                for arg in args {
                    arg_values.push(self.eval(arg, env.as_deref()));
                }
                let mut new_env = Env::default();
                for (i, param) in func.params.iter().enumerate() {
                    new_env.params.insert(
                        param.clone(),
                        arg_values
                            .get(i)
                            .cloned()
                            .unwrap_or(Value::Text(String::new())),
                    );
                }
                for local in &func.locals {
                    new_env.locals.insert(local.clone(), Value::Num(0.0));
                }
                for output_name in &func.outputs {
                    new_env.outputs.insert(output_name.clone(), Value::Num(0.0));
                }
                self.exec_stmts(&func.body.clone(), Some(&mut new_env));
                for (i, output_name) in func.outputs.iter().enumerate() {
                    if let Some(output) = outputs.get(i) {
                        let value = new_env
                            .outputs
                            .get(output_name)
                            .cloned()
                            .unwrap_or(Value::Num(0.0));
                        let index = match &output.to.index {
                            Some(idx) => {
                                let env_ref = env.as_deref();
                                Some(self.eval(idx, env_ref).to_number())
                            }
                            None => None,
                        };
                        let place = output.to.clone();
                        let how = output.how;
                        self.set_place_value(env.as_deref_mut(), &place, index, how, value);
                    }
                }
                Flow::Normal
            }
            Stmt::Builtin {
                builtin,
                args,
                outputs,
            } => {
                self.exec_builtin(*builtin, args, outputs, env, block.id.0);
                Flow::Normal
            }
            Stmt::Return => Flow::Return,
            Stmt::Comment { .. } => Flow::Normal,
        }
    }

    fn run(&mut self) {
        // 配列の初期化。
        for var in &self.project.vars {
            if let VarKind::Array { len } = var.kind {
                self.arrays
                    .insert(var.name.clone(), vec![Value::Text(String::new()); len]);
            }
        }
        self.reset_frame_state();
        self.set_clocks(0.0);
        let init = self.project.init.clone();
        self.exec_stmts(&init, None);
        let init_scalars = self.scalars.clone();
        let init_arrays = self.arrays.clone();
        let tl = self.project.timeline.clone();
        let fps = self.project.stage.fps;
        let end_sec = tl.offset + tl.end * 60.0 / tl.bpm;
        let mut frame = 0i64;
        while fps > 0.0 && frame as f64 / fps < end_sec {
            self.scalars = init_scalars.clone();
            self.arrays = init_arrays.clone();
            self.effects = [0.0; 7];
            self.set_clocks(frame as f64 / fps);
            let frame_body = self.project.frame.clone();
            self.exec_stmts(&frame_body, None);
            frame += 1;
        }
    }
}

fn front_value(v: f64) -> Value {
    Value::Num(v)
}

fn cos_deg(d: f64) -> f64 {
    (d * std::f64::consts::PI / 180.0).cos()
}

fn atan_deg(v: f64) -> f64 {
    v.atan() * 180.0 / std::f64::consts::PI
}

fn direction_deg(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    atan_deg((x2 - x1) / (y2 - y1)) + if y1 > y2 { 180.0 } else { 0.0 }
}

fn bezier_eval(points: &str, t: f64) -> (f64, f64) {
    let mut values: Vec<f64> = Vec::new();
    for part in points.split(',') {
        values.push(part.trim().parse::<f64>().unwrap_or(0.0));
    }
    if !values.is_empty() {
        values.pop();
    }
    let reduce = |mut vals: Vec<f64>| -> f64 {
        while vals.len() > 1 {
            let mut next = Vec::new();
            for i in 0..vals.len() - 1 {
                next.push((1.0 - t) * vals[i] + t * vals[i + 1]);
            }
            vals = next;
        }
        vals.first().copied().unwrap_or(0.0)
    };
    let xs: Vec<f64> = values.iter().step_by(2).copied().collect();
    let ys: Vec<f64> = values.iter().skip(1).step_by(2).copied().collect();
    (reduce(xs), reduce(ys))
}

fn interpret(project: Project) -> Vec<Stamp> {
    // Bezier は x と y を別々に計算する必要があるため、プロジェクト側で
    // それぞれの系列を持つ。ここでは通常の (x系列, y系列) の組として扱う。
    let mut interp = Interp::new(project);
    interp.run();
    interp.stamps
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/sb3test".to_owned());
    std::fs::create_dir_all(&out_dir).unwrap();
    let cases: Vec<Project> = vec![
        queue_case(),
        shapes_case(),
        math_case(),
        funcs_case(),
        shock_case(),
        reset_case(),
        costume_case(),
        costume_internal_case(),
        cast_clock_case(),
        shapes_parity_case(),
        flag_lines_case(),
        shared_effect_case(),
        shock_gap_case(),
        draw_edges_case(),
        camera_cache_case(),
        hsva_state_case(),
        effect_state_case(),
        hsva_alpha_text_case(),
    ];
    for project in &cases {
        let name = project.name.clone();
        let file = EzFile {
            project: project.clone(),
            assets: assets(),
        };
        let output = ez_build::build(&file, &ez_build::BuildOptions::default())
            .unwrap_or_else(|errors| panic!("{name} のビルドに失敗: {errors:?}"));
        std::fs::write(format!("{out_dir}/{name}.sb3"), &output.sb3).unwrap();
        let stamps = interpret(project.clone());
        let json = serde_json::to_string(&serde_json::json!({
            "fps": project.stage.fps,
            "stamps": stamps,
        }))
        .unwrap();
        std::fs::write(format!("{out_dir}/{name}.expected.json"), json).unwrap();
        eprintln!("{name}: {} stamps", stamps.len());
    }
}
