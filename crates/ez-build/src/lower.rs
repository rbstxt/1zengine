//! 中間表現を Scratch の `project.json` のブロックに変換する。

use serde_json::{Map, Value, json};

use ez_core::{BinaryOp, MathOp};

use crate::ir::{DefInfo, SExpr, SStmt, format_num};

enum ExprVal {
    Lit(String, bool),
    Block(String),
    Var { id: String, name: String },
}

pub struct Lowerer {
    blocks: Map<String, Value>,
    counter: usize,
    defs: Vec<DefInfo>,
    first_costume: String,
}

impl Lowerer {
    pub fn new(defs: Vec<DefInfo>, first_costume: String) -> Self {
        Self {
            blocks: Map::new(),
            counter: 0,
            defs,
            first_costume,
        }
    }

    fn next_id(&mut self) -> String {
        let id = self.counter.to_string();
        self.counter += 1;
        id
    }

    fn add_block(&mut self, opcode: &str, parent: Option<&str>, shadow: bool) -> String {
        let id = self.next_id();
        let mut block = Map::new();
        block.insert("opcode".to_owned(), Value::String(opcode.to_owned()));
        block.insert("next".to_owned(), Value::Null);
        block.insert(
            "parent".to_owned(),
            parent
                .map(|p| Value::String(p.to_owned()))
                .unwrap_or(Value::Null),
        );
        if shadow {
            block.insert("shadow".to_owned(), Value::Bool(true));
        }
        self.blocks.insert(id.clone(), Value::Object(block));
        id
    }

    fn block_mut(&mut self, id: &str) -> &mut Map<String, Value> {
        self.blocks
            .get_mut(id)
            .and_then(Value::as_object_mut)
            .expect("ブロックがありません")
    }

    fn set_next(&mut self, id: &str, next: Option<&str>) {
        let value = next
            .map(|n| Value::String(n.to_owned()))
            .unwrap_or(Value::Null);
        self.block_mut(id).insert("next".to_owned(), value);
    }

    fn set_parent(&mut self, id: &str, parent: &str) {
        self.block_mut(id)
            .insert("parent".to_owned(), Value::String(parent.to_owned()));
    }

