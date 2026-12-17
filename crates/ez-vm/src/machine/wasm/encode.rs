//! 基本命令から、関数ごとに wasm のブロックとループを組み立てる。
use crate::op::{Compiled, Op};
use crate::value::{BIN_ADD, BIN_DIV, BIN_MUL, BIN_SUB};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const I32: u8 = 0x7f;
const F64: u8 = 0x7c;
const EMPTY: u8 = 0x40;
const END: u8 = 0x0b;
const REGS: u8 = 2;
const CLOCK: u8 = 4;
const STEPS: u8 = 5;
const FIRST: u8 = 6;
const TEMP: u8 = 7;
const IMPORTS: u32 = 6;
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
            .map(|i| i as u32 + u32::from(TEMP) + 1)
    }

    fn store(&mut self, index: u32) {
        self.put(&[0x39, 3]);
        self.uint(index * 8);
    }

    fn number(&mut self) {
        // NaN だけを +0 にし、-0 は残す。
        self.put(&[0x22, TEMP]);
        self.float(0.);
        self.put(&[0x20, TEMP, 0x20, TEMP, 0x61, 0x1b]);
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

pub(super) fn module(code: &Compiled) -> Option<(Vec<u8>, Vec<u32>)> {
    let mut bytes = Bytes::default();
    bytes.put(b"\0asm\x01\0\0\0");
    let mut types = Bytes::default();
    types.put(&[
        5, 0x60, 3, I32, I32, I32, 1, I32, 0x60, 3, I32, F64, F64, 1, F64, 0x60, 2, I32, F64, 1,
        F64, 0x60, 6, I32, I32, I32, I32, I32, I32, 0, 0x60, 2, I32, I32, 1, I32,
    ]);
    bytes.section(1, &types);

    let mut imports = Bytes::default();
    imports.put(&[7]);
    for (name, ty) in [
        ("exec", 0),
        ("binary", 1),
        ("unary", 2),
        ("compare", 1),
        ("branch", 4),
        ("prepare", 4),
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
            data: vec![2, 1, I32],
            locals,
        };
        instructions.uint(instructions.locals.len() as u32 + 1);
        instructions.put(&[F64]);
        let mut body = Body {
            code,
            writes: &mut writes,
            loops: BTreeMap::new(),
            labels: Vec::new(),
            bytes: instructions,
        };
        for pc in range.clone() {
            let Some(op) = code.ops.get(pc as usize).copied() else {
                return None;
            };
            if let Some(target) = branch(op) {
                if !range.contains(&target) {
                    return None;
                }
                if target <= pc {
                    let repeat = matches!(op, Op::JumpIf { .. } | Op::NRepeat { .. });
                    let start = target.checked_sub(u32::from(repeat))?;
                    if start < range.start || body.loops.insert(start, (pc, repeat)).is_some() {
                        return None;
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
        Op::Jump(ip)
        | Op::JumpIf { ip, .. }
        | Op::JumpIfNot { ip, .. }
        | Op::JumpCmpIf { ip, .. }
        | Op::JumpCmpIfNot { ip, .. }
        | Op::JumpCmpNumAtIf { ip, .. }
        | Op::JumpCmpNumAtIfNot { ip, .. }
        | Op::JumpContainsIf { ip, .. }
        | Op::JumpContainsIfNot { ip, .. }
        | Op::JumpVIf { ip, .. }
        | Op::JumpVIfNot { ip, .. }
        | Op::NRepeat { ip, .. } => Some(ip),
        _ => None,
    }
}

struct Body<'a> {
    code: &'a Compiled,
    writes: &'a mut BTreeSet<u32>,
    loops: BTreeMap<u32, (u32, bool)>,
    labels: Vec<u32>,
    bytes: Bytes,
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
                    if check <= pc || check >= last {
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
            for at in start..pc {
                self.instruction(at)?;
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
        let w = &mut self.bytes;
        match op {
            Op::Stop | Op::Return { .. } => w.put(&[0x0f]),
            Op::Call(call) => {
                w.put(&[0x20, 0]);
                w.int(pc);
                w.put(&[0x10, 5]);
                w.trap_if();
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
            Op::NRepeat { .. }
            | Op::JumpCmpIf { .. }
            | Op::JumpCmpIfNot { .. }
            | Op::JumpCmpNumAtIf { .. }
            | Op::JumpCmpNumAtIfNot { .. }
            | Op::JumpContainsIf { .. }
            | Op::JumpContainsIfNot { .. }
            | Op::JumpVIf { .. }
            | Op::JumpVIfNot { .. } => {
                let ip = branch(op)?;
                let depth = self.labels.iter().rev().position(|&label| label == ip)?;
                w.put(&[0x20, 0]);
                w.int(pc);
                w.put(&[0x10, 4]);
                w.put(&[0x0d]);
                w.uint(depth as u32);
            }
            Op::NImm { dst, .. }
            | Op::NCopy { dst, .. }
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
                    Op::Clock { kind, .. } => w.load(CLOCK, kind.into()),
                    Op::NTruth { src, .. } => {
                        w.truth(src);
                        w.put(&[0xb7]);
                    }
                    Op::NBin {
                        kind: kind @ (BIN_ADD | BIN_SUB | BIN_MUL | BIN_DIV),
                        a,
                        b,
                        ..
                    } => {
                        w.reg(a);
                        w.number();
                        w.reg(b);
                        w.number();
                        w.put(&[0xa0 + kind]);
                    }
                    Op::NBin { kind, a, b, .. } | Op::NCmp { kind, a, b, .. } => {
                        w.int(kind.into());
                        w.reg(a);
                        w.reg(b);
                        w.put(&[0x10, if matches!(op, Op::NCmp { .. }) { 3 } else { 1 }]);
                    }
                    Op::NUn { kind, a, .. } => {
                        w.int(kind.into());
                        w.reg(a);
                        w.put(&[0x10, 2]);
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
