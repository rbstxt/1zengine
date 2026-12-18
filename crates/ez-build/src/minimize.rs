//! 生成した定義の全体を見て、動きを変えずにブロックを減らす。
//!
//! 定義は画面を更新しない設定で、途中でほかのスクリプトが割り込まない。そのため変数の値は
//! 文の並びだけで追える。書き出しは次の順に行う。
//!
//! 1. 式の整理、定数の受け渡し、読まれない代入の削除、1か所からしか呼ばない定義の展開
//! 2. 形の似た文の並びを、違う所を引数にした定義へまとめる
//! 3. 同じ式を何度も計算する所を一時変数にする

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use ez_core::{BinaryOp, MathOp};

use crate::generate::{EFF_NAMES, SIZE_COSTUMES, sexpr_block_count, sstmt_block_count};
use crate::ir::{
    ConstVal, DefInfo, SExpr, SStmt, const_binary, const_math, s_length, s_math, s_not,
};

// スプライトの状態の名前。変数の ID には空白の制御文字が入らない。
const EFFECT_STATES: [&str; 7] = [
    "\u{1}color",
    "\u{1}brightness",
    "\u{1}ghost",
    "\u{1}fisheye",
    "\u{1}whirl",
    "\u{1}pixelate",
    "\u{1}mosaic",
];
const POSITION: &str = "\u{1}position";
const DIRECTION: &str = "\u{1}direction";
const SIZE: &str = "\u{1}size";
const COSTUME: &str = "\u{1}costume";

/// 名前と ID の発番。新しい変数は `scalars` に足す。
pub(crate) struct Names<'a> {
    pub next_id: &'a mut dyn FnMut() -> String,
    pub scalars: &'a mut Vec<(String, String)>,
    pub lists: &'a mut Vec<(String, String)>,
}

impl Names<'_> {
    fn scalar(&mut self, numeric: bool) -> SExpr {
        let id = (self.next_id)();
        let name = format!("~m{id}");
        self.scalars.push((id.clone(), name.clone()));
        SExpr::Var { id, name, numeric }
    }
}

pub(crate) fn minimize(defs: &mut Vec<DefInfo>, flag: &mut Vec<SStmt>, names: &mut Names<'_>) {
    // 旗の本体も同じ規則で扱えるよう、最後の定義として並べておく。
    defs.push(DefInfo {
        proccode: String::new(),
        direct_params: Vec::new(),
        arg_ids: Vec::new(),
        warp: false,
        body: std::mem::take(flag),
    });
    settle(defs, names);
    merge_effect_resets(defs);
    crate::outline::share_similar_sequences(defs, names.next_id);
    settle(defs, names);
    localize_args(defs, names);
    share_expressions(defs, names);
    settle(defs, names);
    let index = flag_index_of(defs);
    *flag = defs.remove(index).body;
    // 旗より後ろに足した定義の番号が1つ詰まる。
    let shifted: Vec<usize> = (0..=defs.len())
        .map(|i| i - usize::from(i > index))
        .collect();
    renumber(flag, &shifted);
    for def in defs.iter_mut() {
        renumber(&mut def.body, &shifted);
    }
    drop_unused_variables(defs, flag, names);
}

/// 旗の本体を入れた定義の今の番号。展開と削除でずれる。
fn flag_index_of(defs: &[DefInfo]) -> usize {
    defs.iter()
        .position(|def| def.proccode.is_empty())
        .expect("旗の本体があります")
}

fn settle(defs: &mut Vec<DefInfo>, names: &mut Names<'_>) {
    for _ in 0..8 {
        let before = total(defs);
        for def in defs.iter_mut() {
            tidy(&mut def.body);
        }
        spread_constants(defs);
        for def in defs.iter_mut() {
            tidy(&mut def.body);
        }
        drop_zero_effects(defs);
        drop_unread_writes(defs);
        let flow = Flow::new(defs);
        let writes = def_writes(defs);
        for (def, end) in defs.iter_mut().zip(&flow.after) {
            drop_dead_stores(&mut def.body, &mut end.clone(), end, &flow);
        }
        let flow = Flow::new(defs);
        for (def, end) in defs.iter_mut().zip(&flow.after) {
            forward_once(&mut def.body, end, end, &flow, &writes);
        }
        drop_empty_calls(defs);
        drop_spare_params(defs);
        inline_single_calls(defs, names);
        if total(defs) == before {
            break;
        }
    }
}

pub(crate) fn blocks_of(stmts: &[SStmt]) -> usize {
    stmts.iter().map(sstmt_block_count).sum()
}

fn total(defs: &[DefInfo]) -> usize {
    defs.iter()
        .map(|def| 2 + def.direct_params.len() + blocks_of(&def.body))
        .sum()
}

// ---------- 式と文をたどる道具 ----------

/// 式の値がどう使われるか。数として使う所では `* 1` や `+ 0` を外せる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    Value,
    Num,
    Bool,
    Index,
}

/// 文が直接持つ式。入れ子の文の中は見ない。
pub(crate) fn exprs(stmt: &SStmt) -> Vec<(&SExpr, Use)> {
    match stmt {
        SStmt::SetVar { value, .. } => vec![(value, Use::Value)],
        SStmt::SetEffect { value, .. } => vec![(value, Use::Num)],
        SStmt::Goto { x, y } => vec![(x, Use::Num), (y, Use::Num)],
        SStmt::PointDir { dir } => vec![(dir, Use::Num)],
        SStmt::SetSize { size } => vec![(size, Use::Num)],
        SStmt::SwitchCostume { costume } => vec![(costume, Use::Value)],
        SStmt::PlaySound { name } => vec![(name, Use::Value)],
        SStmt::If { cond, .. } | SStmt::RepeatUntil { cond, .. } => vec![(cond, Use::Bool)],
        SStmt::Repeat { times, .. } => vec![(times, Use::Num)],
        SStmt::Call { args, .. } => args.iter().map(|arg| (arg, Use::Value)).collect(),
        SStmt::AddToList { item, .. } => vec![(item, Use::Value)],
        SStmt::DeleteList { index, .. } => vec![(index, Use::Index)],
        SStmt::ReplaceList { index, item, .. } => vec![(index, Use::Index), (item, Use::Value)],
        SStmt::Stamp
        | SStmt::PenClear
        | SStmt::Hide
        | SStmt::ResetTimer
        | SStmt::ClearGfx
        | SStmt::Stop
        | SStmt::ClearList { .. } => Vec::new(),
    }
}

pub(crate) fn exprs_mut(stmt: &mut SStmt) -> Vec<(&mut SExpr, Use)> {
    match stmt {
        SStmt::SetVar { value, .. } => vec![(value, Use::Value)],
        SStmt::SetEffect { value, .. } => vec![(value, Use::Num)],
        SStmt::Goto { x, y } => vec![(x, Use::Num), (y, Use::Num)],
        SStmt::PointDir { dir } => vec![(dir, Use::Num)],
        SStmt::SetSize { size } => vec![(size, Use::Num)],
        SStmt::SwitchCostume { costume } => vec![(costume, Use::Value)],
        SStmt::PlaySound { name } => vec![(name, Use::Value)],
        SStmt::If { cond, .. } | SStmt::RepeatUntil { cond, .. } => vec![(cond, Use::Bool)],
        SStmt::Repeat { times, .. } => vec![(times, Use::Num)],
        SStmt::Call { args, .. } => args.iter_mut().map(|arg| (arg, Use::Value)).collect(),
        SStmt::AddToList { item, .. } => vec![(item, Use::Value)],
        SStmt::DeleteList { index, .. } => vec![(index, Use::Index)],
        SStmt::ReplaceList { index, item, .. } => vec![(index, Use::Index), (item, Use::Value)],
        SStmt::Stamp
        | SStmt::PenClear
        | SStmt::Hide
        | SStmt::ResetTimer
        | SStmt::ClearGfx
        | SStmt::Stop
        | SStmt::ClearList { .. } => Vec::new(),
    }
}

pub(crate) fn bodies(stmt: &SStmt) -> Vec<&Vec<SStmt>> {
    match stmt {
        SStmt::If { then, els, .. } => vec![then, els],
        SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => vec![body],
        _ => Vec::new(),
    }
}

pub(crate) fn bodies_mut(stmt: &mut SStmt) -> Vec<&mut Vec<SStmt>> {
    match stmt {
        SStmt::If { then, els, .. } => vec![then, els],
        SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => vec![body],
        _ => Vec::new(),
    }
}

pub(crate) fn children(expr: &SExpr) -> Vec<&SExpr> {
    match expr {
        SExpr::Binary { a, b, .. } => vec![a, b],
        SExpr::Not(a) | SExpr::Math { a, .. } | SExpr::Length(a) => vec![a],
        SExpr::ListItem { index, .. } => vec![index],
        SExpr::ListContains { item, .. } => vec![item],
        _ => Vec::new(),
    }
}

fn children_mut(expr: &mut SExpr) -> Vec<&mut SExpr> {
    match expr {
        SExpr::Binary { a, b, .. } => vec![a, b],
        SExpr::Not(a) | SExpr::Math { a, .. } | SExpr::Length(a) => vec![a],
        SExpr::ListItem { index, .. } => vec![index],
        SExpr::ListContains { item, .. } => vec![item],
        _ => Vec::new(),
    }
}

pub(crate) fn any_expr(expr: &SExpr, test: &mut dyn FnMut(&SExpr) -> bool) -> bool {
    test(expr)
        || children(expr)
            .into_iter()
            .any(|child| any_expr(child, test))
}

fn each_expr(stmts: &[SStmt], visit: &mut dyn FnMut(&SExpr)) {
    for stmt in stmts {
        for (expr, _) in exprs(stmt) {
            any_expr(expr, &mut |part| {
                visit(part);
                false
            });
        }
        for body in bodies(stmt) {
            each_expr(body, visit);
        }
    }
}

/// 式が読む変数とリストの ID。
pub(crate) fn reads_of(expr: &SExpr) -> HashSet<String> {
    let mut out = HashSet::new();
    any_expr(expr, &mut |part| {
        if let SExpr::Var { id, .. }
        | SExpr::ListItem { id, .. }
        | SExpr::ListLen { id, .. }
        | SExpr::ListContains { id, .. } = part
        {
            out.insert(id.clone());
        }
        false
    });
    out
}

fn written_id(stmt: &SStmt) -> Option<&String> {
    match stmt {
        SStmt::SetVar { id, .. }
        | SStmt::AddToList { id, .. }
        | SStmt::ClearList { id, .. }
        | SStmt::DeleteList { id, .. }
        | SStmt::ReplaceList { id, .. } => Some(id),
        _ => None,
    }
}

