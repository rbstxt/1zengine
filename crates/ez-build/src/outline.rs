//! 形の似た文の並びを1つの定義へまとめる。違う所は引数にする。

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::generate::sexpr_block_count;
use crate::ir::{DefInfo, SExpr, SStmt};
use crate::minimize::{
    Use, any_expr, blocks_of, bodies, bodies_mut, children, contains_stop, def_writes, exprs,
    reads_of, writes_of,
};

/// 1つにまとめる並びの長さの上限。
const MAX_LEN: usize = 64;
/// 定義の引数の上限。多すぎると呼び出しが読みにくく、遅くなる。
const MAX_PARAMS: usize = 16;
/// 呼び出しの手間に見合う、最低限減らすブロック数。
const MIN_SAVE: usize = 3;
/// 繰り返しの中で呼ぶときは、その回数だけ手間がかかるので基準を上げる。
const MIN_SAVE_IN_LOOP: usize = 10;

/// 文の並びの場所。親をたどると、ほかの場所と重なるかがわかる。
struct List<'a> {
    stmts: &'a [SStmt],
    parent: Option<(usize, usize)>,
    in_loop: bool,
}

#[derive(Hash, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    list: usize,
    start: usize,
}

struct Candidate {
    spots: Vec<Spot>,
    len: usize,
    body: Vec<SStmt>,
    /// 引数ごとの、場所ごとの式。
    columns: Vec<Vec<SExpr>>,
    saved: usize,
}

fn collect<'a>(
    stmts: &'a [SStmt],
    parent: Option<(usize, usize)>,
    in_loop: bool,
    out: &mut Vec<List<'a>>,
) {
    let index = out.len();
    out.push(List {
        stmts,
        parent,
        in_loop,
    });
    for (i, stmt) in stmts.iter().enumerate() {
        let in_loop = in_loop || matches!(stmt, SStmt::Repeat { .. } | SStmt::RepeatUntil { .. });
        for body in bodies(stmt) {
            collect(body, Some((index, i)), in_loop, out);
        }
    }
}

/// 式の細かさを変えた3通りの指紋。粗いものほど、違う所の多い並びも同じ組に入る。
fn hash_shape(stmt: &SStmt, detail: u8, hasher: &mut DefaultHasher) {
    std::mem::discriminant(stmt).hash(hasher);
    match stmt {
        SStmt::SetVar { id, .. }
        | SStmt::AddToList { id, .. }
        | SStmt::ClearList { id, .. }
        | SStmt::DeleteList { id, .. }
        | SStmt::ReplaceList { id, .. } => id.hash(hasher),
        SStmt::SetEffect { effect, .. } => effect.hash(hasher),
        SStmt::Call { def, .. } => def.hash(hasher),
        _ => {}
    }
    for (expr, _) in exprs(stmt) {
        hash_detail(expr, detail, hasher);
    }
    for body in bodies(stmt) {
        body.len().hash(hasher);
        for stmt in body {
            hash_shape(stmt, detail, hasher);
        }
    }
}

fn hash_detail(expr: &SExpr, detail: u8, hasher: &mut DefaultHasher) {
    match detail {
        0 => {}
        1 => {
            match expr {
                SExpr::Num(_)
                | SExpr::Text(_)
                | SExpr::Var { .. }
                | SExpr::Arg { .. }
                | SExpr::Timer => 0u8.hash(hasher),
                SExpr::Binary { op, .. } => (1u8, op).hash(hasher),
                SExpr::Math { op, .. } => (2u8, op).hash(hasher),
                SExpr::ListItem { id, .. }
                | SExpr::ListLen { id, .. }
                | SExpr::ListContains { id, .. } => (3u8, id).hash(hasher),
                SExpr::Not(_) => 4u8.hash(hasher),
                SExpr::Length(_) => 5u8.hash(hasher),
                SExpr::Bool(value) => (6u8, value).hash(hasher),
            }
            for child in children(expr) {
                hash_detail(child, detail, hasher);
            }
        }
        _ => crate::minimize::hash_expr(expr, hasher),
    }
}

/// 並びを見比べて、同じ所はそのまま、違う所を引数にした本体を作る。
struct Merge<'a> {
    defs: &'a [HashSet<String>],
    /// ここまでの本体が書き換えたもの。引数は先に計算するので、これを読む式は渡せない。
    written: HashSet<String>,
    columns: Vec<Vec<SExpr>>,
}

