//! 名前、型、代入の検査。ここを通ったプロジェクトだけ命令列にする。

use std::collections::HashMap;

use ez_core::builtin::{BATCH_ORDERS, CAMERA_VARS, EASING_KINDS, SHAPE_KINDS, SHOCKWAVE_KINDS};
use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Expr, Function, Place, Project, Stmt, VarKind,
};

use crate::error::Diagnostic;

type FlowCache = HashMap<(usize, bool), FuncSummary>;
const FLOW_DEPTH_LIMIT: usize = 32;

#[derive(Clone)]
struct FuncSummary {
    writes: Vec<bool>,
    reads: Vec<ReadEvent>,
}

#[derive(Clone)]
struct ReadEvent {
    global: usize,
    block: BlockId,
    name: String,
}

#[derive(Default)]
struct FlowState {
    stack: Vec<usize>,
    cache: FlowCache,
    collect: Option<Vec<ReadEvent>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    Unknown,
    Num,
    Text,
    Bool,
    Any,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Slot {
    Empty,
    Num(u32),
    Nums { base: u32, len: u32 },
    Val(u32),
    Vals { base: u32, len: u32 },
    List(u32),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum GKind {
    Scalar,
    Array(u32),
    List,
}

#[derive(Debug)]
pub(crate) struct Global {
    pub name: String,
    pub kind: GKind,
    pub ty: Ty,
    pub init_num: f64,
    pub preassigned: bool,
    pub slot: Slot,
    pub camera: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum LocalKind {
    Param,
    Output,
    Local,
}

#[derive(Debug)]
pub(crate) struct Local {
    pub name: String,
    pub kind: LocalKind,
    pub ty: Ty,
    pub slot: Slot,
}

pub(crate) struct FuncSem {
    pub calls: Vec<usize>,
}

pub(crate) struct Sem {
    pub diags: Vec<Diagnostic>,
    pub globals: Vec<Global>,
    pub global_names: HashMap<String, usize>,
    pub funcs: Vec<FuncSem>,
    pub func_names: HashMap<String, usize>,
    pub func_locals: Vec<Vec<Local>>,
    pub num_init: Vec<f64>,
    pub val_text: Vec<bool>,
    pub list_count: u32,
}

pub(crate) fn analyze(project: &Project) -> Sem {
    let mut sem = Sem {
        diags: Vec::new(),
        globals: Vec::new(),
        global_names: HashMap::new(),
        funcs: Vec::new(),
        func_names: HashMap::new(),
        func_locals: Vec::new(),
        num_init: Vec::new(),
        val_text: Vec::new(),
        list_count: 0,
    };
    build_symbols(project, &mut sem);
    structural(project, &mut sem);
    recursion(project, &mut sem);
    flow(project, &mut sem);
    infer(project, &mut sem);
    allocate(&mut sem);
    sem
}

fn build_symbols(project: &Project, sem: &mut Sem) {
    for var in &project.vars {
        if sem.global_names.contains_key(&var.name) {
            sem.diags.push(Diagnostic::new(
                None,
                format!("Duplicate name: {}", var.name),
            ));
        }
        let kind = match var.kind {
            VarKind::Scalar => GKind::Scalar,
            VarKind::Array { len } => {
                if len > u32::MAX as usize {
                    sem.diags.push(Diagnostic::new(
                        None,
                        format!("Array '{}' is too large", var.name),
                    ));
                    GKind::Array(0)
                } else {
                    GKind::Array(len as u32)
                }
            }
            VarKind::List => GKind::List,
        };
        let index = sem.globals.len();
        sem.global_names.entry(var.name.clone()).or_insert(index);
        sem.globals.push(Global {
            name: var.name.clone(),
            kind,
            ty: Ty::Unknown,
            init_num: 0.0,
            preassigned: false,
            slot: Slot::Empty,
            camera: false,
        });
    }
    for &(name, value) in CAMERA_VARS {
        if let Some(&index) = sem.global_names.get(name) {
            let global = &mut sem.globals[index];
            if !matches!(global.kind, GKind::Scalar) {
                sem.diags.push(Diagnostic::new(
                    None,
                    format!("'{name}' must be a numeric variable"),
                ));
            } else {
                global.init_num = value;
                global.preassigned = true;
                global.camera = true;
                global.ty = Ty::Num;
            }
        } else {
            let index = sem.globals.len();
            sem.global_names.insert(name.to_string(), index);
            sem.globals.push(Global {
                name: name.to_string(),
                kind: GKind::Scalar,
                ty: Ty::Num,
                init_num: value,
                preassigned: true,
                slot: Slot::Empty,
                camera: true,
            });
        }
    }
    for (index, func) in project.functions.iter().enumerate() {
        if sem.func_names.contains_key(&func.name) {
            sem.diags.push(Diagnostic::new(
                None,
                format!("Duplicate name: {}", func.name),
            ));
        } else {
            sem.func_names.insert(func.name.clone(), index);
        }
        sem.funcs.push(FuncSem { calls: Vec::new() });
        sem.func_locals.push(locals_of(func, &mut sem.diags));
    }
}

fn locals_of(func: &Function, diags: &mut Vec<Diagnostic>) -> Vec<Local> {
    let mut names = HashMap::new();
    let mut out = Vec::new();
    let mut push = |name: &str, kind: LocalKind, out: &mut Vec<Local>| {
        if names.contains_key(name) {
            diags.push(Diagnostic::new(None, format!("Duplicate name: {name}")));
        } else {
            names.insert(name.to_string(), out.len());
        }
        out.push(Local {
            name: name.to_string(),
            kind,
            ty: Ty::Unknown,
            slot: Slot::Empty,
        });
    };
    for name in &func.params {
        push(name, LocalKind::Param, &mut out);
    }
    for name in &func.outputs {
        push(name, LocalKind::Output, &mut out);
    }
    for name in &func.locals {
        push(name, LocalKind::Local, &mut out);
    }
    out
}

fn structural(project: &Project, sem: &mut Sem) {
    walk_blocks(&project.init, None, project, sem);
    walk_blocks(&project.frame, None, project, sem);
    for (index, func) in project.functions.iter().enumerate() {
        walk_blocks(&func.body, Some(index), project, sem);
    }
}

fn walk_blocks(blocks: &[Block], func: Option<usize>, project: &Project, sem: &mut Sem) {
    for block in blocks {
        walk_stmt(block, func, project, sem);
    }
}

fn walk_stmt(block: &Block, func: Option<usize>, project: &Project, sem: &mut Sem) {
    let id = block.id;
    match &block.stmt {
        Stmt::Assign { to, value, .. } => {
            check_place(to, false, func, id, sem);
            walk_expr(value, func, id, sem);
        }
        Stmt::Push { list, value } => {
            expect_list(list, id, sem);
            walk_expr(value, func, id, sem);
        }
        Stmt::Clear { list } => expect_list(list, id, sem),
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            walk_expr(cond, func, id, sem);
            walk_blocks(then, func, project, sem);
            walk_blocks(otherwise, func, project, sem);
        }
        Stmt::Repeat { times, body } => {
            walk_expr(times, func, id, sem);
            walk_blocks(body, func, project, sem);
        }
        Stmt::RepeatUntil { cond, body } => {
            walk_expr(cond, func, id, sem);
            walk_blocks(body, func, project, sem);
        }
        Stmt::Call {
            function,
            args,
            outputs,
        } => {
            match sem.func_names.get(function).copied() {
                Some(callee) => {
                    if let Some(caller) = func {
                        sem.funcs[caller].calls.push(callee);
                    }
                    let target = &project.functions[callee];
                    if args.len() != target.params.len() {
                        sem.diag(
                            id,
                            format!("Function '{function}' has the wrong number of arguments"),
                        );
                    }
                    if outputs.len() != target.outputs.len() {
                        sem.diag(
                            id,
                            format!("Function '{function}' has the wrong number of outputs"),
                        );
                    }
                }
                None => sem.diag(id, format!("Function '{function}' is not defined")),
            }
            for arg in args {
                walk_expr(arg, func, id, sem);
            }
            for output in outputs {
                check_place(&output.to, false, func, id, sem);
            }
        }
        Stmt::Builtin {
            builtin,
            args,
            outputs,
        } => {
            if args.len() > builtin.params().len() {
                sem.diag(
                    id,
                    format!(
                        "Builtin block {} has the wrong number of arguments",
                        builtin.label()
                    ),
                );
            }
            if outputs.len() != builtin.outputs().len() {
                sem.diag(
                    id,
                    format!(
                        "Builtin block {} has the wrong number of outputs",
                        builtin.label()
                    ),
                );
            }
            for arg in args.iter().flatten() {
                walk_expr(arg, func, id, sem);
            }
            check_choices(*builtin, args, id, sem);
            if *builtin == Builtin::BatchEasing {
                if let Some(output) = outputs.first() {
                    check_batch_place(&output.to, func, id, sem);
                }
            } else {
                for output in outputs {
                    check_place(&output.to, false, func, id, sem);
                }
            }
        }
        Stmt::Return | Stmt::Comment { .. } => {}
    }
}

fn check_choices(builtin: Builtin, args: &[Option<Expr>], id: BlockId, sem: &mut Sem) {
    let mut check = |name: &str, allowed: &[&str], label: &str| {
        let Some(index) = builtin.param_index(name) else {
            return;
        };
        let Some(Some(expr)) = args.get(index) else {
            return;
        };
        let Expr::Text { value } = expr else {
            return;
        };
        if !allowed.contains(&value.as_str()) {
            sem.diag(
                id,
                format!("Builtin block {label} cannot use kind '{value}'"),
            );
        }
    };
    match builtin {
        Builtin::Easing => check("kind", EASING_KINDS, "Easing"),
        Builtin::BatchEasing => {
            check("kind", EASING_KINDS, "Batch Easing");
            check("order", BATCH_ORDERS, "Batch Easing");
        }
        Builtin::Shape => check("shape", SHAPE_KINDS, "Shape"),
        Builtin::Shockwave => check("shape", SHOCKWAVE_KINDS, "Shockwave"),
        _ => {}
    }
}

fn walk_expr(expr: &Expr, func: Option<usize>, id: BlockId, sem: &mut Sem) {
    match expr {
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } | Expr::Clock { .. } => {}
        Expr::Read { place } => check_place(place, false, func, id, sem),
        Expr::Arg { name } => {
            if !param_exists(sem, func, name) {
                sem.diag(id, format!("Argument '{name}' is not defined"));
            }
        }
        Expr::Binary { a, b, .. } => {
            walk_expr(a, func, id, sem);
            walk_expr(b, func, id, sem);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            walk_expr(a, func, id, sem);
        }
        Expr::ListLength { list } => expect_list(list, id, sem),
    }
}

fn param_exists(sem: &Sem, func: Option<usize>, name: &str) -> bool {
    let Some(func) = func else {
        return false;
    };
    sem.func_locals[func]
        .iter()
        .any(|local| local.name == name && matches!(local.kind, LocalKind::Param))
}

fn expect_list(name: &str, id: BlockId, sem: &mut Sem) {
    match sem.global_names.get(name).copied() {
        Some(index) if matches!(sem.globals[index].kind, GKind::List) => {}
        Some(_) => sem.diag(id, format!("'{name}' is not a list")),
        None => sem.diag(id, format!("Variable '{name}' is not defined")),
    }
}

fn check_place(place: &Place, allow_whole: bool, func: Option<usize>, id: BlockId, sem: &mut Sem) {
    let Some(loc) = lookup(sem, func, &place.var) else {
        sem.diag(id, format!("Variable '{}' is not defined", place.var));
        return;
    };
    match loc {
        Loc::Global(index) => {
            let global = &sem.globals[index];
            match global.kind {
                GKind::Scalar => {
                    if place.index.is_some() {
                        sem.diag(
                            id,
                            format!("'{}' is not an array, so it cannot use an index", place.var),
                        );
                    }
                }
                GKind::Array(_) | GKind::List => {
                    if place.index.is_none() && !allow_whole {
                        sem.diag(id, format!("Array '{}' requires an index", place.var));
                    }
                }
            }
        }
        Loc::Local(func_index, local_index) => {
            let _ = (func_index, local_index);
            if place.index.is_some() {
                sem.diag(
                    id,
                    format!("'{}' is not an array, so it cannot use an index", place.var),
                );
            }
        }
    }
    if let Some(index) = &place.index {
        walk_index(index, func, id, sem);
    }
}

fn walk_index(expr: &Expr, func: Option<usize>, id: BlockId, sem: &mut Sem) {
    match expr {
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } | Expr::Clock { .. } => {}
        Expr::Read { place } => check_place(place, false, func, id, sem),
        Expr::Arg { name } => {
            if !param_exists(sem, func, name) {
                sem.diag(id, format!("Argument '{name}' is not defined"));
            }
        }
        Expr::Binary { a, b, .. } => {
            walk_index(a, func, id, sem);
            walk_index(b, func, id, sem);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => walk_index(a, func, id, sem),
        Expr::ListLength { list } => expect_list(list, id, sem),
    }
}

fn check_batch_place(place: &Place, func: Option<usize>, id: BlockId, sem: &mut Sem) {
    let Some(loc) = lookup(sem, func, &place.var) else {
        sem.diag(id, format!("Variable '{}' is not defined", place.var));
        return;
    };
    let ok = match loc {
        Loc::Global(index) => !matches!(sem.globals[index].kind, GKind::Scalar),
        Loc::Local(_, _) => false,
    };
    if !ok {
        sem.diag(
            id,
            "The output of builtin block Batch Easing must be an array or a list",
        );
    }
    if let Some(index) = &place.index {
        walk_index(index, func, id, sem);
    }
}

#[derive(Clone, Copy)]
enum Loc {
    Global(usize),
    Local(usize, usize),
}

fn lookup(sem: &Sem, func: Option<usize>, name: &str) -> Option<Loc> {
    if let Some(func) = func
        && let Some(index) = sem.func_locals[func]
            .iter()
            .position(|local| local.name == name && !matches!(local.kind, LocalKind::Param))
    {
        return Some(Loc::Local(func, index));
    }
    sem.global_names.get(name).copied().map(Loc::Global)
}

fn recursion(project: &Project, sem: &mut Sem) {
    let mut color = vec![0_u8; sem.funcs.len()];
    let mut stack = Vec::new();
    let mut seen = vec![false; sem.funcs.len()];
    for index in 0..sem.funcs.len() {
        dfs(index, project, sem, &mut color, &mut stack, &mut seen);
    }
}

fn dfs(
    index: usize,
    project: &Project,
    sem: &mut Sem,
    color: &mut [u8],
    stack: &mut Vec<usize>,
    seen: &mut [bool],
) {
    if color[index] == 1 {
        if let Some(at) = stack.iter().position(|item| *item == index) {
            for &func in &stack[at..] {
                if !seen[func] {
                    seen[func] = true;
                    sem.diag(
                        Option::<BlockId>::None,
                        format!("Function '{}' is recursive", project.functions[func].name),
                    );
                }
            }
        }
        return;
    }
    if color[index] == 2 {
        return;
    }
    color[index] = 1;
    stack.push(index);
    let calls = sem.funcs[index].calls.clone();
    for callee in calls {
        dfs(callee, project, sem, color, stack, seen);
    }
    stack.pop();
    color[index] = 2;
}

fn flow(project: &Project, sem: &mut Sem) {
    let mut assigned = sem
        .globals
        .iter()
        .map(|global| global.preassigned)
        .collect::<Vec<_>>();
    let mut state = FlowState::default();
    walk_flow(
        &project.init,
        None,
        &mut assigned,
        false,
        project,
        sem,
        &mut state,
    );
    walk_flow(
        &project.frame,
        None,
        &mut assigned,
        true,
        project,
        sem,
        &mut state,
    );
}

fn walk_flow(
    blocks: &[Block],
    func: Option<usize>,
    assigned: &mut Vec<bool>,
    in_frame: bool,
    project: &Project,
    sem: &mut Sem,
    state: &mut FlowState,
) -> bool {
    for block in blocks {
        if flow_stmt(block, func, assigned, in_frame, project, sem, state) {
            return true;
        }
    }
    false
}

fn flow_stmt(
    block: &Block,
    func: Option<usize>,
    assigned: &mut Vec<bool>,
    in_frame: bool,
    project: &Project,
    sem: &mut Sem,
    state: &mut FlowState,
) -> bool {
    let id = block.id;
    match &block.stmt {
        Stmt::Assign { to, how, value } => {
            flow_expr(value, func, assigned, in_frame, id, sem, state);
            if *how != Assign::Set {
                note_unassigned(to, func, assigned, id, sem, state);
            }
            if let Some(index) = &to.index {
                flow_expr(index, func, assigned, in_frame, id, sem, state);
            }
            mark_write(to, func, assigned, sem);
        }
        Stmt::Push { value, list } => {
            flow_expr(value, func, assigned, in_frame, id, sem, state);
            mark_name(list, assigned, sem);
        }
        Stmt::Clear { list } => mark_name(list, assigned, sem),
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            flow_expr(cond, func, assigned, in_frame, id, sem, state);
            let mut then_set = assigned.clone();
            let then_returns = walk_flow(then, func, &mut then_set, in_frame, project, sem, state);
            let mut else_set = assigned.clone();
            let else_returns = walk_flow(
                otherwise,
                func,
                &mut else_set,
                in_frame,
                project,
                sem,
                state,
            );
            if then_returns && else_returns {
                for index in 0..assigned.len() {
                    assigned[index] = then_set[index] && else_set[index];
                }
                return true;
            }
            if then_returns {
                assigned.clone_from_slice(&else_set);
            } else if else_returns {
                assigned.clone_from_slice(&then_set);
            } else {
                for index in 0..assigned.len() {
                    assigned[index] = then_set[index] && else_set[index];
                }
            }
        }
        Stmt::Repeat { times, body } => {
            flow_expr(times, func, assigned, in_frame, id, sem, state);
            if positive_repeat(times) {
                if walk_flow(body, func, assigned, in_frame, project, sem, state) {
                    return true;
                }
            } else {
                let mut body_set = assigned.clone();
                walk_flow(body, func, &mut body_set, in_frame, project, sem, state);
            }
        }
        Stmt::RepeatUntil { cond, body } => {
            flow_expr(cond, func, assigned, in_frame, id, sem, state);
            walk_flow(body, func, assigned, in_frame, project, sem, state);
        }
        Stmt::Call {
            function,
            args,
            outputs,
        } => {
            for arg in args {
                flow_expr(arg, func, assigned, in_frame, id, sem, state);
            }
            if let Some(callee) = sem.func_names.get(function).copied()
                && !state.stack.contains(&callee)
            {
                if state.stack.len() >= FLOW_DEPTH_LIMIT {
                    let message = "Function calls are too deep".to_string();
                    if !sem.diags.iter().any(|diag| diag.message == message) {
                        sem.diag(id, message);
                    }
                } else {
                    let summary = summarize_func(callee, in_frame, project, sem, state);
                    for event in &summary.reads {
                        if !assigned[event.global] {
                            record_read(event.clone(), sem, state);
                        }
                    }
                    for (index, written) in summary.writes.iter().enumerate() {
                        if *written {
                            assigned[index] = true;
                        }
                    }
                }
            }
            for output in outputs {
                mark_write(&output.to, func, assigned, sem);
            }
        }
        Stmt::Builtin { args, outputs, .. } => {
            for arg in args.iter().flatten() {
                flow_expr(arg, func, assigned, in_frame, id, sem, state);
            }
            for output in outputs {
                mark_write(&output.to, func, assigned, sem);
            }
        }
        Stmt::Return => return true,
        Stmt::Comment { .. } => {}
    }
    false
}