/// 文が変えるスプライトの状態。変数と同じ表に、重ならない名前で入れる。
fn state_writes(stmt: &SStmt) -> &'static [&'static str] {
    match stmt {
        SStmt::SetEffect { effect, .. } => {
            let i = EFF_NAMES.iter().position(|name| name == effect);
            let i = i.expect("効果の名前です");
            &EFFECT_STATES[i..=i]
        }
        SStmt::ClearGfx => &EFFECT_STATES,
        SStmt::Goto { .. } => &[POSITION],
        SStmt::PointDir { .. } => &[DIRECTION],
        SStmt::SetSize { .. } => &[SIZE],
        SStmt::SwitchCostume { .. } => &[COSTUME],
        _ => &[],
    }
}

/// 文の結果に関わるスプライトの状態。Scratch は、動かす先と大きさを今の絵に合わせて制限する。
fn state_reads(stmt: &SStmt) -> &'static [&'static str] {
    match stmt {
        SStmt::Goto { .. } => &[DIRECTION, SIZE, COSTUME],
        SStmt::SetSize { .. } => &[COSTUME],
        SStmt::Stamp => &[POSITION, DIRECTION, SIZE, COSTUME],
        _ => &[],
    }
}

/// 大きさの制限を外す絵の名前。必ずあるので、切り替えは失敗しない。
fn is_size_costume(costume: &SExpr) -> bool {
    match costume {
        SExpr::Text(name) => name.starts_with(SIZE_COSTUMES),
        SExpr::Binary {
            op: BinaryOp::Join,
            a,
            ..
        } => is_size_costume(a),
        _ => false,
    }
}

/// 文が書き換える変数とリストと状態。呼び出す定義の中も含む。
pub(crate) fn writes_of(stmt: &SStmt, defs: &[HashSet<String>], out: &mut HashSet<String>) {
    if let Some(id) = written_id(stmt) {
        out.insert(id.clone());
    }
    out.extend(state_writes(stmt).iter().map(|id| (*id).to_owned()));
    if let SStmt::Call { def, .. } = stmt {
        out.extend(defs[*def].iter().cloned());
    }
    for body in bodies(stmt) {
        for stmt in body {
            writes_of(stmt, defs, out);
        }
    }
}

fn calls_in(stmts: &[SStmt], visit: &mut dyn FnMut(usize)) {
    for stmt in stmts {
        if let SStmt::Call { def, .. } = stmt {
            visit(*def);
        }
        for body in bodies(stmt) {
            calls_in(body, visit);
        }
    }
}

/// 定義ごとに、呼ぶと書き換わる変数とリストを集める。
pub(crate) fn def_writes(defs: &[DefInfo]) -> Vec<HashSet<String>> {
    let empty = vec![HashSet::new(); defs.len()];
    let mut out: Vec<HashSet<String>> = defs
        .iter()
        .map(|def| {
            let mut ids = HashSet::new();
            for stmt in &def.body {
                writes_of(stmt, &empty, &mut ids);
            }
            ids
        })
        .collect();
    let calls: Vec<HashSet<usize>> = defs
        .iter()
        .map(|def| {
            let mut calls = HashSet::new();
            calls_in(&def.body, &mut |callee| {
                calls.insert(callee);
            });
            calls
        })
        .collect();
    loop {
        let mut changed = false;
        for i in 0..defs.len() {
            for &callee in &calls[i] {
                if callee == i {
                    continue;
                }
                let added: Vec<String> = out[callee].difference(&out[i]).cloned().collect();
                changed |= !added.is_empty();
                out[i].extend(added);
            }
        }
        if !changed {
            return out;
        }
    }
}

pub(crate) fn contains_stop(stmts: &[SStmt]) -> bool {
    stmts.iter().any(|stmt| {
        matches!(stmt, SStmt::Stop) || bodies(stmt).into_iter().any(|body| contains_stop(body))
    })
}

fn contains_loop(stmts: &[SStmt]) -> bool {
    stmts.iter().any(|stmt| {
        matches!(stmt, SStmt::Repeat { .. } | SStmt::RepeatUntil { .. })
            || bodies(stmt).into_iter().any(|body| contains_loop(body))
    })
}

pub(crate) fn hash_expr(expr: &SExpr, hasher: &mut DefaultHasher) {
    std::mem::discriminant(expr).hash(hasher);
    match expr {
        SExpr::Num(value) => value.to_bits().hash(hasher),
        SExpr::Text(value) => value.hash(hasher),
        SExpr::Bool(value) => value.hash(hasher),
        SExpr::Var { id, .. }
        | SExpr::ListItem { id, .. }
        | SExpr::ListLen { id, .. }
        | SExpr::ListContains { id, .. } => id.hash(hasher),
        SExpr::Arg { name } => name.hash(hasher),
        SExpr::Binary { op, .. } => op.hash(hasher),
        SExpr::Math { op, .. } => op.hash(hasher),
        SExpr::Timer | SExpr::Not(_) | SExpr::Length(_) => {}
    }
    for child in children(expr) {
        hash_expr(child, hasher);
    }
}

// ---------- 式の整理 ----------

fn is_bool(expr: &SExpr) -> bool {
    matches!(
        expr,
        SExpr::Bool(_)
            | SExpr::Not(_)
            | SExpr::ListContains { .. }
            | SExpr::Binary {
                op: BinaryOp::Lt
                    | BinaryOp::Gt
                    | BinaryOp::Eq
                    | BinaryOp::And
                    | BinaryOp::Or
                    | BinaryOp::Contains,
                ..
            }
    )
}

/// 無限大や NaN を新しく作らない式。`* 0` を 0 にしてよい。
fn stays_finite(expr: &SExpr) -> bool {
    match expr {
        SExpr::Num(value) => value.is_finite(),
        SExpr::Math { op, a } => {
            matches!(
                op,
                MathOp::Sin
                    | MathOp::Cos
                    | MathOp::Abs
                    | MathOp::Floor
                    | MathOp::Ceiling
                    | MathOp::Round
                    | MathOp::Atan
            ) && stays_finite(a)
        }
        SExpr::Binary { op, a, b } => {
            matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
                && stays_finite(a)
                && stays_finite(b)
        }
        _ => true,
    }
}

fn num(expr: &SExpr) -> Option<f64> {
    match expr {
        SExpr::Num(value) if value.is_finite() => Some(*value),
        _ => None,
    }
}

fn pair(op: BinaryOp, a: SExpr, b: SExpr) -> SExpr {
    SExpr::Binary {
        op,
        a: Box::new(a),
        b: Box::new(b),
    }
}

/// `x + c` を、`c` が負なら `x - |c|` にせず、いつも足し算の形にそろえる。
/// 形がそろうと、似た並びをまとめやすい。
fn plus(x: SExpr, c: f64) -> SExpr {
    if let SExpr::Num(value) = x {
        return SExpr::Num(value + c);
    }
    if c == 0.0 && x.is_numeric() {
        return x;
    }
    pair(BinaryOp::Add, x, SExpr::Num(c))
}

/// `exact` のときは、浮動小数点の丸めが変わる組み替えをしない。
fn rebuild(op: BinaryOp, a: SExpr, b: SExpr, exact: bool) -> SExpr {
    if let (Some(x), Some(y)) = (a.const_val(), b.const_val()) {
        return match const_binary(op, &x, &y) {
            ConstVal::Num(value) => SExpr::Num(value),
            ConstVal::Text(value) => SExpr::Text(value),
            ConstVal::Bool(value) => SExpr::Bool(value),
        };
    }
    match op {
        BinaryOp::Add => {
            // 足す順を入れ替えても結果は同じなので、定数は右に置く。
            if let Some(c) = num(&a) {
                return rebuild(op, b, SExpr::Num(c), exact);
            }
            if let Some(c) = num(&b) {
                if !exact
                    && let SExpr::Binary {
                        op: inner,
                        a: x,
                        b: y,
                    } = &a
                {
                    match (inner, num(x), num(y)) {
                        (BinaryOp::Add, _, Some(d)) => return plus((**x).clone(), d + c),
                        (BinaryOp::Sub, Some(d), _) => {
                            return pair(BinaryOp::Sub, SExpr::Num(d + c), (**y).clone());
                        }
                        _ => {}
                    }
                }
                return plus(a, c);
            }
            if let SExpr::Binary {
                op: BinaryOp::Mul,
                a: x,
                b: y,
            } = &b
                && num(y) == Some(-1.0)
            {
                return rebuild(BinaryOp::Sub, a, (**x).clone(), exact);
            }
        }
        BinaryOp::Sub => {
            if let Some(c) = num(&b) {
                return rebuild(BinaryOp::Add, a, SExpr::Num(-c), exact);
            }
            if let Some(c) = num(&a)
                && !exact
                && let SExpr::Binary {
                    op: inner,
                    a: x,
                    b: y,
                } = &b
            {
                match (inner, num(x), num(y)) {
                    (BinaryOp::Add, _, Some(d)) => {
                        return pair(BinaryOp::Sub, SExpr::Num(c - d), (**x).clone());
                    }
                    (BinaryOp::Sub, Some(d), _) => return plus((**y).clone(), c - d),
                    _ => {}
                }
            }
        }
        BinaryOp::Mul => {
            if let Some(c) = num(&a) {
                return rebuild(op, b, SExpr::Num(c), exact);
            }
            if let Some(c) = num(&b) {
                if c == 0.0 && stays_finite(&a) {
                    return SExpr::Num(0.0);
                }
                if c == 1.0 && a.is_numeric() {
                    return a;
                }
                if !exact
                    && let SExpr::Binary {
                        op: BinaryOp::Mul,
                        a: x,
                        b: y,
                    } = &a
                    && let Some(d) = num(y)
                {
                    return rebuild(op, (**x).clone(), SExpr::Num(d * c), exact);
                }
            }
        }
        BinaryOp::Div => {
            if num(&b) == Some(1.0) && a.is_numeric() {
                return a;
            }
        }
        BinaryOp::And | BinaryOp::Or => {
            let neutral = op == BinaryOp::And;
            for (constant, other) in [(&a, &b), (&b, &a)] {
                if let Some(value) = constant.const_val() {
                    if value.to_bool() != neutral {
                        return SExpr::Bool(!neutral);
                    }
                    if is_bool(other) {
                        return other.clone();
                    }
                }
            }
        }
        _ => {}
    }
    pair(op, a, b)
}

