//! `Project` から rw-blocks のワークスペース XML とパレット XML を作る。

use std::collections::BTreeMap;

use ez_core::builtin::DefaultValue;
use ez_core::{
    Assign, BinaryOp, Block as ProjectBlock, BlockId, Builtin, Clock, Expr, FunctionRole, MathOp,
    Output, Param, ParamKind, Place, Project, Stmt, VarKind,
};

use crate::BlockSection;
use crate::definitions::{bool_field, color_field_name, menu_field, param_input, time_field};
use crate::schema::{
    OP_FRAME, OP_INIT, ProcPart, ROOT_FRAME, ROOT_INIT, TIME_BIT, assign_key, assign_opcode,
    binary_opcode, block_ref, builtin_features, builtin_opcode, call_opcode, clock_key, color_bit,
    default_expr, effective_num, effective_text, empty_bool_expr, expr_key, format_time_range,
    function_proccode, hsva_to_hex, is_color_start, is_empty_bool_expr, is_time_pair, math_key,
    menu_bit, number_text, parse_proccode, root_function,
};

pub(crate) type Positions = BTreeMap<String, (f32, f32)>;

struct Writer<'a> {
    project: Option<&'a Project>,
    out: String,
}

pub(crate) fn workspace_xml(project: &Project, positions: &Positions) -> String {
    let mut writer = workspace_writer(project);
    writer.write_section(
        ROOT_INIT,
        OP_INIT,
        position(positions, ROOT_INIT, (40.0, 40.0)),
        &[],
        &[],
        &project.init,
    );
    let frame_y = 40.0 + script_height(&project.init);
    writer.write_section(
        ROOT_FRAME,
        OP_FRAME,
        position(positions, ROOT_FRAME, (40.0, frame_y)),
        &[],
        &[],
        &project.frame,
    );
    let mut function_y = frame_y + script_height(&project.frame);
    for (index, function) in project.functions.iter().enumerate() {
        if function.role != FunctionRole::User {
            continue;
        }
        let id = root_function(index);
        let fallback = (40.0, function_y);
        function_y += script_height(&function.body);
        write_function_section(
            &mut writer,
            project,
            index,
            position(positions, &id, fallback),
            false,
        );
    }
    writer.out.push_str("</xml>");
    writer.out
}

pub(crate) fn section_workspace_xml(
    project: &Project,
    section: BlockSection,
    positions: &Positions,
) -> String {
    let mut writer = workspace_writer(project);
    match section {
        BlockSection::Init => writer.write_section(
            ROOT_INIT,
            OP_INIT,
            position(positions, ROOT_INIT, (40.0, 40.0)),
            &[],
            &[],
            &project.init,
        ),
        BlockSection::Frame => writer.write_section(
            ROOT_FRAME,
            OP_FRAME,
            position(positions, ROOT_FRAME, (40.0, 40.0)),
            &[],
            &[],
            &project.frame,
        ),
        BlockSection::Function(index) => {
            let id = root_function(index);
            write_function_section(
                &mut writer,
                project,
                index,
                position(positions, &id, (40.0, 40.0)),
                true,
            );
        }
    }
    writer.out.push_str("</xml>");
    writer.out
}

fn workspace_writer(project: &Project) -> Writer<'_> {
    let mut writer = Writer {
        project: Some(project),
        out: String::from("<xml>"),
    };
    writer.out.push_str("<variables>");
    for (index, var) in project.vars.iter().enumerate() {
        let kind = rw_variable_kind(var);
        writer.out.push_str("<variable");
        push_attr(&mut writer.out, "id", &format!("v{index}"));
        if !kind.is_empty() {
            push_attr(&mut writer.out, "type", &kind);
        }
        writer.out.push('>');
        escape_into(&mut writer.out, &var.name);
        writer.out.push_str("</variable>");
    }
    writer.out.push_str("</variables>");
    writer
}

fn rw_variable_kind(var: &ez_core::Var) -> String {
    match var.kind {
        VarKind::Scalar => String::new(),
        VarKind::Array { len } => format!("array:{len}"),
        VarKind::List => "list".to_owned(),
    }
}

