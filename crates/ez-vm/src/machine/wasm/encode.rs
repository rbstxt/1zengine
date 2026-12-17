//! 基本命令から、関数ごとに wasm のブロックとループを組み立てる。
use crate::op::{
    Compiled, CostumeSrc, DRAW_ARC, DRAW_HSVA, DRAW_LINE, DRAW_QUEUE, DRAW_SHAPE, Dest, Op,
};
use crate::value::{BIN_ADD, BIN_DIV, BIN_MOD, BIN_MUL, BIN_SUB, CMP_EQ, CMP_GT, CMP_LT, num};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const I32: u8 = 0x7f;
const F64: u8 = 0x7c;
const EMPTY: u8 = 0x40;
const END: u8 = 0x0b;
const REGS: u8 = 2;
const NUMS: u8 = 3;
const CLOCK: u8 = 4;
const STEPS: u8 = 5;
const FIRST: u8 = 6;
const ITMP: u8 = 7;
const ITMP2: u8 = 8;
const TEMP: u8 = 9;
const TEMP2: u8 = 10;
const REG_LOCAL_START: u32 = 11;
const IMPORTS: u32 = 8;
const EXEC_MANY: u8 = 4;
const EASE: u8 = 5;
const EASE_VALUES: u8 = 6;
const DRAW: u8 = 7;
const STRAIGHT_LINE_MIN: usize = 64;

#[derive(Default)]
struct Bytes {
    data: Vec<u8>,
    locals: Vec<u16>,
}