/// 数として使う所では、数へ直すだけの計算を外せる。
fn strip_cast(expr: SExpr) -> SExpr {
    if let SExpr::Binary { op, a, b } = &expr {
        let neutral = match op {
            BinaryOp::Add | BinaryOp::Sub => num(b) == Some(0.0),
            BinaryOp::Mul | BinaryOp::Div => num(b) == Some(1.0),
            _ => false,
        };
        if neutral {
            return strip_cast((**a).clone());
        }
    }
    expr
}

fn simplify(expr: &mut SExpr, used: Use, exact: bool) {
    // 番号は切り捨てて使うので、わずかな丸めの違いでも隣を指しうる。
    let exact = exact || used == Use::Index;
    let taken = std::mem::replace(expr, SExpr::Num(0.0));
    let result = match taken {
        SExpr::Binary { op, mut a, mut b } => {
            let (inner, strict) = match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => (Use::Num, exact),
                BinaryOp::Mod => (Use::Num, true),
                BinaryOp::And | BinaryOp::Or => (Use::Bool, true),
                _ => (Use::Value, true),
            };
            simplify(&mut a, inner, strict);
            simplify(&mut b, inner, strict);
            rebuild(op, *a, *b, exact)
        }
        SExpr::Not(mut a) => {
            simplify(&mut a, Use::Bool, true);
            match *a {
                SExpr::Not(inner) if is_bool(&inner) => *inner,
                a => s_not(a),
            }
        }
        SExpr::Math { op, mut a } => {
            let strict = exact
                || matches!(
                    op,
                    MathOp::Floor | MathOp::Ceiling | MathOp::Round | MathOp::Tan
                );
            simplify(&mut a, Use::Num, strict);
            s_math(op, *a)
        }
        SExpr::Length(mut a) => {
            simplify(&mut a, Use::Value, true);
            s_length(*a)
        }
        SExpr::ListItem {
            id,
            name,
            mut index,
        } => {
            simplify(&mut index, Use::Index, true);
            SExpr::ListItem { id, name, index }
        }
        SExpr::ListContains { id, name, mut item } => {
            simplify(&mut item, Use::Value, true);
            SExpr::ListContains { id, name, item }
        }
        other => other,
    };
    *expr = match used {
        Use::Num => strip_cast(result),
        Use::Index => match strip_cast(result) {
            // リストの番号は Scratch が自分で切り捨てる。
            SExpr::Math {
                op: MathOp::Floor,
                a,
            } if a.is_numeric() => *a,
            other => other,
        },
        Use::Value | Use::Bool => result,
    };
}

// ---------- 文の整理 ----------

fn reads_any(expr: &SExpr, id: &str) -> bool {
    any_expr(expr, &mut |part| {
        matches!(part,
            SExpr::Var { id: read, .. }
            | SExpr::ListItem { id: read, .. }
            | SExpr::ListLen { id: read, .. }
            | SExpr::ListContains { id: read, .. } if read == id)
    })
}

/// 定数の条件、空の分岐、分岐どうしの共通部分を片づける。
fn tidy(stmts: &mut Vec<SStmt>) {
    let old = std::mem::take(stmts);
    for mut stmt in old {
        for (expr, used) in exprs_mut(&mut stmt) {
            simplify(expr, used, false);
        }
        for body in bodies_mut(&mut stmt) {
            tidy(body);
        }
        match stmt {
            SStmt::If {
                cond,
                mut then,
                mut els,
            } => {
                if let Some(value) = cond.const_val() {
                    stmts.extend(if value.to_bool() { then } else { els });
                    continue;
                }
                let mut head = 0;
                while head < then.len().min(els.len()) && then[head] == els[head] {
                    let moves_condition = match &then[head] {
                        SStmt::Call { .. } | SStmt::Stop => true,
                        SStmt::ResetTimer => any_expr(&cond, &mut |e| matches!(e, SExpr::Timer)),
                        other if !bodies(other).is_empty() => {
                            let mut written = HashSet::new();
                            let mut calls = false;
                            calls_in(std::slice::from_ref(other), &mut |_| calls = true);
                            if !calls {
                                writes_of(other, &[], &mut written);
                            }
                            calls || written.iter().any(|id| reads_any(&cond, id))
                        }
                        other => written_id(other).is_some_and(|id| reads_any(&cond, id)),
                    };
                    if moves_condition || contains_stop(&then[head..=head]) {
                        break;
                    }
                    head += 1;
                }
                stmts.extend(then.drain(..head));
                els.drain(..head);
                let mut tail = 0;
                while tail < then.len().min(els.len())
                    && then[then.len() - 1 - tail] == els[els.len() - 1 - tail]
                {
                    tail += 1;
                }
                let rest = then.split_off(then.len() - tail);
                els.truncate(els.len() - tail);
                if !then.is_empty() || !els.is_empty() {
                    push_if(stmts, cond, then, els);
                }
                stmts.extend(rest);
            }
            SStmt::Repeat { times, body } => {
                let count = times.const_val().map(|value| value.to_number().round());
                if body.is_empty() || count.is_some_and(|count| count <= 0.0) {
                    continue;
                }
                if count == Some(1.0) {
                    stmts.extend(body);
                } else {
                    stmts.push(SStmt::Repeat { times, body });
                }
            }
            SStmt::SetVar { id, name, value } => {
                if matches!(&value, SExpr::Var { id: source, .. } if *source == id) {
                    continue;
                }
                if matches!(stmts.last(), Some(SStmt::SetVar { id: last, .. }) if *last == id)
                    && !reads_any(&value, &id)
                {
                    stmts.pop();
                }
                stmts.push(SStmt::SetVar { id, name, value });
            }
            other => stmts.push(other),
        }
    }
}

/// 直前の `if` と条件が同じで、その中が条件を変えないなら1つにまとめる。
fn push_if(stmts: &mut Vec<SStmt>, cond: SExpr, then: Vec<SStmt>, els: Vec<SStmt>) {
    if let Some(SStmt::If {
        cond: last,
        then: last_then,
        els: last_els,
    }) = stmts.last_mut()
        && *last == cond
        && !any_expr(&cond, &mut |part| matches!(part, SExpr::Timer))
    {
        let mut calls = false;
        calls_in(last_then, &mut |_| calls = true);
        calls_in(last_els, &mut |_| calls = true);
        let mut written = HashSet::new();
        if !calls {
            for stmt in last_then.iter().chain(last_els.iter()) {
                writes_of(stmt, &[], &mut written);
            }
        }
        if !calls && !written.iter().any(|id| reads_any(&cond, id)) {
            last_then.extend(then);
            last_els.extend(els);
            return;
        }
    }
    stmts.push(SStmt::If { cond, then, els });
}

// ---------- 定数の受け渡し ----------

fn replace_vars(expr: &mut SExpr, values: &HashMap<String, SExpr>) {
    if let SExpr::Var { id, .. } = expr
        && let Some(value) = values.get(id)
    {
        *expr = value.clone();
        return;
    }
    for child in children_mut(expr) {
        replace_vars(child, values);
    }
}

/// 変数、引数、状態についてわかっていること。真偽値は、文字にすると数と違うので表に入れない。
#[derive(Clone, Debug, PartialEq)]
enum Fact {
    Is(ConstVal),
    /// 有限の数で、両端を含むこの範囲にある。
    Within(f64, f64),
}

/// ある所でわかっていることの表。`None` はまだ通っていない所。
type State = Option<HashMap<String, Fact>>;

impl Fact {
    fn known(value: ConstVal) -> Option<Self> {
        // NaN は自分自身とも等しくないので、同じ値かどうかを比べられない。
        (!matches!(value, ConstVal::Num(n) if n.is_nan())).then_some(Self::Is(value))
    }

    fn within(a: f64, b: f64) -> Option<Self> {
        let limit = |value: f64| value.clamp(f64::MIN, f64::MAX);
        (!a.is_nan() && !b.is_nan()).then(|| Self::Within(limit(a), limit(b)))
    }

    fn range(&self) -> Option<(f64, f64)> {
        match self {
            Self::Is(ConstVal::Num(value)) if value.is_finite() => Some((*value, *value)),
            Self::Is(ConstVal::Bool(value)) => Some((f64::from(*value), f64::from(*value))),
            Self::Is(_) => None,
            Self::Within(low, high) => Some((*low, *high)),
        }
    }
}

/// 引数は変数と同じ表に、重ならない名前で入れる。
fn arg_key(name: &str) -> String {
    format!("\u{2}{name}")
}

/// 2つの道の合流。`widen` では、広がった側の端をなくす。繰り返しで少しずつ広がり
/// 続けるのを防ぐ。
fn meet(into: &mut State, other: &State, widen: bool) -> bool {
    let Some(other) = other else {
        return false;
    };
    let Some(values) = into else {
        *into = Some(other.clone());
        return true;
    };
    let mut changed = false;
    values.retain(|id, value| {
        let Some(new) = other.get(id) else {
            changed = true;
            return false;
        };
        if new == value {
            return true;
        }
        let (Some((low, high)), Some((new_low, new_high))) = (value.range(), new.range()) else {
            changed = true;
            return false;
        };
        let joined = if widen {
            Fact::Within(
                if new_low < low { f64::MIN } else { low },
                if new_high > high { f64::MAX } else { high },
            )
        } else {
            Fact::Within(low.min(new_low), high.max(new_high))
        };
        if *value != joined {
            changed = true;
            *value = joined;
        }
        true
    });
    changed
}

