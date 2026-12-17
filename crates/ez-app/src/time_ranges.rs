//! 標準ブロックの時間範囲を集め、タイムラインと曲線の操作を `Project` に写す。

use std::collections::{HashMap, HashSet};

use ez_core::{
    BinaryOp, Block, BlockId, Builtin, Expr, FunctionRole, MathOp, ParamKind, Project, Stmt,
};
use ez_timeline::{CurveField, EasingArgs, EasingKind, TrackId};

use crate::document::{Document, Edit};

const MIN_RANGE: f64 = 1.0 / 64.0;
const MAX_CALL_DEPTH: usize = 16;
/// タイムラインのドラッグに使う履歴グループの種類。
pub const RANGE_GROUP_SALT: u64 = 1;
/// 曲線のドラッグに使う履歴グループの種類。
pub const CURVE_GROUP_SALT: u64 = 2;

type Env = HashMap<String, Option<f64>>;

/// 確定できた範囲と、編集できるかの区別。`start` と `end` は `has_range` が真のときだけ意味を持つ。
#[derive(Clone, Debug, PartialEq)]
pub struct TimeRange {
    pub id: TrackId,
    pub builtin: Builtin,
    pub label: String,
    /// この行を含む関数。折りたたみの単位になる。
    pub group: Option<String>,
    pub start: f64,
    pub end: f64,
    pub has_range: bool,
    /// 開始か長さが実行時の式で決まり、画面に数値で出せない。
    pub expression_range: bool,
    pub editable: bool,
    /// 最初の出力先の変数名。同じ出力先へ書く範囲を重ねるために比べる。無ければ空。
    pub output: String,
}

/// 時間範囲を持つ引数の位置。Easing と Batch Easing だけが範囲で編集する。
pub fn range_param(builtin: Builtin) -> Option<usize> {
    if !matches!(builtin, Builtin::Easing | Builtin::BatchEasing) {
        return None;
    }
    builtin
        .params()
        .windows(2)
        .position(|pair| pair[0].kind == ParamKind::Beat && pair[1].kind == ParamKind::Duration)
}

/// 選んだ範囲と、同じ出力先へ書くほかの範囲を集める。選んだものを先頭にし、残りは開始順。
pub fn ranges_for_selected(ranges: &[TimeRange], selected: TrackId) -> Vec<&TimeRange> {
    let Some(main) = ranges.iter().find(|range| range.id == selected) else {
        return Vec::new();
    };
    let mut others: Vec<&TimeRange> = ranges
        .iter()
        .filter(|range| {
            range.id != selected && !main.output.is_empty() && range.output == main.output
        })
        .collect();
    others.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.block.0.cmp(&b.id.block.0))
    });
    let mut result = Vec::with_capacity(others.len() + 1);
    result.push(main);
    result.extend(others);
    result
}

/// プロジェクト全体から、標準ブロックの時間範囲を集める。
pub fn collect_time_ranges(project: &Project) -> Vec<TimeRange> {
    let bindings = function_bindings(project);
    let usages = UsageMap::new(project);
    let empty = Env::new();
    let mut rows = Vec::new();
    collect_rows(&project.init, &empty, true, None, &usages, &mut rows);
    collect_rows(&project.frame, &empty, true, None, &usages, &mut rows);
    for function in &project.functions {
        let env = bindings.get(&function.name).unwrap_or(&empty);
        collect_rows(
            &function.body,
            env,
            function.role == FunctionRole::User,
            Some(function.name.as_str()),
            &usages,
            &mut rows,
        );
    }
    number_duplicate_labels(&mut rows);
    rows
}

