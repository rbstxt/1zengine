//! 最適化なしで木をたどる実行器。命令列の結果を照合するための正にする。

use std::collections::{HashMap, HashSet};

use ez_core::builtin::{Builtin, CAMERA_VARS, DefaultValue, shockwave_default_length};
use ez_core::{
    Assign, BinaryOp, Block, BlockId, Clock, DrawCommand, DrawKind, Expr, MathOp, Output, Place,
    Project, Stmt, VarKind,
};
use ez_curve::{BatchOrder, Curve, CurveKind};

use crate::error::RuntimeError;
use crate::geom::{
    bezier_at, clamp_value, direction, distance, f32_finite, hsv_to_rgb, parse_points, rotate_trig,
    shape_kind,
};
use crate::program::{ClockData, ClockNow};
use crate::value::{
    BIN_ADD, BIN_DIV, BIN_MOD, BIN_MUL, BIN_SUB, CMP_EQ, CMP_GT, CMP_LT, Cell, UN_ROUND, bin_num,
    cell_string, cmp_flag, compare, compare_nums, contains, join_cells, letter_unit, list_index,
    num, scratch_cos, scratch_mod, scratch_sin, to_number, truth, un_num, utf16_len,
};

const INIT_STEP_LIMIT: u32 = 200_000_000;
const FRAME_STEP_LIMIT: u32 = 100_000_000;
const SHOCK_RB: u8 = 8;

#[derive(Clone)]
enum VarState {
    Scalar(Cell),
    Array(Vec<Cell>),
    List(Vec<Cell>),
}

#[derive(Clone, Default)]
struct Effects {
    color: f64,
    brightness: f64,
    ghost: f64,
    fisheye: f64,
    whirl: f64,
    pixelate: f64,
    mosaic: f64,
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

struct Frame {
    values: HashMap<String, Cell>,
    params: HashSet<String>,
    returned: bool,
}

impl Frame {
    fn new() -> Self {
        Self {
            values: HashMap::new(),
            params: HashSet::new(),
            returned: false,
        }
    }
}

/// `Project` の木をそのまま実行する。速さのための使い回しはしない。
pub struct Oracle<'a> {
    project: &'a Project,
    global_names: HashMap<String, usize>,
    globals: Vec<VarState>,
    base_globals: Vec<VarState>,
    function_names: HashMap<String, usize>,
    effects: Effects,
    clock_data: ClockData,
    clock: ClockNow,
    costumes: HashMap<String, u32>,
    out: Vec<DrawCommand>,
    steps: u32,
    step_kind: &'static str,
}

impl<'a> Oracle<'a> {
    /// `init` まで実行する。
    pub fn new(project: &'a Project) -> Result<Self, RuntimeError> {
        let mut global_names = HashMap::new();
        let mut globals = Vec::new();
        for var in &project.vars {
            if global_names.contains_key(&var.name) {
                continue;
            }
            global_names.insert(var.name.clone(), globals.len());
            globals.push(match var.kind {
                VarKind::Scalar => VarState::Scalar(Cell::num(0.0)),
                VarKind::Array { len } => VarState::Array(vec![Cell::num(0.0); len]),
                VarKind::List => VarState::List(Vec::new()),
            });
        }
        for &(name, value) in CAMERA_VARS {
            if let Some(&index) = global_names.get(name) {
                if matches!(globals[index], VarState::Scalar(_)) {
                    globals[index] = VarState::Scalar(Cell::num(value));
                }
            } else {
                global_names.insert(name.to_owned(), globals.len());
                globals.push(VarState::Scalar(Cell::num(value)));
            }
        }
        let function_names = project
            .functions
            .iter()
            .enumerate()
            .map(|(index, func)| (func.name.clone(), index))
            .collect();
        let mut costumes = HashMap::new();
        for (index, costume) in project.costumes.iter().enumerate() {
            costumes.entry(costume.name.clone()).or_insert(index as u32);
        }
        let mut oracle = Self {
            project,
            global_names,
            base_globals: globals.clone(),
            globals,
            function_names,
            effects: Effects::default(),
            clock_data: ClockData::from_timeline(&project.timeline),
            clock: ClockNow {
                beat: 0.0,
                seconds: 0.0,
                section: 0.0,
                lyric: 0.0,
            },
            costumes,
            out: Vec::new(),
            steps: INIT_STEP_LIMIT,
            step_kind: "initialization",
        };
        let init: &'a [Block] = &project.init;
        oracle.exec_blocks(init, &mut Frame::new())?;
        oracle.base_globals = oracle.globals.clone();
        Ok(oracle)
    }

    /// `init` の直後へ戻してから `frame` を実行する。
    pub fn frame(&mut self, seconds: f64, out: &mut Vec<DrawCommand>) -> Result<(), RuntimeError> {
        self.globals = self.base_globals.clone();
        self.effects = Effects::default();
        self.clock = self.clock_data.at(seconds);
        self.steps = FRAME_STEP_LIMIT;
        self.step_kind = "frame";
        self.out.clear();
        let frame_blocks: &'a [Block] = &self.project.frame;
        self.exec_blocks(frame_blocks, &mut Frame::new())?;
        out.append(&mut self.out);
        Ok(())
    }