/// 式の値についてわかること。数の計算があふれることは考えない。
fn fact_of(expr: &SExpr, values: &HashMap<String, Fact>) -> Option<Fact> {
    match expr {
        SExpr::Var { id, .. } => values.get(id).cloned(),
        SExpr::Arg { name } => values.get(&arg_key(name)).cloned(),
        SExpr::Timer | SExpr::ListLen { .. } => Fact::within(0.0, f64::MAX),
        SExpr::Not(a) => match fact_of(a, values)? {
            Fact::Is(value) => Some(Fact::Is(ConstVal::Bool(!value.to_bool()))),
            Fact::Within(..) => None,
        },
        SExpr::Binary { op, a, b } => {
            let (left, right) = (fact_of(a, values)?, fact_of(b, values)?);
            if let (Fact::Is(x), Fact::Is(y)) = (&left, &right) {
                return Fact::known(const_binary(*op, x, y));
            }
            let ((a0, a1), (b0, b1)) = (left.range()?, right.range()?);
            let sure = |value| Some(Fact::Is(ConstVal::Bool(value)));
            let corners = |f: fn(f64, f64) -> f64| {
                let all = [f(a0, b0), f(a0, b1), f(a1, b0), f(a1, b1)];
                Fact::within(
                    all.into_iter().fold(f64::INFINITY, f64::min),
                    all.into_iter().fold(f64::NEG_INFINITY, f64::max),
                )
            };
            match op {
                BinaryOp::Add => Fact::within(a0 + b0, a1 + b1),
                BinaryOp::Sub => Fact::within(a0 - b1, a1 - b0),
                BinaryOp::Mul if a == b => {
                    let near = if a0 <= 0.0 && a1 >= 0.0 {
                        0.0
                    } else {
                        a0.abs().min(a1.abs())
                    };
                    let far = a0.abs().max(a1.abs());
                    Fact::within(near * near, far * far)
                }
                BinaryOp::Mul => corners(|x, y| x * y),
                BinaryOp::Div if b0 > 0.0 || b1 < 0.0 => corners(|x, y| x / y),
                BinaryOp::Mod if b0 > 0.0 => Fact::within(0.0, b1),
                BinaryOp::Lt if a1 < b0 => sure(true),
                BinaryOp::Lt if a0 >= b1 => sure(false),
                BinaryOp::Gt if a0 > b1 => sure(true),
                BinaryOp::Gt if a1 <= b0 => sure(false),
                BinaryOp::Eq if a1 < b0 || b1 < a0 => sure(false),
                _ => None,
            }
        }
        SExpr::Math { op, a } => match fact_of(a, values)? {
            Fact::Is(value) => Fact::known(const_math(*op, &value)),
            Fact::Within(low, high) => match op {
                MathOp::Sin | MathOp::Cos => Fact::within(-1.0, 1.0),
                MathOp::Abs if low >= 0.0 => Fact::within(low, high),
                MathOp::Abs if high <= 0.0 => Fact::within(-high, -low),
                MathOp::Abs => Fact::within(0.0, high.max(-low)),
                MathOp::Floor => Fact::within(low.floor(), high.floor()),
                MathOp::Ceiling => Fact::within(low.ceil(), high.ceil()),
                MathOp::Round => Fact::within((low + 0.5).floor(), (high + 0.5).floor()),
                MathOp::Atan => Fact::within(-90.0, 90.0),
                // 指数の計算は、処理系によって最後の桁が違う。
                MathOp::Exp if high < 700.0 => Fact::within(0.0, high.exp() * 1.000001),
                MathOp::Sqrt if low >= 0.0 => Fact::within(low.sqrt(), high.sqrt()),
                _ => None,
            },
        },
        _ => Fact::known(expr.const_val()?),
    }
}

/// 条件が成り立つ側、成り立たない側で、比べた変数の範囲を狭める。
fn narrow(values: &mut HashMap<String, Fact>, cond: &SExpr, holds: bool) {
    match cond {
        SExpr::Not(a) => narrow(values, a, !holds),
        SExpr::Binary {
            op: op @ (BinaryOp::And | BinaryOp::Or),
            a,
            b,
        } if holds == (*op == BinaryOp::And) => {
            narrow(values, a, holds);
            narrow(values, b, holds);
        }
        SExpr::Binary {
            op: op @ (BinaryOp::Lt | BinaryOp::Gt),
            a,
            b,
        } => {
            let range = |expr| fact_of(expr, values).and_then(|fact| fact.range());
            let (Some(left), Some(right)) = (range(a), range(b)) else {
                return;
            };
            // `a < b` が偽なら b <= a。端を含む範囲なので、等しい場合も同じに扱える。
            let below = holds == (*op == BinaryOp::Lt);
            for (expr, (low, high), (other_low, other_high), below) in
                [(a, left, right, below), (b, right, left, !below)]
            {
                let key = match &**expr {
                    SExpr::Var { id, .. } => id.clone(),
                    SExpr::Arg { name } => arg_key(name),
                    _ => continue,
                };
                let (low, high) = if below {
                    (low, high.min(other_high))
                } else {
                    (low.max(other_low), high)
                };
                if low <= high && !matches!(values.get(&key), Some(Fact::Is(_))) {
                    values.insert(key, Fact::Within(low, high));
                }
            }
        }
        _ => {}
    }
}

/// わかっている値と、範囲から決まる比較を式へ入れる。
fn apply_facts(expr: &mut SExpr, values: &HashMap<String, Fact>) {
    for child in children_mut(expr) {
        apply_facts(child, values);
    }
    match expr {
        SExpr::Var { .. } | SExpr::Arg { .. } => {}
        // 数だとわかっている値を、数へ直す必要はない。
        SExpr::Binary {
            op: BinaryOp::Mul,
            a,
            b,
        } if num(b) == Some(1.0) && matches!(fact_of(a, values), Some(Fact::Within(..))) => {
            *expr = (**a).clone();
            return;
        }
        SExpr::Binary {
            op: BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Eq,
            ..
        } => {}
        _ => return,
    }
    match fact_of(expr, values) {
        Some(Fact::Is(ConstVal::Num(value))) => *expr = SExpr::Num(value),
        Some(Fact::Is(ConstVal::Text(value))) => *expr = SExpr::Text(value),
        Some(Fact::Is(ConstVal::Bool(value))) => *expr = SExpr::Bool(value),
        _ => {}
    }
}

/// 定数を、定義の呼び出しと繰り返しをまたいで追う。
struct Known<'a> {
    writes: &'a [HashSet<String>],
    params: &'a [Vec<String>],
    recursive: &'a [bool],
    /// 定義の始まりと終わりの状態。始まりは、すべての呼び出しの合流。
    entry: Vec<State>,
    exit: Vec<State>,
    stops: State,
}

impl Known<'_> {
    fn solve(&mut self, defs: &[DefInfo]) {
        loop {
            let before = (self.entry.clone(), self.exit.clone());
            for (i, def) in defs.iter().enumerate() {
                let mut state = self.entry[i].clone();
                if state.is_some() {
                    self.stops = None;
                    self.walk(&def.body, &mut state);
                    meet(&mut state, &self.stops, false);
                    if self.recursive[i] {
                        meet(&mut self.exit[i], &state, true);
                    } else {
                        self.exit[i] = state;
                    }
                }
            }
            if before.0 == self.entry && before.1 == self.exit {
                return;
            }
        }
    }

    fn walk(&mut self, stmts: &[SStmt], state: &mut State) {
        for stmt in stmts {
            self.step(stmt, state);
        }
    }

    fn step(&mut self, stmt: &SStmt, state: &mut State) {
        let Some(values) = state else {
            return;
        };
        match stmt {
            SStmt::SetVar { id, value, .. } => {
                match fact_of(value, values) {
                    None | Some(Fact::Is(ConstVal::Bool(_))) => values.remove(id),
                    Some(fact) => values.insert(id.clone(), fact),
                };
            }
            SStmt::If { cond, then, els } => {
                if let Some(Fact::Is(value)) = fact_of(cond, values) {
                    return self.walk(if value.to_bool() { then } else { els }, state);
                }
                let mut other = values.clone();
                narrow(values, cond, true);
                narrow(&mut other, cond, false);
                let mut other = Some(other);
                self.walk(then, state);
                self.walk(els, &mut other);
                meet(state, &other, false);
            }
            SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                self.enter_loop(body, state);
            }
            SStmt::Call { def, args } => {
                let params = &self.params[*def];
                let mut inside = values.clone();
                inside.retain(|id, _| !id.starts_with('\u{2}'));
                for (param, arg) in params.iter().zip(args) {
                    match fact_of(arg, values) {
                        None | Some(Fact::Is(ConstVal::Bool(_))) => {}
                        Some(fact) => {
                            inside.insert(arg_key(param), fact);
                        }
                    }
                }
                // 自分へ戻る呼び出しでは、範囲が少しずつ広がり続けることがある。
                meet(&mut self.entry[*def], &Some(inside), self.recursive[*def]);
                if let Some(exit) = &self.exit[*def] {
                    let writes = &self.writes[*def];
                    values.retain(|id, _| !writes.contains(id));
                    let written = exit.iter().filter(|(id, _)| writes.contains(*id));
                    values.extend(written.map(|(id, fact)| (id.clone(), fact.clone())));
                } else {
                    *state = None;
                }
            }
            SStmt::Stop => {
                meet(&mut self.stops, state, false);
                *state = None;
            }
            SStmt::ClearGfx => {
                for id in EFFECT_STATES {
                    values.insert(id.to_owned(), Fact::Is(ConstVal::Num(0.0)));
                }
            }
            SStmt::SetEffect { value, .. }
            | SStmt::PointDir { dir: value }
            | SStmt::SetSize { size: value }
            | SStmt::SwitchCostume { costume: value } => {
                let id = state_writes(stmt)[0];
                let fits = match stmt {
                    SStmt::SetSize { .. } => values.contains_key(COSTUME),
                    SStmt::SwitchCostume { .. } => is_size_costume(value),
                    _ => true,
                };
                match fact_of(value, values).filter(|_| fits) {
                    Some(fact @ Fact::Is(_)) => values.insert(id.to_owned(), fact),
                    _ => values.remove(id),
                };
            }
            _ => {}
        }
    }

    /// 繰り返しの本体に、何回目でも成り立つ状態で入る。
    fn enter_loop(&mut self, body: &[SStmt], state: &mut State) {
        loop {
            let mut end = state.clone();
            self.walk(body, &mut end);
            if !meet(state, &end, true) {
                return;
            }
        }
    }

    /// わかった値を式へ入れ、今と同じ状態にするだけの文を消す。
    fn rewrite(&mut self, stmts: &mut Vec<SStmt>, state: &mut State) {
        let old = std::mem::take(stmts);
        for mut stmt in old {
            if let SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } = &stmt {
                self.enter_loop(body, state);
            }
            let Some(values) = state else {
                // ここへは来ない。
                return;
            };
            for (expr, _) in exprs_mut(&mut stmt) {
                apply_facts(expr, values);
                simplify(expr, Use::Value, false);
            }
            let holds = |id: &str, value: &SExpr| match values.get(id) {
                Some(Fact::Is(old)) => value.const_val().as_ref() == Some(old),
                _ => false,
            };
            let same = match &stmt {
                SStmt::SetVar { id, value, .. } => holds(id, value),
                SStmt::SetEffect { value, .. }
                | SStmt::PointDir { dir: value }
                | SStmt::SetSize { size: value }
                | SStmt::SwitchCostume { costume: value } => {
                    let fits =
                        !matches!(stmt, SStmt::SetSize { .. }) || values.contains_key(COSTUME);
                    fits && holds(state_writes(&stmt)[0], value)
                }
                SStmt::ClearGfx => EFFECT_STATES.iter().all(|id| holds(id, &SExpr::Num(0.0))),
                _ => false,
            };
            if same {
                continue;
            }
            match &mut stmt {
                SStmt::If { cond, then, els } => {
                    if let Some(value) = cond.const_val() {
                        let (taken, skipped) = if value.to_bool() {
                            (then, els)
                        } else {
                            (els, then)
                        };
                        skipped.clear();
                        self.rewrite(taken, state);
                    } else {
                        let mut other = values.clone();
                        narrow(values, cond, true);
                        narrow(&mut other, cond, false);
                        let mut other = Some(other);
                        self.rewrite(then, state);
                        self.rewrite(els, &mut other);
                        meet(state, &other, false);
                    }
                }
                SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                    self.rewrite(body, &mut state.clone());
                }
                _ => self.step(&stmt, state),
            }
            stmts.push(stmt);
        }
    }
}

