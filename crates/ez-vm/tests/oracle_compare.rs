#![cfg(feature = "oracle")]

use std::sync::Arc;

use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Costume, DrawCommand, Expr, FORMAT, Function,
    FunctionRole, MathOp, Output, Place, Project, Section, Stage, Stmt, Timeline, Var, VarKind,
};
use ez_vm::{Machine, Oracle, Program};
use ez_workloads::Workload;

const FIXTURE_JSON: &str = include_str!("data/project.json");

fn bits(command: &DrawCommand) -> ([u32; 12], [u32; 4]) {
    let mut floats = [0; 12];
    for (index, value) in command
        .a
        .iter()
        .chain(&command.b)
        .chain(&command.c)
        .enumerate()
    {
        floats[index] = value.to_bits();
    }
    (
        floats,
        [
            command.kind,
            command.costume,
            command.block,
            command.reserved,
        ],
    )
}

fn first_diff(got: &[DrawCommand], want: &[DrawCommand]) -> Option<String> {
    if got.len() != want.len() {
        return Some(format!("命令数 got={} want={}", got.len(), want.len()));
    }
    for (index, (got, want)) in got.iter().zip(want).enumerate() {
        if bits(got) != bits(want) {
            return Some(format!("{index} 番目 got={got:?} want={want:?}"));
        }
    }
    None
}

fn compare_frames(project: &Project, times: &[f64]) -> Result<(), String> {
    let program = Arc::new(Program::compile(project).map_err(|err| format!("compile: {err:?}"))?);
    let mut machine =
        Machine::new(Arc::clone(&program)).map_err(|err| format!("init vm: {err:?}"))?;
    let mut oracle = Oracle::new(project).map_err(|err| format!("init oracle: {err:?}"))?;
    for &seconds in times {
        for repeat in 0..2 {
            let mut got = Vec::new();
            let mut want = Vec::new();
            machine
                .frame(seconds, &mut got)
                .map_err(|err| format!("frame vm {seconds}: {err:?}"))?;
            oracle
                .frame(seconds, &mut want)
                .map_err(|err| format!("frame oracle {seconds}: {err:?}"))?;
            if let Some(diff) = first_diff(&got, &want) {
                let fresh = fresh_compare(&program, project, seconds);
                let state = first_state_diff(&machine, &oracle, project)
                    .map(|diff| format!("、{diff}"))
                    .unwrap_or_default();
                let prefix = (project.name == "compute")
                    .then(|| prefix_state_diff(project, seconds))
                    .flatten()
                    .map(|diff| format!("。{diff}"))
                    .unwrap_or_default();
                return Err(format!(
                    "時刻 {seconds}、{repeat} 回目の繰り返しで差: {diff}{state}。新規初期化では{fresh}{prefix}"
                ));
            }
        }
    }
    Ok(())
}