    /// 直前のフレーム（まだ無ければ `init` の直後）の値。添字は 1 から。
    pub fn value(&self, name: &str, index: Option<usize>) -> Option<crate::Value> {
        let index_in_state = *self.global_names.get(name)?;
        match &self.globals[index_in_state] {
            VarState::Scalar(cell) => {
                if index.is_some() {
                    None
                } else {
                    Some(cell.to_value())
                }
            }
            VarState::Array(items) | VarState::List(items) => {
                let index = index?;
                items.get(index.checked_sub(1)?).map(Cell::to_value)
            }
        }
    }

    fn error(&self, block: Option<BlockId>) -> RuntimeError {
        RuntimeError {
            block,
            message: format!("Too many {} executions", self.step_kind),
        }
    }

    fn step(&mut self, block: BlockId) -> Result<(), RuntimeError> {
        if self.steps == 0 {
            return Err(self.error(Some(block)));
        }
        self.steps -= 1;
        Ok(())
    }

    fn exec_blocks(&mut self, blocks: &[Block], frame: &mut Frame) -> Result<(), RuntimeError> {
        for block in blocks {
            if frame.returned {
                break;
            }
            self.step(block.id)?;
            self.exec_stmt(block, frame)?;
        }
        Ok(())
    }

    fn exec_stmt(&mut self, block: &Block, frame: &mut Frame) -> Result<(), RuntimeError> {
        match &block.stmt {
            Stmt::Assign { to, how, value } => {
                let value = self.eval_expr(value, frame)?;
                self.write_place(to, *how, value, frame)?;
            }
            Stmt::Push { list, value } => {
                let value = self.eval_expr(value, frame)?;
                if let Some(index) = self.global_names.get(list).copied()
                    && let VarState::List(items) = &mut self.globals[index]
                {
                    items.push(value);
                }
            }
            Stmt::Clear { list } => {
                if let Some(index) = self.global_names.get(list).copied()
                    && let VarState::List(items) = &mut self.globals[index]
                {
                    items.clear();
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                if truth(&self.eval_expr(cond, frame)?) {
                    self.exec_blocks(then, frame)?;
                } else {
                    self.exec_blocks(otherwise, frame)?;
                }
            }
            Stmt::Repeat { times, body } => {
                let times = self.eval_expr(times, frame)?;
                let limit = un_num(UN_ROUND, to_number(&times));
                let mut counter = -1.0;
                loop {
                    self.step(block.id)?;
                    counter = bin_num(BIN_ADD, counter, 1.0);
                    if compare_nums(counter, limit) >= 0 {
                        break;
                    }
                    self.exec_blocks(body, frame)?;
                    if frame.returned {
                        break;
                    }
                }
            }
            Stmt::RepeatUntil { cond, body } => loop {
                self.step(block.id)?;
                if truth(&self.eval_expr(cond, frame)?) {
                    break;
                }
                self.exec_blocks(body, frame)?;
                if frame.returned {
                    break;
                }
            },
            Stmt::Call {
                function,
                args,
                outputs,
            } => self.exec_call(function, args, outputs, frame)?,
            Stmt::Builtin {
                builtin,
                args,
                outputs,
            } => self.exec_builtin(block.id, *builtin, args, outputs, frame)?,
            Stmt::Return => frame.returned = true,
            Stmt::Comment { .. } => {}
        }
        Ok(())
    }

    fn exec_call(
        &mut self,
        name: &str,
        args: &[Expr],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let Some(index) = self.function_names.get(name).copied() else {
            return Ok(());
        };
        let project: &'a Project = self.project;
        let func = &project.functions[index];
        let mut values = Vec::new();
        for arg in args {
            values.push(self.eval_expr(arg, frame)?);
        }
        let mut callee = Frame::new();
        for (param, value) in func.params.iter().zip(values) {
            callee.params.insert(param.clone());
            callee.values.insert(param.clone(), value);
        }
        for name in func.outputs.iter().chain(&func.locals) {
            callee.values.insert(name.clone(), Cell::num(0.0));
        }
        self.exec_blocks(&func.body, &mut callee)?;
        for (output, name) in outputs.iter().zip(&func.outputs) {
            if let Some(value) = callee.values.get(name).cloned() {
                self.write_place(&output.to, output.how, value, frame)?;
            }
        }
        Ok(())
    }

    fn eval_expr(&mut self, expr: &Expr, frame: &mut Frame) -> Result<Cell, RuntimeError> {
        Ok(match expr {
            Expr::Num { value } => Cell::Num(*value),
            Expr::Text { value } => Cell::text(value),
            Expr::Bool { value } => Cell::Bool(*value),
            Expr::Read { place } => self.read_place(place, frame)?,
            Expr::Arg { name } => frame
                .values
                .get(name)
                .cloned()
                .unwrap_or_else(|| Cell::num(0.0)),
            Expr::Clock { clock } => Cell::Num(match clock {
                Clock::Beat => self.clock.beat,
                Clock::Seconds => self.clock.seconds,
                Clock::Section => self.clock.section,
                Clock::Lyric => self.clock.lyric,
            }),
            Expr::Binary { kind, a, b } => self.eval_binary(*kind, a, b, frame)?,
            Expr::Not { a } => Cell::Bool(!truth(&self.eval_expr(a, frame)?)),
            Expr::Math { kind, a } => {
                let value = to_number(&self.eval_expr(a, frame)?);
                Cell::Num(un_num(math_kind(*kind), value))
            }
            Expr::Length { a } => {
                let value = self.eval_expr(a, frame)?;
                Cell::Num(utf16_len(cell_string(&value).as_ref()))
            }
            Expr::ListLength { list } => {
                let len = self
                    .global_names
                    .get(list)
                    .and_then(|index| match &self.globals[*index] {
                        VarState::List(items) => Some(items.len()),
                        _ => None,
                    })
                    .unwrap_or(0);
                Cell::Num(len as f64)
            }
        })
    }

    fn eval_binary(
        &mut self,
        kind: BinaryOp,
        a: &Expr,
        b: &Expr,
        frame: &mut Frame,
    ) -> Result<Cell, RuntimeError> {
        Ok(match kind {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                let a = to_number(&self.eval_expr(a, frame)?);
                let b = to_number(&self.eval_expr(b, frame)?);
                let kind = match kind {
                    BinaryOp::Add => BIN_ADD,
                    BinaryOp::Sub => BIN_SUB,
                    BinaryOp::Mul => BIN_MUL,
                    BinaryOp::Div => BIN_DIV,
                    BinaryOp::Mod => BIN_MOD,
                    _ => unreachable!(),
                };
                Cell::Num(bin_num(kind, a, b))
            }
            BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Eq => {
                let a = self.eval_expr(a, frame)?;
                let b = self.eval_expr(b, frame)?;
                let order = compare(&a, &b);
                let kind = match kind {
                    BinaryOp::Lt => CMP_LT,
                    BinaryOp::Gt => CMP_GT,
                    _ => CMP_EQ,
                };
                Cell::Bool(cmp_flag(kind, order) != 0.0)
            }
            BinaryOp::And => {
                if !truth(&self.eval_expr(a, frame)?) {
                    Cell::Bool(false)
                } else {
                    Cell::Bool(truth(&self.eval_expr(b, frame)?))
                }
            }
            BinaryOp::Or => {
                if truth(&self.eval_expr(a, frame)?) {
                    Cell::Bool(true)
                } else {
                    Cell::Bool(truth(&self.eval_expr(b, frame)?))
                }
            }
            BinaryOp::Join => {
                let a = self.eval_expr(a, frame)?;
                let b = self.eval_expr(b, frame)?;
                join_cells(&a, &b)
            }
            BinaryOp::Contains => {
                let a = self.eval_expr(a, frame)?;
                let b = self.eval_expr(b, frame)?;
                Cell::Bool(contains(cell_string(&a).as_ref(), cell_string(&b).as_ref()))
            }
            BinaryOp::LetterOf => {
                let index = to_number(&self.eval_expr(a, frame)?);
                let text = self.eval_expr(b, frame)?;
                let unit = letter_unit(index, cell_string(&text).as_ref());
                match unit {
                    Some(unit) => Cell::Text(String::from_utf16_lossy(&[unit]).into()),
                    None => Cell::text(""),
                }
            }
        })
    }

