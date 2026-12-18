//! ブロック欄の配置を JSON に書き出す。`tools/block-parity/compare.mjs` が本家の配置と比べる。
//!
//! 使い方: `cargo run -p ez-blocks --example layout_report -- <file.1z> <出力.json>`

use std::collections::BTreeMap;

use ez_blocks::{BlockSection, WorkspaceDocument, document_for_section};
use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Expr, Function, FunctionRole, MathOp, Output,
    Param, ParamKind, Place, Project, Stmt, Var, VarKind,
};
use rw_theme::{Accent, Mode, Theme, blocks::BlockTheme};
use serde_json::{Value, json};

fn num(value: f64) -> Expr {
    Expr::Num { value }
}

fn text(value: &str) -> Expr {
    Expr::Text {
        value: value.to_owned(),
    }
}

fn place(var: &str, index: Option<Expr>) -> Place {
    Place {
        var: var.to_owned(),
        index: index.map(Box::new),
    }
}

fn read(var: &str) -> Expr {
    Expr::Read {
        place: place(var, None),
    }
}

fn binary(kind: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind,
        a: Box::new(a),
        b: Box::new(b),
    }
}

/// 引数を全部書いた形。省略した形だけを見ると、値を入れたときのずれを見落とす。
fn explicit(param: &Param, choice: usize) -> Expr {
    match param.kind {
        ParamKind::Choice(choices) => text(choices[choice % choices.len()]),
        ParamKind::Costume => text("dot"),
        ParamKind::Flag => Expr::Bool { value: true },
        _ => num(-120.5),
    }
}

fn nested(param: &Param) -> Expr {
    match param.kind {
        ParamKind::Choice(_) | ParamKind::Costume => binary(BinaryOp::Join, text("a"), text("")),
        ParamKind::Flag => binary(BinaryOp::Lt, read("score"), num(50.0)),
        _ => binary(
            BinaryOp::Add,
            read("score"),
            binary(BinaryOp::Mul, num(2.0), Expr::Clock { clock: Clock::Beat }),
        ),
    }
}

struct Blocks(u32);

impl Blocks {
    fn block(&mut self, stmt: Stmt) -> Block {
        self.0 += 1;
        Block {
            id: BlockId(self.0),
            stmt,
        }
    }
}