fn write_function_section(
    writer: &mut Writer<'_>,
    project: &Project,
    index: usize,
    position: (f32, f32),
    allow_auxiliary: bool,
) {
    let Some(function) = project.functions.get(index).filter(|function| {
        function.role == FunctionRole::User || (allow_auxiliary && !function.body.is_empty())
    }) else {
        return;
    };
    let root = root_function(index);
    let prototype = format!("{root}_prototype");
    let proccode = function_proccode(function);
    let parts = parse_proccode(&proccode);
    let kinds: Vec<char> = parts
        .iter()
        .filter_map(|part| match part {
            ProcPart::Arg(kind) => Some(*kind),
            ProcPart::Label(_) => None,
        })
        .collect();
    let ids: Vec<String> = (0..function.params.len())
        .map(|index| format!("arg{index}"))
        .collect();
    let defaults: Vec<&str> = (0..function.params.len())
        .map(|index| {
            if kinds.get(index) == Some(&'b') {
                "false"
            } else {
                ""
            }
        })
        .collect();
    let argument_ids = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_owned());
    let argument_names =
        serde_json::to_string(&function.params).unwrap_or_else(|_| "[]".to_owned());
    let argument_defaults = serde_json::to_string(&defaults).unwrap_or_else(|_| "[]".to_owned());
    let outputs = serde_json::to_string(&function.outputs).unwrap_or_else(|_| "[]".to_owned());
    let locals = serde_json::to_string(&function.locals).unwrap_or_else(|_| "[]".to_owned());

    writer.out.push_str("<block");
    push_attr(&mut writer.out, "id", &root);
    push_attr(&mut writer.out, "type", "procedures_definition");
    push_attr(&mut writer.out, "x", &number_text(f64::from(position.0)));
    push_attr(&mut writer.out, "y", &number_text(f64::from(position.1)));
    writer.out.push('>');
    writer.out.push_str("<statement");
    push_attr(&mut writer.out, "name", "custom_block");
    writer.out.push('>');
    writer.out.push_str("<shadow");
    push_attr(&mut writer.out, "id", &prototype);
    push_attr(&mut writer.out, "type", "procedures_prototype");
    writer.out.push('>');
    writer.out.push_str("<mutation");
    push_attr(&mut writer.out, "proccode", &proccode);
    push_attr(&mut writer.out, "argumentids", &argument_ids);
    push_attr(&mut writer.out, "argumentnames", &argument_names);
    push_attr(&mut writer.out, "argumentdefaults", &argument_defaults);
    push_attr(&mut writer.out, "warp", "false");
    push_attr(&mut writer.out, "ezindex", &index.to_string());
    push_attr(&mut writer.out, "ezoutputs", &outputs);
    push_attr(&mut writer.out, "ezlocals", &locals);
    if function.template.is_none() {
        push_attr(&mut writer.out, "ezgenerated", "1");
        push_attr(&mut writer.out, "ezname", &function.name);
    }
    writer.out.push_str("/>");
    for (index, (id, name)) in ids.iter().zip(&function.params).enumerate() {
        let boolean = kinds.get(index) == Some(&'b');
        let reporter = if boolean {
            "argument_reporter_boolean"
        } else {
            "argument_reporter_string_number"
        };
        writer.out.push_str("<value");
        push_attr(&mut writer.out, "name", id);
        writer.out.push('>');
        writer.out.push_str("<shadow");
        push_attr(&mut writer.out, "id", &format!("{prototype}_{id}"));
        push_attr(&mut writer.out, "type", reporter);
        writer.out.push('>');
        writer.write_field("VALUE", name);
        writer.out.push_str("</shadow></value>");
    }
    writer.out.push_str("</shadow></statement>");
    if !function.body.is_empty() {
        writer.out.push_str("<next>");
        writer.write_chain(&function.body);
        writer.out.push_str("</next>");
    }
    writer.out.push_str("</block>");
}

fn script_height(body: &[ProjectBlock]) -> f32 {
    96.0 + chain_height(body)
}

fn chain_height(blocks: &[ProjectBlock]) -> f32 {
    blocks
        .iter()
        .map(|block| {
            let nested = match &block.stmt {
                Stmt::If {
                    then, otherwise, ..
                } => chain_height(then) + chain_height(otherwise),
                Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => chain_height(body),
                _ => 0.0,
            };
            48.0 + nested
        })
        .sum()
}

fn position(positions: &Positions, id: &str, fallback: (f32, f32)) -> (f32, f32) {
    positions.get(id).copied().unwrap_or(fallback)
}

