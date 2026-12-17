//! 1z 用のブロック定義 JSON を作る。

use ez_core::{BinaryOp, Builtin, Function, Param, ParamKind, Project};
use serde_json::{Map, Value, json};

use crate::schema::{
    OP_FRAME, OP_FUNCTION, OP_INIT, ProcPart, TIME_BIT, assign_opcode, binary_opcode,
    builtin_opcode, call_opcode, clock_key, color_bit, escape_message, is_color_start,
    is_time_pair, menu_bit, parse_proccode,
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

fn add_statement_definitions(definitions: &mut Vec<Value>, _project: &Project) {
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
            rows1(message, vec![variable_dropdown("VAR", ""), input("VALUE")]),
            "data",
            Shape::Stack,
        ));
        definitions.push(definition(
            assign_opcode(how, true),
            rows1(
                indexed_message,
                vec![
                    variable_dropdown("VAR", "array"),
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
            vec![variable_dropdown("LIST", "list"), input("VALUE")],
        ),
        "data",
        Shape::Stack,
    ));
    definitions.push(definition(
        "ez_clear",
        rows1("delete all of %1", vec![variable_dropdown("LIST", "list")]),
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
        rows1("%1", vec![variable_getter("VAR", "")]),
        "data",
        Shape::Round,
    ));
    definitions.push(definition(
        "ez_var_at",
        rows1(
            "item %2 of %1",
            vec![variable_dropdown("VAR", "array"), input("INDEX")],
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
        rows1("length of %1", vec![variable_dropdown("LIST", "list")]),
        "data",
        Shape::Round,
    ));
}

/// 作品で実際に使う標準ブロックの形（入力のまとめ方のビット）。
pub(crate) fn builtin_forms(project: &Project) -> std::collections::HashSet<(Builtin, u8)> {
    fn collect(forms: &mut std::collections::HashSet<(Builtin, u8)>, blocks: &[ez_core::Block]) {
        use ez_core::Stmt;
        for block in blocks {
            match &block.stmt {
                Stmt::Builtin { builtin, args, .. } => {
                    forms.insert((*builtin, crate::schema::builtin_features(*builtin, args)));
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    collect(forms, then);
                    collect(forms, otherwise);
                }
                Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => collect(forms, body),
                _ => {}
            }
        }
    }
    let mut forms = std::collections::HashSet::new();
    collect(&mut forms, &project.init);
    collect(&mut forms, &project.frame);
    for function in &project.functions {
        if function.role == ez_core::FunctionRole::User {
            collect(&mut forms, &function.body);
        }
    }
    forms
}

fn add_builtin_definitions(definitions: &mut Vec<Value>, project: &Project) {
    let variable_options = variable_options(project, true);
    let costume_options = costume_options(project);
    let used_forms = builtin_forms(project);
    for builtin in Builtin::ALL {
        let mut used: std::collections::BTreeSet<u8> = used_forms
            .iter()
            .filter(|(used_builtin, _)| *used_builtin == builtin)
            .map(|(_, bits)| *bits)
            .collect();
        // パレットの既定形と、入力をすべて展開した形も編集時に使う。
        used.insert(crate::schema::builtin_features(builtin, &[]));
        used.insert(0);
        for &bits in used.iter() {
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
    let mut row = MessageRow::default();
    match builtin {
        Builtin::Queue => {
            row.label("Queue ( x ");
            param(&mut row, builtin, "x", bits, costume_options);
            row.label(" , y ");
            param(&mut row, builtin, "y", bits, costume_options);
            row.label(" ) | dir ");
            param(&mut row, builtin, "direction", bits, costume_options);
            row.label(" ° | size ");
            param(&mut row, builtin, "size", bits, costume_options);
            row.label(" % | costume ");
            param(&mut row, builtin, "costume", bits, costume_options);
            row.label(" | NoCam ");
            param(&mut row, builtin, "no_camera", bits, costume_options);
            row.label(" | NoColor ");
            param(&mut row, builtin, "no_color", bits, costume_options);
        }
        Builtin::HsvaQueue => {
            row.label("HSVA Queue ( x ");
            param(&mut row, builtin, "x", bits, costume_options);
            row.label(" , y ");
            param(&mut row, builtin, "y", bits, costume_options);
            row.label(" ) | dir ");
            param(&mut row, builtin, "direction", bits, costume_options);
            row.label(" ° | size ");
            param(&mut row, builtin, "size", bits, costume_options);
            row.label(" % | costume ");
            param(&mut row, builtin, "costume", bits, costume_options);
            row.label(" | NoCam ");
            param(&mut row, builtin, "no_camera", bits, costume_options);
            row.label(" | NoHue ");
            param(&mut row, builtin, "no_hue", bits, costume_options);
            row.label(" | ");
            param(&mut row, builtin, "h", bits, costume_options);
        }
        Builtin::Effect => {
            row.label("Effect ( Color: ");
            param(&mut row, builtin, "color", bits, costume_options);
            row.label(" Brightness: ");
            param(&mut row, builtin, "brightness", bits, costume_options);
            row.label(" Ghost: ");
            param(&mut row, builtin, "ghost", bits, costume_options);
            row.label(" Fisheye: ");
            param(&mut row, builtin, "fisheye", bits, costume_options);
            row.label(" Swirl: ");
            param(&mut row, builtin, "whirl", bits, costume_options);
            row.label(" Pixel: ");
            param(&mut row, builtin, "pixelate", bits, costume_options);
            row.label(" Mosaic: ");
            param(&mut row, builtin, "mosaic", bits, costume_options);
            row.label(" )");
        }
        Builtin::Cbg => {
            row.label("CBG: ");
            param(&mut row, builtin, "color", bits, costume_options);
            row.label(" ");
            param(&mut row, builtin, "brightness", bits, costume_options);
            row.label(" ");
            param(&mut row, builtin, "ghost", bits, costume_options);
        }
        Builtin::Easing => {
            row.label("Easing ");
            output_target(&mut row, 0, variable_options);
            row.label(" ");
            output_how(&mut row, 0);
            row.label(" | ");
            param(&mut row, builtin, "kind", bits, costume_options);
            row.label(" | st + lt ");
            param(&mut row, builtin, "start", bits, costume_options);
            row.label(" | sv ");
            param(&mut row, builtin, "from", bits, costume_options);
            row.label(" ~ ev ");
            param(&mut row, builtin, "to", bits, costume_options);
            row.label(" | Offset: ");
            param(&mut row, builtin, "offset", bits, costume_options);
            row.label(" | ");
            conditional_label(&mut row, "L_POWER", "Power: ");
            param(&mut row, builtin, "power", bits, costume_options);
            conditional_label(&mut row, "L_SPEED", "| Speed: ");
            param(&mut row, builtin, "speed", bits, costume_options);
        }
        Builtin::BatchEasing => {
            row.label("Batch Easing ");
            output_target(&mut row, 0, variable_options);
            row.label(" x ");
            param(&mut row, builtin, "count", bits, costume_options);
            row.label(" ");
            output_how(&mut row, 0);
            row.label(" | ");
            param(&mut row, builtin, "kind", bits, costume_options);
            row.label(" | st + lt ");
            param(&mut row, builtin, "start", bits, costume_options);
            row.label(" | sv ");
            param(&mut row, builtin, "from", bits, costume_options);
            row.label(" ~ ev ");
            param(&mut row, builtin, "to", bits, costume_options);
            row.label(" | Offset: ");
            param(&mut row, builtin, "offset", bits, costume_options);
            row.label(" | Step: ");
            param(&mut row, builtin, "offset_step", bits, costume_options);
            row.label(" | ");
            conditional_label(&mut row, "L_POWER", "Power: ");
            param(&mut row, builtin, "power", bits, costume_options);
            conditional_label(&mut row, "L_SPEED", "| Speed: ");
            param(&mut row, builtin, "speed", bits, costume_options);
            row.label(" | ");
            param(&mut row, builtin, "order", bits, costume_options);
            row.label(" ");
            conditional_label(&mut row, "L_OFFSET_POWER", "curve strength: ");
            param(&mut row, builtin, "offset_power", bits, costume_options);
        }
        Builtin::Line => {
            row.label("Line ( x1 ");
            param(&mut row, builtin, "x1", bits, costume_options);
            row.label(" , y1 ");
            param(&mut row, builtin, "y1", bits, costume_options);
            row.label(" ) ~ ( x2 ");
            param(&mut row, builtin, "x2", bits, costume_options);
            row.label(" , y2 ");
            param(&mut row, builtin, "y2", bits, costume_options);
            row.label(" ) | Width: ");
            param(&mut row, builtin, "width", bits, costume_options);
            row.label(" | ");
            param(&mut row, builtin, "h", bits, costume_options);
            row.label(" | Weighted ");
            param(&mut row, builtin, "weighted", bits, costume_options);
            row.label(" | Shadow ");
            param(&mut row, builtin, "shadow", bits, costume_options);
            row.label(" | NoCam ");
            param(&mut row, builtin, "no_camera", bits, costume_options);
        }
        Builtin::Shape => {
            row.label("Shape ");
            param(&mut row, builtin, "shape", bits, costume_options);
            row.label(" | ( x ");
            param(&mut row, builtin, "x", bits, costume_options);
            row.label(" , y ");
            param(&mut row, builtin, "y", bits, costume_options);
            row.label(" ) | inner ");
            param(&mut row, builtin, "inner", bits, costume_options);
            row.label(" % ~ outer ");
            param(&mut row, builtin, "outer", bits, costume_options);
            row.label(" % | dir ");
            param(&mut row, builtin, "direction", bits, costume_options);
            row.label(" ° | ");
            param(&mut row, builtin, "h", bits, costume_options);
            row.label(" | NoCam ");
            param(&mut row, builtin, "no_camera", bits, costume_options);
        }
        Builtin::Arc => {
            row.label("Arc ( x ");
            param(&mut row, builtin, "x", bits, costume_options);
            row.label(" , y ");
            param(&mut row, builtin, "y", bits, costume_options);
            row.label(" ) | start ");
            param(&mut row, builtin, "start_angle", bits, costume_options);
            row.label(" ° ~ end ");
            param(&mut row, builtin, "end_angle", bits, costume_options);
            row.label(" ° | inner ");
            param(&mut row, builtin, "inner", bits, costume_options);
            row.label(" % ~ outer ");
            param(&mut row, builtin, "outer", bits, costume_options);
            row.label(" % | ");
            param(&mut row, builtin, "h", bits, costume_options);
            row.label(" | NoCam ");
            param(&mut row, builtin, "no_camera", bits, costume_options);
        }
        Builtin::Shockwave => {
            row.label("SW ");
            param(&mut row, builtin, "start", bits, costume_options);
            row.label(" | ( x ");
            param(&mut row, builtin, "x", bits, costume_options);
            row.label(" , y ");
            param(&mut row, builtin, "y", bits, costume_options);
            row.label(" ) | dir ");
            param(&mut row, builtin, "direction", bits, costume_options);
            row.label(" ° | size ");
            param(&mut row, builtin, "size", bits, costume_options);
            row.label(" % | ");
            param(&mut row, builtin, "shape", bits, costume_options);
            row.label(" ");
            param(&mut row, builtin, "grid", bits, costume_options);
            conditional_label(&mut row, "L_GRID_PERCENT", "%");
            row.label(" | ");
            param(&mut row, builtin, "h", bits, costume_options);
            row.label(" | NoShadow ");
            param(&mut row, builtin, "no_shadow", bits, costume_options);
            row.label(" | Stroke Width: ");
            param(&mut row, builtin, "stroke_width", bits, costume_options);
            row.label(" ");
            param(&mut row, builtin, "stroke_h", bits, costume_options);
            row.label(" | NoCam ");
            param(&mut row, builtin, "no_camera", bits, costume_options);
        }
        Builtin::Rotate => {
            row.label("Rotate2D ( ");
            output_target(&mut row, 0, variable_options);
            output_how(&mut row, 0);
            row.label(" , ");
            output_target(&mut row, 1, variable_options);
            output_how(&mut row, 1);
            row.label(" ) = ");
            row.label(" ( x ");
            param(&mut row, builtin, "x", bits, costume_options);
            row.label(" , y ");
            param(&mut row, builtin, "y", bits, costume_options);
            row.label(" ) | angle ");
            param(&mut row, builtin, "angle", bits, costume_options);
            row.label(" ° , ");
            param(&mut row, builtin, "scale", bits, costume_options);
            row.label(" x scale");
        }
        Builtin::Distance => {
            row.label("Distance2D ");
            output_target(&mut row, 0, variable_options);
            row.label(" ");
            output_how(&mut row, 0);
            row.label(" ( x1 ");
            param(&mut row, builtin, "x1", bits, costume_options);
            row.label(" , y1 ");
            param(&mut row, builtin, "y1", bits, costume_options);
            row.label(" ) , ( x2 ");
            param(&mut row, builtin, "x2", bits, costume_options);
            row.label(" , y2 ");
            param(&mut row, builtin, "y2", bits, costume_options);
            row.label(" )");
        }
        Builtin::Direction => {
            row.label("Direction2D ");
            output_target(&mut row, 0, variable_options);
            row.label(" ");
            output_how(&mut row, 0);
            row.label(" ( x1 ");
            param(&mut row, builtin, "x1", bits, costume_options);
            row.label(" , y1 ");
            param(&mut row, builtin, "y1", bits, costume_options);
            row.label(" ) , ( x2 ");
            param(&mut row, builtin, "x2", bits, costume_options);
            row.label(" , y2 ");
            param(&mut row, builtin, "y2", bits, costume_options);
            row.label(" )");
        }
        Builtin::Clamp => {
            row.label("Clamp ");
            output_target(&mut row, 0, variable_options);
            row.label(" ");
            output_how(&mut row, 0);
            row.label(" value ");
            param(&mut row, builtin, "value", bits, costume_options);
            row.label(" ( min ");
            param(&mut row, builtin, "min", bits, costume_options);
            row.label(" ~ max ");
            param(&mut row, builtin, "max", bits, costume_options);
            row.label(" )");
        }
        Builtin::Bezier => {
            row.label("Bezier ( ");
            output_target(&mut row, 0, variable_options);
            output_how(&mut row, 0);
            row.label(" , ");
            output_target(&mut row, 1, variable_options);
            output_how(&mut row, 1);
            row.label(" ) = ");
            row.label(" points ");
            param(&mut row, builtin, "points", bits, costume_options);
            row.label(" | t ");
            param(&mut row, builtin, "t", bits, costume_options);
        }
    }
    vec![(row.message, row.args)]
}

#[derive(Default)]
struct MessageRow {
    message: String,
    args: Vec<Value>,
}

impl MessageRow {
    fn label(&mut self, text: &str) {
        self.message.push_str(&escape_message(text));
    }

    fn arg(&mut self, arg: Value) {
        self.args.push(arg);
        self.message.push_str(&format!("%{}", self.args.len()));
    }
}

fn param(
    row: &mut MessageRow,
    builtin: Builtin,
    name: &str,
    bits: u8,
    costume_options: &[(String, String)],
) {
    let params = builtin.params();
    let Some(index) = builtin.param_index(name) else {
        return;
    };
    let param = &params[index];
    if is_time_pair(params, index) {
        if bits & TIME_BIT != 0 {
            row.arg(field_input(time_field(param), "4 – 8"));
        } else {
            row.arg(input(param_input(param)));
            row.arg(input(param_input(&params[index + 1])));
        }
        return;
    }
    if is_color_start(params, index) {
        if bits & color_bit(params, index) != 0 {
            row.arg(color_field(color_field_name(param)));
        } else {
            row.arg(field_label(format!("L_HSVA_{}", param.name), "HSVA: "));
            for offset in 0..4 {
                row.arg(input(param_input(&params[index + offset])));
            }
        }
        return;
    }
    let direct_menu = bits & menu_bit(params, index) != 0
        && matches!(param.kind, ParamKind::Choice(_) | ParamKind::Costume);
    if direct_menu {
        let options = match param.kind {
            ParamKind::Choice(choices) => choices
                .iter()
                .map(|choice| (choice_label(builtin, choice), (*choice).to_owned()))
                .collect(),
            ParamKind::Costume => costume_options.to_vec(),
            _ => Vec::new(),
        };
        let options = if builtin == Builtin::Shockwave && param.name == "shape" {
            let mut with_grid = options.clone();
            with_grid.extend(
                options
                    .iter()
                    .map(|(label, value)| (format!("Grid {label}"), format!("grid:{value}"))),
            );
            with_grid
        } else {
            options
        };
        if param.kind == ParamKind::Costume {
            row.arg(search_dropdown(menu_field(param), options));
        } else {
            row.arg(dropdown(menu_field(param), options));
        }
    } else if param.kind == ParamKind::Flag {
        row.arg(boolean_input(param_input(param)));
    } else {
        row.arg(input(param_input(param)));
    }
}

fn choice_label(builtin: Builtin, value: &str) -> String {
    match builtin {
        Builtin::Shape => match value {
            "StarA" => "Star A".to_owned(),
            "StarB" => "Star B".to_owned(),
            _ => value.to_owned(),
        },
        Builtin::Shockwave => match value {
            "Circle" => "SW".to_owned(),
            "Half" => "1/2 SW".to_owned(),
            "Quarter" => "1/4 SW".to_owned(),
            "Eighth" => "1/8 SW".to_owned(),
            "Rect" => "RW".to_owned(),
            "Hex" => "HW".to_owned(),
            "StarA" => "Star A".to_owned(),
            "StarB" => "Star B".to_owned(),
            _ => value.to_owned(),
        },
        Builtin::BatchEasing => match value {
            "forward" => "Forward".to_owned(),
            "backward" => "Backward".to_owned(),
            "curve_in" => "Curve In".to_owned(),
            "curve_out" => "Curve Out".to_owned(),
            _ => value.to_owned(),
        },
        _ => value.to_owned(),
    }
}

fn output_target(row: &mut MessageRow, index: usize, variable_options: &[(String, String)]) {
    row.arg(dropdown(format!("OUT{index}"), variable_options.to_vec()));
    row.arg(field_label(format!("OUTIDXOPEN{index}"), "("));
    row.arg(input(format!("OUTINDEX{index}")));
    row.arg(field_label(format!("OUTIDXCLOSE{index}"), ")"));
}

fn output_how(row: &mut MessageRow, index: usize) {
    row.arg(dropdown(
        format!("OUTHOW{index}"),
        vec![
            ("=".to_owned(), "set".to_owned()),
            ("+=".to_owned(), "add".to_owned()),
            ("*=".to_owned(), "mul".to_owned()),
            ("append".to_owned(), "join".to_owned()),
        ],
    ));
}

fn conditional_label(row: &mut MessageRow, name: &str, text: &str) {
    row.arg(field_label(name, text));
}

fn call_rows(
    function: &Function,
    variable_options: &[(String, String)],
) -> Vec<(String, Vec<Value>)> {
    let mut message = String::new();
    let mut args = Vec::new();
    if let Some(template) = &function.template {
        let mut input_index = 0;
        for part in parse_proccode(template) {
            if !message.is_empty() {
                message.push(' ');
            }
            match part {
                ProcPart::Label(label) => message.push_str(&escape_message(&label)),
                ProcPart::Arg(_) => {
                    message.push_str(&format!("%{}", input_index + 1));
                    args.push(input(format!("ARG{input_index}")));
                    input_index += 1;
                }
            }
        }
        // 古いデータや不正な template で足りない引数は、これまでどおり後ろへ並べる。
        for (index, param) in function.params.iter().enumerate().skip(input_index) {
            message.push(' ');
            message.push_str(&escape_message(param));
            message.push_str(&format!(" %{}", index + 1));
            args.push(input(format!("ARG{index}")));
        }
    } else {
        message = escape_message(&function.name);
        for (index, param) in function.params.iter().enumerate() {
            message.push(' ');
            message.push_str(&escape_message(param));
            message.push_str(&format!(" %{}", index + 1));
            args.push(input(format!("ARG{index}")));
        }
    }
    append_outputs(&mut message, &mut args, &function.outputs, variable_options);
    vec![(message, args)]
}

fn append_outputs(
    message: &mut String,
    args: &mut Vec<Value>,
    outputs: &[impl AsRef<str>],
    _variable_options: &[(String, String)],
) {
    for (index, output) in outputs.iter().enumerate() {
        message.push(' ');
        message.push_str(&escape_message(output.as_ref()));
        message.push_str(&format!(
            " to %{} how %{} index %{}",
            args.len() + 1,
            args.len() + 2,
            args.len() + 3
        ));
        args.push(variable_dropdown(format!("OUT{index}"), ""));
        args.push(dropdown(
            format!("OUTHOW{index}"),
            vec![
                ("=".to_owned(), "set".to_owned()),
                ("+=".to_owned(), "add".to_owned()),
                ("*=".to_owned(), "mul".to_owned()),
                ("append".to_owned(), "join".to_owned()),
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

pub(crate) fn bool_field(param: &Param) -> String {
    format!("B_{}", param.name)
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

fn variable_dropdown(name: impl Into<String>, kind: &str) -> Value {
    json!({"type":"field_variable","name":name.into(),"variableTypes":[kind]})
}

fn variable_getter(name: impl Into<String>, kind: &str) -> Value {
    json!({"type":"field_variable_getter","name":name.into(),"variableType":kind})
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