fn flow_expr(
    expr: &Expr,
    func: Option<usize>,
    assigned: &[bool],
    in_frame: bool,
    id: BlockId,
    sem: &mut Sem,
    state: &mut FlowState,
) {
    if !in_frame {
        return;
    }
    match expr {
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } | Expr::Clock { .. } => {}
        Expr::Read { place } => {
            if global_read(place, func, sem) {
                note_unassigned(place, func, assigned, id, sem, state);
            }
            if let Some(index) = &place.index {
                flow_expr(index, func, assigned, true, id, sem, state);
            }
        }
        Expr::Arg { .. } => {}
        Expr::Binary { a, b, .. } => {
            flow_expr(a, func, assigned, true, id, sem, state);
            flow_expr(b, func, assigned, true, id, sem, state);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            flow_expr(a, func, assigned, true, id, sem, state);
        }
        Expr::ListLength { list } => {
            if let Some(&index) = sem.global_names.get(list)
                && !assigned[index]
            {
                record_read(
                    ReadEvent {
                        global: index,
                        block: id,
                        name: list.clone(),
                    },
                    sem,
                    state,
                );
            }
        }
    }
}

fn summarize_func(
    callee: usize,
    in_frame: bool,
    project: &Project,
    sem: &mut Sem,
    state: &mut FlowState,
) -> FuncSummary {
    let key = (callee, in_frame);
    if let Some(summary) = state.cache.get(&key).cloned() {
        return summary;
    }
    let mut assigned = sem
        .globals
        .iter()
        .map(|global| global.preassigned)
        .collect::<Vec<_>>();
    let saved = state.collect.take();
    state.collect = Some(Vec::new());
    state.stack.push(callee);
    walk_flow(
        &project.functions[callee].body,
        Some(callee),
        &mut assigned,
        in_frame,
        project,
        sem,
        state,
    );
    state.stack.pop();
    let reads = state.collect.take().unwrap_or_default();
    state.collect = saved;
    let summary = FuncSummary {
        writes: assigned,
        reads,
    };
    state.cache.insert(key, summary.clone());
    summary
}

