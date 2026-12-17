//! 命令列の実行。数値スロットは書いたところだけ、次のフレームの前に戻す。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ez_core::{BinaryOp, BlockId, Clock, DrawCommand, DrawKind, Expr, MathOp};

use crate::Value;
use crate::easing::{self, DYN, EaseIn, EaseShape, element_offset, eval_with_shape, unit_out};
use crate::error::{Diagnostic, RuntimeError};
use crate::geom::{
    Cubic, bezier_at, clamp_value, direction, distance, f32_finite, hsv_to_rgb, parse_points,
    rotate_trig, shape_kind,
};
use crate::op::{
    BatchStore, Compiled, CostumeSrc, DRAW_ARC, DRAW_HSVA, DRAW_LINE, DRAW_QUEUE, DRAW_SHAPE, Dest,
    DrawInst, HOW_ADD, HOW_JOIN, HOW_MUL, HOW_SET, OneInst, Op, PairInst, ShockInst,
};
use crate::program::ClockNow;
use crate::program::{NameKind, Program, lookup_prefix};
use crate::value::{
    BIN_ADD, BIN_DIV, BIN_MOD, BIN_MUL, BIN_SUB, CMP_EQ, CMP_GT, CMP_LT, Cell, UN_ABS, UN_ACOS,
    UN_ASIN, UN_ATAN, UN_CEIL, UN_COS, UN_EXP, UN_EXP10, UN_FLOOR, UN_LN, UN_LOG, UN_ROUND, UN_SIN,
    UN_SQRT, UN_TAN, bin_num, cell_string, cmp_flag, compare, compare_nums, contains, finite_i64,
    join_cells, letter_unit, list_index, num, number_string, scratch_atan_deg, scratch_cos,
    scratch_mod, scratch_sin, to_number, truth, truth_num, un_num, utf16_len,
};
use ez_curve::{BatchOrder, CurveKind};

/// 1 フレームで実行できる命令数。これを超えたら無限ループとみなす。
const INIT_STEP_LIMIT: u32 = 200_000_000;
const FRAME_STEP_LIMIT: u32 = 100_000_000;
const SHOCK_RB: u8 = 8;

#[derive(Default)]
struct Effects {
    color: f64,
    brightness: f64,
    ghost: f64,
    fisheye: f64,
    whirl: f64,
    pixelate: f64,
    mosaic: f64,
}

struct JoinEntry {
    _a: Cell,
    _b: Cell,
    out: Arc<str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct JoinKey {
    a_tag: u8,
    a: u64,
    b_tag: u8,
    b: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct EaseShapeKey {
    kind: u8,
    values: [u64; 6],
}

type EaseShapeCacheEntry = (EaseShapeKey, EaseShape);
type DirectionCacheEntry = ([u64; 4], f64);

struct LetterScan {
    _owner: Arc<str>,
    units: Vec<u16>,
}

/// 変換済みプログラムを、時刻を変えて繰り返し実行する。
pub struct Machine {
    program: Arc<Program>,
    nums: Vec<f64>,
    num_base: Vec<f64>,
    num_stamp: Vec<u8>,
    dirty_nums: Vec<u32>,
    vals: Vec<Cell>,
    val_base: Vec<Cell>,
    val_stamp: Vec<u8>,
    dirty_vals: Vec<u32>,
    lists: Vec<Vec<Cell>>,
    list_undo: Vec<Option<ListUndo>>,
    dirty_lists: Vec<u32>,
    nreg: Vec<f64>,
    vreg: Vec<Cell>,
    ret: Vec<u32>,
    effects: Effects,
    clock: ClockNow,
    steps: u32,
    frame_step_limit: u32,
    step_kind: &'static str,
    bezier_cache: Option<(String, Arc<[Cubic]>)>,
    trig_cache: [(u64, f64, f64); 8],
    trig_cache_len: usize,
    trig_cache_next: usize,
    ease_shape_cache: [Option<EaseShapeCacheEntry>; 64],
    direction_cache: [Option<DirectionCacheEntry>; 64],
    cam_cache: Option<Cam>,
    letter_cache: HashMap<u16, Arc<str>>,
    letter_scan: HashMap<usize, LetterScan>,
    join_cache: HashMap<JoinKey, JoinEntry>,
    diags: Vec<Diagnostic>,
    init_diags: Vec<Diagnostic>,
    miss_names: HashSet<String>,
    miss_prefix: HashSet<(u32, i64)>,
    init_miss_names: HashSet<String>,
    init_miss_prefix: HashSet<(u32, i64)>,
    init_pc: Option<u32>,
    reused_init: bool,
    #[cfg(feature = "op-counts")]
    op_counts: std::collections::BTreeMap<&'static str, u64>,
    #[cfg(feature = "op-counts")]
    ip_counts: std::collections::BTreeMap<u32, u64>,
    empty: Arc<str>,
    zero: Arc<str>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32"))]
    wasm_code: Option<Arc<Compiled>>,
}

impl Machine {
    /// `init` を 1 回実行し、その時点の変数を基準にする。
    pub fn new(program: Arc<Program>) -> Result<Self, RuntimeError> {
        let mut machine = Self::start_init(program);
        while !machine.run_init_chunk(u32::MAX)? {}
        Ok(machine)
    }

    /// `init` をまだ実行しない機械を作る。編集中の長い初期化を画面へ分けて入れる入口。
    pub fn start_init(program: Arc<Program>) -> Self {
        let mut machine = Self::blank(program);
        machine.steps = INIT_STEP_LIMIT;
        machine.step_kind = "initialization";
        let init_ip = machine.program.code.init_ip;
        machine.init_pc = Some(init_ip);
        machine
    }

    /// 中断した `init` を `budget` 個まで進める。終わったら true を返す。
    pub fn run_init_chunk(&mut self, budget: u32) -> Result<bool, RuntimeError> {
        let Some(mut pc) = self.init_pc else {
            return Ok(true);
        };
        if budget == 0 {
            return Ok(false);
        }
        let mut out = Vec::new();
        let mut steps = self.steps;
        let mut remaining = budget;
        loop {
            if remaining == 0 {
                self.init_pc = Some(pc);
                self.steps = steps;
                return Ok(false);
            }
            let ip = pc;
            if steps == 0 {
                return Err(self.step_error(ip));
            }
            steps -= 1;
            remaining -= 1;
            let Some(op) = self.program.code.ops.get(pc as usize).copied() else {
                return Err(self.internal(ip));
            };
            #[cfg(feature = "op-counts")]
            {
                *self.op_counts.entry(crate::op::op_name(op)).or_insert(0) += 1;
                *self.ip_counts.entry(ip).or_insert(0) += 1;
            }
            pc += 1;
            steps = self.exec::<false>(op, &mut pc, &mut out, ip, steps)?;
            out.clear();
            if matches!(op, Op::Stop) {
                self.init_pc = None;
                self.steps = steps;
                self.snapshot();
                return Ok(true);
            }
        }
    }

    /// `init` の入力と変数の並びが同じなら、前の機械の `init` 直後の状態を使い回す。
    /// 少しでも違えば `init` を実行し直す。
    pub fn with_program(previous: Machine, program: Arc<Program>) -> Result<Self, RuntimeError> {
        if previous.init_pc.is_some() || !previous.program.same_init(&program) {
            return Self::new(program);
        }
        let mut machine = previous;
        machine.restore();
        machine.program = program;
        #[cfg(all(feature = "wasm", target_arch = "wasm32"))]
        {
            machine.wasm_code = None;
        }
        machine
            .nreg
            .resize(machine.program.code.nregs as usize, 0.0);
        machine
            .vreg
            .resize(machine.program.code.vregs as usize, Cell::num(0.0));
        machine.ret.resize(machine.program.code.func_entry.len(), 0);
        let const_count = machine.program.code.const_count as usize;
        let consts = machine.program.code.consts[..const_count].to_vec();
        for (reg, value) in consts.into_iter().enumerate() {
            machine.nw(reg as u16, value);
        }
        machine.sync_num_regs();
        let text_count = machine.program.code.text_count as usize;
        let texts = machine.program.code.strs[..text_count].to_vec();
        for (reg, text) in texts.into_iter().enumerate() {
            machine.vw(reg as u16, Cell::Text(text));
        }
        machine.sync_val_regs();
        machine.effects = Effects::default();
        machine.bezier_cache = None;
        machine.diags = machine.init_diags.clone();
        machine.miss_names = machine.init_miss_names.clone();
        machine.miss_prefix = machine.init_miss_prefix.clone();
        machine.reused_init = true;
        Ok(machine)
    }

    /// 直前の `with_program` で `init` を使い回したか。
    pub fn reused_init(&self) -> bool {
        self.reused_init
    }

    /// 描画命令を取り出したあと、次の編集で引き継げるよう変数を `init` 直後へ戻す。
    pub fn restore_after_frame(&mut self) {
        self.restore();
    }

    #[cfg(feature = "op-counts")]
    pub fn clear_op_counts(&mut self) {
        self.op_counts.clear();
        self.ip_counts.clear();
    }

    #[cfg(feature = "op-counts")]
    pub fn op_counts(&self) -> &std::collections::BTreeMap<&'static str, u64> {
        &self.op_counts
    }

    #[cfg(feature = "op-counts")]
    pub fn op_hotspots(&self, limit: usize) -> Vec<String> {
        let mut entries: Vec<_> = self.ip_counts.iter().collect();
        entries.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        entries
            .into_iter()
            .take(limit)
            .map(|(ip, count)| {
                let block = self.block_at(*ip).map(|id| id.0).unwrap_or(0);
                let op = self
                    .program
                    .code
                    .ops
                    .get(*ip as usize)
                    .copied()
                    .map(crate::op::op_name)
                    .unwrap_or("?");
                format!("{ip}#{block}:{op}:{count}")
            })
            .collect()
    }

    /// `out` を空にして、`init` 直後の変数から `frame` を 1 回実行する。
    pub fn frame(&mut self, seconds: f64, out: &mut Vec<DrawCommand>) -> Result<(), RuntimeError> {
        self.begin_frame(seconds, out);
        self.run::<true>(self.program.code.frame_ip, out)
    }

    fn begin_frame(&mut self, seconds: f64, out: &mut Vec<DrawCommand>) {
        out.clear();
        self.restore();
        self.effects = Effects::default();
        self.clock = self.program.clock.at(seconds);
        self.steps = self.frame_step_limit;
        self.step_kind = "frame";
    }

    /// 直前のフレーム（まだフレームが無ければ `init` の直後）の値。添字は 1 から。
    pub fn value(&self, name: &str, index: Option<usize>) -> Option<Value> {
        let found = self.program.names.iter().find(|item| item.name == name)?;
        match found.kind {
            NameKind::Num(slot) => {
                if index.is_some() {
                    return None;
                }
                Some(Value::Num(self.get_num(slot)))
            }
            NameKind::Nums { base, len } => {
                let index = index?;
                if index < 1 || index as u32 > len {
                    return None;
                }
                self.nums
                    .get(base as usize + index - 1)
                    .copied()
                    .map(Value::Num)
            }
            NameKind::Val(slot) => {
                if index.is_some() {
                    return None;
                }
                Some(self.get_val(slot).to_value())
            }
            NameKind::Vals { base, len } => {
                let index = index?;
                if index < 1 || index as u32 > len {
                    return None;
                }
                self.vals.get(base as usize + index - 1).map(Cell::to_value)
            }
            NameKind::List(slot) => {
                let index = index?;
                self.lists
                    .get(slot as usize)?
                    .get(index.checked_sub(1)?)
                    .map(Cell::to_value)
            }
        }
    }

    /// 直前のフレームの状態（変数と時計）で式を計算する。引数など値が決まらないものは `None`。
    pub fn eval_expr(&self, expr: &Expr) -> Option<Value> {
        self.eval_cell(expr).map(|cell| cell.to_value())
    }

    fn eval_cell(&self, expr: &Expr) -> Option<Cell> {
        Some(match expr {
            Expr::Num { value } => Cell::Num(*value),
            Expr::Text { value } => Cell::text(value),
            Expr::Bool { value } => Cell::Bool(*value),
            Expr::Read { place } => {
                let index = match &place.index {
                    None => None,
                    Some(index) => Some(self.eval_cell(index)?),
                };
                match index {
                    None => match self.value(&place.var, None) {
                        Some(value) => value_cell(value),
                        None => {
                            if self.list_len(&place.var).is_some() {
                                Cell::text("")
                            } else {
                                return None;
                            }
                        }
                    },
                    Some(index_cell) => {
                        let len = self.list_len(&place.var)?;
                        let at = list_index(to_number(&index_cell), len)?;
                        value_cell(self.value(&place.var, Some(at + 1))?)
                    }
                }
            }
            Expr::Arg { .. } => return None,
            Expr::Clock { clock } => Cell::Num(match clock {
                Clock::Beat => self.clock.beat,
                Clock::Seconds => self.clock.seconds,
                Clock::Section => self.clock.section,
                Clock::Lyric => self.clock.lyric,
            }),
            Expr::Binary { kind, a, b } => self.eval_binary(*kind, a, b)?,
            Expr::Not { a } => Cell::Bool(!truth(&self.eval_cell(a)?)),
            Expr::Math { kind, a } => {
                Cell::Num(un_num(math_kind(*kind), to_number(&self.eval_cell(a)?)))
            }
            Expr::Length { a } => Cell::Num(utf16_len(cell_string(&self.eval_cell(a)?).as_ref())),
            Expr::ListLength { list } => Cell::Num(self.list_len(list).unwrap_or(0) as f64),
        })
    }

    fn eval_binary(&self, kind: BinaryOp, a: &Expr, b: &Expr) -> Option<Cell> {
        Some(match kind {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                let a = to_number(&self.eval_cell(a)?);
                let b = to_number(&self.eval_cell(b)?);
                let kind = match kind {
                    BinaryOp::Add => BIN_ADD,
                    BinaryOp::Sub => BIN_SUB,
                    BinaryOp::Mul => BIN_MUL,
                    BinaryOp::Div => BIN_DIV,
                    _ => BIN_MOD,
                };
                Cell::Num(bin_num(kind, a, b))
            }
            BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Eq => {
                let a = self.eval_cell(a)?;
                let b = self.eval_cell(b)?;
                let kind = match kind {
                    BinaryOp::Lt => CMP_LT,
                    BinaryOp::Gt => CMP_GT,
                    _ => CMP_EQ,
                };
                Cell::Bool(cmp_flag(kind, compare(&a, &b)) != 0.0)
            }
            BinaryOp::And => {
                if !truth(&self.eval_cell(a)?) {
                    Cell::Bool(false)
                } else {
                    Cell::Bool(truth(&self.eval_cell(b)?))
                }
            }
            BinaryOp::Or => {
                if truth(&self.eval_cell(a)?) {
                    Cell::Bool(true)
                } else {
                    Cell::Bool(truth(&self.eval_cell(b)?))
                }
            }
            BinaryOp::Join => join_cells(&self.eval_cell(a)?, &self.eval_cell(b)?),
            BinaryOp::Contains => {
                let a = self.eval_cell(a)?;
                let b = self.eval_cell(b)?;
                Cell::Bool(contains(cell_string(&a).as_ref(), cell_string(&b).as_ref()))
            }
            BinaryOp::LetterOf => {
                let index = to_number(&self.eval_cell(a)?);
                let text = self.eval_cell(b)?;
                match letter_unit(index, cell_string(&text).as_ref()) {
                    Some(unit) => Cell::Text(String::from_utf16_lossy(&[unit]).into()),
                    None => Cell::text(""),
                }
            }
        })
    }

