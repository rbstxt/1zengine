//! 1z 用のブロック定義 JSON を作る。

use ez_core::{BinaryOp, Builtin, Function, Param, ParamKind, Project};
use serde_json::{Map, Value, json};

use crate::schema::{
    OP_FRAME, OP_FUNCTION, OP_INIT, TIME_BIT, assign_opcode, binary_opcode, builtin_opcode,
    call_opcode, clock_key, color_bit, escape_message, is_color_start, is_time_pair, menu_bit,
};

#[derive(Clone, Copy)]
enum Shape {
    Stack,
    Hat,
    Cap,
    Round,
    Boolean,
}

pub(crate) fn definitions_json(project: &Project) -> String {
    let mut definitions = primitive_definitions();
    add_section_definitions(&mut definitions);
    add_statement_definitions(&mut definitions, project);
    add_expression_definitions(&mut definitions, project);
    add_builtin_definitions(&mut definitions, project);
    add_call_definitions(&mut definitions, project);
    serde_json::to_string(&Value::Array(definitions)).unwrap_or_else(|_| "[]".to_owned())
}

fn primitive_definitions() -> Vec<Value> {
    vec![
        json!({
            "type":"math_number",
            "message0":"%1",
            "args0":[{"type":"field_number","name":"NUM","value":"0"}],
            "output":"Number",
            "outputShape":2,
            "colour":"$textField",
            "colourSecondary":"$textField",
            "colourTertiary":"$textField",
            "colourQuaternary":"$textField"
        }),
        json!({
            "type":"text",
            "message0":"%1",
            "args0":[{"type":"field_input","name":"TEXT"}],
            "output":"String",
            "outputShape":2,
            "colour":"$textField",
            "colourSecondary":"$textField",
            "colourTertiary":"$textField",
            "colourQuaternary":"$textField"
        }),
    ]
}

fn add_section_definitions(definitions: &mut Vec<Value>) {
    definitions.push(definition(
        OP_INIT,
        rows1("init", Vec::new()),
        "control",
        Shape::Hat,
    ));
    definitions.push(definition(
        OP_FRAME,
        rows1("every frame", Vec::new()),
        "control",
        Shape::Hat,
    ));
    definitions.push(definition(
        OP_FUNCTION,
        rows1(
            "function %1 %2",
            vec![field_input("NAME", "name"), field_label("PARAMS", "")],
        ),
        "more",
        Shape::Hat,
    ));
}

fn add_statement_definitions(definitions: &mut Vec<Value>, project: &Project) {
    let vars = variable_options(project, false);
    for (how, message, indexed_message) in [
        (
            ez_core::Assign::Set,
            "set %1 to %2",
            "set item %2 of %1 to %3",
        ),
        (
            ez_core::Assign::Add,
            "change %1 by %2",
            "change item %2 of %1 by %3",
        ),
        (
            ez_core::Assign::Mul,
            "multiply %1 by %2",
            "multiply item %2 of %1 by %3",
        ),
        (
            ez_core::Assign::Join,
            "append %2 to %1",
            "append %3 to item %2 of %1",
        ),
    ] {
        definitions.push(definition(
            assign_opcode(how, false),
            rows1(message, vec![dropdown("VAR", vars.clone()), input("VALUE")]),
            "data",
            Shape::Stack,
        ));
        definitions.push(definition(
            assign_opcode(how, true),
            rows1(
                indexed_message,
                vec![
                    dropdown("VAR", vars.clone()),
                    input("INDEX"),
                    input("VALUE"),
                ],
            ),
            "data",
            Shape::Stack,
        ));
    }
    definitions.push(definition(
        "ez_push",
        rows1(
            "add %2 to %1",
            vec![dropdown("LIST", vars.clone()), input("VALUE")],
        ),
        "data",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_clear",
        rows1("delete all of %1", vec![dropdown("LIST", vars)]),
        "data",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_if",
        vec![
            ("if %1 then".to_owned(), vec![boolean_input("COND")]),
            ("%1".to_owned(), vec![statement_input("THEN")]),
        ],
        "control",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_if_else",
        vec![
            ("if %1 then".to_owned(), vec![boolean_input("COND")]),
            ("%1".to_owned(), vec![statement_input("THEN")]),
            ("else".to_owned(), Vec::new()),
            ("%1".to_owned(), vec![statement_input("ELSE")]),
        ],
        "control",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_repeat",
        vec![
            ("repeat %1".to_owned(), vec![input("TIMES")]),
            ("%1".to_owned(), vec![statement_input("BODY")]),
        ],
        "control",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_repeat_until",
        vec![
            ("repeat until %1".to_owned(), vec![boolean_input("COND")]),
            ("%1".to_owned(), vec![statement_input("BODY")]),
        ],
        "control",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_return",
        rows1("stop this script", Vec::new()),
        "control",
        Shape::Cap,
    ));
    definitions.push(definition(
        "ez_comment",
        rows1("// %1", vec![field_input("TEXT", "")]),
        "control",
        Shape::Stack,
    ));
}

