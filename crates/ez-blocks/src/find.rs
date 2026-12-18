//! Code タブの検索に出す項目を `Project` から集める。

use std::collections::{BTreeMap, BTreeSet};

use ez_core::{Assign, Block as ProjectBlock, Expr, FunctionRole, Place, Project, Stmt, VarKind};
use rw_addons::blocks::{FindItem, FindKind, Location};

use crate::schema::{ROOT_FRAME, ROOT_INIT, block_ref, function_proccode, root_function};
use crate::{BlockSection, function_display_name, is_openable_function};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum VarKey {
    Global(String),
    Local(usize, String),
}

#[derive(Default)]
struct Uses {
    functions: BTreeMap<String, Vec<Location>>,
    vars: BTreeMap<VarKey, Vec<Location>>,
}

/// 本家 find-bar の Code タブに対応する項目。1zengine では関数ごとに画面が分かれるので、
/// 位置には section の target id を入れる。
pub fn find_items(project: &Project) -> Vec<FindItem> {
    let uses = scan_uses(project);
    let mut items = Vec::new();

    for (section, hat, root, body) in [
        (
            BlockSection::Init,
            "init",
            ROOT_INIT,
            project.init.as_slice(),
        ),
        (
            BlockSection::Frame,
            "every frame",
            ROOT_FRAME,
            project.frame.as_slice(),
        ),
    ] {
        let location = location(section, root);
        items.push(FindItem {
            label: script_label(project, hat, body),
            detail: "event".to_owned(),
            kind: FindKind::Event,
            location: location.clone(),
            instances: vec![location],
        });
    }

    for (index, function) in project.functions.iter().enumerate() {
        if function.role == FunctionRole::System || !is_openable_function(function) {
            continue;
        }
        let section = BlockSection::Function(index);
        let definition = location(section, &root_function(index));
        let mut instances = vec![definition.clone()];
        if let Some(calls) = uses.functions.get(&function.name) {
            instances.extend(calls.iter().cloned());
        }
        items.push(FindItem {
            label: function_proccode(function),
            detail: "define".to_owned(),
            kind: FindKind::Define,
            location: definition,
            instances,
        });
    }

    for var in &project.vars {
        let key = VarKey::Global(var.name.clone());
        let instances = uses.vars.get(&key).cloned().unwrap_or_default();
        let list = matches!(var.kind, VarKind::Array { .. } | VarKind::List);
        items.push(FindItem {
            label: var.name.clone(),
            detail: if list { "LIST" } else { "VAR" }.to_owned(),
            kind: if list {
                FindKind::List
            } else {
                FindKind::Variable
            },
            location: instances
                .first()
                .cloned()
                .unwrap_or_else(|| Location::Block {
                    target: BlockSection::Frame.target_id(),
                    block: String::new(),
                }),
            instances,
        });
    }

    for (index, function) in project.functions.iter().enumerate() {
        let mut names = BTreeSet::new();
        names.extend(function.outputs.iter().cloned());
        names.extend(function.locals.iter().cloned());
        for name in names {
            let key = VarKey::Local(index, name.clone());
            let instances = uses.vars.get(&key).cloned().unwrap_or_default();
            items.push(FindItem {
                label: name,
                detail: "var".to_owned(),
                kind: FindKind::Variable,
                location: instances
                    .first()
                    .cloned()
                    .unwrap_or_else(|| Location::Block {
                        target: BlockSection::Function(index).target_id(),
                        block: String::new(),
                    }),
                instances,
            });
        }
    }

    items
}

fn scan_uses(project: &Project) -> Uses {
    let mut uses = Uses::default();
    scan_blocks(project, &project.init, BlockSection::Init, None, &mut uses);
    scan_blocks(
        project,
        &project.frame,
        BlockSection::Frame,
        None,
        &mut uses,
    );
    for (index, function) in project.functions.iter().enumerate() {
        scan_blocks(
            project,
            &function.body,
            BlockSection::Function(index),
            Some(index),
            &mut uses,
        );
    }
    uses
}

fn scan_blocks(
    project: &Project,
    blocks: &[ProjectBlock],
    section: BlockSection,
    scope: Option<usize>,
    uses: &mut Uses,
) {
    for block in blocks {
        let location = location(section, &block_ref(block.id));
        if let Stmt::Call { function, .. } = &block.stmt {
            uses.functions
                .entry(function.clone())
                .or_default()
                .push(location.clone());
        }

        let mut vars = BTreeSet::new();
        scan_stmt_vars(project, &block.stmt, scope, &mut vars);
        for key in vars {
            uses.vars.entry(key).or_default().push(location.clone());
        }

        match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                scan_blocks(project, then, section, scope, uses);
                scan_blocks(project, otherwise, section, scope, uses);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                scan_blocks(project, body, section, scope, uses);
            }
            _ => {}
        }
    }
}