fn spread_constants(defs: &mut [DefInfo]) {
    let writes = def_writes(defs);
    let params: Vec<Vec<String>> = defs.iter().map(|def| def.direct_params.clone()).collect();
    let recursive = recursive_defs(defs);
    let mut known = Known {
        writes: &writes,
        params: &params,
        recursive: &recursive,
        entry: vec![None; defs.len()],
        exit: vec![None; defs.len()],
        stops: None,
    };
    // 旗を押すと、画像効果は必ず消える。変数は前の回の値が残っている。
    let zero = EFFECT_STATES.map(|id| (id.to_owned(), Fact::Is(ConstVal::Num(0.0))));
    known.entry[flag_index_of(defs)] = Some(HashMap::from(zero));
    known.solve(defs);
    for (i, def) in defs.iter_mut().enumerate() {
        let mut state = known.entry[i].clone();
        if state.is_some() {
            known.rewrite(&mut def.body, &mut state);
        }
    }
}

// ---------- 要らない代入 ----------

fn remove_stmts(stmts: &mut Vec<SStmt>, drop: &dyn Fn(&SStmt) -> bool) {
    stmts.retain(|stmt| !drop(stmt));
    for stmt in stmts {
        for body in bodies_mut(stmt) {
            remove_stmts(body, drop);
        }
    }
}

/// どこからも読まれない変数とリストへの書き込みを消す。自分の更新だけが読むものも含む。
fn drop_unread_writes(defs: &mut [DefInfo]) {
    fn collect(stmts: &[SStmt], out: &mut HashSet<String>) {
        for stmt in stmts {
            let own = written_id(stmt);
            for (expr, _) in exprs(stmt) {
                out.extend(reads_of(expr).into_iter().filter(|id| Some(id) != own));
            }
            for body in bodies(stmt) {
                collect(body, out);
            }
        }
    }
    loop {
        let mut read = HashSet::new();
        for def in defs.iter() {
            collect(&def.body, &mut read);
        }
        let before: usize = defs.iter().map(|def| blocks_of(&def.body)).sum();
        for def in defs.iter_mut() {
            remove_stmts(&mut def.body, &|stmt| {
                written_id(stmt).is_some_and(|id| !read.contains(id))
            });
        }
        if defs.iter().map(|def| blocks_of(&def.body)).sum::<usize>() == before {
            return;
        }
    }
}

/// 0 にしかしない効果の設定を消す。
fn drop_zero_effects(defs: &mut [DefInfo]) {
    let used = used_effects(defs, |value| num(value) != Some(0.0));
    for def in defs {
        remove_stmts(&mut def.body, &|stmt| {
            matches!(stmt, SStmt::SetEffect { .. }) && !used.contains(state_writes(stmt)[0])
        });
    }
}

fn used_effects(defs: &[DefInfo], counts: impl Fn(&SExpr) -> bool) -> HashSet<&'static str> {
    fn collect(stmts: &[SStmt], counts: &impl Fn(&SExpr) -> bool, out: &mut HashSet<&'static str>) {
        for stmt in stmts {
            if let SStmt::SetEffect { value, .. } = stmt
                && counts(value)
            {
                out.insert(state_writes(stmt)[0]);
            }
            for body in bodies(stmt) {
                collect(body, counts, out);
            }
        }
    }
    let mut out = HashSet::new();
    for def in defs {
        collect(&def.body, &counts, &mut out);
    }
    out
}

/// 読まれない引数と、どの呼び出しでもほかの引数と同じ引数をなくす。
fn drop_spare_params(defs: &mut [DefInfo]) {
    fn visit(stmts: &mut [SStmt], target: usize, f: &mut dyn FnMut(&mut Vec<SExpr>)) {
        for stmt in stmts {
            if let SStmt::Call { def, args } = stmt
                && *def == target
            {
                f(args);
            }
            for body in bodies_mut(stmt) {
                visit(body, target, f);
            }
        }
    }
    for target in 0..defs.len() {
        let mut k = defs[target].direct_params.len();
        while k > 0 {
            k -= 1;
            let mut twins = vec![true; k];
            for def in defs.iter_mut() {
                visit(&mut def.body, target, &mut |args| {
                    for (i, twin) in twins.iter_mut().enumerate() {
                        *twin &= args.get(i).is_some() && args.get(i) == args.get(k);
                    }
                });
            }
            let params = &defs[target].direct_params;
            let name = params[k].clone();
            if let Some(i) = twins.iter().position(|twin| *twin) {
                let twin = SExpr::Arg {
                    name: params[i].clone(),
                };
                replace_args(
                    &mut defs[target].body,
                    &HashMap::from([(name.clone(), twin)]),
                );
            }
            let mut read = false;
            each_expr(&defs[target].body, &mut |expr| {
                read |= matches!(expr, SExpr::Arg { name: arg } if *arg == name);
            });
            if read {
                continue;
            }
            defs[target].direct_params.remove(k);
            defs[target].arg_ids.remove(k);
            // 引数の数と proccode の %s の数がずれると、エディターでコードを表示できない。
            // proccode はどれも「名前 + " %s" の繰り返し」の形。
            let code = &mut defs[target].proccode;
            if let Some(rest) = code.strip_suffix(" %s") {
                *code = rest.to_owned();
            }
            for def in defs.iter_mut() {
                visit(&mut def.body, target, &mut |args| {
                    if k < args.len() {
                        args.remove(k);
                    }
                });
            }
        }
    }
}

/// 中身のなくなった定義を呼ぶ文を消す。
fn drop_empty_calls(defs: &mut [DefInfo]) {
    let empty: Vec<bool> = defs.iter().map(|def| def.body.is_empty()).collect();
    for def in defs {
        remove_stmts(
            &mut def.body,
            &|stmt| matches!(stmt, SStmt::Call { def, .. } if empty[*def]),
        );
    }
}

/// 定義をまたいだ、変数とスプライトの状態の受け渡し。
struct Flow {
    /// どこかで設定する効果。ほかはスタンプに関わらない。
    effects: HashSet<&'static str>,
    /// 自分で書く前に読む変数。
    exposed: Vec<HashSet<String>>,
    /// 呼ぶと必ず書き直す変数。
    sets: Vec<HashSet<String>>,
    /// 終わったあとで、書き直す前に読まれる変数。
    after: Vec<HashSet<String>>,
}

impl Flow {
    fn new(defs: &[DefInfo]) -> Self {
        let blank = vec![HashSet::new(); defs.len()];
        let mut flow = Self {
            effects: used_effects(defs, |_| true),
            exposed: blank.clone(),
            sets: blank.clone(),
            after: blank,
        };
        while flow.grow(|flow| {
            for (i, def) in defs.iter().enumerate() {
                // 途中で終わる定義は、書く前に終わるかもしれない。
                if !contains_stop(&def.body) {
                    flow.sets[i] = flow.always_sets(&def.body);
                }
            }
        }) {}
        while flow.grow(|flow| {
            for (i, def) in defs.iter().enumerate() {
                let mut live = HashSet::new();
                flow.before(&def.body, &mut live, &HashSet::new());
                flow.exposed[i] = live;
            }
        }) {}
        while flow.grow(|flow| {
            for (i, def) in defs.iter().enumerate() {
                // 旗をもう一度押すと、前の値が残ったまま先頭から始まる。
                let end = if def.proccode.is_empty() {
                    flow.exposed[i].clone()
                } else {
                    flow.after[i].clone()
                };
                flow.after[i].extend(end.iter().cloned());
                flow.note_calls(&def.body, &mut end.clone(), &end);
            }
        }) {}
        flow
    }

    fn grow(&mut self, step: impl FnOnce(&mut Self)) -> bool {
        let size = |flow: &Self| -> usize {
            [&flow.exposed, &flow.sets, &flow.after]
                .into_iter()
                .flatten()
                .map(HashSet::len)
                .sum()
        };
        let before = size(self);
        step(self);
        size(self) != before
    }

    fn always_sets(&self, stmts: &[SStmt]) -> HashSet<String> {
        let mut out = HashSet::new();
        for stmt in stmts {
            match stmt {
                SStmt::SetVar { id, .. } => {
                    out.insert(id.clone());
                }
                SStmt::If { then, els, .. } => {
                    let other = self.always_sets(els);
                    out.extend(self.always_sets(then).intersection(&other).cloned());
                }
                SStmt::Call { def, .. } => out.extend(self.sets[*def].iter().cloned()),
                _ => out.extend(Self::surely_writes(stmt).iter().map(|id| (*id).to_owned())),
            }
        }
        out
    }