impl Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.data.extend_from_slice(bytes);
    }

    fn uint(&mut self, mut n: u32) {
        while n >= 128 {
            self.data.push(n as u8 | 128);
            n >>= 7;
        }
        self.data.push(n as u8);
    }

    fn int(&mut self, mut n: u32) {
        self.data.push(0x41);
        while n >= 64 {
            self.data.push(n as u8 | 128);
            n >>= 7;
        }
        self.data.push(n as u8);
    }

    fn float(&mut self, n: f64) {
        self.data.push(0x44);
        self.put(&n.to_le_bytes());
    }

    fn blob(&mut self, data: &[u8]) {
        self.uint(data.len() as u32);
        self.put(data);
    }

    fn section(&mut self, id: u8, data: &Bytes) {
        self.data.push(id);
        self.blob(&data.data);
    }

    fn load(&mut self, base: u8, index: u32) {
        self.put(&[0x20, base, 0x2b, 3]);
        self.uint(index * 8);
    }

    fn reg(&mut self, r: u16) {
        if let Some(local) = self.local(r) {
            self.put(&[0x20]);
            self.uint(local);
        } else {
            self.load(REGS, r.into());
        }
    }

    fn local(&self, r: u16) -> Option<u32> {
        self.locals
            .binary_search(&r)
            .ok()
            .map(|i| i as u32 + REG_LOCAL_START)
    }

    fn store(&mut self, index: u32) {
        self.put(&[0x39, 3]);
        self.uint(index * 8);
    }

    fn local_get(&mut self, index: u8) {
        self.put(&[0x20, index]);
    }

    fn local_set(&mut self, index: u8) {
        self.put(&[0x21, index]);
    }

    fn number(&mut self) {
        // NaN だけを +0 にし、-0 は残す。
        self.put(&[0x22, TEMP]);
        self.float(0.);
        self.put(&[0x20, TEMP, 0x20, TEMP, 0x61, 0x1b]);
    }

    fn number_operand(&mut self, r: u16, constant: Option<f64>) {
        if let Some(value) = constant {
            self.float(num(value));
        } else {
            self.reg(r);
            self.number();
        }
    }

    fn raw_operand(&mut self, r: u16, constant: Option<f64>) {
        if let Some(value) = constant {
            self.float(value);
        } else {
            self.reg(r);
        }
    }

    fn truth(&mut self, r: u16) {
        self.reg(r);
        self.number();
        self.float(0.);
        self.put(&[0x62]);
    }

    fn trap_if(&mut self) {
        self.put(&[0x04, EMPTY, 0x00, END]);
    }

    fn charge(&mut self, count: u32) {
        self.put(&[0x20, STEPS, 0x28, 2, 0]);
        self.int(count);
        self.put(&[0x49]);
        self.trap_if();
        self.put(&[0x20, STEPS, 0x20, STEPS, 0x28, 2, 0]);
        self.int(count);
        self.put(&[0x6b, 0x36, 2, 0]);
    }

    fn prepare_index(&mut self, idx: u16) {
        self.reg(idx);
        self.put(&[0x9c]);
        self.local_set(TEMP);
    }

    fn index_in_range(&mut self, len: u32) {
        self.local_get(TEMP);
        self.float(1.0);
        self.put(&[0x66]);
        self.local_get(TEMP);
        self.float(f64::from(len));
        self.put(&[0x65, 0x71]);
    }

    fn address_at(&mut self, base: u32) {
        self.put(&[0x20, NUMS, 0x20, TEMP]);
        self.float(base as f64 - 1.0);
        // 加算、符号なし変換、8倍、base pointer への加算。
        self.put(&[0xa0, 0xab, 0x41, 3, 0x74, 0x6a]);
        self.local_set(ITMP);
    }

    fn load_itmp(&mut self) {
        self.put(&[0x20, ITMP, 0x2b, 3, 0]);
    }

    fn compare_fast(&mut self, kind: u8, a: u16, b: u16) {
        let compare = match kind {
            CMP_LT => 0x63,
            CMP_GT => 0x64,
            CMP_EQ => 0x61,
            _ => {
                self.int(kind.into());
                self.reg(a);
                self.reg(b);
                self.put(&[0x10, 3]);
                return;
            }
        };
        self.reg(a);
        self.local_set(TEMP);
        self.reg(b);
        self.local_set(TEMP2);
        self.local_get(TEMP);
        self.local_get(TEMP);
        self.put(&[0x61]);
        self.local_get(TEMP2);
        self.local_get(TEMP2);
        self.put(&[0x61, 0x71, 0x04, F64]);
        self.local_get(TEMP);
        self.local_get(TEMP2);
        self.put(&[compare, 0xb7, 0x05]);
        self.int(kind.into());
        self.local_get(TEMP);
        self.local_get(TEMP2);
        self.put(&[0x10, 3, END]);
    }

    // 正の32ビット整数同士なら、剰余をホストへ呼ばずに計算する。
    fn mod_fast(&mut self, a: u16, b: u16, ac: Option<f64>, bc: Option<f64>) {
        let positive = |value: f64| {
            (value > 0.0 && value <= f64::from(u32::MAX) && value.fract() == 0.0)
                .then_some(value as u32)
        };
        let ai = ac.and_then(positive);
        let bi = bc.and_then(positive);
        if ac.is_some() && ai.is_none() || bc.is_some() && bi.is_none() {
            self.int(BIN_MOD.into());
            self.raw_operand(a, ac);
            self.raw_operand(b, bc);
            self.put(&[0x10, 1]);
            return;
        }
        if let (Some(x), Some(y)) = (ai, bi) {
            self.float(f64::from(x % y));
            return;
        }
        if ai.is_none() {
            self.reg(a);
            self.put(&[0xfc, 0x03]);
            self.local_set(ITMP);
        }
        if bi.is_none() {
            self.reg(b);
            self.put(&[0xfc, 0x03]);
            self.local_set(ITMP2);
        }
        let mut checks = 0;
        for (r, local, missing) in [(a, ITMP, ai.is_none()), (b, ITMP2, bi.is_none())] {
            if !missing {
                continue;
            }
            // 丸めて戻った値が等しく、整数が0でなければ正の整数。
            self.local_get(local);
            self.put(&[0x45, 0x45]);
            self.local_get(local);
            self.put(&[0xb8]);
            self.reg(r);
            self.put(&[0x61, 0x71]);
            checks += 1;
        }
        if checks == 2 {
            self.put(&[0x71]);
        }
        self.put(&[0x04, F64]);
        match ai {
            Some(x) => self.u32_const(x),
            None => self.local_get(ITMP),
        }
        match bi {
            Some(y) => self.u32_const(y),
            None => self.local_get(ITMP2),
        }
        self.put(&[0x70, 0xb8, 0x05]);
        self.int(BIN_MOD.into());
        self.raw_operand(a, ac);
        self.raw_operand(b, bc);
        self.put(&[0x10, 1, END]);
    }

    fn u32_const(&mut self, value: u32) {
        self.put(&[0x41]);
        let mut n = value as i32;
        loop {
            let byte = (n as u8) & 0x7f;
            n >>= 7;
            let done = (n == 0 && byte & 0x40 == 0) || (n == -1 && byte & 0x40 != 0);
            self.put(&[if done { byte } else { byte | 0x80 }]);
            if done {
                break;
            }
        }
    }
}