impl Merge<'_> {
    fn hole(&mut self, values: &[&SExpr], used: Use) -> Option<SExpr> {
        // 真偽の差し込み口には、文字の引数を置けない。
        if used == Use::Bool {
            return None;
        }
        for value in values {
            if matches!(value, SExpr::Bool(_))
                || any_expr(value, &mut |part| matches!(part, SExpr::Timer))
                || !reads_of(value).is_disjoint(&self.written)
            {
                return None;
            }
        }
        let same = |column: &Vec<SExpr>| column.iter().zip(values).all(|(a, b)| a == *b);
        let index = match self.columns.iter().position(same) {
            Some(index) => index,
            None => {
                if self.columns.len() >= MAX_PARAMS {
                    return None;
                }
                self.columns
                    .push(values.iter().map(|value| (*value).clone()).collect());
                self.columns.len() - 1
            }
        };
        Some(SExpr::Arg {
            name: param_name(index),
        })
    }

    fn expr(&mut self, values: &[&SExpr], used: Use) -> Option<SExpr> {
        let first = values[0];
        let has_arg = any_expr(first, &mut |part| matches!(part, SExpr::Arg { .. }));
        if !has_arg && values.iter().all(|value| *value == first) {
            return Some(first.clone());
        }
        let parts: Vec<Vec<&SExpr>> = values.iter().map(|value| children(value)).collect();
        let column =
            |index: usize| -> Vec<&SExpr> { parts.iter().map(|part| part[index]).collect() };
        let same_node = values.iter().all(|value| match (first, *value) {
            (SExpr::Binary { op: a, .. }, SExpr::Binary { op: b, .. }) => a == b,
            (SExpr::Math { op: a, .. }, SExpr::Math { op: b, .. }) => a == b,
            (SExpr::ListItem { id: a, .. }, SExpr::ListItem { id: b, .. })
            | (SExpr::ListContains { id: a, .. }, SExpr::ListContains { id: b, .. }) => a == b,
            (SExpr::Not(_), SExpr::Not(_)) | (SExpr::Length(_), SExpr::Length(_)) => true,
            _ => false,
        });
        if same_node {
            let columns = self.columns.len();
            let merged = match first {
                SExpr::Binary { op, .. } => {
                    let inner = if matches!(op, ez_core::BinaryOp::And | ez_core::BinaryOp::Or) {
                        Use::Bool
                    } else {
                        Use::Value
                    };
                    self.expr(&column(0), inner).and_then(|a| {
                        Some(SExpr::Binary {
                            op: *op,
                            a: Box::new(a),
                            b: Box::new(self.expr(&column(1), inner)?),
                        })
                    })
                }
                SExpr::Math { op, .. } => self.expr(&column(0), Use::Num).map(|a| SExpr::Math {
                    op: *op,
                    a: Box::new(a),
                }),
                SExpr::ListItem { id, name, .. } => {
                    self.expr(&column(0), Use::Index)
                        .map(|index| SExpr::ListItem {
                            id: id.clone(),
                            name: name.clone(),
                            index: Box::new(index),
                        })
                }
                SExpr::ListContains { id, name, .. } => {
                    self.expr(&column(0), Use::Value)
                        .map(|item| SExpr::ListContains {
                            id: id.clone(),
                            name: name.clone(),
                            item: Box::new(item),
                        })
                }
                SExpr::Not(_) => self
                    .expr(&column(0), Use::Bool)
                    .map(|a| SExpr::Not(Box::new(a))),
                SExpr::Length(_) => self
                    .expr(&column(0), Use::Value)
                    .map(|a| SExpr::Length(Box::new(a))),
                _ => None,
            };
            if merged.is_some() {
                return merged;
            }
            self.columns.truncate(columns);
        }
        self.hole(values, used)
    }

    fn stmts(&mut self, lists: &[&[SStmt]]) -> Option<Vec<SStmt>> {
        let len = lists[0].len();
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let column: Vec<&SStmt> = lists.iter().map(|list| &list[i]).collect();
            out.push(self.stmt(&column)?);
        }
        Some(out)
    }

    fn stmt(&mut self, stmts: &[&SStmt]) -> Option<SStmt> {
        let mut merged = stmts[0].clone();
        if matches!(merged, SStmt::Repeat { .. } | SStmt::RepeatUntil { .. }) {
            // 2回目からは、本体が書き換えたあとの値を読む。
            for stmt in stmts {
                writes_of(stmt, self.defs, &mut self.written);
            }
        }
        let parts: Vec<Vec<(&SExpr, Use)>> = stmts.iter().map(|stmt| exprs(stmt)).collect();
        let mut values = Vec::new();
        for k in 0..parts[0].len() {
            let column: Vec<&SExpr> = parts
                .iter()
                .map(|part| part.get(k).map(|p| p.0))
                .collect::<Option<_>>()?;
            // コスチュームは、数なら番号、文字なら名前として扱われる。引数にすると
            // 数と文字の区別がなくなる。
            if matches!(merged, SStmt::SwitchCostume { .. })
                && column.iter().any(|value| value.is_numeric())
                && column.iter().any(|value| *value != column[0])
            {
                return None;
            }
            values.push(self.expr(&column, parts[0][k].1)?);
        }
        for ((slot, _), value) in crate::minimize::exprs_mut(&mut merged)
            .into_iter()
            .zip(values)
        {
            *slot = value;
        }
        let nested: Vec<Vec<&Vec<SStmt>>> = stmts.iter().map(|stmt| bodies(stmt)).collect();
        let mut merged_bodies = Vec::new();
        for k in 0..nested[0].len() {
            let lists: Vec<&[SStmt]> = nested.iter().map(|body| body[k].as_slice()).collect();
            merged_bodies.push(self.stmts(&lists)?);
        }
        for (slot, body) in bodies_mut(&mut merged).into_iter().zip(merged_bodies) {
            *slot = body;
        }
        for stmt in stmts {
            writes_of(stmt, self.defs, &mut self.written);
        }
        Some(merged)
    }
}

