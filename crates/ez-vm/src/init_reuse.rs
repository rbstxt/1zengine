//! `init` の結果へ入る命令だけをたどり、再利用してよいかの印を作る。

use std::collections::BTreeSet;
use std::fmt::Write as _;

use ez_core::Project;

use crate::easing::DYN;
use crate::op::{
    BatchInst, BezierInst, CallMove, Compiled, CostumePart, CostumeSrc, Dest, DrawInst, EaseInst,
    OneInst, Op, PairInst, ShockInst,
};
use crate::program::{HashWriter, hash128};

#[derive(Default)]
struct Uses {
    nums: BTreeSet<u16>,
    vals: BTreeSet<u16>,
    clock: bool,
    costumes: bool,
}

impl Uses {
    fn num(&mut self, reg: u16) {
        self.nums.insert(reg);
    }

    fn val(&mut self, reg: u16) {
        self.vals.insert(reg);
    }
}

/// `init` から静的に届く命令と、そこで読む固定レジスタを集める。
///
/// 先頭で全定数を読み込む命令は結果への影響でだけ残す。frame だけの定数が
/// 変わったときに、使っていない初期化までやり直さないためだ。
pub(crate) fn key(project: &Project, code: &Compiled) -> u128 {
    let pcs = reachable(code);
    let mut uses = Uses::default();
    for &pc in &pcs {
        if preload_num(code, pc).is_some() || preload_val(code, pc).is_some() {
            continue;
        }
        scan_op(code.ops[pc as usize], code, &mut uses);
    }

    hash128(|writer| {
        for &reg in &uses.nums {
            if usize::from(reg) < code.const_count as usize {
                write!(
                    writer,
                    "nc{reg}={:x}\0",
                    code.consts
                        .get(reg as usize)
                        .copied()
                        .unwrap_or(0.0)
                        .to_bits()
                )
                .expect("hash write");
            }
        }
        for &reg in &uses.vals {
            if usize::from(reg) < code.text_count as usize {
                write!(
                    writer,
                    "vc{reg}={:?}\0",
                    code.strs.get(reg as usize).map(|text| text.as_ref())
                )
                .expect("hash write");
            }
        }
        if uses.clock {
            write!(writer, "timeline{:?}\0", project.timeline).expect("hash write");
        }
        if uses.costumes {
            write!(writer, "costumes{}\0", project.costumes.len()).expect("hash write");
            for costume in &project.costumes {
                write!(
                    writer,
                    "costume{:?}{}{}\0",
                    costume.name,
                    costume.size[0].to_bits(),
                    costume.size[1].to_bits(),
                )
                .expect("hash write");
            }
        }
        for &pc in &pcs {
            if preload_num(code, pc).is_some() || preload_val(code, pc).is_some() {
                continue;
            }
            write_op(writer, pc, code.ops[pc as usize], code);
        }
    })
}

fn reachable(code: &Compiled) -> BTreeSet<u32> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![code.init_ip];
    while let Some(pc) = stack.pop() {
        if !seen.insert(pc) {
            continue;
        }
        let Some(op) = code.ops.get(pc as usize).copied() else {
            continue;
        };
        let next = pc.saturating_add(1);
        match op {
            Op::Stop | Op::Return { .. } => {}
            Op::Jump(ip) => stack.push(ip),
            Op::JumpIf { ip, .. }
            | Op::JumpIfNot { ip, .. }
            | Op::JumpCmpIf { ip, .. }
            | Op::JumpCmpIfNot { ip, .. }
            | Op::JumpCmpNumAtIf { ip, .. }
            | Op::JumpCmpNumAtIfNot { ip, .. }
            | Op::JumpContainsIf { ip, .. }
            | Op::JumpContainsIfNot { ip, .. }
            | Op::JumpVIf { ip, .. }
            | Op::JumpVIfNot { ip, .. }
            | Op::NRepeat { ip, .. } => {
                stack.push(next);
                stack.push(ip);
            }
            Op::Call(index) => {
                stack.push(next);
                if let Some(call) = code.calls.get(index as usize)
                    && let Some(entry) = code.func_entry.get(call.func as usize)
                {
                    stack.push(*entry);
                }
            }
            _ => stack.push(next),
        }
    }
    seen
}

fn preload_num(code: &Compiled, pc: u32) -> Option<u16> {
    let at = pc.checked_sub(code.init_ip)? as usize;
    if at >= code.const_count as usize {
        return None;
    }
    match code.ops.get(pc as usize) {
        Some(Op::NImm { dst, c }) if usize::from(*dst) == at && usize::from(*c) == at => Some(*dst),
        _ => None,
    }
}