fn scan_stmt_vars(
    project: &Project,
    stmt: &Stmt,
    scope: Option<usize>,
    vars: &mut BTreeSet<VarKey>,
) {
    match stmt {
        Stmt::Assign { to, value, .. } => {
            scan_place(project, to, scope, vars);
            scan_expr_vars(project, value, scope, vars);
        }
        Stmt::Push { list, value } => {
            vars.insert(var_key(project, scope, list));
            scan_expr_vars(project, value, scope, vars);
        }
        Stmt::Clear { list } => {
            vars.insert(var_key(project, scope, list));
        }
        Stmt::If { cond, .. } => scan_expr_vars(project, cond, scope, vars),
        Stmt::Repeat { times, .. } => scan_expr_vars(project, times, scope, vars),
        Stmt::RepeatUntil { cond, .. } => scan_expr_vars(project, cond, scope, vars),
        Stmt::Call { args, outputs, .. } => {
            for arg in args {
                scan_expr_vars(project, arg, scope, vars);
            }
            for output in outputs {
                scan_place(project, &output.to, scope, vars);
            }
        }
        Stmt::Builtin { args, outputs, .. } => {
            for arg in args.iter().flatten() {
                scan_expr_vars(project, arg, scope, vars);
            }
            for output in outputs {
                scan_place(project, &output.to, scope, vars);
            }
        }
        Stmt::Return | Stmt::Comment { .. } => {}
    }
}

fn scan_place(project: &Project, place: &Place, scope: Option<usize>, vars: &mut BTreeSet<VarKey>) {
    vars.insert(var_key(project, scope, &place.var));
    if let Some(index) = &place.index {
        scan_expr_vars(project, index, scope, vars);
    }
}

fn scan_expr_vars(
    project: &Project,
    expr: &Expr,
    scope: Option<usize>,
    vars: &mut BTreeSet<VarKey>,
) {
    match expr {
        Expr::Num { .. }
        | Expr::Text { .. }
        | Expr::Bool { .. }
        | Expr::Arg { .. }
        | Expr::Clock { .. } => {}
        Expr::Read { place } => scan_place(project, place, scope, vars),
        Expr::Binary { a, b, .. } => {
            scan_expr_vars(project, a, scope, vars);
            scan_expr_vars(project, b, scope, vars);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            scan_expr_vars(project, a, scope, vars);
        }
        Expr::ListLength { list } => {
            vars.insert(var_key(project, scope, list));
        }
    }
}

fn var_key(project: &Project, scope: Option<usize>, name: &str) -> VarKey {
    if let Some(index) = scope
        && project.functions.get(index).is_some_and(|function| {
            function.outputs.iter().any(|local| local == name)
                || function.locals.iter().any(|local| local == name)
        })
    {
        return VarKey::Local(index, name.to_owned());
    }
    VarKey::Global(name.to_owned())
}

fn location(section: BlockSection, internal: &str) -> Location {
    Location::Block {
        target: section.target_id(),
        block: internal.to_owned(),
    }
}