    fn list_len(&self, name: &str) -> Option<usize> {
        let found = self.program.names.iter().find(|item| item.name == name)?;
        match found.kind {
            NameKind::Nums { len, .. } | NameKind::Vals { len, .. } => Some(len as usize),
            NameKind::List(slot) => self.lists.get(slot as usize).map(Vec::len),
            _ => None,
        }
    }

    /// コスチュームが見つからなかった記録。同じ名前は 1 回だけ入る。
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diags
    }

    /// 上限へ達するテストを短くする。作品の実行では既定値のままにする。
    #[doc(hidden)]
    pub fn set_frame_step_limit_for_test(&mut self, limit: u32) {
        self.frame_step_limit = limit;
    }

    fn blank(program: Arc<Program>) -> Self {
        let zero: Arc<str> = Arc::from("0");
        let nums = program.num_init.clone();
        let vals = program
            .val_text
            .iter()
            .map(|text| {
                if *text {
                    Cell::Text(Arc::clone(&zero))
                } else {
                    Cell::num(0.0)
                }
            })
            .collect::<Vec<_>>();
        let lists = vec![Vec::new(); program.list_count as usize];
        let nregs = program.code.nregs as usize;
        let vregs = program.code.vregs as usize;
        let mut machine = Self {
            ret: vec![0; program.code.func_entry.len()],
            num_base: Vec::new(),
            num_stamp: vec![0; nums.len()],
            dirty_nums: Vec::new(),
            nums,
            val_base: Vec::new(),
            val_stamp: vec![0; vals.len()],
            dirty_vals: Vec::new(),
            vals,
            list_undo: (0..lists.len()).map(|_| None).collect(),
            dirty_lists: Vec::new(),
            lists,
            nreg: vec![0.0; nregs],
            vreg: vec![Cell::num(0.0); vregs],
            effects: Effects::default(),
            clock: ClockNow {
                beat: 0.0,
                seconds: 0.0,
                section: 0.0,
                lyric: 0.0,
            },
            steps: FRAME_STEP_LIMIT,
            frame_step_limit: FRAME_STEP_LIMIT,
            step_kind: "initialization",
            bezier_cache: None,
            trig_cache: [(0.0f64.to_bits(), 1.0, 0.0); 8],
            trig_cache_len: 1,
            trig_cache_next: 1,
            ease_shape_cache: [None; 64],
            direction_cache: [None; 64],
            cam_cache: None,
            letter_cache: HashMap::new(),
            letter_scan: HashMap::new(),
            join_cache: HashMap::new(),
            diags: Vec::new(),
            init_diags: Vec::new(),
            miss_names: HashSet::new(),
            miss_prefix: HashSet::new(),
            init_miss_names: HashSet::new(),
            init_miss_prefix: HashSet::new(),
            init_pc: None,
            reused_init: false,
            #[cfg(feature = "op-counts")]
            op_counts: std::collections::BTreeMap::new(),
            #[cfg(feature = "op-counts")]
            ip_counts: std::collections::BTreeMap::new(),
            empty: Arc::from(""),
            zero,
            #[cfg(all(feature = "wasm", target_arch = "wasm32"))]
            wasm_code: None,
            program,
        };
        for &(slot, reg) in &machine.program.code.num_reg_slots {
            if let Some(dest) = machine.nreg.get_mut(reg as usize) {
                *dest = machine.nums[slot as usize];
            }
        }
        for &(slot, reg) in &machine.program.code.val_reg_slots {
            if let Some(dest) = machine.vreg.get_mut(reg as usize) {
                *dest = machine.vals[slot as usize].clone();
            }
        }
        machine
    }

    fn snapshot(&mut self) {
        self.num_base.clone_from(&self.nums);
        let num_reg_slots = &self.program.code.num_reg_slots;
        let nreg = &self.nreg;
        let num_base = &mut self.num_base;
        for &(slot, reg) in num_reg_slots {
            num_base[slot as usize] = nreg[reg as usize];
        }
        self.val_base.clone_from(&self.vals);
        let val_reg_slots = &self.program.code.val_reg_slots;
        let vreg = &self.vreg;
        let val_base = &mut self.val_base;
        for &(slot, reg) in val_reg_slots {
            val_base[slot as usize] = vreg[reg as usize].clone();
        }
        self.dirty_nums.clear();
        self.dirty_vals.clear();
        self.dirty_lists.clear();
        self.num_stamp.fill(0);
        self.val_stamp.fill(0);
        self.list_undo.fill_with(|| None);
        self.init_diags = self.diags.clone();
        self.init_miss_names = self.miss_names.clone();
        self.init_miss_prefix = self.miss_prefix.clone();
    }

    fn restore(&mut self) {
        for dirty_index in 0..self.dirty_nums.len() {
            let slot = self.dirty_nums[dirty_index];
            let index = slot as usize;
            if let Some(reg) = self.num_reg(slot) {
                self.nw(reg, self.num_base[index]);
            } else {
                self.nums[index] = self.num_base[index];
            }
            self.num_stamp[index] = 0;
        }
        self.dirty_nums.clear();
        for dirty_index in 0..self.dirty_vals.len() {
            let slot = self.dirty_vals[dirty_index];
            let index = slot as usize;
            let value = self.val_base[index].clone();
            if let Some(reg) = self.val_reg(slot) {
                self.vw(reg, value);
            } else {
                self.vals[index] = value;
            }
            self.val_stamp[index] = 0;
        }
        self.dirty_vals.clear();
        for &slot in &self.dirty_lists {
            let index = slot as usize;
            if let Some(ListUndo {
                original_len,
                saved,
            }) = self.list_undo[index].take()
            {
                let list = &mut self.lists[index];
                list.truncate(original_len);
                list.resize(original_len, Cell::num(0.0));
                for (at, cell) in saved {
                    if let Some(dest) = list.get_mut(at) {
                        *dest = cell;
                    }
                }
            }
        }
        self.dirty_lists.clear();
    }

    fn exec_code(&self) -> &Compiled {
        #[cfg(all(feature = "wasm", target_arch = "wasm32"))]
        if let Some(code) = &self.wasm_code {
            return code;
        }
        &self.program.code
    }

    fn run<const TRACK: bool>(
        &mut self,
        start: u32,
        out: &mut Vec<DrawCommand>,
    ) -> Result<(), RuntimeError> {
        let mut pc = start;
        // `exec` は残り回数を見ないので、メモリではなくレジスタで数える。
        let mut steps = self.steps;
        loop {
            let ip = pc;
            if steps == 0 {
                return Err(self.step_error(ip));
            }
            steps -= 1;
            let Some(op) = self.exec_code().ops.get(pc as usize).copied() else {
                return Err(self.internal(ip));
            };
            #[cfg(feature = "op-counts")]
            {
                *self.op_counts.entry(crate::op::op_name(op)).or_insert(0) += 1;
                *self.ip_counts.entry(ip).or_insert(0) += 1;
            }
            pc += 1;
            steps = self.exec::<TRACK>(op, &mut pc, out, ip, steps)?;
            if matches!(op, Op::Stop) {
                break;
            }
        }
        Ok(())
    }

    fn exec<const TRACK: bool>(
        &mut self,
        op: Op,
        pc: &mut u32,
        out: &mut Vec<DrawCommand>,
        ip: u32,
        steps: u32,
    ) -> Result<u32, RuntimeError> {
        match op {
            Op::Stop => {}
            Op::NImm { dst, c } => {
                let value = self.const_n(c);
                self.nw(dst, value);
            }
            Op::NCopy { dst, src } => self.nw(dst, self.nr(src)),
            Op::NLoad { dst, slot } => self.nw(dst, self.get_num(slot)),
            Op::NStore { slot, src } => self.set_num::<TRACK>(slot, self.nr(src)),
            Op::NStoreFixed { slot, reg, src } => {
                let value = self.nr(src);
                self.set_fixed_num::<TRACK>(slot, reg, value);
            }
            Op::NMove { dst, src } => {
                let value = self.get_num(src);
                self.set_num::<TRACK>(dst, value);
            }
            Op::NBinStore { kind, slot, a, b } => {
                let value = bin_num(kind, self.nr(a), self.nr(b));
                self.set_num::<TRACK>(slot, value);
            }
            Op::NBinStoreFixed {
                kind,
                slot,
                reg,
                a,
                b,
            } => {
                let value = bin_num(kind, self.nr(a), self.nr(b));
                self.set_fixed_num::<TRACK>(slot, reg, value);
            }
            Op::NBinHowFixed {
                kind,
                how,
                slot,
                reg,
                a,
                b,
            } => {
                let value = num(bin_num(kind, self.nr(a), self.nr(b)));
                let current = num(self.nr(reg));
                let next = if how == HOW_ADD {
                    current + value
                } else {
                    current * value
                };
                self.set_fixed_num::<TRACK>(slot, reg, next);
            }
            Op::NAddTo { slot, src } => {
                let next = num(self.get_num(slot)) + num(self.nr(src));
                self.set_num::<TRACK>(slot, next);
            }
            Op::NAddToFixed { slot, reg, src } => {
                let next = num(self.nr(reg)) + num(self.nr(src));
                self.set_fixed_num::<TRACK>(slot, reg, next);
            }
            Op::NAddToFixed2 {
                slot_a,
                reg_a,
                src_a,
                slot_b,
                reg_b,
                src_b,
            } => {
                let next = num(self.nr(reg_a)) + num(self.nr(src_a));
                self.set_fixed_num::<TRACK>(slot_a, reg_a, next);
                let next = num(self.nr(reg_b)) + num(self.nr(src_b));
                self.set_fixed_num::<TRACK>(slot_b, reg_b, next);
            }
            Op::NMulTo { slot, src } => {
                let next = num(self.get_num(slot)) * num(self.nr(src));
                self.set_num::<TRACK>(slot, next);
            }
            Op::NMulToFixed { slot, reg, src } => {
                let next = num(self.nr(reg)) * num(self.nr(src));
                self.set_fixed_num::<TRACK>(slot, reg, next);
            }
            Op::NLoadAt {
                dst,
                base,
                len,
                idx,
            } => self.nw(dst, self.load_num_at(base, len, idx).unwrap_or(0.0)),
            Op::NLoadAtBin {
                kind,
                dst,
                base,
                len,
                a,
                b,
            } => {
                let index = bin_num(kind, self.nr(a), self.nr(b));
                let value = self
                    .elem_raw(base, len, index)
                    .map(|slot| self.raw_num(slot))
                    .unwrap_or(0.0);
                self.nw(dst, value);
            }
            Op::NStoreAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(at) = self.elem(base, len, idx) {
                    self.set_num::<TRACK>(at, self.nr(src));
                }
            }
            Op::NAddAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(at) = self.elem(base, len, idx) {
                    let next = num(self.raw_num(at)) + num(self.nr(src));
                    self.set_num::<TRACK>(at, next);
                }
            }
            Op::NMulAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(at) = self.elem(base, len, idx) {
                    let next = num(self.raw_num(at)) * num(self.nr(src));
                    self.set_num::<TRACK>(at, next);
                }
            }
            Op::NBin { kind, dst, a, b } => self.nw(dst, bin_num(kind, self.nr(a), self.nr(b))),
            Op::NBin3 {
                outer,
                inner,
                inner_left,
                dst,
                a,
                b,
                c,
            } => {
                let inner = bin_num(inner, self.nr(a), self.nr(b));
                let value = if inner_left != 0 {
                    bin_num(outer, inner, self.nr(c))
                } else {
                    bin_num(outer, self.nr(c), inner)
                };
                self.nw(dst, value);
            }
            Op::NBin4 {
                outer,
                left,
                right,
                dst,
                a,
                b,
                c,
                d,
            } => {
                let left = bin_num(left, self.nr(a), self.nr(b));
                let right = bin_num(right, self.nr(c), self.nr(d));
                self.nw(dst, bin_num(outer, left, right));
            }
            Op::NBinVar {
                kind,
                dst,
                a,
                b,
                slots,
            } => {
                let a = if slots & 1 != 0 {
                    self.get_num(u32::from(a))
                } else {
                    self.nr(a)
                };
                let b = if slots & 2 != 0 {
                    self.get_num(u32::from(b))
                } else {
                    self.nr(b)
                };
                self.nw(dst, bin_num(kind, a, b));
            }
            Op::NBinVal {
                kind,
                dst,
                a,
                b,
                vals,
            } => {
                let a = if vals & 1 != 0 {
                    to_number(self.vref(a))
                } else {
                    self.nr(a)
                };
                let b = if vals & 2 != 0 {
                    to_number(self.vref(b))
                } else {
                    self.nr(b)
                };
                self.nw(dst, bin_num(kind, a, b));
            }
            Op::NBinLoadAt {
                kind,
                index_kind,
                dst,
                value: value_dst,
                base,
                len,
                a,
                b,
                other,
                array_first,
            } => {
                let index = bin_num(index_kind, self.nr(a), self.nr(b));
                let value = self
                    .elem_raw(base, len, index)
                    .map(|slot| self.raw_num(slot))
                    .unwrap_or(0.0);
                self.nw(value_dst, value);
                let other = self.nr(other);
                let (left, right) = if array_first != 0 {
                    (value, other)
                } else {
                    (other, value)
                };
                self.nw(dst, bin_num(kind, left, right));
            }
            Op::NUn { kind, dst, a } => self.nw(dst, un_num(kind, self.nr(a))),
            Op::NCmp { kind, dst, a, b } => {
                self.nw(dst, cmp_flag(kind, compare_nums(self.nr(a), self.nr(b))))
            }
            Op::NCmpVar {
                kind,
                dst,
                a,
                b,
                slots,
            } => {
                let a = if slots & 1 != 0 {
                    self.get_num(u32::from(a))
                } else {
                    self.nr(a)
                };
                let b = if slots & 2 != 0 {
                    self.get_num(u32::from(b))
                } else {
                    self.nr(b)
                };
                self.nw(dst, cmp_flag(kind, compare_nums(a, b)));
            }
            Op::NCmpVal {
                kind,
                dst,
                a,
                b,
                vals,
            } => {
                let a = if vals & 1 != 0 {
                    to_number(self.vref(a))
                } else {
                    self.nr(a)
                };
                let b = if vals & 2 != 0 {
                    to_number(self.vref(b))
                } else {
                    self.nr(b)
                };
                self.nw(dst, cmp_flag(kind, compare_nums(a, b)));
            }
            Op::NRepeat { counter, limit, ip } => {
                let next = bin_num(BIN_ADD, self.nr(counter), 1.0);
                self.nw(counter, next);
                if compare_nums(next, self.nr(limit)) < 0 {
                    *pc = ip;
                }
            }
            Op::NTruth { dst, src } => self.nw(dst, f64::from(truth_num(self.nr(src)))),
            Op::Jump(ip) => *pc = ip,
            Op::JumpIf { r, ip } => {
                if truth_num(self.nr(r)) {
                    *pc = ip;
                }
            }
            Op::JumpIfNot { r, ip } => {
                if !truth_num(self.nr(r)) {
                    *pc = ip;
                }
            }
            Op::JumpCmpIf { kind, a, b, ip } => {
                if cmp_flag(kind, compare_nums(self.nr(a), self.nr(b))) != 0.0 {
                    *pc = ip;
                }
            }
            Op::JumpCmpIfNot { kind, a, b, ip } => {
                if cmp_flag(kind, compare_nums(self.nr(a), self.nr(b))) == 0.0 {
                    *pc = ip;
                }
            }
            Op::JumpCmpNumAtIf { cmp, ip } => {
                if self.num_at_cmp(cmp) {
                    *pc = ip;
                }
            }
            Op::JumpCmpNumAtIfNot { cmp, ip } => {
                if !self.num_at_cmp(cmp) {
                    *pc = ip;
                }
            }
            Op::JumpContainsIf { hay, needle, ip } => {
                if self.contains_regs(hay, needle) {
                    *pc = ip;
                }
            }
            Op::JumpContainsIfNot { hay, needle, ip } => {
                if !self.contains_regs(hay, needle) {
                    *pc = ip;
                }
            }
            Op::JumpVIf { r, ip } => {
                if truth(self.vref(r)) {
                    *pc = ip;
                }
            }
            Op::JumpVIfNot { r, ip } => {
                if !truth(self.vref(r)) {
                    *pc = ip;
                }
            }
            Op::VImm { dst, s } => self.vw(dst, Cell::Text(self.str_at(s))),
            Op::VBool { dst, v } => self.vw(dst, Cell::Bool(v != 0)),
            Op::VFromNum { dst, src } => self.vw(dst, Cell::Num(self.nr(src))),
            Op::VFromFlag { dst, src } => self.vw(dst, Cell::Bool(truth_num(self.nr(src)))),
            Op::VToNum { dst, src } => self.nw(dst, to_number(self.vref(src))),
            Op::VLoad { dst, slot } => self.vw(dst, self.get_val(slot)),
            Op::VStore { slot, src } => self.set_val::<TRACK>(slot, self.vr(src)),
            Op::VMove { dst, src } => {
                let value = self.get_val(src);
                self.set_val::<TRACK>(dst, value);
            }
            Op::VLoadNumAt {
                dst,
                base,
                len,
                idx,
            } => {
                let cell = match self.elem(base, len, idx) {
                    Some(slot) => Cell::Num(self.raw_num(slot)),
                    None => Cell::Text(Arc::clone(&self.empty)),
                };
                self.vw(dst, cell);
            }
            Op::VAddTo { slot, src } => {
                let next = num(to_number(self.val_ref(slot))) + num(self.nr(src));
                self.set_val::<TRACK>(slot, Cell::Num(next));
            }
            Op::VMulTo { slot, src } => {
                let next = num(to_number(self.val_ref(slot))) * num(self.nr(src));
                self.set_val::<TRACK>(slot, Cell::Num(next));
            }
            Op::VJoinTo { slot, src } => {
                let joined = join_cells(self.val_ref(slot), self.vref(src));
                self.set_val::<TRACK>(slot, joined);
            }
            Op::VJoin { dst, a, b } => {
                let a = self.vr(a);
                let b = self.vr(b);
                let joined = self.join_cached(&a, &b);
                self.vw(dst, joined);
            }
            Op::VJoinMixed { dst, a, b, nums } => {
                let a = if nums & 1 != 0 {
                    Cell::Num(self.nr(a))
                } else {
                    self.vr(a)
                };
                let b = if nums & 2 != 0 {
                    Cell::Num(self.nr(b))
                } else {
                    self.vr(b)
                };
                let joined = self.join_cached(&a, &b);
                self.vw(dst, joined);
            }
            Op::VCmp { kind, dst, a, b } => {
                let order = compare(self.vref(a), self.vref(b));
                self.nw(dst, cmp_flag(kind, order));
            }
            Op::VTruth { dst, src } => self.nw(dst, f64::from(truth(self.vref(src)))),
            Op::VLen { dst, src } => {
                let len = with_cell_str(self.vref(src), crate::value::utf16_len);
                self.nw(dst, len);
            }
            Op::VLetter { dst, s, i } => {
                let index = self.nr(i);
                let text = match self.vref(s) {
                    Cell::Text(text) => Some(Arc::clone(text)),
                    _ => None,
                };
                let unit = if let Some(text) = text {
                    self.letter_unit_cached(index, text)
                } else {
                    with_cell_str(self.vref(s), |text| crate::value::letter_unit(index, text))
                };
                let letter = match unit {
                    Some(unit) => self.letter_cell(unit),
                    None => Cell::Text(Arc::clone(&self.empty)),
                };
                self.vw(dst, letter);
            }
            Op::VContains { dst, hay, needle } => {
                let yes = self.contains_regs(hay, needle);
                self.nw(dst, f64::from(yes));
            }
            Op::VLoadAt {
                dst,
                base,
                len,
                idx,
            } => {
                let cell = match self.elem(base, len, idx) {
                    Some(slot) => self.get_val(slot),
                    None => Cell::Text(Arc::clone(&self.empty)),
                };
                self.vw(dst, cell);
            }
            Op::VStoreAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    self.set_val::<TRACK>(slot, self.vr(src));
                }
            }
            Op::VAddAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    let next = num(to_number(self.val_ref(slot))) + num(self.nr(src));
                    self.set_val::<TRACK>(slot, Cell::Num(next));
                }
            }
            Op::VMulAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    let next = num(to_number(self.val_ref(slot))) * num(self.nr(src));
                    self.set_val::<TRACK>(slot, Cell::Num(next));
                }
            }
            Op::VJoinAt {
                base,
                len,
                idx,
                src,
            } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    let joined = join_cells(self.val_ref(slot), self.vref(src));
                    self.set_val::<TRACK>(slot, joined);
                }
            }
            Op::LLen { dst, list } => {
                let len = self.lists.get(list as usize).map(Vec::len).unwrap_or(0);
                self.nw(dst, len as f64);
            }
            Op::LLoad { dst, list, idx } => self.vw(dst, self.list_get(list, idx)),
            Op::LLoadNum { dst, list, idx } => {
                self.nw(dst, to_number(self.list_ref(list, idx)));
            }
            Op::LLoadNumBin {
                kind,
                dst,
                list,
                a,
                b,
            } => {
                let index = bin_num(kind, self.nr(a), self.nr(b));
                self.nw(dst, to_number(self.list_ref_raw(list, index)));
            }
            Op::LStore { list, idx, src } => self.list_set::<TRACK>(list, idx, self.vr(src)),
            Op::LAdd { list, idx, src } => {
                let next = num(to_number(self.list_ref(list, idx))) + num(self.nr(src));
                self.list_set::<TRACK>(list, idx, Cell::Num(next));
            }
            Op::LMul { list, idx, src } => {
                let next = num(to_number(self.list_ref(list, idx))) * num(self.nr(src));
                self.list_set::<TRACK>(list, idx, Cell::Num(next));
            }
            Op::LJoin { list, idx, src } => {
                let joined = join_cells(self.list_ref(list, idx), self.vref(src));
                self.list_set::<TRACK>(list, idx, joined);
            }
            Op::LPush { list, src } => self.list_push::<TRACK>(list, self.vr(src)),
            Op::LClear { list } => self.list_clear::<TRACK>(list),
            Op::ZeroNum { slot } => self.set_num::<TRACK>(slot, 0.0),
            Op::ZeroVal { slot, text } => {
                let cell = if text == 0 {
                    Cell::num(0.0)
                } else {
                    Cell::Text(Arc::clone(&self.zero))
                };
                self.set_val::<TRACK>(slot, cell);
            }
            Op::Clock { dst, kind } => self.nw(dst, self.clock_kind(kind)),
            Op::Call(index) => {
                let Some(inst) = self.exec_code().calls.get(index as usize).cloned() else {
                    return Err(self.internal(ip));
                };
                self.call_moves::<TRACK>(&inst);
                let func = inst.func;
                let Some(entry) = self.exec_code().func_entry.get(func as usize).copied() else {
                    return Err(self.internal(ip));
                };
                if let Some(slot) = self.ret.get_mut(func as usize) {
                    *slot = *pc;
                }
                *pc = entry;
            }
            Op::Return { func } => {
                *pc = self.ret.get(func as usize).copied().unwrap_or(0);
            }
            Op::Ease(index) => {
                let Some(inst) = self.exec_code().eases.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_ease::<TRACK>(inst);
            }
            Op::Batch(index) => {
                let Some(inst) = self.exec_code().batches.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                return self.exec_batch::<TRACK>(inst, ip, steps);
            }
            Op::Bezier(index) => {
                let Some(inst) = self.exec_code().beziers.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_bezier::<TRACK>(inst);
            }
            Op::Rotate(index) => {
                let Some(inst) = self.exec_code().rotates.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_rotate::<TRACK>(inst);
            }
            Op::Distance(index) => {
                let Some(inst) = self.exec_code().distances.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_one::<TRACK>(
                    inst,
                    distance(
                        self.nr(inst.a),
                        self.nr(inst.b),
                        self.nr(inst.c),
                        self.nr(inst.d),
                    ),
                );
            }
            Op::Direction(index) => {
                let Some(inst) = self.exec_code().directions.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                let value = self.direction_cached(
                    self.nr(inst.a),
                    self.nr(inst.b),
                    self.nr(inst.c),
                    self.nr(inst.d),
                );
                self.exec_one::<TRACK>(inst, value);
            }
            Op::ClampB(index) => {
                let Some(inst) = self.exec_code().clamps.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_one::<TRACK>(
                    inst,
                    clamp_value(self.nr(inst.a), self.nr(inst.b), self.nr(inst.c)),
                );
            }
            Op::Draw(index) => {
                let Some(inst) = self.exec_code().draws.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_draw(inst, out);
            }
            Op::Shock(index) => {
                let Some(inst) = self.exec_code().shocks.get(index as usize).copied() else {
                    return Err(self.internal(ip));
                };
                self.exec_shock(inst, out);
            }
            Op::Effect { mode, r } => {
                self.effects.color = num(self.nr(r[0]));
                self.effects.brightness = num(self.nr(r[1]));
                self.effects.ghost = num(self.nr(r[2]));
                if mode == 0 {
                    self.effects.fisheye = num(self.nr(r[3]));
                    self.effects.whirl = num(self.nr(r[4]));
                    self.effects.pixelate = num(self.nr(r[5]));
                    self.effects.mosaic = num(self.nr(r[6]));
                }
            }
        }
        Ok(steps)
    }

    fn eval_ease(&mut self, kind: CurveKind, input: EaseIn) -> (f64, f64, f64) {
        let shape = self.ease_shape(kind, input);
        eval_with_shape(kind, input, shape)
    }

    fn ease_shape(&mut self, kind: CurveKind, input: EaseIn) -> EaseShape {
        let key = EaseShapeKey {
            kind: kind as u8,
            values: [
                num(input.beat).to_bits(),
                num(input.start).to_bits(),
                num(input.length).to_bits(),
                num(input.offset).to_bits(),
                num(input.power).to_bits(),
                num(input.speed).to_bits(),
            ],
        };
        let mut mix = u64::from(key.kind);
        for part in key.values {
            mix = mix.rotate_left(17) ^ part;
        }
        let at = (mix as usize) & (self.ease_shape_cache.len() - 1);
        if let Some((cached, shape)) = self.ease_shape_cache[at]
            && cached == key
        {
            return shape;
        }
        let shape = easing::shape(kind, input);
        self.ease_shape_cache[at] = Some((key, shape));
        shape
    }

    fn call_moves<const TRACK: bool>(&mut self, inst: &crate::op::CallInst) {
        for mv in &inst.moves {
            match *mv {
                crate::op::CallMove::Num { slot, src } => {
                    let value = self.nr(src);
                    if self.get_num(slot).to_bits() != value.to_bits() {
                        self.set_num::<TRACK>(slot, value);
                    }
                }
                crate::op::CallMove::NumVal { slot, src } => {
                    let value = to_number(self.vref(src));
                    if self.get_num(slot).to_bits() != value.to_bits() {
                        self.set_num::<TRACK>(slot, value);
                    }
                }
                crate::op::CallMove::Val { slot, src } => {
                    if !same_cell(self.vref(src), self.val_ref(slot)) {
                        let value = self.vr(src);
                        self.set_val::<TRACK>(slot, value);
                    }
                }
                crate::op::CallMove::ValNum { slot, src } => {
                    let value = Cell::Num(self.nr(src));
                    if !same_cell(&value, self.val_ref(slot)) {
                        self.set_val::<TRACK>(slot, value);
                    }
                }
            }
        }
    }

    fn exec_ease<const TRACK: bool>(&mut self, inst: crate::op::EaseInst) {
        let input = self.ease_in(inst);
        self.exec_ease_input::<TRACK>(inst, input);
    }

    fn exec_ease_input<const TRACK: bool>(&mut self, inst: crate::op::EaseInst, input: EaseIn) {
        let Some(kind) = self.ease_kind(inst.kind, inst.kind_reg) else {
            self.apply_num::<TRACK>(inst.dest, inst.how, 0.0);
            return;
        };
        let (value, inn, outn) = self.eval_ease(kind, input);
        if inst.how == HOW_MUL && kind == CurveKind::InOut {
            let current = num(self.dest_num(inst.dest));
            self.dest_set_num::<TRACK>(inst.dest, current * num(inn) + num(outn));
        } else {
            self.apply_num::<TRACK>(inst.dest, inst.how, value);
        }
    }

    fn exec_batch<const TRACK: bool>(
        &mut self,
        inst: crate::op::BatchInst,
        ip: u32,
        mut steps: u32,
    ) -> Result<u32, RuntimeError> {
        let count = un_num(UN_ROUND, self.nr(inst.count));
        let len = match inst.store {
            BatchStore::Num { len, .. } | BatchStore::Val { len, .. } => len as usize,
            BatchStore::List { id } => self.lists.get(id as usize).map(Vec::len).unwrap_or(0),
        };
        let count = count.min(len as f64);
        let start = num(self.nr(inst.start_index)).floor();
        let Some(kind) = self.ease_kind(inst.kind, inst.kind_reg) else {
            return Ok(steps);
        };
        let Some(order) = self.batch_order(inst.order, inst.order_reg) else {
            return Ok(steps);
        };
        let mut n = 0.0;
        while n < count {
            if steps == 0 {
                return Err(self.step_error(ip));
            }
            steps -= 1;
            let offset = element_offset(
                order,
                n,
                count,
                self.nr(inst.offset),
                self.nr(inst.step),
                self.nr(inst.offset_power),
            );
            let (value, inn, outn) = self.eval_ease(
                kind,
                EaseIn {
                    beat: self.clock.beat,
                    start: self.nr(inst.start),
                    length: self.nr(inst.length),
                    from: self.nr(inst.from),
                    to: self.nr(inst.to),
                    offset,
                    power: self.nr(inst.power),
                    speed: self.nr(inst.speed),
                },
            );
            self.write_indexed::<TRACK>(inst.store, start + n, inst.how, kind, (value, inn, outn));
            n += 1.0;
        }
        Ok(steps)
    }

    fn write_indexed<const TRACK: bool>(
        &mut self,
        store: BatchStore,
        index: f64,
        how: u8,
        kind: CurveKind,
        values: (f64, f64, f64),
    ) {
        let (value, inn, outn) = values;
        let len = match store {
            BatchStore::Num { len, .. } | BatchStore::Val { len, .. } => len as usize,
            BatchStore::List { id } => self.lists.get(id as usize).map(Vec::len).unwrap_or(0),
        };
        let Some(at) = list_index(index, len) else {
            return;
        };
        let dest = match store {
            BatchStore::Num { base, .. } => Dest::Num(base + at as u32),
            BatchStore::Val { base, .. } => Dest::Val(base + at as u32),
            BatchStore::List { id } => {
                if how == HOW_MUL && kind == CurveKind::InOut {
                    let current = num(to_number(&self.lists[id as usize][at]));
                    self.backup_list_cell::<TRACK>(id, at);
                    self.lists[id as usize][at] = Cell::Num(current * num(inn) + num(outn));
                    return;
                }
                self.write_list_cell::<TRACK>(id, at, how, value);
                return;
            }
        };
        if how == HOW_MUL && kind == CurveKind::InOut {
            let current = num(self.dest_num(dest));
            self.dest_set_num::<TRACK>(dest, current * num(inn) + num(outn));
        } else {
            self.apply_num::<TRACK>(dest, how, value);
        }
    }

    fn write_list_cell<const TRACK: bool>(&mut self, id: u32, at: usize, how: u8, value: f64) {
        let next = {
            let Some(list) = self.lists.get(id as usize) else {
                return;
            };
            let Some(cell) = list.get(at) else {
                return;
            };
            match how {
                HOW_SET => Cell::Num(value),
                HOW_ADD => Cell::Num(num(to_number(cell)) + num(value)),
                HOW_MUL => Cell::Num(num(to_number(cell)) * num(value)),
                HOW_JOIN => join_cells(cell, &Cell::Num(value)),
                _ => return,
            }
        };
        self.backup_list_cell::<TRACK>(id, at);
        self.lists[id as usize][at] = next;
    }

    fn exec_bezier<const TRACK: bool>(&mut self, inst: crate::op::BezierInst) {
        let t = self.nr(inst.t);
        let (x, y) = if inst.points_const == u32::MAX {
            let cell = self.vreg.get(inst.points as usize).unwrap_or(&ZERO_CELL);
            let cache = &mut self.bezier_cache;
            let segments = with_cell_str(cell, |text| bezier_segments(cache, text));
            bezier_at(&segments, t)
        } else {
            let Some(segments) = self.exec_code().curves.get(inst.points_const as usize) else {
                return;
            };
            let segments = Arc::clone(segments);
            bezier_at(&segments, t)
        };
        self.apply_num::<TRACK>(inst.x, inst.x_how, x);
        self.apply_num::<TRACK>(inst.y, inst.y_how, y);
    }

    fn direction_cached(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
        let key = [
            num(x1).to_bits(),
            num(y1).to_bits(),
            num(x2).to_bits(),
            num(y2).to_bits(),
        ];
        let mut mix = key[0];
        for part in &key[1..] {
            mix = mix.rotate_left(17) ^ part;
        }
        let at = (mix as usize) & (self.direction_cache.len() - 1);
        if let Some((cached, value)) = self.direction_cache[at]
            && cached == key
        {
            return value;
        }
        let value = direction(x1, y1, x2, y2);
        self.direction_cache[at] = Some((key, value));
        value
    }

    fn trig(&mut self, angle: f64) -> (f64, f64) {
        let key = angle.to_bits();
        for entry in &self.trig_cache[..self.trig_cache_len] {
            if entry.0 == key {
                return (entry.1, entry.2);
            }
        }
        let value = (scratch_cos(angle), scratch_sin(angle));
        let at = if self.trig_cache_len < self.trig_cache.len() {
            let at = self.trig_cache_len;
            self.trig_cache_len += 1;
            at
        } else {
            let at = self.trig_cache_next;
            self.trig_cache_next = (self.trig_cache_next + 1) % self.trig_cache.len();
            at
        };
        self.trig_cache[at] = (key, value.0, value.1);
        value
    }

    fn exec_rotate<const TRACK: bool>(&mut self, inst: PairInst) {
        let (x, y) = if inst.angle_const != 0 {
            rotate_trig(
                num(self.nr(inst.a)),
                num(self.nr(inst.b)),
                inst.cos,
                inst.sin,
                num(self.nr(inst.d)),
            )
        } else {
            let x = num(self.nr(inst.a));
            let y = num(self.nr(inst.b));
            let angle = num(self.nr(inst.c));
            let scale = num(self.nr(inst.d));
            let (cos, sin) = self.trig(angle);
            rotate_trig(x, y, cos, sin, scale)
        };
        self.apply_num::<TRACK>(inst.x, inst.x_how, x);
        self.apply_num::<TRACK>(inst.y, inst.y_how, y);
    }

    fn exec_one<const TRACK: bool>(&mut self, inst: OneInst, value: f64) {
        self.apply_num::<TRACK>(inst.dest, inst.how, value);
    }

    fn exec_draw(&mut self, inst: DrawInst, out: &mut Vec<DrawCommand>) {
        let len = match inst.op {
            DRAW_QUEUE => 6,
            DRAW_HSVA | DRAW_SHAPE => 10,
            DRAW_LINE => 12,
            DRAW_ARC => 11,
            _ => 0,
        };
        let mut r = [0.0; 12];
        for i in 0..len {
            r[i] = self.nr(inst.r[i]);
        }
        if let CostumeSrc::Prefix { num, .. } = inst.costume {
            r[10] = self.nr(num);
        }
        self.exec_draw_values(inst, out, r);
    }

    fn exec_draw_values(&mut self, inst: DrawInst, out: &mut Vec<DrawCommand>, r: [f64; 12]) {
        match inst.op {
            DRAW_QUEUE | DRAW_HSVA => self.draw_costume(inst, out, &r),
            DRAW_LINE => self.draw_line(inst, out, &r),
            DRAW_ARC => self.draw_arc(inst, out, &r),
            DRAW_SHAPE => self.draw_shape(inst, out, &r),
            _ => {}
        }
    }

    fn draw_costume(&mut self, inst: DrawInst, out: &mut Vec<DrawCommand>, r: &[f64; 12]) {
        let Some(costume) = self.costume_of(inst.costume, inst.block, r[10]) else {
            return;
        };
        let no_camera = truth_num(r[4]);
        let (x, y, scale) = self.map_xy(r[0], r[1], no_camera);
        let size = num(r[3]) * scale;
        let mut direction = num(r[2]);
        if !no_camera {
            let cam = self.cam();
            direction += cam.direction + cam.sdir;
        }
        if size == 0.0 {
            return;
        }
        let hsva = inst.op == DRAW_HSVA;
        let (_, b, c) = if hsva {
            let no_hue = truth_num(r[5]);
            let hue = if no_hue { 0.0 } else { self.hue() };
            let rgb = hsv_to_rgb(
                (num(r[6]) + hue) * 3.6,
                num(r[7]) / 100.0,
                num(r[8]) / 100.0,
            );
            let alpha = (100.0 - num(r[9])) / 100.0;
            (rgb, [0.0, 0.0, 0.0, 0.0], [rgb[0], rgb[1], rgb[2], alpha])
        } else {
            let no_color = truth_num(r[5]);
            let color = if no_color {
                0.0
            } else {
                scratch_mod((self.effects.color + self.hue()) * 2.0, 200.0)
            };
            (
                [0.0, 0.0, 0.0],
                [
                    color,
                    self.effects.fisheye,
                    self.effects.whirl,
                    self.effects.pixelate,
                ],
                [
                    self.effects.mosaic,
                    self.effects.brightness,
                    self.effects.ghost,
                    0.0,
                ],
            )
        };
        let kind = if hsva {
            DrawKind::Tint
        } else {
            DrawKind::Costume
        };
        self.push_draw(
            out,
            Paint {
                block: inst.block,
                kind,
                costume,
                a: [x, y, size, direction],
                b,
                c,
            },
        );
    }

    fn draw_line(&mut self, inst: DrawInst, out: &mut Vec<DrawCommand>, r: &[f64; 12]) {
        let width0 = num(r[4]);
        if width0 <= 0.0 {
            return;
        }
        let no_camera = truth_num(r[11]);
        let raw_x1 = num(r[0]);
        let raw_y1 = num(r[1]);
        let raw_x2 = num(r[2]);
        let raw_y2 = num(r[3]);
        let (x1, y1, scale) = self.map_xy(raw_x1, raw_y1, no_camera);
        let (x2, y2, _) = self.map_xy(raw_x2, raw_y2, no_camera);
        let len = distance(raw_x1, raw_y1, raw_x2, raw_y2);
        if len == 0.0 {
            return;
        }
        let width = width0 * scale;
        let shadow = truth_num(r[10]);
        let weighted = truth_num(r[9]);
        if weighted {
            let Some(color) = self.rgba(r[5], r[6], r[7], r[8]) else {
                return;
            };
            let open = scratch_atan_deg(width0 / len);
            let radius = width0.hypot(len) / 2.0 * scale;
            let mut dir = scratch_atan_deg((raw_x2 - raw_x1) / (raw_y2 - raw_y1));
            if raw_y1 > raw_y2 {
                dir += 180.0;
            }
            if !no_camera {
                let cam = self.cam();
                dir += cam.direction + cam.sdir;
            }
            self.push_arc(
                out,
                inst.block,
                [x1, y1, 0.0, radius],
                [dir - open, dir + open, 0.0, 0.0],
                color,
            );
            self.push_arc(
                out,
                inst.block,
                [x2, y2, 0.0, radius],
                [dir + 180.0 - open, dir + 180.0 + open, 0.0, 0.0],
                color,
            );
        } else if shadow {
            let ghost = if width0 < 5.0 {
                (5.0 - width0) * 20.0
            } else {
                0.0
            };
            self.push_draw(
                out,
                Paint {
                    block: inst.block,
                    kind: DrawKind::SoftLine,
                    costume: 0,
                    a: [x1, y1, x2, y2],
                    b: [(width0 + 5.0) * scale, 0.0, 0.0, 0.0],
                    c: [0.0, 0.0, 0.0, (100.0 - ghost) / 100.0],
                },
            );
        } else {
            let Some(color) = self.rgba(r[5], r[6], r[7], r[8]) else {
                return;
            };
            self.push_draw(
                out,
                Paint {
                    block: inst.block,
                    kind: DrawKind::Line,
                    costume: 0,
                    a: [x1, y1, x2, y2],
                    b: [width, 0.0, 0.0, 0.0],
                    c: color,
                },
            );
        }
    }

    fn draw_arc(&mut self, inst: DrawInst, out: &mut Vec<DrawCommand>, r: &[f64; 12]) {
        let no_camera = truth_num(r[10]);
        let (x, y, scale) = self.map_xy(r[0], r[1], no_camera);
        let (inner, outer) = nonneg_pair(num(r[4]), num(r[5]));
        let inner = inner / 2.0 * scale;
        let outer = outer / 2.0 * scale;
        if inner == outer {
            return;
        }
        let (mut start, mut end) = ordered(num(r[2]), num(r[3]));
        if end - start > 360.0 {
            start = 0.0;
            end = 360.0;
        }
        if !no_camera {
            let cam = self.cam();
            start += cam.direction + cam.sdir;
            end += cam.direction + cam.sdir;
        }
        let Some(color) = self.rgba(r[6], r[7], r[8], r[9]) else {
            return;
        };
        self.push_arc(
            out,
            inst.block,
            [x, y, inner, outer],
            [start, end, 0.0, 0.0],
            color,
        );
    }

    fn draw_shape(&mut self, inst: DrawInst, out: &mut Vec<DrawCommand>, r: &[f64; 12]) {
        let kind = if inst.shape == DYN {
            let Some(kind) = with_cell_str(self.vref(inst.shape_reg), shape_kind) else {
                return;
            };
            kind
        } else {
            u32::from(inst.shape)
        };
        let no_camera = truth_num(r[9]);
        let (x, y, scale) = self.map_xy(r[0], r[1], no_camera);
        let (inner, outer) = nonneg_pair(num(r[2]), num(r[3]));
        let inner = inner / 2.0 * scale;
        let outer = outer / 2.0 * scale;
        if inner == outer {
            return;
        }
        let mut direction = num(r[4]);
        if !no_camera {
            let cam = self.cam();
            direction += cam.direction + cam.sdir;
        }
        let Some(color) = self.rgba(r[5], r[6], r[7], r[8]) else {
            return;
        };
        self.push_draw(
            out,
            Paint {
                block: inst.block,
                kind: DrawKind::Shape,
                costume: 0,
                a: [x, y, inner, outer],
                b: [direction, f64::from(kind), 0.0, 0.0],
                c: color,
            },
        );
    }

    fn exec_shock(&mut self, inst: ShockInst, out: &mut Vec<DrawCommand>) {
        let Some(shape) = self.shock_shape(inst.shape, inst.shape_reg) else {
            return;
        };
        let start = num(self.nr(inst.start));
        let length = num(self.nr(inst.length));
        let beat = self.clock.beat;
        if !(start < beat && beat < start + length) {
            return;
        }
        let t = (beat - start) / length;
        let size = num(self.nr(inst.size));
        let grown = unit_out(t, 5.0);
        let outer = size * grown;
        let inner = if shape == SHOCK_RB {
            outer * (1.0 - (1.0 - t.sqrt()).powi(2))
        } else {
            size * unit_out(t, 3.6) * grown
        };
        let inner_angle = if shape == SHOCK_RB {
            -30.0 * (1.0 - t.sqrt())
        } else {
            0.0
        };
        let no_camera = truth_num(self.nr(inst.no_camera));
        let raw_x = num(self.nr(inst.x));
        let raw_y = num(self.nr(inst.y));
        let (base_x, base_y, scale) = self.map_xy(raw_x, raw_y, no_camera);
        let mut direction = num(self.nr(inst.direction));
        if !no_camera {
            let cam = self.cam();
            direction += cam.direction + cam.sdir;
        }
        let grid = num(self.nr(inst.grid));
        let period = if grid == 0.0 {
            0.0
        } else {
            size * grid / 100.0 * scale
        };
        let stroke = num(self.nr(inst.stroke_width));
        let Some(body) = self.rgba(
            self.nr(inst.h),
            self.nr(inst.s),
            self.nr(inst.v),
            self.nr(inst.a),
        ) else {
            return;
        };
        let base = ShockRing {
            block: inst.block,
            shape,
            x: base_x,
            y: base_y,
            scale,
            direction,
            period,
            inner_d: inner,
            outer_d: outer,
            inner_angle,
            color: body,
        };
        if !truth_num(self.nr(inst.no_shadow)) {
            let (shadow_x, shadow_y, _) = self.map_xy(raw_x + 5.0, raw_y - 5.0, no_camera);
            self.paint_shock(
                out,
                ShockRing {
                    x: shadow_x,
                    y: shadow_y,
                    color: [0.0, 0.0, 0.0, 0.1],
                    ..base
                },
            );
        }
        if stroke > 0.0
            && let Some(edge) = self.rgba(
                self.nr(inst.stroke_h),
                self.nr(inst.stroke_s),
                self.nr(inst.stroke_v),
                self.nr(inst.stroke_a),
            )
        {
            self.paint_shock(
                out,
                ShockRing {
                    color: edge,
                    ..base
                },
            );
        }
        let fill_inner = inner + stroke.max(0.0);
        let fill_outer = outer - stroke.max(0.0);
        if fill_inner < fill_outer {
            self.paint_shock(
                out,
                ShockRing {
                    inner_d: fill_inner,
                    outer_d: fill_outer,
                    color: body,
                    ..base
                },
            );
        }
    }

    fn paint_shock(&mut self, out: &mut Vec<DrawCommand>, ring: ShockRing) {
        let ShockRing {
            block,
            shape,
            x,
            y,
            scale,
            direction,
            period,
            inner_d,
            outer_d,
            inner_angle,
            color,
        } = ring;
        let (inner_d, outer_d) = nonneg_pair(inner_d, outer_d);
        let inner = inner_d / 2.0 * scale;
        let outer = outer_d / 2.0 * scale;
        if inner == outer {
            return;
        }
        if shape < 4 {
            let sweep = match shape {
                0 => 360.0,
                1 => 180.0,
                2 => 90.0,
                _ => 45.0,
            };
            let start = direction - 90.0;
            self.push_arc(
                out,
                block,
                [x, y, inner, outer],
                [start, start + sweep, period, direction],
                color,
            );
        } else {
            let kind = match shape {
                5 => 1.0,
                6 => 2.0,
                7 => 3.0,
                _ => 0.0,
            };
            self.push_draw(
                out,
                Paint {
                    block,
                    kind: DrawKind::Shape,
                    costume: 0,
                    a: [x, y, inner, outer],
                    b: [direction, kind, period, inner_angle],
                    c: color,
                },
            );
        }
    }

    fn push_arc(
        &self,
        out: &mut Vec<DrawCommand>,
        block: u32,
        a: [f64; 4],
        mut b: [f64; 4],
        color: [f64; 4],
    ) {
        let (start, end) = ordered(b[0], b[1]);
        b[0] = start;
        b[1] = end;
        self.push_draw(
            out,
            Paint {
                block,
                kind: DrawKind::Arc,
                costume: 0,
                a,
                b,
                c: color,
            },
        );
    }

    fn push_draw(&self, out: &mut Vec<DrawCommand>, paint: Paint) {
        let Some(a) = pack4(paint.a) else {
            return;
        };
        let Some(b) = pack4(paint.b) else {
            return;
        };
        let Some(c) = pack4(paint.c) else {
            return;
        };
        out.push(DrawCommand {
            a,
            b,
            c,
            kind: paint.kind as u32,
            costume: paint.costume,
            block: paint.block,
            reserved: 0,
        });
    }

    fn rgba(&self, h: f64, s: f64, v: f64, a: f64) -> Option<[f64; 4]> {
        let rgb = hsv_to_rgb((num(h) + self.hue()) * 3.6, num(s) / 100.0, num(v) / 100.0);
        let alpha = (100.0 - num(a)) / 100.0;
        if !rgb[0].is_finite() || !rgb[1].is_finite() || !rgb[2].is_finite() || !alpha.is_finite() {
            return None;
        }
        Some([rgb[0], rgb[1], rgb[2], alpha])
    }

    fn map_xy(&mut self, x: f64, y: f64, no_camera: bool) -> (f64, f64, f64) {
        let (x, y) = (num(x), num(y));
        if no_camera {
            return (x, y, 1.0);
        }
        let cam = self.cam();
        let (x, y) = rotate_trig(x, y, cam.cos, cam.sin, cam.zoom);
        let x = x + cam.x;
        let y = y + cam.y;
        let (x, y) = rotate_trig(x, y, cam.scos, cam.ssin, cam.szoom);
        (x + cam.sx, y + cam.sy, cam.zoom * cam.szoom)
    }

    fn cam(&mut self) -> Cam {
        let c = &self.program.camera;
        let x = num(self.get_num(c.x));
        let y = num(self.get_num(c.y));
        let zoom = num(self.get_num(c.zoom));
        let direction = num(self.get_num(c.direction));
        let sx = num(self.get_num(c.sx));
        let sy = num(self.get_num(c.sy));
        let szoom = num(self.get_num(c.szoom));
        let sdir = num(self.get_num(c.sdir));
        if let Some(cam) = self.cam_cache
            && cam.x == x
            && cam.y == y
            && cam.zoom == zoom
            && cam.direction == direction
            && cam.sx == sx
            && cam.sy == sy
            && cam.szoom == szoom
            && cam.sdir == sdir
        {
            return cam;
        }
        let cam = Cam {
            x,
            y,
            zoom,
            direction,
            sx,
            sy,
            szoom,
            sdir,
            cos: crate::value::scratch_cos(direction),
            sin: crate::value::scratch_sin(direction),
            scos: crate::value::scratch_cos(sdir),
            ssin: crate::value::scratch_sin(sdir),
        };
        self.cam_cache = Some(cam);
        cam
    }

    fn hue(&self) -> f64 {
        num(self.get_num(self.program.camera.hue))
    }

    fn costume_of(&mut self, src: CostumeSrc, block: u32, prefix_num: f64) -> Option<u32> {
        match src {
            CostumeSrc::Index(index) => Some(index),
            CostumeSrc::Missing(index) => {
                self.note_missing_str(index, block);
                None
            }
            CostumeSrc::Dynamic(reg) => {
                if let Some(index) = with_cell_str(self.vref(reg), |name| {
                    self.program.costumes.by_name.get(name).copied()
                }) {
                    Some(index)
                } else {
                    let name = with_cell_str(self.vref(reg), str::to_owned);
                    self.note_missing_name(name, block);
                    None
                }
            }
            CostumeSrc::Template(index) => {
                let template = self
                    .exec_code()
                    .costume_templates
                    .get(index as usize)
                    .copied()?;
                let mut name = Cell::Text(Arc::clone(&self.empty));
                for at in 0..usize::from(template.len) {
                    let part = self
                        .exec_code()
                        .costume_parts
                        .get(template.start as usize + at)
                        .copied()?;
                    let piece = match part {
                        crate::op::CostumePart::Text(index) => Cell::Text(self.str_at(index)),
                        crate::op::CostumePart::Num(reg) => Cell::Num(self.nr(reg)),
                        crate::op::CostumePart::Val(reg) => self.vr(reg),
                    };
                    name = self.join_cached(&name, &piece);
                }
                if let Some(index) = with_cell_str(&name, |name| {
                    self.program.costumes.by_name.get(name).copied()
                }) {
                    Some(index)
                } else {
                    let missing = with_cell_str(&name, str::to_owned);
                    self.note_missing_name(missing, block);
                    None
                }
            }
            CostumeSrc::Prefix { prefix, .. } => {
                let number = prefix_num;
                let found = {
                    let program = &self.program;
                    let key = self
                        .exec_code()
                        .strs
                        .get(prefix as usize)
                        .map(Arc::as_ref)
                        .unwrap_or("");
                    lookup_prefix(&program.costumes, key, number)
                };
                if let Some(index) = found {
                    return Some(index);
                }
                let prefix_text = self.str_at(prefix);
                let joined = format!("{prefix_text}{}", number_string(number));
                if let Some(index) = self.program.costumes.by_name.get(&joined).copied() {
                    return Some(index);
                }
                if let Some(integer) = finite_i64(number) {
                    self.note_missing_prefix(prefix, integer, block);
                } else {
                    self.note_missing_name(joined, block);
                }
                None
            }
        }
    }

    fn contains_regs(&self, hay: u16, needle: u16) -> bool {
        with_cell_str(self.vref(hay), |hay| {
            with_cell_str(self.vref(needle), |needle| {
                crate::value::contains(hay, needle)
            })
        })
    }

    fn num_at_cmp(&self, cmp: crate::op::NumAtCmp) -> bool {
        let index = bin_num(cmp.index_kind, self.nr(cmp.a), self.nr(cmp.b));
        let at = match self.elem_raw(cmp.base, cmp.len, index) {
            Some(slot) => Cell::Num(self.raw_num(slot)),
            None => Cell::Text(Arc::clone(&self.empty)),
        };
        let value = Cell::Num(self.nr(cmp.num));
        let order = if cmp.num_first != 0 {
            compare(&value, &at)
        } else {
            compare(&at, &value)
        };
        cmp_flag(cmp.kind, order) != 0.0
    }

    fn note_missing_str(&mut self, index: u32, block: u32) {
        let name = self.str_at(index);
        self.note_missing_name(name.to_string(), block);
    }

    fn note_missing_name(&mut self, name: String, block: u32) {
        if !self.miss_names.insert(name.clone()) {
            return;
        }
        self.diags.push(Diagnostic::new(
            Some(BlockId(block)),
            format!("Costume '{name}' not found"),
        ));
    }

    fn note_missing_prefix(&mut self, prefix: u32, number: i64, block: u32) {
        if !self.miss_prefix.insert((prefix, number)) {
            return;
        }
        let name = format!("{}{number}", self.str_at(prefix));
        self.note_missing_name(name, block);
    }

    fn ease_in(&self, inst: crate::op::EaseInst) -> EaseIn {
        EaseIn {
            beat: self.clock.beat,
            start: self.nr(inst.start),
            length: self.nr(inst.length),
            from: self.nr(inst.from),
            to: self.nr(inst.to),
            offset: self.nr(inst.offset),
            power: self.nr(inst.power),
            speed: self.nr(inst.speed),
        }
    }

    fn ease_kind(&self, kind: u8, reg: u16) -> Option<CurveKind> {
        if kind == DYN {
            let code = with_cell_str(self.vref(reg), easing::kind_code)?;
            easing::kind_from_u8(code)
        } else {
            easing::kind_from_u8(kind)
        }
    }

    fn batch_order(&self, order: u8, reg: u16) -> Option<BatchOrder> {
        if order == DYN {
            with_cell_str(self.vref(reg), BatchOrder::from_name)
        } else {
            easing::order_from_u8(order)
        }
    }

    fn shock_shape(&self, shape: u8, reg: u16) -> Option<u8> {
        if shape == DYN {
            with_cell_str(self.vref(reg), easing::shock_code)
        } else {
            Some(shape)
        }
    }

    fn apply_num<const TRACK: bool>(&mut self, dest: Dest, how: u8, value: f64) {
        match how {
            HOW_SET => self.dest_set_num::<TRACK>(dest, value),
            HOW_ADD => {
                let next = num(self.dest_num(dest)) + num(value);
                self.dest_set_num::<TRACK>(dest, next);
            }
            HOW_MUL => {
                let next = num(self.dest_num(dest)) * num(value);
                self.dest_set_num::<TRACK>(dest, next);
            }
            HOW_JOIN => {
                let joined = self.join_num_dest(dest, value);
                self.dest_set_cell::<TRACK>(dest, joined);
            }
            _ => {}
        }
    }

    fn dest_num(&self, dest: Dest) -> f64 {
        match dest {
            Dest::Num(slot) => self.get_num(slot),
            Dest::NumAt { base, len, idx } => self.load_num_at(base, len, idx).unwrap_or(0.0),
            Dest::Val(slot) => to_number(self.val_ref(slot)),
            Dest::ValAt { base, len, idx } => match self.elem(base, len, idx) {
                Some(slot) => to_number(self.val_ref(slot)),
                None => 0.0,
            },
            Dest::List { id, idx } => to_number(self.list_ref(id, idx)),
        }
    }

    fn join_num_dest(&self, dest: Dest, value: f64) -> Cell {
        let value = Cell::Num(value);
        match dest {
            Dest::Num(slot) => join_cells(&Cell::Num(self.get_num(slot)), &value),
            Dest::NumAt { base, len, idx } => match self.load_num_at(base, len, idx) {
                Some(current) => join_cells(&Cell::Num(current), &value),
                None => join_cells(&Cell::Text(Arc::clone(&self.empty)), &value),
            },
            Dest::Val(slot) => join_cells(self.val_ref(slot), &value),
            Dest::ValAt { base, len, idx } => match self.elem(base, len, idx) {
                Some(slot) => join_cells(self.val_ref(slot), &value),
                None => join_cells(&Cell::Text(Arc::clone(&self.empty)), &value),
            },
            Dest::List { id, idx } => join_cells(self.list_ref(id, idx), &value),
        }
    }

    fn dest_set_num<const TRACK: bool>(&mut self, dest: Dest, value: f64) {
        match dest {
            Dest::Num(slot) => self.set_num::<TRACK>(slot, value),
            Dest::NumAt { base, len, idx } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    self.set_num::<TRACK>(slot, value);
                }
            }
            Dest::Val(slot) => self.set_val::<TRACK>(slot, Cell::Num(value)),
            Dest::ValAt { base, len, idx } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    self.set_val::<TRACK>(slot, Cell::Num(value));
                }
            }
            Dest::List { id, idx } => self.list_set::<TRACK>(id, idx, Cell::Num(value)),
        }
    }

    fn dest_set_cell<const TRACK: bool>(&mut self, dest: Dest, cell: Cell) {
        match dest {
            Dest::Num(_) | Dest::NumAt { .. } => self.dest_set_num::<TRACK>(dest, to_number(&cell)),
            Dest::Val(slot) => self.set_val::<TRACK>(slot, cell),
            Dest::ValAt { base, len, idx } => {
                if let Some(slot) = self.elem(base, len, idx) {
                    self.set_val::<TRACK>(slot, cell);
                }
            }
            Dest::List { id, idx } => self.list_set::<TRACK>(id, idx, cell),
        }
    }

    fn clock_kind(&self, kind: u8) -> f64 {
        match kind {
            0 => self.clock.beat,
            1 => self.clock.seconds,
            2 => self.clock.section,
            _ => self.clock.lyric,
        }
    }

    fn elem(&self, base: u32, len: u32, idx: u16) -> Option<u32> {
        self.elem_raw(base, len, self.nr(idx))
    }

    fn elem_raw(&self, base: u32, len: u32, index: f64) -> Option<u32> {
        let at = list_index(index, len as usize)?;
        Some(base + at as u32)
    }

    fn load_num_at(&self, base: u32, len: u32, idx: u16) -> Option<f64> {
        self.elem(base, len, idx).map(|slot| self.raw_num(slot))
    }

    fn list_get(&self, id: u32, idx: u16) -> Cell {
        let Some(list) = self.lists.get(id as usize) else {
            return Cell::Text(Arc::clone(&self.empty));
        };
        let Some(at) = list_index(self.nr(idx), list.len()) else {
            return Cell::Text(Arc::clone(&self.empty));
        };
        list[at].clone()
    }

    fn list_ref(&self, id: u32, idx: u16) -> &Cell {
        self.list_ref_raw(id, self.nr(idx))
    }

    fn list_ref_raw(&self, id: u32, index: f64) -> &Cell {
        let Some(list) = self.lists.get(id as usize) else {
            return &ZERO_CELL;
        };
        let Some(at) = list_index(index, list.len()) else {
            return &ZERO_CELL;
        };
        list.get(at).unwrap_or(&ZERO_CELL)
    }

    fn list_set<const TRACK: bool>(&mut self, id: u32, idx: u16, cell: Cell) {
        let len = self.lists.get(id as usize).map(Vec::len).unwrap_or(0);
        let Some(at) = list_index(self.nr(idx), len) else {
            return;
        };
        self.backup_list_cell::<TRACK>(id, at);
        self.lists[id as usize][at] = cell;
    }

    fn list_push<const TRACK: bool>(&mut self, id: u32, cell: Cell) {
        if TRACK {
            self.touch_list(id);
        }
        if let Some(list) = self.lists.get_mut(id as usize) {
            list.push(cell);
        }
    }

    fn list_clear<const TRACK: bool>(&mut self, id: u32) {
        let index = id as usize;
        if TRACK {
            self.touch_list(id);
            if let Some(ListUndo {
                original_len,
                saved,
            }) = self.list_undo.get_mut(index).and_then(Option::as_mut)
                && let Some(list) = self.lists.get(index)
            {
                for at in 0..*original_len {
                    if !saved.contains_key(&at)
                        && let Some(cell) = list.get(at)
                    {
                        saved.insert(at, cell.clone());
                    }
                }
            }
        }
        if let Some(list) = self.lists.get_mut(index) {
            list.clear();
        }
    }

    fn backup_list_cell<const TRACK: bool>(&mut self, id: u32, at: usize) {
        if !TRACK {
            return;
        }
        self.touch_list(id);
        let index = id as usize;
        let Some(ListUndo {
            original_len,
            saved,
        }) = self.list_undo.get_mut(index).and_then(Option::as_mut)
        else {
            return;
        };
        if at >= *original_len || saved.contains_key(&at) {
            return;
        }
        if let Some(cell) = self.lists.get(index).and_then(|list| list.get(at)).cloned() {
            saved.insert(at, cell);
        }
    }

    fn touch_list(&mut self, id: u32) {
        let index = id as usize;
        if self.list_undo.get(index).is_none_or(Option::is_some) {
            return;
        }
        let Some(original_len) = self.lists.get(index).map(Vec::len) else {
            return;
        };
        self.list_undo[index] = Some(ListUndo {
            original_len,
            saved: HashMap::new(),
        });
        self.dirty_lists.push(id);
    }

    fn step_error(&self, ip: u32) -> RuntimeError {
        RuntimeError {
            block: self.block_at(ip),
            message: format!("Exceeded the {} execution limit", self.step_kind),
        }
    }

    fn internal(&self, ip: u32) -> RuntimeError {
        RuntimeError {
            block: self.block_at(ip),
            message: "Internal error".into(),
        }
    }

    fn block_at(&self, ip: u32) -> Option<BlockId> {
        let blocks = &self.exec_code().blocks;
        let at = blocks.partition_point(|(at, _)| *at <= ip);
        at.checked_sub(1).map(|index| BlockId(blocks[index].1))
    }

    /// レジスタ番号は変換時に `nreg.len()` 未満へ収めてある。境界検査を外してフレームの内側を短くする。
    fn nr(&self, reg: u16) -> f64 {
        let index = reg as usize;
        debug_assert!(index < self.nreg.len());
        // SAFETY: 上の通り、変換器が範囲内の番号だけを出す。
        unsafe { *self.nreg.get_unchecked(index) }
    }

    fn nw(&mut self, reg: u16, value: f64) {
        let index = reg as usize;
        debug_assert!(index < self.nreg.len());
        // SAFETY: `nr` と同じ。
        unsafe { *self.nreg.get_unchecked_mut(index) = value }
    }

    fn vr(&self, reg: u16) -> Cell {
        self.vreg
            .get(reg as usize)
            .cloned()
            .unwrap_or_else(|| Cell::num(0.0))
    }

    fn vref(&self, reg: u16) -> &Cell {
        self.vreg.get(reg as usize).unwrap_or(&ZERO_CELL)
    }

    fn vw(&mut self, reg: u16, cell: Cell) {
        if let Some(slot) = self.vreg.get_mut(reg as usize) {
            *slot = cell;
        }
    }

    fn join_cached(&mut self, a: &Cell, b: &Cell) -> Cell {
        if let (Cell::Text(a), Cell::Text(b)) = (a, b) {
            if a.is_empty() {
                return Cell::Text(Arc::clone(b));
            }
            if b.is_empty() {
                return Cell::Text(Arc::clone(a));
            }
        }
        if join_len_bound(a) + join_len_bound(b) > 64 {
            return join_cells(a, b);
        }
        let key = join_key_cells(a, b);
        if let Some(entry) = self.join_cache.get(&key) {
            return Cell::Text(Arc::clone(&entry.out));
        }
        let joined = join_cells(a, b);
        let Cell::Text(out) = &joined else {
            return joined;
        };
        if self.join_cache.len() >= 1024 {
            self.join_cache.clear();
        }
        self.join_cache.insert(
            key,
            JoinEntry {
                _a: a.clone(),
                _b: b.clone(),
                out: Arc::clone(out),
            },
        );
        joined
    }

    fn letter_unit_cached(&mut self, index: f64, text: Arc<str>) -> Option<u16> {
        let at = crate::value::letter_index(index)?;
        if text.len() < 16 {
            return crate::value::letter_unit(index, &text);
        }
        let key = Arc::as_ptr(&text) as *const u8 as usize;
        if !self.letter_scan.contains_key(&key) {
            if self.letter_scan.len() >= 128 {
                self.letter_scan.clear();
            }
            let units = text.encode_utf16().collect();
            self.letter_scan.insert(
                key,
                LetterScan {
                    _owner: text,
                    units,
                },
            );
        }
        self.letter_scan.get(&key)?.units.get(at).copied()
    }

    fn letter_cell(&mut self, unit: u16) -> Cell {
        if let Some(text) = self.letter_cache.get(&unit) {
            return Cell::Text(Arc::clone(text));
        }
        let text: Arc<str> = String::from_utf16_lossy(&[unit]).into();
        self.letter_cache.insert(unit, Arc::clone(&text));
        Cell::Text(text)
    }

    fn raw_num(&self, slot: u32) -> f64 {
        let index = slot as usize;
        debug_assert!(index < self.nums.len());
        // SAFETY: スロット番号は変換時に `nums.len()` 未満。
        unsafe { *self.nums.get_unchecked(index) }
    }

    fn num_reg(&self, slot: u32) -> Option<u16> {
        let reg = *self.program.code.num_to_reg.get(slot as usize)?;
        (reg != u16::MAX).then_some(reg)
    }

    fn get_num(&self, slot: u32) -> f64 {
        if let Some(reg) = self.num_reg(slot) {
            self.nr(reg)
        } else {
            self.raw_num(slot)
        }
    }

    fn touch_num(&mut self, slot: u32) {
        let index = slot as usize;
        debug_assert!(index < self.nums.len());
        if self.num_stamp[index] == 0 {
            self.num_stamp[index] = 1;
            self.dirty_nums.push(slot);
        }
    }

    fn set_fixed_num<const TRACK: bool>(&mut self, slot: u32, reg: u16, value: f64) {
        if TRACK {
            self.touch_num(slot);
        }
        self.nw(reg, value);
    }

    fn set_num<const TRACK: bool>(&mut self, slot: u32, value: f64) {
        let index = slot as usize;
        debug_assert!(index < self.nums.len());
        if TRACK {
            self.touch_num(slot);
        }
        if let Some(reg) = self.num_reg(slot) {
            self.nw(reg, value);
            return;
        }
        // SAFETY: スロット番号は変換時に範囲内。書いた要素だけ次のフレームで戻す。
        unsafe { *self.nums.get_unchecked_mut(index) = value }
    }

    fn sync_num_regs(&mut self) {
        let num_reg_slots = &self.program.code.num_reg_slots;
        let num_base = &self.num_base;
        let nreg = &mut self.nreg;
        for &(slot, reg) in num_reg_slots {
            if let Some(dest) = nreg.get_mut(reg as usize) {
                *dest = num_base[slot as usize];
            }
        }
    }

    fn val_reg(&self, slot: u32) -> Option<u16> {
        let reg = *self.program.code.val_to_reg.get(slot as usize)?;
        (reg != u16::MAX).then_some(reg)
    }

    fn get_val(&self, slot: u32) -> Cell {
        if let Some(reg) = self.val_reg(slot) {
            self.vr(reg)
        } else {
            self.vals
                .get(slot as usize)
                .cloned()
                .unwrap_or_else(|| Cell::num(0.0))
        }
    }

    fn val_ref(&self, slot: u32) -> &Cell {
        if let Some(reg) = self.val_reg(slot) {
            self.vref(reg)
        } else {
            self.vals.get(slot as usize).unwrap_or(&ZERO_CELL)
        }
    }

    fn set_val<const TRACK: bool>(&mut self, slot: u32, cell: Cell) {
        let index = slot as usize;
        if TRACK && self.val_stamp.get(index).copied() == Some(0) {
            self.val_stamp[index] = 1;
            self.dirty_vals.push(slot);
        }
        if let Some(reg) = self.val_reg(slot) {
            self.vw(reg, cell);
        } else if let Some(dest) = self.vals.get_mut(index) {
            *dest = cell;
        }
    }

    fn sync_val_regs(&mut self) {
        let val_reg_slots = &self.program.code.val_reg_slots;
        let val_base = &self.val_base;
        let vreg = &mut self.vreg;
        for &(slot, reg) in val_reg_slots {
            if let Some(dest) = vreg.get_mut(reg as usize) {
                *dest = val_base[slot as usize].clone();
            }
        }
    }

    fn const_n(&self, index: u32) -> f64 {
        self.exec_code()
            .consts
            .get(index as usize)
            .copied()
            .unwrap_or(0.0)
    }

    fn str_at(&self, index: u32) -> Arc<str> {
        self.exec_code()
            .strs
            .get(index as usize)
            .cloned()
            .unwrap_or_else(|| Arc::clone(&self.empty))
    }
}