impl Writer<'_> {
    fn write_section(
        &mut self,
        id: &str,
        opcode: &str,
        position: (f32, f32),
        attrs: &[(String, String)],
        fields: &[(String, String)],
        body: &[ProjectBlock],
    ) {
        self.out.push_str("<block");
        push_attr(&mut self.out, "id", id);
        push_attr(&mut self.out, "type", opcode);
        push_attr(&mut self.out, "x", &number_text(f64::from(position.0)));
        push_attr(&mut self.out, "y", &number_text(f64::from(position.1)));
        for (name, value) in attrs {
            push_attr(&mut self.out, name, value);
        }
        push_attr(&mut self.out, "deletable", "false");
        self.out.push('>');
        for (name, value) in fields {
            self.write_field(name, value);
        }
        if !body.is_empty() {
            self.out.push_str("<next>");
            self.write_chain(body);
            self.out.push_str("</next>");
        }
        self.out.push_str("</block>");
    }

    fn write_chain(&mut self, blocks: &[ProjectBlock]) {
        let Some((first, rest)) = blocks.split_first() else {
            return;
        };
        let project = self.project.expect("文の書き出しには Project が必要");
        if is_system_call(project, first) {
            self.write_chain(rest);
            return;
        }
        let (opcode, attrs) = stmt_opcode_attrs(project, first);
        let id = block_ref(first.id);
        self.out.push_str("<block");
        push_attr(&mut self.out, "id", &id);
        push_attr(&mut self.out, "type", &opcode);
        for (name, value) in &attrs {
            push_attr(&mut self.out, name, value);
        }
        self.out.push('>');
        self.write_stmt_contents(&id, first);
        if !rest.is_empty() {
            self.out.push_str("<next>");
            self.write_chain(rest);
            self.out.push_str("</next>");
        }
        self.out.push_str("</block>");
    }

    fn write_stmt_contents(&mut self, id: &str, block: &ProjectBlock) {
        match &block.stmt {
            Stmt::Assign { how: _, to, value } => {
                self.write_variable_field("VAR", &to.var);
                if let Some(index) = &to.index {
                    self.write_required_input(id, "INDEX", index);
                }
                self.write_required_input(id, "VALUE", value);
            }
            Stmt::Push { list, value } => {
                self.write_variable_field("LIST", list);
                self.write_required_input(id, "VALUE", value);
            }
            Stmt::Clear { list } => self.write_variable_field("LIST", list),
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.write_boolean_input(id, "COND", cond);
                self.write_statement_input(id, "THEN", then);
                self.write_statement_input(id, "ELSE", otherwise);
            }
            Stmt::Repeat { times, body } => {
                self.write_required_input(id, "TIMES", times);
                self.write_statement_input(id, "BODY", body);
            }
            Stmt::RepeatUntil { cond, body } => {
                self.write_boolean_input(id, "COND", cond);
                self.write_statement_input(id, "BODY", body);
            }
            Stmt::Return => {}
            Stmt::Comment { text } => self.write_field("TEXT", text),
            Stmt::Call { args, outputs, .. } => {
                for (index, arg) in args.iter().enumerate() {
                    self.write_required_input(id, &format!("ARG{index}"), arg);
                }
                self.write_outputs(id, outputs, true);
            }
            Stmt::Builtin {
                builtin,
                args,
                outputs,
            } => {
                self.write_builtin_args(id, *builtin, args);
                self.write_outputs(id, outputs, false);
            }
        }
    }

    fn write_builtin_args(&mut self, id: &str, builtin: Builtin, args: &[Option<Expr>]) {
        let params = builtin.params();
        let bits = builtin_features(builtin, args);
        let mut index = 0;
        while index < params.len() {
            let param = &params[index];
            if bits & TIME_BIT != 0 && is_time_pair(params, index) {
                let start = effective_num(args, params, index).unwrap_or(0.0);
                let length = effective_num(args, params, index + 1).unwrap_or(1.0);
                self.write_field(&time_field(param), &format_time_range(start, length));
                index += 2;
                continue;
            }
            if bits & color_bit(params, index) != 0 && is_color_start(params, index) {
                let h = effective_num(args, params, index).unwrap_or(0.0);
                let s = effective_num(args, params, index + 1).unwrap_or(0.0);
                let v = effective_num(args, params, index + 2).unwrap_or(0.0);
                let a = effective_num(args, params, index + 3).unwrap_or(0.0);
                self.write_field(&color_field_name(param), &hsva_to_hex(h, s, v, a));
                index += 4;
                continue;
            }
            let direct_menu = bits & menu_bit(params, index) != 0
                && matches!(param.kind, ParamKind::Choice(_) | ParamKind::Costume);
            let value = args.get(index).and_then(Option::as_ref);
            if param.kind == ParamKind::Flag {
                let default = matches!(param.default, DefaultValue::Flag(true));
                let checked = match value {
                    Some(Expr::Bool { value }) => *value,
                    _ => default,
                };
                self.write_field(&bool_field(param), if checked { "true" } else { "false" });
                if let Some(expr) = value
                    && !matches!(*expr, Expr::Bool { .. })
                {
                    self.write_required_input(id, &param_input(param), expr);
                }
                index += 1;
                continue;
            }
            if direct_menu {
                let mut text = value
                    .and_then(expr_text)
                    .map(str::to_owned)
                    .or_else(|| effective_text(args, params, index))
                    .unwrap_or_default();
                if builtin == Builtin::Shockwave
                    && param.name == "shape"
                    && shockwave_grid_on(args, params)
                {
                    text = format!("grid:{text}");
                }
                self.write_field(&menu_field(param), &text);
            } else {
                self.write_optional_input(id, &param_input(param), value, param);
            }
            index += 1;
        }
    }

    fn write_outputs(&mut self, id: &str, outputs: &[Output], variable_field: bool) {
        for (index, output) in outputs.iter().enumerate() {
            if variable_field {
                self.write_variable_field(&format!("OUT{index}"), &output.to.var);
            } else {
                self.write_field(&format!("OUT{index}"), &output.to.var);
            }
            self.write_field(&format!("OUTHOW{index}"), assign_key(output.how));
            if let Some(place_index) = &output.to.index {
                self.write_output_index_input(id, &format!("OUTINDEX{index}"), place_index);
            }
        }
    }

    fn write_statement_input(&mut self, _parent: &str, name: &str, body: &[ProjectBlock]) {
        if body.is_empty() {
            return;
        }
        self.out.push_str("<statement");
        push_attr(&mut self.out, "name", name);
        self.out.push('>');
        self.write_chain(body);
        self.out.push_str("</statement>");
    }

    fn write_output_index_input(&mut self, parent: &str, name: &str, expr: &Expr) {
        self.out.push_str("<value");
        push_attr(&mut self.out, "name", name);
        self.out.push('>');
        if is_constant(expr) {
            self.write_expr(expr, &input_child(parent, name, "s"), true, &[]);
        } else {
            // 配列の添字は必須なので、式の下にも入力欄の 1 を残す。
            self.write_expr(
                &Expr::Num { value: 1.0 },
                &input_child(parent, name, "s"),
                true,
                &[],
            );
            self.write_expr(expr, &input_child(parent, name, "a"), false, &[]);
        }
        self.out.push_str("</value>");
    }

    fn write_required_input(&mut self, parent: &str, name: &str, expr: &Expr) {
        self.out.push_str("<value");
        push_attr(&mut self.out, "name", name);
        self.out.push('>');
        if is_constant(expr) {
            self.write_expr(expr, &input_child(parent, name, "s"), true, &[]);
        } else {
            self.write_expr(expr, &input_child(parent, name, "a"), false, &[]);
        }
        self.out.push_str("</value>");
    }

    fn write_boolean_input(&mut self, parent: &str, name: &str, expr: &Expr) {
        self.out.push_str("<value");
        push_attr(&mut self.out, "name", name);
        self.out.push('>');
        // 本家の真偽入力には既定の影がない。空なら子を書かない。
        if is_empty_bool_expr(expr) {
            self.out.push_str("</value>");
            return;
        }
        if is_constant(expr) {
            // 真偽の定数は本家にないので影にせず、外して空にできる値ブロックとして置く。
            let shadow = !matches!(expr, Expr::Bool { .. });
            let kind = if shadow { "s" } else { "a" };
            self.write_expr(expr, &input_child(parent, name, kind), shadow, &[]);
        } else {
            self.write_expr(expr, &input_child(parent, name, "a"), false, &[]);
        }
        self.out.push_str("</value>");
    }

    fn write_optional_input(
        &mut self,
        parent: &str,
        name: &str,
        expr: Option<&Expr>,
        param: &Param,
    ) {
        let default = default_expr(param);
        self.out.push_str("<value");
        push_attr(&mut self.out, "name", name);
        self.out.push('>');
        let attrs = [
            ("ez_none".to_owned(), "1".to_owned()),
            ("ez_default".to_owned(), expr_key(&default)),
        ];
        match expr {
            // 定数は入力欄の値。値ブロックとして書くと、本家より高く描かれて外にも引き出せてしまう。
            Some(expr) if is_constant(expr) => {
                self.write_expr(expr, &input_child(parent, name, "s"), true, &[]);
            }
            Some(expr) => {
                self.write_expr(&default, &input_child(parent, name, "s"), true, &attrs);
                self.write_expr(expr, &input_child(parent, name, "a"), false, &[]);
            }
            None => {
                self.write_expr(&default, &input_child(parent, name, "s"), true, &attrs);
            }
        }
        self.out.push_str("</value>");
    }

    fn write_expr(&mut self, expr: &Expr, id: &str, shadow: bool, attrs: &[(String, String)]) {
        let tag = if shadow { "shadow" } else { "block" };
        let opcode = expr_opcode(self.project, expr);
        self.out.push('<');
        self.out.push_str(tag);
        push_attr(&mut self.out, "id", id);
        push_attr(&mut self.out, "type", &opcode);
        for (name, value) in attrs {
            push_attr(&mut self.out, name, value);
        }
        self.out.push('>');
        match expr {
            Expr::Num { value } => self.write_field("NUM", &number_text(*value)),
            Expr::Text { value } => self.write_field("TEXT", value),
            Expr::Bool { value } => {
                self.write_field("VALUE", if *value { "true" } else { "false" })
            }
            Expr::Read { place } => {
                let field = match opcode.as_str() {
                    "data_variable" => "VARIABLE",
                    "data_listcontents" => "LIST",
                    _ => "VAR",
                };
                self.write_variable_field(field, &place.var);
                if let Some(index) = &place.index {
                    self.write_required_input(id, "INDEX", index);
                }
            }
            Expr::Arg { name } => self.write_field("VALUE", name),
            Expr::Clock { clock } => self.write_field("CLOCK", clock_key(*clock)),
            Expr::Binary { kind, a, b } => {
                if matches!(kind, BinaryOp::And | BinaryOp::Or) {
                    self.write_boolean_input(id, "A", a);
                    self.write_boolean_input(id, "B", b);
                } else {
                    self.write_required_input(id, "A", a);
                    self.write_required_input(id, "B", b);
                }
            }
            Expr::Not { a } => {
                self.write_boolean_input(id, "A", a);
            }
            Expr::Math { a, .. } | Expr::Length { a } => {
                if let Expr::Math { kind, .. } = expr {
                    self.write_field("KIND", math_key(*kind));
                }
                self.write_required_input(id, "A", a);
            }
            Expr::ListLength { list } => self.write_variable_field("LIST", list),
        }
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    fn write_variable_field(&mut self, name: &str, value: &str) {
        self.out.push_str("<field");
        push_attr(&mut self.out, "name", name);
        if let Some((index, var)) = self.project.and_then(|project| {
            project
                .vars
                .iter()
                .enumerate()
                .find(|(_, var)| var.name == value)
        }) {
            push_attr(&mut self.out, "id", &format!("v{index}"));
            let kind = rw_variable_kind(var);
            push_attr(&mut self.out, "variabletype", &kind);
        }
        self.out.push('>');
        escape_into(&mut self.out, value);
        self.out.push_str("</field>");
    }

    fn write_field(&mut self, name: &str, value: &str) {
        self.out.push_str("<field");
        push_attr(&mut self.out, "name", name);
        self.out.push('>');
        escape_into(&mut self.out, value);
        self.out.push_str("</field>");
    }
}