fn param_name(index: usize) -> String {
    format!("a{index}")
}

/// 片方がもう片方を含むか、同じ文を分け合っている。
fn overlaps(a: (Spot, usize), b: (Spot, usize), lists: &[List<'_>]) -> bool {
    let ((x, x_len), (y, y_len)) = (a, b);
    if x.list == y.list {
        return x.start < y.start + y_len && y.start < x.start + x_len;
    }
    let covers = |(outer, len): (Spot, usize), inner: Spot| {
        let mut list = inner.list;
        while let Some((parent, at)) = lists[list].parent {
            if outer.list == parent && (outer.start..outer.start + len).contains(&at) {
                return true;
            }
            list = parent;
        }
        false
    };
    covers(a, y) || covers(b, x)
}

/// 重ならない場所だけを、前から選ぶ。
fn separate(spots: &[Spot], len: usize, lists: &[List<'_>]) -> Vec<Spot> {
    let mut out: Vec<Spot> = Vec::new();
    for &spot in spots {
        if !out
            .iter()
            .any(|&other| overlaps((other, len), (spot, len), lists))
        {
            out.push(spot);
        }
    }
    out
}

fn evaluate(
    spots: &[Spot],
    len: usize,
    lists: &[List<'_>],
    defs: &[HashSet<String>],
) -> Option<Candidate> {
    let spots = separate(spots, len, lists);
    if spots.len() < 2 {
        return None;
    }
    let windows: Vec<&[SStmt]> = spots
        .iter()
        .map(|spot| &lists[spot.list].stmts[spot.start..spot.start + len])
        .collect();
    let before: usize = windows.iter().map(|window| blocks_of(window)).sum();
    // うまくいっても、1つ分の本体と定義は残る。
    let smallest = windows.iter().map(|window| blocks_of(window)).min()?;
    if before < smallest + 2 + spots.len() + MIN_SAVE || contains_stop(windows[0]) {
        return None;
    }
    let mut merge = Merge {
        defs,
        written: HashSet::new(),
        columns: Vec::new(),
    };
    let body = merge.stmts(&windows)?;
    let arguments: usize = merge.columns.iter().flatten().map(sexpr_block_count).sum();
    let after = blocks_of(&body) + 2 + merge.columns.len() + spots.len() + arguments;
    let in_loop = spots.iter().any(|spot| lists[spot.list].in_loop);
    let least = if in_loop { MIN_SAVE_IN_LOOP } else { MIN_SAVE };
    if before < after + least {
        return None;
    }
    Some(Candidate {
        spots,
        len,
        body,
        columns: merge.columns,
        saved: before - after,
    })
}

fn candidates(defs: &[DefInfo], lists: &[List<'_>]) -> Vec<Candidate> {
    let writes = def_writes(defs);
    let hashes: Vec<Vec<[u64; 3]>> = lists
        .iter()
        .map(|list| {
            list.stmts
                .iter()
                .map(|stmt| {
                    std::array::from_fn(|detail| {
                        let mut hasher = DefaultHasher::new();
                        hash_shape(stmt, detail as u8, &mut hasher);
                        hasher.finish()
                    })
                })
                .collect()
        })
        .collect();
    let mut out: Vec<Candidate> = Vec::new();
    // 長さを1つずつ伸ばし、短いうちに仲間がいなくなった場所は先を調べない。
    let mut alive: Vec<Spot> = lists
        .iter()
        .enumerate()
        .flat_map(|(list, item)| (0..item.stmts.len()).map(move |start| Spot { list, start }))
        .collect();
    for len in 1..=MAX_LEN {
        alive.retain(|spot| spot.start + len <= lists[spot.list].stmts.len());
        let mut seen: HashSet<Vec<Spot>> = HashSet::new();
        for detail in 0..3 {
            let mut groups: BTreeMap<u64, Vec<Spot>> = BTreeMap::new();
            for spot in &alive {
                let mut hasher = DefaultHasher::new();
                for hash in &hashes[spot.list][spot.start..spot.start + len] {
                    hash[detail].hash(&mut hasher);
                }
                groups.entry(hasher.finish()).or_default().push(*spot);
            }
            groups.retain(|_, spots| spots.len() >= 2);
            if detail == 0 {
                alive = groups.values().flatten().copied().collect();
                alive.sort();
            }
            for spots in groups.into_values() {
                if seen.insert(spots.clone())
                    && let Some(candidate) = evaluate(&spots, len, lists, &writes)
                {
                    out.push(candidate);
                }
            }
        }
        if alive.is_empty() {
            break;
        }
    }
    out.sort_by_key(|candidate| {
        (
            std::cmp::Reverse(candidate.saved),
            candidate.len,
            candidate.spots[0],
        )
    });
    out
}

/// 同じ順に数えた場所の文を、呼び出しへ置き換える。
fn replace(
    stmts: &mut Vec<SStmt>,
    counter: &mut usize,
    edits: &mut BTreeMap<usize, Vec<(usize, usize, SStmt)>>,
) {
    let index = *counter;
    *counter += 1;
    for stmt in stmts.iter_mut() {
        for body in bodies_mut(stmt) {
            replace(body, counter, edits);
        }
    }
    if let Some(mut items) = edits.remove(&index) {
        items.sort_by_key(|(start, ..)| std::cmp::Reverse(*start));
        for (start, len, call) in items {
            stmts.splice(start..start + len, [call]);
        }
    }
}

pub(crate) fn share_similar_sequences(
    defs: &mut Vec<DefInfo>,
    next_id: &mut dyn FnMut() -> String,
) {
    let mut serial = 0;
    for _ in 0..24 {
        let mut lists = Vec::new();
        for def in defs.iter() {
            collect(&def.body, None, false, &mut lists);
        }
        let found = candidates(defs, &lists);
        if found.is_empty() {
            return;
        }
        // 同じ回に、互いに関係のない並びをまとめて置き換える。
        let mut taken: Vec<(Spot, usize)> = Vec::new();
        let mut edits: BTreeMap<usize, Vec<(usize, usize, SStmt)>> = BTreeMap::new();
        let mut added = Vec::new();
        for candidate in found {
            let len = candidate.len;
            if candidate.spots.iter().any(|&spot| {
                taken
                    .iter()
                    .any(|&other| overlaps(other, (spot, len), &lists))
            }) {
                continue;
            }
            taken.extend(candidate.spots.iter().map(|&spot| (spot, len)));
            let def = defs.len() + added.len();
            let params: Vec<String> = (0..candidate.columns.len()).map(param_name).collect();
            for (i, spot) in candidate.spots.iter().enumerate() {
                edits.entry(spot.list).or_default().push((
                    spot.start,
                    candidate.len,
                    SStmt::Call {
                        def,
                        args: candidate
                            .columns
                            .iter()
                            .map(|column| column[i].clone())
                            .collect(),
                    },
                ));
            }
            added.push(DefInfo {
                proccode: format!("~x{serial}{}", " %s".repeat(params.len())),
                arg_ids: params.iter().map(|_| next_id()).collect(),
                direct_params: params,
                warp: true,
                body: candidate.body,
            });
            serial += 1;
        }
        drop(lists);
        let mut counter = 0;
        for def in defs.iter_mut() {
            replace(&mut def.body, &mut counter, &mut edits);
        }
        defs.extend(added);
    }
}