    fn read_place(&mut self, place: &Place, frame: &mut Frame) -> Result<Cell, RuntimeError> {
        if place.index.is_none()
            && !frame.params.contains(&place.var)
            && let Some(value) = frame.values.get(&place.var)
        {
            return Ok(value.clone());
        }
        let Some(&index) = self.global_names.get(&place.var) else {
            return Ok(Cell::num(0.0));
        };
        let len = match &self.globals[index] {
            VarState::Scalar(value) => return Ok(value.clone()),
            VarState::Array(items) | VarState::List(items) => items.len(),
        };
        let Some(index_expr) = &place.index else {
            return Ok(Cell::text(""));
        };
        let raw = to_number(&self.eval_expr(index_expr, frame)?);
        let Some(at) = list_index(raw, len) else {
            return Ok(Cell::text(""));
        };
        let value = match &self.globals[index] {
            VarState::Array(items) | VarState::List(items) => {
                items.get(at).cloned().unwrap_or_else(|| Cell::text(""))
            }
            VarState::Scalar(value) => value.clone(),
        };
        Ok(value)
    }

    fn write_place(
        &mut self,
        place: &Place,
        how: Assign,
        value: Cell,
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        if place.index.is_none()
            && !frame.params.contains(&place.var)
            && frame.values.contains_key(&place.var)
        {
            let old = frame
                .values
                .get(&place.var)
                .cloned()
                .unwrap_or_else(|| Cell::num(0.0));
            frame
                .values
                .insert(place.var.clone(), assign_cell(old, how, value));
            return Ok(());
        }
        let Some(&global) = self.global_names.get(&place.var) else {
            return Ok(());
        };
        if matches!(&self.globals[global], VarState::Scalar(_)) {
            if let VarState::Scalar(old) = &mut self.globals[global] {
                let next = assign_cell(old.clone(), how, value);
                *old = next;
            }
            return Ok(());
        }
        let len = match &self.globals[global] {
            VarState::Array(items) | VarState::List(items) => items.len(),
            VarState::Scalar(_) => unreachable!(),
        };
        let Some(index_expr) = &place.index else {
            return Ok(());
        };
        let raw = to_number(&self.eval_expr(index_expr, frame)?);
        let Some(at) = list_index(raw, len) else {
            return Ok(());
        };
        if let VarState::Array(items) | VarState::List(items) = &mut self.globals[global]
            && let Some(old) = items.get(at).cloned()
        {
            items[at] = assign_cell(old, how, value);
        }
        Ok(())
    }