fn every_block(base: &Project) -> Project {
    let mut project = base.clone();
    let var = |name: &str, kind| Var {
        name: name.to_owned(),
        kind,
    };
    project.vars = vec![
        var("score", VarKind::Scalar),
        var("table", VarKind::Array { len: 4 }),
        var("items", VarKind::List),
    ];
    if let Some(costume) = project.costumes.first_mut() {
        costume.name = "dot".to_owned();
    }
    project.init.clear();
    let mut ids = Blocks(0);
    let mut frame = Vec::new();
    for builtin in Builtin::ALL {
        for form in 0..6 {
            let args = builtin
                .params()
                .iter()
                .map(|param| match form {
                    0 => None,
                    5 => Some(nested(param)),
                    n => Some(explicit(param, n * 3 - 3)),
                })
                .collect();
            let outputs = builtin
                .outputs()
                .iter()
                .map(|_| match form {
                    2 => Output {
                        to: place("table", Some(num(2.0))),
                        how: Assign::Add,
                    },
                    5 => Output {
                        to: place("table", Some(read("score"))),
                        how: Assign::Set,
                    },
                    _ => Output {
                        to: place("score", None),
                        how: Assign::Set,
                    },
                })
                .collect();
            frame.push(ids.block(Stmt::Builtin {
                builtin,
                args,
                outputs,
            }));
        }
    }
    for how in [Assign::Set, Assign::Add, Assign::Mul, Assign::Join] {
        for to in [place("score", None), place("table", Some(num(3.0)))] {
            for value in [num(0.0), read("score")] {
                frame.push(ids.block(Stmt::Assign {
                    to: to.clone(),
                    how,
                    value,
                }));
            }
        }
    }
    let exprs = [
        text(""),
        text("a somewhat longer text"),
        Expr::Bool { value: true },
        read("items"),
        Expr::Read {
            place: place("table", Some(num(2.0))),
        },
        Expr::Clock {
            clock: Clock::Section,
        },
        Expr::Math {
            kind: MathOp::Sin,
            a: Box::new(num(1.0)),
        },
        Expr::Math {
            kind: MathOp::Round,
            a: Box::new(read("score")),
        },
        Expr::Length {
            a: Box::new(text("abc")),
        },
        Expr::ListLength {
            list: "items".to_owned(),
        },
        binary(BinaryOp::LetterOf, num(1.0), text("abc")),
        binary(BinaryOp::Contains, text("abc"), text("b")),
        binary(
            BinaryOp::Mod,
            binary(BinaryOp::Sub, num(1.0), num(2.0)),
            binary(BinaryOp::Div, read("score"), num(3.0)),
        ),
    ];
    for value in exprs {
        frame.push(ids.block(Stmt::Push {
            list: "items".to_owned(),
            value,
        }));
    }
    frame.push(ids.block(Stmt::Clear {
        list: "items".to_owned(),
    }));
    let cond = binary(
        BinaryOp::And,
        binary(BinaryOp::Gt, read("score"), num(1.0)),
        Expr::Not {
            a: Box::new(binary(
                BinaryOp::Eq,
                binary(BinaryOp::Add, num(1.0), num(2.0)),
                text("a"),
            )),
        },
    );
    let inner = ids.block(Stmt::Clear {
        list: "items".to_owned(),
    });
    let last = ids.block(Stmt::Return);
    for (then, otherwise) in [
        (vec![], vec![]),
        (vec![inner.clone()], vec![]),
        (vec![inner.clone()], vec![inner.clone(), last]),
    ] {
        let renumber = |ids: &mut Blocks, list: Vec<Block>| {
            list.into_iter()
                .map(|block| ids.block(block.stmt))
                .collect::<Vec<_>>()
        };
        let then = renumber(&mut ids, then);
        let otherwise = renumber(&mut ids, otherwise);
        frame.push(ids.block(Stmt::If {
            cond: cond.clone(),
            then: then.clone(),
            otherwise,
        }));
        let body = renumber(&mut ids, then.clone());
        frame.push(ids.block(Stmt::Repeat {
            times: num(10.0),
            body,
        }));
        let body = renumber(&mut ids, then);
        frame.push(ids.block(Stmt::RepeatUntil {
            cond: Expr::Bool { value: false },
            body,
        }));
    }
    frame.push(ids.block(Stmt::If {
        cond: Expr::Text {
            value: String::new(),
        },
        then: Vec::new(),
        otherwise: Vec::new(),
    }));
    let empty_then = ids.block(Stmt::Clear {
        list: "items".to_owned(),
    });
    let empty_else = ids.block(Stmt::Clear {
        list: "items".to_owned(),
    });
    frame.push(ids.block(Stmt::If {
        cond: Expr::Text {
            value: String::new(),
        },
        then: vec![empty_then],
        otherwise: vec![empty_else],
    }));
    frame.push(ids.block(Stmt::Comment {
        text: "note to self".to_owned(),
    }));
    let function =
        |name: &str, template: Option<&str>, params: &[&str], outputs: &[&str], body| Function {
            name: name.to_owned(),
            params: params.iter().map(|name| (*name).to_owned()).collect(),
            template: template.map(str::to_owned),
            outputs: outputs.iter().map(|name| (*name).to_owned()).collect(),
            locals: Vec::new(),
            body,
            role: FunctionRole::User,
        };
    let body = vec![
        ids.block(Stmt::Assign {
            to: place("score", None),
            how: Assign::Set,
            value: Expr::Arg {
                name: "x".to_owned(),
            },
        }),
        ids.block(Stmt::Return),
    ];
    project.functions = vec![
        function("plain", None, &[], &[], Vec::new()),
        function(
            "move",
            Some("move %s by %s if %b"),
            &["x", "y", "on"],
            &[],
            body,
        ),
        function("measure", None, &["width"], &["result"], Vec::new()),
    ];
    for (name, args, outputs) in [
        ("plain", vec![], vec![]),
        (
            "move",
            vec![num(1.0), read("score"), Expr::Bool { value: true }],
            vec![],
        ),
        (
            "measure",
            vec![num(100.0)],
            vec![Output {
                to: place("score", None),
                how: Assign::Set,
            }],
        ),
    ] {
        frame.push(ids.block(Stmt::Call {
            function: name.to_owned(),
            args,
            outputs,
        }));
    }
    project.frame = frame;
    project
}