fn record_read(event: ReadEvent, sem: &mut Sem, state: &mut FlowState) {
    if let Some(events) = state.collect.as_mut() {
        events.push(event);
    } else {
        sem.diag(
            event.block,
            format!("Variable '{}' is read before it is assigned", event.name),
        );
    }
}

fn positive_repeat(expr: &Expr) -> bool {
    let Expr::Num { value } = expr else {
        return false;
    };
    *value >= 0.5
}

fn global_read(place: &Place, func: Option<usize>, sem: &Sem) -> bool {
    matches!(lookup(sem, func, &place.var), Some(Loc::Global(_)))
}

fn note_unassigned(
    place: &Place,
    func: Option<usize>,
    assigned: &[bool],
    id: BlockId,
    sem: &mut Sem,
    state: &mut FlowState,
) {
    if let Some(Loc::Global(index)) = lookup(sem, func, &place.var)
        && !assigned[index]
    {
        record_read(
            ReadEvent {
                global: index,
                block: id,
                name: place.var.clone(),
            },
            sem,
            state,
        );
    }
}

fn mark_write(place: &Place, func: Option<usize>, assigned: &mut [bool], sem: &Sem) {
    if let Some(Loc::Global(index)) = lookup(sem, func, &place.var) {
        assigned[index] = true;
    }
}