fn same_value(got: &ez_vm::Value, want: &ez_vm::Value) -> bool {
    use ez_vm::Value;
    match (got, want) {
        (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
        (Value::Text(a), Value::Text(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        _ => false,
    }
}

fn values_differ(got: Option<ez_vm::Value>, want: Option<ez_vm::Value>) -> bool {
    match (got, want) {
        (Some(got), Some(want)) => !same_value(&got, &want),
        (None, None) => false,
        _ => true,
    }
}

fn first_state_diff(machine: &Machine, oracle: &Oracle, project: &Project) -> Option<String> {
    for var in &project.vars {
        match var.kind {
            VarKind::Scalar => {
                let got = machine.value(&var.name, None);
                let want = oracle.value(&var.name, None);
                if values_differ(got.clone(), want.clone()) {
                    return Some(format!("変数 {} got={got:?} want={want:?}", var.name));
                }
            }
            VarKind::Array { len } => {
                for index in 1..=len {
                    let got = machine.value(&var.name, Some(index));
                    let want = oracle.value(&var.name, Some(index));
                    if values_differ(got.clone(), want.clone()) {
                        return Some(format!(
                            "変数 {}[{index}] got={got:?} want={want:?}",
                            var.name
                        ));
                    }
                }
            }
            VarKind::List => {}
        }
    }
    None
}

fn prefix_state_diff(project: &Project, seconds: f64) -> Option<String> {
    for len in 0..=project.frame.len() {
        let mut cut = project.clone();
        cut.frame.truncate(len);
        let program = Arc::new(Program::compile(&cut).ok()?);
        let mut machine = Machine::new(program).ok()?;
        let mut oracle = Oracle::new(&cut).ok()?;
        machine.frame(seconds, &mut Vec::new()).ok()?;
        oracle.frame(seconds, &mut Vec::new()).ok()?;
        if let Some(diff) = first_state_diff(&machine, &oracle, &cut) {
            let block = len
                .checked_sub(1)
                .and_then(|index| project.frame.get(index))
                .map(|block| format!("id {}", block.id.0))
                .unwrap_or_else(|| "なし".to_owned());
            return Some(format!(
                "frame 先頭 {len} 件目までで差、直前ブロック {block}: {diff}"
            ));
        }
    }
    None
}

fn fresh_compare(program: &Arc<Program>, project: &Project, seconds: f64) -> String {
    let mut machine = match Machine::new(Arc::clone(program)) {
        Ok(machine) => machine,
        Err(err) => return format!("vm の初期化に失敗: {err:?}"),
    };
    let mut oracle = match Oracle::new(project) {
        Ok(oracle) => oracle,
        Err(err) => return format!("oracle の初期化に失敗: {err:?}"),
    };
    let mut got = Vec::new();
    let mut want = Vec::new();
    if let Err(err) = machine.frame(seconds, &mut got) {
        return format!("vm の frame に失敗: {err:?}");
    }
    if let Err(err) = oracle.frame(seconds, &mut want) {
        return format!("oracle の frame に失敗: {err:?}");
    }
    match first_diff(&got, &want) {
        Some(diff) => format!("差あり: {diff}"),
        None => "一致".to_owned(),
    }
}

fn shuffled_times() -> Vec<f64> {
    let mut times = vec![
        0.0, 0.013, 0.117, 0.251, 0.379, 0.5, 0.733, 1.0, 1.19, 1.51, 2.0, 2.37, 3.01, 3.49, 3.97,
        4.23, 5.0, 5.61, 6.29, 6.91, 7.03, 7.51, 8.17, 9.63,
    ];
    let mut state = zengine_seed_u64();
    for index in (1..times.len()).rev() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let swap = (state >> 32) as usize % (index + 1);
        times.swap(index, swap);
    }
    times
}

#[allow(non_snake_case)]
fn zengine_seed_u64() -> u64 {
    0x1ce6_191e_5eed_u64
}

#[test]
fn workloads_match_oracle_bit_exactly() {
    let times = shuffled_times();
    let mut failures = Vec::new();
    for workload in Workload::ALL {
        let file = workload.build(1.0);
        if let Err(err) = compare_frames(&file.project, &times) {
            failures.push(format!("{}: {err}", workload.name()));
        }
    }
    if !failures.is_empty() {
        panic!(
            "{}",
            failures.join(
                "
"
            )
        );
    }
}

#[test]
fn fixture_matches_oracle_bit_exactly() {
    let project = Project::from_json(FIXTURE_JSON).expect("fixture");
    if let Err(err) = compare_frames(&project, &shuffled_times()) {
        panic!("fixture: {err}");
    }
}

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, upper: usize) -> usize {
        (self.next() % upper as u64) as usize
    }

    fn pick<'a, T>(&mut self, values: &'a [T]) -> &'a T {
        &values[self.below(values.len())]
    }

    fn small(&mut self) -> f64 {
        self.below(7) as f64 - 3.0
    }
}

fn bid(id: u32) -> BlockId {
    BlockId(id)
}

fn num_expr(value: f64) -> Expr {
    Expr::Num { value }
}

fn text_expr(value: &str) -> Expr {
    Expr::Text {
        value: value.to_owned(),
    }
}

fn bool_expr(value: bool) -> Expr {
    Expr::Bool { value }
}

fn place_expr(name: &str, index: Option<Expr>) -> Place {
    Place {
        var: name.to_owned(),
        index: index.map(Box::new),
    }
}

fn read_expr(name: &str) -> Expr {
    Expr::Read {
        place: place_expr(name, None),
    }
}

fn read_at_expr(name: &str, index: Expr) -> Expr {
    Expr::Read {
        place: place_expr(name, Some(index)),
    }
}