fn script_label(project: &Project, hat: &str, body: &[ProjectBlock]) -> String {
    let Some(first) = body.iter().find(|block| !is_system_call(project, block)) else {
        return hat.to_owned();
    };
    format!("{hat}: {}", stmt_label(project, &first.stmt))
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

fn stmt_label(project: &Project, stmt: &Stmt) -> String {
    match stmt {
        Stmt::Assign { to, how, .. } => {
            let verb = match how {
                Assign::Set => "set",
                Assign::Add => "change",
                Assign::Mul => "multiply",
                Assign::Join => "append to",
            };
            format!("{verb} {}", to.var)
        }
        Stmt::Push { list, .. } => format!("add to {list}"),
        Stmt::Clear { list } => format!("delete all of {list}"),
        Stmt::If { otherwise, .. } => {
            if otherwise.is_empty() {
                "if".to_owned()
            } else {
                "if else".to_owned()
            }
        }
        Stmt::Repeat { .. } => "repeat".to_owned(),
        Stmt::RepeatUntil { .. } => "repeat until".to_owned(),
        Stmt::Call { function, .. } => project
            .functions
            .iter()
            .find(|candidate| candidate.name == *function)
            .map(function_display_name)
            .unwrap_or_else(|| function.clone()),
        Stmt::Builtin { builtin, .. } => builtin.label().to_owned(),
        Stmt::Return => "stop this script".to_owned(),
        Stmt::Comment { text } => format!("// {text}"),
    }
}

#[cfg(test)]
mod tests {
    use ez_core::{
        Assign, BlockId, FORMAT, Function, FunctionRole, Output, Place, Stage, Timeline, Var,
    };

    use super::*;

    fn project() -> Project {
        Project {
            format: FORMAT,
            name: "find".to_owned(),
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
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: Vec::new(),
            functions: Vec::new(),
            init: Vec::new(),
            frame: Vec::new(),
            costumes: Vec::new(),
            sounds: Vec::new(),
        }
    }

    fn function(name: &str) -> Function {
        Function {
            name: name.to_owned(),
            params: Vec::new(),
            template: None,
            outputs: Vec::new(),
            locals: Vec::new(),
            body: Vec::new(),
            role: FunctionRole::User,
        }
    }

    fn call(id: u32, function: &str) -> ProjectBlock {
        ProjectBlock {
            id: BlockId(id),
            stmt: Stmt::Call {
                function: function.to_owned(),
                args: Vec::new(),
                outputs: Vec::new(),
            },
        }
    }

    fn assign(id: u32, var: &str) -> ProjectBlock {
        ProjectBlock {
            id: BlockId(id),
            stmt: Stmt::Assign {
                to: Place {
                    var: var.to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: Expr::Num { value: 0.0 },
            },
        }
    }

    fn target(location: &Location) -> (&str, &str) {
        let Location::Block { target, block } = location else {
            panic!("block location expected");
        };
        (target, block)
    }

    #[test]
    fn function_rows_start_with_the_definition_then_list_calls() {
        let mut project = project();
        project.functions.push(function("draw"));
        project.init.push(call(1, "draw"));
        project.frame.push(ProjectBlock {
            id: BlockId(2),
            stmt: Stmt::Repeat {
                times: Expr::Num { value: 2.0 },
                body: vec![call(3, "draw")],
            },
        });

        let items = find_items(&project);
        let row = items
            .iter()
            .find(|item| item.kind == FindKind::Define && item.label == "draw")
            .expect("define row");
        let places: Vec<_> = row.instances.iter().map(target).collect();
        assert_eq!(
            places,
            vec![
                ("ez-fn-0", "ezroot_fn_0"),
                ("ez-init", "b1"),
                ("ez-frame", "b3"),
            ]
        );
    }

    #[test]
    fn variable_rows_respect_function_local_shadowing() {
        let mut project = project();
        project.vars.push(Var {
            name: "x".to_owned(),
            kind: VarKind::Scalar,
        });
        let mut function = function("f");
        function.locals.push("x".to_owned());
        function.body.push(assign(2, "x"));
        project.functions.push(function);
        project.init.push(assign(1, "x"));

        let items = find_items(&project);
        let global = items
            .iter()
            .find(|item| item.label == "x" && item.detail == "VAR")
            .expect("global row");
        let local = items
            .iter()
            .find(|item| item.label == "x" && item.detail == "var")
            .expect("local row");
        assert_eq!(
            global.instances.iter().map(target).collect::<Vec<_>>(),
            vec![("ez-init", "b1")]
        );
        assert_eq!(
            local.instances.iter().map(target).collect::<Vec<_>>(),
            vec![("ez-fn-0", "b2")]
        );
    }

    #[test]
    fn assignment_outputs_are_variable_uses() {
        let mut project = project();
        project.vars.push(Var {
            name: "score".to_owned(),
            kind: VarKind::Scalar,
        });
        project.frame.push(ProjectBlock {
            id: BlockId(1),
            stmt: Stmt::Builtin {
                builtin: ez_core::Builtin::Easing,
                args: Vec::new(),
                outputs: vec![Output {
                    to: Place {
                        var: "score".to_owned(),
                        index: None,
                    },
                    how: Assign::Set,
                }],
            },
        });

        let items = find_items(&project);
        let row = items
            .iter()
            .find(|item| item.label == "score" && item.detail == "VAR")
            .expect("score row");
        assert_eq!(
            row.instances.iter().map(target).collect::<Vec<_>>(),
            vec![("ez-frame", "b1")]
        );
    }

    #[test]
    fn script_rows_use_the_first_visible_statement() {
        let mut project = project();
        project.init.push(assign(1, "score"));
        let items = find_items(&project);
        let init = items
            .iter()
            .find(|item| item.kind == FindKind::Event && item.label.starts_with("init"))
            .expect("init row");
        assert_eq!(init.label, "init: set score");
        let frame = items
            .iter()
            .find(|item| item.kind == FindKind::Event && item.label == "every frame")
            .expect("frame row");
        assert_eq!(target(&frame.location), ("ez-frame", "ezroot_frame"));
    }
}