fn mark_name(name: &str, assigned: &mut [bool], sem: &Sem) {
    if let Some(&index) = sem.global_names.get(name) {
        assigned[index] = true;
    }
}

fn infer(project: &Project, sem: &mut Sem) {
    for _ in 0..sem.globals.len() + sem.func_locals.iter().map(Vec::len).sum::<usize>() + 4 {
        let mut changed = false;
        changed |= infer_blocks(&project.init, None, project, sem);
        changed |= infer_blocks(&project.frame, None, project, sem);
        for (index, func) in project.functions.iter().enumerate() {
            changed |= infer_blocks(&func.body, Some(index), project, sem);
        }
        if !changed {
            break;
        }
    }
    for global in &mut sem.globals {
        if global.ty == Ty::Unknown {
            global.ty = Ty::Num;
        }
        if global.camera && global.ty != Ty::Num {
            sem.diags.push(Diagnostic::new(
                None,
                format!("'{}' must be a numeric variable", global.name),
            ));
            global.ty = Ty::Num;
        }
    }
    for locals in &mut sem.func_locals {
        for local in locals {
            if local.ty == Ty::Unknown {
                local.ty = Ty::Num;
            }
        }
    }
}

fn infer_blocks(blocks: &[Block], func: Option<usize>, project: &Project, sem: &mut Sem) -> bool {
    let mut changed = false;
    for block in blocks {
        changed |= infer_stmt(block, func, project, sem);
    }
    changed
}