fn binary(kind: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind,
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn math(kind: MathOp, a: Expr) -> Expr {
    Expr::Math {
        kind,
        a: Box::new(a),
    }
}

fn output(name: &str, how: Assign) -> Output {
    Output {
        to: place_expr(name, None),
        how,
    }
}

fn indexed_output(name: &str, index: Expr, how: Assign) -> Output {
    Output {
        to: place_expr(name, Some(index)),
        how,
    }
}

fn clock_expr(rng: &mut Rng) -> Expr {
    let clock = match rng.below(4) {
        0 => Clock::Beat,
        1 => Clock::Seconds,
        2 => Clock::Section,
        _ => Clock::Lyric,
    };
    Expr::Clock { clock }
}

fn leaf_expr(rng: &mut Rng) -> Expr {
    match rng.below(10) {
        0 => num_expr(0.0),
        1 => num_expr(rng.small() + rng.below(10) as f64 / 10.0),
        2 => text_expr(rng.pick(&["", "0", "1", "x", "true", "あ"])),
        3 => bool_expr(rng.below(2) == 0),
        4 => read_expr(rng.pick(&["s0", "s1", "t0", "b0"])),
        5 => read_at_expr("a0", num_expr(rng.below(8) as f64)),
        6 => read_at_expr("l0", num_expr(rng.below(6) as f64)),
        7 => clock_expr(rng),
        8 => Expr::ListLength {
            list: "l0".to_owned(),
        },
        _ => num_expr(rng.below(5) as f64 + 1.0),
    }
}

fn gen_expr(rng: &mut Rng, depth: usize) -> Expr {
    if depth == 0 {
        return leaf_expr(rng);
    }
    match rng.below(20) {
        0..=4 => leaf_expr(rng),
        5 => binary(
            *rng.pick(&[
                BinaryOp::Add,
                BinaryOp::Sub,
                BinaryOp::Mul,
                BinaryOp::Div,
                BinaryOp::Mod,
            ]),
            gen_expr(rng, depth - 1),
            gen_expr(rng, depth - 1),
        ),
        6 => binary(
            BinaryOp::Div,
            num_expr(0.0),
            num_expr(if rng.below(2) == 0 { 0.0 } else { -0.0 }),
        ),
        7 => binary(BinaryOp::Mod, gen_expr(rng, depth - 1), num_expr(0.0)),
        8 => binary(
            *rng.pick(&[BinaryOp::Lt, BinaryOp::Gt, BinaryOp::Eq]),
            gen_expr(rng, depth - 1),
            gen_expr(rng, depth - 1),
        ),
        9 => binary(
            *rng.pick(&[BinaryOp::And, BinaryOp::Or]),
            gen_expr(rng, depth - 1),
            gen_expr(rng, depth - 1),
        ),
        10 => binary(
            BinaryOp::Join,
            gen_expr(rng, depth - 1),
            gen_expr(rng, depth - 1),
        ),
        11 => binary(
            BinaryOp::Contains,
            gen_expr(rng, depth - 1),
            gen_expr(rng, depth - 1),
        ),
        12 => binary(
            BinaryOp::LetterOf,
            gen_expr(rng, depth - 1),
            gen_expr(rng, depth - 1),
        ),
        13 => Expr::Not {
            a: Box::new(gen_expr(rng, depth - 1)),
        },
        14 => math(
            *rng.pick(&[
                MathOp::Abs,
                MathOp::Floor,
                MathOp::Ceiling,
                MathOp::Round,
                MathOp::Sqrt,
                MathOp::Sin,
                MathOp::Cos,
                MathOp::Tan,
                MathOp::Asin,
                MathOp::Acos,
                MathOp::Atan,
                MathOp::Ln,
                MathOp::Log,
                MathOp::Exp,
                MathOp::Exp10,
            ]),
            gen_expr(rng, depth - 1),
        ),
        15 => Expr::Length {
            a: Box::new(gen_expr(rng, depth - 1)),
        },
        16 => read_at_expr(
            rng.pick(&["a0", "l0"]),
            binary(BinaryOp::Mod, gen_expr(rng, depth - 1), num_expr(6.0)),
        ),
        _ => leaf_expr(rng),
    }
}

fn gen_assign(rng: &mut Rng, id: u32) -> Block {
    let how = *rng.pick(&[Assign::Set, Assign::Add, Assign::Mul, Assign::Join]);
    let value = gen_expr(rng, 2);
    let to = match rng.below(5) {
        0..=2 => place_expr(rng.pick(&["s0", "s1", "t0", "b0"]), None),
        3 => place_expr("a0", Some(num_expr(rng.below(7) as f64))),
        _ => place_expr("l0", Some(num_expr(rng.below(5) as f64))),
    };
    Block {
        id: bid(id),
        stmt: Stmt::Assign { to, how, value },
    }
}

fn gen_easing(rng: &mut Rng, id: u32) -> Block {
    let kind = *rng.pick(&["In", "Out", "InOut", "CircIn", "CircOut", "Elastic"]);
    let time_input = if rng.below(2) == 0 {
        clock_expr(rng)
    } else {
        num_expr(rng.small())
    };
    let args = vec![
        Some(text_expr(kind)),
        Some(binary(
            BinaryOp::Sub,
            time_input,
            num_expr(rng.below(3) as f64),
        )),
        Some(num_expr([0.0, 0.5, 1.0, 2.0][rng.below(4)])),
        Some(gen_expr(rng, 1)),
        Some(gen_expr(rng, 1)),
        Some(gen_expr(rng, 1)),
        Some(num_expr([-1.0, 0.0, 1.0, 2.0, 3.0, 20.0][rng.below(6)])),
        Some(num_expr([-1.0, 0.0, 1.0, 4.0][rng.below(4)])),
    ];
    Block {
        id: bid(id),
        stmt: Stmt::Builtin {
            builtin: Builtin::Easing,
            args,
            outputs: vec![output(
                rng.pick(&["s0", "s1", "t0", "b0"]),
                *rng.pick(&[Assign::Set, Assign::Add, Assign::Mul, Assign::Join]),
            )],
        },
    }
}

fn gen_batch(rng: &mut Rng, id: u32) -> Block {
    let kind = *rng.pick(&["In", "Out", "InOut", "CircIn", "CircOut", "Elastic"]);
    let order = *rng.pick(&["forward", "backward", "curve_in", "curve_out"]);
    let args = vec![
        Some(num_expr(rng.below(4) as f64 + 1.0)),
        Some(text_expr(kind)),
        Some(binary(
            BinaryOp::Sub,
            clock_expr(rng),
            num_expr(rng.below(2) as f64),
        )),
        Some(num_expr(1.0)),
        Some(gen_expr(rng, 1)),
        Some(gen_expr(rng, 1)),
        Some(num_expr(rng.small() / 4.0)),
        Some(num_expr(rng.small() / 4.0)),
        Some(num_expr([0.5, 1.0, 2.0, 3.0][rng.below(4)])),
        Some(num_expr([0.0, 1.0, 2.0][rng.below(3)])),
        Some(text_expr(order)),
        Some(num_expr([0.5, 1.0, 2.0][rng.below(3)])),
    ];
    let output = if rng.below(2) == 0 {
        indexed_output("a0", num_expr(1.0), Assign::Set)
    } else {
        indexed_output("l0", num_expr(1.0), Assign::Set)
    };
    Block {
        id: bid(id),
        stmt: Stmt::Builtin {
            builtin: Builtin::BatchEasing,
            args,
            outputs: vec![output],
        },
    }
}

fn costume_expr(_rng: &mut Rng) -> Expr {
    binary(
        BinaryOp::Join,
        text_expr("c"),
        math(
            MathOp::Floor,
            binary(
                BinaryOp::Mod,
                binary(BinaryOp::Add, read_expr("s0"), num_expr(10.0)),
                num_expr(5.0),
            ),
        ),
    )
}

fn gen_draw(rng: &mut Rng, id: u32) -> Block {
    if rng.below(2) == 0 {
        let shape = text_expr(rng.pick(&["Rect", "Hex", "StarA", "StarB", "Arrow"]));
        let args = vec![
            Some(shape),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(bool_expr(rng.below(4) == 0)),
        ];
        Block {
            id: bid(id),
            stmt: Stmt::Builtin {
                builtin: Builtin::Shape,
                args,
                outputs: vec![],
            },
        }
    } else {
        let args = vec![
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(gen_expr(rng, 1)),
            Some(costume_expr(rng)),
            Some(bool_expr(rng.below(4) == 0)),
            Some(bool_expr(rng.below(4) == 0)),
        ];
        Block {
            id: bid(id),
            stmt: Stmt::Builtin {
                builtin: Builtin::Queue,
                args,
                outputs: vec![],
            },
        }
    }
}

fn gen_call(rng: &mut Rng, id: u32) -> Block {
    Block {
        id: bid(id),
        stmt: Stmt::Call {
            function: "f0".to_owned(),
            args: vec![gen_expr(rng, 1), gen_expr(rng, 1)],
            outputs: vec![output(
                rng.pick(&["s0", "s1", "t0", "b0"]),
                *rng.pick(&[Assign::Set, Assign::Add, Assign::Mul, Assign::Join]),
            )],
        },
    }
}

fn gen_blocks(rng: &mut Rng, next_id: &mut u32, depth: usize, count: usize) -> Vec<Block> {
    let mut out = Vec::new();
    for _ in 0..count {
        let id = *next_id;
        *next_id += 1;
        let choice = rng.below(if depth == 0 { 8 } else { 11 });
        let block = match choice {
            0 | 1 => gen_assign(rng, id),
            2 => Block {
                id: bid(id),
                stmt: Stmt::Push {
                    list: "l0".to_owned(),
                    value: gen_expr(rng, 1),
                },
            },
            3 => Block {
                id: bid(id),
                stmt: Stmt::Clear {
                    list: "l0".to_owned(),
                },
            },
            4 if depth > 0 => {
                let then_count = 1 + rng.below(2);
                let else_count = rng.below(2);
                let cond = gen_expr(rng, 1);
                let then = gen_blocks(rng, next_id, depth - 1, then_count);
                let otherwise = gen_blocks(rng, next_id, depth - 1, else_count);
                Block {
                    id: bid(id),
                    stmt: Stmt::If {
                        cond,
                        then,
                        otherwise,
                    },
                }
            }
            5 if depth > 0 => {
                let times = num_expr(1.0 + rng.below(3) as f64);
                let body_count = 1 + rng.below(3);
                let body = gen_blocks(rng, next_id, depth - 1, body_count);
                Block {
                    id: bid(id),
                    stmt: Stmt::Repeat { times, body },
                }
            }
            6 if depth > 0 => {
                let body_id = *next_id;
                *next_id += 1;
                let mut body = vec![Block {
                    id: bid(body_id),
                    stmt: Stmt::Assign {
                        to: place_expr("loopv", None),
                        how: Assign::Add,
                        value: num_expr(1.0),
                    },
                }];
                let extra = rng.below(2);
                body.extend(gen_blocks(rng, next_id, depth - 1, extra));
                Block {
                    id: bid(id),
                    stmt: Stmt::RepeatUntil {
                        cond: binary(BinaryOp::Gt, read_expr("loopv"), num_expr(0.0)),
                        body,
                    },
                }
            }
            7 => gen_call(rng, id),
            8 => gen_easing(rng, id),
            9 => gen_batch(rng, id),
            _ => gen_draw(rng, id),
        };
        out.push(block);
    }
    out
}

fn arg_expr(name: &str) -> Expr {
    Expr::Arg {
        name: name.to_owned(),
    }
}

fn random_function(rng: &mut Rng) -> Function {
    let shape_args = vec![
        Some(text_expr("Rect")),
        Some(arg_expr("p0")),
        Some(arg_expr("p1")),
        Some(num_expr(20.0)),
        Some(num_expr(40.0)),
        Some(num_expr(90.0)),
        Some(num_expr(0.0)),
        Some(num_expr(50.0)),
        Some(num_expr(100.0)),
        Some(num_expr(0.0)),
        Some(bool_expr(false)),
    ];
    let mut body = vec![
        Block {
            id: bid(900),
            stmt: Stmt::Assign {
                to: place_expr("lc", None),
                how: Assign::Set,
                value: binary(BinaryOp::Add, arg_expr("p0"), arg_expr("p1")),
            },
        },
        Block {
            id: bid(901),
            stmt: Stmt::Assign {
                to: place_expr("o0", None),
                how: Assign::Set,
                value: binary(
                    *rng.pick(&[
                        BinaryOp::Add,
                        BinaryOp::Sub,
                        BinaryOp::Mul,
                        BinaryOp::Div,
                        BinaryOp::Mod,
                        BinaryOp::Join,
                    ]),
                    read_expr("lc"),
                    arg_expr("p1"),
                ),
            },
        },
    ];
    if rng.below(2) == 0 {
        body.push(Block {
            id: bid(902),
            stmt: Stmt::If {
                cond: binary(BinaryOp::Gt, arg_expr("p0"), num_expr(0.0)),
                then: vec![Block {
                    id: bid(903),
                    stmt: Stmt::Return,
                }],
                otherwise: vec![],
            },
        });
    }
    body.push(Block {
        id: bid(904),
        stmt: Stmt::Builtin {
            builtin: Builtin::Shape,
            args: shape_args,
            outputs: vec![],
        },
    });
    body.push(Block {
        id: bid(905),
        stmt: Stmt::Assign {
            to: place_expr("o0", None),
            how: *rng.pick(&[Assign::Set, Assign::Add, Assign::Mul, Assign::Join]),
            value: gen_expr(rng, 1),
        },
    });
    Function {
        name: "f0".to_owned(),
        params: vec!["p0".to_owned(), "p1".to_owned()],
        template: None,
        outputs: vec!["o0".to_owned()],
        locals: vec!["lc".to_owned()],
        body,
        role: FunctionRole::User,
    }
}

fn scalar(name: &str) -> Var {
    Var {
        name: name.to_owned(),
        kind: VarKind::Scalar,
    }
}

fn random_project(seed: u64) -> Project {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1));
    let mut next_id = 1;
    let vars = vec![
        scalar("s0"),
        scalar("s1"),
        scalar("t0"),
        scalar("b0"),
        scalar("loopv"),
        Var {
            name: "a0".to_owned(),
            kind: VarKind::Array { len: 5 },
        },
        Var {
            name: "l0".to_owned(),
            kind: VarKind::List,
        },
    ];
    let init = vec![
        Block {
            id: bid(800),
            stmt: Stmt::Assign {
                to: place_expr("loopv", None),
                how: Assign::Set,
                value: num_expr(0.0),
            },
        },
        Block {
            id: bid(801),
            stmt: Stmt::Push {
                list: "l0".to_owned(),
                value: text_expr("seed"),
            },
        },
        Block {
            id: bid(806),
            stmt: Stmt::Assign {
                to: place_expr("s0", None),
                how: Assign::Set,
                value: num_expr(0.0),
            },
        },
        Block {
            id: bid(807),
            stmt: Stmt::Assign {
                to: place_expr("s1", None),
                how: Assign::Set,
                value: num_expr(0.0),
            },
        },
        Block {
            id: bid(808),
            stmt: Stmt::Assign {
                to: place_expr("t0", None),
                how: Assign::Set,
                value: num_expr(0.0),
            },
        },
        Block {
            id: bid(809),
            stmt: Stmt::Assign {
                to: place_expr("b0", None),
                how: Assign::Set,
                value: bool_expr(false),
            },
        },
        Block {
            id: bid(802),
            stmt: Stmt::Push {
                list: "l0".to_owned(),
                value: num_expr(seed as f64 % 17.0),
            },
        },
        Block {
            id: bid(803),
            stmt: Stmt::Push {
                list: "l0".to_owned(),
                value: bool_expr(seed.is_multiple_of(2)),
            },
        },
        Block {
            id: bid(804),
            stmt: Stmt::Assign {
                to: place_expr("a0", Some(num_expr(1.0))),
                how: Assign::Set,
                value: num_expr(seed as f64 % 7.0),
            },
        },
        Block {
            id: bid(805),
            stmt: Stmt::Assign {
                to: place_expr("a0", Some(num_expr(2.0))),
                how: Assign::Set,
                value: text_expr("mixed"),
            },
        },
    ];
    let frame = gen_blocks(&mut rng, &mut next_id, 2, 7);
    Project {
        format: FORMAT,
        name: format!("random-{seed}"),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 60.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 20.0,
            music: None,
            sync: vec![],
            sections: vec![
                Section {
                    name: "a".to_owned(),
                    start: 0.0,
                    end: 5.0,
                    fps: Some(12.0),
                },
                Section {
                    name: "b".to_owned(),
                    start: 5.0,
                    end: 20.0,
                    fps: None,
                },
            ],
            lyrics: vec![
                ez_core::Lyric {
                    beat: 0.0,
                    costume: "c0".to_owned(),
                },
                ez_core::Lyric {
                    beat: 4.0,
                    costume: "c1".to_owned(),
                },
            ],
        },
        vars,
        functions: vec![random_function(&mut rng)],
        init,
        frame,
        costumes: (0..5)
            .map(|index| Costume {
                group: None,
                name: format!("c{index}"),
                file: format!("c{index}.svg"),
                center: [0.0, 0.0],
                size: [10.0, 10.0],
            })
            .collect(),
        sounds: vec![],
    }
}

