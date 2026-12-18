use std::collections::BTreeMap;

use ez_blocks::{
    BlockSection, delete_function, delete_variable, document_for_project, document_for_section,
    format_time_range, parse_time_range, project_from_section_workspace, project_from_workspace,
    rename_function, rename_variable,
};
use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Expr, FORMAT, Function, FunctionRole, MathOp,
    Output, Place, Project, Stage, Stmt, Timeline, Var, VarKind,
};
use rw_blocks::blocks_model::Workspace;

fn num(value: f64) -> Expr {
    Expr::Num { value }
}

fn text(value: &str) -> Expr {
    Expr::Text {
        value: value.to_owned(),
    }
}

fn bool_expr(value: bool) -> Expr {
    Expr::Bool { value }
}

fn read(name: &str) -> Expr {
    Expr::Read {
        place: Place {
            var: name.to_owned(),
            index: None,
        },
    }
}

fn read_at(name: &str, index: Expr) -> Expr {
    Expr::Read {
        place: Place {
            var: name.to_owned(),
            index: Some(Box::new(index)),
        },
    }
}

fn binary(kind: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind,
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn output(name: &str, how: Assign) -> Output {
    Output {
        to: Place {
            var: name.to_owned(),
            index: None,
        },
        how,
    }
}

fn output_at(name: &str, how: Assign) -> Output {
    Output {
        to: Place {
            var: name.to_owned(),
            index: Some(Box::new(num(2.0))),
        },
        how,
    }
}

fn builtin_args(builtin: Builtin, values: &[(&str, Expr)]) -> Vec<Option<Expr>> {
    let mut args = vec![None; builtin.params().len()];
    for (name, value) in values {
        let index = builtin.param_index(name).expect("引数がある");
        args[index] = Some(value.clone());
    }
    args
}

fn find_repeat_id(blocks: &[Block]) -> Option<BlockId> {
    for block in blocks {
        if matches!(block.stmt, Stmt::Repeat { .. }) {
            return Some(block.id);
        }
        let found = match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => find_repeat_id(then).or_else(|| find_repeat_id(otherwise)),
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => find_repeat_id(body),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn sample_project() -> Project {
    let next = std::cell::Cell::new(1);
    let block = move |stmt| {
        let id = BlockId(next.get());
        next.set(id.0 + 1);
        Block { id, stmt }
    };

    let mut easing_args = builtin_args(
        Builtin::Easing,
        &[
            ("kind", text("In")),
            ("start", num(4.0)),
            ("length", num(4.0)),
            ("from", num(0.25)),
            ("to", read("score")),
        ],
    );
    easing_args[Builtin::Easing.param_index("power").unwrap()] = Some(Expr::Math {
        kind: MathOp::Sqrt,
        a: Box::new(num(9.0)),
    });

    let hsva_args = builtin_args(
        Builtin::HsvaQueue,
        &[
            ("x", num(10.0)),
            ("y", binary(BinaryOp::Add, read("x"), num(2.0))),
            ("costume", text("dot")),
            ("no_hue", bool_expr(true)),
            ("h", num(20.0)),
            ("s", num(50.0)),
            ("v", num(80.0)),
            ("a", num(10.0)),
        ],
    );
    let queue_args = builtin_args(
        Builtin::Queue,
        &[("costume", text("dot")), ("no_color", bool_expr(false))],
    );
    let batch_args = builtin_args(
        Builtin::BatchEasing,
        &[
            ("kind", text("In")),
            ("start", num(2.0)),
            ("length", num(1.0)),
        ],
    );

    let every_expr = vec![
        num(-1.25),
        text("a & b <	c\""),
        bool_expr(true),
        read("score"),
        read_at("table", num(2.0)),
        Expr::Arg {
            name: "amount".to_owned(),
        },
        Expr::Clock {
            clock: Clock::Lyric,
        },
        binary(BinaryOp::Mod, num(8.0), num(3.0)),
        binary(BinaryOp::Lt, num(1.0), num(2.0)),
        binary(BinaryOp::And, bool_expr(true), bool_expr(false)),
        binary(BinaryOp::Join, text("a"), text("b")),
        binary(BinaryOp::Contains, text("abc"), text("b")),
        binary(BinaryOp::LetterOf, num(2.0), text("abc")),
        Expr::Not {
            a: Box::new(bool_expr(false)),
        },
        Expr::Math {
            kind: MathOp::Atan,
            a: Box::new(num(1.0)),
        },
        Expr::Length {
            a: Box::new(text("abcd")),
        },
        Expr::ListLength {
            list: "items".to_owned(),
        },
    ];

    let mut init = vec![
        block(Stmt::Comment {
            text: "コメント & <タグ>".to_owned(),
        }),
        block(Stmt::Assign {
            to: Place {
                var: "score".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: every_expr[1].clone(),
        }),
        block(Stmt::Assign {
            to: Place {
                var: "table".to_owned(),
                index: Some(Box::new(num(1.0))),
            },
            how: Assign::Add,
            value: binary(BinaryOp::Add, every_expr[4].clone(), every_expr[6].clone()),
        }),
        block(Stmt::Push {
            list: "items".to_owned(),
            value: every_expr[2].clone(),
        }),
        block(Stmt::Clear {
            list: "items".to_owned(),
        }),
    ];
    init.push(block(Stmt::If {
        cond: every_expr[8].clone(),
        then: vec![
            block(Stmt::Repeat {
                times: num(2.0),
                body: vec![
                    block(Stmt::Return),
                    block(Stmt::Call {
                        function: "system fn".to_owned(),
                        args: Vec::new(),
                        outputs: Vec::new(),
                    }),
                ],
            }),
            block(Stmt::Call {
                function: "user fn".to_owned(),
                args: vec![num(3.0), text("x")],
                outputs: vec![
                    output("score", Assign::Set),
                    output_at("table", Assign::Add),
                ],
            }),
        ],
        otherwise: vec![block(Stmt::RepeatUntil {
            cond: every_expr[9].clone(),
            body: vec![block(Stmt::Assign {
                to: Place {
                    var: "score".to_owned(),
                    index: None,
                },
                how: Assign::Join,
                value: every_expr[10].clone(),
            })],
        })],
    }));

    for kind in [
        BinaryOp::Add,
        BinaryOp::Sub,
        BinaryOp::Mul,
        BinaryOp::Div,
        BinaryOp::Mod,
        BinaryOp::Lt,
        BinaryOp::Gt,
        BinaryOp::Eq,
        BinaryOp::And,
        BinaryOp::Or,
        BinaryOp::Join,
        BinaryOp::Contains,
        BinaryOp::LetterOf,
    ] {
        init.push(block(Stmt::Assign {
            to: Place {
                var: "score".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: binary(kind, num(6.0), num(2.0)),
        }));
    }
    for kind in [
        MathOp::Abs,
        MathOp::Floor,
        MathOp::Ceiling,
        MathOp::Round,
        MathOp::Sqrt,
        MathOp::Sin,
        MathOp::Cos,
        MathOp::Tan,
        MathOp::Asin,
        MathOp::Acos,
        MathOp::Atan,
        MathOp::Ln,
        MathOp::Log,
        MathOp::Exp,
        MathOp::Exp10,
    ] {
        init.push(block(Stmt::Assign {
            to: Place {
                var: "score".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: Expr::Math {
                kind,
                a: Box::new(num(0.5)),
            },
        }));
    }

    let shockwave_args = builtin_args(
        Builtin::Shockwave,
        &[
            ("shape", text("Half")),
            ("start", num(1.5)),
            ("grid", num(20.0)),
            ("length", num(2.25)),
            ("h", num(12.34)),
            ("s", num(45.67)),
            ("v", num(89.5)),
            ("a", num(10.5)),
            ("stroke_h", num(98.76)),
            ("stroke_s", num(54.32)),
            ("stroke_v", num(21.0)),
            ("stroke_a", num(3.75)),
        ],
    );

    let frame = vec![
        block(Stmt::Builtin {
            builtin: Builtin::Easing,
            args: easing_args,
            outputs: vec![output("score", Assign::Set)],
        }),
        block(Stmt::Builtin {
            builtin: Builtin::HsvaQueue,
            args: hsva_args,
            outputs: Vec::new(),
        }),
        block(Stmt::Builtin {
            builtin: Builtin::Queue,
            args: queue_args,
            outputs: Vec::new(),
        }),
        block(Stmt::Builtin {
            builtin: Builtin::Shockwave,
            args: shockwave_args,
            outputs: Vec::new(),
        }),
        block(Stmt::Builtin {
            builtin: Builtin::BatchEasing,
            args: batch_args,
            outputs: Vec::new(),
        }),
        block(Stmt::Assign {
            to: Place {
                var: "score".to_owned(),
                index: None,
            },
            how: Assign::Mul,
            value: binary(
                BinaryOp::Div,
                every_expr[11].clone(),
                binary(BinaryOp::Or, every_expr[12].clone(), bool_expr(false)),
            ),
        }),
        block(Stmt::Call {
            function: "library fn".to_owned(),
            args: Vec::new(),
            outputs: Vec::new(),
        }),
        block(Stmt::Call {
            function: "system fn".to_owned(),
            args: Vec::new(),
            outputs: Vec::new(),
        }),
        block(Stmt::Call {
            function: "system fn".to_owned(),
            args: Vec::new(),
            outputs: Vec::new(),
        }),
    ];

    let user_body = vec![
        block(Stmt::Assign {
            to: Place {
                var: "local".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: every_expr[5].clone(),
        }),
        block(Stmt::Assign {
            to: Place {
                var: "out".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: binary(
                BinaryOp::Sub,
                every_expr[13].clone(),
                Expr::Math {
                    kind: MathOp::Floor,
                    a: Box::new(every_expr[14].clone()),
                },
            ),
        }),
        block(Stmt::Assign {
            to: Place {
                var: "out2".to_owned(),
                index: None,
            },
            how: Assign::Set,
            value: every_expr[15].clone(),
        }),
    ];

    Project {
        format: FORMAT,
        name: "roundtrip".to_owned(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 60.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 16.0,
            music: None,
            sync: vec![1.0, 2.5],
            sections: Vec::new(),
            lyrics: Vec::new(),
        },
        vars: vec![
            Var {
                name: "score".to_owned(),
                kind: VarKind::Scalar,
            },
            Var {
                name: "table".to_owned(),
                kind: VarKind::Array { len: 4 },
            },
            Var {
                name: "items".to_owned(),
                kind: VarKind::List,
            },
        ],
        functions: vec![
            Function {
                name: "system fn".to_owned(),
                params: Vec::new(),
                template: None,
                outputs: Vec::new(),
                locals: Vec::new(),
                body: vec![Block {
                    id: BlockId(900),
                    stmt: Stmt::Return,
                }],
                role: FunctionRole::System,
            },
            Function {
                name: "user fn".to_owned(),
                params: vec!["amount".to_owned(), "word".to_owned()],
                template: None,
                outputs: vec!["out".to_owned(), "out2".to_owned()],
                locals: vec!["local".to_owned()],
                body: user_body,
                role: FunctionRole::User,
            },
            Function {
                name: "library fn".to_owned(),
                params: Vec::new(),
                template: None,
                outputs: Vec::new(),
                locals: Vec::new(),
                body: vec![Block {
                    id: BlockId(901),
                    stmt: Stmt::Comment {
                        text: "hidden".to_owned(),
                    },
                }],
                role: FunctionRole::Library,
            },
        ],
        init,
        frame,
        costumes: vec![ez_core::Costume {
            group: None,
            name: "dot".to_owned(),
            file: "dot.svg".to_owned(),
            center: [0.0, 0.0],
            size: [10.0, 10.0],
        }],
        sounds: Vec::new(),
    }
}

fn single_builtin_project(builtin: Builtin, args: Vec<Option<Expr>>) -> Project {
    let mut project = sample_project();
    project.init.clear();
    project.functions.clear();
    project.frame = vec![Block {
        id: BlockId(1),
        stmt: Stmt::Builtin {
            builtin,
            args,
            outputs: Vec::new(),
        },
    }];
    project
}

fn roundtrip(project: &Project) -> (Project, BTreeMap<String, BlockId>, Workspace) {
    let document = document_for_project(project, &BTreeMap::new());
    let workspace = Workspace::parse(&document.workspace_xml).expect("ワークスペース XML が読める");
    let (roundtrip, ids) = project_from_workspace(&workspace, project, &BTreeMap::new());
    (roundtrip, ids, workspace)
}

#[test]
fn project_roundtrip_is_exact() {
    let project = sample_project();
    let (roundtrip, _, _) = roundtrip(&project);
    assert_eq!(roundtrip, project);
    let document = document_for_project(&project, &BTreeMap::new());
    assert!(
        document
            .definitions_json
            .contains("set item %2 of %1 to %3")
    );
    let definitions: serde_json::Value =
        serde_json::from_str(&document.definitions_json).expect("定義 JSON が読める");
    let easing = definitions
        .as_array()
        .expect("定義は配列")
        .iter()
        .find(|definition| {
            definition["type"]
                .as_str()
                .is_some_and(|opcode| opcode.starts_with("ez_builtin_easing_"))
        })
        .expect("Easing の定義がある");
    assert!(
        easing["message0"]
            .as_str()
            .expect("文面がある")
            .starts_with("Easing %1%2%3%4 %5")
    );
    for opcode in ["ez_if", "ez_if_else", "ez_round"] {
        assert!(
            document
                .toolbox_xml
                .contains(&format!(r#"type="{opcode}""#))
        );
    }
    assert!(document.definitions_json.contains("Grid SW"));
    assert!(document.definitions_json.contains("1/2 SW"));
    assert!(document.definitions_json.contains("Curve In"));
    assert!(!document.toolbox_xml.contains(r#"<block type="ez_bool""#));
}

#[test]
fn empty_boolean_inputs_roundtrip_as_empty() {
    let mut project = sample_project();
    project.init = Vec::new();
    project.functions = Vec::new();
    project.frame = vec![
        Block {
            id: BlockId(1000),
            stmt: Stmt::If {
                cond: text(""),
                then: Vec::new(),
                otherwise: Vec::new(),
            },
        },
        Block {
            id: BlockId(1001),
            stmt: Stmt::RepeatUntil {
                cond: text(""),
                body: Vec::new(),
            },
        },
        Block {
            id: BlockId(1002),
            stmt: Stmt::Assign {
                to: Place {
                    var: "score".to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: binary(
                    BinaryOp::And,
                    text(""),
                    Expr::Not {
                        a: Box::new(text("")),
                    },
                ),
            },
        },
    ];
    let document = document_for_project(&project, &BTreeMap::new());
    assert_eq!(
        document
            .workspace_xml
            .matches(r#"<value name="COND"></value>"#)
            .count(),
        2
    );
    assert!(!document.workspace_xml.contains(r#"type="ez_bool""#));
    assert_eq!(
        document
            .toolbox_xml
            .matches(r#"<value name="COND"></value>"#)
            .count(),
        3
    );
    assert!(!document.toolbox_xml.contains(r#"type="ez_bool""#));
    let (roundtrip, _, _) = roundtrip(&project);
    assert_eq!(roundtrip, project);
}

#[test]
fn explicit_boolean_constants_roundtrip_in_boolean_inputs() {
    let mut project = sample_project();
    project.init = Vec::new();
    project.functions = Vec::new();
    project.frame = vec![
        Block {
            id: BlockId(1000),
            stmt: Stmt::If {
                cond: bool_expr(true),
                then: Vec::new(),
                otherwise: Vec::new(),
            },
        },
        Block {
            id: BlockId(1001),
            stmt: Stmt::RepeatUntil {
                cond: bool_expr(false),
                body: Vec::new(),
            },
        },
        Block {
            id: BlockId(1002),
            stmt: Stmt::Assign {
                to: Place {
                    var: "score".to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: binary(
                    BinaryOp::And,
                    bool_expr(true),
                    Expr::Not {
                        a: Box::new(bool_expr(false)),
                    },
                ),
            },
        },
    ];
    let document = document_for_project(&project, &BTreeMap::new());
    assert_eq!(
        document
            .workspace_xml
            .matches(r#"type="ez_bool""#)
            .count(),
        4
    );
    let (roundtrip, _, _) = roundtrip(&project);
    assert_eq!(roundtrip, project);
}

#[test]
fn every_standard_block_roundtrips_with_omitted_and_explicit_arguments() {
    for builtin in Builtin::ALL {
        let omitted = single_builtin_project(builtin, vec![None; builtin.params().len()]);
        let (omitted_roundtrip, _, _) = roundtrip(&omitted);
        assert_eq!(
            omitted_roundtrip,
            omitted,
            "{} の省略引数が変わる",
            builtin.label()
        );

        let args = builtin
            .params()
            .iter()
            .map(|param| {
                Some(match param.default {
                    ez_core::builtin::DefaultValue::Num(value) => num(value),
                    ez_core::builtin::DefaultValue::Text(value) => text(value),
                    ez_core::builtin::DefaultValue::Flag(value) => bool_expr(value),
                })
            })
            .collect();
        let explicit = single_builtin_project(builtin, args);
        let (explicit_roundtrip, _, _) = roundtrip(&explicit);
        assert_eq!(
            explicit_roundtrip,
            explicit,
            "{} の明示引数が変わる",
            builtin.label()
        );
    }
}

#[test]
fn grid_shape_choice_preserves_grid_width() {
    let project = sample_project();
    let (roundtrip, _, workspace) = roundtrip(&project);
    assert_eq!(roundtrip, project);
    let shockwave = workspace
        .blocks
        .values()
        .find(|block| block.opcode.starts_with("ez_builtin_shockwave_"))
        .expect("SW がある");
    assert_eq!(
        shockwave
            .fields
            .get("F_shape")
            .map(|field| field.text.as_str()),
        Some("grid:Half")
    );
}

#[test]
fn grid_expression_shows_grid_and_survives_shape_change() {
    let builtin = Builtin::Shockwave;
    let project = single_builtin_project(
        builtin,
        builtin_args(
            builtin,
            &[("shape", text("Circle")), ("grid", read("score"))],
        ),
    );
    let (saved, _, workspace) = roundtrip(&project);
    assert_eq!(saved, project);
    let block = workspace
        .blocks
        .values()
        .find(|block| block.opcode.starts_with("ez_builtin_shockwave_"))
        .expect("SW がある");
    assert_eq!(
        block.fields.get("F_shape").map(|field| field.text.as_str()),
        Some("grid:Circle")
    );

    let (_, _, mut changed) = roundtrip(&project);
    changed
        .blocks
        .get_mut("b1")
        .unwrap()
        .fields
        .get_mut("F_shape")
        .unwrap()
        .text = "Circle".into();
    let (saved, _) = project_from_workspace(&changed, &project, &BTreeMap::new());
    let Stmt::Builtin { args, .. } = &saved.frame[0].stmt else {
        unreachable!();
    };
    assert_eq!(
        args[builtin.param_index("grid").unwrap()],
        Some(read("score")),
        "式を捨てない"
    );
    assert_eq!(
        args[builtin.param_index("shape").unwrap()],
        Some(text("Circle"))
    );
}

#[test]
fn pasted_builtin_form_gets_a_definition() {
    let donor_builtin = Builtin::Shockwave;
    let donor = single_builtin_project(
        donor_builtin,
        builtin_args(
            donor_builtin,
            &[
                ("shape", text("Circle")),
                ("grid", read("score")),
                ("h", read("score")),
            ],
        ),
    );
    let (_, _, donor_workspace) = roundtrip(&donor);
    let donor_opcode = donor_workspace
        .blocks
        .values()
        .find(|block| block.opcode.starts_with("ez_builtin_shockwave_"))
        .expect("SW がある")
        .opcode
        .clone();
    let mut base =
        single_builtin_project(Builtin::Queue, vec![None; Builtin::Queue.params().len()]);
    let base_document = document_for_project(&base, &BTreeMap::new());
    assert!(!base_document.definitions_json.contains(&donor_opcode));
    // 貼り付けで作品に入った形の定義が送られる。
    base.frame.push(donor.frame[0].clone());
    let pasted = document_for_project(&base, &BTreeMap::new());
    assert!(pasted.definitions_json.contains(&donor_opcode));
}

#[test]
fn clocks_are_separate_blocks_and_lyric_stays_out_of_the_palette() {
    let project = sample_project();
    let document = document_for_project(&project, &BTreeMap::new());
    assert!(document.workspace_xml.contains(r#"type="ez_clock_lyric""#));
    assert!(
        document
            .definitions_json
            .contains(r#""type":"ez_clock_beat""#)
    );
    assert!(
        document
            .definitions_json
            .contains(r#""type":"ez_clock_seconds""#)
    );
    assert!(
        document
            .definitions_json
            .contains(r#""type":"ez_clock_section""#)
    );
    assert!(!document.toolbox_xml.contains(r#"type="ez_clock_lyric""#));
    let sensing = document
        .toolbox_xml
        .split(r#"<category id="sensing""#)
        .nth(1)
        .and_then(|rest| rest.split("</category>").next())
        .expect("Sensing カテゴリがある");
    for opcode in ["ez_clock_beat", "ez_clock_seconds", "ez_clock_section"] {
        assert!(sensing.contains(opcode), "{opcode} がパレットにない");
    }
}

#[test]
fn optional_inputs_can_be_omitted_and_made_explicit() {
    let mut project = sample_project();
    let queue_index = project
        .frame
        .iter()
        .position(|block| {
            matches!(
                &block.stmt,
                Stmt::Builtin {
                    builtin: Builtin::Queue,
                    ..
                }
            )
        })
        .expect("Queue がある");
    let x_index = Builtin::Queue.param_index("x").expect("x がある");
    let Stmt::Builtin { args, .. } = &mut project.frame[queue_index].stmt else {
        unreachable!();
    };
    args[x_index] = Some(num(5.0));

    let document = document_for_project(&project, &BTreeMap::new());
    let mut workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
    let queue = workspace
        .blocks
        .values()
        .find(|block| {
            block.opcode.starts_with("ez_builtin_queue_")
                && block.inputs.get("P_x").is_some_and(|input| {
                    input
                        .shadow
                        .as_ref()
                        .is_some_and(|id| workspace.blocks[id].fields["NUM"].text == "5")
                })
        })
        .expect("明示した値が入力欄に入っている");
    // 値ブロックとして置くと、本家より高く描かれる。
    assert!(queue.inputs["P_x"].active.is_none());
    let shadow = queue.inputs["P_x"].shadow.clone().expect("入力欄がある");
    let (roundtrip, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let Stmt::Builtin { args, .. } = &roundtrip.frame[queue_index].stmt else {
        unreachable!();
    };
    assert_eq!(args[x_index], Some(num(5.0)));

    let Stmt::Builtin { args, .. } = &mut project.frame[queue_index].stmt else {
        unreachable!();
    };
    args[x_index] = None;
    let document = document_for_project(&project, &BTreeMap::new());
    workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
    assert!(workspace.blocks[&shadow].attrs.contains_key("ez_none"));
    let (roundtrip, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let Stmt::Builtin { args, .. } = &roundtrip.frame[queue_index].stmt else {
        unreachable!();
    };
    assert!(args[x_index].is_none());
}

#[test]
fn constant_output_indexes_are_shadow_inputs() {
    let mut project = single_builtin_project(Builtin::Rotate, vec![]);
    let Stmt::Builtin { outputs, .. } = &mut project.frame[0].stmt else {
        unreachable!();
    };
    *outputs = vec![
        output_at("table", Assign::Set),
        Output {
            to: Place {
                var: "table".to_owned(),
                index: Some(Box::new(read("score"))),
            },
            how: Assign::Set,
        },
    ];

    let (roundtrip, _, workspace) = roundtrip(&project);
    assert_eq!(roundtrip, project);
    let block = workspace
        .blocks
        .values()
        .find(|block| block.opcode.starts_with("ez_builtin_rotate_"))
        .expect("Rotate2D がある");
    let constant = block.inputs.get("OUTINDEX0").expect("添字の入力がある");
    assert!(constant.active.is_none());
    let shadow = constant.shadow.as_ref().expect("定数は入力欄として置く");
    assert!(workspace.blocks[shadow].shadow);
    assert_eq!(workspace.blocks[shadow].fields["NUM"].text, "2");
    let expression = block
        .inputs
        .get("OUTINDEX1")
        .expect("2つ目の添字の入力がある");
    let fallback = expression
        .shadow
        .as_ref()
        .expect("式を外しても添字 1 に戻る");
    assert_eq!(workspace.blocks[fallback].fields["NUM"].text, "1");
    assert!(expression.active.is_some());
}

#[test]
fn system_calls_are_hidden_and_preserved() {
    let project = sample_project();
    let document = document_for_project(&project, &BTreeMap::new());
    assert!(!document.workspace_xml.contains("system fn"));
    assert!(document.workspace_xml.contains("library fn"));
    assert!(!document.workspace_xml.contains("hidden"));
    let workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
    let (roundtrip, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    assert_eq!(roundtrip, project);
    assert!(matches!(
        roundtrip.frame.last().map(|block| &block.stmt),
        Some(Stmt::Call { function, .. }) if function == "system fn"
    ));
}

#[test]
fn detaching_a_control_block_keeps_hidden_system_calls_inside() {
    let project = sample_project();
    let repeat = find_repeat_id(&project.init).expect("Repeat がある");
    let internal = format!("b{}", repeat.0);
    let document = document_for_project(&project, &BTreeMap::new());
    let mut workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
    let parent = workspace
        .blocks
        .iter()
        .find_map(|(id, block)| {
            block
                .inputs
                .values()
                .any(|input| input.active.as_deref() == Some(internal.as_str()))
                .then(|| id.clone())
        })
        .expect("Repeat の親がある");
    workspace
        .blocks
        .get_mut(&parent)
        .expect("親ブロックがある")
        .inputs
        .values_mut()
        .find(|input| input.active.as_deref() == Some(internal.as_str()))
        .expect("入力がある")
        .active = None;
    workspace.roots.push(internal);

    let (roundtrip, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let repeat_block = roundtrip
        .frame
        .iter()
        .find(|block| block.id == repeat)
        .expect("外した Repeat が残る");
    let Stmt::Repeat { body, .. } = &repeat_block.stmt else {
        unreachable!();
    };
    assert!(body.iter().any(
        |block| matches!(&block.stmt, Stmt::Call { function, .. } if function == "system fn")
    ));
}

#[test]
fn time_range_is_one_field_and_expression_start_stays_an_input() {
    let project = sample_project();
    let (_, _, workspace) = roundtrip(&project);
    let easing = project.frame[0].id;
    let block = &workspace.blocks[&format!("b{}", easing.0)];
    assert!(block.opcode.ends_with("_5"));
    assert_eq!(block.fields["T_start"].text, format_time_range(4.0, 4.0));
    assert_eq!(
        parse_time_range(&block.fields["T_start"].text),
        Some((4.0, 4.0))
    );
    assert_eq!(format_time_range(5.15, 2.2), "5.15 – 7.35");
    assert_eq!(parse_time_range("1.5-3"), Some((1.5, 1.5)));
    assert_eq!(parse_time_range("-2--1"), Some((-2.0, 1.0)));
    assert_eq!(parse_time_range("1e-3-2"), Some((1e-3, 2.0 - 1e-3)));

    let mut changed = project.clone();
    let Stmt::Builtin { args, .. } = &mut changed.frame[0].stmt else {
        panic!("Easing がある");
    };
    let start = Builtin::Easing.param_index("start").unwrap();
    args[start] = Some(binary(BinaryOp::Add, num(1.0), num(1.0)));
    let document = document_for_project(&changed, &BTreeMap::new());
    let workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
    let block = &workspace.blocks[&format!("b{}", easing.0)];
    assert!(block.opcode.ends_with("_4"));
    assert!(block.inputs.contains_key("P_start"));
    let (roundtrip, _) = project_from_workspace(&workspace, &changed, &BTreeMap::new());
    assert_eq!(roundtrip, changed);
}

#[test]
fn editing_the_time_field_updates_start_and_length() {
    let project = sample_project();
    let document = document_for_project(&project, &BTreeMap::new());
    let original = format_time_range(4.0, 4.0);
    let xml = document
        .workspace_xml
        .replace(&format!(">{original}</field>"), ">5 – 9</field>");
    assert_ne!(xml, document.workspace_xml);
    let workspace = Workspace::parse(&xml).expect("XML が読める");
    let (changed, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let Stmt::Builtin { builtin, args, .. } = &changed.frame[0].stmt else {
        panic!("Easing がある");
    };
    assert_eq!(*builtin, Builtin::Easing);
    let start = Builtin::Easing.param_index("start").unwrap();
    let length = Builtin::Easing.param_index("length").unwrap();
    assert_eq!(args[start], Some(num(5.0)));
    assert_eq!(args[length], Some(num(4.0)));

    let xml = document
        .workspace_xml
        .replace(&format!(">{original}</field>"), ">読めない範囲</field>");
    assert_ne!(xml, document.workspace_xml);
    let workspace = Workspace::parse(&xml).expect("XML が読める");
    let (unchanged, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    assert_eq!(unchanged, project);
}

#[test]
fn renaming_a_function_hat_updates_calls() {
    let project = sample_project();
    let document = document_for_project(&project, &BTreeMap::new());
    let xml = document.workspace_xml.replace(
        r#"proccode="user fn %s %s""#,
        r#"proccode="renamed fn %s %s""#,
    );
    assert_ne!(xml, document.workspace_xml);
    let workspace = Workspace::parse(&xml).expect("XML が読める");
    let (changed, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    assert!(changed.functions.iter().any(|function| {
        function.role == FunctionRole::User && function.name == "renamed fn amount word"
    }));
    let calls_renamed = changed.init.iter().any(|block| {
        let Stmt::If { then, .. } = &block.stmt else {
            return false;
        };
        then.iter().any(|block| {
            matches!(&block.stmt, Stmt::Call { function, .. } if function == "renamed fn amount word")
        })
    });
    assert!(calls_renamed);
}

#[test]
fn rename_updates_every_use() {
    let mut project = sample_project();
    rename_variable(&mut project, "score", "total").unwrap();
    let serialized = serde_json::to_string(&project).unwrap();
    assert!(serialized.contains("total"));
    assert!(!serialized.contains("\"score\""));

    rename_function(&mut project, "user fn", "renamed fn").unwrap();
    let serialized = serde_json::to_string(&project).unwrap();
    assert!(serialized.contains("renamed fn"));
    assert!(!serialized.contains("user fn"));
}

#[test]
fn delete_refuses_a_used_variable() {
    let mut project = sample_project();
    assert!(delete_variable(&mut project, "score").is_err());
    assert!(project.vars.iter().any(|var| var.name == "score"));

    project.vars.push(Var {
        name: "camera.x".to_owned(),
        kind: VarKind::Scalar,
    });
    assert!(delete_variable(&mut project, "camera.x").is_err());
    assert!(rename_variable(&mut project, "camera.x", "camera2.x").is_err());
    assert!(delete_function(&mut project, "library fn").is_err());
    assert!(rename_function(&mut project, "system fn", "visible fn").is_err());
}

#[test]
fn new_internal_ids_get_fresh_stable_project_ids() {
    let mut project = sample_project();
    project.init.truncate(1);
    project.frame.clear();
    project.functions[1].body.clear();
    let document = document_for_project(&project, &BTreeMap::new());
    let xml = document.workspace_xml.replace("id=\"b1\"", "id=\"copied\"");
    let workspace = Workspace::parse(&xml).expect("XML が読める");
    let (first, ids) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let assigned = first.init[0].id;
    assert_ne!(assigned, BlockId(1));
    assert!(assigned.0 > 901);

    let (second, _) = project_from_workspace(&workspace, &first, &ids);
    assert_eq!(second.init[0].id, assigned);
}

#[test]
fn section_roundtrip_preserves_the_sections_that_are_not_open() {
    let project = sample_project();
    for section in [
        BlockSection::Init,
        BlockSection::Frame,
        BlockSection::Function(1),
    ] {
        let document = document_for_section(&project, section, &BTreeMap::new());
        let workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
        let (roundtrip, _) =
            project_from_section_workspace(&workspace, &project, &BTreeMap::new(), section);
        assert_eq!(roundtrip, project);
    }

    let init = document_for_section(&project, BlockSection::Init, &BTreeMap::new());
    assert!(init.workspace_xml.contains(r#"type="ez_init""#));
    assert!(!init.workspace_xml.contains(r#"type="ez_frame""#));
    assert!(!init.workspace_xml.contains(r#"type="ez_function""#));
}

#[test]
fn renaming_a_function_in_its_section_updates_calls_elsewhere() {
    let project = sample_project();
    let section = BlockSection::Function(1);
    let document = document_for_section(&project, section, &BTreeMap::new());
    let xml = document.workspace_xml.replace(
        r#"proccode="user fn %s %s""#,
        r#"proccode="section rename %s %s""#,
    );
    assert_ne!(xml, document.workspace_xml);
    let workspace = Workspace::parse(&xml).expect("XML が読める");
    let (changed, _) =
        project_from_section_workspace(&workspace, &project, &BTreeMap::new(), section);
    assert!(
        changed
            .functions
            .iter()
            .any(|function| function.name == "section rename amount word")
    );
    let calls_renamed = changed.init.iter().any(|block| {
        let Stmt::If { then, .. } = &block.stmt else {
            return false;
        };
        then.iter().any(|block| {
            matches!(&block.stmt, Stmt::Call { function, .. } if function == "section rename amount word")
        })
    });
    assert!(calls_renamed);
}

#[test]
fn template_survives_a_section_roundtrip() {
    let mut project = sample_project();
    let function = project
        .functions
        .iter_mut()
        .find(|function| function.name == "user fn")
        .expect("user fn");
    function.template = Some("Line ( %s , %s )".to_owned());
    function.name = "Line ( amount , word )".to_owned();
    let section = BlockSection::Function(1);
    let document = document_for_section(&project, section, &BTreeMap::new());
    assert!(document.workspace_xml.contains("Line ( %s , %s )"));
    assert!(!document.workspace_xml.contains("ezgenerated"));
    let workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
    let (roundtrip, _) =
        project_from_section_workspace(&workspace, &project, &BTreeMap::new(), section);
    assert_eq!(
        roundtrip.functions[1].template,
        project.functions[1].template
    );
    assert_eq!(roundtrip.functions[1].name, project.functions[1].name);
    assert_eq!(roundtrip.functions[1].params, project.functions[1].params);
}

#[test]
fn editing_a_generated_hat_without_changes_keeps_the_short_name() {
    let project = sample_project();
    let section = BlockSection::Function(1);
    let document = document_for_section(&project, section, &BTreeMap::new());
    // 編集ダイアログで閉じたときと同じく、ezgenerated と ezname が落ちた形。
    let xml = document
        .workspace_xml
        .replace(r#" ezgenerated="1" ezname="user fn""#, "");
    assert_ne!(xml, document.workspace_xml);
    let workspace = Workspace::parse(&xml).expect("XML が読める");
    let (roundtrip, _) =
        project_from_section_workspace(&workspace, &project, &BTreeMap::new(), section);
    assert_eq!(roundtrip, project);
}

#[test]
fn builtin_definitions_match_the_workspace_and_palette() {
    for builtin in Builtin::ALL {
        let project = single_builtin_project(builtin, Vec::new());
        let document = document_for_project(&project, &BTreeMap::new());
        let (saved, _, workspace) = roundtrip(&project);
        assert_eq!(saved, project);
        let block = &workspace.blocks["b1"];
        let definitions: Vec<serde_json::Value> =
            serde_json::from_str(&document.definitions_json).unwrap();
        let def = definitions
            .iter()
            .find(|def| def["type"] == block.opcode)
            .unwrap();
        let message = def["message0"].as_str().unwrap();
        let args = def["args0"].as_array().unwrap();
        let names: Vec<_> = args
            .iter()
            .map(|arg| arg["name"].as_str().unwrap())
            .collect();
        let palette = document
            .toolbox_xml
            .split_once(&format!(r#"type="{}""#, block.opcode))
            .unwrap()
            .1;
        let palette = palette.split("</block>").next().unwrap();
        for name in block.inputs.keys() {
            if builtin == Builtin::Shockwave && name == "P_length" {
                assert!(!names.contains(&"P_length"));
            } else {
                assert!(names.contains(&name.as_str()), "{builtin:?} {name}");
            }
        }
        for (index, arg) in args.iter().enumerate() {
            let name = names[index];
            if name.starts_with("C_") {
                assert_eq!(arg["type"], "field_colour_slider");
                assert_eq!(block.fields[name].text, "#ffffffff");
                assert!(palette.contains(&format!(r#"<field name="{name}">#ffffffff</field>"#)));
            }
            if arg["check"] == "Boolean" {
                let field = format!("B_{}", name.strip_prefix("P_").unwrap());
                assert_eq!(block.fields[&field].text, "false");
                assert!(!block.inputs.contains_key(name));
            }
        }
        if !builtin.outputs().is_empty() {
            assert_eq!(
                &names[..4],
                &["OUT0", "OUTIDXOPEN0", "OUTINDEX0", "OUTIDXCLOSE0"]
            );
            assert!(message.starts_with(&format!("{} ", builtin.label())));
        }
        if builtin.outputs().len() == 2 {
            assert_eq!(names[5], "OUT1");
            assert!(message.contains("( %1%2%3%4%5 , %6%7%8%9%10 ) = "));
        }
        assert_eq!(
            names.contains(&"T_start"),
            matches!(builtin, Builtin::Easing | Builtin::BatchEasing)
        );
        if builtin == Builtin::Shockwave {
            assert_eq!(names[0], "P_start");
            assert!(names.contains(&"C_h") && names.contains(&"C_stroke_h"));
        }
    }
}

#[test]
fn builtin_labels_have_no_input_names() {
    let project = sample_project();
    let document = document_for_project(&project, &BTreeMap::new());
    let definitions: Vec<serde_json::Value> =
        serde_json::from_str(&document.definitions_json).unwrap();
    for def in &definitions {
        let kind = def["type"].as_str().unwrap_or_default();
        if !kind.starts_with("ez_builtin_") {
            continue;
        }
        let message = def["message0"].as_str().unwrap_or_default();
        for word in [
            "st + lt", " sv ", " ev ", "( x", ", y", " x1", " y1", " x2", " y2", "dir ", "size ",
            "costume", "inner", "outer", "angle", "scale", " points", " | t ", "min ", "max ",
            "value ", "| start", "| end",
        ] {
            assert!(!message.contains(word), "{kind} {message} に {word}");
        }
    }
}

#[test]
fn palette_sample_output_avoids_tmp_vars() {
    let mut project = single_builtin_project(Builtin::Easing, Vec::new());
    project.vars = vec![
        Var {
            name: "tmp.341".to_owned(),
            kind: VarKind::Scalar,
        },
        Var {
            name: "score".to_owned(),
            kind: VarKind::Scalar,
        },
    ];
    let document = document_for_project(&project, &BTreeMap::new());
    assert!(document.toolbox_xml.contains(r#"name="OUT0">score<"#));
    assert!(!document.toolbox_xml.contains(r#"name="OUT0">tmp.341<"#));
}

#[test]
fn conditional_values_and_output_modes_survive_edits() {
    for (builtin, values) in [
        (
            Builtin::Shockwave,
            vec![
                ("length", read("score")),
                ("shape", read("score")),
                ("grid", num(12.5)),
            ],
        ),
        (
            Builtin::BatchEasing,
            vec![("speed", num(2.5)), ("offset_power", read("score"))],
        ),
        (Builtin::Queue, vec![("costume", text("grid:dot"))]),
        (Builtin::Rotate, vec![]),
        (Builtin::Bezier, vec![]),
    ] {
        let mut project = single_builtin_project(builtin, builtin_args(builtin, &values));
        if let Stmt::Builtin { outputs, .. } = &mut project.frame[0].stmt
            && builtin.outputs().len() == 2
        {
            *outputs = vec![
                output_at("table", Assign::Set),
                output_at("items", Assign::Mul),
            ];
        }
        let (saved, _, _) = roundtrip(&project);
        assert_eq!(saved, project);
    }
}

#[test]
fn checkbox_and_stroke_color_can_be_edited_after_omitting_arguments() {
    let builtin = Builtin::Shockwave;
    let project = single_builtin_project(builtin, vec![None, Some(num(4.0)), Some(num(7.0))]);
    let (_, _, mut workspace) = roundtrip(&project);
    let block = workspace.blocks.get_mut("b1").unwrap();
    block.fields.get_mut("B_no_shadow").unwrap().text = "true".into();
    block.fields.get_mut("C_stroke_h").unwrap().text = "#00ffff00".into();
    block.fields.get_mut("F_shape").unwrap().text = "grid:Rect".into();
    let (saved, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let Stmt::Builtin { args, .. } = &saved.frame[0].stmt else {
        unreachable!()
    };
    assert_eq!(
        *args,
        builtin_args(
            builtin,
            &[
                ("shape", text("Rect")),
                ("start", num(4.0)),
                ("length", num(7.0)),
                ("grid", num(10.0)),
                ("no_shadow", bool_expr(true)),
                ("stroke_h", num(50.0)),
                ("stroke_s", num(100.0)),
                ("stroke_v", num(100.0)),
                ("stroke_a", num(100.0)),
            ]
        )[..=builtin.param_index("stroke_a").unwrap()]
    );
    assert_eq!(roundtrip(&saved).0, saved);
}

#[test]
fn boolean_reporter_can_be_removed_to_restore_the_checkbox() {
    let builtin = Builtin::Line;
    let args = builtin_args(
        builtin,
        &[("weighted", binary(BinaryOp::Lt, num(1.0), num(2.0)))],
    );
    let project = single_builtin_project(builtin, args);
    let (saved, _, mut workspace) = roundtrip(&project);
    assert_eq!(saved, project);
    let block = workspace.blocks.get_mut("b1").unwrap();
    assert!(block.inputs.remove("P_weighted").unwrap().active.is_some());
    assert_eq!(block.fields["B_weighted"].text, "false");
    let (saved, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
    let Stmt::Builtin { args, .. } = &saved.frame[0].stmt else {
        unreachable!()
    };
    assert_eq!(
        args[builtin.param_index("weighted").unwrap()],
        Some(bool_expr(false))
    );
}
