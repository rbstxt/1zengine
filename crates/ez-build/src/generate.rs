//! `.1z` のプロジェクトを、Scratch の文の列に変換する。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use ez_core::builtin::CAMERA_VARS;
use ez_core::{
    Assign, BinaryOp, Block, Builtin, Clock, Expr, Function, MathOp, Place, Project, Stmt,
};
use ez_file::EzFile;

use crate::ir::{
    ConstVal, DefInfo, SExpr, SStmt, const_binary, const_math, s_add, s_and, s_div, s_eq, s_gt,
    s_join, s_length, s_lt, s_math, s_mod, s_mul, s_not, s_or, s_sub,
};
use crate::shapes::ShapeNeeds;
use crate::{BuildError, BuildOptions};

pub const EFF_COLOR: usize = 0;
pub const EFF_BRIGHT: usize = 1;
pub const EFF_GHOST: usize = 2;
pub const EFF_FISHEYE: usize = 3;
type BatchScans = HashMap<String, Vec<(Option<f64>, Option<f64>)>>;
type VarScans = HashMap<String, VarScan>;

pub const EFF_NAMES: [&str; 7] = [
    "COLOR",
    "BRIGHTNESS",
    "GHOST",
    "FISHEYE",
    "WHIRL",
    "PIXELATE",
    "MOSAIC",
];

/// 位置と大きさの制限を外すための絵の名前の頭。
pub(crate) const SIZE_COSTUMES: &str = "size//";