    fn set_input(&mut self, id: &str, name: &str, value: Value) {
        let block = self.block_mut(id);
        let inputs = block
            .entry("inputs".to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("inputs がありません");
        inputs.insert(name.to_owned(), value);
    }

    fn set_field(&mut self, id: &str, name: &str, value: Value) {
        let block = self.block_mut(id);
        let fields = block
            .entry("fields".to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("fields がありません");
        fields.insert(name.to_owned(), value);
    }

    fn set_top_level(&mut self, id: &str, x: f64, y: f64) {
        let block = self.block_mut(id);
        block.insert("topLevel".to_owned(), Value::Bool(true));
        block.insert("x".to_owned(), json!(x));
        block.insert("y".to_owned(), json!(y));
    }

    fn set_mutation(&mut self, id: &str, mutation: Value) {
        self.block_mut(id).insert("mutation".to_owned(), mutation);
    }

    pub fn lower_program(mut self, flag_body: &[SStmt]) -> Map<String, Value> {
        let mut def_ids: Vec<(String, String)> = Vec::new();
        let def_infos = self.defs.clone();
        for (i, def) in def_infos.iter().enumerate() {
            let def_block = self.add_block("procedures_definition", None, false);
            self.set_top_level(&def_block, 48.0, 64.0 + (i as f64) * 140.0);
            let proto = self.add_block("procedures_prototype", Some(&def_block), false);
            let arg_ids_json =
                serde_json::to_string(&def.arg_ids).unwrap_or_else(|_| "[]".to_owned());
            let arg_names_json =
                serde_json::to_string(&def.direct_params).unwrap_or_else(|_| "[]".to_owned());
            let defaults: Vec<&str> = def.direct_params.iter().map(|_| "").collect();
            let defaults_json =
                serde_json::to_string(&defaults).unwrap_or_else(|_| "[]".to_owned());
            self.set_mutation(
                &proto,
                json!({
                    "tagName": "mutation",
                    "children": [],
                    "proccode": def.proccode,
                    "argumentids": arg_ids_json,
                    "argumentnames": arg_names_json,
                    "argumentdefaults": defaults_json,
                    "warp": if def.warp { "true" } else { "false" },
                }),
            );
            for (arg_id, arg_name) in def.arg_ids.iter().zip(&def.direct_params) {
                let reporter =
                    self.add_block("argument_reporter_string_number", Some(&proto), true);
                self.set_field(&reporter, "VALUE", json!([arg_name, null]));
                self.set_input(&proto, arg_id, json!([1, reporter]));
            }
            self.set_input(&def_block, "custom_block", json!([2, proto]));
            def_ids.push((def_block, proto));
        }
        let defs = self.defs.clone();
        for (i, def) in defs.iter().enumerate() {
            let (def_block, _) = def_ids[i].clone();
            if let Some(head) = self.lower_seq(&def.body, &def_block) {
                self.set_next(&def_block, Some(&head));
            }
        }
        let flag_hat = self.add_block("event_whenflagclicked", None, false);
        self.set_top_level(&flag_hat, 48.0, 64.0 + (defs.len() as f64) * 140.0);
        if let Some(head) = self.lower_seq(flag_body, &flag_hat) {
            self.set_next(&flag_hat, Some(&head));
        }
        self.blocks
    }

    fn lower_seq(&mut self, stmts: &[SStmt], parent: &str) -> Option<String> {
        let mut first: Option<String> = None;
        let mut prev: Option<String> = None;
        for stmt in stmts {
            let head = self.lower_stmt(stmt);
            match &prev {
                None => {
                    self.set_parent(&head, parent);
                    first = Some(head.clone());
                }
                Some(p) => {
                    self.set_next(p, Some(&head));
                    self.set_parent(&head, p);
                }
            }
            prev = Some(head);
        }
        first
    }

    fn lower_stmt(&mut self, stmt: &SStmt) -> String {
        match stmt {
            SStmt::SetVar { id, name: _, value } => {
                let block = self.add_block("data_setvariableto", None, false);
                self.set_field(&block, "VARIABLE", json!(["", id]));
                let input = self.input_str(value, &block);
                self.set_input(&block, "VALUE", input);
                block
            }
            SStmt::SetEffect { effect, value } => {
                let block = self.add_block("looks_seteffectto", None, false);
                self.set_field(&block, "EFFECT", json!([effect, null]));
                let input = self.input_num(value, &block);
                self.set_input(&block, "VALUE", input);
                block
            }
            SStmt::Goto { x, y } => {
                let block = self.add_block("motion_gotoxy", None, false);
                let xi = self.input_num(x, &block);
                let yi = self.input_num(y, &block);
                self.set_input(&block, "X", xi);
                self.set_input(&block, "Y", yi);
                block
            }
            SStmt::PointDir { dir } => {
                let block = self.add_block("motion_pointindirection", None, false);
                let input = self.input_num(dir, &block);
                self.set_input(&block, "DIRECTION", input);
                block
            }
            SStmt::SetSize { size } => {
                let block = self.add_block("looks_setsizeto", None, false);
                let input = self.input_num(size, &block);
                self.set_input(&block, "SIZE", input);
                block
            }
            SStmt::SwitchCostume { costume } => {
                let block = self.add_block("looks_switchcostumeto", None, false);
                let input = self.input_costume(costume, &block);
                self.set_input(&block, "COSTUME", input);
                block
            }
            SStmt::Stamp => self.add_block("pen_stamp", None, false),
            SStmt::PenClear => self.add_block("pen_clear", None, false),
            SStmt::Hide => self.add_block("looks_hide", None, false),
            SStmt::ResetTimer => self.add_block("sensing_resettimer", None, false),
            SStmt::ClearGfx => self.add_block("looks_cleargraphiceffects", None, false),
            SStmt::PlaySound { name } => {
                let block = self.add_block("sound_play", None, false);
                let input = self.input_sound(name, &block);
                self.set_input(&block, "SOUND_MENU", input);
                block
            }
            SStmt::If { cond, then, els } => {
                let block = self.add_block("control_if_else", None, false);
                let cond_input = self.input_bool(cond, &block);
                self.set_input(&block, "CONDITION", cond_input);
                if let Some(head) = self.lower_seq(then, &block) {
                    self.set_input(&block, "SUBSTACK", json!([2, head]));
                }
                if let Some(head) = self.lower_seq(els, &block) {
                    self.set_input(&block, "SUBSTACK2", json!([2, head]));
                }
                block
            }
            SStmt::Repeat { times, body } => {
                let block = self.add_block("control_repeat", None, false);
                let input = self.input_int(times, &block, "12");
                self.set_input(&block, "TIMES", input);
                if let Some(head) = self.lower_seq(body, &block) {
                    self.set_input(&block, "SUBSTACK", json!([2, head]));
                }
                block
            }
            SStmt::RepeatUntil { cond, body } => {
                let block = self.add_block("control_repeat_until", None, false);
                let cond_input = self.input_bool(cond, &block);
                self.set_input(&block, "CONDITION", cond_input);
                if let Some(head) = self.lower_seq(body, &block) {
                    self.set_input(&block, "SUBSTACK", json!([2, head]));
                }
                block
            }
            SStmt::Call { def, args } => {
                let info = self.defs[*def].clone();
                let block = self.add_block("procedures_call", None, false);
                let arg_ids_json =
                    serde_json::to_string(&info.arg_ids).unwrap_or_else(|_| "[]".to_owned());
                self.set_mutation(
                    &block,
                    json!({
                        "tagName": "mutation",
                        "children": [],
                        "proccode": info.proccode,
                        "argumentids": arg_ids_json,
                        "warp": if info.warp { "true" } else { "false" },
                    }),
                );
                for (i, arg_id) in info.arg_ids.iter().enumerate() {
                    let empty = SExpr::Text(String::new());
                    let arg = args.get(i).unwrap_or(&empty);
                    let input = self.input_str(arg, &block);
                    self.set_input(&block, arg_id, input);
                }
                block
            }
            SStmt::Stop => {
                let block = self.add_block("control_stop", None, false);
                self.set_field(&block, "STOP_OPTION", json!(["this script", null]));
                self.set_mutation(
                    &block,
                    json!({
                        "tagName": "mutation",
                        "children": [],
                        "hasnext": "false",
                    }),
                );
                block
            }
            SStmt::AddToList { id, name: _, item } => {
                let block = self.add_block("data_addtolist", None, false);
                self.set_field(&block, "LIST", json!(["", id]));
                let input = self.input_str(item, &block);
                self.set_input(&block, "ITEM", input);
                block
            }
            SStmt::ClearList { id, name: _ } => {
                let block = self.add_block("data_deletealloflist", None, false);
                self.set_field(&block, "LIST", json!(["", id]));
                block
            }
            SStmt::DeleteList { id, name: _, index } => {
                let block = self.add_block("data_deleteoflist", None, false);
                self.set_field(&block, "LIST", json!(["", id]));
                let index_input = self.input_index(index, &block);
                self.set_input(&block, "INDEX", index_input);
                block
            }
            SStmt::ReplaceList {
                id,
                name: _,
                index,
                item,
            } => {
                let block = self.add_block("data_replaceitemoflist", None, false);
                self.set_field(&block, "LIST", json!(["", id]));
                let index_input = self.input_index(index, &block);
                let item_input = self.input_str(item, &block);
                self.set_input(&block, "INDEX", index_input);
                self.set_input(&block, "ITEM", item_input);
                block
            }
        }
    }

    fn var_primitive(id: &str, _name: &str) -> Value {
        json!([12, "", id])
    }

    fn var_block(&mut self, id: &str, _name: &str, parent: &str) -> String {
        let block = self.add_block("data_variable", Some(parent), false);
        self.set_field(&block, "VARIABLE", json!(["", id]));
        block
    }

    fn input_num(&mut self, expr: &SExpr, parent: &str) -> Value {
        match self.expr_val(expr, parent) {
            ExprVal::Lit(text, is_number) => {
                if is_number {
                    json!([1, [4, text]])
                } else {
                    json!([1, [10, text]])
                }
            }
            ExprVal::Block(id) => json!([3, id, [4, ""]]),
            ExprVal::Var { id, name } => {
                let var = Self::var_primitive(&id, &name);
                json!([3, var, [4, ""]])
            }
        }
    }

    fn input_str(&mut self, expr: &SExpr, parent: &str) -> Value {
        match self.expr_val(expr, parent) {
            ExprVal::Lit(text, _) => json!([1, [10, text]]),
            ExprVal::Block(id) => json!([3, id, [10, ""]]),
            ExprVal::Var { id, name } => {
                let var = Self::var_primitive(&id, &name);
                json!([3, var, [10, ""]])
            }
        }
    }

    fn input_index(&mut self, expr: &SExpr, parent: &str) -> Value {
        match self.expr_val(expr, parent) {
            ExprVal::Lit(text, _) => json!([1, [7, text]]),
            ExprVal::Block(id) => json!([3, id, [7, "1"]]),
            ExprVal::Var { id, name } => {
                let var = Self::var_primitive(&id, &name);
                json!([3, var, [7, "1"]])
            }
        }
    }

    fn input_int(&mut self, expr: &SExpr, parent: &str, shadow: &str) -> Value {
        match self.expr_val(expr, parent) {
            ExprVal::Lit(text, _) => json!([1, [6, text]]),
            ExprVal::Block(id) => json!([3, id, [6, shadow]]),
            ExprVal::Var { id, name } => {
                let var = Self::var_primitive(&id, &name);
                json!([3, var, [6, shadow]])
            }
        }
    }

    fn input_bool(&mut self, expr: &SExpr, parent: &str) -> Value {
        let id = self.bool_block(expr, parent);
        json!([2, id])
    }

    fn input_costume(&mut self, expr: &SExpr, parent: &str) -> Value {
        match expr {
            SExpr::Text(name) => {
                let block = self.add_block("looks_costume", Some(parent), true);
                self.set_field(&block, "COSTUME", json!([name, null]));
                json!([1, block])
            }
            SExpr::Num(n) => {
                let block = self.add_block("looks_costume", Some(parent), true);
                self.set_field(&block, "COSTUME", json!([format_num(*n), null]));
                json!([1, block])
            }
            _ => {
                let value = self.expr_val(expr, parent);
                let shadow = self.add_block("looks_costume", Some(parent), true);
                self.set_field(
                    &shadow,
                    "COSTUME",
                    json!([self.first_costume.clone(), null]),
                );
                match value {
                    ExprVal::Block(id) => json!([3, id, shadow]),
                    ExprVal::Lit(text, _) => json!([1, [11, text]]),
                    ExprVal::Var { id, name } => {
                        let var = Self::var_primitive(&id, &name);
                        json!([3, var, shadow])
                    }
                }
            }
        }
    }

    fn input_sound(&mut self, expr: &SExpr, parent: &str) -> Value {
        match expr {
            SExpr::Text(name) => {
                let block = self.add_block("sound_sounds_menu", Some(parent), true);
                self.set_field(&block, "SOUND_MENU", json!([name, null]));
                json!([1, block])
            }
            _ => {
                let value = self.expr_val(expr, parent);
                let shadow = self.add_block("sound_sounds_menu", Some(parent), true);
                self.set_field(
                    &shadow,
                    "SOUND_MENU",
                    json!([self.first_costume.clone(), null]),
                );
                match value {
                    ExprVal::Block(id) => json!([3, id, shadow]),
                    ExprVal::Lit(text, _) => json!([1, [12, text, ""]]),
                    ExprVal::Var { id, name } => {
                        let var = Self::var_primitive(&id, &name);
                        json!([3, var, shadow])
                    }
                }
            }
        }
    }

    fn bool_block(&mut self, expr: &SExpr, parent: &str) -> String {
        match expr {
            SExpr::Bool(value) => {
                let block = self.add_block("operator_equals", Some(parent), false);
                let second = if *value { "1" } else { "2" };
                self.set_input(&block, "OPERAND1", json!([1, [10, "1"]]));
                self.set_input(&block, "OPERAND2", json!([1, [10, second]]));
                block
            }
            SExpr::Binary { op, a, b } if matches!(op, BinaryOp::And | BinaryOp::Or) => {
                let opcode = if *op == BinaryOp::And {
                    "operator_and"
                } else {
                    "operator_or"
                };
                let block = self.add_block(opcode, Some(parent), false);
                let left = self.input_bool(a, &block);
                let right = self.input_bool(b, &block);
                self.set_input(&block, "OPERAND1", left);
                self.set_input(&block, "OPERAND2", right);
                block
            }
            SExpr::Not(inner) => {
                let block = self.add_block("operator_not", Some(parent), false);
                let input = self.input_bool(inner, &block);
                self.set_input(&block, "OPERAND", input);
                block
            }
            SExpr::ListContains { .. } => match self.expr_val(expr, parent) {
                ExprVal::Block(id) => id,
                ExprVal::Var { id, name } => self.var_block(&id, &name, parent),
                ExprVal::Lit(_, _) => {
                    let block = self.add_block("operator_equals", Some(parent), false);
                    self.set_input(&block, "OPERAND1", json!([1, [10, "1"]]));
                    self.set_input(&block, "OPERAND2", json!([1, [10, "1"]]));
                    block
                }
            },
            SExpr::Binary {
                op: BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Eq,
                ..
            } => match self.expr_val(expr, parent) {
                ExprVal::Block(id) => id,
                ExprVal::Var { id, name } => self.var_block(&id, &name, parent),
                ExprVal::Lit(_, _) => {
                    let block = self.add_block("operator_equals", Some(parent), false);
                    self.set_input(&block, "OPERAND1", json!([1, [10, "1"]]));
                    self.set_input(&block, "OPERAND2", json!([1, [10, "1"]]));
                    block
                }
            },
            _ => {
                // 条件ブロックが真偽値へ直す規則を使うため、値はそのまま渡す。
                match self.expr_val(expr, parent) {
                    ExprVal::Block(id) => id,
                    ExprVal::Var { id, name } => self.var_block(&id, &name, parent),
                    ExprVal::Lit(_, _) => {
                        let value = expr.const_val().is_some_and(|value| value.to_bool());
                        let block = self.add_block("operator_equals", Some(parent), false);
                        let second = if value { "1" } else { "2" };
                        self.set_input(&block, "OPERAND1", json!([1, [10, "1"]]));
                        self.set_input(&block, "OPERAND2", json!([1, [10, second]]));
                        block
                    }
                }
            }
        }
    }

    fn expr_val(&mut self, expr: &SExpr, parent: &str) -> ExprVal {
        match expr {
            SExpr::Num(n) => ExprVal::Lit(format_num(*n), true),
            SExpr::Text(s) => ExprVal::Lit(s.clone(), false),
            SExpr::Bool(_) => ExprVal::Block(self.bool_block(expr, parent)),
            SExpr::Timer => ExprVal::Block(self.add_block("sensing_timer", Some(parent), false)),
            SExpr::Var { id, name, .. } => ExprVal::Var {
                id: id.clone(),
                name: name.clone(),
            },
            SExpr::Arg { name } => {
                let block = self.add_block("argument_reporter_string_number", Some(parent), true);
                self.set_field(&block, "VALUE", json!([name, null]));
                ExprVal::Block(block)
            }
            SExpr::ListItem { id, name: _, index } => {
                let block = self.add_block("data_itemoflist", Some(parent), false);
                self.set_field(&block, "LIST", json!(["", id]));
                let input = self.input_index(index, &block);
                self.set_input(&block, "INDEX", input);
                ExprVal::Block(block)
            }
            SExpr::ListLen { id, name: _ } => {
                let block = self.add_block("data_lengthoflist", Some(parent), false);
                self.set_field(&block, "LIST", json!(["", id]));
                ExprVal::Block(block)
            }
            SExpr::ListContains { id, name: _, item } => {
                let block = self.add_block("data_listcontainsitem", Some(parent), false);
                self.set_field(&block, "LIST", json!(["", id]));
                let input = self.input_str(item, &block);
                self.set_input(&block, "ITEM", input);
                ExprVal::Block(block)
            }
            SExpr::Not(inner) => {
                let block = self.add_block("operator_not", Some(parent), false);
                let input = self.input_bool(inner, &block);
                self.set_input(&block, "OPERAND", input);
                ExprVal::Block(block)
            }
            SExpr::Math { op, a } => {
                if *op == MathOp::Round {
                    let block = self.add_block("operator_round", Some(parent), false);
                    let input = self.input_num(a, &block);
                    self.set_input(&block, "NUM", input);
                    return ExprVal::Block(block);
                }
                let block = self.add_block("operator_mathop", Some(parent), false);
                self.set_field(&block, "OPERATOR", json!([mathop_name(*op), null]));
                let input = self.input_num(a, &block);
                self.set_input(&block, "NUM", input);
                ExprVal::Block(block)
            }
            SExpr::Length(inner) => {
                let block = self.add_block("operator_length", Some(parent), false);
                let input = self.input_str(inner, &block);
                self.set_input(&block, "STRING", input);
                ExprVal::Block(block)
            }
            SExpr::Binary { op, a, b } => {
                let (opcode, fields): (&str, &[&str]) = match op {
                    BinaryOp::Add => ("operator_add", &["NUM1", "NUM2"]),
                    BinaryOp::Sub => ("operator_subtract", &["NUM1", "NUM2"]),
                    BinaryOp::Mul => ("operator_multiply", &["NUM1", "NUM2"]),
                    BinaryOp::Div => ("operator_divide", &["NUM1", "NUM2"]),
                    BinaryOp::Mod => ("operator_mod", &["NUM1", "NUM2"]),
                    BinaryOp::Lt => ("operator_lt", &["OPERAND1", "OPERAND2"]),
                    BinaryOp::Gt => ("operator_gt", &["OPERAND1", "OPERAND2"]),
                    BinaryOp::Eq => ("operator_equals", &["OPERAND1", "OPERAND2"]),
                    BinaryOp::And => ("operator_and", &["OPERAND1", "OPERAND2"]),
                    BinaryOp::Or => ("operator_or", &["OPERAND1", "OPERAND2"]),
                    BinaryOp::Join => ("operator_join", &["STRING1", "STRING2"]),
                    BinaryOp::Contains => ("operator_contains", &["STRING1", "STRING2"]),
                    BinaryOp::LetterOf => ("operator_letter_of", &["LETTER", "STRING"]),
                };
                let block = self.add_block(opcode, Some(parent), false);
                let left = match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => self.input_num(a, &block),
                    BinaryOp::And | BinaryOp::Or => self.input_bool(a, &block),
                    BinaryOp::LetterOf => self.input_int(a, &block, ""),
                    _ => self.input_str(a, &block),
                };
                let right = match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => self.input_num(b, &block),
                    BinaryOp::And | BinaryOp::Or => self.input_bool(b, &block),
                    _ => self.input_str(b, &block),
                };
                self.set_input(&block, fields[0], left);
                self.set_input(&block, fields[1], right);
                ExprVal::Block(block)
            }
        }
    }
}

fn mathop_name(op: MathOp) -> &'static str {
    match op {
        MathOp::Abs => "abs",
        MathOp::Floor => "floor",
        MathOp::Ceiling => "ceiling",
        MathOp::Round => "round",
        MathOp::Sqrt => "sqrt",
        MathOp::Sin => "sin",
        MathOp::Cos => "cos",
        MathOp::Tan => "tan",
        MathOp::Asin => "asin",
        MathOp::Acos => "acos",
        MathOp::Atan => "atan",
        MathOp::Ln => "ln",
        MathOp::Log => "log",
        MathOp::Exp => "e ^",
        MathOp::Exp10 => "10 ^",
    }
}
