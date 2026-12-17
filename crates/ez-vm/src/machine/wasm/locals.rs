//! 本体の関数と受け渡さない数値レジスタだけを wasm の局所変数にする。
use crate::op::{Compiled, CostumeSrc, Dest, Op};
use std::collections::BTreeSet;

pub(super) fn registers(code: &Compiled, ops: &[Op]) -> Vec<u16> {
    let mut candidates = BTreeSet::new();
    let mut shared = BTreeSet::new();
    for &op in ops {
        match op {
            Op::NImm { dst, .. }
            | Op::NCopy { dst, .. }
            | Op::NBin { dst, .. }
            | Op::NUn { dst, .. }
            | Op::NCmp { dst, .. }
            | Op::NTruth { dst, .. }
            | Op::Clock { dst, .. } => {
                candidates.insert(dst);
            }
            Op::NLoad { dst, .. } => {
                shared.insert(dst);
            }
            Op::NStore { src, .. } | Op::NAddTo { src, .. } | Op::NMulTo { src, .. } => {
                shared.insert(src);
            }
            Op::NLoadAt { dst, idx, .. } => shared.extend([idx, dst]),
            Op::NStoreAt { idx, src, .. }
            | Op::NAddAt { idx, src, .. }
            | Op::NMulAt { idx, src, .. }
            | Op::VAddAt { idx, src, .. }
            | Op::VMulAt { idx, src, .. }
            | Op::LAdd { idx, src, .. }
            | Op::LMul { idx, src, .. } => shared.extend([idx, src]),
            Op::VFromNum { src, .. }
            | Op::VFromFlag { src, .. }
            | Op::VAddTo { src, .. }
            | Op::VMulTo { src, .. } => shared.extend([src]),
            Op::VToNum { dst, .. }
            | Op::VCmp { dst, .. }
            | Op::VTruth { dst, .. }
            | Op::VLen { dst, .. }
            | Op::VContains { dst, .. }
            | Op::LLen { dst, .. } => shared.extend([dst]),
            Op::VLetter { i: idx, .. }
            | Op::VLoadNumAt { idx, .. }
            | Op::VLoadAt { idx, .. }
            | Op::VStoreAt { idx, .. }
            | Op::VJoinAt { idx, .. }
            | Op::LLoad { idx, .. }
            | Op::LStore { idx, .. }
            | Op::LJoin { idx, .. } => shared.extend([idx]),
            Op::Effect { r, .. } => shared.extend(r),
            Op::Draw(i) => {
                let d = code.draws[i as usize];
                shared.extend(d.r);
                if let CostumeSrc::Prefix { num, .. } = d.costume {
                    shared.insert(num);
                }
            }
            Op::Ease(i) => {
                let e = code.eases[i as usize];
                shared.extend([e.start, e.length, e.from, e.to, e.offset, e.power, e.speed]);
                shared.extend(index(e.dest));
            }
            Op::Batch(i) => {
                let b = code.batches[i as usize];
                shared.extend([
                    b.count,
                    b.start_index,
                    b.start,
                    b.length,
                    b.from,
                    b.to,
                    b.offset,
                    b.step,
                    b.power,
                    b.speed,
                    b.offset_power,
                ]);
            }
            Op::Bezier(i) => {
                let b = code.beziers[i as usize];
                shared.insert(b.t);
                shared.extend(index(b.x));
                shared.extend(index(b.y));
            }
            Op::Rotate(i) => {
                let p = code.rotates[i as usize];
                shared.extend([p.a, p.b, p.c, p.d]);
                shared.extend(index(p.x));
                shared.extend(index(p.y));
            }
            Op::Distance(i) | Op::Direction(i) | Op::ClampB(i) => {
                let p = match op {
                    Op::Distance(_) => &code.distances,
                    Op::Direction(_) => &code.directions,
                    _ => &code.clamps,
                }[i as usize];
                shared.extend([p.a, p.b, p.c, p.d]);
                shared.extend(index(p.dest));
            }
            Op::Shock(i) => {
                let s = code.shocks[i as usize];
                shared.extend([
                    s.start,
                    s.length,
                    s.x,
                    s.y,
                    s.direction,
                    s.size,
                    s.grid,
                    s.h,
                    s.s,
                    s.v,
                    s.a,
                    s.no_shadow,
                    s.stroke_width,
                    s.stroke_h,
                    s.stroke_s,
                    s.stroke_v,
                    s.stroke_a,
                    s.no_camera,
                ]);
            }
            Op::Call(call) => {
                if let Some(inst) = code.calls.get(call as usize) {
                    for mv in &inst.moves {
                        let (src, slot) = match *mv {
                            crate::op::CallMove::Num { slot, src }
                            | crate::op::CallMove::ValNum { slot, src } => (src, slot),
                            crate::op::CallMove::NumVal { .. }
                            | crate::op::CallMove::Val { .. } => {
                                continue;
                            }
                        };
                        shared.insert(src);
                        if let Some(reg) = code.num_to_reg.get(slot as usize).copied()
                            && reg != u16::MAX
                        {
                            shared.insert(reg);
                        }
                    }
                }
            }
            Op::Stop
            | Op::Jump(_)
            | Op::JumpIf { .. }
            | Op::JumpIfNot { .. }
            | Op::VImm { .. }
            | Op::VBool { .. }
            | Op::VLoad { .. }
            | Op::VStore { .. }
            | Op::VJoinTo { .. }
            | Op::VJoin { .. }
            | Op::LPush { .. }
            | Op::LClear { .. }
            | Op::ZeroNum { .. }
            | Op::ZeroVal { .. }
            | Op::Return { .. } => {}
            // 畳み込んだ命令は本体へ返す。その命令が使うレジスタをwasmの局所変数へ移さない。
            _ => return Vec::new(),
        }
    }
    candidates.difference(&shared).copied().collect()
}

fn index(dest: Dest) -> Option<u16> {
    match dest {
        Dest::NumAt { idx, .. } | Dest::ValAt { idx, .. } | Dest::List { idx, .. } => Some(idx),
        Dest::Num(_) | Dest::Val(_) => None,
    }
}