fn reduced_project(project: &Project, times: &[f64]) -> Project {
    let mut best = project.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for area in 0..2 {
            let mut index = 0;
            while index
                < if area == 0 {
                    best.frame.len()
                } else {
                    best.init.len()
                }
            {
                let mut trial = best.clone();
                if area == 0 {
                    trial.frame.remove(index);
                } else {
                    trial.init.remove(index);
                }
                if compare_frames(&trial, times).is_err() {
                    best = trial;
                    changed = true;
                } else {
                    index += 1;
                }
            }
        }
    }
    best
}

fn probe_shape(id: u32, x: Expr, y: f64) -> Block {
    Block {
        id: bid(id),
        stmt: Stmt::Builtin {
            builtin: Builtin::Shape,
            args: vec![
                Some(text_expr("Rect")),
                Some(x),
                Some(num_expr(y)),
                Some(num_expr(0.0)),
                Some(num_expr(10.0)),
                Some(num_expr(90.0)),
                Some(num_expr(0.0)),
                Some(num_expr(50.0)),
                Some(num_expr(100.0)),
                Some(num_expr(0.0)),
                Some(bool_expr(false)),
            ],
            outputs: vec![],
        },
    }
}

fn fixed_num_overflow_project() -> Project {
    let vars = vec![scalar("n"), scalar("b")];
    let init = vec![
        Block {
            id: bid(700),
            stmt: Stmt::Assign {
                to: place_expr("n", None),
                how: Assign::Set,
                value: num_expr(0.5),
            },
        },
        Block {
            id: bid(701),
            stmt: Stmt::Assign {
                to: place_expr("b", None),
                how: Assign::Set,
                value: bool_expr(true),
            },
        },
    ];
    let frame = vec![
        probe_shape(
            1,
            binary(BinaryOp::Add, read_expr("n"), read_expr("b")),
            0.0,
        ),
        probe_shape(
            2,
            binary(BinaryOp::Add, read_expr("b"), read_expr("n")),
            10.0,
        ),
        probe_shape(
            3,
            binary(
                BinaryOp::Add,
                binary(BinaryOp::Lt, read_expr("n"), read_expr("b")),
                num_expr(0.0),
            ),
            20.0,
        ),
        probe_shape(
            4,
            binary(
                BinaryOp::Add,
                binary(BinaryOp::Lt, read_expr("b"), read_expr("n")),
                num_expr(0.0),
            ),
            30.0,
        ),
    ];
    Project {
        format: FORMAT,
        name: "fixed-num-overflow".to_owned(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 60.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 1.0,
            music: None,
            sync: vec![],
            sections: vec![],
            lyrics: vec![],
        },
        vars,
        functions: vec![],
        init,
        frame,
        costumes: vec![],
        sounds: vec![],
    }
}

