//! 検査済みのプロジェクトを命令列にする。
//!
//! 再帰できないので、関数ごとにレジスタの範囲を固定し、呼び出し元を上書きしない。

use std::collections::HashMap;
use std::sync::Arc;

use ez_core::builtin::{DefaultValue, shockwave_default_length};
use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Expr, MathOp, Place, Project, Stmt,
};

use crate::analyze::{Sem, Slot, Ty, global_list_slot, slot_named, ty_of};
use crate::easing::{self, DYN};
use crate::error::Diagnostic;
use crate::geom::{parse_points, shape_kind};
use crate::op::{
    BatchInst, BatchStore, BezierInst, CallInst, CallMove, Compiled, CostumeSrc, DRAW_ARC,
    DRAW_HSVA, DRAW_LINE, DRAW_QUEUE, DRAW_SHAPE, Dest, DrawInst, EaseInst, HOW_ADD, HOW_JOIN,
    HOW_MUL, HOW_SET, OneInst, Op, PairInst, ShockInst,
};
use crate::program::{CameraSlots, ClockData, Program, costume_index, init_key, layout_key};
use crate::value::Cell;
use crate::value::{
    BIN_ADD, BIN_DIV, BIN_MOD, BIN_MUL, BIN_SUB, CMP_EQ, CMP_GT, CMP_LT, UN_ABS, UN_ACOS, UN_ASIN,
    UN_ATAN, UN_CEIL, UN_COS, UN_EXP, UN_EXP10, UN_FLOOR, UN_LN, UN_LOG, UN_ROUND, UN_SIN, UN_SQRT,
    UN_TAN, bin_num, cmp_flag, compare_nums, num, scratch_cos, scratch_sin, to_number, un_num,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CacheDep {
    Num(u32),
    Val(u32),
    List(u32),
}

#[derive(Clone, Default)]
struct WriteSet {
    deps: Vec<CacheDep>,
    all: bool,
}

struct Emit<'a> {
    project: &'a Project,
    sem: &'a Sem,
    code: Compiled,
    diags: Vec<Diagnostic>,
    func: Option<usize>,
    n_base: u16,
    n_top: u16,
    n_max: u16,
    n_total: u64,
    v_base: u16,
    v_top: u16,
    v_max: u16,
    v_total: u64,
    reg_overflow: bool,
    const_regs: HashMap<u64, u16>,
    const_values: Vec<f64>,
    text_regs: HashMap<String, u16>,
    fixed_n_count: u16,
    n_floor: u16,
    hoisted_nums: Vec<Vec<(String, u16)>>,
    read_num_cache: HashMap<u32, u16>,
    basic: bool,
}

pub(crate) fn emit(
    project: &Project,
    sem: Sem,
    fixed_num_limit: u16,
) -> Result<Program, Vec<Diagnostic>> {
    let mut emit = Emit::new(project, &sem, fixed_num_limit);
    emit.lower();
    if !emit.diags.is_empty() {
        return Err(emit.diags);
    }
    let camera = camera_of(&sem);
    let mut program = Program::from_parts(&sem, emit.code, camera);
    program.init_key = init_key(project);
    program.init_reuse_key = crate::init_reuse::key(project);
    program.layout_key = layout_key(&sem);
    program.costumes = costume_index(&project.costumes);
    program.clock = ClockData::from_timeline(&project.timeline);
    Ok(program)
}

#[cfg(feature = "wasm")]
pub(crate) fn emit_basic(
    project: &Project,
    sem: &Sem,
    n_start: u16,
    v_start: u16,
) -> Option<Compiled> {
    let mut emit = Emit::basic(project, sem, n_start, v_start);
    emit.lower();
    if emit.diags.is_empty() {
        Some(emit.code)
    } else {
        None
    }
}

fn camera_of(sem: &Sem) -> CameraSlots {
    let num = |name: &str| match slot_named(sem, None, name) {
        Some(Slot::Num(slot)) => slot,
        _ => 0,
    };
    CameraSlots {
        x: num("camera.x"),
        y: num("camera.y"),
        zoom: num("camera.zoom"),
        direction: num("camera.direction"),
        sx: num("shake.x"),
        sy: num("shake.y"),
        szoom: num("shake.zoom"),
        sdir: num("shake.direction"),
        hue: num("hue"),
    }
}

impl<'a> Emit<'a> {
    fn new(project: &'a Project, sem: &'a Sem, fixed_num_limit: u16) -> Self {
        Self::inner(project, sem, fixed_num_limit, false, 0, 0)
    }

    #[cfg(feature = "wasm")]
    fn basic(project: &'a Project, sem: &'a Sem, n_start: u16, v_start: u16) -> Self {
        Self::inner(project, sem, 0, true, n_start, v_start)
    }

    fn inner(
        project: &'a Project,
        sem: &'a Sem,
        fixed_num_limit: u16,
        basic: bool,
        n_start: u16,
        v_start: u16,
    ) -> Self {
        let (const_regs, const_values) = if basic {
            (HashMap::new(), Vec::new())
        } else {
            collect_consts(project)
        };
        let const_count = const_values.len().min(usize::from(u16::MAX)) as u16;
        let scalar_slots = if basic {
            Vec::new()
        } else {
            collect_scalar_slots(sem)
        };
        let available = usize::from(fixed_num_limit).saturating_sub(const_count as usize);
        let scalar_count = scalar_slots.len().min(available);
        let (text_regs, text_values) = if basic {
            (HashMap::new(), Vec::new())
        } else {
            collect_text_consts(project)
        };
        let text_count = text_values.len().min(usize::from(u16::MAX)) as u16;
        let val_slots = if basic {
            Vec::new()
        } else {
            collect_val_slots(sem)
        };
        let val_available = usize::from(u16::MAX).saturating_sub(text_count as usize);
        let val_count = val_slots.len().min(val_available);
        let mut val_to_reg = vec![u16::MAX; sem.val_text.len()];
        let mut val_reg_slots = Vec::with_capacity(val_count);
        for (index, slot) in val_slots.iter().take(val_count).enumerate() {
            let reg = text_count + index as u16;
            val_to_reg[*slot as usize] = reg;
            val_reg_slots.push((*slot, reg));
        }
        let mut num_to_reg = vec![u16::MAX; sem.num_init.len()];
        let mut num_reg_slots = Vec::with_capacity(scalar_count);
        for (index, slot) in scalar_slots.iter().take(scalar_count).enumerate() {
            let reg = const_count + index as u16;
            num_to_reg[*slot as usize] = reg;
            num_reg_slots.push((*slot, reg));
        }
        Self {
            project,
            sem,
            code: Compiled {
                ops: Vec::new(),
                blocks: Vec::new(),
                consts: const_values.clone(),
                const_count,
                const_holds: Vec::new(),
                num_to_reg,
                num_reg_slots,
                text_count,
                val_to_reg,
                val_reg_slots,
                strs: text_values,
                costume_templates: Vec::new(),
                costume_parts: Vec::new(),
                eases: Vec::new(),
                batches: Vec::new(),
                beziers: Vec::new(),
                curves: Vec::new(),
                rotates: Vec::new(),
                distances: Vec::new(),
                directions: Vec::new(),
                clamps: Vec::new(),
                draws: Vec::new(),
                shocks: Vec::new(),
                calls: Vec::new(),
                func_entry: vec![0; sem.funcs.len()],
                init_ip: 0,
                frame_ip: 0,
                nregs: 0,
                vregs: 0,
            },
            diags: Vec::new(),
            func: None,
            n_base: 0,
            n_top: 0,
            n_max: 0,
            n_total: u64::from(n_start) + u64::from(const_count) + scalar_count as u64,
            v_base: 0,
            v_top: 0,
            v_max: 0,
            v_total: u64::from(v_start) + u64::from(text_count) + val_count as u64,
            reg_overflow: false,
            const_regs,
            const_values,
            text_regs,
            fixed_n_count: n_start + const_count + scalar_count as u16,
            n_floor: 0,
            hoisted_nums: Vec::new(),
            read_num_cache: HashMap::new(),
            basic,
        }
    }

    fn lower(&mut self) {
        if self.project.functions.len() > usize::from(u16::MAX) + 1 {
            self.diags.push(Diagnostic::new(None, "Too many functions"));
        }
        for index in 0..self.project.functions.len() {
            self.emit_func(index);
        }
        self.code.init_ip = self.code.ops.len() as u32;
        self.emit_const_regs();
        self.begin_frame();
        self.emit_blocks(&self.project.init);
        self.op(Op::Stop);
        self.end_frame();
        self.code.frame_ip = self.code.ops.len() as u32;
        self.begin_frame();
        self.emit_blocks(&self.project.frame);
        self.op(Op::Stop);
        self.end_frame();
        if self.reg_overflow
            || self.n_total > u64::from(u16::MAX)
            || self.v_total > u64::from(u16::MAX)
        {
            self.diags
                .push(Diagnostic::new(None, "Expression is too large"));
        }
        self.code.nregs = u16::try_from(self.n_total).unwrap_or(u16::MAX);
        self.code.vregs = u16::try_from(self.v_total).unwrap_or(u16::MAX);
    }

    fn emit_func(&mut self, index: usize) {
        self.code.func_entry[index] = self.code.ops.len() as u32;
        self.begin_frame();
        self.func = Some(index);
        for local in &self.sem.func_locals[index] {
            if matches!(local.kind, crate::analyze::LocalKind::Param) {
                continue;
            }
            match local.slot {
                Slot::Num(slot) => self.op(Op::ZeroNum { slot }),
                Slot::Val(slot) => self.op(Op::ZeroVal {
                    slot,
                    text: u8::from(
                        self.sem
                            .val_text
                            .get(slot as usize)
                            .copied()
                            .unwrap_or(false),
                    ),
                }),
                _ => {}
            }
        }
        self.emit_blocks(&self.project.functions[index].body);
        self.op(Op::Return { func: index as u16 });
        self.func = None;
        self.end_frame();
    }

    fn begin_frame(&mut self) {
        self.n_base = self.n_total.min(u64::from(u16::MAX)) as u16;
        self.v_base = self.v_total.min(u64::from(u16::MAX)) as u16;
        self.n_top = 0;
        self.v_top = 0;
        self.n_max = 0;
        self.v_max = 0;
        self.n_floor = 0;
        self.hoisted_nums.clear();
    }

    fn end_frame(&mut self) {
        self.n_total += u64::from(self.n_max);
        self.v_total += u64::from(self.v_max);
    }

    fn alloc_n(&mut self) -> u16 {
        if self.n_top == u16::MAX {
            self.reg_overflow = true;
            return u16::MAX;
        }
        let rel = self.n_top;
        self.n_top += 1;
        self.n_max = self.n_max.max(self.n_top);
        self.n_base.saturating_add(rel)
    }

    fn alloc_v(&mut self) -> u16 {
        if self.v_top == u16::MAX {
            self.reg_overflow = true;
            return u16::MAX;
        }
        let rel = self.v_top;
        self.v_top += 1;
        self.v_max = self.v_max.max(self.v_top);
        self.v_base.saturating_add(rel)
    }

    fn table_index(&mut self, len: usize, label: &str) -> u16 {
        if len > usize::from(u16::MAX) {
            self.diags
                .push(Diagnostic::new(None, format!("Too many {label}")));
            return u16::MAX;
        }
        len as u16
    }

    fn op(&mut self, op: Op) {
        self.code.ops.push(op);
    }

    fn mark_block(&mut self, id: u32) {
        let at = self.code.ops.len() as u32;
        if self.code.blocks.last().copied() == Some((at, id)) {
            return;
        }
        self.code.blocks.push((at, id));
    }

    fn emit_const_regs(&mut self) {
        let count = self.const_values.len();
        for reg in 0..count {
            self.op(Op::NImm {
                dst: reg as u16,
                c: reg as u32,
            });
        }
        let text_count = self.code.text_count;
        for reg in 0..text_count {
            self.op(Op::VImm {
                dst: reg,
                s: u32::from(reg),
            });
        }
    }

    fn imm_n(&mut self, value: f64) -> u16 {
        if let Some(&reg) = self.const_regs.get(&value.to_bits()) {
            return reg;
        }
        let dst = self.alloc_n();
        let c = self.code.consts.len() as u32;
        self.code.consts.push(value);
        self.op(Op::NImm { dst, c });
        dst
    }

    fn is_fixed_reg(&self, reg: u16) -> bool {
        reg < self.fixed_n_count
    }

    fn scalar_reg(&self, slot: u32) -> Option<u16> {
        let reg = self.code.num_to_reg.get(slot as usize).copied()?;
        (reg != u16::MAX).then_some(reg)
    }

    fn scalar_val_reg(&self, slot: u32) -> Option<u16> {
        let reg = self.code.val_to_reg.get(slot as usize).copied()?;
        (reg != u16::MAX).then_some(reg)
    }

    fn imm_text(&mut self, value: &str) -> u16 {
        if let Some(&reg) = self.text_regs.get(value) {
            return reg;
        }
        let dst = self.alloc_v();
        let s = self.intern(value);
        self.op(Op::VImm { dst, s });
        dst
    }

