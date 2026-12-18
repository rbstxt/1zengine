use std::sync::Arc;

use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Costume, DrawKind, Expr, FORMAT, Function,
    FunctionRole, MathOp, Output, Place, Project, Section, Stage, Stmt, Timeline, Var, VarKind,
};
use ez_curve::{Curve, CurveKind};
use ez_vm::{Diagnostic, Machine, Program, Value};

fn project(vars: Vec<Var>, init: Vec<Block>, frame: Vec<Block>) -> Project {
    bare(
        vars,
        vec![],
        init,
        frame,
        vec![],
        Timeline::default_for_test(),
    )
}

fn bare(
    vars: Vec<Var>,
    functions: Vec<Function>,
    init: Vec<Block>,
    frame: Vec<Block>,
    costumes: Vec<Costume>,
    timeline: Timeline,
) -> Project {
    Project {
        format: FORMAT,
        name: "t".into(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 30.0,
        },
        timeline,
        vars,
        functions,
        init,
        frame,
        costumes,
        sounds: vec![],
    }
}

trait TimelineTest {
    fn default_for_test() -> Self;
}

impl TimelineTest for Timeline {
    fn default_for_test() -> Self {
        Self {
            bpm: 60.0,
            offset: 0.0,
            end: 100.0,
            music: None,
            sync: vec![],
            sections: vec![],
            lyrics: vec![],
        }
    }
}

fn var(name: &str, kind: VarKind) -> Var {
    Var {
        name: name.into(),
        kind,
    }
}

fn costume(name: &str) -> Costume {
    Costume {
        group: None,
        name: name.into(),
        file: format!("{name}.svg"),
        center: [0.0, 0.0],
        size: [10.0, 10.0],
    }
}

fn block(id: u32, stmt: Stmt) -> Block {
    Block {
        id: BlockId(id),
        stmt,
    }
}

fn num(value: f64) -> Expr {
    Expr::Num { value }
}

fn text(value: &str) -> Expr {
    Expr::Text {
        value: value.into(),
    }
}

fn place(name: &str) -> Place {
    Place {
        var: name.into(),
        index: None,
    }
}

fn at(name: &str, index: f64) -> Place {
    Place {
        var: name.into(),
        index: Some(Box::new(num(index))),
    }
}

fn read(name: &str) -> Expr {
    Expr::Read { place: place(name) }
}

fn read_at(name: &str, index: f64) -> Expr {
    Expr::Read {
        place: at(name, index),
    }
}

fn set(name: &str, value: Expr) -> Stmt {
    Stmt::Assign {
        to: place(name),
        how: Assign::Set,
        value,
    }
}

fn add(name: &str, value: Expr) -> Stmt {
    Stmt::Assign {
        to: place(name),
        how: Assign::Add,
        value,
    }
}