    fn exec_builtin(
        &mut self,
        block: BlockId,
        builtin: Builtin,
        args: &[Option<Expr>],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        match builtin {
            Builtin::Easing => self.builtin_ease(args, outputs, frame),
            Builtin::BatchEasing => self.builtin_batch(args, outputs, frame),
            Builtin::Queue => self.draw_costume(block, builtin, args, frame),
            Builtin::HsvaQueue => self.draw_costume(block, builtin, args, frame),
            Builtin::Effect | Builtin::Cbg => self.builtin_effect(builtin, args, frame),
            Builtin::Line => self.draw_line(block, args, frame),
            Builtin::Arc => self.draw_arc(block, args, frame),
            Builtin::Shape => self.draw_shape(block, args, frame),
            Builtin::Shockwave => self.draw_shock(block, args, frame),
            Builtin::Rotate => self.builtin_rotate(args, outputs, frame),
            Builtin::Distance => self.builtin_one(builtin, args, outputs, frame),
            Builtin::Direction => self.builtin_one(builtin, args, outputs, frame),
            Builtin::Clamp => self.builtin_one(builtin, args, outputs, frame),
            Builtin::Bezier => self.builtin_bezier(args, outputs, frame),
        }
    }

    fn arg(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        name: &str,
        frame: &mut Frame,
    ) -> Result<Cell, RuntimeError> {
        let Some(index) = builtin.param_index(name) else {
            return Ok(Cell::num(0.0));
        };
        if let Some(Some(expr)) = args.get(index) {
            return self.eval_expr(expr, frame);
        }
        if builtin == Builtin::Shockwave && name == "length" {
            return Ok(Cell::Num(shockwave_default_length(
                self.project.timeline.bpm,
            )));
        }
        Ok(match builtin.params()[index].default {
            DefaultValue::Num(value) => Cell::Num(value),
            DefaultValue::Text(value) => Cell::text(value),
            DefaultValue::Flag(value) => Cell::Bool(value),
        })
    }

    fn num_arg(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        name: &str,
        frame: &mut Frame,
    ) -> Result<f64, RuntimeError> {
        Ok(num(to_number(&self.arg(builtin, args, name, frame)?)))
    }

    fn flag_arg(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        name: &str,
        frame: &mut Frame,
    ) -> Result<bool, RuntimeError> {
        Ok(truth(&self.arg(builtin, args, name, frame)?))
    }

    fn write_output(
        &mut self,
        output: Option<&Output>,
        value: f64,
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let Some(output) = output else {
            return Ok(());
        };
        self.write_place(&output.to, output.how, Cell::Num(value), frame)
    }

    fn write_output_pair(
        &mut self,
        outputs: &[Output],
        x: f64,
        y: f64,
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        self.write_output(outputs.first(), x, frame)?;
        self.write_output(outputs.get(1), y, frame)
    }

    fn builtin_ease(
        &mut self,
        args: &[Option<Expr>],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let kind_cell = self.arg(Builtin::Easing, args, "kind", frame)?;
        let Some(kind) = CurveKind::from_name(cell_string(&kind_cell).as_ref()) else {
            if let Some(output) = outputs.first() {
                self.write_place(&output.to, output.how, Cell::Num(0.0), frame)?;
            }
            return Ok(());
        };
        let offset = self.num_arg(Builtin::Easing, args, "offset", frame)?;
        let mut curve = self.curve(Builtin::Easing, args, offset, frame)?;
        curve.kind = kind;
        let (value, inn, outn) = if kind == CurveKind::InOut {
            let (inn, outn) = curve.in_out_parts(self.clock.beat);
            (inn + outn, inn, outn)
        } else {
            let value = curve.value(self.clock.beat);
            (value, value, 0.0)
        };
        let Some(output) = outputs.first() else {
            return Ok(());
        };
        if output.how == Assign::Mul && kind == CurveKind::InOut {
            let current = to_number(&self.read_place(&output.to, frame)?);
            let value = num(current) * num(inn) + num(outn);
            self.write_place(&output.to, Assign::Set, Cell::Num(value), frame)
        } else {
            self.write_place(&output.to, output.how, Cell::Num(value), frame)
        }
    }

    fn curve(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        offset: f64,
        frame: &mut Frame,
    ) -> Result<Curve, RuntimeError> {
        Ok(Curve {
            kind: CurveKind::InOut,
            start: self.num_arg(builtin, args, "start", frame)?,
            length: self.num_arg(builtin, args, "length", frame)?,
            from: self.num_arg(builtin, args, "from", frame)?,
            to: self.num_arg(builtin, args, "to", frame)?,
            offset,
            power: self.num_arg(builtin, args, "power", frame)?,
            speed: self.num_arg(builtin, args, "speed", frame)?,
        })
    }