/// 繰り返しがない短い作品では、モジュールを呼ぶ手間が計算の短縮を上回る。
/// 64命令は直線的な式や1枚の絵の切り替えより上、繰り返しを使う題材より下に置く。
pub(super) fn worth(code: &Compiled) -> bool {
    let Some(frame) = frame_range(code) else {
        return true;
    };
    let mut pending = vec![frame];
    let mut seen = vec![false; code.func_entry.len()];
    let mut ops_total = 0_usize;
    let mut repeated = false;
    while let Some(range) = pending.pop() {
        ops_total += (range.end - range.start) as usize;
        for pc in range {
            let Some(op) = code.ops.get(pc as usize).copied() else {
                return true;
            };
            match op {
                Op::Call(call) => {
                    let Some(inst) = code.calls.get(call as usize) else {
                        return true;
                    };
                    let index = inst.func as usize;
                    if let Some(mark) = seen.get_mut(index)
                        && !*mark
                    {
                        *mark = true;
                        let Some(range) = function_range(code, index) else {
                            return true;
                        };
                        pending.push(range);
                    }
                }
                Op::Batch(_) => repeated = true,
                _ if branch(op).is_some_and(|target| target <= pc) => repeated = true,
                _ => {}
            }
        }
    }
    repeated || ops_total >= STRAIGHT_LINE_MIN
}

fn function_range(code: &Compiled, index: usize) -> Option<Range<u32>> {
    let start = code.func_entry.get(index).copied()?;
    let end = code
        .func_entry
        .get(index + 1)
        .copied()
        .unwrap_or(code.init_ip);
    valid_range(code, start, end)
}

fn frame_range(code: &Compiled) -> Option<Range<u32>> {
    valid_range(code, code.frame_ip, code.ops.len() as u32)
}

fn valid_range(code: &Compiled, start: u32, end: u32) -> Option<Range<u32>> {
    if start > end || end as usize > code.ops.len() {
        None
    } else {
        Some(start..end)
    }
}

pub(super) fn module(code: &Compiled, layout: &Compiled) -> Option<(Vec<u8>, Vec<u32>)> {
    let mut bytes = Bytes::default();
    bytes.put(b"\0asm\x01\0\0\0");
    let mut types = Bytes::default();
    types.put(&[
        8, 0x60, 3, I32, I32, I32, 1, I32, 0x60, 3, I32, F64, F64, 1, F64, 0x60, 2, I32, F64, 1,
        F64, 0x60, 6, I32, I32, I32, I32, I32, I32, 0, 0x60, 4, I32, I32, I32, I32, 1, I32, 0x60,
        2, I32, I32, 1, I32, 0x60, 9, I32, I32, F64, F64, F64, F64, F64, F64, F64, 1, I32, 0x60,
        15, I32, I32, I32, F64, F64, F64, F64, F64, F64, F64, F64, F64, F64, F64, F64, 1, I32,
    ]);
    bytes.section(1, &types);

    let mut imports = Bytes::default();
    imports.put(&[9]);
    for (name, ty) in [
        ("exec", 0),
        ("binary", 1),
        ("unary", 2),
        ("compare", 1),
        ("exec_many", 4),
        ("ease", 5),
        ("ease_values", 6),
        ("draw", 7),
        ("memory", 3),
    ] {
        imports.blob(b"vm");
        imports.blob(name.as_bytes());
        if name == "memory" {
            imports.put(&[2, 0, 0]);
        } else {
            imports.put(&[0, ty]);
        }
    }
    bytes.section(2, &imports);
    let count = code.func_entry.len() as u32 + 1;
    let mut functions = Bytes::default();
    functions.uint(count);
    functions
        .data
        .extend(std::iter::repeat_n(3, count as usize));
    bytes.section(3, &functions);
    let mut exports = Bytes::default();
    exports.put(&[1]);
    exports.blob(b"frame");
    exports.put(&[0]);
    exports.uint(IMPORTS + count - 1);
    bytes.section(7, &exports);

    let mut bodies = Bytes::default();
    bodies.uint(count);
    let mut writes = BTreeSet::new();
    for i in 0..count as usize {
        let range = if i < code.func_entry.len() {
            function_range(code, i)?
        } else {
            frame_range(code)?
        };
        let ops = code.ops.get(range.start as usize..range.end as usize)?;
        let locals = super::locals::registers(code, ops);
        let mut instructions = Bytes {
            data: vec![2, 3, I32],
            locals,
        };
        instructions.uint(instructions.locals.len() as u32 + 2);
        instructions.put(&[F64]);
        let mut body = Body {
            code,
            layout,
            writes: &mut writes,
            loops: BTreeMap::new(),
            fast_counters: BTreeSet::new(),
            labels: Vec::new(),
            bytes: instructions,
        };
        for pc in range.clone() {
            let Some(op) = code.ops.get(pc as usize).copied() else {
                return None;
            };
            if unsupported_branch(op) {
                return None;
            }
            if let Some(target) = branch(op) {
                if !range.contains(&target) {
                    return None;
                }
                if target <= pc {
                    let repeat = matches!(op, Op::JumpIf { .. });
                    let start = target.checked_sub(u32::from(repeat))?;
                    if start < range.start || body.loops.insert(start, (pc, repeat)).is_some() {
                        return None;
                    }
                    if repeat
                        && let Some(counter) = fast_repeat_counter(code, &range, start, pc, target)
                    {
                        body.fast_counters.insert((start + 1, counter));
                        body.fast_counters.insert((pc - 1, counter));
                    }
                }
            }
        }
        body.scope(range, 0)?;
        body.bytes.put(&[END]);
        bodies.blob(&body.bytes.data);
    }
    bytes.section(10, &bodies);
    Some((bytes.data, writes.into_iter().collect()))
}