fn bin(kind: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind,
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn out(name: &str) -> Output {
    Output {
        to: place(name),
        how: Assign::Set,
    }
}

fn out_how(name: &str, how: Assign) -> Output {
    Output {
        to: place(name),
        how,
    }
}

fn func(
    name: &str,
    params: &[&str],
    outputs: &[&str],
    locals: &[&str],
    body: Vec<Block>,
) -> Function {
    Function {
        name: name.into(),
        params: params.iter().map(|item| (*item).into()).collect(),
        template: None,
        outputs: outputs.iter().map(|item| (*item).into()).collect(),
        locals: locals.iter().map(|item| (*item).into()).collect(),
        body,
        role: FunctionRole::User,
    }
}

fn builtin(id: u32, builtin: Builtin, args: Vec<Option<Expr>>, outputs: Vec<Output>) -> Block {
    block(
        id,
        Stmt::Builtin {
            builtin,
            args,
            outputs,
        },
    )
}

fn some(expr: Expr) -> Option<Expr> {
    Some(expr)
}

fn run(project: Project, seconds: f64) -> (Machine, Vec<ez_core::DrawCommand>) {
    let program = Program::compile(&project).unwrap_or_else(|err| panic!("{err:?}"));
    let mut machine = Machine::new(Arc::new(program)).unwrap();
    let mut out = Vec::new();
    machine.frame(seconds, &mut out).unwrap();
    (machine, out)
}

fn num_of(machine: &Machine, name: &str) -> f64 {
    match machine.value(name, None) {
        Some(Value::Num(value)) => value,
        other => panic!("{name} {other:?}"),
    }
}

fn messages(project: &Project) -> Vec<Diagnostic> {
    match Program::compile(project) {
        Ok(_) => panic!("診断が出るはずです"),
        Err(err) => err,
    }
}

fn has(diags: &[Diagnostic], text: &str) -> bool {
    diags.iter().any(|item| item.message.contains(text))
}

#[test]
fn cleared_lists_are_restored_before_each_frame() {
    let init = vec![block(
        1,
        Stmt::Push {
            list: "xs".into(),
            value: num(1.0),
        },
    )];
    let frame = vec![
        block(2, set("n", Expr::ListLength { list: "xs".into() })),
        block(3, Stmt::Clear { list: "xs".into() }),
    ];
    let vars = vec![var("xs", VarKind::List), var("n", VarKind::Scalar)];
    let project = project(vars, init, frame);
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let mut out = Vec::new();
    for seconds in [0.0, 1.0, 2.0] {
        machine.frame(seconds, &mut out).unwrap();
        assert_eq!(num_of(&machine, "n"), 1.0);
    }
}

#[test]
fn chunked_init_matches_uninterrupted_init_inside_calls() {
    let fill = func(
        "fill",
        &[],
        &["out"],
        &[],
        vec![
            block(1, set("out", num(0.0))),
            block(
                6,
                Stmt::Repeat {
                    times: num(1_000.0),
                    body: vec![block(2, add("out", num(1.0)))],
                },
            ),
        ],
    );
    let init = vec![block(
        3,
        Stmt::Call {
            function: "fill".into(),
            args: vec![],
            outputs: vec![out("x")],
        },
    )];
    let frame = vec![
        block(4, add("x", num(1.0))),
        builtin(
            5,
            Builtin::Queue,
            vec![
                some(read("x")),
                some(num(0.0)),
                some(num(90.0)),
                some(num(100.0)),
                some(text("a")),
            ],
            vec![],
        ),
    ];
    let project = bare(
        vec![var("x", VarKind::Scalar)],
        vec![fill],
        init,
        frame,
        vec![costume("a")],
        Timeline::default_for_test(),
    );
    let program = Arc::new(Program::compile(&project).unwrap());
    let mut whole = Machine::new(Arc::clone(&program)).unwrap();
    let mut chunked = Machine::start_init(program);

    let mut chunks = 0;
    while !chunked.run_init_chunk(1).unwrap() {
        chunks += 1;
        assert!(chunks < 10_000, "initが終わりません");
    }
    assert!(chunks > 1_000, "呼び出しの中で止まっていません");

    assert_eq!(num_of(&whole, "x"), 1_000.0);
    assert_eq!(num_of(&chunked, "x"), num_of(&whole, "x"));
    let mut chunked_out = Vec::new();
    let mut whole_out = Vec::new();
    chunked.frame(0.0, &mut chunked_out).unwrap();
    whole.frame(0.0, &mut whole_out).unwrap();
    assert_eq!(chunked_out, whole_out);
    assert!(!chunked_out.is_empty());
    assert_eq!(num_of(&chunked, "x"), num_of(&whole, "x"));
}

#[test]
fn with_program_reuses_init_only_when_input_is_same() {
    let vars = vec![var("x", VarKind::Scalar), var("xs", VarKind::List)];
    let init = vec![
        block(
            1,
            Stmt::Push {
                list: "xs".into(),
                value: num(7.0),
            },
        ),
        block(2, set("x", num(5.0))),
    ];
    let frame = vec![block(3, set("x", bin(BinaryOp::Add, read("x"), num(1.0))))];
    let first_project = project(vars.clone(), init.clone(), frame);
    let mut first = Machine::new(Arc::new(Program::compile(&first_project).unwrap())).unwrap();
    first.frame(0.0, &mut Vec::new()).unwrap();
    assert_eq!(num_of(&first, "x"), 6.0);

    let edited_frame = vec![block(3, set("x", bin(BinaryOp::Add, read("x"), num(2.0))))];
    let edited = project(vars.clone(), init.clone(), edited_frame);
    let mut reused =
        Machine::with_program(first, Arc::new(Program::compile(&edited).unwrap())).unwrap();
    assert!(reused.reused_init());
    reused.frame(0.0, &mut Vec::new()).unwrap();
    assert_eq!(num_of(&reused, "x"), 7.0);
    assert!(matches!(
        reused.value("xs", Some(1)),
        Some(Value::Num(value)) if value == 7.0
    ));

    let changed_init = project(vars, vec![block(2, set("x", num(9.0)))], vec![]);
    let fresh =
        Machine::with_program(reused, Arc::new(Program::compile(&changed_init).unwrap())).unwrap();
    assert!(!fresh.reused_init());
    assert_eq!(num_of(&fresh, "x"), 9.0);
}

fn reuse_init(before: &Project, after: &Project) -> bool {
    let first = Machine::new(Arc::new(Program::compile(before).unwrap())).unwrap();
    Machine::with_program(first, Arc::new(Program::compile(after).unwrap()))
        .unwrap()
        .reused_init()
}

fn paint_function(y: f64, extra: Option<f64>) -> Function {
    let y = extra.map_or_else(|| num(y), |extra| bin(BinaryOp::Add, num(y), num(extra)));
    func(
        "paint",
        &[],
        &[],
        &[],
        vec![builtin(
            20,
            Builtin::Queue,
            vec![
                some(bin(
                    BinaryOp::Add,
                    read("x"),
                    Expr::Clock { clock: Clock::Beat },
                )),
                some(y),
                some(num(90.0)),
                some(num(100.0)),
                some(text("a")),
            ],
            vec![],
        )],
    )
}

fn paint_project_with_extra(y: f64, extra: Option<f64>) -> Project {
    bare(
        vec![var("x", VarKind::Scalar)],
        vec![paint_function(y, extra)],
        vec![block(1, set("x", num(5.0)))],
        vec![block(
            2,
            Stmt::Call {
                function: "paint".into(),
                args: vec![],
                outputs: vec![],
            },
        )],
        vec![costume("a")],
        Timeline::default_for_test(),
    )
}

fn paint_project(y: f64) -> Project {
    paint_project_with_extra(y, None)
}

fn assert_reused_matches_fresh(before: Project, after: Project) {
    let first = Machine::new(Arc::new(Program::compile(&before).unwrap())).unwrap();
    let program = Arc::new(Program::compile(&after).unwrap());
    let mut reused = Machine::with_program(first, Arc::clone(&program)).unwrap();
    assert!(reused.reused_init());
    let mut fresh = Machine::new(program).unwrap();

    for seconds in [0.0, 0.5, 1.25] {
        let mut reused_out = Vec::new();
        let mut fresh_out = Vec::new();
        reused.frame(seconds, &mut reused_out).unwrap();
        fresh.frame(seconds, &mut fresh_out).unwrap();
        assert_eq!(reused_out, fresh_out);
        assert!(!reused_out.is_empty());
    }
}

#[test]
fn frame_side_function_edit_reuses_init_and_matches_fresh_frames() {
    assert_reused_matches_fresh(paint_project(23.25), paint_project(24.5));
}

#[test]
fn frame_constant_count_increase_and_decrease_reuse_init() {
    assert_reused_matches_fresh(
        paint_project_with_extra(2.0, None),
        paint_project_with_extra(2.0, Some(0.5)),
    );
    assert_reused_matches_fresh(
        paint_project_with_extra(3.0, Some(0.5)),
        paint_project_with_extra(3.0, None),
    );
}

#[test]
fn init_function_layout_and_costume_inputs_stop_init_reuse() {
    let setup_project = |value: f64| {
        bare(
            vec![var("x", VarKind::Scalar)],
            vec![func(
                "setup",
                &[],
                &["out"],
                &[],
                vec![block(1, set("out", num(value)))],
            )],
            vec![block(
                2,
                Stmt::Call {
                    function: "setup".into(),
                    args: vec![],
                    outputs: vec![out("x")],
                },
            )],
            vec![],
            vec![],
            Timeline::default_for_test(),
        )
    };
    assert!(!reuse_init(&setup_project(1.0), &setup_project(2.0)));

    let typed_project = |value: Expr| {
        project(
            vec![var("x", VarKind::Scalar)],
            vec![],
            vec![block(3, set("x", value))],
        )
    };
    assert!(!reuse_init(
        &typed_project(num(1.0)),
        &typed_project(text("1"))
    ));

    let mut costumed = bare(
        vec![],
        vec![],
        vec![builtin(
            4,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(90.0)),
                some(num(100.0)),
                some(text("a")),
            ],
            vec![],
        )],
        vec![],
        vec![costume("a")],
        Timeline::default_for_test(),
    );
    let before = costumed.clone();
    costumed.costumes[0].size = [11.0, 10.0];
    assert!(!reuse_init(&before, &costumed));
}

