//! 作品ごとの関数と本体の間で、同期呼び出しの間だけ記憶を共有する。

mod encode;
mod locals;

use super::{DrawCommand, Machine, Program, RuntimeError};
use crate::easing::EaseIn;
use crate::op::{Compiled, CostumeSrc, DRAW_ARC, DRAW_HSVA, DRAW_LINE, DRAW_QUEUE, DRAW_SHAPE};
use crate::value::{BIN_MOD, bin_num, cmp_flag, compare_nums, un_num};
use ez_core::Project;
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
    code: Arc<Compiled>,
    run: Option<Function>,
    writes: Vec<u32>,
    bytes: usize,
    fail_next: u32,
}

impl WasmFrame {
    pub async fn compile(project: &Project, program: Arc<Program>) -> Option<Self> {
        let code = program.compile_wasm_code(project)?;
        if !encode::worth(&code) {
            return None;
        }
        Self::compile_unchecked(program, Arc::new(code)).await
    }

    /// 照合テストでは、軽い作品でも生成経路を確かめる。
    pub async fn compile_forced(project: &Project, program: Arc<Program>) -> Option<Self> {
        let code = program.compile_wasm_code(project)?;
        Self::compile_unchecked(program, Arc::new(code)).await
    }

    async fn compile_unchecked(program: Arc<Program>, code: Arc<Compiled>) -> Option<Self> {
        let (bytes, writes) = encode::module(&code, &program.code)?;
        let env = Object::new();
        let imports = Object::new();
        let table: WebAssembly::Table = wasm_bindgen::function_table().dyn_into().ok()?;
        for (name, index) in [
            ("exec", exec as *const () as u32),
            ("binary", binary as *const () as u32),
            ("unary", unary as *const () as u32),
            ("compare", compare as *const () as u32),
            ("exec_many", exec_many as *const () as u32),
            ("ease", ease as *const () as u32),
            ("ease_values", ease_values as *const () as u32),
            ("draw", draw as *const () as u32),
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
            code,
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
            if machine.nreg.len() < usize::from(self.code.nregs) {
                machine.nreg.resize(usize::from(self.code.nregs), 0.0);
            }
            if machine.vreg.len() < usize::from(self.code.vregs) {
                machine
                    .vreg
                    .resize(usize::from(self.code.vregs), crate::value::Cell::num(0.0));
            }
            machine.wasm_code = Some(Arc::clone(&self.code));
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
            machine.wasm_code = None;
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
            let current = if let Some(reg) = machine.num_reg(slot) {
                machine.nreg.get(reg as usize).copied()
            } else {
                machine.nums.get(index).copied()
            };
            let changed = match (current, machine.num_base.get(index).copied()) {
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

fn fail_exec() -> bool {
    let remaining = FAIL_EXEC.with(|flag| flag.get());
    if remaining == 0 {
        return false;
    }
    FAIL_EXEC.with(|flag| flag.set(remaining - 1));
    remaining == 1
}

fn exec_op(
    machine: &mut Machine,
    out: &mut Vec<DrawCommand>,
    pc: u32,
    steps: u32,
) -> Result<u32, ()> {
    let Some(&op) = machine.exec_code().ops.get(pc as usize) else {
        return Err(());
    };
    machine
        .exec::<true>(op, &mut 0, out, pc, steps)
        .map_err(|_| ())
}

extern "C" fn exec(machine: &mut Machine, out: &mut Vec<DrawCommand>, pc: u32) -> u32 {
    if fail_exec() {
        return 1;
    }
    match exec_op(machine, out, pc, machine.steps) {
        Ok(steps) => {
            machine.steps = steps;
            0
        }
        Err(()) => 1,
    }
}

extern "C" fn exec_many(
    machine: &mut Machine,
    out: &mut Vec<DrawCommand>,
    pc: u32,
    count: u32,
) -> u32 {
    let mut steps = machine.steps;
    for offset in 0..count {
        if fail_exec() {
            return 1;
        }
        let Some(at) = pc.checked_add(offset) else {
            return 1;
        };
        match exec_op(machine, out, at, steps) {
            Ok(rest) => steps = rest,
            Err(()) => return 1,
        }
    }
    machine.steps = steps;
    0
}

extern "C" fn ease(machine: &mut Machine, index: u32) -> u32 {
    if fail_exec() {
        return 1;
    }
    let Some(inst) = machine.exec_code().eases.get(index as usize).copied() else {
        return 1;
    };
    machine.exec_ease::<true>(inst);
    0
}

extern "C" fn ease_values(
    machine: &mut Machine,
    index: u32,
    start: f64,
    length: f64,
    from: f64,
    to: f64,
    offset: f64,
    power: f64,
    speed: f64,
) -> u32 {
    let Some(inst) = machine.exec_code().eases.get(index as usize).copied() else {
        return 1;
    };
    if fail_exec() {
        for (reg, value) in [
            (inst.start, start),
            (inst.length, length),
            (inst.from, from),
            (inst.to, to),
            (inst.offset, offset),
            (inst.power, power),
            (inst.speed, speed),
        ] {
            machine.nw(reg, value);
        }
        return 1;
    }
    let input = EaseIn {
        beat: machine.clock.beat,
        start,
        length,
        from,
        to,
        offset,
        power,
        speed,
    };
    machine.exec_ease_input::<true>(inst, input);
    0
}

#[allow(clippy::too_many_arguments)]
extern "C" fn draw(
    machine: &mut Machine,
    out: &mut Vec<DrawCommand>,
    index: u32,
    r0: f64,
    r1: f64,
    r2: f64,
    r3: f64,
    r4: f64,
    r5: f64,
    r6: f64,
    r7: f64,
    r8: f64,
    r9: f64,
    r10: f64,
    r11: f64,
) -> u32 {
    let Some(inst) = machine.exec_code().draws.get(index as usize).copied() else {
        return 1;
    };
    let r = [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11];
    if fail_exec() {
        let len = match inst.op {
            DRAW_QUEUE => 6,
            DRAW_HSVA | DRAW_SHAPE => 10,
            DRAW_LINE => 12,
            DRAW_ARC => 11,
            _ => 0,
        };
        for (reg, value) in inst.r.into_iter().zip(r).take(len) {
            machine.nw(reg, value);
        }
        if let CostumeSrc::Prefix { num, .. } = inst.costume {
            machine.nw(num, r[10]);
        }
        return 1;
    }
    machine.exec_draw_values(inst, out, r);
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