fn preload_val(code: &Compiled, pc: u32) -> Option<u16> {
    let at = pc.checked_sub(code.init_ip)? as usize;
    let count = code.const_count as usize;
    if at < count || at >= count + code.text_count as usize {
        return None;
    }
    let text = at - count;
    match code.ops.get(pc as usize) {
        Some(Op::VImm { dst, s }) if usize::from(*dst) == text && usize::from(*s) == text => {
            Some(*dst)
        }
        _ => None,
    }
}

fn scan_num_at_cmp(cmp: crate::op::NumAtCmp, uses: &mut Uses) {
    uses.num(cmp.num);
    uses.num(cmp.a);
    uses.num(cmp.b);
}

fn scan_dest(dest: Dest, uses: &mut Uses) {
    match dest {
        Dest::NumAt { idx, .. } | Dest::ValAt { idx, .. } | Dest::List { idx, .. } => {
            uses.num(idx);
        }
        Dest::Num(_) | Dest::Val(_) => {}
    }
}

fn scan_costume(costume: CostumeSrc, code: &Compiled, uses: &mut Uses) {
    match costume {
        CostumeSrc::Index(_) | CostumeSrc::Missing(_) => {}
        CostumeSrc::Dynamic(reg) => uses.val(reg),
        CostumeSrc::Prefix { num, .. } => uses.num(num),
        CostumeSrc::Template(index) => {
            if let Some(template) = code.costume_templates.get(index as usize) {
                let start = template.start as usize;
                let end = start + usize::from(template.len);
                for part in code.costume_parts.get(start..end).unwrap_or(&[]) {
                    match part {
                        CostumePart::Text(_) => {}
                        CostumePart::Num(reg) => uses.num(*reg),
                        CostumePart::Val(reg) => uses.val(*reg),
                    }
                }
            }
        }
    }
}

fn scan_ease(inst: EaseInst, uses: &mut Uses) {
    uses.clock = true;
    if inst.kind == DYN {
        uses.val(inst.kind_reg);
    }
    for reg in [
        inst.start,
        inst.length,
        inst.from,
        inst.to,
        inst.offset,
        inst.power,
        inst.speed,
    ] {
        uses.num(reg);
    }
    scan_dest(inst.dest, uses);
}

fn scan_batch(inst: BatchInst, uses: &mut Uses) {
    uses.clock = true;
    if inst.kind == DYN {
        uses.val(inst.kind_reg);
    }
    if inst.order == DYN {
        uses.val(inst.order_reg);
    }
    for reg in [
        inst.count,
        inst.start_index,
        inst.start,
        inst.length,
        inst.from,
        inst.to,
        inst.offset,
        inst.step,
        inst.power,
        inst.speed,
        inst.offset_power,
    ] {
        uses.num(reg);
    }
}

fn scan_bezier(inst: BezierInst, uses: &mut Uses) {
    if inst.points_const == u32::MAX {
        uses.val(inst.points);
    }
    uses.num(inst.t);
    scan_dest(inst.x, uses);
    scan_dest(inst.y, uses);
}

fn scan_pair(inst: PairInst, uses: &mut Uses) {
    for reg in [inst.a, inst.b, inst.c, inst.d] {
        uses.num(reg);
    }
    scan_dest(inst.x, uses);
    scan_dest(inst.y, uses);
}

fn scan_one(inst: OneInst, uses: &mut Uses) {
    for reg in [inst.a, inst.b, inst.c, inst.d] {
        uses.num(reg);
    }
    scan_dest(inst.dest, uses);
}

fn scan_draw(inst: DrawInst, code: &Compiled, uses: &mut Uses) {
    uses.costumes = true;
    for reg in inst.r {
        uses.num(reg);
    }
    if inst.shape == DYN {
        uses.val(inst.shape_reg);
    }
    scan_costume(inst.costume, code, uses);
}

fn scan_shock(inst: ShockInst, uses: &mut Uses) {
    uses.clock = true;
    if inst.shape == DYN {
        uses.val(inst.shape_reg);
    }
    for reg in [
        inst.start,
        inst.length,
        inst.x,
        inst.y,
        inst.direction,
        inst.size,
        inst.grid,
        inst.h,
        inst.s,
        inst.v,
        inst.a,
        inst.no_shadow,
        inst.stroke_width,
        inst.stroke_h,
        inst.stroke_s,
        inst.stroke_v,
        inst.stroke_a,
        inst.no_camera,
    ] {
        uses.num(reg);
    }
}