#[test]
fn casts_compare_and_math() {
    let frame = vec![
        block(1, set("added", bin(BinaryOp::Add, text(""), num(1.0)))),
        block(2, set("same", bin(BinaryOp::Eq, text("A"), text("a")))),
        block(3, set("blank", bin(BinaryOp::Eq, text(""), num(0.0)))),
        block(4, set("wrapped", bin(BinaryOp::Mod, num(-5.0), num(3.0)))),
        block(5, set("neg_mod", bin(BinaryOp::Mod, num(5.0), num(-3.0)))),
        block(
            6,
            set(
                "rounded",
                Expr::Math {
                    kind: MathOp::Round,
                    a: Box::new(num(-1.5)),
                },
            ),
        ),
        block(
            7,
            set(
                "sine",
                Expr::Math {
                    kind: MathOp::Sin,
                    a: Box::new(num(90.0)),
                },
            ),
        ),
        block(8, set("nan", bin(BinaryOp::Div, num(0.0), num(0.0)))),
        block(9, set("after", bin(BinaryOp::Add, read("nan"), num(1.0)))),
        block(
            10,
            set("letter", bin(BinaryOp::LetterOf, num(2.0), text("ab"))),
        ),
        block(
            11,
            set("has", bin(BinaryOp::Contains, text("Hello"), text("ELL"))),
        ),
        block(
            12,
            set(
                "no",
                Expr::Not {
                    a: Box::new(num(0.0)),
                },
            ),
        ),
        block(13, set("both", bin(BinaryOp::And, num(0.0), num(5.0)))),
        block(14, set("either", bin(BinaryOp::Or, num(1.0), num(0.0)))),
    ];
    let names = [
        "added", "same", "blank", "wrapped", "neg_mod", "rounded", "sine", "nan", "after",
        "letter", "has", "no", "both", "either",
    ];
    let vars = names
        .iter()
        .map(|name| var(name, VarKind::Scalar))
        .collect();
    let (machine, _) = run(project(vars, vec![], frame), 0.0);
    assert_eq!(num_of(&machine, "added"), 1.0);
    assert_eq!(machine.value("same", None), Some(Value::Bool(true)));
    assert_eq!(machine.value("blank", None), Some(Value::Bool(false)));
    assert_eq!(num_of(&machine, "wrapped"), 1.0);
    assert_eq!(num_of(&machine, "neg_mod"), -1.0);
    assert_eq!(num_of(&machine, "rounded"), -1.0);
    assert_eq!(num_of(&machine, "sine"), 1.0);
    assert!(num_of(&machine, "nan").is_nan());
    assert_eq!(num_of(&machine, "after"), 1.0);
    assert_eq!(machine.value("letter", None), Some(Value::Text("b".into())));
    assert_eq!(machine.value("has", None), Some(Value::Bool(true)));
    assert_eq!(machine.value("no", None), Some(Value::Bool(true)));
    assert_eq!(machine.value("both", None), Some(Value::Bool(false)));
    assert_eq!(machine.value("either", None), Some(Value::Bool(true)));
}

#[test]
fn empty_boolean_inputs_are_false() {
    let frame = vec![
        block(
            1,
            Stmt::If {
                cond: text(""),
                then: vec![block(2, set("x", num(1.0)))],
                otherwise: vec![block(3, set("x", num(2.0)))],
            },
        ),
        block(
            4,
            set(
                "not_empty",
                Expr::Not {
                    a: Box::new(text("")),
                },
            ),
        ),
        block(5, set("and_empty", bin(BinaryOp::And, text(""), num(1.0)))),
    ];
    let vars = vec![
        var("x", VarKind::Scalar),
        var("not_empty", VarKind::Scalar),
        var("and_empty", VarKind::Scalar),
    ];
    let (machine, _) = run(project(vars, vec![], frame), 0.0);
    assert_eq!(num_of(&machine, "x"), 2.0);
    assert_eq!(machine.value("not_empty", None), Some(Value::Bool(true)));
    assert_eq!(machine.value("and_empty", None), Some(Value::Bool(false)));
}

#[test]
fn functions_locals_and_repeat_are_frame_local() {
    let functions = vec![func(
        "bump",
        &["p"],
        &["out"],
        &["n"],
        vec![
            block(1, add("n", num(1.0))),
            block(
                2,
                set(
                    "out",
                    bin(BinaryOp::Add, Expr::Arg { name: "p".into() }, read("n")),
                ),
            ),
        ],
    )];
    let frame = vec![
        block(3, set("x", num(0.0))),
        block(
            4,
            Stmt::Repeat {
                times: num(3.0),
                body: vec![block(5, add("x", num(1.0)))],
            },
        ),
        block(
            6,
            Stmt::Call {
                function: "bump".into(),
                args: vec![num(4.0)],
                outputs: vec![out("a")],
            },
        ),
        block(
            7,
            Stmt::Call {
                function: "bump".into(),
                args: vec![num(4.0)],
                outputs: vec![out("b")],
            },
        ),
    ];
    let vars = ["x", "a", "b"]
        .map(|name| var(name, VarKind::Scalar))
        .to_vec();
    let project = bare(
        vars,
        functions,
        vec![],
        frame,
        vec![],
        Timeline::default_for_test(),
    );
    let program = Arc::new(Program::compile(&project).unwrap());
    let mut machine = Machine::new(Arc::clone(&program)).unwrap();
    let mut out = Vec::new();
    for seconds in [0.0, 2.0, 0.5] {
        machine.frame(seconds, &mut out).unwrap();
        assert_eq!(num_of(&machine, "x"), 3.0);
        assert_eq!(num_of(&machine, "a"), 5.0);
        assert_eq!(num_of(&machine, "b"), 5.0);
    }
}