fn branch(op: Op) -> Option<u32> {
    match op {
        Op::Jump(ip) | Op::JumpIf { ip, .. } | Op::JumpIfNot { ip, .. } => Some(ip),
        _ => None,
    }
}

fn unsupported_branch(op: Op) -> bool {
    matches!(
        op,
        Op::NRepeat { .. }
            | Op::JumpCmpIf { .. }
            | Op::JumpCmpIfNot { .. }
            | Op::JumpCmpNumAtIf { .. }
            | Op::JumpCmpNumAtIfNot { .. }
            | Op::JumpContainsIf { .. }
            | Op::JumpContainsIfNot { .. }
            | Op::JumpVIf { .. }
            | Op::JumpVIfNot { .. }
    )
}

fn direct_ease(inst: crate::op::EaseInst) -> bool {
    matches!(inst.dest, Dest::Num(_) | Dest::Val(_))
}

fn draw_len(op: u8) -> usize {
    match op {
        DRAW_QUEUE => 6,
        DRAW_HSVA | DRAW_SHAPE => 10,
        DRAW_LINE => 12,
        DRAW_ARC => 11,
        _ => 0,
    }
}

// プログラムカウンタと残り回数を外から変えない、ホストへ任せる描画と変形の命令。
fn host_group(op: Op) -> bool {
    matches!(
        op,
        Op::Bezier(_)
            | Op::Rotate(_)
            | Op::Distance(_)
            | Op::Direction(_)
            | Op::ClampB(_)
            | Op::Shock(_)
            | Op::Effect { .. }
    )
}

struct Body<'a> {
    code: &'a Compiled,
    layout: &'a Compiled,
    writes: &'a mut BTreeSet<u32>,
    loops: BTreeMap<u32, (u32, bool)>,
    fast_counters: BTreeSet<(u32, u16)>,
    labels: Vec<u32>,
    bytes: Bytes,
}

// 基本命令の回数ループに合う内部カウンタだけを調べる。
fn fast_repeat_counter(
    code: &Compiled,
    range: &Range<u32>,
    start: u32,
    last: u32,
    target: u32,
) -> Option<u16> {
    if start < range.start + 1 || last < start + 3 {
        return None;
    }
    let Op::NImm { dst: one, c } = code.ops.get(start as usize - 1).copied()? else {
        return None;
    };
    if code.consts.get(c as usize).copied() != Some(1.0) {
        return None;
    }
    let Op::Jump(check) = code.ops.get(start as usize).copied()? else {
        return None;
    };
    if check != last - 1 {
        return None;
    }
    let Op::NBin {
        kind: BIN_ADD,
        dst,
        a,
        b,
    } = code.ops.get(start as usize + 1).copied()?
    else {
        return None;
    };
    if dst != a || b != one {
        return None;
    }
    let Op::NCmp {
        kind: CMP_LT,
        dst: cond,
        a: compared,
        ..
    } = code.ops.get(last as usize - 1).copied()?
    else {
        return None;
    };
    if compared != dst {
        return None;
    }
    let Op::JumpIf { r, ip } = code.ops.get(last as usize).copied()? else {
        return None;
    };
    (r == cond && ip == target).then_some(dst)
}