fn scan_mixed_num_val(reg: u16, use_val: bool, uses: &mut Uses) {
    if use_val {
        uses.val(reg);
    } else {
        uses.num(reg);
    }
}

fn scan_call_move(item: CallMove, uses: &mut Uses) {
    match item {
        CallMove::Num { src, .. } | CallMove::ValNum { src, .. } => uses.num(src),
        CallMove::Val { src, .. } | CallMove::NumVal { src, .. } => uses.val(src),
    }
}

fn scan_op(op: Op, code: &Compiled, uses: &mut Uses) {
    match op {
        Op::Stop | Op::NImm { .. } | Op::NLoad { .. } | Op::NMove { .. } | Op::Jump(_) => {}
        Op::NCopy { src, .. }
        | Op::NStore { src, .. }
        | Op::NStoreFixed { src, .. }
        | Op::NAddTo { src, .. }
        | Op::NAddToFixed { src, .. }
        | Op::NMulTo { src, .. }
        | Op::NMulToFixed { src, .. } => uses.num(src),
        Op::NBinStore { a, b, .. }
        | Op::NBinStoreFixed { a, b, .. }
        | Op::NBinHowFixed { a, b, .. }
        | Op::NBin { a, b, .. }
        | Op::NCmp { a, b, .. } => {
            uses.num(a);
            uses.num(b);
        }
        Op::NAddToFixed2 { src_a, src_b, .. } => {
            uses.num(src_a);
            uses.num(src_b);
        }
        Op::NLoadAt { idx, .. } => uses.num(idx),
        Op::NLoadAtBin { a, b, .. } => {
            uses.num(a);
            uses.num(b);
        }
        Op::NStoreAt { idx, src, .. }
        | Op::NAddAt { idx, src, .. }
        | Op::NMulAt { idx, src, .. } => {
            uses.num(idx);
            uses.num(src);
        }
        Op::NBin3 { a, b, c, .. } => {
            uses.num(a);
            uses.num(b);
            uses.num(c);
        }
        Op::NBin4 { a, b, c, d, .. } => {
            uses.num(a);
            uses.num(b);
            uses.num(c);
            uses.num(d);
        }
        Op::NBinVar { a, b, slots, .. } | Op::NCmpVar { a, b, slots, .. } => {
            if slots & 1 == 0 {
                uses.num(a);
            }
            if slots & 2 == 0 {
                uses.num(b);
            }
        }
        Op::NBinVal { a, b, vals, .. } | Op::NCmpVal { a, b, vals, .. } => {
            scan_mixed_num_val(a, vals & 1 != 0, uses);
            scan_mixed_num_val(b, vals & 2 != 0, uses);
        }
        Op::NBinLoadAt {
            value, a, b, other, ..
        } => {
            uses.num(value);
            uses.num(a);
            uses.num(b);
            uses.num(other);
        }
        Op::NUn { a, .. } | Op::NTruth { src: a, .. } => uses.num(a),
        Op::NRepeat { counter, limit, .. } => {
            uses.num(counter);
            uses.num(limit);
        }
        Op::JumpIf { r, .. } | Op::JumpIfNot { r, .. } => uses.num(r),
        Op::JumpCmpIf { a, b, .. } | Op::JumpCmpIfNot { a, b, .. } => {
            uses.num(a);
            uses.num(b);
        }
        Op::JumpCmpNumAtIf { cmp, .. } | Op::JumpCmpNumAtIfNot { cmp, .. } => {
            scan_num_at_cmp(cmp, uses);
        }
        Op::JumpContainsIf { hay, needle, .. } | Op::JumpContainsIfNot { hay, needle, .. } => {
            uses.val(hay);
            uses.val(needle);
        }
        Op::JumpVIf { r, .. } | Op::JumpVIfNot { r, .. } => uses.val(r),
        Op::VImm { .. } | Op::VBool { .. } | Op::VLoad { .. } | Op::VMove { .. } => {}
        Op::VFromNum { src, .. } | Op::VFromFlag { src, .. } => uses.num(src),
        Op::VToNum { src, .. } => uses.val(src),
        Op::VStore { src, .. }
        | Op::VAddTo { src, .. }
        | Op::VMulTo { src, .. }
        | Op::VJoinTo { src, .. } => uses.val(src),
        Op::VLoadNumAt { idx, .. } => uses.num(idx),
        Op::VJoin { a, b, .. } | Op::VCmp { a, b, .. } => {
            uses.val(a);
            uses.val(b);
        }
        Op::VJoinMixed { a, b, nums, .. } => {
            scan_mixed_num_val(a, nums & 1 == 0, uses);
            scan_mixed_num_val(b, nums & 2 == 0, uses);
        }
        Op::VTruth { src, .. } | Op::VLen { src, .. } => uses.val(src),
        Op::VLetter { s, i, .. } => {
            uses.val(s);
            uses.num(i);
        }
        Op::VContains { hay, needle, .. } => {
            uses.val(hay);
            uses.val(needle);
        }
        Op::VLoadAt { idx, .. } => uses.num(idx),
        Op::VStoreAt { idx, src, .. }
        | Op::VAddAt { idx, src, .. }
        | Op::VMulAt { idx, src, .. }
        | Op::VJoinAt { idx, src, .. } => {
            uses.num(idx);
            uses.val(src);
        }
        Op::LLen { .. } | Op::LClear { .. } => {}
        Op::LLoad { idx, .. } | Op::LLoadNum { idx, .. } => uses.num(idx),
        Op::LLoadNumBin { a, b, .. } => {
            uses.num(a);
            uses.num(b);
        }
        Op::LStore { idx, src, .. }
        | Op::LAdd { idx, src, .. }
        | Op::LMul { idx, src, .. }
        | Op::LJoin { idx, src, .. } => {
            uses.num(idx);
            uses.val(src);
        }
        Op::LPush { src, .. } => uses.val(src),
        Op::ZeroNum { .. } | Op::ZeroVal { .. } => {}
        Op::Clock { .. } => uses.clock = true,
        Op::Call(index) => {
            if let Some(call) = code.calls.get(index as usize) {
                for item in call.moves.iter().copied() {
                    scan_call_move(item, uses);
                }
            }
        }
        Op::Return { .. } => {}
        Op::Ease(index) => {
            if let Some(inst) = code.eases.get(index as usize).copied() {
                scan_ease(inst, uses);
            }
        }
        Op::Batch(index) => {
            if let Some(inst) = code.batches.get(index as usize).copied() {
                scan_batch(inst, uses);
            }
        }
        Op::Bezier(index) => {
            if let Some(inst) = code.beziers.get(index as usize).copied() {
                scan_bezier(inst, uses);
            }
        }
        Op::Rotate(index) => {
            if let Some(inst) = code.rotates.get(index as usize).copied() {
                scan_pair(inst, uses);
            }
        }
        Op::Distance(index) => {
            if let Some(inst) = code.distances.get(index as usize).copied() {
                scan_one(inst, uses);
            }
        }
        Op::Direction(index) => {
            if let Some(inst) = code.directions.get(index as usize).copied() {
                scan_one(inst, uses);
            }
        }
        Op::ClampB(index) => {
            if let Some(inst) = code.clamps.get(index as usize).copied() {
                scan_one(inst, uses);
            }
        }
        Op::Draw(index) => {
            if let Some(inst) = code.draws.get(index as usize).copied() {
                scan_draw(inst, code, uses);
            }
        }
        Op::Shock(index) => {
            if let Some(inst) = code.shocks.get(index as usize).copied() {
                scan_shock(inst, uses);
            }
        }
        Op::Effect { r, .. } => {
            for reg in r {
                uses.num(reg);
            }
        }
    }
}