/// 値の入力欄だけを確かめるワークスペース。プロジェクト上は空の数値を表せないので、
/// 編集で空にした状態と同じ XML を直接用意する。
const FIELD_CASES_XML: &str = r#"<xml>
<block type="ez_binary_add" id="fields-empty" x="40" y="40">
<value name="A"><shadow type="math_number" id="fields-empty-num"><field name="NUM"></field></shadow></value>
<value name="B"><shadow type="text" id="fields-empty-text"><field name="TEXT"></field></shadow></value>
</block>
<block type="ez_binary_add" id="fields-nested" x="240" y="40">
<value name="A"><shadow type="math_number" id="fields-nested-a"><field name="NUM">-200</field></shadow></value>
<value name="B">
<shadow type="math_number" id="fields-nested-bs"><field name="NUM">1</field></shadow>
<block type="ez_binary_mul" id="fields-nested-op">
<value name="A"><shadow type="math_number" id="fields-nested-ba"><field name="NUM">4</field></shadow></value>
<value name="B"><shadow type="math_number" id="fields-nested-bb"><field name="NUM">300</field></shadow></value>
</block>
</value>
</block>
</xml>"#;

/// パレットのブロックだけを縦に並べたワークスペースにする。
fn palette_xml(document: &WorkspaceDocument) -> String {
    let mut xml = String::from("<xml>");
    for part in document.toolbox_xml.split_inclusive('>') {
        let tag = part.trim_start();
        if !["<xml", "</xml", "<category", "</category", "<button"]
            .iter()
            .any(|skip| tag.starts_with(skip))
        {
            xml.push_str(part);
        }
    }
    xml.push_str("</xml>");
    xml
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        panic!("使い方: layout_report <file.1z> <出力.json>");
    };
    let sample = ez_file::EzFile::read(&std::fs::read(input).expect(".1z を開けません"))
        .expect(".1z を読めません")
        .project;
    let every = every_block(&sample);
    let theme = Theme::new(Mode::Dark, Accent::Blue, BlockTheme::default());
    let ctx = egui::Context::default();
    theme.install(&ctx);
    let mut cases: Vec<Value> = Vec::new();
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        cases.clear();
        let mut add = |name: String, xml: &str, definitions: &str| {
            let report = rw_blocks::layout_report(ui.ctx(), &theme, xml, definitions)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            cases.push(json!({"name": name, "report": report}));
        };
        for (label, project) in [("sample", &sample), ("every", &every)] {
            let sections = [BlockSection::Init, BlockSection::Frame].into_iter().chain(
                project
                    .functions
                    .iter()
                    .enumerate()
                    .filter(|(_, function)| function.role == FunctionRole::User)
                    .map(|(index, _)| BlockSection::Function(index)),
            );
            for section in sections {
                let document = document_for_section(project, section, &BTreeMap::new());
                add(
                    format!("{label} {section:?}"),
                    &document.workspace_xml,
                    &document.definitions_json,
                );
            }
            let document = document_for_section(project, BlockSection::Frame, &BTreeMap::new());
            add(
                format!("{label} palette"),
                &palette_xml(&document),
                &document.definitions_json,
            );
            if label == "every" {
                add(
                    format!("{label} fields"),
                    FIELD_CASES_XML,
                    &document.definitions_json,
                );
            }
        }
    });
    full.textures_delta.clear();
    std::fs::write(output, serde_json::to_vec(&cases).expect("JSON にできる"))
        .expect("書き出せません");
}