#[test]
fn frames_do_not_keep_writes() {
    let init = vec![
        block(1, set("x", num(1.0))),
        block(
            2,
            Stmt::Assign {
                to: at("a", 1.0),
                how: Assign::Set,
                value: num(1.0),
            },
        ),
        block(
            3,
            Stmt::Push {
                list: "xs".into(),
                value: num(1.0),
            },
        ),
    ];
    let frame = vec![
        block(4, add("x", num(1.0))),
        block(
            5,
            Stmt::Assign {
                to: at("a", 1.0),
                how: Assign::Add,
                value: num(1.0),
            },
        ),
        block(
            6,
            Stmt::Assign {
                to: at("a", 2.0),
                how: Assign::Set,
                value: num(5.0),
            },
        ),
        block(
            7,
            Stmt::Push {
                list: "xs".into(),
                value: num(2.0),
            },
        ),
        block(8, set("n", Expr::ListLength { list: "xs".into() })),
        block(9, set("oob", read_at("a", 9.0))),
    ];
    let vars = vec![
        var("x", VarKind::Scalar),
        var("a", VarKind::Array { len: 2 }),
        var("xs", VarKind::List),
        var("n", VarKind::Scalar),
        var("oob", VarKind::Scalar),
    ];
    let project = project(vars, init, frame);
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    assert_eq!(num_of(&machine, "x"), 1.0);
    let mut out = Vec::new();
    for seconds in [3.0, 0.0, 1.0] {
        machine.frame(seconds, &mut out).unwrap();
        assert_eq!(num_of(&machine, "x"), 2.0);
        assert_eq!(machine.value("a", Some(1)), Some(Value::Num(2.0)));
        assert_eq!(machine.value("a", Some(2)), Some(Value::Num(5.0)));
        assert_eq!(num_of(&machine, "n"), 2.0);
        assert_eq!(machine.value("xs", Some(1)), Some(Value::Num(1.0)));
        assert_eq!(machine.value("xs", Some(2)), Some(Value::Num(2.0)));
        assert_eq!(machine.value("oob", None), Some(Value::Text(String::new())));
        assert_eq!(machine.value("a", Some(9)), None);
    }
}