fn rel(pc: u32, ip: u32) -> i64 {
    i64::from(ip) - i64::from(pc)
}

fn write_costume(writer: &mut HashWriter, costume: CostumeSrc, code: &Compiled) {
    match costume {
        CostumeSrc::Index(index) => write!(writer, "ci{index}").expect("hash write"),
        CostumeSrc::Missing(index) => write!(
            writer,
            "cm{:?}",
            code.strs.get(index as usize).map(|text| text.as_ref())
        )
        .expect("hash write"),
        CostumeSrc::Dynamic(reg) => write!(writer, "cd{reg}").expect("hash write"),
        CostumeSrc::Prefix { prefix, num } => write!(
            writer,
            "cp{:?}n{num}",
            code.strs.get(prefix as usize).map(|text| text.as_ref())
        )
        .expect("hash write"),
        CostumeSrc::Template(index) => {
            write!(writer, "ct").expect("hash write");
            if let Some(template) = code.costume_templates.get(index as usize) {
                let start = template.start as usize;
                let end = start + usize::from(template.len);
                for part in code.costume_parts.get(start..end).unwrap_or(&[]) {
                    match part {
                        CostumePart::Text(index) => write!(
                            writer,
                            "t{:?}",
                            code.strs.get(*index as usize).map(|text| text.as_ref())
                        )
                        .expect("hash write"),
                        CostumePart::Num(reg) => write!(writer, "n{reg}").expect("hash write"),
                        CostumePart::Val(reg) => write!(writer, "v{reg}").expect("hash write"),
                    }
                }
            }
        }
    }
}