fn is_system_call(project: &Project, block: &ProjectBlock) -> bool {
    let Stmt::Call { function, .. } = &block.stmt else {
        return false;
    };
    project
        .functions
        .iter()
        .any(|candidate| candidate.name == *function && candidate.role == FunctionRole::System)
}

fn stmt_opcode_attrs(project: &Project, block: &ProjectBlock) -> (String, Vec<(String, String)>) {
    match &block.stmt {
        Stmt::Assign { how, to, .. } => (assign_opcode(*how, to.index.is_some()), Vec::new()),
        Stmt::Push { .. } => ("ez_push".to_owned(), Vec::new()),
        Stmt::Clear { .. } => ("ez_clear".to_owned(), Vec::new()),
        Stmt::If { otherwise, .. } => (
            if otherwise.is_empty() {
                "ez_if".to_owned()
            } else {
                "ez_if_else".to_owned()
            },
            Vec::new(),
        ),
        Stmt::Repeat { .. } => ("ez_repeat".to_owned(), Vec::new()),
        Stmt::RepeatUntil { .. } => ("ez_repeat_until".to_owned(), Vec::new()),
        Stmt::Return => ("ez_return".to_owned(), Vec::new()),
        Stmt::Comment { .. } => ("ez_comment".to_owned(), Vec::new()),
        Stmt::Call {
            function,
            args,
            outputs,
        } => {
            let index = project
                .functions
                .iter()
                .position(|candidate| candidate.name == *function)
                .unwrap_or(0);
            (
                call_opcode(index),
                vec![
                    ("ez_function".to_owned(), function.clone()),
                    ("ez_argc".to_owned(), args.len().to_string()),
                    ("ez_outc".to_owned(), outputs.len().to_string()),
                ],
            )
        }
        Stmt::Builtin {
            builtin,
            args,
            outputs,
        } => {
            let bits = builtin_features(*builtin, args);
            let mut attrs = vec![
                ("ez_argc".to_owned(), args.len().to_string()),
                ("ez_outc".to_owned(), outputs.len().to_string()),
            ];
            let params = builtin.params();
            if bits & TIME_BIT != 0 {
                for index in 0..params.len() {
                    if is_time_pair(params, index) {
                        let Some(start) = effective_num(args, params, index) else {
                            continue;
                        };
                        let Some(length) = effective_num(args, params, index + 1) else {
                            continue;
                        };
                        let name = params[index].name;
                        attrs.push((format!("ez_time_start_{name}"), number_text(start)));
                        attrs.push((format!("ez_time_length_{name}"), number_text(length)));
                        attrs.push((
                            format!("ez_time_range_{name}"),
                            format_time_range(start, length),
                        ));
                        let missing: Vec<String> = [index, index + 1]
                            .into_iter()
                            .filter(|i| args.get(*i).and_then(Option::as_ref).is_none())
                            .map(|i| (i - index).to_string())
                            .collect();
                        if !missing.is_empty() {
                            attrs.push((format!("ez_time_none_{name}"), missing.join(",")));
                        }
                        break;
                    }
                }
            }
            for index in 0..params.len() {
                if is_color_start(params, index)
                    && bits & color_bit(params, index) != 0
                    && let (Some(h), Some(s), Some(v), Some(a)) = (
                        effective_num(args, params, index),
                        effective_num(args, params, index + 1),
                        effective_num(args, params, index + 2),
                        effective_num(args, params, index + 3),
                    )
                {
                    let name = params[index].name;
                    attrs.push((format!("ez_h_{name}"), number_text(h)));
                    attrs.push((format!("ez_s_{name}"), number_text(s)));
                    attrs.push((format!("ez_v_{name}"), number_text(v)));
                    attrs.push((format!("ez_a_{name}"), number_text(a)));
                    attrs.push((format!("ez_color_{name}"), hsva_to_hex(h, s, v, a)));
                    let missing: Vec<String> = (index..=index + 3)
                        .filter(|i| args.get(*i).and_then(Option::as_ref).is_none())
                        .map(|i| (i - index).to_string())
                        .collect();
                    if !missing.is_empty() {
                        attrs.push((format!("ez_color_none_{name}"), missing.join(",")));
                    }
                }
            }
            for (index, param) in params.iter().enumerate() {
                if matches!(param.kind, ParamKind::Choice(_) | ParamKind::Costume)
                    && bits & menu_bit(params, index) != 0
                    && args.get(index).and_then(Option::as_ref).is_none()
                    && let Some(mut text) = effective_text(args, params, index)
                {
                    if *builtin == Builtin::Shockwave
                        && param.name == "shape"
                        && shockwave_grid_on(args, params)
                    {
                        text = format!("grid:{text}");
                    }
                    attrs.push((format!("ez_menu_none_{}", param.name), "1".to_owned()));
                    attrs.push((format!("ez_menu_default_{}", param.name), text));
                }
            }
            for (index, param) in params.iter().enumerate() {
                if param.kind == ParamKind::Flag
                    && args.get(index).and_then(Option::as_ref).is_none()
                {
                    let default = matches!(param.default, DefaultValue::Flag(true));
                    attrs.push((format!("ez_bool_none_{}", param.name), "1".to_owned()));
                    attrs.push((
                        format!("ez_bool_default_{}", param.name),
                        if default { "true" } else { "false" }.to_owned(),
                    ));
                }
            }
            (builtin_opcode(*builtin, bits), attrs)
        }
    }
}