    fn intern(&mut self, value: &str) -> u32 {
        if let Some(index) = self
            .code
            .strs
            .iter()
            .position(|item| item.as_ref() == value)
        {
            return index as u32;
        }
        let index = self.code.strs.len() as u32;
        self.code.strs.push(Arc::from(value));
        index
    }

    fn emit_blocks(&mut self, blocks: &[Block]) {
        let mut index = 0;
        while index < blocks.len() {
            let n = self.n_top;
            let v = self.v_top;
            let block = &blocks[index];
            self.mark_block(block.id.0);
            if !self.basic
                && index + 1 < blocks.len()
                && self.emit_add_pair(block, &blocks[index + 1])
            {
                index += 2;
            } else {
                self.emit_stmt(block.id, &block.stmt);
                index += 1;
            }
            self.n_top = n.max(self.n_floor);
            self.v_top = v;
        }
    }

    fn write_set(&self, blocks: &[Block]) -> WriteSet {
        let mut writes = WriteSet::default();
        for block in blocks {
            self.write_stmt(&block.stmt, &mut writes);
        }
        writes
    }

    fn write_stmt(&self, stmt: &Stmt, writes: &mut WriteSet) {
        match stmt {
            Stmt::Assign { to, .. } => self.write_place(to, writes),
            Stmt::Push { list, .. } | Stmt::Clear { list } => {
                if let Some(slot) = global_list_slot(self.sem, list) {
                    add_dep(&mut writes.deps, CacheDep::List(slot));
                } else {
                    writes.all = true;
                }
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                for block in then.iter().chain(otherwise) {
                    self.write_stmt(&block.stmt, writes);
                }
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                for block in body {
                    self.write_stmt(&block.stmt, writes);
                }
            }
            Stmt::Call { .. } => writes.all = true,
            Stmt::Builtin { outputs, .. } => {
                for output in outputs {
                    self.write_place(&output.to, writes);
                }
            }
            Stmt::Return | Stmt::Comment { .. } => {}
        }
    }

    fn write_place(&self, place: &Place, writes: &mut WriteSet) {
        let Some(slot) = slot_named(self.sem, self.func, &place.var) else {
            writes.all = true;
            return;
        };
        if let Some(dep) = cache_dep(slot) {
            add_dep(&mut writes.deps, dep);
        }
    }

    fn emit_add_pair(&mut self, first: &Block, second: &Block) -> bool {
        let Some((slot_a, reg_a, value_a)) = self.fixed_add(first) else {
            return false;
        };
        let Some((slot_b, reg_b, value_b)) = self.fixed_add(second) else {
            return false;
        };
        let first_dep = CacheDep::Num(slot_a);
        if self.expr_deps(value_b).contains(&first_dep) {
            return false;
        }
        let src_a = self.emit_num(value_a);
        let src_b = self.emit_num(value_b);
        self.op(Op::NAddToFixed2 {
            slot_a,
            reg_a,
            src_a,
            slot_b,
            reg_b,
            src_b,
        });
        true
    }