fn write_op(writer: &mut HashWriter, pc: u32, op: Op, code: &Compiled) {
    match op {
        Op::Jump(ip) => write!(writer, "j{}\0", rel(pc, ip)).expect("hash write"),
        Op::JumpIf { r, ip } => write!(writer, "ji{r}:{}\0", rel(pc, ip)).expect("hash write"),
        Op::JumpIfNot { r, ip } => write!(writer, "jin{r}:{}\0", rel(pc, ip)).expect("hash write"),
        Op::JumpCmpIf { kind, a, b, ip } => {
            write!(writer, "jci{kind}:{a}:{b}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::JumpCmpIfNot { kind, a, b, ip } => {
            write!(writer, "jcin{kind}:{a}:{b}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::JumpCmpNumAtIf { cmp, ip } => {
            write!(writer, "jca{cmp:?}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::JumpCmpNumAtIfNot { cmp, ip } => {
            write!(writer, "jcan{cmp:?}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::JumpContainsIf { hay, needle, ip } => {
            write!(writer, "jc{hay}:{needle}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::JumpContainsIfNot { hay, needle, ip } => {
            write!(writer, "jcn{hay}:{needle}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::JumpVIf { r, ip } => write!(writer, "jvi{r}:{}\0", rel(pc, ip)).expect("hash write"),
        Op::JumpVIfNot { r, ip } => {
            write!(writer, "jvin{r}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::NRepeat { counter, limit, ip } => {
            write!(writer, "nr{counter}:{limit}:{}\0", rel(pc, ip)).expect("hash write")
        }
        Op::NImm { dst, c } => write!(
            writer,
            "ni{dst}:{:x}\0",
            code.consts
                .get(c as usize)
                .copied()
                .unwrap_or(0.0)
                .to_bits()
        )
        .expect("hash write"),
        Op::VImm { dst, s } => write!(
            writer,
            "vi{dst}:{:?}\0",
            code.strs.get(s as usize).map(|text| text.as_ref())
        )
        .expect("hash write"),
        Op::Call(index) => {
            if let Some(call) = code.calls.get(index as usize) {
                write!(writer, "call{}:{:?}\0", call.func, call.moves).expect("hash write");
            } else {
                write!(writer, "call?\0").expect("hash write");
            }
        }
        Op::Ease(index) => {
            write!(writer, "ease{:?}\0", code.eases.get(index as usize)).expect("hash write")
        }
        Op::Batch(index) => {
            write!(writer, "batch{:?}\0", code.batches.get(index as usize)).expect("hash write")
        }
        Op::Bezier(index) => {
            if let Some(inst) = code.beziers.get(index as usize) {
                write!(
                    writer,
                    "bezier{}:{}:{:?}:{:?}:{}:{}\0",
                    inst.points, inst.t, inst.x, inst.y, inst.x_how, inst.y_how
                )
                .expect("hash write");
                if inst.points_const == u32::MAX {
                    write!(writer, "dyn\0").expect("hash write");
                } else {
                    write!(
                        writer,
                        "curve{:?}\0",
                        code.curves.get(inst.points_const as usize)
                    )
                    .expect("hash write");
                }
            } else {
                write!(writer, "bezier?\0").expect("hash write");
            }
        }
        Op::Rotate(index) => {
            write!(writer, "rot{:?}\0", code.rotates.get(index as usize)).expect("hash write")
        }
        Op::Distance(index) => {
            write!(writer, "dist{:?}\0", code.distances.get(index as usize)).expect("hash write")
        }
        Op::Direction(index) => {
            write!(writer, "dir{:?}\0", code.directions.get(index as usize)).expect("hash write")
        }
        Op::ClampB(index) => {
            write!(writer, "clamp{:?}\0", code.clamps.get(index as usize)).expect("hash write")
        }
        Op::Draw(index) => {
            if let Some(inst) = code.draws.get(index as usize) {
                write!(
                    writer,
                    "draw{}:{:?}:{}:{}:",
                    inst.op, inst.r, inst.shape, inst.shape_reg
                )
                .expect("hash write");
                write_costume(writer, inst.costume, code);
                write!(writer, "\0").expect("hash write");
            } else {
                write!(writer, "draw?\0").expect("hash write");
            }
        }
        Op::Shock(index) => {
            write!(writer, "shock{:?}\0", code.shocks.get(index as usize)).expect("hash write")
        }
        _ => write!(writer, "{op:?}\0").expect("hash write"),
    }
}