/// 式が入った grid も Grid 表示にする。値が読めない式は捨てない。
fn shockwave_grid_on(args: &[Option<Expr>], params: &[Param]) -> bool {
    let Some(grid) = Builtin::Shockwave.param_index("grid") else {
        return false;
    };
    match args.get(grid).and_then(Option::as_ref) {
        Some(Expr::Num { value }) => *value != 0.0,
        Some(_) => true,
        None => effective_num(args, params, grid).is_some_and(|value| value != 0.0),
    }
}

fn expr_opcode(project: Option<&Project>, expr: &Expr) -> String {
    match expr {
        Expr::Num { .. } => "math_number".to_owned(),
        Expr::Text { .. } => "text".to_owned(),
        Expr::Bool { .. } => "ez_bool".to_owned(),
        Expr::Read { place } if place.index.is_some() => "ez_var_at".to_owned(),
        Expr::Read { place } => {
            let list = project
                .and_then(|project| project.vars.iter().find(|var| var.name == place.var))
                .is_some_and(|var| matches!(var.kind, VarKind::Array { .. } | VarKind::List));
            if list {
                "data_listcontents".to_owned()
            } else {
                "data_variable".to_owned()
            }
        }
        Expr::Arg { .. } => "argument_reporter_string_number".to_owned(),
        Expr::Clock { clock } => format!("ez_clock_{}", clock_key(*clock)),
        Expr::Binary { kind, .. } => binary_opcode(*kind),
        Expr::Not { .. } => "ez_not".to_owned(),
        Expr::Math {
            kind: MathOp::Round,
            ..
        } => "ez_round".to_owned(),
        Expr::Math { .. } => "ez_math".to_owned(),
        Expr::Length { .. } => "ez_length".to_owned(),
        Expr::ListLength { .. } => "ez_list_length".to_owned(),
    }
}

