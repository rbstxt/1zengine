//! 計測の題材が `.1z` として往復し、決定的で、宣言がそろっていることを確かめる。

use std::collections::{BTreeMap, BTreeSet};

use ez_core::{Block, Expr, Function, Place, Project, Stmt, VarKind};
use ez_file::EzFile;
use ez_workloads::Workload;

/// 題材の基本条件。480x360、60fps、120BPM、20拍、曲なし、区間は2つ以上。
#[test]
fn common_settings() {
    for workload in Workload::ALL {
        let project = workload.build(1.0).project;
        assert_eq!(project.stage.width, 480, "{}", workload.name());
        assert_eq!(project.stage.height, 360, "{}", workload.name());
        assert!(
            (project.stage.fps - 60.0).abs() < 1e-9,
            "{}",
            workload.name()
        );
        assert!(
            (project.timeline.bpm - 120.0).abs() < 1e-9,
            "{}",
            workload.name()
        );
        assert!(
            (project.timeline.end - 20.0).abs() < 1e-9,
            "{}",
            workload.name()
        );
        assert!(project.timeline.music.is_none(), "{}", workload.name());
        assert!(project.timeline.sections.len() >= 2, "{}", workload.name());
        assert!(project.sounds.is_empty(), "{}", workload.name());
    }
}

/// 大きい絵の題材は標準で96枚あり、全部はアトラスに載り切らず、60MB以内に収まる。
#[test]
fn streaming_costumes_exceed_atlas() {
    for workload in [Workload::ChangingCostumes, Workload::ImageSequence] {
        let file = workload.build(1.0);
        assert_eq!(file.project.costumes.len(), 96, "{}", workload.name());
        let mut texels: u64 = 0;
        for costume in &file.project.costumes {
            assert_eq!(costume.size, [1440.0, 1080.0], "{}", workload.name());
            let bytes = &file.assets[&costume.file];
            let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
            let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
            assert_eq!((width, height), (1440, 1080), "{}", workload.name());
            texels += u64::from(width) * u64::from(height);
        }
        // 2048x2048 の層を16枚まで使う前提。
        assert!(texels > 16 * 2048 * 2048, "{}", workload.name());
        assert!(
            file.write().unwrap().len() <= 60_000_000,
            "{}",
            workload.name()
        );
    }
}

/// `.1z` の書き出しと読み込みが往復し、同じ引数からは同じバイト列になる。
#[test]
fn roundtrip_and_deterministic() {
    for workload in Workload::ALL {
        let file1 = workload.build(1.0);
        let file2 = workload.build(1.0);
        let bytes1 = file1.write().unwrap();
        let bytes2 = file2.write().unwrap();
        assert_eq!(bytes1, bytes2, "{}", workload.name());

        let back = EzFile::read(&bytes1).unwrap();
        assert_eq!(back.project, file1.project, "{}", workload.name());
        assert_eq!(back.assets, file1.assets, "{}", workload.name());

        // PNGを大量に作る題材以外は scale 0.5 でも組み立てられる。
        if workload != Workload::ChangingCostumes && workload != Workload::ImageSequence {
            check_project(&workload.build(0.5).project, workload.name());
        }
        check_project(&file1.project, workload.name());
    }
}

/// `BlockId` が init、frame、関数の中を通して重ならない。
#[test]
fn block_ids_are_unique() {
    for workload in Workload::ALL {
        let project = workload.build(1.0).project;
        let mut blocks = Vec::new();
        walk(&project.init, &mut blocks);
        walk(&project.frame, &mut blocks);
        for function in &project.functions {
            walk(&function.body, &mut blocks);
        }
        let mut ids = BTreeSet::new();
        for block in &blocks {
            assert!(
                ids.insert(block.id),
                "{}: BlockId {:?} が重複",
                workload.name(),
                block.id
            );
        }
    }
}

fn walk<'a>(blocks: &'a [Block], out: &mut Vec<&'a Block>) {
    for block in blocks {
        out.push(block);
        match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                walk(then, out);
                walk(otherwise, out);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => walk(body, out),
            _ => {}
        }
    }
}

// --- 宣言の検査 ---

/// 名前の解決に使う範囲。
struct Scope<'a> {
    /// `Place` に使える名前。プロジェクトの変数、関数の中ではローカルと出力も。
    places: &'a BTreeSet<String>,
    /// `Expr::Arg` に使える名前。関数の引数。
    args: &'a BTreeSet<String>,
    /// List として宣言された変数。
    lists: &'a BTreeSet<String>,
    /// 添字で読める配列とリスト。
    indexable: &'a BTreeSet<String>,
    /// プロジェクトの変数の種類。ローカルと出力はスカラーとして扱う。
    kinds: &'a BTreeMap<String, VarKind>,
    functions: &'a BTreeMap<String, &'a Function>,
}

