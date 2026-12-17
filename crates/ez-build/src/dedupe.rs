//! 生成後に重なって出る大きい文列を、共通の手続きへ出す。

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::generate::sstmt_block_count;
use crate::ir::{DefInfo, SExpr, SStmt};

const MAX_SEQUENCE_LEN: usize = 96;
const MIN_SEQUENCE_BLOCKS: usize = 80;
const MIN_NET_SAVE: usize = 30;
const HASH_BASE: u64 = 0x100000001b3;

fn hash_expr(expr: &SExpr, hasher: &mut DefaultHasher) {
    std::mem::discriminant(expr).hash(hasher);
    match expr {
        SExpr::Num(value) => value.to_bits().hash(hasher),
        SExpr::Text(value) => value.hash(hasher),
        SExpr::Bool(value) => value.hash(hasher),
        SExpr::Var { id, name, numeric } => {
            id.hash(hasher);
            name.hash(hasher);
            numeric.hash(hasher);
        }
        SExpr::ListItem { id, name, index } => {
            id.hash(hasher);
            name.hash(hasher);
            hash_expr(index, hasher);
        }
        SExpr::ListLen { id, name } => {
            id.hash(hasher);
            name.hash(hasher);
        }
        SExpr::ListContains { id, name, item } => {
            id.hash(hasher);
            name.hash(hasher);
            hash_expr(item, hasher);
        }
        SExpr::Arg { name } => name.hash(hasher),
        SExpr::Timer => {}
        SExpr::Binary { op, a, b } => {
            op.hash(hasher);
            hash_expr(a, hasher);
            hash_expr(b, hasher);
        }
        SExpr::Not(a) => hash_expr(a, hasher),
        SExpr::Math { op, a } => {
            op.hash(hasher);
            hash_expr(a, hasher);
        }
        SExpr::Length(a) => hash_expr(a, hasher),
    }
}

fn hash_stmt(stmt: &SStmt, hasher: &mut DefaultHasher) {
    std::mem::discriminant(stmt).hash(hasher);
    match stmt {
        SStmt::SetVar { id, name, value } => {
            id.hash(hasher);
            name.hash(hasher);
            hash_expr(value, hasher);
        }
        SStmt::SetEffect { effect, value } => {
            effect.hash(hasher);
            hash_expr(value, hasher);
        }
        SStmt::Goto { x, y } => {
            hash_expr(x, hasher);
            hash_expr(y, hasher);
        }
        SStmt::PointDir { dir } => hash_expr(dir, hasher),
        SStmt::SetSize { size } => hash_expr(size, hasher),
        SStmt::SwitchCostume { costume } => hash_expr(costume, hasher),
        SStmt::PlaySound { name } => hash_expr(name, hasher),
        SStmt::If { cond, then, els } => {
            hash_expr(cond, hasher);
            then.len().hash(hasher);
            for stmt in then {
                hash_stmt(stmt, hasher);
            }
            els.len().hash(hasher);
            for stmt in els {
                hash_stmt(stmt, hasher);
            }
        }
        SStmt::Repeat { times, body } => {
            hash_expr(times, hasher);
            body.len().hash(hasher);
            for stmt in body {
                hash_stmt(stmt, hasher);
            }
        }
        SStmt::RepeatUntil { cond, body } => {
            hash_expr(cond, hasher);
            body.len().hash(hasher);
            for stmt in body {
                hash_stmt(stmt, hasher);
            }
        }
        SStmt::Call { def, args } => {
            def.hash(hasher);
            args.len().hash(hasher);
            for arg in args {
                hash_expr(arg, hasher);
            }
        }
        SStmt::AddToList { id, name, item } => {
            id.hash(hasher);
            name.hash(hasher);
            hash_expr(item, hasher);
        }
        SStmt::ClearList { id, name } => {
            id.hash(hasher);
            name.hash(hasher);
        }
        SStmt::DeleteList { id, name, index } => {
            id.hash(hasher);
            name.hash(hasher);
            hash_expr(index, hasher);
        }
        SStmt::ReplaceList {
            id,
            name,
            index,
            item,
        } => {
            id.hash(hasher);
            name.hash(hasher);
            hash_expr(index, hasher);
            hash_expr(item, hasher);
        }
        SStmt::Stamp
        | SStmt::PenClear
        | SStmt::Hide
        | SStmt::ResetTimer
        | SStmt::ClearGfx
        | SStmt::Stop => {}
    }
}

fn stmt_token(stmt: &SStmt) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_stmt(stmt, &mut hasher);
    hasher.finish()
}

fn collect_lists<'a>(stmts: &'a [SStmt], out: &mut Vec<&'a [SStmt]>) {
    out.push(stmts);
    for stmt in stmts {
        match stmt {
            SStmt::If { then, els, .. } => {
                collect_lists(then, out);
                collect_lists(els, out);
            }
            SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                collect_lists(body, out);
            }
            _ => {}
        }
    }
}