fn expr_text(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Text { value } => Some(value),
        _ => None,
    }
}

fn is_constant(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. }
    )
}

fn input_child(parent: &str, name: &str, kind: &str) -> String {
    format!("{parent}_{name}_{kind}")
}

pub(crate) fn palette_stmt_xml(project: &Project, block: &ProjectBlock) -> String {
    let mut writer = Writer {
        project: Some(project),
        out: String::new(),
    };
    writer.write_chain(std::slice::from_ref(block));
    writer.out
}

pub(crate) fn palette_expr_xml(project: &Project, expr: &Expr, id: BlockId) -> String {
    let mut writer = Writer {
        project: Some(project),
        out: String::new(),
    };
    writer.write_expr(expr, &block_ref(id), false, &[]);
    writer.out
}

struct Sampler<'a> {
    project: &'a Project,
    next: u32,
}

impl Sampler<'_> {
    fn stmt(&mut self, stmt: Stmt) -> String {
        self.next += 1;
        palette_stmt_xml(
            self.project,
            &ProjectBlock {
                id: BlockId(self.next),
                stmt,
            },
        )
    }

    fn expr(&mut self, expr: Expr) -> String {
        self.next += 1;
        palette_expr_xml(self.project, &expr, BlockId(self.next))
    }

    fn builtin(&mut self, builtin: Builtin) -> String {
        let outputs = output_samples(self.project, builtin.outputs());
        self.stmt(Stmt::Builtin {
            builtin,
            args: vec![None; builtin.params().len()],
            outputs,
        })
    }
}