fn check_project(project: &Project, label: &str) {
    let mut errs = Vec::new();

    // 変数名と関数名は一意。
    let mut var_names = BTreeSet::new();
    let mut kinds = BTreeMap::new();
    for var in &project.vars {
        if !var_names.insert(var.name.clone()) {
            errs.push(format!("変数名が重複: {}", var.name));
        }
        kinds.insert(var.name.clone(), var.kind.clone());
    }
    let lists: BTreeSet<String> = project
        .vars
        .iter()
        .filter(|v| matches!(v.kind, VarKind::List))
        .map(|v| v.name.clone())
        .collect();
    let indexable: BTreeSet<String> = project
        .vars
        .iter()
        .filter(|v| matches!(v.kind, VarKind::Array { .. } | VarKind::List))
        .map(|v| v.name.clone())
        .collect();

    let mut functions = BTreeMap::new();
    for function in &project.functions {
        if functions.insert(function.name.clone(), function).is_some() {
            errs.push(format!("関数名が重複: {}", function.name));
        }
    }

    // コスチューム名は一意。Queue の costume は実行時に組み立てた名前で引く。
    let mut costume_names = BTreeSet::new();
    for costume in &project.costumes {
        if !costume_names.insert(costume.name.as_str()) {
            errs.push(format!("コスチューム名が重複: {}", costume.name));
        }
    }

    let empty_args = BTreeSet::new();
    let scope = Scope {
        places: &var_names,
        args: &empty_args,
        lists: &lists,
        indexable: &indexable,
        kinds: &kinds,
        functions: &functions,
    };
    for block in project.init.iter().chain(&project.frame) {
        check_stmt(block, &scope, &mut errs);
    }

    for function in &project.functions {
        // 引数、ローカル、出力は別の名前空間。
        let params: BTreeSet<String> = function.params.iter().cloned().collect();
        let locals: BTreeSet<String> = function.locals.iter().cloned().collect();
        let outputs: BTreeSet<String> = function.outputs.iter().cloned().collect();
        let mut all = var_names.clone();
        all.extend(locals.iter().cloned());
        all.extend(outputs.iter().cloned());
        let fscope = Scope {
            places: &all,
            args: &params,
            lists: &lists,
            indexable: &indexable,
            kinds: &kinds,
            functions: &functions,
        };
        for block in &function.body {
            check_stmt(block, &fscope, &mut errs);
        }
        // params と locals と outputs が重ならないこと。
        let mut seen = BTreeSet::new();
        for name in function
            .params
            .iter()
            .chain(&function.locals)
            .chain(&function.outputs)
        {
            if !seen.insert(name) {
                errs.push(format!("関数 {}: 名前が重複: {name}", function.name));
            }
        }
    }

    assert!(errs.is_empty(), "{label}:\n{}", errs.join("\n"));
}

fn check_stmt(block: &Block, scope: &Scope, errs: &mut Vec<String>) {
    match &block.stmt {
        Stmt::Assign { to, value, .. } => {
            check_place(to, scope, errs);
            check_expr(value, scope, errs);
        }
        Stmt::Push { list, value } => {
            if !scope.lists.contains(list) {
                errs.push(format!("Push の一覧が List ではない: {list}"));
            }
            check_expr(value, scope, errs);
        }
        Stmt::Clear { list } => {
            if !scope.lists.contains(list) {
                errs.push(format!("Clear の一覧が List ではない: {list}"));
            }
        }
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            check_expr(cond, scope, errs);
            for b in then.iter().chain(otherwise) {
                check_stmt(b, scope, errs);
            }
        }
        Stmt::Repeat { times, body } | Stmt::RepeatUntil { cond: times, body } => {
            check_expr(times, scope, errs);
            for b in body {
                check_stmt(b, scope, errs);
            }
        }
        Stmt::Call {
            function,
            args,
            outputs,
        } => {
            match scope.functions.get(function.as_str()) {
                Some(f) => {
                    if args.len() != f.params.len() {
                        errs.push(format!(
                            "Call {function}: 引数 {} 個、関数は {} 個",
                            args.len(),
                            f.params.len()
                        ));
                    }
                    if outputs.len() != f.outputs.len() {
                        errs.push(format!(
                            "Call {function}: 出力 {} 個、関数は {} 個",
                            outputs.len(),
                            f.outputs.len()
                        ));
                    }
                }
                None => errs.push(format!("Call の関数がない: {function}")),
            }
            for arg in args {
                check_expr(arg, scope, errs);
            }
            for output in outputs {
                check_place(&output.to, scope, errs);
            }
        }
        Stmt::Builtin {
            builtin,
            args,
            outputs,
        } => {
            if args.len() != builtin.params().len() {
                errs.push(format!(
                    "{}: 引数 {} 個、params() は {} 個",
                    builtin.label(),
                    args.len(),
                    builtin.params().len()
                ));
            }
            if outputs.len() != builtin.outputs().len() {
                errs.push(format!(
                    "{}: 出力 {} 個、outputs() は {} 個",
                    builtin.label(),
                    outputs.len(),
                    builtin.outputs().len()
                ));
            }
            for arg in args.iter().flatten() {
                check_expr(arg, scope, errs);
            }
            for output in outputs {
                check_place(&output.to, scope, errs);
            }
        }
        Stmt::Return | Stmt::Comment { .. } => {}
    }
}

fn check_place(place: &Place, scope: &Scope, errs: &mut Vec<String>) {
    if !scope.places.contains(&place.var) {
        errs.push(format!("宣言のない変数: {}", place.var));
    }
    match &place.index {
        Some(index) => {
            if !scope.indexable.contains(&place.var) {
                errs.push(format!("添字で読めない変数: {}", place.var));
            }
            check_expr(index, scope, errs);
        }
        None => {
            // 配列とリストは添字が要る。
            if let Some(kind) = scope.kinds.get(&place.var)
                && matches!(kind, VarKind::Array { .. } | VarKind::List)
            {
                errs.push(format!("配列に添字がない: {}", place.var));
            }
        }
    }
}

fn check_expr(expr: &Expr, scope: &Scope, errs: &mut Vec<String>) {
    match expr {
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } | Expr::Clock { .. } => {}
        Expr::Read { place } => check_place(place, scope, errs),
        Expr::Arg { name } => {
            if !scope.args.contains(name) {
                errs.push(format!("宣言のない引数: {name}"));
            }
        }
        Expr::Binary { a, b, .. } => {
            check_expr(a, scope, errs);
            check_expr(b, scope, errs);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            check_expr(a, scope, errs);
        }
        Expr::ListLength { list } => {
            if !scope.lists.contains(list) {
                errs.push(format!("ListLength の一覧が List ではない: {list}"));
            }
        }
    }
}