fn infer_stmt(block: &Block, func: Option<usize>, project: &Project, sem: &mut Sem) -> bool {
    match &block.stmt {
        Stmt::Assign { to, how, value } => {
            let got = contrib(*how, expr_ty(value, func, sem));
            set_place_ty(to, func, got, sem)
        }
        Stmt::Push { .. } | Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => false,
        Stmt::If {
            then, otherwise, ..
        } => infer_blocks(then, func, project, sem) | infer_blocks(otherwise, func, project, sem),
        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
            infer_blocks(body, func, project, sem)
        }
        Stmt::Call {
            function,
            args,
            outputs,
        } => {
            let mut changed = false;
            if let Some(callee) = sem.func_names.get(function).copied() {
                let params = project.functions[callee].params.len();
                for (index, arg) in args.iter().take(params).enumerate() {
                    changed |= set_local_ty(
                        callee,
                        &project.functions[callee].params[index],
                        expr_ty(arg, func, sem),
                        sem,
                    );
                }
                for (index, output) in outputs.iter().enumerate() {
                    if index >= project.functions[callee].outputs.len() {
                        break;
                    }
                    let name = &project.functions[callee].outputs[index];
                    let got = local_ty(sem, callee, name).unwrap_or(Ty::Unknown);
                    changed |= set_place_ty(&output.to, func, contrib(output.how, got), sem);
                }
            }
            changed
        }
        Stmt::Builtin {
            builtin, outputs, ..
        } => {
            let mut changed = false;
            let out_ty = match builtin {
                Builtin::Easing | Builtin::Distance | Builtin::Direction | Builtin::Clamp => {
                    Ty::Num
                }
                Builtin::BatchEasing => Ty::Num,
                Builtin::Rotate | Builtin::Bezier => Ty::Num,
                _ => Ty::Unknown,
            };
            if out_ty != Ty::Unknown {
                for output in outputs {
                    changed |= set_place_ty(&output.to, func, contrib(output.how, out_ty), sem);
                }
            }
            changed
        }
    }
}