static ZERO_CELL: Cell = Cell::Num(0.0);

fn value_cell(value: Value) -> Cell {
    match value {
        Value::Num(value) => Cell::Num(value),
        Value::Text(value) => Cell::Text(value.into()),
        Value::Bool(value) => Cell::Bool(value),
    }
}

fn math_kind(kind: MathOp) -> u8 {
    match kind {
        MathOp::Abs => UN_ABS,
        MathOp::Floor => UN_FLOOR,
        MathOp::Ceiling => UN_CEIL,
        MathOp::Round => UN_ROUND,
        MathOp::Sqrt => UN_SQRT,
        MathOp::Sin => UN_SIN,
        MathOp::Cos => UN_COS,
        MathOp::Tan => UN_TAN,
        MathOp::Asin => UN_ASIN,
        MathOp::Acos => UN_ACOS,
        MathOp::Atan => UN_ATAN,
        MathOp::Ln => UN_LN,
        MathOp::Log => UN_LOG,
        MathOp::Exp => UN_EXP,
        MathOp::Exp10 => UN_EXP10,
    }
}

fn join_len_bound(cell: &Cell) -> usize {
    match cell {
        Cell::Num(_) => 32,
        Cell::Text(value) => value.len(),
        Cell::Bool(value) => {
            if *value {
                4
            } else {
                5
            }
        }
    }
}