    /// 必ず書き換える状態。絵の切り替えは、名前がなければ何も起きない。
    fn surely_writes(stmt: &SStmt) -> &'static [&'static str] {
        match stmt {
            SStmt::SwitchCostume { costume } if !is_size_costume(costume) => &[],
            _ => state_writes(stmt),
        }
    }

    /// `live` を、文の前で生きている変数に変える。`end` は定義の終わりで生きている変数。
    fn before_one(&self, stmt: &SStmt, live: &mut HashSet<String>, end: &HashSet<String>) {
        match stmt {
            SStmt::If { then, els, .. } => {
                let mut other = live.clone();
                self.before(then, live, end);
                self.before(els, &mut other, end);
                live.extend(other);
            }
            SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                *live = self.around_loop(stmt, body, live, end);
            }
            SStmt::SetVar { id, .. } => {
                live.remove(id);
            }
            SStmt::Call { def, .. } => {
                live.retain(|id| !self.sets[*def].contains(id));
                live.extend(self.exposed[*def].iter().cloned());
            }
            SStmt::Stop => *live = end.clone(),
            _ => {
                for id in Self::surely_writes(stmt) {
                    live.remove(*id);
                }
            }
        }
        live.extend(state_reads(stmt).iter().map(|id| (*id).to_owned()));
        if matches!(stmt, SStmt::Stamp) {
            live.extend(self.effects.iter().map(|id| (*id).to_owned()));
        }
        for (expr, _) in exprs(stmt) {
            live.extend(reads_of(expr));
        }
    }

    fn before(&self, stmts: &[SStmt], live: &mut HashSet<String>, end: &HashSet<String>) {
        for stmt in stmts.iter().rev() {
            self.before_one(stmt, live, end);
        }
    }

    /// 繰り返しの本体の終わりで生きている変数。次の回が読むものも入る。
    fn around_loop(
        &self,
        stmt: &SStmt,
        body: &[SStmt],
        live: &HashSet<String>,
        end: &HashSet<String>,
    ) -> HashSet<String> {
        let mut around = live.clone();
        for (expr, _) in exprs(stmt) {
            around.extend(reads_of(expr));
        }
        let mut entry = around.clone();
        self.before(body, &mut entry, end);
        around.extend(entry);
        around
    }

    /// 呼び出しのあとで生きている変数を、呼ばれる側に伝える。
    fn note_calls(&mut self, stmts: &[SStmt], live: &mut HashSet<String>, end: &HashSet<String>) {
        for stmt in stmts.iter().rev() {
            match stmt {
                SStmt::Call { def, .. } => self.after[*def].extend(live.iter().cloned()),
                SStmt::If { then, els, .. } => {
                    self.note_calls(then, &mut live.clone(), end);
                    self.note_calls(els, &mut live.clone(), end);
                }
                SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                    let mut around = self.around_loop(stmt, body, live, end);
                    self.note_calls(body, &mut around, end);
                }
                _ => {}
            }
            self.before_one(stmt, live, end);
        }
    }
}

/// 次に読む前に書き直される代入を消す。`live` は並びのあとで読まれる変数。
fn drop_dead_stores(
    stmts: &mut Vec<SStmt>,
    live: &mut HashSet<String>,
    end: &HashSet<String>,
    flow: &Flow,
) {
    let mut kept = Vec::with_capacity(stmts.len());
    for mut stmt in std::mem::take(stmts).into_iter().rev() {
        let states = state_writes(&stmt);
        if !states.is_empty() && !states.iter().any(|id| live.contains(*id)) {
            continue;
        }
        match &mut stmt {
            SStmt::SetVar { id, .. } if !live.contains(id) => continue,
            SStmt::If { then, els, .. } => {
                drop_dead_stores(then, &mut live.clone(), end, flow);
                drop_dead_stores(els, &mut live.clone(), end, flow);
            }
            SStmt::Repeat { .. } | SStmt::RepeatUntil { .. } => {
                let around = flow.around_loop(&stmt, bodies(&stmt)[0], live, end);
                for body in bodies_mut(&mut stmt) {
                    drop_dead_stores(body, &mut around.clone(), end, flow);
                }
            }
            _ => {}
        }
        flow.before_one(&stmt, live, end);
        kept.push(stmt);
    }
    kept.reverse();
    *stmts = kept;
}

struct Trace<'a> {
    id: &'a str,
    inputs: HashSet<String>,
    defs: &'a [HashSet<String>],
    flow: &'a Flow,
    /// 定義の終わりで、この変数がまだ読まれる。
    ends_with_it: bool,
    /// 式の元になる変数が書き換わった。
    killed: bool,
    reads_timer: bool,
    reads: usize,
    loop_reads: bool,
    failed: bool,
}

impl Trace<'_> {
    fn count(&mut self, stmt: &SStmt, in_loop: bool) {
        for (expr, _) in exprs(stmt) {
            let mut found = 0;
            any_expr(expr, &mut |part| {
                found += usize::from(matches!(part, SExpr::Var { id, .. } if id == self.id));
                false
            });
            if found > 0 {
                self.reads += found;
                self.loop_reads |= in_loop;
                self.failed |= self.killed;
            }
        }
    }

    fn walk(&mut self, stmts: &[SStmt], in_loop: bool) {
        for stmt in stmts {
            let loops = matches!(stmt, SStmt::Repeat { .. } | SStmt::RepeatUntil { .. });
            if loops {
                let mut written = HashSet::new();
                writes_of(stmt, self.defs, &mut written);
                // 旗の繰り返しは1回ごとに次の処理へ移り、時刻が進む。
                self.killed |= self.reads_timer || !written.is_disjoint(&self.inputs);
            }
            self.count(stmt, in_loop || matches!(stmt, SStmt::RepeatUntil { .. }));
            match stmt {
                SStmt::If { then, els, .. } => {
                    let before = self.killed;
                    self.walk(then, in_loop);
                    let after = std::mem::replace(&mut self.killed, before);
                    self.walk(els, in_loop);
                    self.killed |= after;
                }
                SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                    self.walk(body, true);
                }
                _ => {}
            }
            if let Some(id) = written_id(stmt) {
                self.failed |= id == self.id;
                self.killed |= self.inputs.contains(id);
            }
            if let SStmt::Call { def, .. } = stmt {
                self.failed |=
                    self.defs[*def].contains(self.id) || self.flow.exposed[*def].contains(self.id);
                self.killed |= !self.defs[*def].is_disjoint(&self.inputs);
            }
            self.failed |= self.ends_with_it && matches!(stmt, SStmt::Stop);
            self.killed |= matches!(stmt, SStmt::ResetTimer);
        }
    }
}

fn replace_in_stmts(stmts: &mut [SStmt], values: &HashMap<String, SExpr>) {
    for stmt in stmts {
        for (expr, _) in exprs_mut(stmt) {
            replace_vars(expr, values);
        }
        for body in bodies_mut(stmt) {
            replace_in_stmts(body, values);
        }
    }
}

/// 1度しか読まない一時変数は、読む所へ式を直接入れる。`live` は並びのあとで読む変数。
fn forward_once(
    stmts: &mut Vec<SStmt>,
    live: &HashSet<String>,
    end_live: &HashSet<String>,
    flow: &Flow,
    defs: &[HashSet<String>],
) {
    let mut i = 0;
    while i < stmts.len() {
        let mut after = live.clone();
        let nested = !bodies(&stmts[i]).is_empty();
        if nested {
            flow.before(&stmts[i + 1..], &mut after, end_live);
            if matches!(stmts[i], SStmt::Repeat { .. } | SStmt::RepeatUntil { .. }) {
                after = flow.around_loop(&stmts[i], bodies(&stmts[i])[0], &after, end_live);
            }
            for body in bodies_mut(&mut stmts[i]) {
                forward_once(body, &after, end_live, flow, defs);
            }
            i += 1;
            continue;
        }
        let SStmt::SetVar { id, value, .. } = &stmts[i] else {
            i += 1;
            continue;
        };
        if reads_any(value, id) {
            i += 1;
            continue;
        }
        let cost = sexpr_block_count(value);
        // 次に同じ変数へ代入する文まで。その文の式はまだ前の値を読む。
        let end = stmts[i + 1..]
            .iter()
            .position(|stmt| matches!(stmt, SStmt::SetVar { id: next, .. } if next == id))
            .map(|offset| i + 1 + offset);
        if end.is_none() && live.contains(id) {
            i += 1;
            continue;
        }
        let mut trace = Trace {
            id,
            inputs: reads_of(value),
            defs,
            flow,
            ends_with_it: end_live.contains(id),
            killed: false,
            reads: 0,
            reads_timer: any_expr(value, &mut |part| matches!(part, SExpr::Timer)),
            loop_reads: false,
            failed: false,
        };
        trace.walk(&stmts[i + 1..end.unwrap_or(stmts.len())], false);
        if let Some(end) = end {
            trace.count(&stmts[end], false);
        }
        let worth = cost == 0 || (trace.reads == 1 && !trace.loop_reads);
        if trace.failed || !worth {
            i += 1;
            continue;
        }
        let values = HashMap::from([(id.clone(), value.clone())]);
        let last = end.map_or(stmts.len(), |end| end + 1);
        replace_in_stmts(&mut stmts[i + 1..last], &values);
        stmts.remove(i);
    }
}

// ---------- 定義の展開 ----------

fn replace_args(stmts: &mut [SStmt], values: &HashMap<String, SExpr>) {
    fn in_expr(expr: &mut SExpr, values: &HashMap<String, SExpr>) {
        if let SExpr::Arg { name } = expr
            && let Some(value) = values.get(name)
        {
            *expr = value.clone();
            return;
        }
        for child in children_mut(expr) {
            in_expr(child, values);
        }
    }
    for stmt in stmts {
        for (expr, _) in exprs_mut(stmt) {
            in_expr(expr, values);
        }
        for body in bodies_mut(stmt) {
            replace_args(body, values);
        }
    }
}

/// 1か所からしか呼ばない定義を、呼ぶ所へ展開する。どこからも呼ばない定義は消す。
fn inline_single_calls(defs: &mut Vec<DefInfo>, names: &mut Names<'_>) {
    let flag = flag_index_of(defs);
    let recursive = recursive_defs(defs);
    loop {
        let mut counts = vec![0usize; defs.len()];
        for def in defs.iter() {
            calls_in(&def.body, &mut |callee| counts[callee] += 1);
        }
        // 画面を更新しない設定は定義ごとに決まる。旗の本体へ展開すると繰り返しのたびに
        // 画面が更新されるので、繰り返しのない定義だけにする。
        let mut from_flag = HashSet::new();
        calls_in(&defs[flag].body, &mut |callee| {
            from_flag.insert(callee);
        });
        let single = |i: &usize| {
            *i != flag
                && counts[*i] == 1
                && !recursive[*i]
                && !contains_stop(&defs[*i].body)
                && !(from_flag.contains(i) && contains_loop(&defs[*i].body))
        };
        // 旗から呼ぶ定義は、繰り返しのある定義を取り込めるよう、あとに回す。
        let Some(target) = (0..defs.len())
            .filter(single)
            .min_by_key(|i| from_flag.contains(i))
        else {
            break;
        };
        let callee = DefInfo {
            body: std::mem::take(&mut defs[target].body),
            ..defs[target].clone()
        };
        for def in defs.iter_mut() {
            if inline_into(&mut def.body, target, &callee, names) {
                break;
            }
        }
    }
    remove_unused_defs(defs);
}