fn add_expression_definitions(definitions: &mut Vec<Value>, project: &Project) {
    let vars = variable_options(project, false);
    let mut seen_params = std::collections::BTreeSet::new();
    let params: Vec<_> = project
        .functions
        .iter()
        .flat_map(|function| &function.params)
        .filter(|name| seen_params.insert(*name))
        .map(|name| (name.clone(), name.clone()))
        .collect();
    definitions.push(definition(
        "ez_bool",
        rows1(
            "%1",
            vec![dropdown(
                "VALUE",
                vec![
                    ("true".to_owned(), "true".to_owned()),
                    ("false".to_owned(), "false".to_owned()),
                ],
            )],
        ),
        "operators",
        Shape::Boolean,
    ));
    definitions.push(definition(
        "ez_var",
        rows1("%1", vec![dropdown("VAR", vars.clone())]),
        "data",
        Shape::Round,
    ));
    definitions.push(definition(
        "ez_var_at",
        rows1(
            "item %2 of %1",
            vec![dropdown("VAR", vars.clone()), input("INDEX")],
        ),
        "data",
        Shape::Round,
    ));
    definitions.push(definition(
        "ez_arg",
        rows1("%1", vec![dropdown("NAME", params)]),
        "more",
        Shape::Round,
    ));
    for clock in [
        ez_core::Clock::Beat,
        ez_core::Clock::Seconds,
        ez_core::Clock::Section,
        ez_core::Clock::Lyric,
    ] {
        definitions.push(definition(
            format!("ez_clock_{}", clock_key(clock)),
            rows1(clock_key(clock), Vec::new()),
            "sensing",
            Shape::Round,
        ));
    }
    definitions.push(definition(
        "ez_clock",
        rows1(
            "%1",
            vec![dropdown(
                "CLOCK",
                vec![
                    ("beat".to_owned(), "beat".to_owned()),
                    ("seconds".to_owned(), "seconds".to_owned()),
                    ("section".to_owned(), "section".to_owned()),
                    ("lyric".to_owned(), "lyric".to_owned()),
                ],
            )],
        ),
        "sensing",
        Shape::Round,
    ));
    for (kind, message, boolean) in [
        (BinaryOp::Add, "%1 + %2", false),
        (BinaryOp::Sub, "%1 - %2", false),
        (BinaryOp::Mul, "%1 * %2", false),
        (BinaryOp::Div, "%1 / %2", false),
        (BinaryOp::Mod, "%1 mod %2", false),
        (BinaryOp::Lt, "%1 < %2", true),
        (BinaryOp::Gt, "%1 > %2", true),
        (BinaryOp::Eq, "%1 = %2", true),
        (BinaryOp::And, "%1 and %2", true),
        (BinaryOp::Or, "%1 or %2", true),
        (BinaryOp::Join, "join %1 %2", false),
        (BinaryOp::Contains, "%1 contains %2?", true),
        (BinaryOp::LetterOf, "letter %1 of %2", false),
    ] {
        definitions.push(definition(
            binary_opcode(kind),
            rows1(
                message,
                if boolean && matches!(kind, BinaryOp::And | BinaryOp::Or) {
                    vec![boolean_input("A"), boolean_input("B")]
                } else {
                    vec![input("A"), input("B")]
                },
            ),
            "operators",
            if boolean {
                Shape::Boolean
            } else {
                Shape::Round
            },
        ));
    }
    definitions.push(definition(
        "ez_not",
        rows1("not %1", vec![boolean_input("A")]),
        "operators",
        Shape::Boolean,
    ));
    definitions.push(definition(
        "ez_round",
        rows1("round %1", vec![input("A")]),
        "operators",
        Shape::Round,
    ));
    definitions.push(definition(
        "ez_math",
        rows1(
            "%1 of %2",
            vec![
                dropdown(
                    "KIND",
                    vec![
                        ("abs".to_owned(), "abs".to_owned()),
                        ("floor".to_owned(), "floor".to_owned()),
                        ("ceiling".to_owned(), "ceiling".to_owned()),
                        ("sqrt".to_owned(), "sqrt".to_owned()),
                        ("sin".to_owned(), "sin".to_owned()),
                        ("cos".to_owned(), "cos".to_owned()),
                        ("tan".to_owned(), "tan".to_owned()),
                        ("asin".to_owned(), "asin".to_owned()),
                        ("acos".to_owned(), "acos".to_owned()),
                        ("atan".to_owned(), "atan".to_owned()),
                        ("ln".to_owned(), "ln".to_owned()),
                        ("log".to_owned(), "log".to_owned()),
                        ("e ^".to_owned(), "exp".to_owned()),
                        ("10 ^".to_owned(), "exp10".to_owned()),
                    ],
                ),
                input("A"),
            ],
        ),
        "operators",
        Shape::Round,
    ));
    definitions.push(definition(
        "ez_length",
        rows1("length of %1", vec![input("A")]),
        "operators",
        Shape::Round,
    ));
    definitions.push(definition(
        "ez_list_length",
        rows1("length of %1", vec![dropdown("LIST", vars)]),
        "data",
        Shape::Round,
    ));
}

