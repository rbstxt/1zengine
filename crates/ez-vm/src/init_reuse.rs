//! `init` に届く元の作品だけをたどり、再利用してよいかの印を作る。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ez_core::{Block, Builtin, Expr, Place, Project, Stmt};

use crate::program::hash128;

#[derive(Default)]
struct Scan {
    calls: Vec<String>,
    clock: bool,
    costumes: bool,
}

/// `init` と、そこから名前をたどって届く関数だけを見る。
///
/// frame 側の定数が増減してコンパイル後の番号がずれても、この印は変わらない。
/// 呼び出し先を一意に決められないときは全関数を入れて安全側に倒す。
pub(crate) fn key(project: &Project) -> u128 {
    let mut scan = Scan::default();
    scan_blocks(&project.init, &mut scan);

    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, function) in project.functions.iter().enumerate() {
        by_name
            .entry(function.name.as_str())
            .or_default()
            .push(index);
    }

    let mut reached = BTreeSet::new();
    let mut pending = std::mem::take(&mut scan.calls);
    let mut include_all = false;
    while let Some(name) = pending.pop() {
        let indexes = by_name.get(name.as_str()).map(Vec::as_slice).unwrap_or(&[]);
        let [index] = indexes else {
            include_all = true;
            break;
        };
        if reached.insert(*index) {
            scan_blocks(&project.functions[*index].body, &mut scan);
            pending.append(&mut scan.calls);
        }
    }
    if include_all {
        for (index, function) in project.functions.iter().enumerate() {
            if reached.insert(index) {
                scan_blocks(&function.body, &mut scan);
            }
        }
    }

    hash128(|writer| {
        write!(writer, "vars{:?}\0", project.vars).expect("hash write");
        write!(writer, "init{:?}\0", project.init).expect("hash write");
        if scan.clock {
            write!(writer, "timeline{:?}\0", project.timeline).expect("hash write");
        }
        if scan.costumes {
            write!(writer, "costumes{}\0", project.costumes.len()).expect("hash write");
            for costume in &project.costumes {
                write!(
                    writer,
                    "costume{:?}{}{}\0",
                    costume.name,
                    costume.size[0].to_bits(),
                    costume.size[1].to_bits(),
                )
                .expect("hash write");
            }
        }
        for &index in &reached {
            write!(writer, "fn{index}{:?}\0", project.functions[index]).expect("hash write");
        }
    })
}

fn scan_blocks(blocks: &[Block], scan: &mut Scan) {
    for block in blocks {
        scan_stmt(&block.stmt, scan);
    }
}

fn scan_stmt(stmt: &Stmt, scan: &mut Scan) {
    match stmt {
        Stmt::Assign { to, value, .. } => {
            scan_place(to, scan);
            scan_expr(value, scan);
        }
        Stmt::Push { value, .. } => scan_expr(value, scan),
        Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => {}
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            scan_expr(cond, scan);
            scan_blocks(then, scan);
            scan_blocks(otherwise, scan);
        }
        Stmt::Repeat { times, body } => {
            scan_expr(times, scan);
            scan_blocks(body, scan);
        }
        Stmt::RepeatUntil { cond, body } => {
            scan_expr(cond, scan);
            scan_blocks(body, scan);
        }
        Stmt::Call {
            function,
            args,
            outputs,
        } => {
            scan.calls.push(function.clone());
            for arg in args {
                scan_expr(arg, scan);
            }
            for output in outputs {
                scan_place(&output.to, scan);
            }
        }
        Stmt::Builtin {
            builtin,
            args,
            outputs,
        } => {
            if matches!(
                builtin,
                Builtin::Easing | Builtin::BatchEasing | Builtin::Shockwave
            ) {
                scan.clock = true;
            }
            if matches!(builtin, Builtin::Queue | Builtin::HsvaQueue) {
                scan.costumes = true;
            }
            for arg in args.iter().flatten() {
                scan_expr(arg, scan);
            }
            for output in outputs {
                scan_place(&output.to, scan);
            }
        }
    }
}

fn scan_place(place: &Place, scan: &mut Scan) {
    if let Some(index) = &place.index {
        scan_expr(index, scan);
    }
}

fn scan_expr(expr: &Expr, scan: &mut Scan) {
    match expr {
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } | Expr::Arg { .. } => {}
        Expr::Read { place } => scan_place(place, scan),
        Expr::Clock { .. } => scan.clock = true,
        Expr::Binary { a, b, .. } => {
            scan_expr(a, scan);
            scan_expr(b, scan);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => scan_expr(a, scan),
        Expr::ListLength { .. } => {}
    }
}