fn join_key_cells(a: &Cell, b: &Cell) -> JoinKey {
    let (a_tag, a_key) = join_operand_key(a);
    let (b_tag, b_key) = join_operand_key(b);
    JoinKey {
        a_tag,
        a: a_key,
        b_tag,
        b: b_key,
    }
}

fn join_operand_key(cell: &Cell) -> (u8, u64) {
    match cell {
        Cell::Num(value) => (0, value.to_bits()),
        // キャッシュの要素が Arc を持つので、番地が生きている文字列へ戻ることはない。
        Cell::Text(value) => (1, Arc::as_ptr(value) as *const u8 as usize as u64),
        Cell::Bool(value) => (2, u64::from(*value)),
    }
}

fn same_cell(a: &Cell, b: &Cell) -> bool {
    match (a, b) {
        (Cell::Num(a), Cell::Num(b)) => a.to_bits() == b.to_bits(),
        (Cell::Text(a), Cell::Text(b)) => Arc::ptr_eq(a, b) || a == b,
        (Cell::Bool(a), Cell::Bool(b)) => a == b,
        _ => false,
    }
}

fn bezier_segments(cache: &mut Option<(String, Arc<[Cubic]>)>, text: &str) -> Arc<[Cubic]> {
    if let Some((cached, segments)) = cache
        && cached == text
    {
        return Arc::clone(segments);
    }
    let segments: Arc<[Cubic]> = Arc::from(parse_points(text));
    *cache = Some((text.to_owned(), Arc::clone(&segments)));
    segments
}

