//! 作品ごとの関数と本体の間で、同期呼び出しの間だけ記憶を共有する。

mod encode;
mod locals;

use super::{DrawCommand, Machine, Program, RuntimeError};
use crate::value::{BIN_ADD, BIN_MOD, bin_num, cmp_flag, compare_nums, truth, truth_num, un_num};
use js_sys::{Function, Object, Reflect, WebAssembly};
use std::cell::Cell;
use std::sync::Arc;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

thread_local! {
    static FAIL_EXEC: Cell<u32> = Cell::new(0);
}

/// 生成中も同じ Program の Machine で解釈実行できる。
pub struct WasmFrame {
    program: Arc<Program>,
    run: Option<Function>,
    writes: Vec<u32>,
    bytes: usize,
    fail_next: u32,
}

impl WasmFrame {
    pub async fn compile(program: Arc<Program>) -> Option<Self> {
        if !encode::worth(&program.code) {
            return None;
        }
        Self::compile_unchecked(program).await
    }

    /// 照合テストでは、軽い作品でも生成経路を確かめる。
    pub async fn compile_forced(program: Arc<Program>) -> Option<Self> {
        Self::compile_unchecked(program).await
    }

    async fn compile_unchecked(program: Arc<Program>) -> Option<Self> {
        let (bytes, writes) = encode::module(&program.code)?;
        let env = Object::new();
        let imports = Object::new();
        let table: WebAssembly::Table = wasm_bindgen::function_table().dyn_into().ok()?;
        for (name, index) in [
            ("exec", exec as *const () as u32),
            ("binary", binary as *const () as u32),
            ("unary", unary as *const () as u32),
            ("compare", compare as *const () as u32),
            ("branch", eval_branch as *const () as u32),
            ("prepare", prepare_call as *const () as u32),
        ] {
            let function = table.get(index).ok()?;
            Reflect::set(&env, &name.into(), &function).ok()?;
        }
        Reflect::set(&env, &"memory".into(), &wasm_bindgen::memory()).ok()?;
        Reflect::set(&imports, &"vm".into(), &env).ok()?;
        let result = JsFuture::from(WebAssembly::instantiate_buffer(&bytes, &imports))
            .await
            .ok()?;
        let instance: WebAssembly::Instance = Reflect::get(&result, &"instance".into())
            .ok()?
            .dyn_into()
            .ok()?;
        let run = Reflect::get(&instance.exports(), &"frame".into())
            .ok()?
            .dyn_into()
            .ok()?;
        Some(Self {
            program,
            run: Some(run),
            writes,
            bytes: bytes.len(),
            fail_next: 0,
        })
    }

