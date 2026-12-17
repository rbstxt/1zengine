//! 作品ごとの関数と本体の間で、同期呼び出しの間だけ記憶を共有する。

mod encode;
mod locals;

use super::{DrawCommand, Machine, Program, RuntimeError};
use crate::value::{BIN_MOD, bin_num, cmp_flag, compare_nums, un_num};
use js_sys::{Function, Object, Reflect, WebAssembly};
use std::sync::Arc;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// 生成中も同じ Program の Machine で解釈実行できる。
pub struct WasmFrame {
    program: Arc<Program>,
    run: Option<Function>,
    writes: Vec<u32>,
    bytes: usize,
}

impl WasmFrame {
    pub async fn compile(program: Arc<Program>) -> Option<Self> {
        let (bytes, writes) = encode::module(&program.code)?;
        let env = Object::new();
        let imports = Object::new();
        let table: WebAssembly::Table = wasm_bindgen::function_table().dyn_into().ok()?;
        for (name, index) in [
            ("exec", exec as *const () as u32),
            ("binary", binary as *const () as u32),
            ("unary", unary as *const () as u32),
            ("compare", compare as *const () as u32),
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
        })
    }

    pub fn byte_len(&self) -> usize {
        self.bytes
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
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
            // 直接書くスロットは、分岐で書かなかった分も含め次回に戻す。
            for &slot in &self.writes {
                machine.num_stamp[slot as usize] = 1;
            }
            machine.dirty_nums.extend_from_slice(&self.writes);
            let clock = [
                machine.clock.beat,
                machine.clock.seconds,
                machine.clock.section,
                machine.clock.lyric,
            ];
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
            if result.is_ok() {
                return Ok(());
            }
            // 上限に達した場合も、元の命令単位で正確な停止位置を求め直す。
            self.run = None;
        }
        machine.frame(seconds, out)
    }
}

extern "C" fn exec(machine: &mut Machine, out: &mut Vec<DrawCommand>, pc: u32) -> u32 {
    let op = machine.program.code.ops[pc as usize];
    u32::from(machine.exec(op, &mut 0, out).is_err())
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