fn add_builtin_definitions(definitions: &mut Vec<Value>, project: &Project) {
    let variable_options = variable_options(project, true);
    let costume_options = costume_options(project);
    for builtin in Builtin::ALL {
        for bits in 0..32 {
            definitions.push(definition(
                builtin_opcode(builtin, bits),
                builtin_rows(builtin, bits, &variable_options, &costume_options),
                builtin_category(builtin),
                Shape::Stack,
            ));
        }
    }
}

fn add_call_definitions(definitions: &mut Vec<Value>, project: &Project) {
    let variable_options = variable_options(project, true);
    for (index, function) in project.functions.iter().enumerate() {
        definitions.push(definition(
            call_opcode(index),
            call_rows(function, &variable_options),
            "more",
            Shape::Stack,
        ));
    }
}

fn builtin_category(builtin: Builtin) -> &'static str {
    match builtin {
        Builtin::Easing | Builtin::BatchEasing => "looks",
        Builtin::Queue
        | Builtin::HsvaQueue
        | Builtin::Effect
        | Builtin::Cbg
        | Builtin::Line
        | Builtin::Arc
        | Builtin::Shape
        | Builtin::Shockwave => "pen",
        Builtin::Rotate
        | Builtin::Distance
        | Builtin::Direction
        | Builtin::Clamp
        | Builtin::Bezier => "motion",
    }
}

fn builtin_rows(
    builtin: Builtin,
    bits: u8,
    variable_options: &[(String, String)],
    costume_options: &[(String, String)],
) -> Vec<(String, Vec<Value>)> {
    let params = builtin.params();
    let mut message = escape_message(builtin.label());
    let mut args = Vec::new();
    let mut index = 0;
    while index < params.len() {
        let param = &params[index];
        if bits & TIME_BIT != 0 && is_time_pair(params, index) {
            args.push(field_input(time_field(param), "4 – 8"));
            message.push_str(&format!(" 範囲 %{} 拍", args.len()));
            index += 2;
            continue;
        }
        if bits & color_bit(params, index) != 0 && is_color_start(params, index) {
            args.push(color_field(color_field_name(param)));
            message.push_str(&format!(" 色 %{}", args.len()));
            index += 4;
            continue;
        }
        let direct_menu = bits & menu_bit(params, index) != 0
            && matches!(param.kind, ParamKind::Choice(_) | ParamKind::Costume);
        message.push(' ');
        message.push_str(&escape_message(param.label));
        message.push_str(&format!(" %{}", args.len() + 1));
        if direct_menu {
            let options = match param.kind {
                ParamKind::Choice(choices) => choices
                    .iter()
                    .map(|choice| ((*choice).to_owned(), (*choice).to_owned()))
                    .collect(),
                ParamKind::Costume => costume_options.to_vec(),
                _ => Vec::new(),
            };
            if param.kind == ParamKind::Costume {
                args.push(search_dropdown(menu_field(param), options));
            } else {
                args.push(dropdown(menu_field(param), options));
            }
        } else if param.kind == ParamKind::Flag {
            args.push(boolean_input(param_input(param)));
        } else {
            args.push(input(param_input(param)));
        }
        index += 1;
    }
    append_outputs(&mut message, &mut args, builtin.outputs(), variable_options);
    vec![(message, args)]
}

fn call_rows(
    function: &Function,
    variable_options: &[(String, String)],
) -> Vec<(String, Vec<Value>)> {
    let mut message = escape_message(&function.name);
    let mut args = Vec::new();
    for (index, param) in function.params.iter().enumerate() {
        message.push(' ');
        message.push_str(&escape_message(param));
        message.push_str(&format!(" %{}", index + 1));
        args.push(input(format!("ARG{index}")));
    }
    append_outputs(&mut message, &mut args, &function.outputs, variable_options);
    vec![(message, args)]
}