fn inline_into(
    stmts: &mut Vec<SStmt>,
    target: usize,
    callee: &DefInfo,
    names: &mut Names<'_>,
) -> bool {
    for i in 0..stmts.len() {
        if let SStmt::Call { def, args } = &stmts[i]
            && *def == target
        {
            let args = args.clone();
            let mut body = Vec::new();
            let mut values = HashMap::new();
            for (k, param) in callee.direct_params.iter().enumerate() {
                let value = args
                    .get(k)
                    .cloned()
                    .unwrap_or_else(|| SExpr::Text(String::new()));
                let place = names.scalar(value.is_numeric());
                let SExpr::Var { id, name, .. } = &place else {
                    unreachable!("一時変数です");
                };
                body.push(SStmt::SetVar {
                    id: id.clone(),
                    name: name.clone(),
                    value,
                });
                values.insert(param.clone(), place);
            }
            let start = body.len();
            body.extend(callee.body.iter().cloned());
            replace_args(&mut body[start..], &values);
            stmts.splice(i..=i, body);
            return true;
        }
        for body in bodies_mut(&mut stmts[i]) {
            if inline_into(body, target, callee, names) {
                return true;
            }
        }
    }
    false
}

fn renumber(stmts: &mut [SStmt], index: &[usize]) {
    for stmt in stmts {
        if let SStmt::Call { def, .. } = stmt {
            *def = index[*def];
        }
        for body in bodies_mut(stmt) {
            renumber(body, index);
        }
    }
}

fn remove_unused_defs(defs: &mut Vec<DefInfo>) {
    let flag = flag_index_of(defs);
    let mut used = vec![false; defs.len()];
    let mut stack = vec![flag];
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut used[i], true) {
            continue;
        }
        calls_in(&defs[i].body, &mut |callee| stack.push(callee));
    }
    let mut index = vec![usize::MAX; defs.len()];
    let mut next = 0;
    for (i, used) in used.iter().enumerate() {
        if *used {
            index[i] = next;
            next += 1;
        }
    }
    let mut keep = used.iter();
    defs.retain(|_| *keep.next().expect("同じ数"));
    for def in defs {
        renumber(&mut def.body, &index);
    }
}

// ---------- 同じ式の使い回し ----------

/// 式の出てきた所。続けて使える範囲ごとに数える。
struct Run {
    expr: SExpr,
    reads: HashSet<String>,
    first: usize,
    count: usize,
}

fn gather(expr: &SExpr, used: Use, at: usize, runs: &mut BTreeMap<u64, Vec<Run>>) {
    let cost = sexpr_block_count(expr);
    if cost == 0 {
        return;
    }
    if used != Use::Bool
        && !is_bool(expr)
        && !any_expr(expr, &mut |part| matches!(part, SExpr::Timer))
    {
        let mut hasher = DefaultHasher::new();
        hash_expr(expr, &mut hasher);
        let found = runs.entry(hasher.finish()).or_default();
        match found.last_mut() {
            Some(run) if run.expr == *expr => run.count += 1,
            _ => found.push(Run {
                expr: expr.clone(),
                reads: reads_of(expr),
                first: at,
                count: 1,
            }),
        }
    }
    let inner = match expr {
        SExpr::Binary {
            op: BinaryOp::And | BinaryOp::Or,
            ..
        }
        | SExpr::Not(_) => Use::Bool,
        _ => Use::Value,
    };
    for child in children(expr) {
        gather(child, inner, at, runs);
    }
}

fn gather_stmt(stmt: &SStmt, at: usize, runs: &mut BTreeMap<u64, Vec<Run>>) {
    for (expr, used) in exprs(stmt) {
        gather(expr, used, at, runs);
    }
    for body in bodies(stmt) {
        for stmt in body {
            gather_stmt(stmt, at, runs);
        }
    }
}

/// 続けて使えなくなった式を閉じる。`count` は残し、次からは別の範囲として数える。
fn close_runs(
    written: &HashSet<String>,
    runs: &mut BTreeMap<u64, Vec<Run>>,
    best: &mut Option<(usize, usize, usize, SExpr)>,
    end: usize,
) {
    for found in runs.values_mut() {
        found.retain(|run| {
            if run.reads.is_disjoint(written) {
                return true;
            }
            offer(run, best, end);
            false
        });
    }
}

fn offer(run: &Run, best: &mut Option<(usize, usize, usize, SExpr)>, end: usize) {
    let cost = sexpr_block_count(&run.expr);
    let saved = ((run.count - 1) * cost).saturating_sub(1);
    if saved > 0 && best.as_ref().is_none_or(|(old, ..)| saved > *old) {
        *best = Some((saved, run.first, end, run.expr.clone()));
    }
}

fn replace_expr(expr: &mut SExpr, from: &SExpr, to: &SExpr) {
    if expr == from {
        *expr = to.clone();
        return;
    }
    for child in children_mut(expr) {
        replace_expr(child, from, to);
    }
}

fn replace_expr_in(stmts: &mut [SStmt], from: &SExpr, to: &SExpr) {
    for stmt in stmts {
        for (expr, _) in exprs_mut(stmt) {
            replace_expr(expr, from, to);
        }
        for body in bodies_mut(stmt) {
            replace_expr_in(body, from, to);
        }
    }
}

fn share_in_list(stmts: &mut Vec<SStmt>, defs: &[HashSet<String>], names: &mut Names<'_>) {
    for stmt in stmts.iter_mut() {
        for body in bodies_mut(stmt) {
            share_in_list(body, defs, names);
        }
    }
    for _ in 0..200 {
        // 書き出しのたびに同じ結果になるよう、並びの決まった表を使う。
        let mut runs: BTreeMap<u64, Vec<Run>> = BTreeMap::new();
        let mut best = None;
        for (i, stmt) in stmts.iter().enumerate() {
            let mut written = HashSet::new();
            writes_of(stmt, defs, &mut written);
            if bodies(stmt).is_empty() {
                // 文の式は、その文が書き換える前の値を読む。
                gather_stmt(stmt, i, &mut runs);
                close_runs(&written, &mut runs, &mut best, i + 1);
            } else {
                // 中で元の変数が変わる文には、またがって使い回さない。
                close_runs(&written, &mut runs, &mut best, i);
                let mut inner: BTreeMap<u64, Vec<Run>> = BTreeMap::new();
                gather_stmt(stmt, i, &mut inner);
                for (hash, found) in inner {
                    for run in found {
                        if !run.reads.is_disjoint(&written) {
                            continue;
                        }
                        let open = runs.entry(hash).or_default();
                        match open.iter_mut().find(|old| old.expr == run.expr) {
                            Some(old) => old.count += run.count,
                            None => open.push(run),
                        }
                    }
                }
            }
        }
        for run in runs.values().flatten() {
            offer(run, &mut best, stmts.len());
        }
        let Some((_, first, end, expr)) = best else {
            return;
        };
        let place = names.scalar(expr.is_numeric());
        replace_expr_in(&mut stmts[first..end], &expr, &place);
        let SExpr::Var { id, name, .. } = place else {
            return;
        };
        stmts.insert(
            first,
            SStmt::SetVar {
                id,
                name,
                value: expr,
            },
        );
    }
}

fn share_expressions(defs: &mut [DefInfo], names: &mut Names<'_>) {
    let writes = def_writes(defs);
    let recursive = recursive_defs(defs);
    for (def, recursive) in defs.iter_mut().zip(recursive) {
        // 自分へ戻る呼び出しは、変数へ置いた値を上書きする。
        if !recursive {
            share_in_list(&mut def.body, &writes, names);
        }
    }
}

// ---------- 仕上げ ----------

/// 自分へ戻ってくる呼び出しがある定義。
fn recursive_defs(defs: &[DefInfo]) -> Vec<bool> {
    (0..defs.len())
        .map(|start| {
            let mut seen = vec![false; defs.len()];
            let mut stack = Vec::new();
            calls_in(&defs[start].body, &mut |callee| stack.push(callee));
            while let Some(i) = stack.pop() {
                if i == start {
                    return true;
                }
                if !std::mem::replace(&mut seen[i], true) {
                    calls_in(&defs[i].body, &mut |callee| stack.push(callee));
                }
            }
            false
        })
        .collect()
}