fn collect_rows(
    blocks: &[Block],
    env: &Env,
    editable_context: bool,
    function: Option<&str>,
    usages: &UsageMap,
    rows: &mut Vec<TimeRange>,
) {
    for block in blocks {
        if let Stmt::Builtin {
            builtin,
            args,
            outputs,
        } = &block.stmt
            && let Some(param) = range_param(*builtin)
        {
            let start = arg_number(args, param, env);
            let length = arg_number(args, param + 1, env);
            let has_range = start.is_some_and(f64::is_finite)
                && length.is_some_and(f64::is_finite)
                && length.is_some_and(|length| length >= 0.0);
            let start_value = start.unwrap_or(0.0);
            let end_value = if has_range {
                start_value + length.unwrap_or(0.0)
            } else {
                start_value
            };
            let expression_range = !has_range
                && [param, param + 1].into_iter().any(|index| {
                    arg(args, index).is_some_and(|expr| eval_numeric(expr, env).is_none())
                });
            let editable =
                editable_context && editable_arg(args, param) && editable_arg(args, param + 1);
            let label = range_label(usages, *builtin, args, outputs);
            let output = outputs
                .first()
                .map(|output| output.to.var.clone())
                .unwrap_or_default();
            rows.push(TimeRange {
                id: TrackId {
                    block: block.id,
                    param,
                },
                builtin: *builtin,
                label,
                group: function.map(str::to_owned),
                start: start_value,
                end: end_value,
                has_range,
                expression_range,
                editable,
                output,
            });
        }
        match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                collect_rows(then, env, editable_context, function, usages, rows);
                collect_rows(otherwise, env, editable_context, function, usages, rows);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                collect_rows(body, env, editable_context, function, usages, rows);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
enum Usage {
    Builtin {
        builtin: Builtin,
        param: usize,
        outputs: Vec<String>,
    },
    Assign {
        to: String,
    },
}

/// 変数がどの命令に読まれるか。名前のない一時変数だけをたどる軽いデータフロー。
struct UsageMap {
    entries: HashMap<String, Vec<Usage>>,
}

impl UsageMap {
    fn new(project: &Project) -> Self {
        let mut entries = HashMap::new();
        scan_usages(&project.init, project, &mut entries);
        scan_usages(&project.frame, project, &mut entries);
        for function in &project.functions {
            scan_usages(&function.body, project, &mut entries);
        }
        Self { entries }
    }
}

fn scan_usages(blocks: &[Block], project: &Project, entries: &mut HashMap<String, Vec<Usage>>) {
    for block in blocks {
        match &block.stmt {
            Stmt::Builtin {
                builtin,
                args,
                outputs,
            } => {
                let output_vars: Vec<String> =
                    outputs.iter().map(|output| output.to.var.clone()).collect();
                for (param, expr) in args.iter().enumerate() {
                    let Some(expr) = expr else {
                        continue;
                    };
                    for var in expr_reads(expr) {
                        entries.entry(var).or_default().push(Usage::Builtin {
                            builtin: *builtin,
                            param,
                            outputs: output_vars.clone(),
                        });
                    }
                }
            }
            Stmt::Assign { to, value, .. } => {
                for var in expr_reads(value) {
                    entries
                        .entry(var)
                        .or_default()
                        .push(Usage::Assign { to: to.var.clone() });
                }
            }
            Stmt::Push { list, value } => {
                for var in expr_reads(value) {
                    entries
                        .entry(var)
                        .or_default()
                        .push(Usage::Assign { to: list.clone() });
                }
            }
            Stmt::Call { function, args, .. } => {
                let params = project
                    .functions
                    .iter()
                    .find(|item| item.name == *function)
                    .map(|function| function.params.as_slice())
                    .unwrap_or(&[]);
                for (index, expr) in args.iter().enumerate() {
                    let Some(param) = params.get(index) else {
                        continue;
                    };
                    for var in expr_reads(expr) {
                        entries.entry(var).or_default().push(Usage::Assign {
                            to: (*param).clone(),
                        });
                    }
                }
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                scan_usages(then, project, entries);
                scan_usages(otherwise, project, entries);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                scan_usages(body, project, entries);
            }
            Stmt::Return | Stmt::Comment { .. } | Stmt::Clear { .. } => {}
        }
    }
}

fn expr_reads(expr: &Expr) -> Vec<String> {
    let mut reads = Vec::new();
    collect_expr_reads(expr, &mut reads);
    reads
}

fn collect_expr_reads(expr: &Expr, reads: &mut Vec<String>) {
    match expr {
        Expr::Read { place } => {
            reads.push(place.var.clone());
            if let Some(index) = &place.index {
                collect_expr_reads(index, reads);
            }
        }
        Expr::Binary { a, b, .. } => {
            collect_expr_reads(a, reads);
            collect_expr_reads(b, reads);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            collect_expr_reads(a, reads);
        }
        Expr::Num { .. }
        | Expr::Text { .. }
        | Expr::Bool { .. }
        | Expr::Arg { .. }
        | Expr::Clock { .. }
        | Expr::ListLength { .. } => {}
    }
}

fn generated_temp(name: &str) -> bool {
    name == "tmp"
        || name.strip_prefix("tmp.").is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn meaningful_var(name: &str) -> bool {
    !name.is_empty() && !generated_temp(name)
}

fn final_use(builtin: Builtin) -> bool {
    matches!(
        builtin,
        Builtin::Queue
            | Builtin::HsvaQueue
            | Builtin::Effect
            | Builtin::Cbg
            | Builtin::Line
            | Builtin::Arc
            | Builtin::Shape
            | Builtin::Shockwave
    )
}

fn builtin_use_label(builtin: Builtin, param: usize) -> Option<String> {
    let param = builtin.params().get(param)?;
    Some(format!("{} {}", builtin.label(), param.label))
}

fn usage_label(usages: &UsageMap, var: &str) -> Option<String> {
    let mut visited = HashSet::new();
    usage_label_inner(usages, var, &mut visited)
}

fn usage_label_inner(
    usages: &UsageMap,
    var: &str,
    visited: &mut HashSet<String>,
) -> Option<String> {
    if !visited.insert(var.to_owned()) {
        return None;
    }
    let entries = usages.entries.get(var)?;

    // 描画や色の命令に直接入る場所を、計算の途中より優先する。
    for entry in entries {
        if let Usage::Builtin { builtin, param, .. } = entry
            && final_use(*builtin)
            && let Some(label) = builtin_use_label(*builtin, *param)
        {
            return Some(label);
        }
    }

    // 一時変数は代入先や計算結果の出力先へ進み、意味のある名前を拾う。
    for entry in entries {
        match entry {
            Usage::Assign { to } => {
                if meaningful_var(to) {
                    return Some(to.clone());
                }
                if let Some(label) = usage_label_inner(usages, to, visited) {
                    return Some(label);
                }
            }
            Usage::Builtin { outputs, .. } => {
                for output in outputs {
                    if meaningful_var(output) {
                        return Some(output.clone());
                    }
                    if let Some(label) = usage_label_inner(usages, output, visited) {
                        return Some(label);
                    }
                }
            }
        }
    }

    // 先へたどれなければ、直接使われている命令と引数を使う。
    for entry in entries {
        if let Usage::Builtin { builtin, param, .. } = entry
            && let Some(label) = builtin_use_label(*builtin, *param)
        {
            return Some(label);
        }
    }
    None
}

fn easing_kind_label(builtin: Builtin, args: &[Option<Expr>]) -> String {
    let Some(index) = builtin.param_index("kind") else {
        return builtin.label().to_owned();
    };
    if let Some(Expr::Text { value }) = arg(args, index) {
        return value.clone();
    }
    let Some(param) = builtin.params().get(index) else {
        return builtin.label().to_owned();
    };
    match param.default {
        ez_core::builtin::DefaultValue::Text(value) => value.to_owned(),
        _ => builtin.label().to_owned(),
    }
}

fn range_label(
    usages: &UsageMap,
    builtin: Builtin,
    args: &[Option<Expr>],
    outputs: &[ez_core::Output],
) -> String {
    if matches!(builtin, Builtin::Easing | Builtin::BatchEasing) {
        if let Some(var) = outputs.first().map(|output| output.to.var.as_str()) {
            if meaningful_var(var) {
                return var.to_owned();
            }
            if let Some(label) = usage_label(usages, var) {
                return label;
            }
        }
        return easing_kind_label(builtin, args);
    }
    builtin.label().to_owned()
}

fn number_duplicate_labels(rows: &mut [TimeRange]) {
    let mut totals = HashMap::<String, usize>::new();
    for row in rows.iter() {
        *totals.entry(row.label.clone()).or_default() += 1;
    }
    let mut seen = HashMap::<String, usize>::new();
    for row in rows {
        let base = row.label.clone();
        if totals.get(&base).copied().unwrap_or(0) <= 1 {
            continue;
        }
        let index = {
            let index = seen.entry(base.clone()).or_insert(0);
            *index += 1;
            *index
        };
        row.label = format!("{base} {index}");
    }
}

fn arg(args: &[Option<Expr>], index: usize) -> Option<&Expr> {
    args.get(index).and_then(Option::as_ref)
}

fn arg_number(args: &[Option<Expr>], index: usize, env: &Env) -> Option<f64> {
    arg(args, index).and_then(|expr| eval_numeric(expr, env))
}

fn editable_arg(args: &[Option<Expr>], index: usize) -> bool {
    arg(args, index).is_none_or(self_contained)
}

fn self_contained(expr: &Expr) -> bool {
    match expr {
        Expr::Read { .. } | Expr::Arg { .. } | Expr::Clock { .. } | Expr::ListLength { .. } => {
            false
        }
        Expr::Binary { a, b, .. } => self_contained(a) && self_contained(b),
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => self_contained(a),
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } => true,
    }
}

fn eval_numeric(expr: &Expr, env: &Env) -> Option<f64> {
    match expr {
        Expr::Num { value } => Some(*value),
        Expr::Text { value } => Some(text_number(value)),
        Expr::Bool { value } => Some(if *value { 1.0 } else { 0.0 }),
        Expr::Arg { name } => env.get(name).copied().flatten(),
        Expr::Binary { kind, a, b } => {
            let a = eval_numeric(a, env)?;
            let b = eval_numeric(b, env)?;
            match kind {
                BinaryOp::Add => Some(a + b),
                BinaryOp::Sub => Some(a - b),
                BinaryOp::Mul => Some(a * b),
                BinaryOp::Div => Some(a / b),
                BinaryOp::Mod => Some(scratch_mod(a, b)),
                BinaryOp::Lt => Some(bool_number(a < b)),
                BinaryOp::Gt => Some(bool_number(a > b)),
                BinaryOp::Eq => Some(bool_number(a == b)),
                BinaryOp::And => Some(bool_number(truth(a) && truth(b))),
                BinaryOp::Or => Some(bool_number(truth(a) || truth(b))),
                BinaryOp::Join | BinaryOp::Contains | BinaryOp::LetterOf => None,
            }
        }
        Expr::Not { a } => Some(bool_number(!truth(eval_numeric(a, env)?))),
        Expr::Math { kind, a } => {
            let a = eval_numeric(a, env)?;
            let value = match kind {
                MathOp::Abs => a.abs(),
                MathOp::Floor => a.floor(),
                MathOp::Ceiling => a.ceil(),
                MathOp::Round => a.round(),
                MathOp::Sqrt => a.sqrt(),
                MathOp::Sin => a.to_radians().sin(),
                MathOp::Cos => a.to_radians().cos(),
                MathOp::Tan => a.to_radians().tan(),
                MathOp::Asin => a.asin().to_degrees(),
                MathOp::Acos => a.acos().to_degrees(),
                MathOp::Atan => a.atan().to_degrees(),
                MathOp::Ln => a.ln(),
                MathOp::Log => a.log10(),
                MathOp::Exp => a.exp(),
                MathOp::Exp10 => 10.0_f64.powf(a),
            };
            Some(value)
        }
        Expr::Read { .. } | Expr::Clock { .. } | Expr::Length { .. } | Expr::ListLength { .. } => {
            None
        }
    }
}

fn text_number(value: &str) -> f64 {
    let value = value.trim();
    if value.is_empty() {
        0.0
    } else {
        value.parse().unwrap_or(0.0)
    }
}

fn truth(value: f64) -> bool {
    value != 0.0 && value.is_finite()
}

fn bool_number(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

fn scratch_mod(a: f64, b: f64) -> f64 {
    let value = a % b;
    if value != 0.0 && ((value < 0.0) != (b < 0.0)) {
        value + b
    } else {
        value
    }
}

fn function_bindings(project: &Project) -> HashMap<String, Env> {
    let mut calls: HashMap<String, Vec<Vec<Option<f64>>>> = HashMap::new();
    let empty = Env::new();
    collect_calls(project, &project.init, &empty, &mut calls, 0);
    collect_calls(project, &project.frame, &empty, &mut calls, 0);

    let mut result = HashMap::new();
    for (name, invocations) in calls {
        let Some(function) = project
            .functions
            .iter()
            .find(|function| function.name == name)
        else {
            continue;
        };
        let mut env = Env::new();
        for (index, param) in function.params.iter().enumerate() {
            let mut values = invocations
                .iter()
                .map(|args| args.get(index).copied().flatten());
            let first = values.next().flatten();
            let value = first.filter(|first| {
                values.all(|value| value.is_some_and(|value| (*first - value).abs() < 1e-9))
            });
            env.insert(param.clone(), value);
        }
        result.insert(name, env);
    }
    result
}

fn collect_calls(
    project: &Project,
    blocks: &[Block],
    env: &Env,
    calls: &mut HashMap<String, Vec<Vec<Option<f64>>>>,
    depth: usize,
) {
    if depth > MAX_CALL_DEPTH {
        return;
    }
    for block in blocks {
        match &block.stmt {
            Stmt::Call { function, args, .. } => {
                let values: Vec<Option<f64>> =
                    args.iter().map(|expr| eval_numeric(expr, env)).collect();
                calls
                    .entry(function.clone())
                    .or_default()
                    .push(values.clone());
                if depth < MAX_CALL_DEPTH
                    && let Some(function) =
                        project.functions.iter().find(|item| item.name == *function)
                {
                    let mut callee = Env::new();
                    for (index, param) in function.params.iter().enumerate() {
                        callee.insert(param.clone(), values.get(index).copied().flatten());
                    }
                    collect_calls(project, &function.body, &callee, calls, depth + 1);
                }
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                collect_calls(project, then, env, calls, depth);
                collect_calls(project, otherwise, env, calls, depth);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                collect_calls(project, body, env, calls, depth);
            }
            _ => {}
        }
    }
}

/// ブロックIDから木の中のブロックを探す。
pub fn find_block(project: &Project, id: BlockId) -> Option<&Block> {
    find_in_blocks(&project.init, id)
        .or_else(|| find_in_blocks(&project.frame, id))
        .or_else(|| {
            project
                .functions
                .iter()
                .find_map(|function| find_in_blocks(&function.body, id))
        })
}

fn find_in_blocks(blocks: &[Block], id: BlockId) -> Option<&Block> {
    for block in blocks {
        if block.id == id {
            return Some(block);
        }
        let found = match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => find_in_blocks(then, id).or_else(|| find_in_blocks(otherwise, id)),
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => find_in_blocks(body, id),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn find_block_mut(project: &mut Project, id: BlockId) -> Option<&mut Block> {
    if let Some(block) = find_in_blocks_mut(&mut project.init, id) {
        return Some(block);
    }
    if let Some(block) = find_in_blocks_mut(&mut project.frame, id) {
        return Some(block);
    }
    for function in &mut project.functions {
        if let Some(block) = find_in_blocks_mut(&mut function.body, id) {
            return Some(block);
        }
    }
    None
}

/// 編集できる場所にあるブロックだけを返す。ドラッグ中の走査を1回にまとめるため。
fn find_editable_block(project: &Project, id: BlockId) -> Option<&Block> {
    if let Some(block) = find_in_blocks(&project.init, id) {
        return Some(block);
    }
    if let Some(block) = find_in_blocks(&project.frame, id) {
        return Some(block);
    }
    project.functions.iter().find_map(|function| {
        (function.role == FunctionRole::User)
            .then(|| find_in_blocks(&function.body, id))
            .flatten()
    })
}

fn find_in_blocks_mut(blocks: &mut [Block], id: BlockId) -> Option<&mut Block> {
    for block in blocks {
        if block.id == id {
            return Some(block);
        }
        let found = match &mut block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => find_in_blocks_mut(then, id).or_else(|| find_in_blocks_mut(otherwise, id)),
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                find_in_blocks_mut(body, id)
            }
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// 1 個の引数を別の式と入れ替える差分。`apply` と `revert` は同じ操作になる。
pub struct BlockArgSwap {
    block: BlockId,
    param: usize,
    value: Option<Expr>,
}

impl BlockArgSwap {
    pub fn new(block: BlockId, param: usize, value: Option<Expr>) -> Self {
        Self {
            block,
            param,
            value,
        }
    }

    fn swap(&mut self, project: &mut Project) {
        let Some(block) = find_block_mut(project, self.block) else {
            return;
        };
        let Stmt::Builtin { builtin, args, .. } = &mut block.stmt else {
            return;
        };
        if self.param >= builtin.params().len() {
            return;
        }
        while args.len() <= self.param {
            args.push(None);
        }
        std::mem::swap(&mut args[self.param], &mut self.value);
    }
}

impl Edit for BlockArgSwap {
    fn apply(&mut self, project: &mut Project) {
        self.swap(project);
    }

    fn revert(&mut self, project: &mut Project) {
        self.swap(project);
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn push_edit(document: &mut Document, edit: BlockArgSwap, group: Option<u64>) {
    if let Some(group) = group {
        document.edit_grouped(group, edit);
    } else {
        document.edit(edit);
    }
}

fn push_numeric_arg(
    document: &mut Document,
    id: TrackId,
    param: usize,
    value: f64,
    group: Option<u64>,
    current: Option<Expr>,
) {
    if current.as_ref().is_some_and(|expr| !self_contained(expr)) {
        return;
    }
    let same = current
        .as_ref()
        .and_then(|expr| eval_numeric(expr, &Env::new()))
        .is_some_and(|current| (current - value).abs() < 1e-12);
    if same {
        return;
    }
    push_edit(
        document,
        BlockArgSwap::new(id.block, param, Some(Expr::Num { value })),
        group,
    );
}

fn push_text_arg(
    document: &mut Document,
    id: TrackId,
    param: usize,
    value: &str,
    current: Option<Expr>,
) {
    if current.as_ref().is_some_and(|expr| !self_contained(expr)) {
        return;
    }
    let same = matches!(&current, Some(Expr::Text { value: current }) if current == value);
    if same {
        return;
    }
    push_edit(
        document,
        BlockArgSwap::new(
            id.block,
            param,
            Some(Expr::Text {
                value: value.to_owned(),
            }),
        ),
        None,
    );
}

/// 範囲の開始と長さを書き込む。呼び出し側がグループを終える。
pub fn set_range(document: &mut Document, id: TrackId, start: f64, end: f64, group: Option<u64>) {
    let Some(block) = find_editable_block(document.project(), id.block) else {
        return;
    };
    let Stmt::Builtin { args, .. } = &block.stmt else {
        return;
    };
    let start_expr = arg(args, id.param).cloned();
    let length_expr = arg(args, id.param + 1).cloned();
    if start_expr
        .as_ref()
        .is_some_and(|expr| !self_contained(expr))
        || length_expr
            .as_ref()
            .is_some_and(|expr| !self_contained(expr))
    {
        return;
    }
    let length = (end - start).max(MIN_RANGE);
    push_numeric_arg(document, id, id.param, start, group, start_expr);
    push_numeric_arg(document, id, id.param + 1, length, group, length_expr);
}

/// 1 回の操作をまとめる履歴グループ。実行中だけ区別できればよい。
pub fn edit_group(id: TrackId, salt: u64) -> u64 {
    0x5eed_0000_0000_0000_u64
        ^ ((u64::from(id.block.0)) << 32)
        ^ (id.param as u64 & 0xffff)
        ^ salt.rotate_left(17)
}

fn builtin_at(project: &Project, id: TrackId) -> Option<(Builtin, &[Option<Expr>])> {
    let block = find_block(project, id.block)?;
    let Stmt::Builtin { builtin, args, .. } = &block.stmt else {
        return None;
    };
    if range_param(*builtin) != Some(id.param) {
        return None;
    }
    Some((*builtin, args))
}

fn numeric_param(builtin: Builtin, args: &[Option<Expr>], name: &str) -> Option<f64> {
    let index = builtin.param_index(name)?;
    let value = arg(args, index).and_then(|expr| eval_numeric(expr, &Env::new()));
    value.or_else(|| numeric_default(builtin, name))
}

fn numeric_default(builtin: Builtin, name: &str) -> Option<f64> {
    let param = builtin.params().iter().find(|param| param.name == name)?;
    match param.default {
        ez_core::builtin::DefaultValue::Num(value) => Some(value),
        _ => None,
    }
}

fn text_param(builtin: Builtin, args: &[Option<Expr>], name: &str) -> Option<String> {
    let index = builtin.param_index(name)?;
    if let Some(Expr::Text { value }) = arg(args, index) {
        return Some(value.clone());
    }
    let param = builtin.params().iter().find(|param| param.name == name)?;
    match param.default {
        ez_core::builtin::DefaultValue::Text(value) => Some(value.to_owned()),
        _ => None,
    }
}

/// 選択した範囲を持つイージングの引数。読めない値は標準ブロックの既定値で埋める。
pub fn easing_args(project: &Project, id: TrackId) -> Option<(Builtin, EasingArgs)> {
    let (builtin, args) = builtin_at(project, id)?;
    if !matches!(builtin, Builtin::Easing | Builtin::BatchEasing) {
        return None;
    }
    let kind = text_param(builtin, args, "kind")
        .as_deref()
        .and_then(EasingKind::from_name)
        .unwrap_or_default();
    Some((
        builtin,
        EasingArgs {
            kind,
            start: numeric_param(builtin, args, "start").unwrap_or(0.0),
            length: numeric_param(builtin, args, "length").unwrap_or(1.0),
            from: numeric_param(builtin, args, "from").unwrap_or(0.0),
            to: numeric_param(builtin, args, "to").unwrap_or(1.0),
            offset: numeric_param(builtin, args, "offset").unwrap_or(0.0),
            power: numeric_param(builtin, args, "power").unwrap_or(3.0),
            speed: numeric_param(builtin, args, "speed").unwrap_or(1.0),
        },
    ))
}

fn curve_field_name(field: CurveField) -> &'static str {
    match field {
        CurveField::Start => "start",
        CurveField::Length => "length",
        CurveField::From => "from",
        CurveField::To => "to",
        CurveField::Offset => "offset",
        CurveField::Power => "power",
        CurveField::Speed => "speed",
    }
}

/// 曲線の数値をブロックの引数へ写す。
pub fn set_curve_field(
    document: &mut Document,
    id: TrackId,
    field: CurveField,
    value: f64,
    group: Option<u64>,
) {
    let Some(block) = find_editable_block(document.project(), id.block) else {
        return;
    };
    let Stmt::Builtin { builtin, args, .. } = &block.stmt else {
        return;
    };
    if range_param(*builtin) != Some(id.param)
        || !matches!(builtin, Builtin::Easing | Builtin::BatchEasing)
    {
        return;
    }
    let Some(param) = builtin.param_index(curve_field_name(field)) else {
        return;
    };
    let current = arg(args, param).cloned();
    push_numeric_arg(document, id, param, value, group, current);
}

/// 曲線の種類をブロックの引数へ写す。
pub fn set_curve_kind(document: &mut Document, id: TrackId, kind: EasingKind) {
    let Some(block) = find_editable_block(document.project(), id.block) else {
        return;
    };
    let Stmt::Builtin { builtin, args, .. } = &block.stmt else {
        return;
    };
    if range_param(*builtin) != Some(id.param)
        || !matches!(builtin, Builtin::Easing | Builtin::BatchEasing)
    {
        return;
    }
    let Some(param) = builtin.param_index("kind") else {
        return;
    };
    let current = arg(args, param).cloned();
    push_text_arg(document, id, param, kind.as_str(), current);
}

#[cfg(test)]
mod tests {
    use ez_core::{Assign, Function, Output, Place};

    use super::*;
    use crate::{archive::Assets, document::empty_project};

    fn num(value: f64) -> Option<Expr> {
        Some(Expr::Num { value })
    }

    fn builtin_block(id: u32, builtin: Builtin, args: Vec<Option<Expr>>) -> Block {
        builtin_block_with_outputs(id, builtin, args, Vec::new())
    }

    fn builtin_block_with_outputs(
        id: u32,
        builtin: Builtin,
        args: Vec<Option<Expr>>,
        outputs: Vec<Output>,
    ) -> Block {
        Block {
            id: BlockId(id),
            stmt: Stmt::Builtin {
                builtin,
                args,
                outputs,
            },
        }
    }

    fn output_var(name: &str) -> Output {
        Output {
            to: Place {
                var: name.into(),
                index: None,
            },
            how: Assign::Set,
        }
    }

    fn read_var(name: &str) -> Option<Expr> {
        Some(Expr::Read {
            place: Place {
                var: name.into(),
                index: None,
            },
        })
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    fn easing_args_for_index(start: f64, length: f64) -> Vec<Option<Expr>> {
        vec![None, num(start), num(length)]
    }

    #[test]
    fn collects_nested_constant_ranges() {
        let mut project = empty_project();
        project.frame.push(Block {
            id: BlockId(1),
            stmt: Stmt::Repeat {
                times: Expr::Num { value: 2.0 },
                body: vec![builtin_block(
                    2,
                    Builtin::Easing,
                    vec![
                        None,
                        Some(Expr::Binary {
                            kind: BinaryOp::Add,
                            a: Box::new(Expr::Num { value: 1.0 }),
                            b: Box::new(Expr::Num { value: 1.0 }),
                        }),
                        num(3.0),
                    ],
                )],
            },
        });

        let rows = collect_time_ranges(&project);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id.block, BlockId(2));
        assert!(rows[0].has_range);
        assert!(rows[0].editable);
        close(rows[0].start, 2.0);
        close(rows[0].end, 5.0);
    }

    #[test]
    fn function_arguments_are_shown_but_not_edited() {
        let mut project = empty_project();
        project.functions.push(Function {
            name: "move".into(),
            params: vec!["at".into()],
            template: None,
            outputs: Vec::new(),
            locals: Vec::new(),
            body: vec![builtin_block(
                10,
                Builtin::Easing,
                vec![None, Some(Expr::Arg { name: "at".into() }), num(2.0)],
            )],
            role: FunctionRole::User,
        });
        project.frame.push(Block {
            id: BlockId(11),
            stmt: Stmt::Call {
                function: "move".into(),
                args: vec![Expr::Num { value: 4.0 }],
                outputs: Vec::<Output>::new(),
            },
        });

        let rows = collect_time_ranges(&project);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].has_range);
        assert!(!rows[0].editable);
        assert_eq!(rows[0].group.as_deref(), Some("move"));
        assert_eq!(rows[0].label, "InOut");
        close(rows[0].start, 4.0);
        close(rows[0].end, 6.0);
    }

    #[test]
    fn different_call_arguments_make_the_range_unknown() {
        let mut project = empty_project();
        project.functions.push(Function {
            name: "move".into(),
            params: vec!["at".into()],
            template: None,
            outputs: Vec::new(),
            locals: Vec::new(),
            body: vec![builtin_block(
                10,
                Builtin::Easing,
                vec![None, Some(Expr::Arg { name: "at".into() }), num(2.0)],
            )],
            role: FunctionRole::User,
        });
        for (id, at) in [(11, 2.0), (12, 5.0)] {
            project.frame.push(Block {
                id: BlockId(id),
                stmt: Stmt::Call {
                    function: "move".into(),
                    args: vec![Expr::Num { value: at }],
                    outputs: Vec::new(),
                },
            });
        }

        let rows = collect_time_ranges(&project);
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].has_range);
        assert!(rows[0].expression_range);
    }

    #[test]
    fn meaningful_output_variables_name_easing_rows() {
        let mut project = empty_project();
        project.frame.push(builtin_block_with_outputs(
            50,
            Builtin::Easing,
            easing_args_for_index(0.0, 1.0),
            vec![output_var("camera.x")],
        ));

        let rows = collect_time_ranges(&project);
        assert_eq!(rows[0].label, "camera.x");
    }

    #[test]
    fn temporary_output_rows_are_named_from_where_they_are_used() {
        let mut project = empty_project();
        project.frame.push(builtin_block_with_outputs(
            51,
            Builtin::Easing,
            easing_args_for_index(0.0, 1.0),
            vec![output_var("tmp.601")],
        ));
        let mut queue_args = vec![None, None, None, read_var("tmp.601")];
        queue_args.resize(Builtin::Queue.params().len(), None);
        project
            .frame
            .push(builtin_block(52, Builtin::Queue, queue_args));

        let rows = collect_time_ranges(&project);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "Queue size");
    }

    #[test]
    fn easing_kind_is_the_fallback_and_duplicates_are_numbered() {
        let mut project = empty_project();
        for id in [53, 54] {
            project.frame.push(builtin_block(
                id,
                Builtin::Easing,
                easing_args_for_index(0.0, 1.0),
            ));
        }

        let rows = collect_time_ranges(&project);
        assert_eq!(rows[0].label, "InOut 1");
        assert_eq!(rows[1].label, "InOut 2");
    }

    #[test]
    fn runtime_expressions_are_marked_as_expression_ranges() {
        let mut project = empty_project();
        let mut args = easing_args_for_index(0.0, 1.0);
        args[1] = read_var("start");
        project.frame.push(builtin_block(55, Builtin::Easing, args));

        let rows = collect_time_ranges(&project);
        assert!(!rows[0].has_range);
        assert!(rows[0].expression_range);
    }

    #[test]
    fn grouped_range_edits_undo_and_redo_together() {
        let mut project = empty_project();
        project.frame.push(builtin_block(
            20,
            Builtin::Easing,
            easing_args_for_index(0.0, 1.0),
        ));
        let mut document = Document::new(project, Assets::default(), None);
        let id = TrackId {
            block: BlockId(20),
            param: 1,
        };
        let group = edit_group(id, RANGE_GROUP_SALT);

        set_range(&mut document, id, 2.0, 4.0, Some(group));
        set_range(&mut document, id, 3.0, 5.0, Some(group));
        document.end_group();
        let rows = collect_time_ranges(document.project());
        close(rows[0].start, 3.0);
        close(rows[0].end, 5.0);

        assert!(document.undo());
        let rows = collect_time_ranges(document.project());
        close(rows[0].start, 0.0);
        close(rows[0].end, 1.0);
        assert!(document.redo());
        let rows = collect_time_ranges(document.project());
        close(rows[0].start, 3.0);
        close(rows[0].end, 5.0);
    }

    #[test]
    fn creating_a_range_is_one_undo_entry() {
        let mut project = empty_project();
        project
            .frame
            .push(builtin_block(29, Builtin::Shockwave, Vec::new()));
        assert!(collect_time_ranges(&project).is_empty());
        project
            .frame
            .push(builtin_block(30, Builtin::Easing, Vec::new()));
        let mut document = Document::new(project, Assets::default(), None);
        let id = TrackId {
            block: BlockId(30),
            param: 1,
        };
        let group = edit_group(id, RANGE_GROUP_SALT);

        set_range(&mut document, id, 6.0, 9.0, Some(group));
        document.end_group();
        assert!(document.can_undo());
        assert!(document.undo());
        assert!(!document.can_undo());

        let rows = collect_time_ranges(document.project());
        assert!(!rows[0].has_range);
    }

    #[test]
    fn ranges_for_selected_collects_the_same_output_only() {
        let mut project = empty_project();
        // 選んだもの。出力先は camera.x。
        project.frame.push(builtin_block_with_outputs(
            60,
            Builtin::Easing,
            easing_args_for_index(8.0, 2.0),
            vec![output_var("camera.x")],
        ));
        // 同じ出力先。開始が選んだものより前。
        project.frame.push(builtin_block_with_outputs(
            61,
            Builtin::Easing,
            easing_args_for_index(2.0, 4.0),
            vec![output_var("camera.x")],
        ));
        // 別の出力先。
        project.frame.push(builtin_block_with_outputs(
            62,
            Builtin::Easing,
            easing_args_for_index(4.0, 1.0),
            vec![output_var("camera.y")],
        ));
        // Batch Easing の出力先は配列名。同じ配列へ書くものとして集める。
        project.frame.push(builtin_block_with_outputs(
            63,
            Builtin::BatchEasing,
            vec![None, None, num(3.0), num(2.0)],
            vec![output_var("camera.x")],
        ));
        // 出力先が無いものは、選んだもの以外に集めない。
        project.frame.push(builtin_block(
            64,
            Builtin::Easing,
            easing_args_for_index(0.0, 1.0),
        ));

        let rows = collect_time_ranges(&project);
        let selected = TrackId {
            block: BlockId(60),
            param: 1,
        };
        let grouped = ranges_for_selected(&rows, selected);
        let ids: Vec<u32> = grouped.iter().map(|range| range.id.block.0).collect();
        assert_eq!(ids, vec![60, 61, 63]);
    }

    #[test]
    fn ranges_for_selected_is_empty_without_a_match() {
        let mut project = empty_project();
        project.frame.push(builtin_block_with_outputs(
            65,
            Builtin::Easing,
            easing_args_for_index(0.0, 1.0),
            vec![output_var("camera.x")],
        ));
        let rows = collect_time_ranges(&project);
        let missing = TrackId {
            block: BlockId(99),
            param: 1,
        };
        assert!(ranges_for_selected(&rows, missing).is_empty());
        // Shockwave は範囲の対象ではない。
        project.frame.push(builtin_block(
            66,
            Builtin::Shockwave,
            vec![None, num(1.0), num(2.0)],
        ));
        let rows = collect_time_ranges(&project);
        assert!(rows.iter().all(|range| range.id.block != BlockId(66)));
    }

    #[test]
    fn curve_field_edits_reach_the_builtin_argument() {
        let mut project = empty_project();
        project.frame.push(builtin_block(
            40,
            Builtin::Easing,
            easing_args_for_index(0.0, 1.0),
        ));
        let mut document = Document::new(project, Assets::default(), None);
        let id = TrackId {
            block: BlockId(40),
            param: 1,
        };
        set_curve_field(&mut document, id, CurveField::Power, 5.0, None);
        let (_, args) = easing_args(document.project(), id).unwrap();
        close(args.power, 5.0);
        assert!(document.undo());
        let (_, args) = easing_args(document.project(), id).unwrap();
        close(args.power, 3.0);
    }
}