struct TokenList<'a> {
    stmts: &'a [SStmt],
    prefix: Vec<u64>,
}

fn token_lists<'a>(defs: &'a [DefInfo]) -> Vec<TokenList<'a>> {
    let mut lists = Vec::new();
    for def in defs {
        collect_lists(&def.body, &mut lists);
    }
    lists
        .into_iter()
        .filter(|list| !list.is_empty())
        .map(|stmts| {
            let mut prefix = Vec::with_capacity(stmts.len() + 1);
            prefix.push(0u64);
            for stmt in stmts {
                let next = prefix
                    .last()
                    .expect("prefix があります")
                    .wrapping_mul(HASH_BASE)
                    .wrapping_add(stmt_token(stmt));
                prefix.push(next);
            }
            TokenList { stmts, prefix }
        })
        .collect()
}

fn window_hash(list: &TokenList<'_>, start: usize, len: usize, power: u64) -> u64 {
    list.prefix[start + len].wrapping_sub(list.prefix[start].wrapping_mul(power))
}

fn contains_stop_expr(expr: &SExpr) -> bool {
    match expr {
        SExpr::Binary { a, b, .. } => contains_stop_expr(a) || contains_stop_expr(b),
        SExpr::Not(a) | SExpr::Math { a, .. } | SExpr::Length(a) => contains_stop_expr(a),
        SExpr::ListItem { index, .. } => contains_stop_expr(index),
        SExpr::ListContains { item, .. } => contains_stop_expr(item),
        _ => false,
    }
}

fn contains_stop(stmts: &[SStmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        SStmt::Stop => true,
        SStmt::If { cond, then, els } => {
            contains_stop_expr(cond) || contains_stop(then) || contains_stop(els)
        }
        SStmt::Repeat { times, body } => contains_stop_expr(times) || contains_stop(body),
        SStmt::RepeatUntil { cond, body } => contains_stop_expr(cond) || contains_stop(body),
        SStmt::SetVar { value, .. }
        | SStmt::SetEffect { value, .. }
        | SStmt::PointDir { dir: value }
        | SStmt::SetSize { size: value }
        | SStmt::SwitchCostume { costume: value }
        | SStmt::PlaySound { name: value }
        | SStmt::AddToList { item: value, .. } => contains_stop_expr(value),
        SStmt::Goto { x, y } => contains_stop_expr(x) || contains_stop_expr(y),
        SStmt::Call { args, .. } => args.iter().any(contains_stop_expr),
        SStmt::DeleteList { index, .. } => contains_stop_expr(index),
        SStmt::ReplaceList { index, item, .. } => {
            contains_stop_expr(index) || contains_stop_expr(item)
        }
        _ => false,
    })
}

fn collect_arg_names_expr(expr: &SExpr, out: &mut BTreeSet<String>) {
    match expr {
        SExpr::Arg { name } => {
            out.insert(name.clone());
        }
        SExpr::Binary { a, b, .. } => {
            collect_arg_names_expr(a, out);
            collect_arg_names_expr(b, out);
        }
        SExpr::Not(a) | SExpr::Math { a, .. } | SExpr::Length(a) => {
            collect_arg_names_expr(a, out);
        }
        SExpr::ListItem { index, .. } => collect_arg_names_expr(index, out),
        SExpr::ListContains { item, .. } => collect_arg_names_expr(item, out),
        _ => {}
    }
}

fn collect_arg_names(stmts: &[SStmt], out: &mut BTreeSet<String>) {
    for stmt in stmts {
        match stmt {
            SStmt::SetVar { value, .. }
            | SStmt::SetEffect { value, .. }
            | SStmt::PointDir { dir: value }
            | SStmt::SetSize { size: value }
            | SStmt::SwitchCostume { costume: value }
            | SStmt::PlaySound { name: value }
            | SStmt::AddToList { item: value, .. } => collect_arg_names_expr(value, out),
            SStmt::Goto { x, y } => {
                collect_arg_names_expr(x, out);
                collect_arg_names_expr(y, out);
            }
            SStmt::If { cond, then, els } => {
                collect_arg_names_expr(cond, out);
                collect_arg_names(then, out);
                collect_arg_names(els, out);
            }
            SStmt::Repeat { times, body } => {
                collect_arg_names_expr(times, out);
                collect_arg_names(body, out);
            }
            SStmt::RepeatUntil { cond, body } => {
                collect_arg_names_expr(cond, out);
                collect_arg_names(body, out);
            }
            SStmt::Call { args, .. } => {
                for arg in args {
                    collect_arg_names_expr(arg, out);
                }
            }
            SStmt::DeleteList { index, .. } => collect_arg_names_expr(index, out),
            SStmt::ReplaceList { index, item, .. } => {
                collect_arg_names_expr(index, out);
                collect_arg_names_expr(item, out);
            }
            _ => {}
        }
    }
}