fn contrib(how: Assign, ty: Ty) -> Ty {
    match how {
        Assign::Set => ty,
        Assign::Add | Assign::Mul => Ty::Num,
        Assign::Join => Ty::Text,
    }
}

fn set_place_ty(place: &Place, func: Option<usize>, ty: Ty, sem: &mut Sem) -> bool {
    if ty == Ty::Unknown {
        return false;
    }
    match lookup(sem, func, &place.var) {
        Some(Loc::Global(index)) => set_ty(&mut sem.globals[index].ty, ty),
        Some(Loc::Local(func_index, local_index)) => {
            set_ty(&mut sem.func_locals[func_index][local_index].ty, ty)
        }
        None => false,
    }
}

fn set_local_ty(func: usize, name: &str, ty: Ty, sem: &mut Sem) -> bool {
    if ty == Ty::Unknown {
        return false;
    }
    let Some(index) = sem.func_locals[func]
        .iter()
        .position(|local| local.name == name && matches!(local.kind, LocalKind::Param))
    else {
        return false;
    };
    set_ty(&mut sem.func_locals[func][index].ty, ty)
}

fn set_ty(slot: &mut Ty, next: Ty) -> bool {
    let merged = merge(*slot, next);
    if merged == *slot {
        false
    } else {
        *slot = merged;
        true
    }
}