    pub fn byte_len(&self) -> usize {
        self.bytes
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    #[doc(hidden)]
    pub fn fail_next_for_test_after(&mut self, calls: u32) {
        self.fail_next = calls;
    }

    pub fn frame(
        &mut self,
        machine: &mut Machine,
        seconds: f64,
        out: &mut Vec<DrawCommand>,
    ) -> Result<(), RuntimeError> {
        if let Some(run) = &self.run
            && Arc::ptr_eq(&machine.program, &self.program)
        {
            machine.begin_frame(seconds, out);
            let clock = [
                machine.clock.beat,
                machine.clock.seconds,
                machine.clock.section,
                machine.clock.lyric,
            ];
            let fail = std::mem::take(&mut self.fail_next);
            if fail != 0 {
                FAIL_EXEC.with(|flag| flag.set(fail));
            }
            // 数値の配列は実行中に伸縮しない。出力は再確保できるよう Vec 自体を渡す。
            let result = run.call6(
                &JsValue::UNDEFINED,
                &(machine as *mut Machine as u32).into(),
                &(out as *mut Vec<DrawCommand> as u32).into(),
                &(machine.nreg.as_mut_ptr() as u32).into(),
                &(machine.nums.as_mut_ptr() as u32).into(),
                &(clock.as_ptr() as u32).into(),
                &(&raw mut machine.steps as u32).into(),
            );
            if fail != 0 {
                FAIL_EXEC.with(|flag| flag.set(0));
            }
            if result.is_ok() {
                self.record_writes(machine);
                return Ok(());
            }
            // 途中まで進んだ直接書き込みを、やり直す前にすべて戻せるようにする。
            self.mark_all_writes(machine);
            self.run = None;
        }
        machine.frame(seconds, out)
    }

    fn record_writes(&self, machine: &mut Machine) {
        for &slot in &self.writes {
            let index = slot as usize;
            if machine.num_stamp.get(index).copied() != Some(0) {
                continue;
            }
            let changed = match (
                machine.nums.get(index).copied(),
                machine.num_base.get(index).copied(),
            ) {
                (Some(current), Some(base)) => current.to_bits() != base.to_bits(),
                _ => false,
            };
            if changed {
                note_write(machine, slot);
            }
        }
    }

    fn mark_all_writes(&self, machine: &mut Machine) {
        for &slot in &self.writes {
            note_write(machine, slot);
        }
    }
}

fn note_write(machine: &mut Machine, slot: u32) {
    let index = slot as usize;
    if machine.num_stamp.get(index).copied() != Some(0) {
        return;
    }
    machine.num_stamp[index] = 1;
    machine.dirty_nums.push(slot);
}

extern "C" fn exec(machine: &mut Machine, out: &mut Vec<DrawCommand>, pc: u32) -> u32 {
    let remaining = FAIL_EXEC.with(|flag| flag.get());
    if remaining != 0 {
        FAIL_EXEC.with(|flag| flag.set(remaining - 1));
        if remaining == 1 {
            return 1;
        }
    }
    let Some(&op) = machine.program.code.ops.get(pc as usize) else {
        return 1;
    };
    let steps = machine.steps;
    match machine.exec::<true>(op, &mut 0, out, pc, steps) {
        Ok(steps) => {
            machine.steps = steps;
            0
        }
        Err(_) => 1,
    }
}

// 分岐命令の条件だけを本体側で確かめる。NRepeat はカウンタを進める必要がある。
extern "C" fn eval_branch(machine: &mut Machine, pc: u32) -> u32 {
    let Some(&op) = machine.program.code.ops.get(pc as usize) else {
        return 0;
    };
    let taken = match op {
        crate::op::Op::NRepeat { counter, limit, .. } => {
            let next = bin_num(BIN_ADD, machine.nr(counter), 1.0);
            machine.nw(counter, next);
            compare_nums(next, machine.nr(limit)) < 0
        }
        crate::op::Op::JumpIf { r, .. } => truth_num(machine.nr(r)),
        crate::op::Op::JumpIfNot { r, .. } => !truth_num(machine.nr(r)),
        crate::op::Op::JumpCmpIf { kind, a, b, .. } => {
            cmp_flag(kind, compare_nums(machine.nr(a), machine.nr(b))) != 0.0
        }
        crate::op::Op::JumpCmpIfNot { kind, a, b, .. } => {
            cmp_flag(kind, compare_nums(machine.nr(a), machine.nr(b))) == 0.0
        }
        crate::op::Op::JumpCmpNumAtIf { cmp, .. } => machine.num_at_cmp(cmp),
        crate::op::Op::JumpCmpNumAtIfNot { cmp, .. } => !machine.num_at_cmp(cmp),
        crate::op::Op::JumpContainsIf { hay, needle, .. } => machine.contains_regs(hay, needle),
        crate::op::Op::JumpContainsIfNot { hay, needle, .. } => !machine.contains_regs(hay, needle),
        crate::op::Op::JumpVIf { r, .. } => truth(machine.vref(r)),
        crate::op::Op::JumpVIfNot { r, .. } => !truth(machine.vref(r)),
        _ => false,
    };
    u32::from(taken)
}

// 関数へ入る前の引数代入だけを本体側で行う。関数本体の呼び出しは生成したwasmが行う。
extern "C" fn prepare_call(machine: &mut Machine, pc: u32) -> u32 {
    let Some(&crate::op::Op::Call(index)) = machine.program.code.ops.get(pc as usize) else {
        return 1;
    };
    let program = Arc::clone(&machine.program);
    let Some(inst) = program.code.calls.get(index as usize) else {
        return 1;
    };
    machine.call_moves::<true>(inst);
    0
}

extern "C" fn binary(kind: u32, a: f64, b: f64) -> f64 {
    // 正の32ビット整数同士なら、整数の余りと符号・丸めが一致する。
    if kind == u32::from(BIN_MOD) && a > 0.0 && b > 0.0 {
        let (x, y) = (a as u32, b as u32);
        if a == f64::from(x) && b == f64::from(y) {
            return f64::from(x % y);
        }
    }
    bin_num(kind as u8, a, b)
}

extern "C" fn unary(kind: u32, a: f64) -> f64 {
    un_num(kind as u8, a)
}

extern "C" fn compare(kind: u32, a: f64, b: f64) -> f64 {
    cmp_flag(kind as u8, compare_nums(a, b))
}