fn output_samples(project: &Project, names: &[&str]) -> Vec<Output> {
    let assignable: Vec<_> = project
        .vars
        .iter()
        .filter(|var| !matches!(var.kind, VarKind::List))
        .collect();
    // 見本では tmp. で始まる変数を避け、無ければ今までどおり先頭を使う。
    let preferred: Vec<_> = assignable
        .iter()
        .filter(|var| !var.name.starts_with("tmp."))
        .copied()
        .collect();
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let target = preferred
                .get(index)
                .copied()
                .or_else(|| assignable.get(index).copied());
            Output {
                to: Place {
                    var: target
                        .map(|var| var.name.clone())
                        .unwrap_or_else(|| (*name).to_owned()),
                    index: if target.is_some_and(|var| matches!(var.kind, VarKind::Array { .. })) {
                        Some(Box::new(Expr::Num { value: 1.0 }))
                    } else {
                        None
                    },
                },
                how: Assign::Set,
            }
        })
        .collect()
}

pub(crate) fn toolbox_xml(project: &Project) -> String {
    toolbox_xml_with_tmp(project, false)
}

pub(crate) fn toolbox_xml_with_tmp(project: &Project, show_tmp_variables: bool) -> String {
    let mut sampler = Sampler {
        project,
        next: 900_000,
    };

    let easing = [
        sampler.builtin(Builtin::Easing),
        sampler.builtin(Builtin::BatchEasing),
    ];
    let drawing = [
        sampler.builtin(Builtin::Queue),
        sampler.builtin(Builtin::HsvaQueue),
        sampler.builtin(Builtin::Effect),
        sampler.builtin(Builtin::Cbg),
        sampler.builtin(Builtin::Line),
        sampler.builtin(Builtin::Arc),
        sampler.builtin(Builtin::Shape),
        sampler.builtin(Builtin::Shockwave),
    ];
    let motion = [
        sampler.builtin(Builtin::Rotate),
        sampler.builtin(Builtin::Distance),
        sampler.builtin(Builtin::Direction),
        sampler.builtin(Builtin::Clamp),
        sampler.builtin(Builtin::Bezier),
    ];
    let if_block = || Stmt::If {
        cond: empty_bool_expr(),
        then: Vec::new(),
        otherwise: Vec::new(),
    };
    let control = [
        sampler.stmt(if_block()),
        sampler
            .stmt(if_block())
            .replacen(r#"type="ez_if""#, r#"type="ez_if_else""#, 1),
        sampler.stmt(Stmt::Repeat {
            times: Expr::Num { value: 10.0 },
            body: Vec::new(),
        }),
        sampler.stmt(Stmt::RepeatUntil {
            cond: empty_bool_expr(),
            body: Vec::new(),
        }),
        sampler.stmt(Stmt::Return),
        sampler.stmt(Stmt::Comment {
            text: String::new(),
        }),
    ];

    let mut operators = Vec::new();
    for (kind, a, b) in [
        (
            BinaryOp::Add,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Sub,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Mul,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Div,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Mod,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Lt,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Gt,
            Expr::Num { value: 0.0 },
            Expr::Num { value: 0.0 },
        ),
        (
            BinaryOp::Eq,
            Expr::Text {
                value: String::new(),
            },
            Expr::Text {
                value: String::new(),
            },
        ),
        (BinaryOp::And, empty_bool_expr(), empty_bool_expr()),
        (BinaryOp::Or, empty_bool_expr(), empty_bool_expr()),
        (
            BinaryOp::Join,
            Expr::Text {
                value: String::new(),
            },
            Expr::Text {
                value: String::new(),
            },
        ),
        (
            BinaryOp::Contains,
            Expr::Text {
                value: String::new(),
            },
            Expr::Text {
                value: String::new(),
            },
        ),
        (
            BinaryOp::LetterOf,
            Expr::Num { value: 1.0 },
            Expr::Text {
                value: String::new(),
            },
        ),
    ] {
        operators.push(sampler.expr(Expr::Binary {
            kind,
            a: Box::new(a),
            b: Box::new(b),
        }));
    }
    for expr in [
        Expr::Not {
            a: Box::new(empty_bool_expr()),
        },
        Expr::Math {
            kind: MathOp::Round,
            a: Box::new(Expr::Num { value: 0.0 }),
        },
        Expr::Math {
            kind: MathOp::Abs,
            a: Box::new(Expr::Num { value: 0.0 }),
        },
        Expr::Length {
            a: Box::new(Expr::Text {
                value: String::new(),
            }),
        },
    ] {
        operators.push(sampler.expr(expr));
    }
    let sensing = [Clock::Beat, Clock::Seconds, Clock::Section]
        .into_iter()
        .map(|clock| sampler.expr(Expr::Clock { clock }))
        .collect::<Vec<_>>();

    let first_var = project
        .vars
        .first()
        .map(|var| var.name.clone())
        .unwrap_or_default();
    let scalar_var = project
        .vars
        .iter()
        .find(|var| matches!(var.kind, VarKind::Scalar))
        .map(|var| var.name.clone())
        .unwrap_or_else(|| first_var.clone());
    let array_var = project
        .vars
        .iter()
        .find(|var| matches!(var.kind, VarKind::Array { .. }))
        .map(|var| var.name.clone())
        .unwrap_or_else(|| first_var.clone());
    let list_var = project
        .vars
        .iter()
        .find(|var| var.kind == VarKind::List)
        .map(|var| var.name.clone())
        .unwrap_or_else(|| first_var.clone());
    let scalar_place = Place {
        var: scalar_var,
        index: None,
    };
    let indexed_place = Place {
        var: array_var,
        index: Some(Box::new(Expr::Num { value: 1.0 })),
    };
    let mut variable_reporters = Vec::new();
    let mut list_reporters = Vec::new();
    let mut tmp_reporters = Vec::new();
    for var in &project.vars {
        let reporter = sampler.expr(Expr::Read {
            place: Place {
                var: var.name.clone(),
                index: None,
            },
        });
        if var.name.starts_with("tmp.") {
            tmp_reporters.push(reporter);
        } else if var.kind == VarKind::List {
            list_reporters.push(reporter);
        } else {
            variable_reporters.push(reporter);
        }
    }

    let mut variables = vec![button_xml("Make a Variable", "MAKE_A_VARIABLE")];
    variables.extend(variable_reporters);
    for how in [Assign::Set, Assign::Add, Assign::Mul, Assign::Join] {
        variables.push(sampler.stmt(Stmt::Assign {
            how,
            to: scalar_place.clone(),
            value: Expr::Num { value: 0.0 },
        }));
        variables.push(sampler.stmt(Stmt::Assign {
            how,
            to: indexed_place.clone(),
            value: Expr::Num { value: 0.0 },
        }));
    }
    variables.push(button_xml("Make a List", "MAKE_A_LIST"));
    variables.extend(list_reporters);
    variables.push(sampler.stmt(Stmt::Push {
        list: list_var.clone(),
        value: Expr::Num { value: 0.0 },
    }));
    variables.push(sampler.stmt(Stmt::Clear {
        list: list_var.clone(),
    }));
    for expr in [
        Expr::Read {
            place: indexed_place,
        },
        Expr::ListLength { list: list_var },
    ] {
        variables.push(sampler.expr(expr));
    }
    let tmp_count = tmp_reporters.len();
    if tmp_count != 0 {
        let label = if show_tmp_variables {
            format!("Hide internal variables ({tmp_count})")
        } else {
            format!("Show internal variables ({tmp_count})")
        };
        variables.push(button_xml(&label, "EZ_TOGGLE_TMP_VARIABLES"));
        if show_tmp_variables {
            variables.extend(tmp_reporters);
        }
    }

    let mut functions = Vec::new();
    for function in &project.functions {
        if function.role == FunctionRole::System {
            continue;
        }
        let output_names: Vec<&str> = function.outputs.iter().map(String::as_str).collect();
        let outputs = output_samples(project, &output_names);
        functions.push(sampler.stmt(Stmt::Call {
            function: function.name.clone(),
            args: vec![Expr::Num { value: 0.0 }; function.params.len()],
            outputs,
        }));
    }
    let mut xml = String::from("<xml>");
    push_category(&mut xml, "looks", "Easing", &easing, &[]);
    push_category(&mut xml, "pen", "Drawing", &drawing, &[]);
    push_category(&mut xml, "motion", "Motion", &motion, &[]);
    push_category(&mut xml, "control", "Control", &control, &[]);
    push_category(&mut xml, "sensing", "Sensing", &sensing, &[]);
    push_category(&mut xml, "operators", "Operators", &operators, &[]);
    push_category(&mut xml, "data", "Variables", &variables, &[]);
    push_category(
        &mut xml,
        "more",
        "My Blocks",
        &functions,
        &[("Make a Block", "MAKE_A_PROCEDURE")],
    );
    xml.push_str("</xml>");
    xml
}

fn button_xml(text: &str, key: &str) -> String {
    let mut xml = String::from("<button");
    push_attr(&mut xml, "text", text);
    push_attr(&mut xml, "callbackKey", key);
    xml.push_str("/>");
    xml
}

fn push_category(
    xml: &mut String,
    id: &str,
    name: &str,
    blocks: &[String],
    buttons: &[(&str, &str)],
) {
    xml.push_str("<category");
    push_attr(xml, "id", id);
    push_attr(xml, "name", name);
    xml.push('>');
    for (text, key) in buttons {
        xml.push_str("<button");
        push_attr(xml, "text", text);
        push_attr(xml, "callbackKey", key);
        xml.push_str("/>");
    }
    for block in blocks {
        xml.push_str(block);
    }
    xml.push_str("</category>");
}

fn push_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape_into(out, value);
    out.push('"');
}

fn escape_into(out: &mut String, value: &str) {
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(character),
        }
    }
}