/// 変換の結果。
pub struct BuiltProgram {
    pub defs: Vec<DefInfo>,
    pub flag_body: Vec<SStmt>,
    pub scalars: Vec<(String, String)>,
    pub lists: Vec<(String, String)>,
    pub costume_names_list: Option<(String, String)>,
    /// 書き出すときから中身を入れておくリスト。
    pub list_contents: HashMap<String, Vec<serde_json::Value>>,
    pub needs: ShapeNeeds,
    pub costume_exact: HashSet<String>,
    pub costume_prefixes: Vec<String>,
    pub costume_unknown: bool,
    pub queue_costumes: CostumeUse,
    pub hsva_costumes: CostumeUse,
    pub function_block_counts: BTreeMap<String, usize>,
    pub builtin_block_counts: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Ctx {
    pub func: Option<usize>,
    pub in_loop: usize,
    /// 共有にした標準ブロックの手続き引数を読めるようにする。
    pub proc_args: bool,
}

impl Ctx {
    fn top() -> Self {
        Self {
            func: None,
            in_loop: 0,
            proc_args: false,
        }
    }
    fn in_function(index: usize) -> Self {
        Self {
            func: Some(index),
            in_loop: 0,
            proc_args: false,
        }
    }
    fn loop_ctx(&self) -> Self {
        Self {
            func: self.func,
            in_loop: self.in_loop + 1,
            proc_args: self.proc_args,
        }
    }
}

/// ある種類のブロックが使うコスチュームの名前。
#[derive(Clone, Debug, Default)]
pub struct CostumeUse {
    exact: HashSet<String>,
    prefixes: Vec<String>,
    unknown: bool,
}

impl CostumeUse {
    pub fn contains(&self, name: &str) -> bool {
        self.unknown
            || self.exact.contains(name)
            || self.prefixes.iter().any(|prefix| name.starts_with(prefix))
    }
}

/// 効果の状態。`ez` は次に描くときに使う値、`emitted` は画面側に最後に出した定数値。
/// `synced` は、スプライトの効果が今 `ez` と同じであること。
/// `fx` は、Effect で変わる効果の今の値を読む式。値が読めなくなったらこれに切り替える。
#[derive(Clone, Debug)]
pub struct Track {
    pub ez: [Option<SExpr>; 7],
    pub emitted: [Option<f64>; 7],
    pub synced: [bool; 7],
    fx: Rc<[Option<SExpr>; 7]>,
}

impl Track {
    /// 共有の手続きの中。残す効果は呼び出し側がそろえてある。
    pub(crate) fn unknown() -> Self {
        Self {
            ez: std::array::from_fn(|_| None),
            emitted: [None; 7],
            synced: [true; 7],
            fx: Rc::new(std::array::from_fn(|_| None)),
        }
    }
    /// 効果 `i` は、Effect が一時変数に残した値を使う。
    pub(crate) fn use_effect_var(&mut self, i: usize) {
        self.ez[i] = self.fx[i].clone();
    }
    /// 効果 `i` の値が場所によって変わりうるときは、実行時の値を読む。
    fn forget(&mut self, i: usize) {
        if self.fx[i].is_some() {
            self.ez[i] = self.fx[i].clone();
        }
        self.emitted[i] = None;
    }
    /// 図形などが、効果 `i` を自分の値に書き換えたあと。
    pub(crate) fn overwritten(&mut self, range: std::ops::Range<usize>) {
        for i in range {
            self.emitted[i] = None;
            self.synced[i] = false;
        }
    }
    pub fn merge(a: &Track, b: &Track) -> Self {
        let mut out = a.clone();
        for i in 0..7 {
            if a.ez[i] != b.ez[i] {
                out.ez[i] = a.fx[i].clone();
            }
            if a.emitted[i] != b.emitted[i] {
                out.emitted[i] = None;
            }
            out.synced[i] = a.synced[i] && b.synced[i];
        }
        out
    }
}

/// `Effect` と `Cbg` が書き換える効果。関数の呼び出しの先は見ない。
fn scan_effect_writes(stmts: &[Block], eff: &mut [bool; 7]) {
    for block in stmts {
        match &block.stmt {
            Stmt::Builtin { builtin, .. } => match builtin {
                Builtin::Effect => eff.fill(true),
                Builtin::Cbg => {
                    eff[EFF_COLOR] = true;
                    eff[EFF_BRIGHT] = true;
                    eff[EFF_GHOST] = true;
                }
                _ => {}
            },
            Stmt::If {
                then, otherwise, ..
            } => {
                scan_effect_writes(then, eff);
                scan_effect_writes(otherwise, eff);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                scan_effect_writes(body, eff);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum GlobalPlan {
    Scalar {
        id: String,
        name: String,
    },
    Expanded {
        id_name: Vec<(String, String)>,
    },
    List {
        id: String,
        name: String,
        init_len: usize,
    },
}

#[derive(Clone, Debug)]
enum ParamPlan {
    Direct,
    Backing { id: String, name: String },
}

#[derive(Clone, Debug)]
enum LocalPlan {
    Scalar { id: String, name: String },
    List { id: String, name: String },
}

#[derive(Clone, Debug)]
struct FuncPlan {
    direct_params: Vec<String>,
    params: HashMap<String, ParamPlan>,
    locals: HashMap<String, LocalPlan>,
    outputs: HashMap<String, (String, String)>,
    outputs_always_set: HashSet<String>,
    effect_writes: [bool; 7],
    draw_writes: bool,
    global_writes: HashSet<String>,
}

#[derive(Clone, Debug)]
pub struct FlagSpec {
    pub expr: SExpr,
    pub konst: Option<bool>,
}

impl FlagSpec {
    pub fn konst(value: bool) -> Self {
        Self {
            expr: SExpr::Bool(value),
            konst: Some(value),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct EffectOverride {
    pub color: Option<SExpr>,
    pub brightness: Option<SExpr>,
    pub ghost: Option<SExpr>,
    pub fisheye: Option<SExpr>,
}

#[derive(Clone, Debug, Default)]
struct VarScan {
    dynamic: bool,
    max_const: usize,
    used: bool,
}

#[derive(Clone)]
struct RestoreScalar {
    source_id: String,
    source_name: String,
    backup_id: String,
    backup_name: String,
}

/// リストの ID と名前。
type ListName = (String, String);

/// 長さの変わらない配列は、全体の控えを毎フレーム書き戻す。
#[derive(Clone, Debug)]
struct RestoreCopy {
    source: ListName,
    backup: ListName,
    len: usize,
}

/// 毎フレーム書き戻す要素の総数の上限。超える配列は、変えた要素だけを控える。
const MAX_RESTORE_COPY: usize = 4096;

#[derive(Clone)]
struct RestoreList {
    source_id: String,
    source_name: String,
    dirty_index_id: String,
    dirty_index_name: String,
    dirty_value_id: String,
    dirty_value_name: String,
    dirty_flag_id: String,
    dirty_flag_name: String,
    len_id: String,
    len_name: String,
    length_changes: bool,
}

#[derive(Clone, Default)]
struct NeedFlow {
    need: HashSet<String>,
    written: HashSet<String>,
    terminated: bool,
}

pub struct Gen<'a> {
    pub file: &'a EzFile,
    pub errors: Vec<BuildError>,
    error_seen: HashSet<String>,
    block_context: Option<String>,
    pub warnings: Vec<String>,
    warn_seen: HashSet<String>,
    next_id: usize,
    used_names: HashSet<String>,
    pub scalars: Vec<(String, String)>,
    pub lists: Vec<(String, String)>,
    restore_scalars: Vec<RestoreScalar>,
    restore_lists: Vec<RestoreList>,
    restore_copies: Vec<RestoreCopy>,
    /// 長さが `init_len` から変わらない配列。
    pub(crate) fixed_lists: HashSet<String>,
    list_contents: HashMap<String, Vec<serde_json::Value>>,
    temps: HashMap<String, (String, String, bool)>,
    temp_lists: HashMap<String, (String, String)>,
    pub plans: HashMap<String, GlobalPlan>,
    pub(crate) extra_defs: Vec<DefInfo>,
    pub(crate) extra_def_base: usize,
    pub(crate) hsva_proc_defs: HashMap<String, usize>,
    pub(crate) builtin_proc_defs: HashMap<String, usize>,
    pub(crate) builtin_use_counts: HashMap<String, usize>,
    func_plans: Vec<FuncPlan>,
    func_by_name: HashMap<String, usize>,
    def_index_of_func: HashMap<usize, usize>,
    pub needs: ShapeNeeds,
    pub(crate) suppress_shape_needs: usize,
    costume_exact: HashSet<String>,
    costume_prefixes: Vec<String>,
    costume_unknown: bool,
    queue_costumes: CostumeUse,
    hsva_costumes: CostumeUse,
    integer_vars: HashSet<String>,
    function_block_counts: BTreeMap<String, usize>,
    pub(crate) builtin_block_counts: BTreeMap<String, usize>,
    music_sound: Option<String>,
    camera_unwritten: HashSet<String>,
    /// Effect で変わる効果の、今の値を持つ一時変数。
    fx: Rc<[Option<SExpr>; 7]>,
    use_camera_cache: bool,
}

pub fn const_eval(expr: &Expr) -> Option<ConstVal> {
    match expr {
        Expr::Num { value } => Some(ConstVal::Num(*value)),
        Expr::Text { value } => Some(ConstVal::Text(value.clone())),
        Expr::Bool { value } => Some(ConstVal::Bool(*value)),
        Expr::Binary { kind, a, b } => {
            let x = const_eval(a)?;
            let y = const_eval(b)?;
            Some(const_binary(*kind, &x, &y))
        }
        Expr::Not { a } => {
            let x = const_eval(a)?;
            Some(ConstVal::Bool(!x.to_bool()))
        }
        Expr::Math { kind, a } => {
            let x = const_eval(a)?;
            Some(const_math(*kind, &x))
        }
        Expr::Length { a } => {
            let x = const_eval(a)?;
            Some(ConstVal::Num(
                x.to_scratch_string().encode_utf16().count() as f64
            ))
        }
        _ => None,
    }
}

fn const_bool(expr: &Expr) -> Option<bool> {
    const_eval(expr).map(|v| v.to_bool())
}

/// 式の中の場所を集める。
fn places_in_expr(expr: &Expr, out: &mut Vec<Place>) {
    match expr {
        Expr::Read { place } => out.push(place.clone()),
        Expr::Binary { a, b, .. } => {
            places_in_expr(a, out);
            places_in_expr(b, out);
        }
        Expr::Not { a } => places_in_expr(a, out),
        Expr::Math { a, .. } => places_in_expr(a, out),
        Expr::Length { a } => places_in_expr(a, out),
        _ => {}
    }
    // 添字の中の式も見る。
    fn scan_place(place: &Place, out: &mut Vec<Place>) {
        if let Some(index) = &place.index {
            places_in_expr(index, out);
        }
    }
    if let Expr::Read { place } = expr {
        scan_place(place, out);
    }
}

fn places_in_stmts(stmts: &[Block], out: &mut Vec<Place>) {
    for block in stmts {
        match &block.stmt {
            Stmt::Assign { to, value, .. } => {
                out.push(to.clone());
                places_in_expr(value, out);
            }
            Stmt::Push { value, .. } => places_in_expr(value, out),
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                places_in_expr(cond, out);
                places_in_stmts(then, out);
                places_in_stmts(otherwise, out);
            }
            Stmt::Repeat { times, body } => {
                places_in_expr(times, out);
                places_in_stmts(body, out);
            }
            Stmt::RepeatUntil { cond, body } => {
                places_in_expr(cond, out);
                places_in_stmts(body, out);
            }
            Stmt::Call { args, outputs, .. } => {
                for arg in args {
                    places_in_expr(arg, out);
                }
                for output in outputs {
                    out.push(output.to.clone());
                }
            }
            Stmt::Builtin { args, outputs, .. } => {
                for arg in args.iter().flatten() {
                    places_in_expr(arg, out);
                }
                for output in outputs {
                    out.push(output.to.clone());
                }
            }
            _ => {}
        }
    }
}

fn call_targets(stmts: &[Block], out: &mut Vec<String>) {
    for block in stmts {
        match &block.stmt {
            Stmt::Call { function, .. } => out.push(function.clone()),
            Stmt::If {
                then, otherwise, ..
            } => {
                call_targets(then, out);
                call_targets(otherwise, out);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                call_targets(body, out);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ParamConstState {
    Value(ConstVal),
    Conflict,
}

fn const_to_expr(value: &ConstVal) -> Expr {
    match value {
        ConstVal::Num(n) => Expr::Num { value: *n },
        ConstVal::Text(text) => Expr::Text {
            value: text.clone(),
        },
        ConstVal::Bool(value) => Expr::Bool { value: *value },
    }
}

fn substitute_param_consts(expr: &Expr, consts: &HashMap<String, ConstVal>) -> Expr {
    match expr {
        Expr::Num { value } => Expr::Num { value: *value },
        Expr::Text { value } => Expr::Text {
            value: value.clone(),
        },
        Expr::Bool { value } => Expr::Bool { value: *value },
        Expr::Read { place } => Expr::Read {
            place: substitute_place_consts(place, consts),
        },
        Expr::Arg { name } => consts
            .get(name)
            .map(const_to_expr)
            .unwrap_or_else(|| Expr::Arg { name: name.clone() }),
        Expr::Clock { clock } => Expr::Clock { clock: *clock },
        Expr::Binary { kind, a, b } => Expr::Binary {
            kind: *kind,
            a: Box::new(substitute_param_consts(a, consts)),
            b: Box::new(substitute_param_consts(b, consts)),
        },
        Expr::Not { a } => Expr::Not {
            a: Box::new(substitute_param_consts(a, consts)),
        },
        Expr::Math { kind, a } => Expr::Math {
            kind: *kind,
            a: Box::new(substitute_param_consts(a, consts)),
        },
        Expr::Length { a } => Expr::Length {
            a: Box::new(substitute_param_consts(a, consts)),
        },
        Expr::ListLength { list } => Expr::ListLength { list: list.clone() },
    }
}

fn substitute_place_consts(place: &Place, consts: &HashMap<String, ConstVal>) -> Place {
    Place {
        var: place.var.clone(),
        index: place
            .index
            .as_ref()
            .map(|index| Box::new(substitute_param_consts(index, consts))),
    }
}

fn rewrite_stmts_param_consts(stmts: &mut Vec<Block>, consts: &HashMap<String, ConstVal>) {
    if consts.is_empty() {
        return;
    }
    for block in stmts.iter_mut() {
        match &mut block.stmt {
            Stmt::Assign { to, value, .. } => {
                *to = substitute_place_consts(to, consts);
                *value = substitute_param_consts(value, consts);
            }
            Stmt::Push { value, .. } => {
                *value = substitute_param_consts(value, consts);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                *cond = substitute_param_consts(cond, consts);
                rewrite_stmts_param_consts(then, consts);
                rewrite_stmts_param_consts(otherwise, consts);
            }
            Stmt::Repeat { times, body } => {
                *times = substitute_param_consts(times, consts);
                rewrite_stmts_param_consts(body, consts);
            }
            Stmt::RepeatUntil { cond, body } => {
                *cond = substitute_param_consts(cond, consts);
                rewrite_stmts_param_consts(body, consts);
            }
            Stmt::Call { args, outputs, .. } => {
                for arg in args {
                    *arg = substitute_param_consts(arg, consts);
                }
                for output in outputs {
                    output.to = substitute_place_consts(&output.to, consts);
                }
            }
            Stmt::Builtin { args, outputs, .. } => {
                for arg in args.iter_mut().flatten() {
                    *arg = substitute_param_consts(arg, consts);
                }
                for output in outputs {
                    output.to = substitute_place_consts(&output.to, consts);
                }
            }
            Stmt::Return | Stmt::Comment { .. } | Stmt::Clear { .. } => {}
        }
    }

    let mut rewritten = Vec::with_capacity(stmts.len());
    for mut block in std::mem::take(stmts) {
        if let Stmt::If {
            cond,
            then,
            otherwise,
        } = &mut block.stmt
            && let Some(value) = const_eval(cond)
        {
            let mut chosen = if value.to_bool() {
                std::mem::take(then)
            } else {
                std::mem::take(otherwise)
            };
            rewritten.append(&mut chosen);
            continue;
        }
        rewritten.push(block);
    }
    *stmts = rewritten;
}

fn collect_call_sites(
    stmts: &[Block],
    func: Option<usize>,
    out: &mut Vec<(Option<usize>, String, Vec<Expr>)>,
) {
    for block in stmts {
        match &block.stmt {
            Stmt::Call { function, args, .. } => {
                out.push((func, function.clone(), args.clone()));
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                collect_call_sites(then, func, out);
                collect_call_sites(otherwise, func, out);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                collect_call_sites(body, func, out);
            }
            _ => {}
        }
    }
}

fn collect_arg_calls(stmts: &[Block], func_name: &str, param_index: usize, out: &mut Vec<Expr>) {
    for block in stmts {
        match &block.stmt {
            Stmt::Call { function, args, .. } => {
                if function == func_name
                    && let Some(arg) = args.get(param_index)
                {
                    out.push(arg.clone());
                }
            }
            Stmt::If {
                cond: _,
                then,
                otherwise,
            } => {
                collect_arg_calls(then, func_name, param_index, out);
                collect_arg_calls(otherwise, func_name, param_index, out);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                collect_arg_calls(body, func_name, param_index, out);
            }
            _ => {}
        }
    }
}

fn num_is_integer(n: f64) -> bool {
    n.is_finite() && n.fract() == 0.0
}

fn expr_is_integer(expr: &Expr, integer_vars: &HashSet<String>) -> bool {
    match expr {
        Expr::Num { value } => num_is_integer(*value),
        Expr::Bool { .. } => true,
        Expr::Text { .. } => false,
        Expr::Read { place } => integer_vars.contains(&place.var),
        Expr::Arg { .. } => false,
        Expr::Clock { clock } => matches!(clock, Clock::Section | Clock::Lyric),
        Expr::Binary { kind, a, b } => match kind {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                expr_is_integer(a, integer_vars) && expr_is_integer(b, integer_vars)
            }
            BinaryOp::Mod => expr_is_integer(a, integer_vars) && expr_is_integer(b, integer_vars),
            BinaryOp::Lt
            | BinaryOp::Gt
            | BinaryOp::Eq
            | BinaryOp::And
            | BinaryOp::Or
            | BinaryOp::Contains => true,
            BinaryOp::Div | BinaryOp::Join | BinaryOp::LetterOf => false,
        },
        Expr::Not { .. } => true,
        Expr::Math { kind, a } => match kind {
            MathOp::Floor | MathOp::Ceiling | MathOp::Round => true,
            MathOp::Abs => expr_is_integer(a, integer_vars),
            _ => false,
        },
        Expr::Length { .. } | Expr::ListLength { .. } => true,
    }
}

/// 区間に fps の指定がないときの細かさ。2のべきなので切り捨てのほかに誤差が出ない。
const SMOOTH_FPS: f64 = (1u64 << 40) as f64;
/// どの拍よりもあと。範囲の最後を閉じる。
const END_OF_TIME: f64 = 1e9;

fn section_fps(section: &ez_core::Section) -> Option<f64> {
    section.fps.filter(|fps| fps.is_finite() && *fps > 0.0)
}

/// 出力ブロック数の目安。定数と変数は短い入力になるので数えない。
pub(crate) fn sexpr_block_count(expr: &SExpr) -> usize {
    match expr {
        SExpr::Num(_) | SExpr::Text(_) | SExpr::Bool(_) | SExpr::Var { .. } => 0,
        SExpr::Arg { .. } | SExpr::Timer | SExpr::ListLen { .. } => 1,
        SExpr::ListItem { index, .. } => 1 + sexpr_block_count(index),
        SExpr::ListContains { item, .. } => 1 + sexpr_block_count(item),
        SExpr::Binary { a, b, .. } => 1 + sexpr_block_count(a) + sexpr_block_count(b),
        SExpr::Not(a) | SExpr::Math { a, .. } | SExpr::Length(a) => 1 + sexpr_block_count(a),
    }
}

pub(crate) fn sstmt_block_count(stmt: &SStmt) -> usize {
    let exprs = |items: &[&SExpr]| items.iter().map(|e| sexpr_block_count(e)).sum::<usize>();
    match stmt {
        SStmt::SetVar { value, .. }
        | SStmt::SetEffect { value, .. }
        | SStmt::PointDir { dir: value }
        | SStmt::SetSize { size: value }
        | SStmt::SwitchCostume { costume: value }
        | SStmt::PlaySound { name: value }
        | SStmt::AddToList { item: value, .. } => 1 + sexpr_block_count(value),
        SStmt::Goto { x, y } => 1 + exprs(&[x, y]),
        SStmt::If { cond, then, els } => {
            1 + sexpr_block_count(cond)
                + then.iter().map(sstmt_block_count).sum::<usize>()
                + els.iter().map(sstmt_block_count).sum::<usize>()
        }
        SStmt::Repeat { times, body } => {
            1 + sexpr_block_count(times) + body.iter().map(sstmt_block_count).sum::<usize>()
        }
        SStmt::RepeatUntil { cond, body } => {
            1 + sexpr_block_count(cond) + body.iter().map(sstmt_block_count).sum::<usize>()
        }
        SStmt::Call { args, .. } => 1 + args.iter().map(sexpr_block_count).sum::<usize>(),
        SStmt::DeleteList { index, .. } => 1 + sexpr_block_count(index),
        SStmt::ReplaceList { index, item, .. } => {
            1 + sexpr_block_count(index) + sexpr_block_count(item)
        }
        SStmt::Stamp
        | SStmt::PenClear
        | SStmt::Hide
        | SStmt::ResetTimer
        | SStmt::ClearGfx
        | SStmt::Stop
        | SStmt::ClearList { .. } => 1,
    }
}

#[derive(Clone, Debug)]
enum Resolved {
    Var { id: String, name: String },
    List { id: String, name: String },
    Arg { name: String },
    Invalid,
}

fn block_context(block: &Block) -> String {
    let kind = match &block.stmt {
        Stmt::Assign { to, .. } => format!("assignment to {}", to.var),
        Stmt::Push { list, .. } => format!("append to {list}"),
        Stmt::Clear { list } => format!("clear {list}"),
        Stmt::If { .. } => "if".to_owned(),
        Stmt::Repeat { .. } => "repeat".to_owned(),
        Stmt::RepeatUntil { .. } => "repeat until".to_owned(),
        Stmt::Call { function, .. } => format!("function {function}"),
        Stmt::Builtin { builtin, .. } => builtin.label().to_owned(),
        Stmt::Return => "return".to_owned(),
        Stmt::Comment { .. } => "comment".to_owned(),
    };
    format!("Block {} ({kind})", block.id.0)
}

impl<'a> Gen<'a> {
    pub fn new(file: &'a EzFile) -> Self {
        Self {
            file,
            errors: Vec::new(),
            error_seen: HashSet::new(),
            block_context: None,
            warnings: Vec::new(),
            warn_seen: HashSet::new(),
            next_id: 0,
            used_names: HashSet::new(),
            scalars: Vec::new(),
            lists: Vec::new(),
            restore_scalars: Vec::new(),
            restore_lists: Vec::new(),
            temps: HashMap::new(),
            temp_lists: HashMap::new(),
            restore_copies: Vec::new(),
            fixed_lists: HashSet::new(),
            list_contents: HashMap::new(),
            plans: HashMap::new(),
            extra_defs: Vec::new(),
            extra_def_base: 0,
            hsva_proc_defs: HashMap::new(),
            builtin_proc_defs: HashMap::new(),
            builtin_use_counts: HashMap::new(),
            func_plans: Vec::new(),
            func_by_name: HashMap::new(),
            def_index_of_func: HashMap::new(),
            needs: ShapeNeeds::default(),
            suppress_shape_needs: 0,
            costume_exact: HashSet::new(),
            costume_prefixes: Vec::new(),
            costume_unknown: false,
            queue_costumes: CostumeUse::default(),
            hsva_costumes: CostumeUse::default(),
            integer_vars: HashSet::new(),
            function_block_counts: BTreeMap::new(),
            builtin_block_counts: BTreeMap::new(),
            music_sound: None,
            camera_unwritten: HashSet::new(),
            fx: Rc::new(std::array::from_fn(|_| None)),
            use_camera_cache: false,
        }
    }

    pub(crate) fn next_id(&mut self) -> String {
        let id = crate::ir::short_id(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn error(&mut self, message: impl Into<String>) {
        let message = self.with_block_context(message.into());
        if self.error_seen.insert(message.clone()) {
            self.errors.push(BuildError::new(message));
        }
    }

    pub fn warn(&mut self, message: impl Into<String>) {
        let message = self.with_block_context(message.into());
        if self.warn_seen.insert(message.clone()) {
            self.warnings.push(message);
        }
    }

    fn with_block_context(&self, message: String) -> String {
        match &self.block_context {
            Some(context) => format!("{context}: {message}"),
            None => message,
        }
    }

    fn unique_name(&mut self, desired: &str) -> String {
        if self.used_names.insert(desired.to_owned()) {
            return desired.to_owned();
        }
        let mut i = 1usize;
        loop {
            let candidate = format!("{desired}~{i}");
            if self.used_names.insert(candidate.clone()) {
                return candidate;
            }
            i += 1;
        }
    }

    fn alloc_scalar(&mut self, desired: &str) -> (String, String) {
        let name = self.unique_name(desired);
        let id = self.next_id();
        self.scalars.push((id.clone(), name.clone()));
        (id, name)
    }

    fn alloc_list(&mut self, desired: &str) -> (String, String) {
        let name = self.unique_name(desired);
        let id = self.next_id();
        self.lists.push((id.clone(), name.clone()));
        (id, name)
    }

    /// 共通の一時変数。名前は使い回す。
    pub fn temp(&mut self, key: &str, desired: &str, numeric: bool) -> SExpr {
        if let Some((id, name, _)) = self.temps.get(key) {
            return SExpr::var(id, name, numeric);
        }
        let (id, name) = self.alloc_scalar(desired);
        self.temps
            .insert(key.to_owned(), (id.clone(), name.clone(), numeric));
        SExpr::var(&id, &name, numeric)
    }

    pub fn temp_list_pub(&mut self, key: &str, desired: &str) -> (String, String) {
        self.temp_list(key, desired)
    }

    pub fn costume_names_list(&mut self) -> (String, String) {
        self.temp_list("costume_names", "~costume_names")
    }

    fn temp_list(&mut self, key: &str, desired: &str) -> (String, String) {
        if let Some(pair) = self.temp_lists.get(key) {
            return pair.clone();
        }
        let pair = self.alloc_list(desired);
        self.temp_lists.insert(key.to_owned(), pair.clone());
        pair
    }

    fn set_temp(&self, place: &SExpr, value: SExpr) -> SStmt {
        match place {
            SExpr::Var { id, name, .. } => SStmt::SetVar {
                id: id.clone(),
                name: name.clone(),
                value,
            },
            _ => SStmt::SetVar {
                id: String::new(),
                name: String::new(),
                value,
            },
        }
    }

    pub fn clock_temp_pub(&mut self, clock: Clock) -> SExpr {
        match clock {
            Clock::Beat => self.temp("clock_beat", "~beat", true),
            Clock::Seconds if self.has_fps() => self.temp("clock_sec", "~sec", true),
            Clock::Seconds => self.temp("clock_sec_raw", "~secraw", true),
            Clock::Section => self.temp("clock_section", "~section", true),
            Clock::Lyric => self.temp("clock_lyric", "~lyric", true),
        }
    }

    pub fn camera_var_pub(&self, name: &str) -> SExpr {
        let default = CAMERA_VARS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, d)| *d)
            .unwrap_or(0.0);
        if self.camera_unwritten.contains(name) {
            return SExpr::Num(default);
        }
        if let Some(GlobalPlan::Scalar { id, name: real }) = self.plans.get(name) {
            return SExpr::var(id, real, true);
        }
        SExpr::Num(default)
    }

    pub fn project(&self) -> &Project {
        &self.file.project
    }

    fn var_kind(&self, name: &str) -> Option<ez_core::VarKind> {
        self.project()
            .vars
            .iter()
            .find(|v| v.name == name)
            .map(|v| v.kind.clone())
    }

    fn is_shadowed(&self, func: Option<usize>, name: &str) -> bool {
        let Some(index) = func else {
            return false;
        };
        let Some(function) = self.project().functions.get(index) else {
            return false;
        };
        function.params.iter().any(|p| p == name)
            || function.locals.iter().any(|p| p == name)
            || function.outputs.iter().any(|p| p == name)
    }

    // ---------- 解析 ----------

    fn scan_context(
        &mut self,
        stmts: &[Block],
        func: Option<usize>,
        scans: &mut VarScans,
        batches: &mut BatchScans,
        needs_camera: &mut bool,
    ) {
        for block in stmts {
            let previous = self.block_context.replace(block_context(block));
            match &block.stmt {
                Stmt::Assign { to, value, .. } => {
                    self.scan_place(to, func, scans);
                    self.scan_expr(value, func, scans);
                }
                Stmt::Push { list, value } => {
                    self.scan_list_name(list, func, scans);
                    self.scan_expr(value, func, scans);
                }
                Stmt::Clear { list } => {
                    self.scan_list_name(list, func, scans);
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    self.scan_expr(cond, func, scans);
                    self.scan_context(then, func, scans, batches, needs_camera);
                    self.scan_context(otherwise, func, scans, batches, needs_camera);
                }
                Stmt::Repeat { times, body } => {
                    self.scan_expr(times, func, scans);
                    self.scan_context(body, func, scans, batches, needs_camera);
                }
                Stmt::RepeatUntil { cond, body } => {
                    self.scan_expr(cond, func, scans);
                    self.scan_context(body, func, scans, batches, needs_camera);
                }
                Stmt::Call { args, outputs, .. } => {
                    for arg in args {
                        self.scan_expr(arg, func, scans);
                    }
                    for output in outputs {
                        self.scan_place(&output.to, func, scans);
                    }
                }
                Stmt::Builtin {
                    builtin,
                    args,
                    outputs,
                } => {
                    if matches!(
                        builtin,
                        Builtin::Queue
                            | Builtin::HsvaQueue
                            | Builtin::Effect
                            | Builtin::Cbg
                            | Builtin::Line
                            | Builtin::Arc
                            | Builtin::Shape
                            | Builtin::Shockwave
                    ) {
                        *needs_camera = true;
                    }
                    for output in outputs {
                        self.scan_place(&output.to, func, scans);
                    }
                    if *builtin == Builtin::BatchEasing {
                        let arg_exprs = self.builtin_args(*builtin, args);
                        let count = const_eval(&arg_exprs[0]).map(|v| v.to_number());
                        let first = outputs.first().and_then(|o| match &o.to.index {
                            None => Some(1.0),
                            Some(index) => const_eval(index).map(|v| v.to_number()),
                        });
                        if let Some(first_output) = outputs.first() {
                            let base = first_output.to.var.clone();
                            if !self.is_shadowed(func, &base) {
                                batches.entry(base).or_default().push((count, first));
                            }
                        }
                    }
                    for arg in args.iter().flatten() {
                        self.scan_expr(arg, func, scans);
                    }
                }
                _ => {}
            }
            self.block_context = previous;
        }
    }

    fn scan_expr(&mut self, expr: &Expr, func: Option<usize>, scans: &mut VarScans) {
        match expr {
            Expr::Read { place } => self.scan_place(place, func, scans),
            Expr::Binary { a, b, .. } => {
                self.scan_expr(a, func, scans);
                self.scan_expr(b, func, scans);
            }
            Expr::Not { a } => self.scan_expr(a, func, scans),
            Expr::Math { a, .. } => self.scan_expr(a, func, scans),
            Expr::Length { a } => self.scan_expr(a, func, scans),
            Expr::ListLength { list } => {
                self.scan_list_name(list, func, scans);
            }
            _ => {}
        }
    }

    fn scan_place(&mut self, place: &Place, func: Option<usize>, scans: &mut VarScans) {
        // 添字の式の中の読み込みも記録する。
        if let Some(index) = &place.index {
            let mut inner = Vec::new();
            places_in_expr(index, &mut inner);
            for p in inner {
                self.scan_place(&p, func, scans);
            }
        }
        if self.is_shadowed(func, &place.var) {
            return;
        }
        let scan = scans.entry(place.var.clone()).or_default();
        scan.used = true;
        match self.var_kind(&place.var) {
            None => {
                if CAMERA_VARS.iter().any(|(n, _)| *n == place.var) {
                    scan.used = true;
                } else {
                    scan.dynamic = true;
                    self.error(format!("Variable is not declared: {}", place.var));
                }
            }
            Some(ez_core::VarKind::Scalar) => {
                if place.index.is_some() {
                    self.error(format!(
                        "A scalar variable cannot be indexed: {}",
                        place.var
                    ));
                }
            }
            Some(ez_core::VarKind::Array { .. }) => match &place.index {
                None => {
                    scan.dynamic = true;
                }
                Some(index) => match const_eval(index) {
                    Some(v) => {
                        scan.max_const = scan.max_const.max(v.to_number() as usize);
                    }
                    None => {
                        scan.dynamic = true;
                    }
                },
            },
            Some(ez_core::VarKind::List) => {
                if let Some(n) = place
                    .index
                    .as_ref()
                    .and_then(|idx| const_eval(idx))
                    .map(|v| v.to_number())
                    && n.fract() == 0.0
                    && n >= 1.0
                {
                    scan.max_const = scan.max_const.max(n as usize);
                }
            }
        }
    }

    fn scan_list_name(&mut self, name: &str, func: Option<usize>, scans: &mut VarScans) {
        if self.is_shadowed(func, name) {
            return;
        }
        let scan = scans.entry(name.to_owned()).or_default();
        scan.used = true;
        match self.var_kind(name) {
            Some(ez_core::VarKind::Array { .. }) => {
                scan.dynamic = true;
            }
            Some(ez_core::VarKind::List) | Some(ez_core::VarKind::Scalar) => {
                if matches!(self.var_kind(name), Some(ez_core::VarKind::Scalar)) {
                    self.error(format!(
                        "Variable that is not a list is used as a list: {name}"
                    ));
                }
            }
            None => {
                self.error(format!("Variable is not declared: {name}"));
            }
        }
    }

    fn expr_reads_var(expr: &Expr, name: &str) -> bool {
        let mut places = Vec::new();
        places_in_expr(expr, &mut places);
        places.iter().any(|place| place.var == name)
    }

    fn stmts_read_var(stmts: &[Block], name: &str) -> bool {
        let place_index_reads = |place: &Place, name: &str| {
            place
                .index
                .as_ref()
                .is_some_and(|index| Self::expr_reads_var(index, name))
        };
        stmts.iter().any(|block| match &block.stmt {
            Stmt::Assign { to, value, .. } => {
                place_index_reads(to, name) || Self::expr_reads_var(value, name)
            }
            Stmt::Push { value, .. } => Self::expr_reads_var(value, name),
            Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => false,
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                Self::expr_reads_var(cond, name)
                    || Self::stmts_read_var(then, name)
                    || Self::stmts_read_var(otherwise, name)
            }
            Stmt::Repeat { times, body } => {
                Self::expr_reads_var(times, name) || Self::stmts_read_var(body, name)
            }
            Stmt::RepeatUntil { cond, body } => {
                Self::expr_reads_var(cond, name) || Self::stmts_read_var(body, name)
            }
            Stmt::Call { args, outputs, .. } => {
                args.iter().any(|arg| Self::expr_reads_var(arg, name))
                    || outputs
                        .iter()
                        .any(|output| place_index_reads(&output.to, name))
            }
            Stmt::Builtin { args, outputs, .. } => {
                args.iter()
                    .flatten()
                    .any(|arg| Self::expr_reads_var(arg, name))
                    || outputs
                        .iter()
                        .any(|output| place_index_reads(&output.to, name))
            }
        })
    }

    fn stmts_have_return(stmts: &[Block]) -> bool {
        stmts.iter().any(|block| match &block.stmt {
            Stmt::Return => true,
            Stmt::If {
                then, otherwise, ..
            } => Self::stmts_have_return(then) || Self::stmts_have_return(otherwise),
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                Self::stmts_have_return(body)
            }
            _ => false,
        })
    }

    /// 途中で初期値を読まず、全部の道で `Set` が最後に残る出力なら、呼び出し時の0は要らない。
    fn output_always_overwritten(body: &[Block], name: &str) -> bool {
        fn apply(stmts: &[Block], name: &str, mut guaranteed: bool) -> bool {
            for block in stmts {
                match &block.stmt {
                    Stmt::Assign { to, how, .. } => {
                        if to.var == name && matches!(how, Assign::Set) {
                            guaranteed = true;
                        }
                    }
                    Stmt::Call { outputs, .. } | Stmt::Builtin { outputs, .. } => {
                        for output in outputs {
                            if output.to.var == name && matches!(output.how, Assign::Set) {
                                guaranteed = true;
                            }
                        }
                    }
                    Stmt::If {
                        then, otherwise, ..
                    } => {
                        let then_end = apply(then, name, guaranteed);
                        let else_end = apply(otherwise, name, guaranteed);
                        guaranteed = then_end && else_end;
                    }
                    Stmt::Repeat { .. } | Stmt::RepeatUntil { .. } => {
                        // 0回の道があるものとして残す。
                    }
                    _ => {}
                }
            }
            guaranteed
        }
        !Self::stmts_have_return(body)
            && !Self::stmts_read_var(body, name)
            && apply(body, name, false)
    }

    /// 関数の引数など、関数の中の名前の計画を作る。
    fn make_func_plans(&mut self, used: &HashSet<usize>) {
        let functions: Vec<Function> = self.project().functions.clone();
        let mut plans: Vec<FuncPlan> = Vec::with_capacity(functions.len());
        for (index, function) in functions.iter().enumerate() {
            let mut places = Vec::new();
            places_in_stmts(&function.body, &mut places);
            let mut written: HashSet<String> = HashSet::new();
            let mut indexed: HashSet<String> = HashSet::new();
            for place in &places {
                if place.index.is_some() {
                    indexed.insert(place.var.clone());
                }
            }
            // 書き込み先を集める。
            fn written_in(stmts: &[Block], out: &mut HashSet<String>) {
                for block in stmts {
                    match &block.stmt {
                        Stmt::Assign { to, .. } => {
                            out.insert(to.var.clone());
                        }
                        Stmt::Call { outputs, .. } => {
                            for o in outputs {
                                out.insert(o.to.var.clone());
                            }
                        }
                        Stmt::Builtin { outputs, .. } => {
                            for o in outputs {
                                out.insert(o.to.var.clone());
                            }
                        }
                        Stmt::If {
                            then, otherwise, ..
                        } => {
                            written_in(then, out);
                            written_in(otherwise, out);
                        }
                        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                            written_in(body, out);
                        }
                        _ => {}
                    }
                }
            }
            written_in(&function.body, &mut written);

            let mut params: HashMap<String, ParamPlan> = HashMap::new();
            let mut direct_params: Vec<String> = Vec::new();
            for param in &function.params {
                if indexed.contains(param) {
                    params.insert(
                        param.clone(),
                        ParamPlan::Backing {
                            id: String::new(),
                            name: String::new(),
                        },
                    );
                    continue;
                }
                if written.contains(param) {
                    let (id, name) = if used.contains(&index) {
                        self.alloc_scalar(&format!("~{}:{}", index, param))
                    } else {
                        (String::new(), String::new())
                    };
                    params.insert(param.clone(), ParamPlan::Backing { id, name });
                } else {
                    params.insert(param.clone(), ParamPlan::Direct);
                    direct_params.push(param.clone());
                }
            }
            let mut locals: HashMap<String, LocalPlan> = HashMap::new();
            for local in &function.locals {
                if indexed.contains(local) {
                    let (id, name) = if used.contains(&index) {
                        self.alloc_list(&format!("~{}:{}", index, local))
                    } else {
                        (String::new(), String::new())
                    };
                    locals.insert(local.clone(), LocalPlan::List { id, name });
                } else {
                    let (id, name) = if used.contains(&index) {
                        self.alloc_scalar(&format!("~{}:{}", index, local))
                    } else {
                        (String::new(), String::new())
                    };
                    locals.insert(local.clone(), LocalPlan::Scalar { id, name });
                }
            }
            let mut outputs: HashMap<String, (String, String)> = HashMap::new();
            for output in &function.outputs {
                let (id, name) = if used.contains(&index) {
                    self.alloc_scalar(&format!("~{}:{}", index, output))
                } else {
                    (String::new(), String::new())
                };
                outputs.insert(output.clone(), (id, name));
            }
            let outputs_always_set = function
                .outputs
                .iter()
                .filter(|output| Self::output_always_overwritten(&function.body, output))
                .cloned()
                .collect();
            plans.push(FuncPlan {
                direct_params,
                params,
                locals,
                outputs,
                outputs_always_set,
                effect_writes: [false; 7],
                draw_writes: false,
                global_writes: HashSet::new(),
            });
        }
        self.func_plans = plans;
    }

    /// 関数の要約 (効果の書き込みと全体変数への書き込み) を固定点まで伸ばす。
    fn summarize_functions(&mut self) {
        let functions: Vec<Function> = self.project().functions.clone();
        let mut effect_direct: Vec<[bool; 7]> = Vec::new();
        let mut draw_direct: Vec<bool> = Vec::new();
        let mut global_direct: Vec<HashSet<String>> = Vec::new();
        let mut calls_of: Vec<Vec<String>> = Vec::new();
        for function in &functions {
            let mut eff = [false; 7];
            scan_effect_writes(&function.body, &mut eff);
            effect_direct.push(eff);

            let mut draw = false;
            fn scan_draw(stmts: &[Block], draw: &mut bool) {
                for block in stmts {
                    match &block.stmt {
                        Stmt::Builtin { builtin, .. } => {
                            if matches!(
                                builtin,
                                Builtin::Queue
                                    | Builtin::HsvaQueue
                                    | Builtin::Line
                                    | Builtin::Arc
                                    | Builtin::Shape
                                    | Builtin::Shockwave
                            ) {
                                *draw = true;
                            }
                        }
                        Stmt::If {
                            then, otherwise, ..
                        } => {
                            scan_draw(then, draw);
                            scan_draw(otherwise, draw);
                        }
                        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                            scan_draw(body, draw);
                        }
                        _ => {}
                    }
                }
            }
            scan_draw(&function.body, &mut draw);
            draw_direct.push(draw);

            let mut places = Vec::new();
            places_in_stmts(&function.body, &mut places);
            // 書き込み先だけを全体変数として集める。
            let mut writes: HashSet<String> = HashSet::new();
            fn writes_in(stmts: &[Block], out: &mut HashSet<String>) {
                for block in stmts {
                    match &block.stmt {
                        Stmt::Assign { to, .. } => {
                            out.insert(to.var.clone());
                        }
                        Stmt::Push { list, .. } => {
                            out.insert(list.clone());
                        }
                        Stmt::Clear { list } => {
                            out.insert(list.clone());
                        }
                        Stmt::Call { outputs, .. } => {
                            for o in outputs {
                                out.insert(o.to.var.clone());
                            }
                        }
                        Stmt::Builtin { outputs, .. } => {
                            for o in outputs {
                                out.insert(o.to.var.clone());
                            }
                        }
                        Stmt::If {
                            then, otherwise, ..
                        } => {
                            writes_in(then, out);
                            writes_in(otherwise, out);
                        }
                        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                            writes_in(body, out);
                        }
                        _ => {}
                    }
                }
            }
            writes_in(&function.body, &mut writes);
            let mut globals = HashSet::new();
            for name in writes {
                if !function.params.contains(&name)
                    && !function.locals.contains(&name)
                    && !function.outputs.contains(&name)
                {
                    globals.insert(name);
                }
            }
            global_direct.push(globals);
            let mut calls = Vec::new();
            call_targets(&function.body, &mut calls);
            calls_of.push(calls);
        }
        // 固定点。
        loop {
            let mut changed = false;
            for i in 0..functions.len() {
                let mut eff = effect_direct[i];
                let mut draw = draw_direct[i];
                let mut globals = global_direct[i].clone();
                for callee_name in &calls_of[i] {
                    if let Some(&callee) = self.func_by_name.get(callee_name) {
                        let plan = &self.func_plans[callee];
                        for k in 0..7 {
                            if plan.effect_writes[k] {
                                eff[k] = true;
                            }
                        }
                        draw |= plan.draw_writes;
                        for name in &plan.global_writes {
                            globals.insert(name.clone());
                        }
                    }
                }
                if eff != self.func_plans[i].effect_writes
                    || draw != self.func_plans[i].draw_writes
                    || globals != self.func_plans[i].global_writes
                {
                    self.func_plans[i].effect_writes = eff;
                    self.func_plans[i].draw_writes = draw;
                    self.func_plans[i].global_writes = globals;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn writes_of_top(&mut self, stmts: &[Block], func: Option<usize>) -> HashSet<String> {
        let mut writes: HashSet<String> = HashSet::new();
        fn collect(stmts: &[Block], out: &mut HashSet<String>) {
            for block in stmts {
                match &block.stmt {
                    Stmt::Assign { to, .. } => {
                        out.insert(to.var.clone());
                    }
                    Stmt::Push { list, .. } | Stmt::Clear { list } => {
                        out.insert(list.clone());
                    }
                    Stmt::Call { outputs, .. } => {
                        for o in outputs {
                            out.insert(o.to.var.clone());
                        }
                    }
                    Stmt::Builtin { outputs, .. } => {
                        for o in outputs {
                            out.insert(o.to.var.clone());
                        }
                    }
                    Stmt::If {
                        then, otherwise, ..
                    } => {
                        collect(then, out);
                        collect(otherwise, out);
                    }
                    Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                        collect(body, out);
                    }
                    _ => {}
                }
            }
        }
        collect(stmts, &mut writes);
        let mut calls = Vec::new();
        call_targets(stmts, &mut calls);
        let mut out: HashSet<String> = HashSet::new();
        for name in writes {
            if !self.is_shadowed(func, &name) {
                out.insert(name);
            }
        }
        for callee_name in calls {
            if let Some(&callee) = self.func_by_name.get(&callee_name) {
                for name in &self.func_plans[callee].global_writes {
                    out.insert(name.clone());
                }
            }
        }
        out
    }

    pub fn builtin_args(&self, builtin: Builtin, args: &[Option<Expr>]) -> Vec<Expr> {
        let mut out = Vec::new();
        for (i, param) in builtin.params().iter().enumerate() {
            match args.get(i).cloned().flatten() {
                Some(expr) => out.push(expr),
                None => out.push(if builtin == Builtin::Shockwave && param.name == "length" {
                    Expr::Num {
                        value: ez_core::builtin::shockwave_default_length(
                            self.project().timeline.bpm,
                        ),
                    }
                } else {
                    match param.default {
                        ez_core::builtin::DefaultValue::Num(n) => Expr::Num { value: n },
                        ez_core::builtin::DefaultValue::Text(s) => Expr::Text {
                            value: s.to_owned(),
                        },
                        ez_core::builtin::DefaultValue::Flag(b) => Expr::Bool { value: b },
                    }
                }),
            }
        }
        if args.len() > builtin.params().len() {
            // 生成側で件数違いを報告する。
            out.push(Expr::Text {
                value: String::new(),
            });
        }
        out
    }

    pub fn flag_spec_pub(&mut self, expr: &Expr, ctx: &Ctx) -> FlagSpec {
        FlagSpec {
            konst: const_bool(expr),
            expr: self.lower_ez(expr, ctx),
        }
    }

    /// 全体の入口。
    pub fn run(mut self, options: &BuildOptions) -> Result<BuiltProgram, Vec<BuildError>> {
        let mut project = self.project().clone();
        if !project.timeline.bpm.is_finite() || project.timeline.bpm <= 0.0 {
            self.error("The timeline BPM is invalid");
        }
        if !project.stage.fps.is_finite() || project.stage.fps <= 0.0 {
            self.error("The frame rate is invalid");
        }
        if project.stage.width != 480 || project.stage.height != 360 {
            self.warn(
                "The stage size is not 480x360, so output is adjusted to Scratch coordinates",
            );
        }
        // 関数名の写像。
        for (i, function) in project.functions.iter().enumerate() {
            if self.func_by_name.insert(function.name.clone(), i).is_some() {
                self.error(format!("Duplicate function name: {}", function.name));
            }
        }
        // 変数名の重複。
        {
            let mut seen: HashSet<&str> = HashSet::new();
            for var in &project.vars {
                if !seen.insert(var.name.as_str()) {
                    self.error(format!("Duplicate variable name: {}", var.name));
                }
            }
        }
        // 呼び出しグラフと再帰の検査。
        let mut graph: Vec<Vec<usize>> = Vec::new();
        for function in &project.functions {
            let mut targets = Vec::new();
            call_targets(&function.body, &mut targets);
            let mut resolved = Vec::new();
            for name in targets {
                if let Some(&idx) = self.func_by_name.get(&name) {
                    resolved.push(idx);
                }
            }
            graph.push(resolved);
        }
        {
            // 深さ優先で循環を探す。
            fn visit(
                node: usize,
                graph: &[Vec<usize>],
                state: &mut [u8],
                stack: &mut Vec<usize>,
                found: &mut Option<usize>,
            ) {
                if *found == Some(node) {
                    return;
                }
                state[node] = 1;
                stack.push(node);
                for &next in &graph[node] {
                    if state[next] == 1 {
                        *found = Some(next);
                        return;
                    }
                    if state[next] == 0 {
                        visit(next, graph, state, stack, found);
                        if found.is_some() {
                            return;
                        }
                    }
                }
                stack.pop();
                state[node] = 2;
            }
            let mut state = vec![0u8; graph.len()];
            let mut stack = Vec::new();
            let mut found = None;
            for i in 0..graph.len() {
                if state[i] == 0 {
                    visit(i, &graph, &mut state, &mut stack, &mut found);
                }
                if found.is_some() {
                    break;
                }
            }
            if let Some(idx) = found {
                self.error(format!(
                    "Recursive functions are not supported: {}",
                    project.functions[idx].name
                ));
            }
        }
        // 到達できる関数。
        let mut used_funcs: HashSet<usize> = HashSet::new();
        {
            let mut queue: Vec<usize> = Vec::new();
            let mut seed = |stmts: &[Block]| {
                let mut names = Vec::new();
                call_targets(stmts, &mut names);
                for name in names {
                    if let Some(&idx) = self.func_by_name.get(&name) {
                        queue.push(idx);
                    }
                }
            };
            seed(&project.init);
            seed(&project.frame);
            while let Some(idx) = queue.pop() {
                if used_funcs.insert(idx) {
                    let mut names = Vec::new();
                    call_targets(&project.functions[idx].body, &mut names);
                    for name in names {
                        if let Some(&next) = self.func_by_name.get(&name) {
                            queue.push(next);
                        }
                    }
                }
            }
            let unused = project.functions.len() - used_funcs.len();
            if unused > 0 {
                self.warn(format!("Removed {unused} unused functions"));
            }
        }

        self.make_func_plans(&used_funcs);
        let param_consts = self.evaluate_param_consts(&project, &used_funcs);
        self.rewrite_param_consts(&mut project, &param_consts);
        self.summarize_functions();
        {
            let mut camera_writes = self.writes_of_top(&project.init.clone(), None);
            camera_writes.extend(self.writes_of_top(&project.frame.clone(), None));
            for (name, _) in CAMERA_VARS {
                if !camera_writes.contains(*name) {
                    self.camera_unwritten.insert((*name).to_owned());
                }
            }
        }

        // 全体変数の走査。
        let mut scans: VarScans = HashMap::new();
        let mut batches: BatchScans = HashMap::new();
        let mut needs_camera = false;
        self.scan_context(
            &project.init,
            None,
            &mut scans,
            &mut batches,
            &mut needs_camera,
        );
        self.scan_context(
            &project.frame,
            None,
            &mut scans,
            &mut batches,
            &mut needs_camera,
        );
        for &idx in &used_funcs {
            let body = project.functions[idx].body.clone();
            self.scan_context(
                &body,
                Some(idx),
                &mut scans,
                &mut batches,
                &mut needs_camera,
            );
        }

        // 計画を作って変数を割り当てる。
        let mut resized = self.length_changes(&project.init);
        resized.extend(self.length_changes(&project.frame));
        for var in &project.vars {
            let scan = scans.get(&var.name).cloned().unwrap_or_default();
            let is_camera = CAMERA_VARS.iter().any(|(n, _)| *n == var.name);
            if !scan.used && !(needs_camera && is_camera) {
                continue;
            }
            match &var.kind {
                ez_core::VarKind::Scalar => {
                    let (id, name) = self.alloc_scalar(&var.name);
                    self.plans
                        .insert(var.name.clone(), GlobalPlan::Scalar { id, name });
                }
                ez_core::VarKind::Array { len } => {
                    let batch_list = batches.get(&var.name).cloned().unwrap_or_default();
                    let batch_unrollable = !batch_list.is_empty()
                        && batch_list.iter().all(|(count, first)| {
                            matches!((count, first), (Some(c), Some(f))
                                if *c >= 0.0
                                && c.fract() == 0.0
                                && *c <= 64.0
                                && f.fract() == 0.0
                                && *f >= 1.0
                                && (*f as usize) + (*c as usize) <= *len + 1)
                        });
                    let dynamic = scan.dynamic || (!batch_list.is_empty() && !batch_unrollable);
                    if dynamic {
                        let init_len = (*len).max(scan.max_const);
                        let (id, name) = self.alloc_list(&var.name);
                        // Batch Easing は足りない長さを足すので、はみ出さないと分かるときだけ。
                        let stays = batch_list.iter().all(|(count, first)| {
                            matches!((count, first), (Some(c), Some(f))
                                if *f >= 1.0 && f.floor() + c.ceil() <= init_len as f64 + 1.0)
                        });
                        if stays && !resized.contains(&var.name) {
                            self.fixed_lists.insert(var.name.clone());
                        }
                        self.plans
                            .insert(var.name.clone(), GlobalPlan::List { id, name, init_len });
                    } else {
                        let mut elems = Vec::new();
                        for i in 1..=*len {
                            elems.push(self.alloc_scalar(&format!("{}[{}]", var.name, i)));
                        }
                        self.plans
                            .insert(var.name.clone(), GlobalPlan::Expanded { id_name: elems });
                    }
                }
                ez_core::VarKind::List => {
                    let (id, name) = self.alloc_list(&var.name);
                    self.plans.insert(
                        var.name.clone(),
                        GlobalPlan::List {
                            id,
                            name,
                            init_len: 0,
                        },
                    );
                }
            }
        }
        // 自動で作るカメラ変数。
        if needs_camera {
            for (name, _) in CAMERA_VARS {
                if !self.plans.contains_key(*name) && self.var_kind(name).is_none() {
                    // 参照されていたか、描画があるときだけ作る。
                    let referenced = scans.get(*name).is_some_and(|s| s.used);
                    if referenced {
                        let (id, real) = self.alloc_scalar(name);
                        self.plans
                            .insert(name.to_string(), GlobalPlan::Scalar { id, name: real });
                    }
                }
            }
        }
        self.use_camera_cache = needs_camera
            && ["camera.direction", "shake.direction"].iter().any(|name| {
                !self.camera_unwritten.contains(*name)
                    && matches!(self.plans.get(*name), Some(GlobalPlan::Scalar { .. }))
            });

        // フレームで読む変数が代入されているか。
        {
            let init_writes = self.writes_of_top(&project.init.clone(), None);
            let frame_writes = self.writes_of_top(&project.frame.clone(), None);
            let mut reads: BTreeMap<String, String> = BTreeMap::new();
            let mut read_contexts: Vec<(Vec<Block>, Option<usize>)> =
                vec![(project.frame.clone(), None)];
            let mut reachable: HashSet<usize> = HashSet::new();
            let mut names = Vec::new();
            call_targets(&project.frame, &mut names);
            let mut queue: Vec<usize> = names
                .iter()
                .filter_map(|n| self.func_by_name.get(n).copied())
                .collect();
            while let Some(idx) = queue.pop() {
                if reachable.insert(idx) {
                    read_contexts.push((project.functions[idx].body.clone(), Some(idx)));
                    let mut next = Vec::new();
                    call_targets(&project.functions[idx].body, &mut next);
                    for n in next {
                        if let Some(&next_idx) = self.func_by_name.get(&n) {
                            queue.push(next_idx);
                        }
                    }
                }
            }
            for (stmts, func) in &read_contexts {
                Self::collect_reads(stmts, *func, &self, &mut reads);
            }
            for (name, context) in reads {
                if CAMERA_VARS.iter().any(|(n, _)| *n == name) {
                    continue;
                }
                if !init_writes.contains(&name) && !frame_writes.contains(&name) {
                    self.error(format!(
                        "{context}: variable '{name}' is read before it is assigned"
                    ));
                }
            }
        }

        self.prepare_restore();
        self.compute_integer_vars();
        self.count_shared_builtin_uses(&project, &used_funcs);

        // 定義を作る。
        let mut defs: Vec<DefInfo> = Vec::new();
        defs.push(DefInfo {
            proccode: "init".to_owned(),
            direct_params: Vec::new(),
            arg_ids: Vec::new(),
            warp: true,
            body: Vec::new(),
        });
        defs.push(DefInfo {
            proccode: "frame".to_owned(),
            direct_params: Vec::new(),
            arg_ids: Vec::new(),
            warp: true,
            body: Vec::new(),
        });
        let mut func_order: Vec<usize> = used_funcs.iter().copied().collect();
        func_order.sort_unstable();
        for &idx in &func_order {
            let function = &project.functions[idx];
            let plan = self.func_plans[idx].clone();
            let sanitized: String = function
                .name
                .chars()
                .map(|c| if c == '%' { '_' } else { c })
                .collect();
            let base = if sanitized.is_empty() {
                format!("func{idx}")
            } else {
                format!("f{idx}:{sanitized}")
            };
            let placeholders: Vec<&str> = plan.direct_params.iter().map(|_| "%s").collect();
            let proccode = if placeholders.is_empty() {
                base
            } else {
                format!("{} {}", base, placeholders.join(" "))
            };
            let mut arg_ids = Vec::new();
            for _ in &plan.direct_params {
                arg_ids.push(self.next_id());
            }
            self.def_index_of_func.insert(idx, defs.len());
            defs.push(DefInfo {
                proccode,
                direct_params: plan.direct_params.clone(),
                arg_ids,
                warp: true,
                body: Vec::new(),
            });
        }

        // 音楽を確認する。
        if let Some(m_idx) = project.timeline.music {
            match project.sounds.get(m_idx) {
                Some(sound) => {
                    self.music_sound = Some(sound.name.clone());
                }
                None => {
                    self.error("The timeline music index is out of range");
                }
            }
        }

        self.extra_def_base = defs.len();
        self.prepare_effect_vars(&project, &func_order);

        // 本体を生成する。
        let init_body = {
            let mut stmts = self.effect_var_resets();
            let mut track = self.entry_track(false);
            let ctx = Ctx::top();
            let body = self.gen_stmts(&project.init.clone(), &ctx, &mut track);
            stmts.extend(body);
            // 控え取りは画面を更新しない定義の中で行い、旗の本体でフレームを待たせない。
            stmts.extend(self.restore_snapshot_stmts());
            stmts
        };
        let frame_body = {
            let mut stmts = self.effect_var_resets();
            let mut track = self.entry_track(false);
            let ctx = Ctx::top();
            let body = self.gen_stmts(&project.frame.clone(), &ctx, &mut track);
            stmts.extend(body);
            stmts
        };
        for &idx in &func_order {
            let body_blocks = project.functions[idx].body.clone();
            let ctx = Ctx::in_function(idx);
            let mut track = self.entry_track(true);
            let body = self.gen_stmts(&body_blocks, &ctx, &mut track);
            let def_idx = self.def_index_of_func[&idx];
            self.function_block_counts.insert(
                project.functions[idx].name.clone(),
                body.iter().map(sstmt_block_count).sum(),
            );
            defs[def_idx].body = body;
        }

        // 先頭の準備は、本体がどの時計を読むかが決まってから作る。
        for (index, name, prologue, body) in [
            (1, "frame", self.frame_prologue(), frame_body),
            (0, "init", self.init_prologue(), init_body),
        ] {
            let mut stmts = prologue;
            stmts.extend(body);
            self.function_block_counts
                .insert(name.to_owned(), stmts.iter().map(sstmt_block_count).sum());
            defs[index].body = stmts;
        }

        let mut flag_body = self.gen_flag_body(options);
        let _ = options;
        if !self.errors.is_empty() {
            return Err(std::mem::take(&mut self.errors));
        }
        defs.extend(std::mem::take(&mut self.extra_defs));
        let mut scalars = std::mem::take(&mut self.scalars);
        let mut lists = std::mem::take(&mut self.lists);
        crate::minimize::minimize(
            &mut defs,
            &mut flag_body,
            &mut crate::minimize::Names {
                next_id: &mut || self.next_id(),
                scalars: &mut scalars,
                lists: &mut lists,
            },
        );
        Ok(BuiltProgram {
            defs,
            flag_body,
            scalars,
            lists,
            costume_names_list: self.temp_lists.get("costume_names").cloned(),
            list_contents: std::mem::take(&mut self.list_contents),
            needs: std::mem::take(&mut self.needs),
            costume_exact: std::mem::take(&mut self.costume_exact),
            costume_prefixes: std::mem::take(&mut self.costume_prefixes),
            costume_unknown: self.costume_unknown,
            queue_costumes: std::mem::take(&mut self.queue_costumes),
            hsva_costumes: std::mem::take(&mut self.hsva_costumes),
            function_block_counts: std::mem::take(&mut self.function_block_counts),
            builtin_block_counts: std::mem::take(&mut self.builtin_block_counts),
            warnings: std::mem::take(&mut self.warnings),
        })
    }

    fn collect_reads(
        stmts: &[Block],
        func: Option<usize>,
        g: &Gen<'_>,
        out: &mut BTreeMap<String, String>,
    ) {
        fn note(out: &mut BTreeMap<String, String>, name: &str, context: &str) {
            out.entry(name.to_owned())
                .or_insert_with(|| context.to_owned());
        }
        fn read_place(
            place: &Place,
            func: Option<usize>,
            g: &Gen<'_>,
            out: &mut BTreeMap<String, String>,
            context: &str,
        ) {
            if !g.is_shadowed(func, &place.var) {
                note(out, &place.var, context);
            }
            if let Some(index) = &place.index {
                let mut places = Vec::new();
                places_in_expr(index, &mut places);
                for p in places {
                    read_place(&p, func, g, out, context);
                }
            }
        }
        fn walk_expr(
            expr: &Expr,
            func: Option<usize>,
            g: &Gen<'_>,
            out: &mut BTreeMap<String, String>,
            context: &str,
        ) {
            match expr {
                Expr::Read { place } => read_place(place, func, g, out, context),
                Expr::Binary { a, b, .. } => {
                    walk_expr(a, func, g, out, context);
                    walk_expr(b, func, g, out, context);
                }
                Expr::Not { a } => walk_expr(a, func, g, out, context),
                Expr::Math { a, .. } => walk_expr(a, func, g, out, context),
                Expr::Length { a } => walk_expr(a, func, g, out, context),
                Expr::ListLength { list } if !g.is_shadowed(func, list) => {
                    note(out, list, context);
                }
                _ => {}
            }
        }
        fn walk(
            stmts: &[Block],
            func: Option<usize>,
            g: &Gen<'_>,
            out: &mut BTreeMap<String, String>,
        ) {
            for block in stmts {
                let context = block_context(block);
                match &block.stmt {
                    Stmt::Assign { to, how, value } => {
                        if *how != Assign::Set {
                            read_place(to, func, g, out, &context);
                        }
                        walk_expr(value, func, g, out, &context);
                    }
                    Stmt::Push { list, value } => {
                        if !g.is_shadowed(func, list) {
                            note(out, list, &context);
                        }
                        walk_expr(value, func, g, out, &context);
                    }
                    Stmt::Clear { list } => {
                        if !g.is_shadowed(func, list) {
                            note(out, list, &context);
                        }
                    }
                    Stmt::If {
                        cond,
                        then,
                        otherwise,
                    } => {
                        walk_expr(cond, func, g, out, &context);
                        walk(then, func, g, out);
                        walk(otherwise, func, g, out);
                    }
                    Stmt::Repeat { times, body } => {
                        walk_expr(times, func, g, out, &context);
                        walk(body, func, g, out);
                    }
                    Stmt::RepeatUntil { cond, body } => {
                        walk_expr(cond, func, g, out, &context);
                        walk(body, func, g, out);
                    }
                    Stmt::Call { args, outputs, .. } => {
                        for arg in args {
                            walk_expr(arg, func, g, out, &context);
                        }
                        for o in outputs {
                            read_place(&o.to, func, g, out, &context);
                            if o.how != Assign::Set {
                                read_place(&o.to, func, g, out, &context);
                            }
                        }
                    }
                    Stmt::Builtin {
                        builtin,
                        args,
                        outputs,
                    } => {
                        for arg in args.iter().flatten() {
                            walk_expr(arg, func, g, out, &context);
                        }
                        let _ = builtin;
                        for o in outputs {
                            if o.how != Assign::Set {
                                read_place(&o.to, func, g, out, &context);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(stmts, func, g, out);
    }

    fn need_read_place(&self, place: &Place, func: Option<usize>, flow: &mut NeedFlow) {
        if self.is_shadowed(func, &place.var) {
            return;
        }
        if !flow.written.contains(&place.var) {
            flow.need.insert(place.var.clone());
        }
    }

    fn need_scan_expr(&self, expr: &Expr, func: Option<usize>, flow: &mut NeedFlow) {
        match expr {
            Expr::Read { place } => {
                if let Some(index) = &place.index {
                    self.need_scan_expr(index, func, flow);
                }
                self.need_read_place(place, func, flow);
            }
            Expr::Binary { a, b, .. } => {
                self.need_scan_expr(a, func, flow);
                self.need_scan_expr(b, func, flow);
            }
            Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
                self.need_scan_expr(a, func, flow);
            }
            Expr::ListLength { list }
                if !self.is_shadowed(func, list) && !flow.written.contains(list) =>
            {
                flow.need.insert(list.clone());
            }
            _ => {}
        }
    }

    fn need_write_place(&self, place: &Place, func: Option<usize>, flow: &mut NeedFlow) {
        if self.is_shadowed(func, &place.var) {
            return;
        }
        // 配列やリストの1要素を変えても初期値は残る。スカラーだけを
        // 初期値への依存が切れたものとして扱う。
        if place.index.is_none()
            && matches!(
                self.var_kind(&place.var),
                None | Some(ez_core::VarKind::Scalar)
            )
        {
            flow.written.insert(place.var.clone());
        }
    }

    fn need_output(&self, output: &ez_core::Output, func: Option<usize>, flow: &mut NeedFlow) {
        if let Some(index) = &output.to.index {
            self.need_scan_expr(index, func, flow);
        }
        if output.how != Assign::Set {
            self.need_read_place(&output.to, func, flow);
        }
        self.need_write_place(&output.to, func, flow);
    }

    fn need_flow_stmts(
        &self,
        stmts: &[Block],
        func: Option<usize>,
        functions: &HashMap<usize, HashSet<String>>,
        flow: &mut NeedFlow,
    ) {
        for block in stmts {
            if flow.terminated {
                return;
            }
            match &block.stmt {
                Stmt::Assign { to, how, value } => {
                    self.need_scan_expr(value, func, flow);
                    if let Some(index) = &to.index {
                        self.need_scan_expr(index, func, flow);
                    }
                    if *how != Assign::Set {
                        self.need_read_place(to, func, flow);
                    }
                    self.need_write_place(to, func, flow);
                }
                Stmt::Push { value, .. } => {
                    self.need_scan_expr(value, func, flow);
                }
                Stmt::Clear { list } => {
                    if !self.is_shadowed(func, list) {
                        flow.written.insert(list.clone());
                    }
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    self.need_scan_expr(cond, func, flow);
                    let mut then_flow = flow.clone();
                    self.need_flow_stmts(then, func, functions, &mut then_flow);
                    let mut else_flow = flow.clone();
                    self.need_flow_stmts(otherwise, func, functions, &mut else_flow);
                    flow.need.extend(then_flow.need.iter().cloned());
                    flow.need.extend(else_flow.need.iter().cloned());
                    flow.written = flow
                        .written
                        .intersection(&then_flow.written)
                        .cloned()
                        .collect::<HashSet<_>>()
                        .intersection(&else_flow.written)
                        .cloned()
                        .collect();
                    flow.terminated = then_flow.terminated && else_flow.terminated;
                }
                Stmt::Repeat { times, body } => {
                    self.need_scan_expr(times, func, flow);
                    let mut body_flow = flow.clone();
                    self.need_flow_stmts(body, func, functions, &mut body_flow);
                    flow.need.extend(body_flow.need);
                }
                Stmt::RepeatUntil { cond, body } => {
                    self.need_scan_expr(cond, func, flow);
                    let mut body_flow = flow.clone();
                    self.need_flow_stmts(body, func, functions, &mut body_flow);
                    flow.need.extend(body_flow.need);
                }
                Stmt::Call {
                    function,
                    args,
                    outputs,
                } => {
                    for arg in args {
                        self.need_scan_expr(arg, func, flow);
                    }
                    if let Some(callee) = self.func_by_name.get(function)
                        && let Some(callee_need) = functions.get(callee)
                    {
                        for name in callee_need {
                            if !flow.written.contains(name) {
                                flow.need.insert(name.clone());
                            }
                        }
                    }
                    for output in outputs {
                        self.need_output(output, func, flow);
                    }
                }
                Stmt::Builtin { args, outputs, .. } => {
                    for arg in args.iter().flatten() {
                        self.need_scan_expr(arg, func, flow);
                    }
                    for output in outputs {
                        self.need_output(output, func, flow);
                    }
                }
                Stmt::Return => {
                    flow.terminated = true;
                }
                Stmt::Comment { .. } => {}
            }
        }
    }

    /// 各関数の先頭で、まだ書かれていない初期値を読む可能性がある変数。
    fn function_read_needs(&self) -> HashMap<usize, HashSet<String>> {
        let mut summaries: HashMap<usize, HashSet<String>> = self
            .project()
            .functions
            .iter()
            .enumerate()
            .map(|(idx, _)| (idx, HashSet::new()))
            .collect();
        loop {
            let mut changed = false;
            for idx in 0..self.project().functions.len() {
                let mut flow = NeedFlow::default();
                self.need_flow_stmts(
                    &self.project().functions[idx].body,
                    Some(idx),
                    &summaries,
                    &mut flow,
                );
                if summaries.get(&idx) != Some(&flow.need) {
                    summaries.insert(idx, flow.need);
                    changed = true;
                }
            }
            if !changed {
                return summaries;
            }
        }
    }

    /// frame の先頭で初期値を読む可能性がある変数。
    fn frame_reads_before_write(&self) -> HashSet<String> {
        let summaries = self.function_read_needs();
        let mut flow = NeedFlow::default();
        self.need_flow_stmts(&self.project().frame, None, &summaries, &mut flow);
        flow.need
    }

    /// frame とそこから呼ぶ関数で、長さが変わる可能性があるリスト。
    fn length_changes(&self, start: &[Block]) -> HashSet<String> {
        fn collect(stmts: &[Block], out: &mut HashSet<String>, calls: &mut Vec<String>) {
            for block in stmts {
                match &block.stmt {
                    Stmt::Push { list, .. } | Stmt::Clear { list } => {
                        out.insert(list.clone());
                    }
                    Stmt::Call { function, .. } => calls.push(function.clone()),
                    Stmt::If {
                        then, otherwise, ..
                    } => {
                        collect(then, out, calls);
                        collect(otherwise, out, calls);
                    }
                    Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                        collect(body, out, calls);
                    }
                    _ => {}
                }
            }
        }
        let mut out = HashSet::new();
        let mut calls = Vec::new();
        collect(start, &mut out, &mut calls);
        let mut seen = HashSet::new();
        while let Some(name) = calls.pop() {
            let Some(&idx) = self.func_by_name.get(&name) else {
                continue;
            };
            if !seen.insert(idx) {
                continue;
            }
            collect(&self.project().functions[idx].body, &mut out, &mut calls);
        }
        out
    }

    /// init 直後へ戻す変数を決め、控え用の変数とリストを作る。
    fn prepare_restore(&mut self) {
        let project = self.project().clone();
        let writes = self.writes_of_top(&project.frame.clone(), None);
        let reads = self.frame_reads_before_write();
        let length_changes = self.length_changes(&project.frame);
        let mut needed: HashSet<String> = writes.intersection(&reads).cloned().collect();
        // 描画が暗に読むので、frameで書くcamera、shake、hueは必ず戻す。
        for (name, _) in CAMERA_VARS {
            if writes.contains(*name) {
                needed.insert((*name).to_owned());
            }
        }

        let mut ordered: Vec<String> = project.vars.iter().map(|var| var.name.clone()).collect();
        for (name, _) in CAMERA_VARS {
            if !ordered.iter().any(|item| item.as_str() == *name) {
                ordered.push((*name).to_owned());
            }
        }
        for name in ordered {
            if !needed.contains(&name) {
                continue;
            }
            let Some(plan) = self.plans.get(&name).cloned() else {
                continue;
            };
            let changes_length = length_changes.contains(&name);
            match plan {
                GlobalPlan::Scalar { id, name } => {
                    let (backup_id, backup_name) = self.alloc_scalar(&format!("~init:{name}"));
                    self.restore_scalars.push(RestoreScalar {
                        source_id: id,
                        source_name: name,
                        backup_id,
                        backup_name,
                    });
                }
                GlobalPlan::Expanded { id_name } => {
                    for (id, name) in id_name {
                        let (backup_id, backup_name) = self.alloc_scalar(&format!("~init:{name}"));
                        self.restore_scalars.push(RestoreScalar {
                            source_id: id,
                            source_name: name,
                            backup_id,
                            backup_name,
                        });
                    }
                }
                GlobalPlan::List {
                    id,
                    name: real,
                    init_len,
                } if self.fixed_lists.contains(&name)
                    && init_len.max(
                        self.restore_copies
                            .iter()
                            .map(|copy| copy.len)
                            .max()
                            .unwrap_or(0),
                    ) * (self.restore_copies.len() + 1)
                        <= MAX_RESTORE_COPY =>
                {
                    let backup = self.alloc_list(&format!("~init:{real}"));
                    self.list_contents
                        .insert(backup.0.clone(), vec!["".into(); init_len]);
                    self.restore_copies.push(RestoreCopy {
                        source: (id, real),
                        backup,
                        len: init_len,
                    });
                }
                GlobalPlan::List { id, name, .. } => {
                    let (dirty_index_id, dirty_index_name) =
                        self.alloc_list(&format!("~dirtyi:{name}"));
                    let (dirty_value_id, dirty_value_name) =
                        self.alloc_list(&format!("~dirtyv:{name}"));
                    let (dirty_flag_id, dirty_flag_name) =
                        self.alloc_list(&format!("~dirtyf:{name}"));
                    let (len_id, len_name) = self.alloc_scalar(&format!("~initlen:{name}"));
                    self.restore_lists.push(RestoreList {
                        source_id: id,
                        source_name: name,
                        dirty_index_id,
                        dirty_index_name,
                        dirty_value_id,
                        dirty_value_name,
                        dirty_flag_id,
                        dirty_flag_name,
                        len_id,
                        len_name,
                        length_changes: changes_length,
                    });
                }
            }
        }
    }

    /// リストの1つを変える前に、init 直後の値を控える。
    fn backup_list_cell_stmts(item: &RestoreList, index: SExpr) -> Vec<SStmt> {
        let len = SExpr::var(&item.len_id, &item.len_name, true);
        let flag = SExpr::ListItem {
            id: item.dirty_flag_id.clone(),
            name: item.dirty_flag_name.clone(),
            index: Box::new(index.clone()),
        };
        let in_range = s_and(
            s_not(s_lt(index.clone(), SExpr::Num(1.0))),
            s_not(s_gt(index.clone(), len)),
        );
        vec![SStmt::If {
            cond: s_and(in_range, s_not(flag)),
            then: vec![
                SStmt::ReplaceList {
                    id: item.dirty_flag_id.clone(),
                    name: item.dirty_flag_name.clone(),
                    index: index.clone(),
                    item: SExpr::Num(1.0),
                },
                SStmt::AddToList {
                    id: item.dirty_index_id.clone(),
                    name: item.dirty_index_name.clone(),
                    item: index.clone(),
                },
                SStmt::AddToList {
                    id: item.dirty_value_id.clone(),
                    name: item.dirty_value_name.clone(),
                    item: SExpr::ListItem {
                        id: item.source_id.clone(),
                        name: item.source_name.clone(),
                        index: Box::new(index),
                    },
                },
            ],
            els: Vec::new(),
        }]
    }

    /// リストを空にする前に、まだ控えていない初期の要素を全部控える。
    fn backup_list_clear_stmts(&mut self, item: &RestoreList) -> Vec<SStmt> {
        let index = self.temp("restore_clear_index", "~restoreci", true);
        let len = SExpr::var(&item.len_id, &item.len_name, true);
        let source_len = SExpr::ListLen {
            id: item.source_id.clone(),
            name: item.source_name.clone(),
        };
        vec![
            self.set_temp(&index, SExpr::Num(0.0)),
            SStmt::Repeat {
                times: len,
                body: vec![
                    self.set_temp(&index, s_add(index.clone(), SExpr::Num(1.0))),
                    SStmt::If {
                        cond: s_and(
                            s_not(s_gt(index.clone(), source_len)),
                            s_not(SExpr::ListItem {
                                id: item.dirty_flag_id.clone(),
                                name: item.dirty_flag_name.clone(),
                                index: Box::new(index.clone()),
                            }),
                        ),
                        then: vec![
                            SStmt::ReplaceList {
                                id: item.dirty_flag_id.clone(),
                                name: item.dirty_flag_name.clone(),
                                index: index.clone(),
                                item: SExpr::Num(1.0),
                            },
                            SStmt::AddToList {
                                id: item.dirty_index_id.clone(),
                                name: item.dirty_index_name.clone(),
                                item: index.clone(),
                            },
                            SStmt::AddToList {
                                id: item.dirty_value_id.clone(),
                                name: item.dirty_value_name.clone(),
                                item: SExpr::ListItem {
                                    id: item.source_id.clone(),
                                    name: item.source_name.clone(),
                                    index: Box::new(index.clone()),
                                },
                            },
                        ],
                        els: Vec::new(),
                    },
                ],
            },
        ]
    }

    fn restore_list_for_id(&self, id: &str) -> Option<RestoreList> {
        self.restore_lists
            .iter()
            .find(|item| item.source_id == id)
            .cloned()
    }

    /// 同じ長さの組を1つの繰り返しで写す。短いほうを越えた番号への書き込みは無視される。
    fn copy_lists(&mut self, pairs: Vec<(ListName, ListName, usize)>) -> Vec<SStmt> {
        let items = pairs
            .into_iter()
            .map(|((from_id, from_name), to, len)| {
                let index = self.temp("list_index", "~listi", true);
                let item = SExpr::ListItem {
                    id: from_id,
                    name: from_name,
                    index: Box::new(index),
                };
                (to, item, len)
            })
            .collect();
        self.fill_lists(items)
    }

    /// 長さの決まった配列の全部の要素を書き直す。
    fn fill_lists(&mut self, items: Vec<(ListName, SExpr, usize)>) -> Vec<SStmt> {
        let Some(longest) = items.iter().map(|(_, _, len)| *len).max() else {
            return Vec::new();
        };
        let index = self.temp("list_index", "~listi", true);
        let mut body = vec![self.set_temp(&index, s_add(index.clone(), SExpr::Num(1.0)))];
        for ((id, name), item, _) in items {
            body.push(SStmt::ReplaceList {
                id,
                name,
                index: index.clone(),
                item,
            });
        }
        vec![
            self.set_temp(&index, SExpr::Num(0.0)),
            SStmt::Repeat {
                times: SExpr::Num(longest as f64),
                body,
            },
        ]
    }

    /// init の直後の長さを控え、前の frame の控えを捨てる。
    fn restore_snapshot_stmts(&mut self) -> Vec<SStmt> {
        let mut out = Vec::new();
        for item in self.restore_scalars.clone() {
            out.push(SStmt::SetVar {
                id: item.backup_id,
                name: item.backup_name,
                value: SExpr::var(&item.source_id, &item.source_name, false),
            });
        }
        let copies = self.restore_copies.clone();
        out.extend(
            self.copy_lists(
                copies
                    .into_iter()
                    .map(|copy| (copy.source, copy.backup, copy.len))
                    .collect(),
            ),
        );
        for item in self.restore_lists.clone() {
            let len = SExpr::var(&item.len_id, &item.len_name, true);
            out.push(SStmt::SetVar {
                id: item.len_id,
                name: item.len_name,
                value: SExpr::ListLen {
                    id: item.source_id.clone(),
                    name: item.source_name.clone(),
                },
            });
            out.push(SStmt::ClearList {
                id: item.dirty_flag_id.clone(),
                name: item.dirty_flag_name.clone(),
            });
            out.push(SStmt::Repeat {
                times: len,
                body: vec![SStmt::AddToList {
                    id: item.dirty_flag_id,
                    name: item.dirty_flag_name,
                    item: SExpr::Num(0.0),
                }],
            });
            out.push(SStmt::ClearList {
                id: item.dirty_index_id,
                name: item.dirty_index_name,
            });
            out.push(SStmt::ClearList {
                id: item.dirty_value_id,
                name: item.dirty_value_name,
            });
        }
        out
    }

    /// frame の先頭で init 直後の値へ戻す。
    fn restore_frame_stmts(&mut self) -> Vec<SStmt> {
        let mut out = Vec::new();
        for item in self.restore_scalars.clone() {
            out.push(SStmt::SetVar {
                id: item.source_id,
                name: item.source_name,
                value: SExpr::var(&item.backup_id, &item.backup_name, false),
            });
        }
        let copies = self.restore_copies.clone();
        out.extend(
            self.copy_lists(
                copies
                    .into_iter()
                    .map(|copy| (copy.backup, copy.source, copy.len))
                    .collect(),
            ),
        );
        for item in self.restore_lists.clone() {
            let len = SExpr::var(&item.len_id, &item.len_name, true);
            let source_len = SExpr::ListLen {
                id: item.source_id.clone(),
                name: item.source_name.clone(),
            };
            // 増えた分を消し、足りない分を空で埋めて初期の長さにする。
            if item.length_changes {
                out.push(SStmt::Repeat {
                    times: s_sub(source_len.clone(), len.clone()),
                    body: vec![SStmt::DeleteList {
                        id: item.source_id.clone(),
                        name: item.source_name.clone(),
                        index: source_len.clone(),
                    }],
                });
                out.push(SStmt::Repeat {
                    times: s_sub(len, source_len.clone()),
                    body: vec![SStmt::AddToList {
                        id: item.source_id.clone(),
                        name: item.source_name.clone(),
                        item: SExpr::Text(String::new()),
                    }],
                });
            }
            let index = self.temp("restore_index", "~restorei", true);
            let at = self.temp("restore_at", "~restoreat", true);
            let value = self.temp("restore_value", "~restorev", false);
            let dirty_len = SExpr::ListLen {
                id: item.dirty_index_id.clone(),
                name: item.dirty_index_name.clone(),
            };
            // 同じ添字を何度も書いたときは、先に控えた初期値が最後に戻るように逆順で読む。
            out.push(self.set_temp(&index, s_add(dirty_len.clone(), SExpr::Num(1.0))));
            out.push(SStmt::Repeat {
                times: dirty_len,
                body: vec![
                    self.set_temp(&index, s_sub(index.clone(), SExpr::Num(1.0))),
                    self.set_temp(
                        &at,
                        SExpr::ListItem {
                            id: item.dirty_index_id.clone(),
                            name: item.dirty_index_name.clone(),
                            index: Box::new(index.clone()),
                        },
                    ),
                    self.set_temp(
                        &value,
                        SExpr::ListItem {
                            id: item.dirty_value_id.clone(),
                            name: item.dirty_value_name.clone(),
                            index: Box::new(index.clone()),
                        },
                    ),
                    SStmt::ReplaceList {
                        id: item.source_id.clone(),
                        name: item.source_name.clone(),
                        index: at.clone(),
                        item: value,
                    },
                    SStmt::ReplaceList {
                        id: item.dirty_flag_id.clone(),
                        name: item.dirty_flag_name.clone(),
                        index: at,
                        item: SExpr::Num(0.0),
                    },
                ],
            });
            out.push(SStmt::ClearList {
                id: item.dirty_index_id,
                name: item.dirty_index_name,
            });
            out.push(SStmt::ClearList {
                id: item.dirty_value_id,
                name: item.dirty_value_name,
            });
        }
        out
    }

    fn camera_resets(&mut self) -> Vec<SStmt> {
        let mut out = Vec::new();
        for (name, default) in CAMERA_VARS {
            if let Some(GlobalPlan::Scalar { id, name: real }) = self.plans.get(*name) {
                out.push(SStmt::SetVar {
                    id: id.clone(),
                    name: real.clone(),
                    value: SExpr::Num(*default),
                });
            }
        }
        out
    }

    /// 書き出した後で変わらない数の並び。
    fn number_list(&mut self, desired: &str, values: Vec<f64>) -> (String, String) {
        let list = self.alloc_list(desired);
        self.list_contents.insert(
            list.0.clone(),
            values
                .into_iter()
                .map(|value| {
                    if value.fract() == 0.0 && value.abs() < 1e15 {
                        (value as i64).into()
                    } else {
                        value.into()
                    }
                })
                .collect(),
        );
        list
    }

    /// 再生中の拍を、先に書いた区間を優先して重ならない範囲に分ける。
    /// 返すのは範囲の終わりの拍と、区間の番号(なければ0)。
    fn section_pieces(&self) -> Vec<(f64, usize)> {
        let timeline = &self.project().timeline;
        let first = -timeline.offset * timeline.bpm / 60.0;
        let mut cuts: Vec<f64> = timeline
            .sections
            .iter()
            .flat_map(|section| [section.start, section.end])
            .filter(|beat| beat.is_finite() && *beat > first && *beat < timeline.end)
            .collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        cuts.push(END_OF_TIME);
        let mut pieces: Vec<(f64, usize)> = Vec::new();
        let mut start = first;
        for end in cuts {
            let number = timeline
                .sections
                .iter()
                .position(|section| section.start <= start && start < section.end)
                .map_or(0, |index| index + 1);
            match pieces.last_mut() {
                Some(last) if last.1 == number => last.0 = end,
                _ => pieces.push((end, number)),
            }
            start = end;
        }
        pieces
    }

    /// `values` を、今の拍が入る範囲の値にする。範囲は終わりの拍で表し、最後は終わらない。
    fn pick_by_beat(
        &mut self,
        beat: &SExpr,
        ends: &[f64],
        targets: Vec<(SExpr, Vec<f64>)>,
    ) -> Vec<SStmt> {
        let counts_up = |values: &[f64], from: f64| {
            values
                .iter()
                .enumerate()
                .all(|(i, value)| *value == i as f64 + from)
        };
        let targets: Vec<_> = targets
            .into_iter()
            .filter(|(_, values)| !values.is_empty())
            .collect();
        let chained: usize = (ends.len() - 1) * 2 + ends.len() * targets.len();
        // 番号そのものが値になる変数があれば、それで数える。
        let counter = targets.iter().find_map(|(place, values)| {
            if counts_up(values, 1.0) {
                Some((place.clone(), 1.0))
            } else if counts_up(values, 0.0) {
                Some((place.clone(), 0.0))
            } else {
                None
            }
        });
        let looped = match &counter {
            Some((_, from)) => {
                6 + usize::from(*from == 0.0)
                    + (targets.len() - 1) * (2 + usize::from(*from == 0.0))
            }
            None => 6 + targets.len() * 2,
        };
        if chained <= looped {
            let mut rest: Vec<SStmt> = Vec::new();
            for (i, end) in ends.iter().enumerate().rev() {
                let here: Vec<SStmt> = targets
                    .iter()
                    .map(|(place, values)| self.set_temp(place, SExpr::Num(values[i])))
                    .collect();
                rest = if i + 1 == ends.len() {
                    here
                } else {
                    vec![SStmt::If {
                        cond: s_lt(beat.clone(), SExpr::Num(*end)),
                        then: here,
                        els: rest,
                    }]
                };
            }
            return rest;
        }
        let (count, from) = counter
            .clone()
            .unwrap_or_else(|| (self.temp("clock_piece", "~piece", true), 1.0));
        let at = s_add(count.clone(), SExpr::Num(1.0 - from));
        let (id, name) = self.number_list("~ends", ends.to_vec());
        let mut out = vec![
            self.set_temp(&count, SExpr::Num(from)),
            SStmt::RepeatUntil {
                cond: s_lt(
                    beat.clone(),
                    SExpr::ListItem {
                        id,
                        name,
                        index: Box::new(at.clone()),
                    },
                ),
                body: vec![self.set_temp(&count, s_add(count.clone(), SExpr::Num(1.0)))],
            },
        ];
        for (place, values) in targets {
            if place == count {
                continue;
            }
            let (id, name) = self.number_list("~values", values);
            out.push(self.set_temp(
                &place,
                SExpr::ListItem {
                    id,
                    name,
                    index: Box::new(at.clone()),
                },
            ));
        }
        out
    }

    /// frame の時計。本体を作ったあとに呼び、読まれる時計だけを求める。
    fn clock_compute(&mut self) -> Vec<SStmt> {
        let timeline = self.project().timeline.clone();
        let sec_raw = self.temp("clock_sec_raw", "~secraw", true);
        let beat_var = self.clock_temp_pub(Clock::Beat);
        let mut out = Vec::new();
        let to_beat = |seconds: SExpr| {
            let shifted = s_sub(seconds, SExpr::Num(timeline.offset));
            let per_second = timeline.bpm / 60.0;
            // 誤差なく表せる速さだけ先に割っておく。
            if (per_second * 64.0).fract() == 0.0 {
                s_mul(shifted, SExpr::Num(per_second))
            } else {
                s_div(s_mul(shifted, SExpr::Num(timeline.bpm)), SExpr::Num(60.0))
            }
        };
        let pieces = self.section_pieces();
        let ends: Vec<f64> = pieces.iter().map(|(end, _)| *end).collect();
        let rates: Vec<f64> = pieces
            .iter()
            .map(|(_, number)| {
                number
                    .checked_sub(1)
                    .and_then(|index| section_fps(&timeline.sections[index]))
                    // 指定のない区間は、違いの見えない細かさで切り捨てて同じ式に通す。
                    .unwrap_or(SMOOTH_FPS)
            })
            .collect();
        let one_rate = rates.iter().all(|rate| *rate == rates[0]);
        let beat_raw = if self.has_fps() {
            self.temp("clock_beat_raw", "~beatraw", true)
        } else {
            beat_var.clone()
        };
        let mut targets = Vec::new();
        if self.temps.contains_key("clock_section") {
            let numbers = pieces.iter().map(|(_, number)| *number as f64).collect();
            targets.push((self.clock_temp_pub(Clock::Section), numbers));
        }
        let rate = if one_rate {
            SExpr::Num(rates[0])
        } else {
            let rate = self.temp("clock_secfps", "~secfps", true);
            targets.push((rate.clone(), rates));
            rate
        };
        if !targets.is_empty() || !self.has_fps() {
            out.push(self.set_temp(&beat_raw, to_beat(sec_raw.clone())));
        }
        if !targets.is_empty() {
            out.extend(self.pick_by_beat(&beat_raw, &ends, targets));
        }
        if self.has_fps() {
            let sec_var = self.clock_temp_pub(Clock::Seconds);
            let value = if rate == SExpr::Num(SMOOTH_FPS) {
                sec_raw
            } else {
                s_div(s_math(MathOp::Floor, s_mul(sec_raw, rate.clone())), rate)
            };
            out.push(self.set_temp(&sec_var, value));
            out.push(self.set_temp(&beat_var, to_beat(sec_var)));
        }
        if self.temps.contains_key("clock_lyric") {
            let lyric_var = self.clock_temp_pub(Clock::Lyric);
            let lyrics = self.lyrics_by_beat();
            let mut ends: Vec<f64> = lyrics.iter().map(|lyric| lyric.0).collect();
            ends.push(END_OF_TIME);
            let numbers = std::iter::once(0.0)
                .chain(lyrics.iter().map(|lyric| lyric.1))
                .collect();
            out.extend(self.pick_by_beat(&beat_var, &ends, vec![(lyric_var, numbers)]));
        }
        out
    }

    /// init の時計。時刻は0と決まっているので、値をそのまま入れる。
    fn init_clock(&mut self) -> Vec<SStmt> {
        let timeline = self.project().timeline.clone();
        let beat = -timeline.offset * timeline.bpm / 60.0;
        let section = timeline
            .sections
            .iter()
            .position(|section| section.start <= beat && beat < section.end)
            .map_or(0, |index| index + 1);
        let lyric = self
            .lyrics_by_beat()
            .iter()
            .rfind(|lyric| lyric.0 <= beat)
            .map_or(0.0, |lyric| lyric.1);
        let mut out = Vec::new();
        for (clock, value) in [
            (Clock::Section, section as f64),
            (Clock::Seconds, 0.0),
            (Clock::Beat, beat),
            (Clock::Lyric, lyric),
        ] {
            // 切り捨てがなければ秒は旗の側で0にした変数をそのまま読む。
            if clock != Clock::Seconds || self.has_fps() {
                let place = self.clock_temp_pub(clock);
                out.push(self.set_temp(&place, SExpr::Num(value)));
            }
        }
        out
    }

    /// 歌詞の拍と番号を拍の順に並べる。番号は元の並びで数える。
    fn lyrics_by_beat(&self) -> Vec<(f64, f64)> {
        let mut lyrics: Vec<(f64, f64)> = self
            .project()
            .timeline
            .lyrics
            .iter()
            .enumerate()
            .map(|(index, lyric)| (lyric.beat, (index + 1) as f64))
            .collect();
        lyrics.sort_by(|a, b| a.0.total_cmp(&b.0));
        lyrics
    }

    fn has_fps(&self) -> bool {
        self.project()
            .timeline
            .sections
            .iter()
            .any(|section| section_fps(section).is_some())
    }

    /// 配列を空の文字で埋める。旗を押し直したときに前の値を残さない。
    fn list_prefills(&mut self) -> Vec<SStmt> {
        let mut fixed = Vec::new();
        let mut grown: BTreeMap<usize, Vec<(String, String)>> = BTreeMap::new();
        // 計画の順序を保つため、プロジェクトの変数の順に見る。
        for var in &self.project().vars {
            if let Some(GlobalPlan::List { id, name, init_len }) = self.plans.get(&var.name)
                && *init_len > 0
            {
                let list = (id.clone(), name.clone());
                if self.fixed_lists.contains(&var.name) {
                    fixed.push((list, *init_len));
                } else {
                    grown.entry(*init_len).or_default().push(list);
                }
            }
        }
        let mut out = Vec::new();
        // 長さの決まった配列は、書き出すときから長さをそろえておけば置き換えだけで済む。
        // 数が少ないうちは、空にして足すほうが短い。
        let lengths: HashSet<usize> = fixed.iter().map(|(_, len)| *len).collect();
        if 4 + fixed.len() < 2 * fixed.len() + lengths.len() {
            for ((id, _), len) in &fixed {
                self.list_contents.insert(id.clone(), vec!["".into(); *len]);
            }
            let blank = SExpr::Text(String::new());
            out.extend(
                self.fill_lists(
                    fixed
                        .into_iter()
                        .map(|(list, len)| (list, blank.clone(), len))
                        .collect(),
                ),
            );
        } else {
            for (list, len) in fixed {
                grown.entry(len).or_default().push(list);
            }
        }
        for (len, lists) in grown {
            for (id, name) in &lists {
                out.push(SStmt::ClearList {
                    id: id.clone(),
                    name: name.clone(),
                });
            }
            out.push(SStmt::Repeat {
                times: SExpr::Num(len as f64),
                body: lists
                    .into_iter()
                    .map(|(id, name)| SStmt::AddToList {
                        id,
                        name,
                        item: SExpr::Text(String::new()),
                    })
                    .collect(),
            });
        }
        out
    }

    fn init_prologue(&mut self) -> Vec<SStmt> {
        let mut out = vec![SStmt::ClearGfx];
        out.extend(self.camera_resets());
        out.extend(self.camera_trig_refresh_stmts());
        out.extend(self.list_prefills());
        out.extend(self.init_clock());
        out
    }

    fn frame_prologue(&mut self) -> Vec<SStmt> {
        let mut out = vec![SStmt::ClearGfx];
        out.extend(self.restore_frame_stmts());
        out.extend(self.camera_trig_refresh_stmts());
        out.extend(self.clock_compute());
        out
    }

    fn gen_flag_body(&mut self, _options: &BuildOptions) -> Vec<SStmt> {
        let project = self.project().clone();
        let sec_raw = self.temp("clock_sec_raw", "~secraw", true);
        let end_sec = project.timeline.offset + project.timeline.end * 60.0 / project.timeline.bpm;
        let mut out = vec![
            SStmt::Hide,
            // init では時刻 0 を使う。曲とタイマーは準備のあとでそろえる。
            self.set_temp(&sec_raw, SExpr::Num(0.0)),
            SStmt::Call {
                def: 0,
                args: Vec::new(),
            },
        ];
        out.push(SStmt::ResetTimer);
        if let Some(name) = self.music_sound.clone() {
            out.push(SStmt::PlaySound {
                name: SExpr::Text(name),
            });
        }
        // timer は1回の処理の間は進まないので、条件と本体は同じ時刻を読む。
        // `timer < end` の否定は2ブロック要るため、1つ手前の数より大きいかで比べる。
        out.push(SStmt::RepeatUntil {
            cond: s_gt(SExpr::Timer, SExpr::Num(end_sec.next_down())),
            body: vec![
                self.set_temp(&sec_raw, SExpr::Timer),
                SStmt::PenClear,
                SStmt::Call {
                    def: 1,
                    args: Vec::new(),
                },
            ],
        });
        out.push(SStmt::PenClear);
        out
    }

    // ---------- 変数の解決 ----------

    fn resolve_place(&mut self, ctx: &Ctx, place: &Place) -> Resolved {
        if let Some(func_idx) = ctx.func {
            let function = self.project().functions[func_idx].clone();
            if function.params.contains(&place.var) {
                if place.index.is_some() {
                    self.error(format!(
                        "Using a function argument as an array is not supported: {}",
                        place.var
                    ));
                    return Resolved::Invalid;
                }
                return match self.func_plans[func_idx].params.get(&place.var) {
                    Some(ParamPlan::Direct) => Resolved::Arg {
                        name: place.var.clone(),
                    },
                    Some(ParamPlan::Backing { id, name }) => Resolved::Var {
                        id: id.clone(),
                        name: name.clone(),
                    },
                    None => Resolved::Invalid,
                };
            }
            if function.locals.contains(&place.var) {
                return match self.func_plans[func_idx].locals.get(&place.var) {
                    Some(LocalPlan::Scalar { id, name }) => Resolved::Var {
                        id: id.clone(),
                        name: name.clone(),
                    },
                    Some(LocalPlan::List { id, name }) => Resolved::List {
                        id: id.clone(),
                        name: name.clone(),
                    },
                    None => Resolved::Invalid,
                };
            }
            if function.outputs.contains(&place.var) {
                if place.index.is_some() {
                    self.error(format!(
                        "Using a function output as an array is not supported: {}",
                        place.var
                    ));
                    return Resolved::Invalid;
                }
                return match self.func_plans[func_idx].outputs.get(&place.var) {
                    Some((id, name)) => Resolved::Var {
                        id: id.clone(),
                        name: name.clone(),
                    },
                    None => Resolved::Invalid,
                };
            }
        }
        match self.plans.get(&place.var).cloned() {
            Some(GlobalPlan::Scalar { id, name }) => {
                if place.index.is_some() {
                    self.error(format!(
                        "A scalar variable cannot be indexed: {}",
                        place.var
                    ));
                    Resolved::Invalid
                } else {
                    Resolved::Var { id, name }
                }
            }
            Some(GlobalPlan::Expanded { id_name }) => match &place.index {
                Some(index) => match const_eval(index) {
                    Some(v) => {
                        let n = v.to_number();
                        if n.fract() == 0.0 && n >= 1.0 && (n as usize) <= id_name.len() {
                            let (id, name) = id_name[(n as usize) - 1].clone();
                            Resolved::Var { id, name }
                        } else {
                            self.error(format!(
                                "The index of array '{}' is out of range",
                                place.var
                            ));
                            Resolved::Invalid
                        }
                    }
                    None => {
                        self.error(format!(
                            "Array read with a computed index becomes a list: {}",
                            place.var
                        ));
                        Resolved::Invalid
                    }
                },
                None => {
                    self.error(format!("Array '{}' requires an index", place.var));
                    Resolved::Invalid
                }
            },
            Some(GlobalPlan::List { id, name, .. }) => Resolved::List { id, name },
            None => {
                if self.var_kind(&place.var).is_none()
                    && !CAMERA_VARS.iter().any(|(n, _)| *n == place.var)
                    && !self.is_shadowed(ctx.func, &place.var)
                {
                    self.error(format!("Variable is not declared: {}", place.var));
                }
                Resolved::Invalid
            }
        }
    }

    pub fn resolve_place_pub(&mut self, ctx: &Ctx, place: &Place) -> crate::builtins::ResolvedKind {
        match self.resolve_place(ctx, place) {
            Resolved::Var { .. } => crate::builtins::ResolvedKind::Var,
            Resolved::List { id, name } => crate::builtins::ResolvedKind::List { id, name },
            Resolved::Arg { .. } => crate::builtins::ResolvedKind::Arg,
            Resolved::Invalid => crate::builtins::ResolvedKind::Invalid,
        }
    }

    pub fn plans_is_expanded_pub(&self, var: &str) -> bool {
        matches!(self.plans.get(var), Some(GlobalPlan::Expanded { .. }))
    }

    fn read_place(&mut self, ctx: &Ctx, place: &Place) -> SExpr {
        match self.resolve_place(ctx, place) {
            Resolved::Var { id, name } => SExpr::var(&id, &name, false),
            Resolved::Arg { name } => SExpr::Arg { name },
            Resolved::List { id, name } => {
                let index = match &place.index {
                    Some(index) => self.lower_ez(index, ctx),
                    None => SExpr::Num(1.0),
                };
                SExpr::ListItem {
                    id,
                    name,
                    index: Box::new(index),
                }
            }
            Resolved::Invalid => SExpr::Text(String::new()),
        }
    }

    pub fn assign_place(
        &mut self,
        ctx: &Ctx,
        place: &Place,
        how: Assign,
        value: SExpr,
        index_override: Option<SExpr>,
    ) -> Vec<SStmt> {
        match self.resolve_place(ctx, place) {
            Resolved::Var { id, name } => {
                let current = SExpr::var(&id, &name, false);
                let combined = match how {
                    Assign::Set => value,
                    Assign::Add => s_add(current, value),
                    Assign::Mul => s_mul(current, value),
                    Assign::Join => s_join(current, value),
                };
                let mut out = vec![SStmt::SetVar {
                    id: id.clone(),
                    name,
                    value: combined,
                }];
                out.extend(self.camera_cache_update_stmts(&place.var, &id));
                out
            }
            Resolved::List { id, name } => {
                let index = match index_override {
                    Some(idx) => idx,
                    None => match &place.index {
                        Some(idx) => self.lower_ez(idx, ctx),
                        None => SExpr::Num(1.0),
                    },
                };
                let mut out = Vec::new();
                let backup = self.restore_list_for_id(&id);
                let simple_index =
                    matches!(index, SExpr::Num(_) | SExpr::Var { .. } | SExpr::Arg { .. });
                // 控えを取らないなら番号は Scratch が自分で切り捨てる。
                let index = if backup.is_none() {
                    index
                } else if simple_index {
                    s_math(MathOp::Floor, index)
                } else {
                    let held = self.temp("assign_list_index", "~assigni", true);
                    out.push(self.set_temp(&held, s_math(MathOp::Floor, index)));
                    held
                };
                if let Some(item) = backup {
                    out.extend(Self::backup_list_cell_stmts(&item, index.clone()));
                }
                let combined = match how {
                    Assign::Set => value,
                    Assign::Add => s_add(
                        SExpr::ListItem {
                            id: id.clone(),
                            name: name.clone(),
                            index: Box::new(index.clone()),
                        },
                        value,
                    ),
                    Assign::Mul => s_mul(
                        SExpr::ListItem {
                            id: id.clone(),
                            name: name.clone(),
                            index: Box::new(index.clone()),
                        },
                        value,
                    ),
                    Assign::Join => s_join(
                        SExpr::ListItem {
                            id: id.clone(),
                            name: name.clone(),
                            index: Box::new(index.clone()),
                        },
                        value,
                    ),
                };
                out.push(SStmt::ReplaceList {
                    id,
                    name,
                    index,
                    item: combined,
                });
                out
            }
            Resolved::Arg { .. } => {
                self.error("Function arguments cannot be written");
                Vec::new()
            }
            Resolved::Invalid => Vec::new(),
        }
    }

    fn resolve_list(&mut self, ctx: &Ctx, name: &str) -> Option<(String, String)> {
        let place = Place {
            var: name.to_owned(),
            index: None,
        };
        match self.resolve_place(ctx, &place) {
            Resolved::List { id, name } => Some((id, name)),
            _ => {
                self.error(format!(
                    "Variable that is not a list is used as a list: {name}"
                ));
                None
            }
        }
    }

    // ---------- 式の変換 ----------

    pub fn lower_ez(&mut self, expr: &Expr, ctx: &Ctx) -> SExpr {
        match expr {
            Expr::Num { value } => SExpr::Num(*value),
            Expr::Text { value } => SExpr::Text(value.clone()),
            Expr::Bool { value } => SExpr::Bool(*value),
            Expr::Read { place } => self.read_place(ctx, place),
            Expr::Arg { name } => {
                if let Some(func_idx) = ctx.func {
                    match self.func_plans[func_idx].params.get(name).cloned() {
                        Some(ParamPlan::Direct) => SExpr::Arg { name: name.clone() },
                        Some(ParamPlan::Backing { id, name: real }) => {
                            SExpr::var(&id, &real, false)
                        }
                        None => {
                            self.error(format!("Function argument not found: {name}"));
                            SExpr::Text(String::new())
                        }
                    }
                } else if ctx.proc_args {
                    SExpr::Arg { name: name.clone() }
                } else {
                    self.error("Function arguments cannot be read outside their function");
                    SExpr::Text(String::new())
                }
            }
            Expr::Clock { clock } => self.clock_temp_pub(*clock),
            Expr::Binary { kind, a, b } => {
                let x = self.lower_ez(a, ctx);
                let y = self.lower_ez(b, ctx);
                match kind {
                    BinaryOp::Add => s_add(x, y),
                    BinaryOp::Sub => s_sub(x, y),
                    BinaryOp::Mul => s_mul(x, y),
                    BinaryOp::Div => s_div(x, y),
                    BinaryOp::Mod => s_mod(x, y),
                    BinaryOp::Lt => s_lt(x, y),
                    BinaryOp::Gt => s_gt(x, y),
                    BinaryOp::Eq => s_eq(x, y),
                    BinaryOp::And => s_and(x, y),
                    BinaryOp::Or => s_or(x, y),
                    BinaryOp::Join => s_join(x, y),
                    BinaryOp::Contains => crate::ir::s_contains(x, y),
                    BinaryOp::LetterOf => SExpr::Binary {
                        op: BinaryOp::LetterOf,
                        a: Box::new(x),
                        b: Box::new(y),
                    },
                }
            }
            Expr::Not { a } => {
                let x = self.lower_ez(a, ctx);
                s_not(x)
            }
            Expr::Math { kind, a } => {
                let x = self.lower_ez(a, ctx);
                s_math(*kind, x)
            }
            Expr::Length { a } => {
                let x = self.lower_ez(a, ctx);
                s_length(x)
            }
            Expr::ListLength { list } => match self.resolve_list(ctx, list) {
                Some((id, name)) => SExpr::ListLen { id, name },
                None => SExpr::Num(0.0),
            },
        }
    }

    // ---------- 文の変換 ----------

    pub fn gen_stmts(&mut self, stmts: &[Block], ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        let mut out: Vec<SStmt> = Vec::new();
        for block in stmts {
            let mut part = self.gen_stmt(block, ctx, track);
            out.append(&mut part);
        }
        out
    }

    fn gen_stmt(&mut self, block: &Block, ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        let previous = self.block_context.replace(block_context(block));
        let out = match &block.stmt {
            Stmt::Assign { to, how, value } => {
                let lowered = self.lower_ez(value, ctx);
                self.assign_place(ctx, to, *how, lowered, None)
            }
            Stmt::Push { list, value } => {
                let lowered = self.lower_ez(value, ctx);
                match self.resolve_list(ctx, list) {
                    Some((id, name)) => vec![SStmt::AddToList {
                        id,
                        name,
                        item: lowered,
                    }],
                    None => Vec::new(),
                }
            }
            Stmt::Clear { list } => match self.resolve_list(ctx, list) {
                Some((id, name)) => {
                    let mut out = Vec::new();
                    if let Some(item) = self.restore_list_for_id(&id) {
                        out.extend(self.backup_list_clear_stmts(&item));
                    }
                    out.push(SStmt::ClearList { id, name });
                    out
                }
                None => Vec::new(),
            },
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                let cond_s = self.lower_ez(cond, ctx);
                let entry = track.clone();
                let mut then_track = entry.clone();
                let then_stmts = self.gen_stmts(then, ctx, &mut then_track);
                let mut else_track = entry;
                let else_stmts = self.gen_stmts(otherwise, ctx, &mut else_track);
                *track = Track::merge(&then_track, &else_track);
                vec![SStmt::If {
                    cond: cond_s,
                    then: then_stmts,
                    els: else_stmts,
                }]
            }
            Stmt::Repeat { times, body } => {
                let times_s = self.lower_ez(times, ctx);
                let entry = track.clone();
                let loop_ctx = ctx.loop_ctx();
                let (body_stmts, body_track) = self.gen_loop_body(body, &loop_ctx, &entry);
                *track = Track::merge(&entry, &body_track);
                vec![SStmt::Repeat {
                    times: times_s,
                    body: body_stmts,
                }]
            }
            Stmt::RepeatUntil { cond, body } => {
                let cond_s = self.lower_ez(cond, ctx);
                let entry = track.clone();
                let loop_ctx = ctx.loop_ctx();
                let (body_stmts, body_track) = self.gen_loop_body(body, &loop_ctx, &entry);
                *track = Track::merge(&entry, &body_track);
                vec![SStmt::RepeatUntil {
                    cond: cond_s,
                    body: body_stmts,
                }]
            }
            Stmt::Call {
                function,
                args,
                outputs,
            } => self.gen_call(function, args, outputs, ctx, track),
            Stmt::Builtin {
                builtin,
                args,
                outputs,
            } => self.gen_builtin(*builtin, args, outputs, ctx, track, block.id.0),
            Stmt::Return => vec![SStmt::Stop],
            Stmt::Comment { .. } => Vec::new(),
        };
        self.block_context = previous;
        out
    }

    /// 繰り返しの中身を作る。2回目からは前の回の終わりの効果で始まるので、
    /// 始まりで成り立っていたことが終わりでも成り立つようにそろえる。
    fn gen_loop_body(
        &mut self,
        body: &[Block],
        loop_ctx: &Ctx,
        entry: &Track,
    ) -> (Vec<SStmt>, Track) {
        let mut writes = [false; 7];
        scan_effect_writes(body, &mut writes);
        let mut calls = Vec::new();
        call_targets(body, &mut calls);
        for name in &calls {
            if let Some(&callee) = self.func_by_name.get(name) {
                for (i, write) in writes.iter_mut().enumerate() {
                    *write |= self.func_plans[callee].effect_writes[i];
                }
            }
        }
        let mut track = entry.clone();
        for (i, write) in writes.iter().enumerate() {
            if *write {
                track.forget(i);
            } else if !track.synced[i] {
                track.emitted[i] = None;
            }
        }
        let start = track.synced;
        let mut stmts = self.gen_stmts(body, loop_ctx, &mut track);
        let stale: Vec<usize> = (0..7).filter(|&i| start[i] && !track.synced[i]).collect();
        stmts.extend(self.effect_catchup_only(loop_ctx, &mut track, &stale));
        (stmts, track)
    }

    /// 色の効果の値。色相のカメラは描くときの値を足す。
    pub(crate) fn color_effect(&self, color: SExpr) -> SExpr {
        s_mod(
            s_mul(s_add(color, self.camera_var_pub("hue")), SExpr::Num(2.0)),
            SExpr::Num(200.0),
        )
    }

    /// 色は `hue` が変わると、`ez` の式が同じでも値が変わる。
    fn effect_is_stable(&self, i: usize) -> bool {
        i != EFF_COLOR || self.camera_var_pub("hue").const_val().is_some()
    }

    fn prepare_effect_vars(&mut self, project: &Project, funcs: &[usize]) {
        let mut writes = [false; 7];
        scan_effect_writes(&project.init, &mut writes);
        scan_effect_writes(&project.frame, &mut writes);
        for &idx in funcs {
            scan_effect_writes(&project.functions[idx].body, &mut writes);
        }
        let mut fx: [Option<SExpr>; 7] = std::array::from_fn(|_| None);
        for (i, write) in writes.iter().enumerate() {
            if *write {
                let var = self.temp(&format!("fx_{i}"), &format!("~fx{i}"), false);
                fx[i] = Some(if i == EFF_COLOR {
                    self.color_effect(var)
                } else {
                    var
                });
            }
        }
        self.fx = Rc::new(fx);
    }

    /// Effect で書いた値を、一時変数にも残す。
    pub(crate) fn store_effect_var(&mut self, i: usize, value: SExpr) -> Option<SStmt> {
        self.fx[i].as_ref()?;
        let var = self.temp(&format!("fx_{i}"), &format!("~fx{i}"), false);
        Some(self.set_temp(&var, value))
    }

    fn effect_var_resets(&mut self) -> Vec<SStmt> {
        (0..7)
            .filter_map(|i| self.store_effect_var(i, SExpr::Num(0.0)))
            .collect()
    }

    /// 効果は毎フレーム 0 から始まる。関数は、呼び出し側が効果をそろえてから呼ぶ。
    fn entry_track(&self, in_function: bool) -> Track {
        let zero = self.color_effect(SExpr::Num(0.0));
        let mut track = Track {
            ez: std::array::from_fn(|i| {
                Some(if i == EFF_COLOR {
                    zero.clone()
                } else {
                    SExpr::Num(0.0)
                })
            }),
            emitted: [Some(0.0); 7],
            synced: [true; 7],
            fx: Rc::clone(&self.fx),
        };
        if !self.effect_is_stable(EFF_COLOR) {
            track.synced[EFF_COLOR] = false;
            if in_function {
                track.emitted[EFF_COLOR] = None;
            }
        }
        if in_function {
            for (i, fx) in self.fx.iter().enumerate() {
                if fx.is_some() {
                    track.forget(i);
                }
            }
        }
        track
    }

    /// 効果を今の状態へそろえる。関数の中では呼び出し側の効果が見える。
    pub(crate) fn effect_catchup_only(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        indices: &[usize],
    ) -> Vec<SStmt> {
        let mut out = Vec::new();
        for &i in indices {
            let Some(target) = track.ez[i].clone() else {
                continue;
            };
            let const_value = match target.const_val() {
                Some(ConstVal::Num(n)) => Some(n),
                Some(other) => Some(other.to_number()),
                None => None,
            };
            let skip = (track.synced[i] && self.effect_is_stable(i))
                || (ctx.in_loop == 0 && const_value.is_some() && track.emitted[i] == const_value);
            if !skip {
                out.push(SStmt::SetEffect {
                    effect: EFF_NAMES[i],
                    value: target,
                });
            }
            track.emitted[i] = const_value;
            track.synced[i] = true;
        }
        out
    }

    /// 関数に入る前に、効果を今の状態へそろえる。関数の中では呼び出し側の効果が見える。
    pub(crate) fn effect_catchup(&mut self, ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        self.effect_catchup_only(ctx, track, &[0, 1, 2, 3, 4, 5, 6])
    }

    fn gen_call(
        &mut self,
        function: &str,
        args: &[Expr],
        outputs: &[ez_core::Output],
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        let Some(&func_idx) = self.func_by_name.get(function) else {
            self.error(format!("Function not found: {function}"));
            return Vec::new();
        };
        let Some(&def_idx) = self.def_index_of_func.get(&func_idx) else {
            // 使われていない関数は生成しない。
            return Vec::new();
        };
        let project_function = self.project().functions[func_idx].clone();
        if args.len() != project_function.params.len() {
            self.error(format!(
                "Function '{function}' has the wrong number of arguments"
            ));
        }
        let plan = self.func_plans[func_idx].clone();
        let mut out: Vec<SStmt> = Vec::new();
        let mut direct_args: Vec<SExpr> = Vec::new();
        for (i, param) in project_function.params.iter().enumerate() {
            let arg = args.get(i).cloned().unwrap_or(Expr::Text {
                value: String::new(),
            });
            match plan.params.get(param) {
                Some(ParamPlan::Backing { id, name }) => {
                    let lowered = self.lower_ez(&arg, ctx);
                    out.push(SStmt::SetVar {
                        id: id.clone(),
                        name: name.clone(),
                        value: lowered,
                    });
                }
                _ => {
                    direct_args.push(self.lower_ez(&arg, ctx));
                }
            }
        }
        for local in &project_function.locals {
            match plan.locals.get(local) {
                Some(LocalPlan::Scalar { id, name }) => {
                    out.push(SStmt::SetVar {
                        id: id.clone(),
                        name: name.clone(),
                        value: SExpr::Num(0.0),
                    });
                }
                Some(LocalPlan::List { id, name }) => {
                    out.push(SStmt::ClearList {
                        id: id.clone(),
                        name: name.clone(),
                    });
                }
                None => {}
            }
        }
        for output_name in project_function.outputs.iter() {
            if plan.outputs_always_set.contains(output_name) {
                continue;
            }
            let Some((id, name)) = plan.outputs.get(output_name) else {
                continue;
            };
            let value = SExpr::Num(0.0);
            out.push(SStmt::SetVar {
                id: id.clone(),
                name: name.clone(),
                value,
            });
        }
        if plan.draw_writes {
            out.extend(self.effect_catchup(ctx, track));
        }
        out.push(SStmt::Call {
            def: def_idx,
            args: direct_args,
        });
        for (i, output_name) in project_function.outputs.iter().enumerate() {
            let Some(output) = outputs.get(i) else {
                continue;
            };
            let Some((id, name)) = plan.outputs.get(output_name) else {
                continue;
            };
            let value = SExpr::var(id, name, false);
            let mut part = self.assign_place(ctx, &output.to, output.how, value, None);
            out.append(&mut part);
        }
        // 関数の中で効果を書いたら、戻ったあとの状態は分からないことにする。
        for (i, write) in plan.effect_writes.iter().enumerate() {
            if *write {
                track.forget(i);
                track.synced[i] = false;
            }
        }
        if plan.draw_writes {
            track.overwritten(0..4);
        }
        out
    }

    fn evaluate_param_consts(
        &self,
        project: &Project,
        used_funcs: &HashSet<usize>,
    ) -> HashMap<usize, HashMap<String, ConstVal>> {
        let mut calls = Vec::new();
        collect_call_sites(&project.init, None, &mut calls);
        collect_call_sites(&project.frame, None, &mut calls);
        for (index, function) in project.functions.iter().enumerate() {
            if used_funcs.contains(&index) {
                collect_call_sites(&function.body, Some(index), &mut calls);
            }
        }

        let mut states: HashMap<(usize, String), ParamConstState> = HashMap::new();
        let caller_values =
            |caller: Option<usize>, states: &HashMap<(usize, String), ParamConstState>| {
                let mut values = HashMap::new();
                if let Some(caller) = caller {
                    for ((func, name), state) in states {
                        if *func == caller
                            && matches!(
                                self.func_plans[caller].params.get(name),
                                Some(ParamPlan::Direct)
                            )
                            && let ParamConstState::Value(value) = state
                        {
                            values.insert(name.clone(), value.clone());
                        }
                    }
                }
                values
            };

        loop {
            let mut changed = false;
            for (caller, target_name, args) in &calls {
                let Some(&target) = self.func_by_name.get(target_name) else {
                    continue;
                };
                let values = caller_values(*caller, &states);
                for (pos, param) in project.functions[target].params.iter().enumerate() {
                    let key = (target, param.clone());
                    if matches!(states.get(&key), Some(ParamConstState::Conflict)) {
                        continue;
                    }
                    let Some(arg) = args.get(pos) else {
                        states.insert(key, ParamConstState::Conflict);
                        changed = true;
                        continue;
                    };
                    let substituted = substitute_param_consts(arg, &values);
                    let Some(value) = const_eval(&substituted) else {
                        continue;
                    };
                    match states.get(&key) {
                        None => {
                            states.insert(key, ParamConstState::Value(value));
                            changed = true;
                        }
                        Some(ParamConstState::Value(old)) if old == &value => {}
                        Some(ParamConstState::Value(_)) => {
                            states.insert(key, ParamConstState::Conflict);
                            changed = true;
                        }
                        Some(ParamConstState::Conflict) => {}
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // 最後まで読めない呼び出しが1つでもあれば定数にしない。
        for (caller, target_name, args) in &calls {
            let Some(&target) = self.func_by_name.get(target_name) else {
                continue;
            };
            let values = caller_values(*caller, &states);
            for (pos, param) in project.functions[target].params.iter().enumerate() {
                let key = (target, param.clone());
                let Some(ParamConstState::Value(value)) = states.get(&key) else {
                    continue;
                };
                let resolved = args
                    .get(pos)
                    .and_then(|arg| const_eval(&substitute_param_consts(arg, &values)));
                if resolved.as_ref() != Some(value) {
                    states.insert(key, ParamConstState::Conflict);
                }
            }
        }

        let mut out: HashMap<usize, HashMap<String, ConstVal>> = HashMap::new();
        for ((func, name), state) in states {
            if let ParamConstState::Value(value) = state {
                out.entry(func).or_default().insert(name, value);
            }
        }
        out
    }

    fn rewrite_param_consts(
        &self,
        project: &mut Project,
        consts: &HashMap<usize, HashMap<String, ConstVal>>,
    ) {
        for (func, values) in consts {
            let mut direct_only = HashMap::new();
            for (name, value) in values {
                if matches!(
                    self.func_plans[*func].params.get(name),
                    Some(ParamPlan::Direct)
                ) {
                    direct_only.insert(name.clone(), value.clone());
                }
            }
            rewrite_stmts_param_consts(&mut project.functions[*func].body, &direct_only);
        }
    }

    pub(crate) fn shared_builtin_positions(builtin: Builtin) -> &'static [usize] {
        match builtin {
            Builtin::Line => &[9, 10, 11],
            Builtin::Arc => &[10],
            Builtin::Shape => &[0, 10],
            _ => &[],
        }
    }

    pub(crate) fn shared_builtin_key(&self, builtin: Builtin, args: &[Expr]) -> Option<String> {
        let positions = Self::shared_builtin_positions(builtin);
        if positions.is_empty() {
            return None;
        }
        let mut key = format!("{builtin:?}");
        for &pos in positions {
            key.push('|');
            match args.get(pos).and_then(const_eval) {
                Some(value) => key.push_str(&format!("{value:?}")),
                None => key.push('*'),
            }
        }
        Some(key)
    }

    fn count_shared_builtin_uses(&mut self, project: &Project, used_funcs: &HashSet<usize>) {
        fn scan(g: &Gen<'_>, stmts: &[Block], counts: &mut HashMap<String, usize>) {
            for block in stmts {
                match &block.stmt {
                    Stmt::Builtin { builtin, args, .. } => {
                        let full_args = g.builtin_args(*builtin, args);
                        if let Some(key) = g.shared_builtin_key(*builtin, &full_args) {
                            *counts.entry(key).or_insert(0) += 1;
                        }
                    }
                    Stmt::If {
                        then, otherwise, ..
                    } => {
                        scan(g, then, counts);
                        scan(g, otherwise, counts);
                    }
                    Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                        scan(g, body, counts);
                    }
                    _ => {}
                }
            }
        }
        let mut counts = HashMap::new();
        scan(self, &project.init, &mut counts);
        scan(self, &project.frame, &mut counts);
        for (index, function) in project.functions.iter().enumerate() {
            if used_funcs.contains(&index) {
                scan(self, &function.body, &mut counts);
            }
        }
        self.builtin_use_counts = counts;
    }

    fn compute_integer_vars(&mut self) {
        let project = self.project().clone();
        let mut integer_vars: HashSet<String> = project
            .vars
            .iter()
            .filter(|var| !matches!(&var.kind, ez_core::VarKind::List))
            .map(|var| var.name.clone())
            .collect();
        loop {
            let before = integer_vars.len();
            self.invalidate_integer_writes(&project.init, None, &mut integer_vars);
            self.invalidate_integer_writes(&project.frame, None, &mut integer_vars);
            for (index, function) in project.functions.iter().enumerate() {
                self.invalidate_integer_writes(&function.body, Some(index), &mut integer_vars);
            }
            if integer_vars.len() == before {
                break;
            }
        }
        self.integer_vars = integer_vars;
    }

    fn invalidate_integer_writes(
        &self,
        stmts: &[Block],
        func: Option<usize>,
        integer_vars: &mut HashSet<String>,
    ) {
        for block in stmts {
            match &block.stmt {
                Stmt::Assign { to, how, value } => {
                    if self.is_shadowed(func, &to.var) || !integer_vars.contains(&to.var) {
                        continue;
                    }
                    let keeps_integer = match how {
                        Assign::Set => expr_is_integer(value, integer_vars),
                        Assign::Add | Assign::Mul => expr_is_integer(value, integer_vars),
                        Assign::Join => false,
                    };
                    if !keeps_integer {
                        integer_vars.remove(&to.var);
                    }
                }
                Stmt::Call { outputs, .. } | Stmt::Builtin { outputs, .. } => {
                    for output in outputs {
                        if !self.is_shadowed(func, &output.to.var) {
                            integer_vars.remove(&output.to.var);
                        }
                    }
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    self.invalidate_integer_writes(then, func, integer_vars);
                    self.invalidate_integer_writes(otherwise, func, integer_vars);
                }
                Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                    self.invalidate_integer_writes(body, func, integer_vars);
                }
                _ => {}
            }
        }
    }

    /// 小さい整数の範囲に絞れるコスチューム名の末尾を数える。
    pub(crate) fn small_costume_values(&self, expr: &Expr) -> Option<Vec<String>> {
        if let Some(value) = const_eval(expr) {
            return Some(vec![value.to_scratch_string()]);
        }
        let Expr::Binary {
            kind: BinaryOp::Mod,
            a,
            b,
        } = expr
        else {
            return None;
        };
        let ConstVal::Num(divisor) = const_eval(b)? else {
            return None;
        };
        if !num_is_integer(divisor) || !(1.0..=240.0).contains(&divisor) {
            return None;
        }
        if !expr_is_integer(a, &self.integer_vars) {
            return None;
        }
        let count = divisor as usize;
        Some(
            (0..count)
                .map(|n| crate::ir::format_num(n as f64))
                .collect(),
        )
    }

    /// `Queue` と `HSVA Queue` のどちらが使ったかも分けて記録する。
    pub fn record_costume_for(&mut self, expr: &Expr, ctx: &Ctx, hsva: bool) {
        let exact = std::mem::take(&mut self.costume_exact);
        let prefixes = std::mem::take(&mut self.costume_prefixes);
        let unknown = std::mem::replace(&mut self.costume_unknown, false);
        self.record_costume(expr, ctx);
        let used = if hsva {
            &mut self.hsva_costumes
        } else {
            &mut self.queue_costumes
        };
        used.exact.extend(self.costume_exact.iter().cloned());
        used.prefixes.extend(self.costume_prefixes.iter().cloned());
        used.unknown |= self.costume_unknown;
        self.costume_exact.extend(exact);
        self.costume_prefixes.extend(prefixes);
        self.costume_unknown |= unknown;
    }

    /// コスチューム名の使い方を記録する。
    fn record_costume(&mut self, expr: &Expr, ctx: &Ctx) {
        match expr {
            Expr::Text { value } => {
                if !value.is_empty() {
                    self.costume_exact.insert(value.clone());
                }
            }
            Expr::Num { value } => {
                self.costume_exact.insert(crate::ir::format_num(*value));
            }
            Expr::Binary {
                kind: BinaryOp::Join,
                a,
                b,
            } => match const_eval(a) {
                Some(prefix) => {
                    let prefix = prefix.to_scratch_string();
                    if let Some(values) = self.small_costume_values(b) {
                        for value in values {
                            self.costume_exact.insert(format!("{prefix}{value}"));
                        }
                    } else {
                        self.costume_prefixes.push(prefix);
                    }
                }
                None => {
                    if matches!(
                        **a,
                        Expr::Binary {
                            kind: BinaryOp::Join,
                            ..
                        }
                    ) {
                        self.record_costume(a, ctx);
                    } else {
                        self.costume_unknown = true;
                    }
                }
            },
            Expr::Arg { name } => {
                if let Some(func_idx) = ctx.func {
                    let function_name = self.project().functions[func_idx].name.clone();
                    let Some(param_pos) = self.project().functions[func_idx]
                        .params
                        .iter()
                        .position(|p| p == name)
                    else {
                        self.costume_unknown = true;
                        return;
                    };
                    let mut call_args: Vec<Expr> = Vec::new();
                    collect_arg_calls(
                        &self.project().init.clone(),
                        &function_name,
                        param_pos,
                        &mut call_args,
                    );
                    collect_arg_calls(
                        &self.project().frame.clone(),
                        &function_name,
                        param_pos,
                        &mut call_args,
                    );
                    for other in &self.project().functions {
                        collect_arg_calls(
                            &other.body.clone(),
                            &function_name,
                            param_pos,
                            &mut call_args,
                        );
                    }
                    if call_args.is_empty() {
                        return;
                    }
                    for arg in &call_args {
                        match const_eval(arg) {
                            Some(v) => {
                                self.costume_exact.insert(v.to_scratch_string());
                            }
                            None => {
                                // 接頭辞だけ分かる形なら、その範囲を残す。
                                self.record_costume(arg, &Ctx::top());
                            }
                        }
                    }
                } else {
                    self.costume_unknown = true;
                }
            }
            _ => {
                if const_eval(expr).is_some() {
                    if let Some(v) = const_eval(expr) {
                        self.costume_exact.insert(v.to_scratch_string());
                    }
                } else {
                    self.costume_unknown = true;
                }
            }
        }
    }

    fn camera_trig_pair(&mut self, angle: &SExpr, key: &str, desired: &str) -> (SExpr, SExpr) {
        if self.use_camera_cache && matches!(angle, SExpr::Var { .. }) {
            let cos = self.temp(&format!("{key}_cos"), &format!("{desired}cos"), true);
            let sin = self.temp(&format!("{key}_sin"), &format!("{desired}sin"), true);
            (cos, sin)
        } else {
            (
                s_math(MathOp::Cos, angle.clone()),
                s_math(MathOp::Sin, angle.clone()),
            )
        }
    }

    /// 方向の三角関数を使い回す。方向を書き換えた直後にも同じものを足す。
    fn camera_trig_refresh_stmts(&mut self) -> Vec<SStmt> {
        if !self.use_camera_cache {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (var_name, key, desired) in [
            ("camera.direction", "camdir", "~camd"),
            ("shake.direction", "shakedir", "~shd"),
        ] {
            let angle = self.camera_var_pub(var_name);
            if !matches!(angle, SExpr::Var { .. }) {
                continue;
            }
            let (cos, sin) = self.camera_trig_pair(&angle, key, desired);
            out.push(self.set_temp(&cos, s_math(MathOp::Cos, angle.clone())));
            out.push(self.set_temp(&sin, s_math(MathOp::Sin, angle)));
        }
        out
    }

    fn camera_cache_update_stmts(&mut self, var_name: &str, resolved_id: &str) -> Vec<SStmt> {
        if !self.use_camera_cache {
            return Vec::new();
        }
        let (key, desired) = match var_name {
            "camera.direction" => ("camdir", "~camd"),
            "shake.direction" => ("shakedir", "~shd"),
            _ => return Vec::new(),
        };
        let is_same_global = matches!(
            self.plans.get(var_name),
            Some(GlobalPlan::Scalar { id, .. }) if id == resolved_id
        );
        if !is_same_global {
            return Vec::new();
        }
        let angle = self.camera_var_pub(var_name);
        if !matches!(angle, SExpr::Var { .. }) {
            return Vec::new();
        }
        let (cos, sin) = self.camera_trig_pair(&angle, key, desired);
        vec![
            self.set_temp(&cos, s_math(MathOp::Cos, angle.clone())),
            self.set_temp(&sin, s_math(MathOp::Sin, angle)),
        ]
    }

    pub fn camera_transform(
        &mut self,
        x: SExpr,
        y: SExpr,
        dir: SExpr,
        size: SExpr,
    ) -> (SExpr, SExpr, SExpr, SExpr) {
        let cam_x = self.camera_var_pub("camera.x");
        let cam_y = self.camera_var_pub("camera.y");
        let cam_zoom = self.camera_var_pub("camera.zoom");
        let cam_dir = self.camera_var_pub("camera.direction");
        let sh_x = self.camera_var_pub("shake.x");
        let sh_y = self.camera_var_pub("shake.y");
        let sh_zoom = self.camera_var_pub("shake.zoom");
        let sh_dir = self.camera_var_pub("shake.direction");

        fn rotate(
            x: SExpr,
            y: SExpr,
            cos_a: SExpr,
            sin_a: SExpr,
            scale: SExpr,
            add_x: SExpr,
            add_y: SExpr,
        ) -> (SExpr, SExpr) {
            let nx = s_add(
                s_mul(
                    scale.clone(),
                    s_add(
                        s_mul(x.clone(), cos_a.clone()),
                        s_mul(y.clone(), sin_a.clone()),
                    ),
                ),
                add_x,
            );
            let ny = s_add(s_mul(scale, s_sub(s_mul(y, cos_a), s_mul(x, sin_a))), add_y);
            (nx, ny)
        }

        let (cam_cos, cam_sin) = self.camera_trig_pair(&cam_dir, "camdir", "~camd");
        let (sh_cos, sh_sin) = self.camera_trig_pair(&sh_dir, "shakedir", "~shd");
        let (x1, y1) = rotate(x, y, cam_cos, cam_sin, cam_zoom.clone(), cam_x, cam_y);
        let (x2, y2) = rotate(x1, y1, sh_cos, sh_sin, sh_zoom.clone(), sh_x, sh_y);
        let size2 = s_mul(s_mul(size, cam_zoom), sh_zoom);
        let dir2 = s_add(s_add(dir, cam_dir), sh_dir);
        (x2, y2, dir2, size2)
    }

    /// 1回のスタンプを出す。効果の設定は「前回と同じ定数なら出さない」。
    #[allow(clippy::too_many_arguments)]
    pub fn stamp_once(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        x: SExpr,
        y: SExpr,
        dir: SExpr,
        size: SExpr,
        costume: SExpr,
        color_override: Option<SExpr>,
        overrides: &EffectOverride,
    ) -> Vec<SStmt> {
        let mut targets: [Option<SExpr>; 7] = track.ez.clone();
        if let Some(c) = color_override {
            targets[EFF_COLOR] = Some(c);
        }
        if let Some(v) = &overrides.brightness {
            targets[EFF_BRIGHT] = Some(v.clone());
        }
        if let Some(v) = &overrides.ghost {
            targets[EFF_GHOST] = Some(v.clone());
        }
        if let Some(v) = &overrides.fisheye {
            targets[EFF_FISHEYE] = Some(v.clone());
        }

        // Scratch は、動かす先と大きさを、そのときのコスチュームで決めた範囲に収める。
        // 大きさのない絵を無限大にすると位置の制限が外れ、大きさに合った絵へ替えると
        // 大きさの制限が外れる。
        self.needs.size_trick = true;
        let helper = |name: &str| SStmt::SwitchCostume {
            costume: SExpr::Text(name.to_owned()),
        };
        // size//1 は 1.4〜150%、size//2 はそれより小さい範囲で使える。
        let fixed = size.const_val().map(|value| value.to_number());
        let fitting = match fixed {
            Some(value) if value >= 125.0 => None,
            Some(value) if value < 2.0 => Some(helper("size//2")),
            Some(_) => Some(helper("size//1")),
            None => Some(SStmt::SwitchCostume {
                costume: s_join(
                    SExpr::Text(SIZE_COSTUMES.to_owned()),
                    s_add(
                        s_lt(size.clone(), SExpr::Num(125.0)),
                        s_lt(size.clone(), SExpr::Num(2.0)),
                    ),
                ),
            }),
        };
        let inside = |value: &SExpr, limit: f64| {
            value
                .const_val()
                .is_some_and(|value| value.to_number().abs() <= limit)
        };
        let mut out: Vec<SStmt> = Vec::new();
        if fixed.is_some_and(|value| value < 125.0) && inside(&x, 240.0) && inside(&y, 180.0) {
            // 中心が画面の中なら、中心のまわりが対称な絵は位置の制限にかからない。
            out.extend(fitting);
            out.push(SStmt::SetSize { size });
            out.push(SStmt::Goto { x, y });
            out.push(SStmt::PointDir { dir });
        } else {
            out.push(helper("size//0"));
            out.push(SStmt::SetSize {
                size: SExpr::Num(f64::INFINITY),
            });
            out.push(SStmt::Goto { x, y });
            out.push(SStmt::PointDir { dir });
            out.extend(fitting);
            out.push(SStmt::SetSize { size });
        }
        for i in 0..7 {
            let Some(target) = targets[i].clone() else {
                continue;
            };
            let const_value = match target.const_val() {
                Some(ConstVal::Num(n)) => Some(n),
                Some(other) => Some(other.to_number()),
                None => None,
            };
            let same = track.ez[i].as_ref() == Some(&target);
            let skip = (same && track.synced[i] && self.effect_is_stable(i))
                || (ctx.in_loop == 0 && const_value.is_some() && track.emitted[i] == const_value);
            if !skip {
                out.push(SStmt::SetEffect {
                    effect: EFF_NAMES[i],
                    value: target,
                });
            }
            track.emitted[i] = const_value;
            track.synced[i] = same;
        }
        out.push(SStmt::SwitchCostume { costume });
        out.push(SStmt::Stamp);
        out
    }

    /// `Queue` と同じ形のスタンプ。カメラと色の分岐、透明度の飛ばし込みをする。
    #[allow(clippy::too_many_arguments)]
    pub fn stamp_queue_core(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        raw: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        no_cam: &FlagSpec,
        no_color: &FlagSpec,
        overrides: &EffectOverride,
    ) -> Vec<SStmt> {
        let ghost_target = overrides
            .ghost
            .clone()
            .or_else(|| track.ez[EFF_GHOST].clone());
        if let Some(ConstVal::Num(g)) = ghost_target.as_ref().map(|e| e.const_val()).unwrap_or(None)
            && g >= 100.0
        {
            return Vec::new();
        }
        let ghost_dynamic = matches!(ghost_target, Some(ref e) if e.const_val().is_none());
        let entry = track.clone();
        let mut inner_track = track.clone();
        let stmts = match no_cam.konst {
            Some(true) => {
                self.stamp_with_color(ctx, &mut inner_track, raw, costume, no_color, overrides)
            }
            Some(false) => {
                let transformed = self.camera_transform(raw.0, raw.1, raw.2, raw.3);
                self.stamp_with_color(
                    ctx,
                    &mut inner_track,
                    transformed,
                    costume,
                    no_color,
                    overrides,
                )
            }
            None => {
                let (x, y, d, s) = raw.clone();
                let transformed = self.camera_transform(x, y, d, s);
                let mut then_track = entry.clone();
                let then_stmts = self.stamp_with_color(
                    ctx,
                    &mut then_track,
                    raw,
                    costume.clone(),
                    no_color,
                    overrides,
                );
                let mut else_track = entry.clone();
                let else_stmts = self.stamp_with_color(
                    ctx,
                    &mut else_track,
                    transformed,
                    costume,
                    no_color,
                    overrides,
                );
                inner_track = Track::merge(&then_track, &else_track);
                vec![SStmt::If {
                    cond: no_cam.expr.clone(),
                    then: then_stmts,
                    els: else_stmts,
                }]
            }
        };
        if ghost_dynamic && let Some(ghost_expr) = ghost_target {
            *track = Track::merge(&entry, &inner_track);
            return vec![SStmt::If {
                cond: s_lt(ghost_expr, SExpr::Num(100.0)),
                then: stmts,
                els: Vec::new(),
            }];
        }
        *track = inner_track;
        stmts
    }

    fn stamp_with_color(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        coords: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        no_color: &FlagSpec,
        overrides: &EffectOverride,
    ) -> Vec<SStmt> {
        match no_color.konst {
            Some(true) => self.stamp_once(
                ctx,
                track,
                coords.0,
                coords.1,
                coords.2,
                coords.3,
                costume,
                overrides.color.clone().or(Some(SExpr::Num(0.0))),
                overrides,
            ),
            Some(false) => self.stamp_once(
                ctx,
                track,
                coords.0,
                coords.1,
                coords.2,
                coords.3,
                costume,
                overrides.color.clone(),
                overrides,
            ),
            None => {
                let entry = track.clone();
                let mut then_track = entry.clone();
                let then_stmts = self.stamp_once(
                    ctx,
                    &mut then_track,
                    coords.0.clone(),
                    coords.1.clone(),
                    coords.2.clone(),
                    coords.3.clone(),
                    costume.clone(),
                    Some(SExpr::Num(0.0)),
                    overrides,
                );
                let mut else_track = entry;
                let else_stmts = self.stamp_once(
                    ctx,
                    &mut else_track,
                    coords.0,
                    coords.1,
                    coords.2,
                    coords.3,
                    costume,
                    overrides.color.clone(),
                    overrides,
                );
                *track = Track::merge(&then_track, &else_track);
                vec![SStmt::If {
                    cond: no_color.expr.clone(),
                    then: then_stmts,
                    els: else_stmts,
                }]
            }
        }
    }
}