    fn builtin_batch(
        &mut self,
        args: &[Option<Expr>],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let Some(output) = outputs.first() else {
            return Ok(());
        };
        let count = self.num_arg(Builtin::BatchEasing, args, "count", frame)?;
        let count = un_num(UN_ROUND, count);
        let kind_cell = self.arg(Builtin::BatchEasing, args, "kind", frame)?;
        let Some(kind) = CurveKind::from_name(cell_string(&kind_cell).as_ref()) else {
            return Ok(());
        };
        let order_cell = self.arg(Builtin::BatchEasing, args, "order", frame)?;
        let Some(order) = BatchOrder::from_name(cell_string(&order_cell).as_ref()) else {
            return Ok(());
        };
        let start = if let Some(index) = &output.to.index {
            to_number(&self.eval_expr(index, frame)?).floor()
        } else {
            1.0
        };
        let len = self.indexed_len(&output.to, frame);
        let count = count.min(len as f64);
        let base_offset = self.num_arg(Builtin::BatchEasing, args, "offset", frame)?;
        let step = self.num_arg(Builtin::BatchEasing, args, "offset_step", frame)?;
        let offset_power = self.num_arg(Builtin::BatchEasing, args, "offset_power", frame)?;
        let base_curve = self.curve(Builtin::BatchEasing, args, base_offset, frame)?;
        let mut n = 0.0;
        while n < count {
            self.step(BlockId(0))?;
            let offset = batch_offset(order, n, count, base_offset, step, offset_power);
            let mut curve = base_curve;
            curve.offset = offset;
            curve.kind = kind;
            let (value, inn, outn) = if kind == CurveKind::InOut {
                let (inn, outn) = curve.in_out_parts(self.clock.beat);
                (inn + outn, inn, outn)
            } else {
                let value = curve.value(self.clock.beat);
                (value, value, 0.0)
            };
            self.write_indexed(
                &output.to,
                start + n,
                output.how,
                kind,
                (value, inn, outn),
                frame,
            )?;
            n += 1.0;
        }
        Ok(())
    }

    fn indexed_len(&self, place: &Place, frame: &Frame) -> usize {
        if frame.values.contains_key(&place.var) {
            return 0;
        }
        let Some(&index) = self.global_names.get(&place.var) else {
            return 0;
        };
        match &self.globals[index] {
            VarState::Array(items) | VarState::List(items) => items.len(),
            VarState::Scalar(_) => 0,
        }
    }

    fn write_indexed(
        &mut self,
        place: &Place,
        raw: f64,
        how: Assign,
        kind: CurveKind,
        values: (f64, f64, f64),
        _frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let Some(&global) = self.global_names.get(&place.var) else {
            return Ok(());
        };
        let len = match &self.globals[global] {
            VarState::Array(items) | VarState::List(items) => items.len(),
            VarState::Scalar(_) => 0,
        };
        let Some(at) = list_index(raw, len) else {
            return Ok(());
        };
        let old = match &self.globals[global] {
            VarState::Array(items) | VarState::List(items) => {
                items.get(at).cloned().unwrap_or_else(|| Cell::num(0.0))
            }
            VarState::Scalar(_) => Cell::num(0.0),
        };
        let (value, inn, outn) = values;
        let next = if how == Assign::Mul && kind == CurveKind::InOut {
            Cell::Num(num(to_number(&old)) * num(inn) + num(outn))
        } else {
            assign_cell(old, how, Cell::Num(value))
        };
        match &mut self.globals[global] {
            VarState::Array(items) | VarState::List(items) => {
                if let Some(slot) = items.get_mut(at) {
                    *slot = next;
                }
            }
            VarState::Scalar(_) => {}
        }
        Ok(())
    }

    fn builtin_rotate(
        &mut self,
        args: &[Option<Expr>],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let x = self.num_arg(Builtin::Rotate, args, "x", frame)?;
        let y = self.num_arg(Builtin::Rotate, args, "y", frame)?;
        let angle = self.num_arg(Builtin::Rotate, args, "angle", frame)?;
        let scale = self.num_arg(Builtin::Rotate, args, "scale", frame)?;
        let (x, y) = rotate_trig(x, y, scratch_cos(angle), scratch_sin(angle), scale);
        self.write_output_pair(outputs, x, y, frame)
    }

    fn builtin_one(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let value = match builtin {
            Builtin::Distance | Builtin::Direction => {
                let x1 = self.num_arg(builtin, args, "x1", frame)?;
                let y1 = self.num_arg(builtin, args, "y1", frame)?;
                let x2 = self.num_arg(builtin, args, "x2", frame)?;
                let y2 = self.num_arg(builtin, args, "y2", frame)?;
                if builtin == Builtin::Distance {
                    distance(x1, y1, x2, y2)
                } else {
                    direction(x1, y1, x2, y2)
                }
            }
            Builtin::Clamp => {
                let value = self.num_arg(builtin, args, "value", frame)?;
                let min = self.num_arg(builtin, args, "min", frame)?;
                let max = self.num_arg(builtin, args, "max", frame)?;
                clamp_value(value, min, max)
            }
            _ => return Ok(()),
        };
        self.write_output(outputs.first(), value, frame)
    }

    fn builtin_bezier(
        &mut self,
        args: &[Option<Expr>],
        outputs: &[Output],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let points = self.arg(Builtin::Bezier, args, "points", frame)?;
        let t = self.num_arg(Builtin::Bezier, args, "t", frame)?;
        let segments = parse_points(cell_string(&points).as_ref());
        let (x, y) = bezier_at(&segments, t);
        self.write_output_pair(outputs, x, y, frame)
    }

    fn builtin_effect(
        &mut self,
        builtin: Builtin,
        args: &[Option<Expr>],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        self.effects.color = self.num_arg(builtin, args, "color", frame)?;
        self.effects.brightness = self.num_arg(builtin, args, "brightness", frame)?;
        self.effects.ghost = self.num_arg(builtin, args, "ghost", frame)?;
        if builtin == Builtin::Effect {
            self.effects.fisheye = self.num_arg(builtin, args, "fisheye", frame)?;
            self.effects.whirl = self.num_arg(builtin, args, "whirl", frame)?;
            self.effects.pixelate = self.num_arg(builtin, args, "pixelate", frame)?;
            self.effects.mosaic = self.num_arg(builtin, args, "mosaic", frame)?;
        }
        Ok(())
    }