fn fixed_num(layout: &Compiled, slot: u32) -> Option<u16> {
    let reg = *layout.num_to_reg.get(slot as usize)?;
    (reg != u16::MAX).then_some(reg)
}

fn write_num_slot(
    bytes: &mut Bytes,
    layout: &Compiled,
    writes: &mut BTreeSet<u32>,
    slot: u32,
    value: impl FnOnce(&mut Bytes),
) {
    writes.insert(slot);
    let fixed = fixed_num(layout, slot);
    let (base, index) = match fixed {
        Some(reg) => (REGS, u32::from(reg)),
        None => (NUMS, slot),
    };
    bytes.put(&[0x20, base]);
    value(bytes);
    bytes.store(index);
}

fn store_array_range(writes: &mut BTreeSet<u32>, base: u32, len: u32) -> Option<()> {
    let end = base.checked_add(len)?;
    for slot in base..end {
        writes.insert(slot);
    }
    Some(())
}

fn const_reg(code: &Compiled, r: u16) -> Option<f64> {
    code.const_holds
        .iter()
        .find_map(|&(reg, value)| (reg == r).then_some(value))
}

impl Body<'_> {
    fn op(&self, pc: u32) -> Option<Op> {
        self.code.ops.get(pc as usize).copied()
    }

    // 同じ深さの前方ジャンプは、行き先が遠い順に block を開く。
    fn scope(&mut self, range: Range<u32>, depth: usize) -> Option<()> {
        if depth > 256 {
            return None;
        }
        let mut targets = BTreeSet::new();
        let mut pc = range.start;
        while pc < range.end {
            if let Some(&(last, _)) = self.loops.get(&pc) {
                if last >= range.end {
                    return None;
                }
                pc = last + 1;
                continue;
            }
            if let Some(ip) = branch(self.op(pc)?)
                && ip > pc
            {
                if ip > range.end {
                    return None;
                }
                targets.insert(ip);
            }
            pc += 1;
        }
        let base = self.labels.len();
        for &target in targets.iter().rev() {
            self.labels.push(target);
            self.bytes.put(&[0x02, EMPTY]);
        }
        pc = range.start;
        while pc < range.end {
            if targets.contains(&pc) {
                self.labels.pop();
                self.bytes.put(&[END]);
            }
            if let Some((last, repeat)) = self.loops.remove(&pc) {
                if repeat {
                    // 回数指定は初回だけ本体を飛ばし、末尾の条件から始める。
                    let Op::Jump(check) = self.op(pc)? else {
                        return None;
                    };
                    self.bytes.charge(1);
                    self.bytes.put(&[
                        0x41, 1, 0x21, FIRST, 0x03, EMPTY, 0x02, EMPTY, 0x20, FIRST, 0x0d, 0,
                    ]);
                    self.labels.extend([pc + 1, check]);
                    if check <= pc || check > last {
                        return None;
                    }
                    self.scope(pc + 1..check, depth + 1)?;
                    self.labels.pop();
                    self.bytes.put(&[END, 0x41, 0, 0x21, FIRST]);
                    self.scope(check..last + 1, depth + 1)?;
                    self.labels.pop();
                    self.bytes.put(&[END]);
                } else {
                    self.bytes.put(&[0x03, EMPTY]);
                    self.labels.push(pc);
                    self.scope(pc..last + 1, depth + 1)?;
                    self.labels.pop();
                    self.bytes.put(&[END]);
                }
                pc = last + 1;
                continue;
            }
            let start = pc;
            loop {
                let op = self.op(pc)?;
                pc += 1;
                if pc == range.end
                    || targets.contains(&pc)
                    || self.loops.contains_key(&pc)
                    || branch(op).is_some()
                    || matches!(
                        op,
                        Op::Stop | Op::Return { .. } | Op::Call(_) | Op::Batch(_)
                    )
                {
                    break;
                }
            }
            self.bytes.charge(pc - start);
            let mut at = start;
            while at < pc {
                if host_group(self.op(at)?) {
                    let mut end = at + 1;
                    while end < pc && host_group(self.op(end)?) {
                        end += 1;
                    }
                    if end == at + 1 {
                        self.instruction(at)?;
                    } else {
                        let count = end - at;
                        self.bytes.put(&[0x20, 0, 0x20, 1]);
                        self.bytes.int(at);
                        self.bytes.int(count);
                        self.bytes.put(&[0x10, EXEC_MANY]);
                        self.bytes.trap_if();
                    }
                    at = end;
                } else {
                    self.instruction(at)?;
                    at += 1;
                }
            }
        }
        while self.labels.len() > base {
            if self.labels.pop()? != range.end {
                return None;
            }
            self.bytes.put(&[END]);
        }
        Some(())
    }

    fn instruction(&mut self, pc: u32) -> Option<()> {
        let op = self.op(pc)?;
        let code = self.code;
        let w = &mut self.bytes;
        match op {
            Op::Stop | Op::Return { .. } => w.put(&[0x0f]),
            Op::Call(call) => {
                let func = self.code.calls.get(call as usize)?.func;
                for i in 0..6 {
                    w.put(&[0x20, i]);
                }
                w.put(&[0x10]);
                w.uint(IMPORTS + u32::from(func));
            }
            Op::Jump(_) | Op::JumpIf { .. } | Op::JumpIfNot { .. } => {
                let ip = branch(op)?;
                let depth = self.labels.iter().rev().position(|&label| label == ip)?;
                if let Op::JumpIf { r, .. } | Op::JumpIfNot { r, .. } = op {
                    w.truth(r);
                    if matches!(op, Op::JumpIfNot { .. }) {
                        w.put(&[0x45]);
                    }
                    w.put(&[0x0d]);
                } else {
                    w.put(&[0x0c]);
                }
                w.uint(depth as u32);
            }
            Op::NStore { slot, src } => {
                write_num_slot(&mut *w, self.layout, self.writes, slot, |w| w.reg(src));
            }
            Op::ZeroNum { slot } => {
                write_num_slot(&mut *w, self.layout, self.writes, slot, |w| w.float(0.0));
            }
            Op::NAddTo { slot, src } | Op::NMulTo { slot, src } => {
                let add = matches!(op, Op::NAddTo { .. });
                let fixed = fixed_num(self.layout, slot);
                write_num_slot(&mut *w, self.layout, self.writes, slot, |w| {
                    if let Some(reg) = fixed {
                        w.reg(reg);
                    } else {
                        w.load(NUMS, slot);
                    }
                    w.number();
                    w.reg(src);
                    w.number();
                    w.put(&[if add { 0xa0 } else { 0xa2 }]);
                });
            }
            Op::NLoadAt {
                dst,
                base,
                len,
                idx,
            } => {
                let local = w.local(dst);
                if local.is_none() {
                    w.put(&[0x20, REGS]);
                }
                w.prepare_index(idx);
                w.index_in_range(len);
                w.put(&[0x04, F64]);
                w.address_at(base);
                w.load_itmp();
                w.put(&[0x05]);
                w.float(0.0);
                w.put(&[END]);
                if let Some(local) = local {
                    w.put(&[0x21]);
                    w.uint(local);
                } else {
                    w.store(dst.into());
                }
            }
            Op::NStoreAt {
                base,
                len,
                idx,
                src,
            } => {
                store_array_range(self.writes, base, len)?;
                w.reg(src);
                w.local_set(TEMP2);
                w.prepare_index(idx);
                w.index_in_range(len);
                w.put(&[0x04, EMPTY]);
                w.address_at(base);
                w.put(&[0x20, ITMP, 0x20, TEMP2, 0x39, 3, 0, END]);
            }
            Op::NAddAt {
                base,
                len,
                idx,
                src,
            }
            | Op::NMulAt {
                base,
                len,
                idx,
                src,
            } => {
                store_array_range(self.writes, base, len)?;
                let add = matches!(op, Op::NAddAt { .. });
                w.reg(src);
                w.local_set(TEMP2);
                w.prepare_index(idx);
                w.index_in_range(len);
                w.put(&[0x04, EMPTY]);
                w.address_at(base);
                w.load_itmp();
                w.number();
                w.local_get(TEMP2);
                w.number();
                w.put(&[if add { 0xa0 } else { 0xa2 }]);
                w.local_set(TEMP2);
                w.put(&[0x20, ITMP, 0x20, TEMP2, 0x39, 3, 0, END]);
            }
            Op::Ease(index) => {
                w.put(&[0x20, 0]);
                w.int(index.into());
                let inst = code.eases.get(index as usize).copied()?;
                if direct_ease(inst) {
                    for r in [
                        inst.start,
                        inst.length,
                        inst.from,
                        inst.to,
                        inst.offset,
                        inst.power,
                        inst.speed,
                    ] {
                        w.raw_operand(r, const_reg(code, r));
                    }
                    w.put(&[0x10, EASE_VALUES]);
                } else {
                    w.put(&[0x10, EASE]);
                }
                w.trap_if();
            }
            Op::Draw(index) => {
                w.put(&[0x20, 0, 0x20, 1]);
                w.int(index.into());
                let inst = code.draws.get(index as usize).copied()?;
                let len = draw_len(inst.op);
                let costume_num = match inst.costume {
                    CostumeSrc::Prefix { num, .. } => Some(num),
                    _ => None,
                };
                for (i, r) in inst.r.into_iter().enumerate() {
                    if i == 10
                        && let Some(num) = costume_num
                    {
                        w.raw_operand(num, const_reg(code, num));
                    } else if i < len {
                        w.raw_operand(r, const_reg(code, r));
                    } else {
                        w.float(0.0);
                    }
                }
                w.put(&[0x10, DRAW]);
                w.trap_if();
            }
            Op::NImm { dst, .. }
            | Op::NCopy { dst, .. }
            | Op::NLoad { dst, .. }
            | Op::Clock { dst, .. }
            | Op::NTruth { dst, .. }
            | Op::NBin { dst, .. }
            | Op::NUn { dst, .. }
            | Op::NCmp { dst, .. } => {
                let local = w.local(dst);
                if local.is_none() {
                    w.put(&[0x20, REGS]);
                }
                match op {
                    Op::NImm { c, .. } => w.float(*self.code.consts.get(c as usize)?),
                    Op::NCopy { src, .. } => w.reg(src),
                    Op::NLoad { slot, .. } => {
                        if let Some(reg) = fixed_num(self.layout, slot) {
                            w.reg(reg);
                        } else {
                            w.load(NUMS, slot);
                        }
                    }
                    Op::Clock { kind, .. } => w.load(CLOCK, kind.into()),
                    Op::NTruth { src, .. } => {
                        w.truth(src);
                        w.put(&[0xb7]);
                    }
                    Op::NBin {
                        kind: kind @ (BIN_ADD | BIN_SUB | BIN_MUL | BIN_DIV),
                        dst,
                        a,
                        b,
                    } => {
                        if kind == BIN_ADD && dst == a && self.fast_counters.contains(&(pc, dst)) {
                            w.reg(a);
                            w.float(1.0);
                            w.put(&[0xa0]);
                        } else {
                            let ac = const_reg(code, a);
                            let bc = const_reg(code, b);
                            w.number_operand(a, ac);
                            w.number_operand(b, bc);
                            w.put(&[0xa0 + kind]);
                        }
                    }
                    Op::NBin {
                        kind: BIN_MOD,
                        a,
                        b,
                        ..
                    } => {
                        w.mod_fast(a, b, const_reg(code, a), const_reg(code, b));
                    }
                    Op::NBin { kind, a, b, .. } => {
                        w.int(kind.into());
                        w.reg(a);
                        w.reg(b);
                        w.put(&[0x10, 1]);
                    }
                    Op::NUn { kind, a, .. } => {
                        w.int(kind.into());
                        w.reg(a);
                        w.put(&[0x10, 2]);
                    }
                    Op::NCmp { kind, a, b, .. } => {
                        if kind == CMP_LT && self.fast_counters.contains(&(pc, a)) {
                            w.reg(a);
                            w.reg(b);
                            w.put(&[0x63, 0xb7]);
                        } else {
                            w.compare_fast(kind, a, b);
                        }
                    }
                    _ => return None,
                }
                if let Some(local) = local {
                    w.put(&[0x21]);
                    w.uint(local);
                } else {
                    w.store(dst.into());
                }
            }
            _ => {
                w.put(&[0x20, 0, 0x20, 1]);
                w.int(pc);
                w.put(&[0x10, 0]);
                w.trap_if();
            }
        }
        Some(())
    }
}