#[test]
fn standard_blocks_camera_and_effects() {
    let costumes = vec![costume("a"), costume("b"), costume("Shapes//2")];
    let frame = vec![
        builtin(
            1,
            Builtin::Effect,
            vec![
                some(num(50.0)),
                some(num(1.0)),
                some(num(2.0)),
                some(num(7.0)),
            ],
            vec![],
        ),
        builtin(
            2,
            Builtin::Queue,
            vec![
                some(num(1.0)),
                some(num(2.0)),
                some(num(90.0)),
                some(num(100.0)),
                some(text("b")),
            ],
            vec![],
        ),
        builtin(
            3,
            Builtin::Cbg,
            vec![some(num(0.0)), some(num(3.0)), some(num(4.0))],
            vec![],
        ),
        builtin(
            4,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(90.0)),
                some(num(100.0)),
                some(text("b")),
            ],
            vec![],
        ),
        builtin(
            5,
            Builtin::HsvaQueue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(90.0)),
                some(num(100.0)),
                some(text("a")),
                some(num(1.0)),
                some(num(1.0)),
                some(num(0.0)),
                some(num(100.0)),
                some(num(100.0)),
                some(num(0.0)),
            ],
            vec![],
        ),
        builtin(
            5,
            Builtin::Line,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(2.0)),
                some(num(0.0)),
                some(num(0.0)),
                some(num(100.0)),
                some(num(0.0)),
                None,
                some(num(1.0)),
                some(num(1.0)),
            ],
            vec![],
        ),
        builtin(
            6,
            Builtin::Arc,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(100.0)),
                some(num(40.0)),
                some(num(30.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(100.0)),
                some(num(100.0)),
                some(num(0.0)),
                some(num(1.0)),
            ],
            vec![],
        ),
        builtin(
            7,
            Builtin::Shape,
            vec![
                some(text("Rect")),
                some(num(0.0)),
                some(num(0.0)),
                some(num(0.0)),
                some(num(20.0)),
                some(num(90.0)),
                some(num(0.0)),
                some(num(0.0)),
                some(num(100.0)),
                some(num(0.0)),
                some(num(1.0)),
            ],
            vec![],
        ),
        block(8, set("camera.zoom", num(2.0))),
        builtin(
            9,
            Builtin::Queue,
            vec![
                some(num(1.0)),
                some(num(2.0)),
                some(num(90.0)),
                some(num(100.0)),
                some(text("a")),
            ],
            vec![],
        ),
        builtin(
            10,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(0.0)),
                some(text("a")),
            ],
            vec![],
        ),
        builtin(
            11,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(f64::INFINITY)),
                some(text("a")),
                some(num(1.0)),
            ],
            vec![],
        ),
        builtin(
            12,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(-10.0)),
                some(text("a")),
                some(num(1.0)),
            ],
            vec![],
        ),
        builtin(
            13,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(100.0)),
                some(bin(BinaryOp::Join, text("Shapes//"), num(2.0))),
                some(num(1.0)),
            ],
            vec![],
        ),
        builtin(
            14,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(100.0)),
                some(text("nope")),
                some(num(1.0)),
            ],
            vec![],
        ),
        builtin(
            15,
            Builtin::Rotate,
            vec![
                some(num(1.0)),
                some(num(0.0)),
                some(num(90.0)),
                some(num(2.0)),
            ],
            vec![out("rx"), out("ry")],
        ),
        builtin(
            16,
            Builtin::Distance,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(3.0)),
                some(num(4.0)),
            ],
            vec![out("dist")],
        ),
        builtin(
            17,
            Builtin::Direction,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(1.0)),
                some(num(0.0)),
            ],
            vec![out("dir")],
        ),
        builtin(
            18,
            Builtin::Clamp,
            vec![some(num(5.0)), some(num(0.0)), some(num(1.0))],
            vec![out("clamped")],
        ),
        builtin(
            19,
            Builtin::Bezier,
            vec![some(text("0,0,0,0,10,0,10,0")), some(num(0.5))],
            vec![out("bx"), out("by")],
        ),
        builtin(
            20,
            Builtin::Line,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(0.0)),
                some(num(100.0)),
                some(num(0.0)),
                some(num(1.0)),
                None,
                some(num(1.0)),
            ],
            vec![],
        ),
    ];
    let vars = [
        "camera.zoom",
        "rx",
        "ry",
        "dist",
        "dir",
        "clamped",
        "bx",
        "by",
    ]
    .map(|name| var(name, VarKind::Scalar))
    .to_vec();
    let (machine, out) = run(
        bare(
            vars,
            vec![],
            vec![],
            frame,
            costumes,
            Timeline::default_for_test(),
        ),
        0.0,
    );
    let queue = &out[0];
    assert_eq!(queue.kind, DrawKind::Costume as u32);
    assert_eq!(queue.costume, 1);
    assert_eq!(queue.b[0], 100.0);
    assert_eq!(queue.b[1], 7.0);
    assert_eq!(queue.c[2], 2.0);
    let after = &out[1];
    assert_eq!(after.b[0], 0.0);
    assert_eq!(after.b[1], 7.0);
    assert_eq!(after.c[1], 3.0);
    assert_eq!(after.c[2], 4.0);
    let tint = &out[2];
    assert_eq!(tint.kind, DrawKind::Tint as u32);
    assert_eq!(tint.c[0], 1.0);
    assert_eq!(tint.c[3], 1.0);
    let soft = &out[3];
    assert_eq!(soft.kind, DrawKind::SoftLine as u32);
    assert_eq!(soft.b[0], 7.0);
    assert_eq!(soft.b[1], 0.0);
    assert!((soft.c[3] - 0.4).abs() < 1e-5);
    let arc = &out[4];
    assert_eq!(arc.kind, DrawKind::Arc as u32);
    assert_eq!(arc.a[2], 5.0);
    assert_eq!(arc.a[3], 15.0);
    assert_eq!(arc.b[0], 40.0);
    assert_eq!(arc.b[1], 100.0);
    assert_eq!(arc.b[2], 0.0);
    assert_eq!(arc.b[3], 0.0);
    let shape = &out[5];
    assert_eq!(shape.kind, DrawKind::Shape as u32);
    assert_eq!(shape.a[2], 0.0);
    assert_eq!(shape.a[3], 10.0);
    assert_eq!(shape.b[0], 90.0);
    assert_eq!(shape.b[2], 0.0);
    assert_eq!(shape.b[3], 0.0);
    let zoomed = &out[6];
    assert_eq!(zoomed.a[0], 2.0);
    assert_eq!(zoomed.a[1], 4.0);
    assert_eq!(zoomed.a[2], 200.0);
    let names: Vec<u32> = out.iter().map(|cmd| cmd.costume).collect();
    assert!(names.contains(&2), "Shapes//2");
    assert!(out.iter().any(|cmd| cmd.a[2] == -10.0));
    assert!(!out.iter().any(|cmd| cmd.a[2].is_infinite()));
    assert_eq!(machine.diagnostics().len(), 1);
    assert!(machine.diagnostics()[0].message.contains("nope"));
    let mut again = Vec::new();
    let mut machine = machine;
    machine.frame(0.0, &mut again).unwrap();
    assert_eq!(machine.diagnostics().len(), 1);
    assert_eq!(num_of(&machine, "rx"), 0.0);
    assert_eq!(num_of(&machine, "ry"), -2.0);
    assert_eq!(num_of(&machine, "dist"), 5.0);
    assert_eq!(num_of(&machine, "dir"), 90.0);
    assert_eq!(num_of(&machine, "clamped"), 1.0);
    assert_eq!(num_of(&machine, "bx"), 5.0);
    assert_eq!(num_of(&machine, "by"), 0.0);
    let fans: Vec<_> = again
        .iter()
        .filter(|cmd| {
            cmd.kind == DrawKind::Arc as u32 && cmd.a[2] == 0.0 && cmd.a[3] > 6.0 && cmd.a[3] < 8.0
        })
        .collect();
    assert_eq!(fans.len(), 2);
    assert!((fans[0].a[3] - 7.071_068).abs() < 1e-3);
}

#[test]
fn effect_resets_each_frame() {
    let frame = vec![
        block(
            1,
            Stmt::If {
                cond: bin(BinaryOp::Lt, Expr::Clock { clock: Clock::Beat }, num(1.0)),
                then: vec![builtin(
                    2,
                    Builtin::Effect,
                    vec![None, None, some(num(50.0))],
                    vec![],
                )],
                otherwise: vec![],
            },
        ),
        builtin(
            3,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(10.0)),
                some(text("a")),
                some(num(1.0)),
            ],
            vec![],
        ),
    ];
    let project = bare(
        vec![],
        vec![],
        vec![],
        frame,
        vec![costume("a")],
        Timeline::default_for_test(),
    );
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let mut out = Vec::new();
    machine.frame(0.0, &mut out).unwrap();
    assert_eq!(out[0].c[2], 50.0);
    machine.frame(2.0, &mut out).unwrap();
    assert_eq!(out[0].c[2], 0.0);
}