/// 引数は読むたびに1ブロック要る。何度も読むなら、先に変数へ写す。
fn localize_args(defs: &mut [DefInfo], names: &mut Names<'_>) {
    let recursive = recursive_defs(defs);
    for (def, recursive) in defs.iter_mut().zip(recursive) {
        if recursive {
            continue;
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        each_expr(&def.body, &mut |expr| {
            if let SExpr::Arg { name } = expr {
                *counts.entry(name.clone()).or_default() += 1;
            }
        });
        for param in &def.direct_params {
            if counts.get(param).copied().unwrap_or(0) < 3 {
                continue;
            }
            let place = names.scalar(false);
            let values = HashMap::from([(param.clone(), place.clone())]);
            replace_args(&mut def.body, &values);
            let SExpr::Var { id, name, .. } = place else {
                continue;
            };
            def.body.insert(
                0,
                SStmt::SetVar {
                    id,
                    name,
                    value: SExpr::Arg {
                        name: param.clone(),
                    },
                },
            );
        }
    }
}

/// 使う効果を全部 0 に戻す並びは、「画像効果をなくす」1つで足りる。
fn merge_effect_resets(defs: &mut [DefInfo]) {
    fn collect(stmts: &[SStmt], out: &mut HashSet<&'static str>) {
        for stmt in stmts {
            if let SStmt::SetEffect { effect, .. } = stmt {
                out.insert(effect);
            }
            for body in bodies(stmt) {
                collect(body, out);
            }
        }
    }
    let mut used = HashSet::new();
    for def in defs.iter() {
        collect(&def.body, &mut used);
    }
    fn merge(stmts: &mut Vec<SStmt>, used: &HashSet<&'static str>) {
        let mut i = 0;
        while i < stmts.len() {
            for body in bodies_mut(&mut stmts[i]) {
                merge(body, used);
            }
            let mut end = i;
            let mut reset = HashSet::new();
            while let Some(SStmt::SetEffect { effect, value }) = stmts.get(end)
                && num(value) == Some(0.0)
            {
                reset.insert(*effect);
                end += 1;
            }
            if end - i >= 2 && used.is_subset(&reset) {
                stmts.splice(i..end, [SStmt::ClearGfx]);
            }
            i += 1;
        }
    }
    for def in defs.iter_mut() {
        merge(&mut def.body, &used);
    }
}

/// 使わなくなった変数とリストを、書き出す一覧から外す。
fn drop_unused_variables(defs: &[DefInfo], flag: &[SStmt], names: &mut Names<'_>) {
    fn collect(stmts: &[SStmt], out: &mut HashSet<String>) {
        for stmt in stmts {
            out.extend(written_id(stmt).cloned());
            for (expr, _) in exprs(stmt) {
                out.extend(reads_of(expr));
            }
            for body in bodies(stmt) {
                collect(body, out);
            }
        }
    }
    let mut used = HashSet::new();
    collect(flag, &mut used);
    for def in defs {
        collect(&def.body, &mut used);
    }
    names.scalars.retain(|(id, _)| used.contains(id));
    names.lists.retain(|(id, _)| used.contains(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(id: &str) -> SExpr {
        SExpr::var(id, id, true)
    }

    fn set(id: &str, value: SExpr) -> SStmt {
        SStmt::SetVar {
            id: id.to_owned(),
            name: id.to_owned(),
            value,
        }
    }

    fn def(name: &str, params: &[&str], body: Vec<SStmt>) -> DefInfo {
        DefInfo {
            proccode: name.to_owned(),
            direct_params: params.iter().map(|name| (*name).to_owned()).collect(),
            arg_ids: params.iter().map(|name| format!("{name}_id")).collect(),
            warp: true,
            body,
        }
    }

    fn run(mut defs: Vec<DefInfo>) -> Vec<DefInfo> {
        let mut flag: Vec<SStmt> = (0..defs.len())
            .filter(|&i| i == 0 || defs[i].proccode == "frame")
            .map(|def| SStmt::Call {
                def,
                args: Vec::new(),
            })
            .collect();
        let mut serial = 0;
        let mut next_id = || {
            serial += 1;
            format!("n{serial}")
        };
        let mut scalars = Vec::new();
        let mut lists = Vec::new();
        let mut names = Names {
            next_id: &mut next_id,
            scalars: &mut scalars,
            lists: &mut lists,
        };
        minimize(&mut defs, &mut flag, &mut names);
        // 1か所からしか呼ばず、繰り返しのない定義は、旗の本体に入る。
        defs.insert(0, def("flag", &[], flag));
        defs
    }

    #[test]
    fn clamp_is_not_moved_past_its_updates() {
        let body = vec![
            set("t", pair(BinaryOp::Div, SExpr::Timer, SExpr::Num(2.0))),
            SStmt::If {
                cond: pair(BinaryOp::Gt, var("t"), SExpr::Num(1.0)),
                then: vec![set("t", SExpr::Num(1.0))],
                els: Vec::new(),
            },
            SStmt::SetSize { size: var("t") },
            SStmt::Stamp,
        ];
        let defs = run(vec![def("frame", &[], body.clone())]);
        assert_eq!(defs[0].body, body);
    }

    #[test]
    fn single_use_temp_is_inlined_only_while_inputs_hold() {
        let moved = vec![
            set("a", pair(BinaryOp::Add, var("x"), SExpr::Num(1.0))),
            set("x", SExpr::Timer),
            SStmt::SetSize { size: var("a") },
            SStmt::SetEffect {
                effect: "GHOST",
                value: var("x"),
            },
            SStmt::Stamp,
        ];
        let defs = run(vec![def("frame", &[], moved.clone())]);
        assert_eq!(defs[0].body, moved);
        let still = vec![
            set("a", pair(BinaryOp::Add, var("x"), SExpr::Num(1.0))),
            SStmt::SetSize { size: var("a") },
            set("x", SExpr::Timer),
            SStmt::SetEffect {
                effect: "GHOST",
                value: var("x"),
            },
            SStmt::Stamp,
        ];
        let defs = run(vec![def("frame", &[], still)]);
        assert_eq!(defs[0].body.len(), 4);
    }

    #[test]
    fn values_carried_between_calls_are_kept() {
        let body = vec![
            SStmt::SetSize { size: var("n") },
            set("n", pair(BinaryOp::Add, var("n"), SExpr::Num(1.0))),
            SStmt::Stamp,
        ];
        let defs = run(vec![def("frame", &[], body.clone())]);
        assert_eq!(defs[0].body, body);
    }

    #[test]
    fn init_constants_reach_frame_but_not_earlier_reads() {
        let init = def(
            "init",
            &[],
            vec![
                set("y", var("b")),
                set("a", SExpr::Num(3.0)),
                set("b", SExpr::Num(4.0)),
            ],
        );
        let frame = def(
            "frame",
            &[],
            vec![
                SStmt::Goto {
                    x: var("a"),
                    y: pair(BinaryOp::Add, var("b"), var("y")),
                },
                SStmt::Stamp,
            ],
        );
        let defs = run(vec![init, frame]);
        // y は旗を押し直す前の b を読むので、b への代入と y は残る。
        let [
            SStmt::SetVar { value, .. },
            SStmt::SetVar { .. },
            SStmt::Goto { x, y },
            SStmt::Stamp,
        ] = &defs[0].body[..]
        else {
            panic!("{:?}", defs[0].body);
        };
        assert_eq!(*value, var("b"));
        assert_eq!(*x, SExpr::Num(3.0));
        assert!(reads_any(y, "y") && !reads_any(y, "b"));
    }

    #[test]
    fn similar_sequences_become_one_definition() {
        let part = |x: f64, name: &str| {
            vec![
                SStmt::Goto {
                    x: pair(BinaryOp::Mul, var("z"), SExpr::Num(x)),
                    y: pair(BinaryOp::Mul, var("w"), SExpr::Num(x)),
                },
                SStmt::SetSize {
                    size: pair(BinaryOp::Add, var("z"), var("w")),
                },
                SStmt::SwitchCostume {
                    costume: SExpr::Text(name.to_owned()),
                },
                SStmt::Stamp,
            ]
        };
        let body: Vec<SStmt> = [(2.0, "a"), (3.0, "b"), (4.0, "c"), (5.0, "d")]
            .into_iter()
            .flat_map(|(x, name)| part(x, name))
            .collect();
        let before = blocks_of(&body);
        let defs = run(vec![def("frame", &[], body)]);
        assert_eq!(defs.len(), 2);
        assert!(total(&defs) < before);
        let SStmt::Call { args, .. } = &defs[0].body[1] else {
            panic!("呼び出しになりません");
        };
        assert!(args.contains(&SExpr::Num(3.0)) && args.contains(&SExpr::Text("b".to_owned())));
    }

    #[test]
    fn number_costumes_stay_numbers() {
        let part = |costume: f64| {
            vec![
                SStmt::SetSize {
                    size: pair(BinaryOp::Add, var("z"), var("w")),
                },
                SStmt::Goto {
                    x: pair(BinaryOp::Add, var("z"), var("w")),
                    y: pair(BinaryOp::Mul, var("z"), var("w")),
                },
                SStmt::SwitchCostume {
                    costume: SExpr::Num(costume),
                },
                SStmt::Stamp,
            ]
        };
        let body = (1..6).flat_map(|n| part(f64::from(n))).collect();
        let defs = run(vec![def("frame", &[], body)]);
        let mut numbers = 0;
        for def in &defs {
            for stmt in &def.body {
                numbers += usize::from(matches!(
                    stmt,
                    SStmt::SwitchCostume {
                        costume: SExpr::Num(_)
                    }
                ));
            }
        }
        assert_eq!(numbers, 5);
    }

    #[test]
    fn repeated_expression_is_computed_once() {
        let sum = pair(
            BinaryOp::Mul,
            pair(BinaryOp::Add, var("z"), var("w")),
            var("z"),
        );
        let body = vec![
            SStmt::SetSize { size: sum.clone() },
            SStmt::PointDir { dir: sum.clone() },
            SStmt::SetEffect {
                effect: "GHOST",
                value: sum,
            },
            SStmt::Stamp,
        ];
        let defs = run(vec![def("frame", &[], body)]);
        assert_eq!(blocks_of(&defs[0].body), 7);
    }

    #[test]
    fn rounding_is_kept_under_comparisons() {
        let mut expr = pair(
            BinaryOp::Lt,
            pair(
                BinaryOp::Add,
                pair(BinaryOp::Add, var("x"), SExpr::Num(0.1)),
                SExpr::Num(0.2),
            ),
            SExpr::Num(1.0),
        );
        let before = expr.clone();
        simplify(&mut expr, Use::Bool, false);
        assert_eq!(expr, before);
    }

    #[test]
    fn only_state_changes_that_reach_a_stamp_remain() {
        let body = vec![
            SStmt::ClearGfx,
            SStmt::PointDir {
                dir: SExpr::Num(90.0),
            },
            SStmt::SetEffect {
                effect: "GHOST",
                value: var("g"),
            },
            SStmt::Stamp,
            SStmt::SetEffect {
                effect: "GHOST",
                value: SExpr::Num(50.0),
            },
            SStmt::PointDir {
                dir: SExpr::Num(90.0),
            },
            SStmt::Stamp,
            SStmt::ClearGfx,
        ];
        let defs = run(vec![def("frame", &[], body.clone())]);
        let expected: Vec<SStmt> = [1, 2, 3, 4, 6].map(|i| body[i].clone()).into();
        assert_eq!(defs[0].body, expected);
    }

    #[test]
    fn costume_state_is_kept_for_size_and_position_limits() {
        let switch = |name: &str| SStmt::SwitchCostume {
            costume: SExpr::Text(name.to_owned()),
        };
        let body = vec![
            switch("size//0"),
            SStmt::SetSize {
                size: SExpr::Num(f64::INFINITY),
            },
            SStmt::Goto {
                x: var("x"),
                y: SExpr::Num(0.0),
            },
            switch("size//1"),
            SStmt::SetSize {
                size: SExpr::Num(50.0),
            },
            switch("picture"),
            SStmt::Stamp,
        ];
        let defs = run(vec![def("frame", &[], body.clone())]);
        assert_eq!(defs[0].body, body);
    }

    #[test]
    fn ranges_decide_conditions_only_for_numbers() {
        let draw = |ghost: SExpr| {
            vec![
                set("g", ghost),
                SStmt::If {
                    cond: pair(BinaryOp::Lt, var("g"), SExpr::Num(100.0)),
                    then: vec![
                        SStmt::SetEffect {
                            effect: "GHOST",
                            value: var("g"),
                        },
                        SStmt::Stamp,
                    ],
                    els: Vec::new(),
                },
            ]
        };
        let modulo = |value| pair(BinaryOp::Mod, value, SExpr::Num(60.0));
        let defs = run(vec![def("frame", &[], draw(modulo(SExpr::Timer)))]);
        assert_eq!(defs[0].body.len(), 2);
        // 前から残っている変数は数とは限らず、余りが NaN になることがある。
        let body = draw(modulo(var("x")));
        let defs = run(vec![def("frame", &[], body.clone())]);
        assert_eq!(defs[0].body, body);
    }
}
