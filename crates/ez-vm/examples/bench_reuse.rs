//! `frame` 側の数値だけを変えたときに、`init` の再利用にかかる時間を出す。
//!
//! `cargo run -p ez-vm --release --example bench_reuse`

use std::sync::Arc;
use std::time::Instant;

use ez_core::{Block, Expr, Place, Project, Stmt};
use ez_vm::{Machine, Program};

const FIXTURE_JSON: &str = include_str!("../tests/data/project.json");

fn main() {
    let original = Project::from_json(FIXTURE_JSON).expect("fixture project");
    let first = Program::compile(&original).expect("最初のプログラム");
    let mut machine = Machine::new(Arc::new(first)).expect("最初の初期化");
    let mut out = Vec::new();
    machine.frame(0.0, &mut out).expect("最初のフレーム");

    let mut edited = original;
    if !change_first_num(&mut edited.frame) {
        panic!("frame に数値がありません");
    }
    let compile_start = Instant::now();
    let next = Program::compile(&edited).expect("変更したプログラム");
    let compile_ms = compile_start.elapsed().as_secs_f64() * 1.0e3;

    let start = Instant::now();
    let machine = Machine::with_program(machine, Arc::new(next)).expect("init の再利用");
    let reuse_ms = start.elapsed().as_secs_f64() * 1.0e3;
    println!(
        "reuse compile_ms={compile_ms:.3} reuse_ms={reuse_ms:.3} reused={}",
        machine.reused_init()
    );
}

fn change_first_num(blocks: &mut [Block]) -> bool {
    blocks.iter_mut().any(|block| change_stmt(&mut block.stmt))
}

fn change_stmt(stmt: &mut Stmt) -> bool {
    match stmt {
        Stmt::Assign { to, value, .. } => change_place(to) || change_expr(value),
        Stmt::Push { value, .. } => change_expr(value),
        Stmt::If {
            cond,
            then,
            otherwise,
        } => change_expr(cond) || change_first_num(then) || change_first_num(otherwise),
        Stmt::Repeat { times, body } => change_expr(times) || change_first_num(body),
        Stmt::RepeatUntil { cond, body } => change_expr(cond) || change_first_num(body),
        Stmt::Call { args, outputs, .. } => {
            args.iter_mut().any(change_expr)
                || outputs
                    .iter_mut()
                    .any(|output| change_place(&mut output.to))
        }
        Stmt::Builtin { args, outputs, .. } => {
            args.iter_mut()
                .flat_map(|args| args.iter_mut())
                .flatten()
                .any(change_expr)
                || outputs
                    .iter_mut()
                    .any(|output| change_place(&mut output.to))
        }
        Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => false,
    }
}

fn change_place(place: &mut Place) -> bool {
    place.index.as_mut().is_some_and(change_expr)
}

fn change_expr(expr: &mut Expr) -> bool {
    match expr {
        Expr::Num { value } => {
            *value += 1.0;
            true
        }
        Expr::Read { place } => change_place(place),
        Expr::Binary { a, b, .. } => change_expr(a) || change_expr(b),
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => change_expr(a),
        Expr::Text { .. }
        | Expr::Bool { .. }
        | Expr::Arg { .. }
        | Expr::Clock { .. }
        | Expr::ListLength { .. } => false,
    }
}