#[test]
fn section_fps_quantizes_after_choosing_section() {
    let timeline = Timeline {
        bpm: 60.0,
        offset: 0.0,
        end: 10.0,
        music: None,
        sync: vec![],
        sections: vec![
            Section {
                name: "a".into(),
                start: 0.0,
                end: 1.0,
                fps: Some(1.0),
            },
            Section {
                name: "b".into(),
                start: 1.0,
                end: 10.0,
                fps: None,
            },
        ],
        lyrics: vec![
            ez_core::Lyric {
                beat: 0.5,
                costume: String::new(),
            },
            ez_core::Lyric {
                beat: 1.0,
                costume: String::new(),
            },
            ez_core::Lyric {
                beat: 2.0,
                costume: String::new(),
            },
        ],
    };
    let frame = vec![
        block(
            1,
            set(
                "s",
                Expr::Clock {
                    clock: Clock::Seconds,
                },
            ),
        ),
        block(2, set("b", Expr::Clock { clock: Clock::Beat })),
        block(
            3,
            set(
                "sec",
                Expr::Clock {
                    clock: Clock::Section,
                },
            ),
        ),
        block(
            4,
            set(
                "ly",
                Expr::Clock {
                    clock: Clock::Lyric,
                },
            ),
        ),
    ];
    let vars = ["s", "b", "sec", "ly"]
        .map(|name| var(name, VarKind::Scalar))
        .to_vec();
    let project = bare(vars, vec![], vec![], frame, vec![], timeline);
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let mut out = Vec::new();
    machine.frame(0.9, &mut out).unwrap();
    assert_eq!(num_of(&machine, "sec"), 1.0);
    assert_eq!(num_of(&machine, "s"), 0.0);
    assert_eq!(num_of(&machine, "b"), 0.0);
    assert_eq!(num_of(&machine, "ly"), 0.0);
    machine.frame(1.5, &mut out).unwrap();
    assert_eq!(num_of(&machine, "sec"), 2.0);
    assert_eq!(num_of(&machine, "b"), 1.5);
    assert_eq!(num_of(&machine, "ly"), 2.0);
    machine.frame(2.0, &mut out).unwrap();
    assert_eq!(num_of(&machine, "ly"), 3.0);
}