fn with_cell_str<R>(cell: &Cell, f: impl FnOnce(&str) -> R) -> R {
    match cell {
        Cell::Num(value) => f(&number_string(*value)),
        Cell::Text(value) => f(value),
        Cell::Bool(value) => f(if *value { "true" } else { "false" }),
    }
}

struct ListUndo {
    original_len: usize,
    saved: HashMap<usize, Cell>,
}

#[derive(Clone, Copy)]
struct Paint {
    block: u32,
    kind: DrawKind,
    costume: u32,
    a: [f64; 4],
    b: [f64; 4],
    c: [f64; 4],
}

#[derive(Clone, Copy)]
struct ShockRing {
    block: u32,
    shape: u8,
    x: f64,
    y: f64,
    scale: f64,
    direction: f64,
    period: f64,
    inner_d: f64,
    outer_d: f64,
    inner_angle: f64,
    color: [f64; 4],
}

#[derive(Clone, Copy)]
struct Cam {
    x: f64,
    y: f64,
    zoom: f64,
    direction: f64,
    sx: f64,
    sy: f64,
    szoom: f64,
    sdir: f64,
    cos: f64,
    sin: f64,
    scos: f64,
    ssin: f64,
}

fn pack4(value: [f64; 4]) -> Option<[f32; 4]> {
    Some([
        f32_finite(value[0])?,
        f32_finite(value[1])?,
        f32_finite(value[2])?,
        f32_finite(value[3])?,
    ])
}

fn ordered(a: f64, b: f64) -> (f64, f64) {
    if a > b { (b, a) } else { (a, b) }
}

fn nonneg_pair(a: f64, b: f64) -> (f64, f64) {
    ordered(a.max(0.0), b.max(0.0))
}

#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
pub(crate) mod wasm;