fn merge(left: Ty, right: Ty) -> Ty {
    match (left, right) {
        (Ty::Unknown, other) | (other, Ty::Unknown) => other,
        (Ty::Any, _) | (_, Ty::Any) => Ty::Any,
        (left, right) if left == right => left,
        _ => Ty::Any,
    }
}

fn local_ty(sem: &Sem, func: usize, name: &str) -> Option<Ty> {
    sem.func_locals[func]
        .iter()
        .find(|local| local.name == name)
        .map(|local| local.ty)
}

fn expr_ty(expr: &Expr, func: Option<usize>, sem: &Sem) -> Ty {
    match expr {
        Expr::Num { .. } | Expr::Clock { .. } => Ty::Num,
        Expr::Text { .. } => Ty::Text,
        Expr::Bool { .. } => Ty::Bool,
        Expr::Read { place } => read_ty(place, func, sem),
        Expr::Arg { name } => func
            .and_then(|func| {
                sem.func_locals[func].iter().find(|local| {
                    local.name == name.as_str() && matches!(local.kind, LocalKind::Param)
                })
            })
            .map(|local| local.ty)
            .unwrap_or(Ty::Unknown),
        Expr::Binary { kind, .. } => match kind {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                Ty::Num
            }
            BinaryOp::Lt
            | BinaryOp::Gt
            | BinaryOp::Eq
            | BinaryOp::And
            | BinaryOp::Or
            | BinaryOp::Contains => Ty::Bool,
            BinaryOp::Join | BinaryOp::LetterOf => Ty::Text,
        },
        Expr::Not { .. } => Ty::Bool,
        Expr::Math { .. } | Expr::Length { .. } | Expr::ListLength { .. } => Ty::Num,
    }
}

fn read_ty(place: &Place, func: Option<usize>, sem: &Sem) -> Ty {
    let (base, listed) = match lookup(sem, func, &place.var) {
        Some(Loc::Global(index)) => (
            sem.globals[index].ty,
            matches!(sem.globals[index].kind, GKind::List),
        ),
        Some(Loc::Local(func_index, index)) => (sem.func_locals[func_index][index].ty, false),
        None => return Ty::Unknown,
    };
    let Some(index) = &place.index else {
        return base;
    };
    if listed {
        return merge(base, Ty::Text);
    }
    match lit_index(index) {
        Some(at) => {
            let len = array_len(sem, func, &place.var).unwrap_or(0);
            if at >= 1 && at as u32 <= len {
                base
            } else {
                Ty::Text
            }
        }
        None => merge(base, Ty::Text),
    }
}

fn array_len(sem: &Sem, func: Option<usize>, name: &str) -> Option<u32> {
    match lookup(sem, func, name) {
        Some(Loc::Global(index)) => match sem.globals[index].kind {
            GKind::Array(len) => Some(len),
            GKind::List => Some(u32::MAX),
            GKind::Scalar => None,
        },
        _ => None,
    }
}