struct Candidate {
    hash: u64,
    sequence: Vec<SStmt>,
    saving: usize,
}

fn find_candidate(defs: &[DefInfo], rejected: &HashSet<u64>) -> Option<Candidate> {
    let mut powers = Vec::with_capacity(MAX_SEQUENCE_LEN + 1);
    let mut power = 1u64;
    for _ in 0..=MAX_SEQUENCE_LEN {
        powers.push(power);
        power = power.wrapping_mul(HASH_BASE);
    }
    let lists = token_lists(defs);
    let mut best: Option<Candidate> = None;
    for len in 1..=MAX_SEQUENCE_LEN {
        let mut positions: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
        for (list_index, list) in lists.iter().enumerate() {
            if list.stmts.len() < len {
                continue;
            }
            for start in 0..=list.stmts.len() - len {
                let hash = window_hash(list, start, len, powers[len]);
                positions.entry(hash).or_default().push((list_index, start));
            }
        }
        for (hash, places) in positions {
            if places.len() < 2 || rejected.contains(&hash) {
                continue;
            }
            let (list_index, start) = places[0];
            let sequence = lists[list_index].stmts[start..start + len].to_vec();
            if contains_stop(&sequence) {
                continue;
            }
            let blocks = sequence.iter().map(sstmt_block_count).sum::<usize>();
            if blocks < MIN_SEQUENCE_BLOCKS {
                continue;
            }
            let mut arg_names = BTreeSet::new();
            collect_arg_names(&sequence, &mut arg_names);
            let call_cost = places.len() * (2 + arg_names.len());
            let definition_cost = 3 + arg_names.len();
            let saved = blocks
                .saturating_mul(places.len().saturating_sub(1))
                .saturating_sub(call_cost + definition_cost);
            if saved < MIN_NET_SAVE {
                continue;
            }
            let candidate = Candidate {
                hash,
                sequence,
                saving: saved,
            };
            if best
                .as_ref()
                .is_none_or(|old| candidate.saving > old.saving)
            {
                best = Some(candidate);
            }
        }
    }
    best
}

fn replace_in_list(stmts: &mut Vec<SStmt>, sequence: &[SStmt], replacement: &SStmt) -> usize {
    let old = std::mem::take(stmts);
    let mut count = 0;
    let mut i = 0;
    while i < old.len() {
        if old[i..].starts_with(sequence) {
            stmts.push(replacement.clone());
            i += sequence.len();
            count += 1;
            continue;
        }
        let mut stmt = old[i].clone();
        match &mut stmt {
            SStmt::If { then, els, .. } => {
                count += replace_in_list(then, sequence, replacement);
                count += replace_in_list(els, sequence, replacement);
            }
            SStmt::Repeat { body, .. } | SStmt::RepeatUntil { body, .. } => {
                count += replace_in_list(body, sequence, replacement);
            }
            _ => {}
        }
        stmts.push(stmt);
        i += 1;
    }
    count
}

/// 同じ文列が2回以上出るとき、大きいものだけ共通の warp 手続きにする。
/// 引数レポーターは呼び出し側の値を渡すので、関数の中に出た列も共有できる。
pub(crate) fn share_repeated_sequences(
    defs: &mut Vec<DefInfo>,
    next_id: &mut impl FnMut() -> String,
) {
    let mut rejected = HashSet::new();
    for serial in 0..32 {
        let Some(candidate) = find_candidate(defs, &rejected) else {
            break;
        };
        let mut arg_names = BTreeSet::new();
        collect_arg_names(&candidate.sequence, &mut arg_names);
        let direct_params = arg_names.iter().cloned().collect::<Vec<_>>();
        let placeholders = " %s".repeat(direct_params.len());
        let proccode = format!("~x{serial}{placeholders}");
        let arg_ids = direct_params.iter().map(|_| next_id()).collect::<Vec<_>>();
        let def_index = defs.len();
        defs.push(DefInfo {
            proccode,
            direct_params: direct_params.clone(),
            arg_ids,
            warp: true,
            body: candidate.sequence.clone(),
        });
        let replacement = SStmt::Call {
            def: def_index,
            args: direct_params
                .iter()
                .map(|name| SExpr::Arg { name: name.clone() })
                .collect(),
        };
        let mut replaced = 0;
        for def in defs.iter_mut().take(def_index) {
            replaced += replace_in_list(&mut def.body, &candidate.sequence, &replacement);
        }
        if replaced < 2 {
            defs.pop();
            rejected.insert(candidate.hash);
        }
    }
}