#[test]
fn mixed_direct_values_match_oracle_when_num_regs_overflow() {
    let project = fixed_num_overflow_project();
    let program =
        Arc::new(Program::compile_with_fixed_num_limit(&project, 0).expect("overflow compile"));
    let mut machine = Machine::new(program).expect("overflow init vm");
    let mut oracle = Oracle::new(&project).expect("overflow init oracle");
    let mut got = Vec::new();
    let mut want = Vec::new();
    machine.frame(0.0, &mut got).expect("overflow frame vm");
    oracle.frame(0.0, &mut want).expect("overflow frame oracle");
    if let Some(diff) = first_diff(&got, &want) {
        panic!("固定数値レジスタを使い切ったときの混合値で差: {diff}");
    }
}

#[test]
fn random_projects_match_oracle_bit_exactly() {
    let times = [0.13, 1.37, 3.11];
    for seed in 0..300_u64 {
        let project = random_project(seed);
        if let Err(err) = compare_frames(&project, &times) {
            let reduced = reduced_project(&project, &times);
            let json = reduced.to_json().unwrap_or_else(|_| format!("{reduced:?}"));
            panic!("seed {seed}: {err}\n最小化した project.json:\n{json}");
        }
    }
}

#[test]
fn shockwave_without_length_matches_oracle() {
    let mut project = fixed_num_overflow_project();
    project.timeline.bpm = 150.0;
    project.timeline.end = 4.0;
    project.timeline.offset = 0.0;
    project.frame = vec![Block {
        id: bid(1),
        stmt: Stmt::Builtin {
            builtin: Builtin::Shockwave,
            args: vec![None; Builtin::Shockwave.params().len()],
            outputs: Vec::new(),
        },
    }];
    compare_frames(&project, &[0.1, 0.6, 1.19, 1.21]).unwrap();
}