fn lit_index(expr: &Expr) -> Option<i64> {
    let Expr::Num { value } = expr else {
        return None;
    };
    if !value.is_finite() {
        return Some(-1);
    }
    let value = if value.is_nan() { 0.0 } else { *value };
    Some(value.floor() as i64)
}

fn allocate(sem: &mut Sem) {
    let mut num_need = 0_u64;
    let mut val_need = 0_u64;
    for global in &sem.globals {
        let count = match global.kind {
            GKind::Scalar => 1,
            GKind::Array(len) => u64::from(len),
            GKind::List => 0,
        };
        if global.ty == Ty::Num {
            num_need += count;
        } else if !matches!(global.kind, GKind::List) {
            val_need += count;
        }
    }
    for locals in &sem.func_locals {
        for local in locals {
            if local.ty == Ty::Num {
                num_need += 1;
            } else {
                val_need += 1;
            }
        }
    }
    if num_need > u64::from(u32::MAX) || val_need > u64::from(u32::MAX) {
        sem.diags.push(Diagnostic::new(None, "Too many variables"));
        return;
    }
    let mut nums = 0_u32;
    let mut vals = 0_u32;
    for global in &mut sem.globals {
        global.slot = alloc_global(
            global,
            &mut nums,
            &mut vals,
            &mut sem.list_count,
            &mut sem.num_init,
            &mut sem.val_text,
        );
    }
    for locals in &mut sem.func_locals {
        for local in locals.iter_mut() {
            local.slot = alloc_scalar(
                local.ty,
                &mut nums,
                &mut vals,
                &mut sem.num_init,
                &mut sem.val_text,
            );
        }
    }
}

fn alloc_global(
    global: &Global,
    nums: &mut u32,
    vals: &mut u32,
    lists: &mut u32,
    num_init: &mut Vec<f64>,
    val_text: &mut Vec<bool>,
) -> Slot {
    match global.kind {
        GKind::List => {
            let slot = *lists;
            *lists += 1;
            Slot::List(slot)
        }
        GKind::Scalar => alloc_scalar(global.ty, nums, vals, num_init, val_text)
            .with_init(global.init_num, num_init),
        GKind::Array(len) => {
            if global.ty == Ty::Num {
                let base = *nums;
                for _ in 0..len {
                    num_init.push(0.0);
                }
                *nums += len;
                Slot::Nums { base, len }
            } else {
                let base = *vals;
                let text = global.ty == Ty::Text;
                for _ in 0..len {
                    val_text.push(text);
                }
                *vals += len;
                Slot::Vals { base, len }
            }
        }
    }
}

fn alloc_scalar(
    ty: Ty,
    nums: &mut u32,
    vals: &mut u32,
    num_init: &mut Vec<f64>,
    val_text: &mut Vec<bool>,
) -> Slot {
    if ty == Ty::Num {
        let slot = *nums;
        *nums += 1;
        num_init.push(0.0);
        Slot::Num(slot)
    } else {
        let slot = *vals;
        *vals += 1;
        val_text.push(ty == Ty::Text);
        Slot::Val(slot)
    }
}

impl Slot {
    fn with_init(self, init: f64, num_init: &mut [f64]) -> Self {
        if let Slot::Num(slot) = self
            && let Some(cell) = num_init.get_mut(slot as usize)
        {
            *cell = init;
        }
        self
    }
}

impl Sem {
    fn diag(&mut self, block: impl Into<Option<BlockId>>, message: impl Into<String>) {
        self.diags.push(Diagnostic::new(block.into(), message));
    }
}

pub(crate) fn slot_named(sem: &Sem, func: Option<usize>, name: &str) -> Option<Slot> {
    match lookup(sem, func, name) {
        Some(Loc::Global(index)) => Some(sem.globals[index].slot),
        Some(Loc::Local(func, index)) => Some(sem.func_locals[func][index].slot),
        None => None,
    }
}

pub(crate) fn global_list_slot(sem: &Sem, name: &str) -> Option<u32> {
    let index = sem.global_names.get(name).copied()?;
    match sem.globals[index].slot {
        Slot::List(slot) => Some(slot),
        _ => None,
    }
}

pub(crate) fn param_slot(sem: &Sem, func: usize, name: &str) -> Option<Slot> {
    sem.func_locals[func]
        .iter()
        .find(|local| local.name == name && matches!(local.kind, LocalKind::Param))
        .map(|local| local.slot)
}

pub(crate) fn ty_of(sem: &Sem, func: Option<usize>, expr: &Expr) -> Ty {
    expr_ty(expr, func, sem)
}