    fn costume_index(&self, name: &Cell) -> Option<u32> {
        self.costumes.get(cell_string(name).as_ref()).copied()
    }

    fn global_num(&self, name: &str) -> f64 {
        let Some(&index) = self.global_names.get(name) else {
            return 0.0;
        };
        match &self.globals[index] {
            VarState::Scalar(value) => num(to_number(value)),
            _ => 0.0,
        }
    }

    fn hue(&self) -> f64 {
        self.global_num("hue")
    }

    fn cam(&self) -> Cam {
        let x = self.global_num("camera.x");
        let y = self.global_num("camera.y");
        let zoom = self.global_num("camera.zoom");
        let direction = self.global_num("camera.direction");
        let sx = self.global_num("shake.x");
        let sy = self.global_num("shake.y");
        let szoom = self.global_num("shake.zoom");
        let sdir = self.global_num("shake.direction");
        Cam {
            x,
            y,
            zoom,
            direction,
            sx,
            sy,
            szoom,
            sdir,
            cos: scratch_cos(direction),
            sin: scratch_sin(direction),
            scos: scratch_cos(sdir),
            ssin: scratch_sin(sdir),
        }
    }

    fn map_xy(&self, x: f64, y: f64, no_camera: bool) -> (f64, f64, f64) {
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

    fn rgba(&self, h: f64, s: f64, v: f64, a: f64) -> Option<[f64; 4]> {
        let rgb = hsv_to_rgb((num(h) + self.hue()) * 3.6, num(s) / 100.0, num(v) / 100.0);
        let alpha = (100.0 - num(a)) / 100.0;
        if !rgb[0].is_finite() || !rgb[1].is_finite() || !rgb[2].is_finite() || !alpha.is_finite() {
            return None;
        }
        Some([rgb[0], rgb[1], rgb[2], alpha])
    }

    fn push_draw(&self, out: &mut Vec<DrawCommand>, paint: Paint) {
        let Some(a) = pack4(paint.a) else { return };
        let Some(b) = pack4(paint.b) else { return };
        let Some(c) = pack4(paint.c) else { return };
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

    fn draw_costume(
        &mut self,
        block: BlockId,
        builtin: Builtin,
        args: &[Option<Expr>],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let x = self.num_arg(builtin, args, "x", frame)?;
        let y = self.num_arg(builtin, args, "y", frame)?;
        let direction0 = self.num_arg(builtin, args, "direction", frame)?;
        let size0 = self.num_arg(builtin, args, "size", frame)?;
        let costume_name = self.arg(builtin, args, "costume", frame)?;
        let Some(costume) = self.costume_index(&costume_name) else {
            return Ok(());
        };
        let no_camera = self.flag_arg(builtin, args, "no_camera", frame)?;
        let (x, y, scale) = self.map_xy(x, y, no_camera);
        let size = num(size0) * scale;
        let mut direction = num(direction0);
        if !no_camera {
            let cam = self.cam();
            direction += cam.direction + cam.sdir;
        }
        if size == 0.0 {
            return Ok(());
        }
        let hsva = builtin == Builtin::HsvaQueue;
        let (_, b, c) = if hsva {
            let no_hue = self.flag_arg(builtin, args, "no_hue", frame)?;
            let hue = if no_hue { 0.0 } else { self.hue() };
            let rgb = hsv_to_rgb(
                (self.num_arg(builtin, args, "h", frame)? + hue) * 3.6,
                self.num_arg(builtin, args, "s", frame)? / 100.0,
                self.num_arg(builtin, args, "v", frame)? / 100.0,
            );
            let alpha = (100.0 - self.num_arg(builtin, args, "a", frame)?) / 100.0;
            (rgb, [0.0, 0.0, 0.0, 0.0], [rgb[0], rgb[1], rgb[2], alpha])
        } else {
            let no_color = self.flag_arg(builtin, args, "no_color", frame)?;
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
        let mut out = Vec::new();
        self.push_draw(
            &mut out,
            Paint {
                block: block.0,
                kind,
                costume,
                a: [x, y, size, direction],
                b,
                c,
            },
        );
        self.out.extend(out);
        Ok(())
    }

    fn draw_line(
        &mut self,
        block: BlockId,
        args: &[Option<Expr>],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let builtin = Builtin::Line;
        let width0 = self.num_arg(builtin, args, "width", frame)?;
        if width0 <= 0.0 {
            return Ok(());
        }
        let raw_x1 = self.num_arg(builtin, args, "x1", frame)?;
        let raw_y1 = self.num_arg(builtin, args, "y1", frame)?;
        let raw_x2 = self.num_arg(builtin, args, "x2", frame)?;
        let raw_y2 = self.num_arg(builtin, args, "y2", frame)?;
        let no_camera = self.flag_arg(builtin, args, "no_camera", frame)?;
        let (x1, y1, scale) = self.map_xy(raw_x1, raw_y1, no_camera);
        let (x2, y2, _) = self.map_xy(raw_x2, raw_y2, no_camera);
        let len = distance(raw_x1, raw_y1, raw_x2, raw_y2);
        if len == 0.0 {
            return Ok(());
        }
        let width = width0 * scale;
        let weighted = self.flag_arg(builtin, args, "weighted", frame)?;
        let shadow = self.flag_arg(builtin, args, "shadow", frame)?;
        let h = self.num_arg(builtin, args, "h", frame)?;
        let s = self.num_arg(builtin, args, "s", frame)?;
        let v = self.num_arg(builtin, args, "v", frame)?;
        let a = self.num_arg(builtin, args, "a", frame)?;
        let mut out = Vec::new();
        if weighted {
            let Some(color) = self.rgba(h, s, v, a) else {
                return Ok(());
            };
            let open = crate::value::scratch_atan_deg(width0 / len);
            let radius = width0.hypot(len) / 2.0 * scale;
            let mut dir = crate::value::scratch_atan_deg((raw_x2 - raw_x1) / (raw_y2 - raw_y1));
            if raw_y1 > raw_y2 {
                dir += 180.0;
            }
            if !no_camera {
                let cam = self.cam();
                dir += cam.direction + cam.sdir;
            }
            self.push_arc(
                &mut out,
                block.0,
                [x1, y1, 0.0, radius],
                [dir - open, dir + open, 0.0, 0.0],
                color,
            );
            self.push_arc(
                &mut out,
                block.0,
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
                &mut out,
                Paint {
                    block: block.0,
                    kind: DrawKind::SoftLine,
                    costume: 0,
                    a: [x1, y1, x2, y2],
                    b: [(width0 + 5.0) * scale, 0.0, 0.0, 0.0],
                    c: [0.0, 0.0, 0.0, (100.0 - ghost) / 100.0],
                },
            );
        } else {
            let Some(color) = self.rgba(h, s, v, a) else {
                return Ok(());
            };
            self.push_draw(
                &mut out,
                Paint {
                    block: block.0,
                    kind: DrawKind::Line,
                    costume: 0,
                    a: [x1, y1, x2, y2],
                    b: [width, 0.0, 0.0, 0.0],
                    c: color,
                },
            );
        }
        self.out.extend(out);
        Ok(())
    }

    fn draw_arc(
        &mut self,
        block: BlockId,
        args: &[Option<Expr>],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let builtin = Builtin::Arc;
        let x0 = self.num_arg(builtin, args, "x", frame)?;
        let y0 = self.num_arg(builtin, args, "y", frame)?;
        let no_camera = self.flag_arg(builtin, args, "no_camera", frame)?;
        let (x, y, scale) = self.map_xy(x0, y0, no_camera);
        let inner0 = self.num_arg(builtin, args, "inner", frame)?;
        let outer0 = self.num_arg(builtin, args, "outer", frame)?;
        let (inner, outer) = nonneg_pair(inner0, outer0);
        let inner = inner / 2.0 * scale;
        let outer = outer / 2.0 * scale;
        if inner == outer {
            return Ok(());
        }
        let start0 = self.num_arg(builtin, args, "start_angle", frame)?;
        let end0 = self.num_arg(builtin, args, "end_angle", frame)?;
        let (mut start, mut end) = ordered(start0, end0);
        if end - start > 360.0 {
            start = 0.0;
            end = 360.0;
        }
        if !no_camera {
            let cam = self.cam();
            start += cam.direction + cam.sdir;
            end += cam.direction + cam.sdir;
        }
        let h = self.num_arg(builtin, args, "h", frame)?;
        let sat = self.num_arg(builtin, args, "s", frame)?;
        let val = self.num_arg(builtin, args, "v", frame)?;
        let alpha = self.num_arg(builtin, args, "a", frame)?;
        let Some(color) = self.rgba(h, sat, val, alpha) else {
            return Ok(());
        };
        let mut out = Vec::new();
        self.push_arc(
            &mut out,
            block.0,
            [x, y, inner, outer],
            [start, end, 0.0, 0.0],
            color,
        );
        self.out.extend(out);
        Ok(())
    }

    fn draw_shape(
        &mut self,
        block: BlockId,
        args: &[Option<Expr>],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let builtin = Builtin::Shape;
        let shape = self.arg(builtin, args, "shape", frame)?;
        let Some(kind) = shape_kind(cell_string(&shape).as_ref()) else {
            return Ok(());
        };
        let x0 = self.num_arg(builtin, args, "x", frame)?;
        let y0 = self.num_arg(builtin, args, "y", frame)?;
        let no_camera = self.flag_arg(builtin, args, "no_camera", frame)?;
        let (x, y, scale) = self.map_xy(x0, y0, no_camera);
        let inner0 = self.num_arg(builtin, args, "inner", frame)?;
        let outer0 = self.num_arg(builtin, args, "outer", frame)?;
        let (inner, outer) = nonneg_pair(inner0, outer0);
        let inner = inner / 2.0 * scale;
        let outer = outer / 2.0 * scale;
        if inner == outer {
            return Ok(());
        }
        let mut direction = self.num_arg(builtin, args, "direction", frame)?;
        if !no_camera {
            let cam = self.cam();
            direction += cam.direction + cam.sdir;
        }
        let h = self.num_arg(builtin, args, "h", frame)?;
        let sat = self.num_arg(builtin, args, "s", frame)?;
        let val = self.num_arg(builtin, args, "v", frame)?;
        let alpha = self.num_arg(builtin, args, "a", frame)?;
        let Some(color) = self.rgba(h, sat, val, alpha) else {
            return Ok(());
        };
        let mut out = Vec::new();
        self.push_draw(
            &mut out,
            Paint {
                block: block.0,
                kind: DrawKind::Shape,
                costume: 0,
                a: [x, y, inner, outer],
                b: [direction, f64::from(kind), 0.0, 0.0],
                c: color,
            },
        );
        self.out.extend(out);
        Ok(())
    }

    fn draw_shock(
        &mut self,
        block: BlockId,
        args: &[Option<Expr>],
        frame: &mut Frame,
    ) -> Result<(), RuntimeError> {
        let builtin = Builtin::Shockwave;
        let shape_cell = self.arg(builtin, args, "shape", frame)?;
        let Some(shape) = crate::easing::shock_code(cell_string(&shape_cell).as_ref()) else {
            return Ok(());
        };
        let start = self.num_arg(builtin, args, "start", frame)?;
        let length = self.num_arg(builtin, args, "length", frame)?;
        let beat = self.clock.beat;
        if !(start < beat && beat < start + length) {
            return Ok(());
        }
        let t = (beat - start) / length;
        let size = self.num_arg(builtin, args, "size", frame)?;
        let grown = crate::easing::unit_out(t, 5.0);
        let outer = size * grown;
        let inner = if shape == SHOCK_RB {
            outer * (1.0 - (1.0 - t.sqrt()).powi(2))
        } else {
            size * crate::easing::unit_out(t, 3.6) * grown
        };
        let inner_angle = if shape == SHOCK_RB {
            -30.0 * (1.0 - t.sqrt())
        } else {
            0.0
        };
        let raw_x = self.num_arg(builtin, args, "x", frame)?;
        let raw_y = self.num_arg(builtin, args, "y", frame)?;
        let no_camera = self.flag_arg(builtin, args, "no_camera", frame)?;
        let (base_x, base_y, scale) = self.map_xy(raw_x, raw_y, no_camera);
        let mut direction = self.num_arg(builtin, args, "direction", frame)?;
        if !no_camera {
            let cam = self.cam();
            direction += cam.direction + cam.sdir;
        }
        let grid = self.num_arg(builtin, args, "grid", frame)?;
        let period = if grid == 0.0 {
            0.0
        } else {
            size * grid / 100.0 * scale
        };
        let stroke = self.num_arg(builtin, args, "stroke_width", frame)?;
        let h = self.num_arg(builtin, args, "h", frame)?;
        let sat = self.num_arg(builtin, args, "s", frame)?;
        let val = self.num_arg(builtin, args, "v", frame)?;
        let alpha = self.num_arg(builtin, args, "a", frame)?;
        let Some(body) = self.rgba(h, sat, val, alpha) else {
            return Ok(());
        };
        let base = ShockRing {
            block: block.0,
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
        let mut out = Vec::new();
        if !self.flag_arg(builtin, args, "no_shadow", frame)? {
            let (shadow_x, shadow_y, _) = self.map_xy(raw_x + 5.0, raw_y - 5.0, no_camera);
            self.paint_shock(
                &mut out,
                ShockRing {
                    x: shadow_x,
                    y: shadow_y,
                    color: [0.0, 0.0, 0.0, 0.1],
                    ..base
                },
            );
        }
        if stroke > 0.0 {
            let edge_h = self.num_arg(builtin, args, "stroke_h", frame)?;
            let edge_s = self.num_arg(builtin, args, "stroke_s", frame)?;
            let edge_v = self.num_arg(builtin, args, "stroke_v", frame)?;
            let edge_a = self.num_arg(builtin, args, "stroke_a", frame)?;
            let edge = self.rgba(edge_h, edge_s, edge_v, edge_a);
            if let Some(edge) = edge {
                self.paint_shock(
                    &mut out,
                    ShockRing {
                        color: edge,
                        ..base
                    },
                );
            }
        }
        let fill_inner = inner + stroke.max(0.0);
        let fill_outer = outer - stroke.max(0.0);
        if fill_inner < fill_outer {
            self.paint_shock(
                &mut out,
                ShockRing {
                    inner_d: fill_inner,
                    outer_d: fill_outer,
                    color: body,
                    ..base
                },
            );
        }
        self.out.extend(out);
        Ok(())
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
}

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

fn finite_usize(value: f64) -> Option<usize> {
    if value.is_finite() && value >= 0.0 && value < usize::MAX as f64 {
        Some(value as usize)
    } else {
        None
    }
}

fn batch_offset(order: BatchOrder, n: f64, count: f64, offset: f64, step: f64, power: f64) -> f64 {
    let (Some(n), Some(count)) = (finite_usize(n), finite_usize(count)) else {
        return num(offset);
    };
    let offset = num(offset);
    if n >= count {
        return offset;
    }
    ez_curve::batch_offset(order, n, count, offset, num(step), num(power))
}

fn assign_cell(old: Cell, how: Assign, value: Cell) -> Cell {
    match how {
        Assign::Set => value,
        Assign::Add => Cell::Num(num(to_number(&old)) + num(to_number(&value))),
        Assign::Mul => Cell::Num(num(to_number(&old)) * num(to_number(&value))),
        Assign::Join => join_cells(&old, &value),
    }
}

fn math_kind(kind: MathOp) -> u8 {
    use crate::value::{
        UN_ABS, UN_ACOS, UN_ASIN, UN_ATAN, UN_CEIL, UN_COS, UN_EXP, UN_EXP10, UN_FLOOR, UN_LN,
        UN_LOG, UN_ROUND, UN_SIN, UN_SQRT, UN_TAN,
    };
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