#[test]
fn easing_length_zero_batch_and_inout_mul() {
    let frame = vec![
        builtin(
            1,
            Builtin::Easing,
            vec![
                some(text("In")),
                some(num(0.0)),
                some(num(0.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(1.0)),
            ],
            vec![out("at_start")],
        ),
        builtin(
            2,
            Builtin::Easing,
            vec![
                some(text("InOut")),
                some(num(0.0)),
                some(num(2.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(1.0)),
            ],
            vec![out("mid")],
        ),
        block(3, set("scaled", num(4.0))),
        builtin(
            4,
            Builtin::Easing,
            vec![
                some(text("InOut")),
                some(num(0.0)),
                some(num(2.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(1.0)),
            ],
            vec![out_how("scaled", Assign::Mul)],
        ),
        builtin(
            5,
            Builtin::BatchEasing,
            vec![
                some(num(3.0)),
                some(text("In")),
                some(num(0.0)),
                some(num(1.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(1.0)),
                some(num(1.0)),
                some(num(1.0)),
                some(text("forward")),
                some(num(1.0)),
            ],
            vec![Output {
                to: at("forward", 1.0),
                how: Assign::Set,
            }],
        ),
        builtin(
            6,
            Builtin::BatchEasing,
            vec![
                some(num(3.0)),
                some(text("In")),
                some(num(0.0)),
                some(num(1.0)),
                some(num(0.0)),
                some(num(10.0)),
                some(num(0.0)),
                some(num(1.0)),
                some(num(1.0)),
                some(num(1.0)),
                some(text("backward")),
                some(num(1.0)),
            ],
            vec![Output {
                to: at("back", 1.0),
                how: Assign::Set,
            }],
        ),
    ];
    let vars = vec![
        var("at_start", VarKind::Scalar),
        var("mid", VarKind::Scalar),
        var("scaled", VarKind::Scalar),
        var("forward", VarKind::Array { len: 3 }),
        var("back", VarKind::Array { len: 3 }),
    ];
    let project = project(vars, vec![], frame);
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let mut out = Vec::new();
    machine.frame(0.0, &mut out).unwrap();
    assert_eq!(num_of(&machine, "at_start"), 10.0);
    assert_eq!(num_of(&machine, "mid"), 0.0);
    assert_eq!(num_of(&machine, "scaled"), 0.0);
    machine.frame(1.0, &mut out).unwrap();
    assert_eq!(num_of(&machine, "mid"), 5.0);
    machine.frame(2.0, &mut out).unwrap();
    assert_eq!(num_of(&machine, "mid"), 10.0);
    assert_eq!(num_of(&machine, "scaled"), 25.0);
    assert_eq!(machine.value("forward", Some(1)), Some(Value::Num(10.0)));
    assert_eq!(machine.value("forward", Some(2)), Some(Value::Num(10.0)));
    assert_eq!(machine.value("forward", Some(3)), Some(Value::Num(0.0)));
    assert_eq!(machine.value("back", Some(1)), Some(Value::Num(0.0)));
    assert_eq!(machine.value("back", Some(2)), Some(Value::Num(10.0)));
    assert_eq!(machine.value("back", Some(3)), Some(Value::Num(10.0)));
}

#[test]
fn shockwave_arc_shape_grid_and_shadow() {
    let args = |shape: &str, grid: f64, no_shadow: f64, stroke: f64, no_camera: f64| {
        vec![
            some(text(shape)),
            some(num(0.0)),
            some(num(1.0)),
            some(num(0.0)),
            some(num(0.0)),
            some(num(90.0)),
            some(num(100.0)),
            some(num(grid)),
            some(num(0.0)),
            some(num(100.0)),
            some(num(100.0)),
            some(num(0.0)),
            some(num(no_shadow)),
            some(num(stroke)),
            some(num(0.0)),
            some(num(0.0)),
            some(num(0.0)),
            some(num(0.0)),
            some(num(no_camera)),
        ]
    };
    let frame = vec![
        builtin(
            1,
            Builtin::Shockwave,
            args("Circle", 0.0, 1.0, 0.0, 1.0),
            vec![],
        ),
        builtin(
            2,
            Builtin::Shockwave,
            args("RB", 50.0, 1.0, 0.0, 1.0),
            vec![],
        ),
        builtin(
            3,
            Builtin::Shockwave,
            args("Circle", 0.0, 0.0, 0.0, 1.0),
            vec![],
        ),
        block(4, set("camera.zoom", num(2.0))),
        builtin(
            5,
            Builtin::Shockwave,
            args("Half", 10.0, 1.0, 0.0, 0.0),
            vec![],
        ),
    ];
    let project = bare(
        vec![var("camera.zoom", VarKind::Scalar)],
        vec![],
        vec![],
        frame,
        vec![],
        Timeline::default_for_test(),
    );
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let mut out = Vec::new();
    machine.frame(0.0, &mut out).unwrap();
    assert!(out.is_empty());
    machine.frame(1.0, &mut out).unwrap();
    assert!(out.is_empty());
    machine.frame(0.5, &mut out).unwrap();
    let grown = unit_out(0.5, 5.0);
    let outer = 100.0 * grown / 2.0;
    let inner = 100.0 * unit_out(0.5, 3.6) * grown / 2.0;
    let circle = &out[0];
    assert_eq!(circle.kind, DrawKind::Arc as u32);
    assert!((circle.a[2] - inner as f32).abs() < 1e-4);
    assert!((circle.a[3] - outer as f32).abs() < 1e-4);
    assert_eq!(circle.b[0], 0.0);
    assert_eq!(circle.b[1], 360.0);
    assert_eq!(circle.b[2], 0.0);
    assert_eq!(circle.b[3], 90.0);
    assert_eq!(circle.c[0], 1.0);
    let rb = &out[1];
    assert_eq!(rb.kind, DrawKind::Shape as u32);
    assert_eq!(rb.b[0], 90.0);
    assert_eq!(rb.b[1], 0.0);
    assert_eq!(rb.b[2], 50.0);
    let rb_angle = -30.0 * (1.0 - 0.5_f64.sqrt());
    assert!((rb.b[3] - rb_angle as f32).abs() < 1e-4);
    let shadow = &out[2];
    assert_eq!(shadow.a[0], 5.0);
    assert_eq!(shadow.a[1], -5.0);
    assert_eq!(shadow.c, [0.0, 0.0, 0.0, 0.1]);
    let body = &out[3];
    assert_eq!(body.a[0], 0.0);
    assert_eq!(body.a[1], 0.0);
    let half = &out[4];
    assert_eq!(half.kind, DrawKind::Arc as u32);
    assert_eq!(half.b[2], 20.0);
    assert!((half.a[3] - (outer as f32 * 2.0)).abs() < 1e-3);
    assert_eq!(half.b[1] - half.b[0], 180.0);
}

#[test]
fn shockwave_omitted_length_is_1_2_seconds() {
    let mut args = vec![None; Builtin::Shockwave.params().len()];
    args[Builtin::Shockwave.param_index("shape").unwrap()] = some(text("Circle"));
    args[Builtin::Shockwave.param_index("start").unwrap()] = some(num(0.0));
    let frame = vec![builtin(1, Builtin::Shockwave, args, vec![])];
    let mut timeline = Timeline::default_for_test();
    timeline.bpm = 120.0;
    let project = bare(vec![], vec![], vec![], frame, vec![], timeline);
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let mut out = Vec::new();
    machine.frame(0.6, &mut out).unwrap();
    assert!(!out.is_empty(), "1.2秒の間は描く");
    machine.frame(1.3, &mut out).unwrap();
    assert!(out.is_empty(), "1.2秒を過ぎたら描かない");
}

fn unit_out(t: f64, power: f64) -> f64 {
    Curve {
        kind: CurveKind::Out,
        start: 0.0,
        length: 1.0,
        from: 0.0,
        to: 1.0,
        offset: 0.0,
        power,
        speed: 1.0,
    }
    .value(t)
}

#[test]
fn nan_camera_and_hue_do_not_remove_draws() {
    let nan = || bin(BinaryOp::Div, num(0.0), num(0.0));
    let frame = vec![
        block(1, set("camera.x", nan())),
        block(2, set("hue", nan())),
        builtin(
            3,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(10.0)),
                some(text("a")),
            ],
            vec![],
        ),
    ];
    let project = bare(
        vec![],
        vec![],
        vec![],
        frame,
        vec![costume("a")],
        Timeline::default_for_test(),
    );
    let (_, out) = run(project, 0.0);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].kind, DrawKind::Costume as u32);
}

#[test]
fn numbered_costumes_fall_back_to_exact_names() {
    let queue = |id, costume| {
        builtin(
            id,
            Builtin::Queue,
            vec![
                some(num(0.0)),
                some(num(0.0)),
                None,
                some(num(10.0)),
                some(costume),
            ],
            vec![],
        )
    };
    let frame = vec![
        queue(1, bin(BinaryOp::Join, text("f"), num(1.5))),
        queue(
            2,
            bin(BinaryOp::Join, text("f"), Expr::Bool { value: true }),
        ),
    ];
    let project = bare(
        vec![],
        vec![],
        vec![],
        frame,
        vec![costume("f1.5"), costume("ftrue")],
        Timeline::default_for_test(),
    );
    let (_, out) = run(project, 0.0);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].costume, 0);
    assert_eq!(out[1].costume, 1);
}