    fn fixed_add<'e>(&self, block: &'e Block) -> Option<(u32, u16, &'e Expr)> {
        let Stmt::Assign { to, how, value } = &block.stmt else {
            return None;
        };
        if *how != Assign::Add || to.index.is_some() {
            return None;
        }
        let Some(Slot::Num(slot)) = slot_named(self.sem, self.func, &to.var) else {
            return None;
        };
        let reg = self.scalar_reg(slot)?;
        Some((slot, reg, value))
    }

    fn emit_stmt(&mut self, id: BlockId, stmt: &Stmt) {
        self.read_num_cache.clear();
        match stmt {
            Stmt::Assign { to, how, value } => self.emit_assign(to, *how, value),
            Stmt::Push { list, value } => {
                if let Some(slot) = global_list_slot(self.sem, list) {
                    let src = self.emit_val(value);
                    self.op(Op::LPush { list: slot, src });
                }
            }
            Stmt::Clear { list } => {
                if let Some(slot) = global_list_slot(self.sem, list) {
                    self.op(Op::LClear { list: slot });
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                if self.basic {
                    let cond = self.emit_cond(cond);
                    let else_at = self.jump_if_not(cond);
                    self.emit_blocks(then);
                    let end_at = self.jump();
                    self.patch(else_at);
                    self.emit_blocks(otherwise);
                    self.patch(end_at);
                    return;
                }
                if let Some(value) = self.const_cond(cond) {
                    if value {
                        self.emit_blocks(then);
                    } else {
                        self.emit_blocks(otherwise);
                    }
                    return;
                }
                let else_jumps = self.emit_false_jumps(cond);
                self.emit_blocks(then);
                let end_at = self.jump();
                for at in else_jumps {
                    self.patch(at);
                }
                self.emit_blocks(otherwise);
                self.patch(end_at);
            }
            Stmt::Repeat { times, body } => self.emit_repeat(times, body),
            Stmt::RepeatUntil { cond, body } => {
                let writes = self.write_set(body);
                let hoisted = self.prepare_hoisted_nums(body, &writes);
                self.hoisted_nums.push(hoisted);
                if self.basic {
                    let loop_ip = self.code.ops.len() as u32;
                    self.mark_block(id.0);
                    let cond = self.emit_cond(cond);
                    let end_at = self.jump_if(cond);
                    self.emit_blocks(body);
                    self.hoisted_nums.pop();
                    self.op(Op::Jump(loop_ip));
                    self.patch(end_at);
                    return;
                }
                let loop_ip = self.code.ops.len() as u32;
                self.mark_block(id.0);
                let end_jumps = self.emit_true_jumps(cond);
                self.emit_blocks(body);
                self.hoisted_nums.pop();
                self.op(Op::Jump(loop_ip));
                for at in end_jumps {
                    self.patch(at);
                }
            }
            Stmt::Call {
                function,
                args,
                outputs,
            } => self.emit_call(function, args, outputs),
            Stmt::Builtin {
                builtin,
                args,
                outputs,
            } => self.emit_builtin(id, *builtin, args, outputs),
            Stmt::Return => {
                if let Some(func) = self.func {
                    self.op(Op::Return { func: func as u16 });
                } else {
                    self.op(Op::Stop);
                }
            }
            Stmt::Comment { .. } => {}
        }
    }

    fn emit_repeat(&mut self, times: &Expr, body: &[Block]) {
        let times = self.emit_num(times);
        let rounded = self.alloc_n();
        self.op(Op::NUn {
            kind: UN_ROUND,
            dst: rounded,
            a: times,
        });
        let counter = self.alloc_n();
        let c = self.code.consts.len() as u32;
        self.code.consts.push(if self.basic { 0.0 } else { -1.0 });
        self.op(Op::NImm { dst: counter, c });
        let writes = self.write_set(body);
        let hoisted = self.prepare_hoisted_nums(body, &writes);
        self.hoisted_nums.push(hoisted);
        let one = if self.basic { self.imm_n(1.0) } else { 0 };
        let skip = self.jump();
        let body_ip = self.code.ops.len() as u32;
        if self.basic {
            self.op(Op::NBin {
                kind: BIN_ADD,
                dst: counter,
                a: counter,
                b: one,
            });
        }
        self.emit_blocks(body);
        self.hoisted_nums.pop();
        let check = self.code.ops.len() as u32;
        self.patch_to(skip, check);
        if self.basic {
            let cond = self.alloc_n();
            self.op(Op::NCmp {
                kind: CMP_LT,
                dst: cond,
                a: counter,
                b: rounded,
            });
            self.op(Op::JumpIf {
                r: cond,
                ip: body_ip,
            });
        } else {
            self.op(Op::NRepeat {
                counter,
                limit: rounded,
                ip: body_ip,
            });
        }
    }

    fn jump(&mut self) -> usize {
        let at = self.code.ops.len();
        self.op(Op::Jump(0));
        at
    }

    fn jump_if(&mut self, r: u16) -> usize {
        let at = self.code.ops.len();
        self.op(Op::JumpIf { r, ip: 0 });
        at
    }

    fn jump_if_not(&mut self, r: u16) -> usize {
        let at = self.code.ops.len();
        self.op(Op::JumpIfNot { r, ip: 0 });
        at
    }

    fn patch(&mut self, at: usize) {
        self.patch_to(at, self.code.ops.len() as u32);
    }

    fn patch_to(&mut self, at: usize, ip: u32) {
        match &mut self.code.ops[at] {
            Op::Jump(slot)
            | Op::JumpIf { ip: slot, .. }
            | Op::JumpIfNot { ip: slot, .. }
            | Op::JumpCmpIf { ip: slot, .. }
            | Op::JumpCmpIfNot { ip: slot, .. }
            | Op::JumpCmpNumAtIf { ip: slot, .. }
            | Op::JumpCmpNumAtIfNot { ip: slot, .. }
            | Op::JumpContainsIf { ip: slot, .. }
            | Op::JumpContainsIfNot { ip: slot, .. }
            | Op::JumpVIf { ip: slot, .. }
            | Op::JumpVIfNot { ip: slot, .. } => {
                *slot = ip;
            }
            _ => {}
        }
    }

    fn ty(&self, expr: &Expr) -> Ty {
        ty_of(self.sem, self.func, expr)
    }

    fn numish(&self, expr: &Expr) -> bool {
        matches!(self.ty(expr), Ty::Num | Ty::Bool)
    }

    fn join_numish(&self, expr: &Expr) -> bool {
        self.ty(expr) == Ty::Num
    }

    fn hoisted_num_key(&self, key: &str) -> Option<u16> {
        self.hoisted_nums.iter().rev().find_map(|entries| {
            entries
                .iter()
                .find_map(|(cached, reg)| (cached == key).then_some(*reg))
        })
    }

    fn prepare_hoisted_nums(&mut self, body: &[Block], writes: &WriteSet) -> Vec<(String, u16)> {
        let mut candidates: HashMap<String, Expr> = HashMap::new();
        for block in body {
            self.hoist_stmt_candidates(&block.stmt, writes, &mut candidates);
        }
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_by(|a, b| a.0.cmp(&b.0));
        let mut entries = Vec::new();
        for (key, expr) in candidates {
            if self.hoisted_num_key(&key).is_some() {
                continue;
            }
            let constant = self.basic.then(|| self.const_num(&expr)).flatten();
            if constant.is_some() {
                // 定数表は命令列全体で引くので、先に計算した一時値と同じ番号を使わない。
                self.n_top = self.n_top.max(self.n_max);
            }
            let top = self.n_top;
            let hold = self.alloc_n();
            if let Some(value) = constant {
                let c = self.code.consts.len() as u32;
                self.code.consts.push(value);
                self.op(Op::NImm { dst: hold, c });
                self.code.const_holds.push((hold, value));
            } else {
                let value = self.emit_num(&expr);
                self.op(Op::NCopy {
                    dst: hold,
                    src: value,
                });
            }
            self.n_top = top.saturating_add(1);
            self.n_floor = self.n_floor.max(self.n_top);
            entries.push((key, hold));
        }
        entries
    }

    fn hoist_stmt_candidates(
        &self,
        stmt: &Stmt,
        writes: &WriteSet,
        candidates: &mut HashMap<String, Expr>,
    ) {
        match stmt {
            Stmt::Assign { to, value, .. } => {
                if let Some(index) = &to.index {
                    self.hoist_expr_candidates(index, writes, candidates);
                }
                self.hoist_expr_candidates(value, writes, candidates);
            }
            Stmt::Push { value, .. } => self.hoist_expr_candidates(value, writes, candidates),
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.hoist_expr_candidates(cond, writes, candidates);
                for block in then.iter().chain(otherwise) {
                    self.hoist_stmt_candidates(&block.stmt, writes, candidates);
                }
            }
            Stmt::Repeat { times, body } => {
                self.hoist_expr_candidates(times, writes, candidates);
                for block in body {
                    self.hoist_stmt_candidates(&block.stmt, writes, candidates);
                }
            }
            Stmt::RepeatUntil { cond, body } => {
                self.hoist_expr_candidates(cond, writes, candidates);
                for block in body {
                    self.hoist_stmt_candidates(&block.stmt, writes, candidates);
                }
            }
            Stmt::Call { args, outputs, .. } => {
                for expr in args {
                    self.hoist_expr_candidates(expr, writes, candidates);
                }
                for output in outputs {
                    if let Some(index) = &output.to.index {
                        self.hoist_expr_candidates(index, writes, candidates);
                    }
                }
            }
            Stmt::Builtin { args, outputs, .. } => {
                for expr in args.iter().flatten() {
                    self.hoist_expr_candidates(expr, writes, candidates);
                }
                for output in outputs {
                    if let Some(index) = &output.to.index {
                        self.hoist_expr_candidates(index, writes, candidates);
                    }
                }
            }
            Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => {}
        }
    }

    fn hoist_expr_candidates(
        &self,
        expr: &Expr,
        writes: &WriteSet,
        candidates: &mut HashMap<String, Expr>,
    ) {
        if self.hoist_candidate(expr, writes) {
            candidates.insert(format!("{expr:?}"), expr.clone());
            return;
        }
        match expr {
            Expr::Read { place } => {
                if let Some(index) = &place.index {
                    self.hoist_expr_candidates(index, writes, candidates);
                }
            }
            Expr::Binary { a, b, .. } => {
                self.hoist_expr_candidates(a, writes, candidates);
                self.hoist_expr_candidates(b, writes, candidates);
            }
            Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
                self.hoist_expr_candidates(a, writes, candidates);
            }
            Expr::Num { .. }
            | Expr::Text { .. }
            | Expr::Bool { .. }
            | Expr::Arg { .. }
            | Expr::Clock { .. }
            | Expr::ListLength { .. } => {}
        }
    }

    fn hoist_candidate(&self, expr: &Expr, writes: &WriteSet) -> bool {
        let converts_value = match expr {
            Expr::Read { place } => self.val_num_place(place),
            Expr::Arg { name } => self.val_num_arg(name),
            _ => false,
        };
        if !matches!(self.ty(expr), Ty::Num | Ty::Bool) && !converts_value {
            return false;
        }
        let constant = self.const_num(expr).is_some();
        if constant && !self.basic {
            return false;
        }
        let cost = match expr {
            Expr::Binary { kind, .. } => match kind {
                BinaryOp::Contains | BinaryOp::LetterOf | BinaryOp::Join => 3,
                BinaryOp::And | BinaryOp::Or | BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Eq => 0,
                _ => 1,
            },
            Expr::Math { .. } | Expr::Length { .. } | Expr::ListLength { .. } => 2,
            Expr::Read { place } => usize::from(self.val_num_place(place)),
            Expr::Arg { name } => usize::from(self.val_num_arg(name)),
            _ => usize::from(constant && self.basic),
        };
        if cost == 0 {
            return false;
        }
        let deps = self.expr_deps(expr);
        !(writes.all || deps.iter().any(|dep| writes.deps.contains(dep)))
    }

    fn val_num_place(&self, place: &Place) -> bool {
        place.index.is_none()
            && matches!(
                slot_named(self.sem, self.func, &place.var),
                Some(Slot::Val(_))
            )
    }

    fn val_num_arg(&self, name: &str) -> bool {
        let Some(func) = self.func else {
            return false;
        };
        matches!(
            crate::analyze::param_slot(self.sem, func, name),
            Some(Slot::Val(_))
        )
    }

    fn emit_num(&mut self, expr: &Expr) -> u16 {
        let key = format!("{expr:?}");
        if let Some(reg) = self.hoisted_num_key(&key) {
            return reg;
        }
        self.emit_num_uncached(expr)
    }

    fn expr_deps(&self, expr: &Expr) -> Vec<CacheDep> {
        let mut deps = Vec::new();
        self.add_expr_deps(expr, &mut deps);
        deps
    }

    fn add_expr_deps(&self, expr: &Expr, deps: &mut Vec<CacheDep>) {
        match expr {
            Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. } | Expr::Clock { .. } => {}
            Expr::Read { place } => self.add_place_deps(place, deps),
            Expr::Arg { name } => {
                if let Some(func) = self.func
                    && let Some(slot) = crate::analyze::param_slot(self.sem, func, name)
                    && let Some(dep) = cache_dep(slot)
                {
                    add_dep(deps, dep);
                }
            }
            Expr::Binary { a, b, .. } => {
                self.add_expr_deps(a, deps);
                self.add_expr_deps(b, deps);
            }
            Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
                self.add_expr_deps(a, deps);
            }
            Expr::ListLength { list } => {
                if let Some(slot) = global_list_slot(self.sem, list) {
                    add_dep(deps, CacheDep::List(slot));
                }
            }
        }
    }

    fn add_place_deps(&self, place: &Place, deps: &mut Vec<CacheDep>) {
        if let Some(index) = &place.index {
            self.add_expr_deps(index, deps);
        }
        if let Some(slot) = slot_named(self.sem, self.func, &place.var)
            && let Some(dep) = cache_dep(slot)
        {
            add_dep(deps, dep);
        }
    }

    fn emit_num_uncached(&mut self, expr: &Expr) -> u16 {
        if let Some(value) = self.const_num(expr) {
            return self.imm_n(value);
        }
        match expr {
            Expr::Num { value } => self.imm_n(num(*value)),
            Expr::Bool { value } => self.imm_n(if *value { 1.0 } else { 0.0 }),
            Expr::Text { value } => self.imm_n(to_number(&Cell::text(value))),
            Expr::Read { place } => self.read_num(place),
            Expr::Arg { name } => self.arg_num(name),
            Expr::Clock { clock } => {
                let dst = self.alloc_n();
                self.op(Op::Clock {
                    dst,
                    kind: clock_kind(*clock),
                });
                dst
            }
            Expr::Binary { kind, a, b } => self.emit_bin_num(*kind, a, b),
            Expr::Not { .. } => self.emit_cond(expr),
            Expr::Math { kind, a } => {
                let a = self.emit_num(a);
                let dst = self.alloc_n();
                self.op(Op::NUn {
                    kind: math_kind(*kind),
                    dst,
                    a,
                });
                dst
            }
            Expr::Length { a } => {
                let src = self.emit_val(a);
                let dst = self.alloc_n();
                self.op(Op::VLen { dst, src });
                dst
            }
            Expr::ListLength { list } => {
                let dst = self.alloc_n();
                let list = global_list_slot(self.sem, list).unwrap_or(0);
                self.op(Op::LLen { dst, list });
                dst
            }
        }
    }

    fn emit_bin_num(&mut self, kind: BinaryOp, a: &Expr, b: &Expr) -> u16 {
        if let Some(dst) = self.emit_bin3(kind, a, b) {
            return dst;
        }
        match kind {
            BinaryOp::Add => self.bin(BIN_ADD, a, b),
            BinaryOp::Sub => self.bin(BIN_SUB, a, b),
            BinaryOp::Mul => self.bin(BIN_MUL, a, b),
            BinaryOp::Div => self.bin(BIN_DIV, a, b),
            BinaryOp::Mod => self.bin(BIN_MOD, a, b),
            BinaryOp::Lt => self.emit_cmp(CMP_LT, a, b),
            BinaryOp::Gt => self.emit_cmp(CMP_GT, a, b),
            BinaryOp::Eq => self.emit_cmp(CMP_EQ, a, b),
            BinaryOp::And | BinaryOp::Or => self.emit_cond_bin(kind, a, b),
            BinaryOp::Join | BinaryOp::LetterOf => {
                let src = self.emit_val_bin(kind, a, b);
                let dst = self.alloc_n();
                self.op(Op::VToNum { dst, src });
                dst
            }
            BinaryOp::Contains => {
                let hay = self.emit_val(a);
                let needle = self.emit_val(b);
                let dst = self.alloc_n();
                self.op(Op::VContains { dst, hay, needle });
                dst
            }
        }
    }

    fn emit_bin3(&mut self, kind: BinaryOp, a: &Expr, b: &Expr) -> Option<u16> {
        if self.basic {
            return None;
        }
        let outer = arithmetic_kind(kind)?;
        if let Some((left, left_a, left_b)) = arithmetic_inner(a)
            && let Some((right, right_a, right_b)) = arithmetic_inner(b)
            && self.const_num(a).is_none()
            && self.const_num(b).is_none()
        {
            let a = self.emit_num(left_a);
            let b = self.emit_num(left_b);
            let c = self.emit_num(right_a);
            let d = self.emit_num(right_b);
            let dst = self.alloc_n();
            self.op(Op::NBin4 {
                outer,
                left,
                right,
                dst,
                a,
                b,
                c,
                d,
            });
            return Some(dst);
        }
        if let Some((inner, inner_a, inner_b)) = arithmetic_inner(a)
            && self.const_num(a).is_none()
        {
            let x = self.emit_num(inner_a);
            let y = self.emit_num(inner_b);
            let z = self.emit_num(b);
            let dst = self.alloc_n();
            self.op(Op::NBin3 {
                outer,
                inner,
                inner_left: 1,
                dst,
                a: x,
                b: y,
                c: z,
            });
            return Some(dst);
        }
        if let Some((inner, inner_a, inner_b)) = arithmetic_inner(b)
            && self.const_num(b).is_none()
        {
            let z = self.emit_num(a);
            let x = self.emit_num(inner_a);
            let y = self.emit_num(inner_b);
            let dst = self.alloc_n();
            self.op(Op::NBin3 {
                outer,
                inner,
                inner_left: 0,
                dst,
                a: x,
                b: y,
                c: z,
            });
            return Some(dst);
        }
        None
    }

    fn emit_cond_bin(&mut self, kind: BinaryOp, a: &Expr, b: &Expr) -> u16 {
        let left_src = self.emit_cond(a);
        let cached = self.read_num_cache.values().any(|&reg| reg == left_src);
        let left = if self.is_fixed_reg(left_src) || cached {
            let copy = self.alloc_n();
            self.op(Op::NCopy {
                dst: copy,
                src: left_src,
            });
            copy
        } else {
            left_src
        };
        let skip = if kind == BinaryOp::And {
            self.jump_if_not(left)
        } else {
            self.jump_if(left)
        };
        let right = self.emit_cond(b);
        self.op(Op::NCopy {
            dst: left,
            src: right,
        });
        self.patch(skip);
        left
    }

    fn emit_val_bin(&mut self, kind: BinaryOp, a: &Expr, b: &Expr) -> u16 {
        match kind {
            BinaryOp::Join => {
                if self.basic {
                    let a = self.emit_val(a);
                    let b = self.emit_val(b);
                    let dst = self.alloc_v();
                    self.op(Op::VJoin { dst, a, b });
                    return dst;
                }
                let a_num = self.join_numish(a);
                let b_num = self.join_numish(b);
                let a = if a_num {
                    self.emit_num(a)
                } else {
                    self.emit_val(a)
                };
                let b = if b_num {
                    self.emit_num(b)
                } else {
                    self.emit_val(b)
                };
                let dst = self.alloc_v();
                if a_num || b_num {
                    self.op(Op::VJoinMixed {
                        dst,
                        a,
                        b,
                        nums: u8::from(a_num) | (u8::from(b_num) << 1),
                    });
                } else {
                    self.op(Op::VJoin { dst, a, b });
                }
                dst
            }
            BinaryOp::LetterOf => {
                let i = self.emit_num(a);
                let s = self.emit_val(b);
                let dst = self.alloc_v();
                self.op(Op::VLetter { dst, s, i });
                dst
            }
            _ => self.imm_text(""),
        }
    }

    fn bin(&mut self, kind: u8, a: &Expr, b: &Expr) -> u16 {
        if self.basic {
            let a = self.emit_num(a);
            let b = self.emit_num(b);
            let dst = self.alloc_n();
            self.op(Op::NBin { kind, dst, a, b });
            return dst;
        }
        if let Some((base, len, index_kind, index_a, index_b)) = self.num_array_parts(a) {
            let index_a = self.emit_num(index_a);
            let index_b = self.emit_num(index_b);
            let other = self.emit_num(b);
            let value = self.alloc_n();
            let dst = self.alloc_n();
            self.op(Op::NBinLoadAt {
                kind,
                index_kind,
                dst,
                value,
                base,
                len,
                a: index_a,
                b: index_b,
                other,
                array_first: 1,
            });
            return dst;
        }
        if let Some((base, len, index_kind, index_a, index_b)) = self.num_array_parts(b) {
            let other = self.emit_num(a);
            let index_a = self.emit_num(index_a);
            let index_b = self.emit_num(index_b);
            let value = self.alloc_n();
            let dst = self.alloc_n();
            self.op(Op::NBinLoadAt {
                kind,
                index_kind,
                dst,
                value,
                base,
                len,
                a: index_a,
                b: index_b,
                other,
                array_first: 0,
            });
            return dst;
        }
        let (a_slot, b_slot, a_val, b_val) = self.direct_num_operands(a, b);
        let a_reg = if a_slot.is_none() && a_val.is_none() {
            Some(self.emit_num(a))
        } else {
            None
        };
        let b_reg = if b_slot.is_none() && b_val.is_none() {
            Some(self.emit_num(b))
        } else {
            None
        };
        let dst = self.alloc_n();
        if a_slot.is_some() || b_slot.is_some() {
            let mut slots = 0;
            if a_slot.is_some() {
                slots |= 1;
            }
            if b_slot.is_some() {
                slots |= 2;
            }
            self.op(Op::NBinVar {
                kind,
                dst,
                a: a_slot.or(a_reg).unwrap_or(0),
                b: b_slot.or(b_reg).unwrap_or(0),
                slots,
            });
        } else if a_val.is_some() || b_val.is_some() {
            let mut vals = 0;
            if a_val.is_some() {
                vals |= 1;
            }
            if b_val.is_some() {
                vals |= 2;
            }
            self.op(Op::NBinVal {
                kind,
                dst,
                a: a_val.or(a_reg).unwrap_or(0),
                b: b_val.or(b_reg).unwrap_or(0),
                vals,
            });
        } else {
            self.op(Op::NBin {
                kind,
                dst,
                a: a_reg.unwrap_or(0),
                b: b_reg.unwrap_or(0),
            });
        }
        dst
    }

    fn direct_num_operands(
        &self,
        a: &Expr,
        b: &Expr,
    ) -> (Option<u16>, Option<u16>, Option<u16>, Option<u16>) {
        let a_slot = self.direct_num_slot(a);
        let b_slot = self.direct_num_slot(b);
        let a_val = self.direct_val_reg(a);
        let b_val = self.direct_val_reg(b);
        if (a_slot.is_some() || b_slot.is_some()) && (a_val.is_some() || b_val.is_some()) {
            (None, None, None, None)
        } else {
            (a_slot, b_slot, a_val, b_val)
        }
    }

    fn direct_num_slot(&self, expr: &Expr) -> Option<u16> {
        match expr {
            Expr::Read { place } if place.index.is_none() => {
                match slot_named(self.sem, self.func, &place.var)? {
                    Slot::Num(slot) if self.scalar_reg(slot).is_none() => u16::try_from(slot).ok(),
                    _ => None,
                }
            }
            Expr::Arg { name } => {
                let func = self.func?;
                match crate::analyze::param_slot(self.sem, func, name)? {
                    Slot::Num(slot) if self.scalar_reg(slot).is_none() => u16::try_from(slot).ok(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn direct_val_reg(&self, expr: &Expr) -> Option<u16> {
        match expr {
            Expr::Read { place } if place.index.is_none() => {
                match slot_named(self.sem, self.func, &place.var)? {
                    Slot::Val(slot) => self.scalar_val_reg(slot),
                    _ => None,
                }
            }
            Expr::Arg { name } => {
                let func = self.func?;
                match crate::analyze::param_slot(self.sem, func, name)? {
                    Slot::Val(slot) => self.scalar_val_reg(slot),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn emit_cmp(&mut self, kind: u8, a: &Expr, b: &Expr) -> u16 {
        let dst = self.alloc_n();
        if self.numish(a) && self.numish(b) {
            if self.basic {
                let a = self.emit_num(a);
                let b = self.emit_num(b);
                self.op(Op::NCmp { kind, dst, a, b });
                return dst;
            }
            let (a_slot, b_slot, a_val, b_val) = self.direct_num_operands(a, b);
            let a_reg = if a_slot.is_none() && a_val.is_none() {
                Some(self.emit_num(a))
            } else {
                None
            };
            let b_reg = if b_slot.is_none() && b_val.is_none() {
                Some(self.emit_num(b))
            } else {
                None
            };
            if a_slot.is_some() || b_slot.is_some() {
                let mut slots = 0;
                if a_slot.is_some() {
                    slots |= 1;
                }
                if b_slot.is_some() {
                    slots |= 2;
                }
                self.op(Op::NCmpVar {
                    kind,
                    dst,
                    a: a_slot.or(a_reg).unwrap_or(0),
                    b: b_slot.or(b_reg).unwrap_or(0),
                    slots,
                });
            } else if a_val.is_some() || b_val.is_some() {
                let mut vals = 0;
                if a_val.is_some() {
                    vals |= 1;
                }
                if b_val.is_some() {
                    vals |= 2;
                }
                self.op(Op::NCmpVal {
                    kind,
                    dst,
                    a: a_val.or(a_reg).unwrap_or(0),
                    b: b_val.or(b_reg).unwrap_or(0),
                    vals,
                });
            } else {
                self.op(Op::NCmp {
                    kind,
                    dst,
                    a: a_reg.unwrap_or(0),
                    b: b_reg.unwrap_or(0),
                });
            }
        } else {
            let a = self.emit_val(a);
            let b = self.emit_val(b);
            self.op(Op::VCmp { kind, dst, a, b });
        }
        dst
    }

    fn cmp_branch(&mut self, expr: &Expr) -> Option<(u8, u16, u16)> {
        let Expr::Binary { kind, a, b } = expr else {
            return None;
        };
        let kind = match kind {
            BinaryOp::Lt => CMP_LT,
            BinaryOp::Gt => CMP_GT,
            BinaryOp::Eq => CMP_EQ,
            _ => return None,
        };
        if !self.numish(a) || !self.numish(b) || self.const_num(expr).is_some() {
            return None;
        }
        let a = self.emit_num(a);
        let b = self.emit_num(b);
        Some((kind, a, b))
    }

    fn emit_false_jumps(&mut self, expr: &Expr) -> Vec<usize> {
        if self.basic {
            let cond = self.emit_cond(expr);
            return vec![self.jump_if_not(cond)];
        }
        self.emit_false_jumps_inner(expr)
    }

    fn emit_false_jumps_inner(&mut self, expr: &Expr) -> Vec<usize> {
        if let Some(value) = self.const_cond(expr) {
            if value {
                return Vec::new();
            }
            return vec![self.jump()];
        }
        match expr {
            Expr::Binary {
                kind: BinaryOp::And,
                a,
                b,
            } => {
                let mut out = self.emit_false_jumps(a);
                out.extend(self.emit_false_jumps(b));
                out
            }
            Expr::Binary {
                kind: BinaryOp::Or,
                a,
                b,
            } => {
                let true_jumps = self.emit_true_jumps(a);
                let out = self.emit_false_jumps(b);
                let end = self.code.ops.len() as u32;
                for at in true_jumps {
                    self.patch_to(at, end);
                }
                out
            }
            Expr::Not { a } => self.emit_true_jumps(a),
            _ => vec![self.emit_simple_jump(expr, false)],
        }
    }

    fn emit_true_jumps(&mut self, expr: &Expr) -> Vec<usize> {
        if self.basic {
            let cond = self.emit_cond(expr);
            return vec![self.jump_if(cond)];
        }
        self.emit_true_jumps_inner(expr)
    }

    fn emit_true_jumps_inner(&mut self, expr: &Expr) -> Vec<usize> {
        if let Some(value) = self.const_cond(expr) {
            if value {
                return vec![self.jump()];
            }
            return Vec::new();
        }
        match expr {
            Expr::Binary {
                kind: BinaryOp::Or,
                a,
                b,
            } => {
                let mut out = self.emit_true_jumps(a);
                out.extend(self.emit_true_jumps(b));
                out
            }
            Expr::Binary {
                kind: BinaryOp::And,
                a,
                b,
            } => {
                let false_jumps = self.emit_false_jumps(a);
                let out = self.emit_true_jumps(b);
                let end = self.code.ops.len() as u32;
                for at in false_jumps {
                    self.patch_to(at, end);
                }
                out
            }
            Expr::Not { a } => self.emit_false_jumps(a),
            _ => vec![self.emit_simple_jump(expr, true)],
        }
    }

    fn emit_simple_jump(&mut self, expr: &Expr, on_true: bool) -> usize {
        if let Some(cond) = self.hoisted_num_key(&format!("{expr:?}")) {
            return if on_true {
                self.jump_if(cond)
            } else {
                self.jump_if_not(cond)
            };
        }
        if let Some(at) = self.contains_jump(expr, on_true) {
            return at;
        }
        if let Some(at) = self.num_at_cmp_jump(expr, on_true) {
            return at;
        }
        if let Some((kind, a, b)) = self.cmp_branch(expr) {
            let at = self.code.ops.len();
            if on_true {
                self.op(Op::JumpCmpIf { kind, a, b, ip: 0 });
            } else {
                self.op(Op::JumpCmpIfNot { kind, a, b, ip: 0 });
            }
            return at;
        }
        if self.ty(expr) == Ty::Num {
            let cond = self.emit_num(expr);
            return if on_true {
                self.jump_if(cond)
            } else {
                self.jump_if_not(cond)
            };
        }
        if let Some(cond) = self.val_branch(expr) {
            let at = self.code.ops.len();
            if on_true {
                self.op(Op::JumpVIf { r: cond, ip: 0 });
            } else {
                self.op(Op::JumpVIfNot { r: cond, ip: 0 });
            }
            return at;
        }
        let cond = self.emit_cond(expr);
        if on_true {
            self.jump_if(cond)
        } else {
            self.jump_if_not(cond)
        }
    }

    fn contains_jump(&mut self, expr: &Expr, on_true: bool) -> Option<usize> {
        let Expr::Binary {
            kind: BinaryOp::Contains,
            a,
            b,
        } = expr
        else {
            return None;
        };
        let hay = self.emit_val(a);
        let needle = self.emit_val(b);
        let at = self.code.ops.len();
        if on_true {
            self.op(Op::JumpContainsIf { hay, needle, ip: 0 });
        } else {
            self.op(Op::JumpContainsIfNot { hay, needle, ip: 0 });
        }
        Some(at)
    }

    fn num_at_cmp_jump(&mut self, expr: &Expr, on_true: bool) -> Option<usize> {
        let Expr::Binary { kind, a, b } = expr else {
            return None;
        };
        let kind = match kind {
            BinaryOp::Lt => CMP_LT,
            BinaryOp::Gt => CMP_GT,
            BinaryOp::Eq => CMP_EQ,
            _ => return None,
        };
        if self.const_num(expr).is_some() {
            return None;
        }
        if self.ty(a) == Ty::Num
            && !self.numish(b)
            && let Some((base, len, index_kind, index_a, index_b)) = self.num_array_parts(b)
        {
            let num = self.emit_num(a);
            let index_a = self.emit_num(index_a);
            let index_b = self.emit_num(index_b);
            let cmp = crate::op::NumAtCmp {
                kind,
                num,
                base,
                len,
                index_kind,
                a: index_a,
                b: index_b,
                num_first: 1,
            };
            return Some(self.num_at_jump_op(cmp, on_true));
        }
        if self.ty(b) == Ty::Num
            && !self.numish(a)
            && let Some((base, len, index_kind, index_a, index_b)) = self.num_array_parts(a)
        {
            let index_a = self.emit_num(index_a);
            let index_b = self.emit_num(index_b);
            let num = self.emit_num(b);
            let cmp = crate::op::NumAtCmp {
                kind,
                num,
                base,
                len,
                index_kind,
                a: index_a,
                b: index_b,
                num_first: 0,
            };
            return Some(self.num_at_jump_op(cmp, on_true));
        }
        None
    }

    fn num_array_parts<'e>(&self, expr: &'e Expr) -> Option<(u32, u32, u8, &'e Expr, &'e Expr)> {
        let Expr::Read { place } = expr else {
            return None;
        };
        let index = place.index.as_deref()?;
        let Expr::Binary { kind, a, b } = index else {
            return None;
        };
        let kind = arithmetic_kind(*kind)?;
        let Some(Slot::Nums { base, len }) = slot_named(self.sem, self.func, &place.var) else {
            return None;
        };
        Some((base, len, kind, a, b))
    }

    fn num_at_jump_op(&mut self, cmp: crate::op::NumAtCmp, on_true: bool) -> usize {
        let at = self.code.ops.len();
        if on_true {
            self.op(Op::JumpCmpNumAtIf { cmp, ip: 0 });
        } else {
            self.op(Op::JumpCmpNumAtIfNot { cmp, ip: 0 });
        }
        at
    }

    fn val_branch(&mut self, expr: &Expr) -> Option<u16> {
        if self.const_cond(expr).is_some() {
            return None;
        }
        match expr {
            Expr::Read { .. }
            | Expr::Arg { .. }
            | Expr::Text { .. }
            | Expr::Binary {
                kind: BinaryOp::Join | BinaryOp::LetterOf,
                ..
            } => Some(self.emit_val(expr)),
            _ => None,
        }
    }

    fn emit_cond(&mut self, expr: &Expr) -> u16 {
        if let Some(value) = self.const_cond(expr) {
            return self.imm_n(if value { 1.0 } else { 0.0 });
        }
        match expr {
            Expr::Not { a } => {
                let a = self.emit_cond(a);
                let zero = self.imm_n(0.0);
                let dst = self.alloc_n();
                self.op(Op::NCmp {
                    kind: CMP_EQ,
                    dst,
                    a,
                    b: zero,
                });
                dst
            }
            Expr::Binary {
                kind: kind @ (BinaryOp::And | BinaryOp::Or),
                a,
                b,
            } => self.emit_cond_bin(*kind, a, b),
            Expr::Binary {
                kind: BinaryOp::Lt,
                a,
                b,
            } => self.emit_cmp(CMP_LT, a, b),
            Expr::Binary {
                kind: BinaryOp::Gt,
                a,
                b,
            } => self.emit_cmp(CMP_GT, a, b),
            Expr::Binary {
                kind: BinaryOp::Eq,
                a,
                b,
            } => self.emit_cmp(CMP_EQ, a, b),
            Expr::Binary {
                kind: BinaryOp::Contains,
                a,
                b,
            } => self.emit_bin_num(BinaryOp::Contains, a, b),
            Expr::Bool { value } => self.imm_n(if *value { 1.0 } else { 0.0 }),
            Expr::Num { value } => self.imm_n(if crate::value::truth_num(num(*value)) {
                1.0
            } else {
                0.0
            }),
            other if self.ty(other) == Ty::Num => {
                let src = self.emit_num(other);
                let dst = self.alloc_n();
                self.op(Op::NTruth { dst, src });
                dst
            }
            other => {
                let src = self.emit_val(other);
                let dst = self.alloc_n();
                self.op(Op::VTruth { dst, src });
                dst
            }
        }
    }

    fn emit_val(&mut self, expr: &Expr) -> u16 {
        if let Some(value) = self.const_text(expr) {
            return self.imm_text(&value);
        }
        match expr {
            Expr::Text { value } => self.imm_text(value),
            Expr::Bool { value } => {
                let dst = self.alloc_v();
                self.op(Op::VBool {
                    dst,
                    v: u8::from(*value),
                });
                dst
            }
            Expr::Read { place } => self.read_val(place),
            Expr::Arg { name } => self.arg_val(name),
            Expr::Binary {
                kind: kind @ (BinaryOp::Join | BinaryOp::LetterOf),
                a,
                b,
            } => self.emit_val_bin(*kind, a, b),
            other if self.ty(other) == Ty::Bool => {
                let src = self.emit_cond(other);
                let dst = self.alloc_v();
                self.op(Op::VFromFlag { dst, src });
                dst
            }
            other => {
                let src = self.emit_num(other);
                let dst = self.alloc_v();
                self.op(Op::VFromNum { dst, src });
                dst
            }
        }
    }

    fn const_num(&self, expr: &Expr) -> Option<f64> {
        const_num(expr)
    }

    fn const_cond(&self, expr: &Expr) -> Option<bool> {
        if matches!(
            expr,
            Expr::Text { .. }
                | Expr::Binary {
                    kind: BinaryOp::Join | BinaryOp::LetterOf | BinaryOp::Contains,
                    ..
                }
        ) {
            return None;
        }
        self.const_num(expr).map(crate::value::truth_num)
    }

    fn const_text(&self, expr: &Expr) -> Option<String> {
        const_text(expr)
    }

    fn read_num(&mut self, place: &Place) -> u16 {
        let Some(slot) = slot_named(self.sem, self.func, &place.var) else {
            return self.imm_n(0.0);
        };
        if let Slot::Num(slot) = slot
            && let Some(reg) = self.scalar_reg(slot)
        {
            return reg;
        }
        if let Slot::Val(slot) = slot
            && let Some(src) = self.scalar_val_reg(slot)
        {
            let dst = self.alloc_n();
            self.op(Op::VToNum { dst, src });
            return dst;
        }
        if self.basic
            && place.index.is_none()
            && let Slot::Num(slot) = slot
        {
            if let Some(reg) = self.read_num_cache.get(&slot).copied() {
                return reg;
            }
            let dst = self.alloc_n();
            self.op(Op::NLoad { dst, slot });
            self.read_num_cache.insert(slot, dst);
            return dst;
        }
        let dst = self.alloc_n();
        match slot {
            Slot::Num(slot) => self.op(Op::NLoad { dst, slot }),
            Slot::Nums { base, len } => {
                if !self.basic
                    && let Some((kind, a, b)) = self.arithmetic_index(place)
                {
                    self.op(Op::NLoadAtBin {
                        kind,
                        dst,
                        base,
                        len,
                        a,
                        b,
                    });
                } else {
                    let idx = self.index_reg(place);
                    self.op(Op::NLoadAt {
                        dst,
                        base,
                        len,
                        idx,
                    });
                }
            }
            Slot::Val(slot) => {
                let src = self.alloc_v();
                self.op(Op::VLoad { dst: src, slot });
                self.op(Op::VToNum { dst, src });
            }
            Slot::Vals { base, len } => {
                let idx = self.index_reg(place);
                let src = self.alloc_v();
                self.op(Op::VLoadAt {
                    dst: src,
                    base,
                    len,
                    idx,
                });
                self.op(Op::VToNum { dst, src });
            }
            Slot::List(list) => {
                if self.basic {
                    let idx = self.index_reg(place);
                    let src = self.alloc_v();
                    self.op(Op::LLoad {
                        dst: src,
                        list,
                        idx,
                    });
                    self.op(Op::VToNum { dst, src });
                } else if let Some((kind, a, b)) = self.arithmetic_index(place) {
                    self.op(Op::LLoadNumBin {
                        kind,
                        dst,
                        list,
                        a,
                        b,
                    });
                } else {
                    let idx = self.index_reg(place);
                    self.op(Op::LLoadNum { dst, list, idx });
                }
            }
            Slot::Empty => {
                let c = self.zero_const();
                self.op(Op::NImm { dst, c });
            }
        }
        dst
    }

    fn read_val(&mut self, place: &Place) -> u16 {
        let Some(slot) = slot_named(self.sem, self.func, &place.var) else {
            return self.imm_text("");
        };
        if let Slot::Val(slot) = slot
            && let Some(reg) = self.scalar_val_reg(slot)
        {
            return reg;
        }
        let dst = self.alloc_v();
        match slot {
            Slot::Num(slot) => {
                let src = if let Some(reg) = self.scalar_reg(slot) {
                    reg
                } else {
                    let src = self.alloc_n();
                    self.op(Op::NLoad { dst: src, slot });
                    src
                };
                self.op(Op::VFromNum { dst, src });
            }
            Slot::Nums { base, len } => {
                let idx = self.index_reg(place);
                self.op(Op::VLoadNumAt {
                    dst,
                    base,
                    len,
                    idx,
                });
            }
            Slot::Val(slot) => self.op(Op::VLoad { dst, slot }),
            Slot::Vals { base, len } => {
                let idx = self.index_reg(place);
                self.op(Op::VLoadAt {
                    dst,
                    base,
                    len,
                    idx,
                });
            }
            Slot::List(list) => {
                let idx = self.index_reg(place);
                self.op(Op::LLoad { dst, list, idx });
            }
            Slot::Empty => {
                let s = self.intern("");
                self.op(Op::VImm { dst, s });
            }
        }
        dst
    }

    fn arithmetic_index(&mut self, place: &Place) -> Option<(u8, u16, u16)> {
        let index = place.index.as_deref()?;
        if self.const_num(index).is_some() {
            return None;
        }
        let Expr::Binary { kind, a, b } = index else {
            return None;
        };
        let kind = arithmetic_kind(*kind)?;
        let a = self.emit_num(a);
        let b = self.emit_num(b);
        Some((kind, a, b))
    }

    fn index_reg(&mut self, place: &Place) -> u16 {
        match &place.index {
            Some(index) => self.emit_num(index),
            None => self.imm_n(1.0),
        }
    }

    fn arg_num(&mut self, name: &str) -> u16 {
        let Some(func) = self.func else {
            return self.imm_n(0.0);
        };
        let Some(slot) = crate::analyze::param_slot(self.sem, func, name) else {
            return self.imm_n(0.0);
        };
        if let Slot::Num(slot) = slot
            && let Some(reg) = self.scalar_reg(slot)
        {
            return reg;
        }
        if let Slot::Val(slot) = slot
            && let Some(src) = self.scalar_val_reg(slot)
        {
            let dst = self.alloc_n();
            self.op(Op::VToNum { dst, src });
            return dst;
        }
        let dst = self.alloc_n();
        match slot {
            Slot::Num(slot) => self.op(Op::NLoad { dst, slot }),
            Slot::Val(slot) => {
                let src = self.alloc_v();
                self.op(Op::VLoad { dst: src, slot });
                self.op(Op::VToNum { dst, src });
            }
            _ => {
                let c = self.zero_const();
                self.op(Op::NImm { dst, c });
            }
        }
        dst
    }

    fn arg_val(&mut self, name: &str) -> u16 {
        let Some(func) = self.func else {
            return self.imm_text("");
        };
        let Some(slot) = crate::analyze::param_slot(self.sem, func, name) else {
            return self.imm_text("");
        };
        if let Slot::Val(slot) = slot
            && let Some(reg) = self.scalar_val_reg(slot)
        {
            return reg;
        }
        let dst = self.alloc_v();
        match slot {
            Slot::Num(slot) => {
                let src = if let Some(reg) = self.scalar_reg(slot) {
                    reg
                } else {
                    let src = self.alloc_n();
                    self.op(Op::NLoad { dst: src, slot });
                    src
                };
                self.op(Op::VFromNum { dst, src });
            }
            Slot::Val(slot) => self.op(Op::VLoad { dst, slot }),
            _ => {
                let s = self.intern("");
                self.op(Op::VImm { dst, s });
            }
        }
        dst
    }

    fn zero_const(&mut self) -> u32 {
        let c = self.code.consts.len() as u32;
        self.code.consts.push(0.0);
        c
    }

    fn emit_assign(&mut self, place: &Place, how: Assign, expr: &Expr) {
        let Some(slot) = slot_named(self.sem, self.func, &place.var) else {
            return;
        };
        match how {
            Assign::Add | Assign::Mul => {
                if !self.basic
                    && place.index.is_none()
                    && let (Slot::Num(num_slot), Expr::Binary { kind, a, b }) = (slot, expr)
                    && let Some(kind) = arithmetic_kind(*kind)
                    && let Some(reg) = self.scalar_reg(num_slot)
                {
                    let a = self.emit_num(a);
                    let b = self.emit_num(b);
                    let how = if how == Assign::Add { HOW_ADD } else { HOW_MUL };
                    self.op(Op::NBinHowFixed {
                        kind,
                        how,
                        slot: num_slot,
                        reg,
                        a,
                        b,
                    });
                    return;
                }
                let src = self.emit_num(expr);
                let index = place.index.as_ref().map(|_| ());
                let idx = if index.is_some() {
                    self.index_reg(place)
                } else {
                    0
                };
                self.apply_num(slot, idx, index.is_some(), src, how);
            }
            Assign::Join => {
                let src = self.emit_val(expr);
                let indexed = place.index.is_some();
                let idx = if indexed { self.index_reg(place) } else { 0 };
                self.apply_join(slot, idx, indexed, src);
            }
            Assign::Set => {
                if is_num_slot(slot) && self.numish(expr) {
                    if !self.basic
                        && place.index.is_none()
                        && let (Slot::Num(num_slot), Expr::Binary { kind, a, b }) = (slot, expr)
                        && let Some(kind) = arithmetic_kind(*kind)
                    {
                        let a = self.emit_num(a);
                        let b = self.emit_num(b);
                        if let Some(reg) = self.scalar_reg(num_slot) {
                            self.op(Op::NBinStoreFixed {
                                kind,
                                slot: num_slot,
                                reg,
                                a,
                                b,
                            });
                        } else {
                            self.op(Op::NBinStore {
                                kind,
                                slot: num_slot,
                                a,
                                b,
                            });
                        }
                        return;
                    }
                    let src = self.emit_num(expr);
                    let indexed = place.index.is_some();
                    let idx = if indexed { self.index_reg(place) } else { 0 };
                    self.apply_num(slot, idx, indexed, src, how);
                } else {
                    let src = self.emit_val(expr);
                    let indexed = place.index.is_some();
                    let idx = if indexed { self.index_reg(place) } else { 0 };
                    self.apply_val(slot, idx, indexed, src);
                }
            }
        }
    }

    fn apply_num(&mut self, slot: Slot, idx: u16, indexed: bool, src: u16, how: Assign) {
        if is_num_slot(slot) {
            self.num_store(slot, idx, indexed, src, how);
            return;
        }
        match how {
            Assign::Set => {
                let dst = self.alloc_v();
                self.op(Op::VFromNum { dst, src });
                self.val_store(slot, idx, indexed, dst, Assign::Set);
            }
            Assign::Add => self.val_num_how(slot, idx, indexed, src, HOW_ADD),
            Assign::Mul => self.val_num_how(slot, idx, indexed, src, HOW_MUL),
            Assign::Join => {
                let dst = self.alloc_v();
                self.op(Op::VFromNum { dst, src });
                self.apply_join(slot, idx, indexed, dst);
            }
        }
    }

    fn num_store(&mut self, slot: Slot, idx: u16, indexed: bool, src: u16, how: Assign) {
        if let Slot::Num(slot) = slot
            && let Some(reg) = self.scalar_reg(slot)
        {
            match how {
                Assign::Set => self.op(Op::NStoreFixed { slot, reg, src }),
                Assign::Add => self.op(Op::NAddToFixed { slot, reg, src }),
                Assign::Mul => self.op(Op::NMulToFixed { slot, reg, src }),
                Assign::Join => {}
            }
            return;
        }
        match (slot, indexed, how) {
            (Slot::Num(slot), _, Assign::Set) => self.op(Op::NStore { slot, src }),
            (Slot::Num(slot), _, Assign::Add) => self.op(Op::NAddTo { slot, src }),
            (Slot::Num(slot), _, Assign::Mul) => self.op(Op::NMulTo { slot, src }),
            (Slot::Nums { base, len }, true, Assign::Set) => self.op(Op::NStoreAt {
                base,
                len,
                idx,
                src,
            }),
            (Slot::Nums { base, len }, true, Assign::Add) => self.op(Op::NAddAt {
                base,
                len,
                idx,
                src,
            }),
            (Slot::Nums { base, len }, true, Assign::Mul) => self.op(Op::NMulAt {
                base,
                len,
                idx,
                src,
            }),
            _ => {}
        }
    }

    fn apply_val(&mut self, slot: Slot, idx: u16, indexed: bool, src: u16) {
        if is_num_slot(slot) {
            let dst = self.alloc_n();
            self.op(Op::VToNum { dst, src });
            self.num_store(slot, idx, indexed, dst, Assign::Set);
        } else {
            self.val_store(slot, idx, indexed, src, Assign::Set);
        }
    }

    fn apply_join(&mut self, slot: Slot, idx: u16, indexed: bool, src: u16) {
        if is_num_slot(slot) {
            let dst = self.alloc_n();
            self.op(Op::VToNum { dst, src });
            self.num_store(slot, idx, indexed, dst, Assign::Set);
            return;
        }
        self.val_store(slot, idx, indexed, src, Assign::Join);
    }

    fn val_store(&mut self, slot: Slot, idx: u16, indexed: bool, src: u16, how: Assign) {
        match (slot, indexed, how) {
            (Slot::Val(slot), _, Assign::Set) => self.op(Op::VStore { slot, src }),
            (Slot::Val(slot), _, Assign::Join) => self.op(Op::VJoinTo { slot, src }),
            (Slot::Vals { base, len }, true, Assign::Set) => self.op(Op::VStoreAt {
                base,
                len,
                idx,
                src,
            }),
            (Slot::Vals { base, len }, true, Assign::Join) => self.op(Op::VJoinAt {
                base,
                len,
                idx,
                src,
            }),
            (Slot::List(list), true, Assign::Set) => self.op(Op::LStore { list, idx, src }),
            (Slot::List(list), true, Assign::Join) => self.op(Op::LJoin { list, idx, src }),
            _ => {}
        }
    }

    fn val_num_how(&mut self, slot: Slot, idx: u16, indexed: bool, src: u16, how: u8) {
        match (slot, indexed, how) {
            (Slot::Val(slot), _, HOW_ADD) => self.op(Op::VAddTo { slot, src }),
            (Slot::Val(slot), _, HOW_MUL) => self.op(Op::VMulTo { slot, src }),
            (Slot::Vals { base, len }, true, HOW_ADD) => self.op(Op::VAddAt {
                base,
                len,
                idx,
                src,
            }),
            (Slot::Vals { base, len }, true, HOW_MUL) => self.op(Op::VMulAt {
                base,
                len,
                idx,
                src,
            }),
            (Slot::List(list), true, HOW_ADD) => self.op(Op::LAdd { list, idx, src }),
            (Slot::List(list), true, HOW_MUL) => self.op(Op::LMul { list, idx, src }),
            _ => {}
        }
    }

    fn emit_call(&mut self, name: &str, args: &[Expr], outputs: &[ez_core::Output]) {
        let Some(callee) = self.sem.func_names.get(name).copied() else {
            return;
        };
        let params = self.project.functions[callee].params.clone();
        let output_names = self.project.functions[callee].outputs.clone();
        let mut params_moves = Vec::new();
        let mut prepared_args = Vec::new();
        for (param, arg) in params.iter().zip(args) {
            let Some(slot) = crate::analyze::param_slot(self.sem, callee, param) else {
                continue;
            };
            if self.basic {
                let numeric = matches!(slot, Slot::Num(_) | Slot::Val(_)) && self.numish(arg);
                let src = if numeric {
                    self.emit_num(arg)
                } else {
                    self.emit_val(arg)
                };
                prepared_args.push((slot, numeric, src));
                continue;
            }
            match slot {
                Slot::Num(slot) => {
                    if self.numish(arg) {
                        let src = self.emit_num(arg);
                        params_moves.push(CallMove::Num { slot, src });
                    } else {
                        let src = self.emit_val(arg);
                        params_moves.push(CallMove::NumVal { slot, src });
                    }
                }
                Slot::Val(slot) => {
                    if self.numish(arg) {
                        let src = self.emit_num(arg);
                        params_moves.push(CallMove::ValNum { slot, src });
                    } else {
                        let src = self.emit_val(arg);
                        params_moves.push(CallMove::Val { slot, src });
                    }
                }
                _ => self.store_slot(slot, arg),
            }
        }
        for (slot, numeric, src) in prepared_args {
            if numeric {
                self.apply_num(slot, 0, false, src, Assign::Set);
            } else {
                self.apply_val(slot, 0, false, src);
            }
        }
        let mut moves = Vec::new();
        for (output, name) in outputs.iter().zip(&output_names) {
            let Some(src) = slot_named(self.sem, Some(callee), name) else {
                continue;
            };
            moves.push((src, self.dest_of(&output.to), output.how));
        }
        let index = self.code.calls.len() as u32;
        self.code.calls.push(CallInst {
            func: callee as u16,
            moves: if self.basic { Vec::new() } else { params_moves },
        });
        self.op(Op::Call(index));
        for (src, dest, how) in moves {
            self.transfer(src, dest, how);
        }
    }

    fn store_slot(&mut self, slot: Slot, expr: &Expr) {
        if is_num_slot(slot) && self.numish(expr) {
            let src = self.emit_num(expr);
            self.apply_num(slot, 0, false, src, Assign::Set);
        } else {
            let src = self.emit_val(expr);
            self.apply_val(slot, 0, false, src);
        }
    }

    fn dest_of(&mut self, place: &Place) -> Dest {
        let Some(slot) = slot_named(self.sem, self.func, &place.var) else {
            return Dest::Num(0);
        };
        let idx = if place.index.is_some() {
            self.index_reg(place)
        } else {
            0
        };
        match slot {
            Slot::Num(slot) => Dest::Num(slot),
            Slot::Nums { base, len } => Dest::NumAt { base, len, idx },
            Slot::Val(slot) => Dest::Val(slot),
            Slot::Vals { base, len } => Dest::ValAt { base, len, idx },
            Slot::List(id) => Dest::List { id, idx },
            Slot::Empty => Dest::Num(0),
        }
    }

    fn transfer(&mut self, src: Slot, dest: Dest, how: Assign) {
        if !self.basic {
            match (src, dest, how) {
                (Slot::Num(src), Dest::Num(dst), Assign::Set) => {
                    self.op(Op::NMove { dst, src });
                    return;
                }
                (Slot::Val(src), Dest::Val(dst), Assign::Set) => {
                    self.op(Op::VMove { dst, src });
                    return;
                }
                _ => {}
            }
        }
        match src {
            Slot::Num(slot) => {
                let reg = self.alloc_n();
                self.op(Op::NLoad { dst: reg, slot });
                self.apply_dest_num(dest, reg, how);
            }
            Slot::Val(slot) => {
                let reg = self.alloc_v();
                self.op(Op::VLoad { dst: reg, slot });
                match how {
                    Assign::Add | Assign::Mul => {
                        let n = self.alloc_n();
                        self.op(Op::VToNum { dst: n, src: reg });
                        self.apply_dest_num(dest, n, how);
                    }
                    Assign::Set => self.apply_dest_val(dest, reg, Assign::Set),
                    Assign::Join => self.apply_dest_val(dest, reg, Assign::Join),
                }
            }
            _ => {}
        }
    }

    fn apply_dest_num(&mut self, dest: Dest, src: u16, how: Assign) {
        match dest {
            Dest::Num(slot) => self.num_store(Slot::Num(slot), 0, false, src, how),
            Dest::NumAt { base, len, idx } => {
                self.num_store(Slot::Nums { base, len }, idx, true, src, how)
            }
            Dest::Val(slot) => self.apply_num(Slot::Val(slot), 0, false, src, how),
            Dest::ValAt { base, len, idx } => {
                self.apply_num(Slot::Vals { base, len }, idx, true, src, how)
            }
            Dest::List { id, idx } => self.apply_num(Slot::List(id), idx, true, src, how),
        }
    }

    fn apply_dest_val(&mut self, dest: Dest, src: u16, how: Assign) {
        let (slot, idx, indexed) = match dest {
            Dest::Num(slot) => (Slot::Num(slot), 0, false),
            Dest::NumAt { base, len, idx } => (Slot::Nums { base, len }, idx, true),
            Dest::Val(slot) => (Slot::Val(slot), 0, false),
            Dest::ValAt { base, len, idx } => (Slot::Vals { base, len }, idx, true),
            Dest::List { id, idx } => (Slot::List(id), idx, true),
        };
        if how == Assign::Join {
            self.apply_join(slot, idx, indexed, src);
        } else {
            self.apply_val(slot, idx, indexed, src);
        }
    }

    fn emit_builtin(
        &mut self,
        id: BlockId,
        builtin: Builtin,
        args: &[Option<Expr>],
        outputs: &[ez_core::Output],
    ) {
        match builtin {
            Builtin::Easing => self.emit_ease(args, outputs),
            Builtin::BatchEasing => self.emit_batch(args, outputs),
            Builtin::Queue | Builtin::HsvaQueue | Builtin::Line | Builtin::Arc | Builtin::Shape => {
                self.emit_draw(id, builtin, args)
            }
            Builtin::Shockwave => self.emit_shock(id, args),
            Builtin::Effect | Builtin::Cbg => self.emit_effect(builtin, args),
            Builtin::Rotate => self.emit_rotate(args, outputs),
            Builtin::Distance => self.emit_distance(args, outputs),
            Builtin::Direction => self.emit_direction(args, outputs),
            Builtin::Clamp => self.emit_clamp(args, outputs),
            Builtin::Bezier => self.emit_bezier(args, outputs),
        }
    }

    fn emit_ease(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let Some(output) = outputs.first() else {
            return;
        };
        let (kind, kind_reg) = self.kind_arg(Builtin::Easing, args, "kind", "InOut");
        let inst = EaseInst {
            kind,
            kind_reg,
            start: self.num_arg(Builtin::Easing, args, "start"),
            length: self.num_arg(Builtin::Easing, args, "length"),
            from: self.num_arg(Builtin::Easing, args, "from"),
            to: self.num_arg(Builtin::Easing, args, "to"),
            offset: self.num_arg(Builtin::Easing, args, "offset"),
            power: self.num_arg(Builtin::Easing, args, "power"),
            speed: self.num_arg(Builtin::Easing, args, "speed"),
            dest: self.dest_of(&output.to),
            how: how_u8(output.how),
        };
        let index = self.table_index(self.code.eases.len(), "Easing");
        self.code.eases.push(inst);
        self.op(Op::Ease(index));
    }

    fn emit_batch(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let Some(output) = outputs.first() else {
            return;
        };
        let Some(slot) = slot_named(self.sem, self.func, &output.to.var) else {
            return;
        };
        let store = match slot {
            Slot::Nums { base, len } => BatchStore::Num { base, len },
            Slot::Vals { base, len } => BatchStore::Val { base, len },
            Slot::List(id) => BatchStore::List { id },
            _ => return,
        };
        let (kind, kind_reg) = self.kind_arg(Builtin::BatchEasing, args, "kind", "InOut");
        let (order, order_reg) = self.order_arg(args);
        let start_index = if output.to.index.is_some() {
            self.index_reg(&output.to)
        } else {
            self.imm_n(1.0)
        };
        let inst = BatchInst {
            count: self.num_arg(Builtin::BatchEasing, args, "count"),
            start_index,
            kind,
            kind_reg,
            order,
            order_reg,
            start: self.num_arg(Builtin::BatchEasing, args, "start"),
            length: self.num_arg(Builtin::BatchEasing, args, "length"),
            from: self.num_arg(Builtin::BatchEasing, args, "from"),
            to: self.num_arg(Builtin::BatchEasing, args, "to"),
            offset: self.num_arg(Builtin::BatchEasing, args, "offset"),
            step: self.num_arg(Builtin::BatchEasing, args, "offset_step"),
            power: self.num_arg(Builtin::BatchEasing, args, "power"),
            speed: self.num_arg(Builtin::BatchEasing, args, "speed"),
            offset_power: self.num_arg(Builtin::BatchEasing, args, "offset_power"),
            how: how_u8(output.how),
            store,
        };
        let index = self.table_index(self.code.batches.len(), "Batch Easing");
        self.code.batches.push(inst);
        self.op(Op::Batch(index));
    }

    fn emit_draw(&mut self, id: BlockId, builtin: Builtin, args: &[Option<Expr>]) {
        let mut r = [0_u16; 12];
        let mut shape = 0_u8;
        let mut shape_reg = 0_u16;
        let mut costume = CostumeSrc::Index(0);
        match builtin {
            Builtin::Queue => {
                r[0] = self.num_arg(builtin, args, "x");
                r[1] = self.num_arg(builtin, args, "y");
                r[2] = self.num_arg(builtin, args, "direction");
                r[3] = self.num_arg(builtin, args, "size");
                r[4] = self.flag_arg(builtin, args, "no_camera");
                r[5] = self.flag_arg(builtin, args, "no_color");
                costume = self.costume_arg(builtin, args);
            }
            Builtin::HsvaQueue => {
                r[0] = self.num_arg(builtin, args, "x");
                r[1] = self.num_arg(builtin, args, "y");
                r[2] = self.num_arg(builtin, args, "direction");
                r[3] = self.num_arg(builtin, args, "size");
                r[4] = self.flag_arg(builtin, args, "no_camera");
                r[5] = self.flag_arg(builtin, args, "no_hue");
                r[6] = self.num_arg(builtin, args, "h");
                r[7] = self.num_arg(builtin, args, "s");
                r[8] = self.num_arg(builtin, args, "v");
                r[9] = self.num_arg(builtin, args, "a");
                costume = self.costume_arg(builtin, args);
            }
            Builtin::Line => {
                for (i, name) in ["x1", "y1", "x2", "y2", "width", "h", "s", "v", "a"]
                    .into_iter()
                    .enumerate()
                {
                    r[i] = self.num_arg(builtin, args, name);
                }
                r[9] = self.flag_arg(builtin, args, "weighted");
                r[10] = self.flag_arg(builtin, args, "shadow");
                r[11] = self.flag_arg(builtin, args, "no_camera");
            }
            Builtin::Arc => {
                for (i, name) in [
                    "x",
                    "y",
                    "start_angle",
                    "end_angle",
                    "inner",
                    "outer",
                    "h",
                    "s",
                    "v",
                    "a",
                ]
                .into_iter()
                .enumerate()
                {
                    r[i] = self.num_arg(builtin, args, name);
                }
                r[10] = self.flag_arg(builtin, args, "no_camera");
            }
            Builtin::Shape => {
                for (i, name) in ["x", "y", "inner", "outer", "direction", "h", "s", "v", "a"]
                    .into_iter()
                    .enumerate()
                {
                    r[i] = self.num_arg(builtin, args, name);
                }
                r[9] = self.flag_arg(builtin, args, "no_camera");
                (shape, shape_reg) = self.shape_arg(args);
            }
            _ => return,
        }
        let op = match builtin {
            Builtin::Queue => DRAW_QUEUE,
            Builtin::HsvaQueue => DRAW_HSVA,
            Builtin::Line => DRAW_LINE,
            Builtin::Arc => DRAW_ARC,
            _ => DRAW_SHAPE,
        };
        let index = self.table_index(self.code.draws.len(), "draw blocks");
        self.code.draws.push(DrawInst {
            block: id.0,
            op,
            r,
            shape,
            shape_reg,
            costume,
        });
        self.op(Op::Draw(index));
    }

    fn emit_shock(&mut self, id: BlockId, args: &[Option<Expr>]) {
        let (shape, shape_reg) = match self.text_arg(Builtin::Shockwave, args, "shape", "Circle") {
            TextArg::Const(value) => (easing::shock_code(&value).unwrap_or(0), 0),
            TextArg::Dyn(reg) => (DYN, reg),
        };
        let start = self.num_arg(Builtin::Shockwave, args, "start");
        let length = self.num_arg(Builtin::Shockwave, args, "length");
        let x = self.num_arg(Builtin::Shockwave, args, "x");
        let y = self.num_arg(Builtin::Shockwave, args, "y");
        let direction = self.num_arg(Builtin::Shockwave, args, "direction");
        let size = self.num_arg(Builtin::Shockwave, args, "size");
        let grid = self.num_arg(Builtin::Shockwave, args, "grid");
        let h = self.num_arg(Builtin::Shockwave, args, "h");
        let s = self.num_arg(Builtin::Shockwave, args, "s");
        let v = self.num_arg(Builtin::Shockwave, args, "v");
        let a = self.num_arg(Builtin::Shockwave, args, "a");
        let no_shadow = self.flag_arg(Builtin::Shockwave, args, "no_shadow");
        let stroke_width = self.num_arg(Builtin::Shockwave, args, "stroke_width");
        let stroke_h = self.num_arg(Builtin::Shockwave, args, "stroke_h");
        let stroke_s = self.num_arg(Builtin::Shockwave, args, "stroke_s");
        let stroke_v = self.num_arg(Builtin::Shockwave, args, "stroke_v");
        let stroke_a = self.num_arg(Builtin::Shockwave, args, "stroke_a");
        let no_camera = self.flag_arg(Builtin::Shockwave, args, "no_camera");
        let index = self.table_index(self.code.shocks.len(), "Shockwave");
        self.code.shocks.push(ShockInst {
            block: id.0,
            shape,
            shape_reg,
            start,
            length,
            x,
            y,
            direction,
            size,
            grid,
            h,
            s,
            v,
            a,
            no_shadow,
            stroke_width,
            stroke_h,
            stroke_s,
            stroke_v,
            stroke_a,
            no_camera,
        });
        self.op(Op::Shock(index));
    }

    fn emit_effect(&mut self, builtin: Builtin, args: &[Option<Expr>]) {
        let mut r = [0_u16; 7];
        let names: &[&str] = if builtin == Builtin::Cbg {
            &["color", "brightness", "ghost"]
        } else {
            &[
                "color",
                "brightness",
                "ghost",
                "fisheye",
                "whirl",
                "pixelate",
                "mosaic",
            ]
        };
        for (i, name) in names.iter().enumerate() {
            r[i] = self.num_arg(builtin, args, name);
        }
        let mode = u8::from(builtin == Builtin::Cbg);
        self.op(Op::Effect { mode, r });
    }

    fn emit_rotate(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let (x, y, x_how, y_how) = self.pair_outs(outputs);
        let angle_const = if self.basic {
            None
        } else {
            self.expr_arg(Builtin::Rotate, args, "angle")
                .and_then(|expr| self.const_num(expr))
        };
        let a = self.num_arg(Builtin::Rotate, args, "x");
        let b = self.num_arg(Builtin::Rotate, args, "y");
        let c = self.num_arg(Builtin::Rotate, args, "angle");
        let d = self.num_arg(Builtin::Rotate, args, "scale");
        let index = self.table_index(self.code.rotates.len(), "Rotate2D");
        self.code.rotates.push(PairInst {
            a,
            b,
            c,
            d,
            x,
            y,
            x_how,
            y_how,
            angle_const: u8::from(angle_const.is_some()),
            cos: angle_const.map(scratch_cos).unwrap_or(0.0),
            sin: angle_const.map(scratch_sin).unwrap_or(0.0),
        });
        self.op(Op::Rotate(index));
    }

    fn emit_distance(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let Some(output) = outputs.first() else {
            return;
        };
        let a = self.num_arg(Builtin::Distance, args, "x1");
        let b = self.num_arg(Builtin::Distance, args, "y1");
        let c = self.num_arg(Builtin::Distance, args, "x2");
        let d = self.num_arg(Builtin::Distance, args, "y2");
        let dest = self.dest_of(&output.to);
        let index = self.table_index(self.code.distances.len(), "Distance2D");
        self.code.distances.push(OneInst {
            a,
            b,
            c,
            d,
            dest,
            how: how_u8(output.how),
        });
        self.op(Op::Distance(index));
    }

    fn emit_direction(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let Some(output) = outputs.first() else {
            return;
        };
        let a = self.num_arg(Builtin::Direction, args, "x1");
        let b = self.num_arg(Builtin::Direction, args, "y1");
        let c = self.num_arg(Builtin::Direction, args, "x2");
        let d = self.num_arg(Builtin::Direction, args, "y2");
        let dest = self.dest_of(&output.to);
        let index = self.table_index(self.code.directions.len(), "Direction2D");
        self.code.directions.push(OneInst {
            a,
            b,
            c,
            d,
            dest,
            how: how_u8(output.how),
        });
        self.op(Op::Direction(index));
    }

    fn emit_clamp(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let Some(output) = outputs.first() else {
            return;
        };
        let a = self.num_arg(Builtin::Clamp, args, "value");
        let b = self.num_arg(Builtin::Clamp, args, "min");
        let c = self.num_arg(Builtin::Clamp, args, "max");
        let dest = self.dest_of(&output.to);
        let index = self.table_index(self.code.clamps.len(), "Clamp");
        self.code.clamps.push(OneInst {
            a,
            b,
            c,
            d: 0,
            dest,
            how: how_u8(output.how),
        });
        self.op(Op::ClampB(index));
    }

    fn emit_bezier(&mut self, args: &[Option<Expr>], outputs: &[ez_core::Output]) {
        let (x, y, x_how, y_how) = self.pair_outs(outputs);
        let (points_const, points) = self.points_arg(args);
        let t = self.num_arg(Builtin::Bezier, args, "t");
        let index = self.table_index(self.code.beziers.len(), "Bezier");
        self.code.beziers.push(BezierInst {
            points_const,
            points,
            t,
            x,
            y,
            x_how,
            y_how,
        });
        self.op(Op::Bezier(index));
    }

    fn pair_outs(&mut self, outputs: &[ez_core::Output]) -> (Dest, Dest, u8, u8) {
        let x = outputs
            .first()
            .map(|output| (self.dest_of(&output.to), how_u8(output.how)));
        let y = outputs
            .get(1)
            .map(|output| (self.dest_of(&output.to), how_u8(output.how)));
        (
            x.map(|item| item.0).unwrap_or(Dest::Num(0)),
            y.map(|item| item.0).unwrap_or(Dest::Num(0)),
            x.map(|item| item.1).unwrap_or(HOW_SET),
            y.map(|item| item.1).unwrap_or(HOW_SET),
        )
    }

    fn expr_arg<'b>(
        &self,
        builtin: Builtin,
        args: &'b [Option<Expr>],
        name: &str,
    ) -> Option<&'b Expr> {
        let index = builtin.param_index(name)?;
        args.get(index)?.as_ref()
    }

    fn num_arg(&mut self, builtin: Builtin, args: &[Option<Expr>], name: &str) -> u16 {
        let Some(index) = builtin.param_index(name) else {
            return self.imm_n(0.0);
        };
        if let Some(Some(expr)) = args.get(index) {
            return self.emit_num(expr);
        }
        let value = if builtin == Builtin::Shockwave && name == "length" {
            shockwave_default_length(self.project.timeline.bpm)
        } else {
            match builtin.params()[index].default {
                DefaultValue::Num(value) => value,
                DefaultValue::Flag(value) => f64::from(value),
                DefaultValue::Text(value) => to_number(&Cell::text(value)),
            }
        };
        self.imm_n(value)
    }

    fn flag_arg(&mut self, builtin: Builtin, args: &[Option<Expr>], name: &str) -> u16 {
        let Some(index) = builtin.param_index(name) else {
            return self.imm_n(0.0);
        };
        if let Some(Some(expr)) = args.get(index) {
            return self.emit_cond(expr);
        }
        let value = match builtin.params()[index].default {
            DefaultValue::Flag(value) => value,
            _ => false,
        };
        self.imm_n(if value { 1.0 } else { 0.0 })
    }

    fn kind_arg(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        name: &str,
        default: &str,
    ) -> (u8, u16) {
        match self.text_arg(builtin, args, name, default) {
            TextArg::Const(value) => (easing::kind_code(&value).unwrap_or(0), 0),
            TextArg::Dyn(reg) => (DYN, reg),
        }
    }

    fn order_arg(&mut self, args: &[Option<Expr>]) -> (u8, u16) {
        match self.text_arg(Builtin::BatchEasing, args, "order", "forward") {
            TextArg::Const(value) => (easing::order_code(&value).unwrap_or(0), 0),
            TextArg::Dyn(reg) => (DYN, reg),
        }
    }

    fn shape_arg(&mut self, args: &[Option<Expr>]) -> (u8, u16) {
        match self.text_arg(Builtin::Shape, args, "shape", "Rect") {
            TextArg::Const(value) => (shape_kind(&value).unwrap_or(0) as u8, 0),
            TextArg::Dyn(reg) => (DYN, reg),
        }
    }

    fn costume_arg(&mut self, builtin: Builtin, args: &[Option<Expr>]) -> CostumeSrc {
        let Some(index) = builtin.param_index("costume") else {
            return CostumeSrc::Missing(self.intern(""));
        };
        let Some(Some(expr)) = args.get(index) else {
            return CostumeSrc::Missing(self.intern(""));
        };
        if let Expr::Text { value } = expr {
            return self.costume_const(value);
        }
        if let Expr::Binary {
            kind: BinaryOp::Join,
            a,
            b,
        } = expr
            && let (Expr::Text { value }, Ty::Num) = (a.as_ref(), self.ty(b))
        {
            let num = self.emit_num(b);
            return CostumeSrc::Prefix {
                prefix: self.intern(value),
                num,
            };
        }
        if let Some(value) = self.const_text(expr) {
            return self.costume_const(&value);
        }
        if !self.basic
            && let Some(template) = self.costume_template(expr)
        {
            return CostumeSrc::Template(template);
        }
        CostumeSrc::Dynamic(self.emit_val(expr))
    }

    fn costume_template(&mut self, expr: &Expr) -> Option<u32> {
        if !matches!(
            expr,
            Expr::Binary {
                kind: BinaryOp::Join,
                ..
            }
        ) {
            return None;
        }
        let start = self.code.costume_parts.len();
        self.costume_part(expr);
        let len = self.code.costume_parts.len() - start;
        if len == 0 || len > usize::from(u16::MAX) {
            return None;
        }
        let index = self.code.costume_templates.len() as u32;
        self.code
            .costume_templates
            .push(crate::op::CostumeTemplate {
                start: start as u32,
                len: len as u16,
            });
        Some(index)
    }

    fn costume_part(&mut self, expr: &Expr) {
        if let Expr::Binary {
            kind: BinaryOp::Join,
            a,
            b,
        } = expr
        {
            self.costume_part(a);
            self.costume_part(b);
            return;
        }
        if let Some(value) = self.const_text(expr) {
            let s = self.intern(&value);
            self.code
                .costume_parts
                .push(crate::op::CostumePart::Text(s));
            return;
        }
        if self.ty(expr) == Ty::Num {
            let reg = self.emit_num(expr);
            self.code
                .costume_parts
                .push(crate::op::CostumePart::Num(reg));
        } else {
            let reg = self.emit_val(expr);
            self.code
                .costume_parts
                .push(crate::op::CostumePart::Val(reg));
        }
    }

    fn costume_const(&mut self, name: &str) -> CostumeSrc {
        if let Some(index) = self
            .project
            .costumes
            .iter()
            .position(|costume| costume.name == name)
        {
            CostumeSrc::Index(index as u32)
        } else {
            CostumeSrc::Missing(self.intern(name))
        }
    }

    fn points_arg(&mut self, args: &[Option<Expr>]) -> (u32, u16) {
        let expr = args.first().and_then(|item| item.as_ref());
        match expr {
            Some(Expr::Text { value }) => {
                let id = self.code.curves.len() as u32;
                self.code.curves.push(Arc::from(parse_points(value)));
                (id, 0)
            }
            Some(expr) => (u32::MAX, self.emit_val(expr)),
            None => {
                let id = self.code.curves.len() as u32;
                self.code.curves.push(Arc::from(Vec::new()));
                (id, 0)
            }
        }
    }

    fn text_arg(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        name: &str,
        default: &str,
    ) -> TextArg {
        let Some(index) = builtin.param_index(name) else {
            return TextArg::Const(default.to_string());
        };
        match args.get(index) {
            Some(Some(Expr::Text { value })) => TextArg::Const(value.clone()),
            Some(Some(expr)) => TextArg::Dyn(self.emit_val(expr)),
            _ => TextArg::Const(default.to_string()),
        }
    }
}

fn arithmetic_inner(expr: &Expr) -> Option<(u8, &Expr, &Expr)> {
    let Expr::Binary { kind, a, b } = expr else {
        return None;
    };
    arithmetic_kind(*kind).map(|kind| (kind, a.as_ref(), b.as_ref()))
}

fn arithmetic_kind(kind: BinaryOp) -> Option<u8> {
    Some(match kind {
        BinaryOp::Add => BIN_ADD,
        BinaryOp::Sub => BIN_SUB,
        BinaryOp::Mul => BIN_MUL,
        BinaryOp::Div => BIN_DIV,
        BinaryOp::Mod => BIN_MOD,
        _ => return None,
    })
}

fn const_num(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Num { value } => Some(num(*value)),
        Expr::Bool { value } => Some(if *value { 1.0 } else { 0.0 }),
        Expr::Binary { kind, a, b } => {
            let a = const_num(a)?;
            let b = const_num(b)?;
            Some(match kind {
                BinaryOp::Add => bin_num(BIN_ADD, a, b),
                BinaryOp::Sub => bin_num(BIN_SUB, a, b),
                BinaryOp::Mul => bin_num(BIN_MUL, a, b),
                BinaryOp::Div => bin_num(BIN_DIV, a, b),
                BinaryOp::Mod => bin_num(BIN_MOD, a, b),
                BinaryOp::Lt => cmp_flag(CMP_LT, compare_nums(a, b)),
                BinaryOp::Gt => cmp_flag(CMP_GT, compare_nums(a, b)),
                BinaryOp::Eq => cmp_flag(CMP_EQ, compare_nums(a, b)),
                BinaryOp::And => {
                    f64::from(crate::value::truth_num(a) && crate::value::truth_num(b))
                }
                BinaryOp::Or => f64::from(crate::value::truth_num(a) || crate::value::truth_num(b)),
                _ => return None,
            })
        }
        Expr::Not { a } => {
            let a = const_num(a)?;
            Some(if crate::value::truth_num(a) { 0.0 } else { 1.0 })
        }
        Expr::Math { kind, a } => Some(un_num(math_kind(*kind), const_num(a)?)),
        _ => None,
    }
}

struct ConstCollect {
    regs: HashMap<u64, u16>,
    values: Vec<f64>,
}

impl ConstCollect {
    fn new() -> Self {
        let mut collect = Self {
            regs: HashMap::new(),
            values: Vec::new(),
        };
        collect.insert(0.0);
        collect.insert(1.0);
        collect
    }

    fn insert(&mut self, value: f64) {
        if self.values.len() >= usize::from(u16::MAX) {
            return;
        }
        let bits = value.to_bits();
        if self.regs.contains_key(&bits) {
            return;
        }
        let reg = self.values.len() as u16;
        self.values.push(value);
        self.regs.insert(bits, reg);
    }

    fn expr(&mut self, expr: &Expr) {
        if let Some(value) = const_num(expr) {
            self.insert(value);
            return;
        }
        match expr {
            Expr::Text { value } => self.insert(to_number(&Cell::text(value))),
            Expr::Read { place } => self.place(place),
            Expr::Binary { a, b, .. } => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => self.expr(a),
            Expr::Num { .. }
            | Expr::Bool { .. }
            | Expr::Arg { .. }
            | Expr::Clock { .. }
            | Expr::ListLength { .. } => {}
        }
    }

    fn place(&mut self, place: &Place) {
        if let Some(index) = &place.index {
            self.expr(index);
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for block in blocks {
            self.stmt(&block.stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Assign { to, value, .. } => {
                self.place(to);
                self.expr(value);
            }
            Stmt::Push { value, .. } => self.expr(value),
            Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => {}
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.expr(cond);
                self.blocks(then);
                self.blocks(otherwise);
            }
            Stmt::Repeat { times, body } => {
                self.expr(times);
                self.blocks(body);
            }
            Stmt::RepeatUntil { cond, body } => {
                self.expr(cond);
                self.blocks(body);
            }
            Stmt::Call { args, outputs, .. } => {
                for arg in args {
                    self.expr(arg);
                }
                for output in outputs {
                    self.place(&output.to);
                }
            }
            Stmt::Builtin { args, outputs, .. } => {
                for arg in args.iter().flatten() {
                    self.expr(arg);
                }
                for output in outputs {
                    self.place(&output.to);
                }
            }
        }
    }
}

fn const_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Text { value } => Some(value.clone()),
        Expr::Binary {
            kind: BinaryOp::Join,
            a,
            b,
        } => Some(format!("{}{}", const_text(a)?, const_text(b)?)),
        _ => None,
    }
}

struct TextConstCollect {
    regs: HashMap<String, u16>,
    values: Vec<Arc<str>>,
}

impl TextConstCollect {
    fn new() -> Self {
        let mut collect = Self {
            regs: HashMap::new(),
            values: Vec::new(),
        };
        collect.insert("");
        collect
    }

    fn insert(&mut self, value: &str) {
        if self.values.len() >= usize::from(u16::MAX) || self.regs.contains_key(value) {
            return;
        }
        let reg = self.values.len() as u16;
        self.values.push(Arc::from(value));
        self.regs.insert(value.to_owned(), reg);
    }

    fn expr(&mut self, expr: &Expr) {
        if let Some(value) = const_text(expr) {
            self.insert(&value);
            return;
        }
        match expr {
            Expr::Read { place } => self.place(place),
            Expr::Binary { a, b, .. } => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => self.expr(a),
            Expr::Num { .. }
            | Expr::Text { .. }
            | Expr::Bool { .. }
            | Expr::Arg { .. }
            | Expr::Clock { .. }
            | Expr::ListLength { .. } => {}
        }
    }

    fn place(&mut self, place: &Place) {
        if let Some(index) = &place.index {
            self.expr(index);
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for block in blocks {
            self.stmt(&block.stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Assign { to, value, .. } => {
                self.place(to);
                self.expr(value);
            }
            Stmt::Push { value, .. } => self.expr(value),
            Stmt::Clear { .. } | Stmt::Return | Stmt::Comment { .. } => {}
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.expr(cond);
                self.blocks(then);
                self.blocks(otherwise);
            }
            Stmt::Repeat { times, body } => {
                self.expr(times);
                self.blocks(body);
            }
            Stmt::RepeatUntil { cond, body } => {
                self.expr(cond);
                self.blocks(body);
            }
            Stmt::Call { args, outputs, .. } => {
                for arg in args {
                    self.expr(arg);
                }
                for output in outputs {
                    self.place(&output.to);
                }
            }
            Stmt::Builtin { args, outputs, .. } => {
                for arg in args.iter().flatten() {
                    self.expr(arg);
                }
                for output in outputs {
                    self.place(&output.to);
                }
            }
        }
    }
}

fn cache_dep(slot: Slot) -> Option<CacheDep> {
    match slot {
        Slot::Num(slot) => Some(CacheDep::Num(slot)),
        Slot::Nums { base, .. } => Some(CacheDep::Num(base)),
        Slot::Val(slot) => Some(CacheDep::Val(slot)),
        Slot::Vals { base, .. } => Some(CacheDep::Val(base)),
        Slot::List(slot) => Some(CacheDep::List(slot)),
        Slot::Empty => None,
    }
}

fn add_dep(deps: &mut Vec<CacheDep>, dep: CacheDep) {
    if !deps.contains(&dep) {
        deps.push(dep);
    }
}

fn collect_text_consts(project: &Project) -> (HashMap<String, u16>, Vec<Arc<str>>) {
    let mut collect = TextConstCollect::new();
    for builtin in Builtin::ALL {
        for param in builtin.params() {
            if let DefaultValue::Text(value) = param.default {
                collect.insert(value);
            }
        }
    }
    for func in &project.functions {
        collect.blocks(&func.body);
    }
    collect.blocks(&project.init);
    collect.blocks(&project.frame);
    (collect.regs, collect.values)
}

fn collect_scalar_slots(sem: &Sem) -> Vec<u32> {
    let mut slots = Vec::new();
    for global in &sem.globals {
        if let Slot::Num(slot) = global.slot {
            slots.push(slot);
        }
    }
    for locals in &sem.func_locals {
        for local in locals {
            if let Slot::Num(slot) = local.slot {
                slots.push(slot);
            }
        }
    }
    slots
}

fn collect_val_slots(sem: &Sem) -> Vec<u32> {
    let mut slots = Vec::new();
    for global in &sem.globals {
        if let Slot::Val(slot) = global.slot {
            slots.push(slot);
        }
    }
    for locals in &sem.func_locals {
        for local in locals {
            if let Slot::Val(slot) = local.slot {
                slots.push(slot);
            }
        }
    }
    slots
}

fn collect_consts(project: &Project) -> (HashMap<u64, u16>, Vec<f64>) {
    let mut collect = ConstCollect::new();
    for builtin in Builtin::ALL {
        for param in builtin.params() {
            match param.default {
                DefaultValue::Num(value) => collect.insert(num(value)),
                DefaultValue::Flag(value) => collect.insert(f64::from(value)),
                DefaultValue::Text(value) => collect.insert(to_number(&Cell::text(value))),
            }
        }
    }
    for func in &project.functions {
        collect.blocks(&func.body);
    }
    collect.blocks(&project.init);
    collect.blocks(&project.frame);
    (collect.regs, collect.values)
}

enum TextArg {
    Const(String),
    Dyn(u16),
}

fn how_u8(how: Assign) -> u8 {
    match how {
        Assign::Set => HOW_SET,
        Assign::Add => HOW_ADD,
        Assign::Mul => HOW_MUL,
        Assign::Join => HOW_JOIN,
    }
}

fn clock_kind(clock: Clock) -> u8 {
    match clock {
        Clock::Beat => crate::op::CLK_BEAT,
        Clock::Seconds => crate::op::CLK_SECONDS,
        Clock::Section => crate::op::CLK_SECTION,
        Clock::Lyric => crate::op::CLK_LYRIC,
    }
}

fn math_kind(op: MathOp) -> u8 {
    match op {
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

fn is_num_slot(slot: Slot) -> bool {
    matches!(slot, Slot::Num(_) | Slot::Nums { .. })
}