fn append_outputs(
    message: &mut String,
    args: &mut Vec<Value>,
    outputs: &[impl AsRef<str>],
    variable_options: &[(String, String)],
) {
    for (index, output) in outputs.iter().enumerate() {
        message.push(' ');
        message.push_str(&escape_message(output.as_ref()));
        message.push_str(&format!(
            " の出力先 %{}、方法 %{}、番号 %{}",
            args.len() + 1,
            args.len() + 2,
            args.len() + 3
        ));
        args.push(dropdown(format!("OUT{index}"), variable_options.to_vec()));
        args.push(dropdown(
            format!("OUTHOW{index}"),
            vec![
                ("=".to_owned(), "set".to_owned()),
                ("+=".to_owned(), "add".to_owned()),
                ("*=".to_owned(), "mul".to_owned()),
                ("つなぐ".to_owned(), "join".to_owned()),
            ],
        ));
        args.push(input(format!("OUTINDEX{index}")));
    }
}

fn variable_options(project: &Project, include_empty: bool) -> Vec<(String, String)> {
    let mut options = Vec::new();
    if include_empty {
        options.push((String::new(), String::new()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for name in project.vars.iter().map(|var| &var.name).chain(
        project
            .functions
            .iter()
            .flat_map(|function| function.outputs.iter().chain(&function.locals)),
    ) {
        if seen.insert(name) {
            options.push((name.clone(), name.clone()));
        }
    }
    options
}

fn costume_options(project: &Project) -> Vec<(String, String)> {
    let mut options: Vec<_> = project
        .costumes
        .iter()
        .map(|costume| (costume.name.clone(), costume.name.clone()))
        .collect();
    if options.is_empty() {
        options.push((String::new(), String::new()));
    }
    options
}

pub(crate) fn param_input(param: &Param) -> String {
    format!("P_{}", param.name)
}

pub(crate) fn menu_field(param: &Param) -> String {
    format!("F_{}", param.name)
}

pub(crate) fn time_field(param: &Param) -> String {
    format!("T_{}", param.name)
}

pub(crate) fn color_field_name(param: &Param) -> String {
    format!("C_{}", param.name)
}

fn rows1(message: impl Into<String>, args: Vec<Value>) -> Vec<(String, Vec<Value>)> {
    vec![(message.into(), args)]
}

fn definition(
    opcode: impl Into<String>,
    rows: Vec<(String, Vec<Value>)>,
    category: &str,
    shape: Shape,
) -> Value {
    let mut object = Map::new();
    object.insert("type".to_owned(), json!(opcode.into()));
    for (index, (message, args)) in rows.into_iter().enumerate() {
        object.insert(format!("message{index}"), json!(message));
        object.insert(format!("args{index}"), json!(args));
    }
    object.insert("category".to_owned(), json!(category));
    let extensions: Vec<&str> = match shape {
        Shape::Stack => Vec::new(),
        Shape::Hat => vec!["shape_hat"],
        Shape::Cap => vec!["shape_end"],
        Shape::Round => vec!["output_number"],
        Shape::Boolean => vec!["output_boolean"],
    };
    object.insert("extensions".to_owned(), json!(extensions));
    Value::Object(object)
}

fn input(name: impl Into<String>) -> Value {
    json!({"type":"input_value","name":name.into()})
}

fn boolean_input(name: impl Into<String>) -> Value {
    json!({"type":"input_value","name":name.into(),"check":"Boolean"})
}

fn statement_input(name: impl Into<String>) -> Value {
    json!({"type":"input_statement","name":name.into()})
}

fn dropdown(name: impl Into<String>, options: Vec<(String, String)>) -> Value {
    json!({"type":"field_dropdown","name":name.into(),"options":options})
}

fn search_dropdown(name: impl Into<String>, options: Vec<(String, String)>) -> Value {
    json!({"type":"field_dropdown_search","name":name.into(),"options":options})
}

fn field_input(name: impl Into<String>, text: impl AsRef<str>) -> Value {
    json!({"type":"field_input","name":name.into(),"text":text.as_ref()})
}

fn field_label(name: impl Into<String>, text: impl AsRef<str>) -> Value {
    json!({"type":"field_label_serializable","name":name.into(),"text":text.as_ref()})
}

fn color_field(name: impl Into<String>) -> Value {
    json!({"type":"field_colour_slider","name":name.into(),"colour":"#ff0000ff"})
}