#[test]
fn flow_reads_compound_assignments_and_stops_after_return() {
    let compound = project(
        vec![var("x", VarKind::Scalar)],
        vec![],
        vec![block(1, add("x", num(1.0)))],
    );
    assert!(has(
        &messages(&compound),
        "Variable 'x' is read before it is assigned"
    ));

    let after_return = bare(
        vec![var("x", VarKind::Scalar), var("y", VarKind::Scalar)],
        vec![func(
            "f",
            &[],
            &[],
            &[],
            vec![block(1, Stmt::Return), block(2, set("x", num(1.0)))],
        )],
        vec![],
        vec![
            block(
                3,
                Stmt::Call {
                    function: "f".into(),
                    args: vec![],
                    outputs: vec![],
                },
            ),
            block(4, set("y", read("x"))),
        ],
        vec![],
        Timeline::default_for_test(),
    );
    assert!(has(
        &messages(&after_return),
        "Variable 'x' is read before it is assigned"
    ));

    let branch_return = bare(
        vec![var("x", VarKind::Scalar), var("y", VarKind::Scalar)],
        vec![func(
            "f",
            &[],
            &[],
            &[],
            vec![
                block(
                    1,
                    Stmt::If {
                        cond: num(1.0),
                        then: vec![block(2, Stmt::Return)],
                        otherwise: vec![block(3, Stmt::Return)],
                    },
                ),
                block(4, set("x", num(1.0))),
            ],
        )],
        vec![],
        vec![
            block(
                5,
                Stmt::Call {
                    function: "f".into(),
                    args: vec![],
                    outputs: vec![],
                },
            ),
            block(6, set("y", read("x"))),
        ],
        vec![],
        Timeline::default_for_test(),
    );
    assert!(has(
        &messages(&branch_return),
        "Variable 'x' is read before it is assigned"
    ));
}

#[test]
fn step_limit_reports_the_block() {
    let frame = vec![block(
        9,
        Stmt::RepeatUntil {
            cond: num(0.0),
            body: vec![],
        },
    )];
    let project = project(vec![], vec![], frame);
    let mut machine = Machine::new(Arc::new(Program::compile(&project).unwrap())).unwrap();
    let err = machine.frame(0.0, &mut Vec::new()).unwrap_err();
    assert_eq!(err.block, Some(BlockId(9)));
    assert!(err.message.contains("execution limit"));
}

#[test]
fn diagnostics_cover_names_calls_and_types() {
    let bad = bare(
        vec![
            var("x", VarKind::Scalar),
            var("x", VarKind::Scalar),
            var("s", VarKind::Scalar),
            var("fresh", VarKind::Scalar),
            var("camera.x", VarKind::Array { len: 2 }),
        ],
        vec![
            func(
                "f",
                &["a"],
                &["out"],
                &[],
                vec![block(
                    1,
                    Stmt::Call {
                        function: "g".into(),
                        args: vec![],
                        outputs: vec![],
                    },
                )],
            ),
            func(
                "g",
                &[],
                &[],
                &[],
                vec![block(
                    2,
                    Stmt::Call {
                        function: "f".into(),
                        args: vec![num(1.0)],
                        outputs: vec![out("z")],
                    },
                )],
            ),
            func("h", &["a"], &["out"], &["a"], vec![]),
        ],
        vec![],
        vec![
            block(3, set("missing", num(1.0))),
            block(4, set("s", read_at("s", 1.0))),
            block(
                5,
                Stmt::Call {
                    function: "nope".into(),
                    args: vec![],
                    outputs: vec![],
                },
            ),
            block(
                6,
                Stmt::Call {
                    function: "f".into(),
                    args: vec![],
                    outputs: vec![],
                },
            ),
            block(7, set("fresh", read("fresh"))),
            builtin(8, Builtin::Easing, vec![some(text("Nope"))], vec![]),
            builtin(9, Builtin::BatchEasing, vec![], vec![out("s")]),
            builtin(
                10,
                Builtin::Easing,
                vec![some(num(1.0)); 9],
                vec![out("s"), out("s")],
            ),
        ],
        vec![],
        Timeline::default_for_test(),
    );
    let diags = messages(&bad);
    assert!(has(&diags, "Duplicate name: x"));
    assert!(has(&diags, "Function 'f' is recursive"));
    assert!(has(&diags, "Function 'g' is recursive"));
    assert!(has(&diags, "Duplicate name: a"));
    assert!(has(&diags, "Variable 'missing' is not defined"));
    assert!(has(
        &diags,
        "'s' is not an array, so it cannot use an index"
    ));
    assert!(has(&diags, "Function 'nope' is not defined"));
    assert!(has(
        &diags,
        "Function 'f' has the wrong number of arguments"
    ));
    assert!(has(&diags, "Function 'f' has the wrong number of outputs"));
    assert!(has(
        &diags,
        "Variable 'fresh' is read before it is assigned"
    ));
    assert!(has(&diags, "Builtin block Easing cannot use kind 'Nope'"));
    assert!(has(
        &diags,
        "Builtin block Easing has the wrong number of outputs"
    ));
    assert!(has(&diags, "must be an array or a list"));
    assert!(has(&diags, "'camera.x' must be a numeric variable"));
    let list = project(
        vec![var("s", VarKind::Scalar)],
        vec![],
        vec![block(
            1,
            Stmt::Push {
                list: "s".into(),
                value: num(1.0),
            },
        )],
    );
    assert!(has(&messages(&list), "'s' is not a list"));
    let hole = project(
        vec![var("a", VarKind::Array { len: 2 })],
        vec![],
        vec![block(1, set("a", num(1.0)))],
    );
    assert!(has(&messages(&hole), "Array 'a' requires an index"));
}

#[test]
fn eval_expr_uses_the_frame_state_and_clock() {
    let project = project(
        vec![var("score", VarKind::Scalar)],
        vec![],
        vec![block(
            1,
            set(
                "score",
                Expr::Binary {
                    kind: BinaryOp::Add,
                    a: Box::new(num(2.0)),
                    b: Box::new(num(3.0)),
                },
            ),
        )],
    );
    let program = Arc::new(Program::compile(&project).unwrap());
    let mut machine = Machine::new(program).unwrap();
    let mut out = Vec::new();
    machine.frame(1.5, &mut out).unwrap();
    let read_score = Expr::Read {
        place: place("score"),
    };
    assert_eq!(
        machine.eval_expr(&Expr::Binary {
            kind: BinaryOp::Mul,
            a: Box::new(read_score),
            b: Box::new(num(2.0)),
        }),
        Some(Value::Num(10.0))
    );
    assert_eq!(
        machine.eval_expr(&Expr::Clock {
            clock: Clock::Seconds
        }),
        Some(Value::Num(1.5))
    );
    assert_eq!(
        machine.eval_expr(&Expr::Arg {
            name: "amount".into()
        }),
        None
    );
}
