//! `Project` の変数と関数を安全に編集する操作。

use std::fmt;

use ez_core::{Block, Expr, Function, FunctionRole, Output, Place, Project, Stmt, Var, VarKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    EmptyName,
    DuplicateName(String),
    InUse(String),
    NotFound(String),
    InvalidArrayLength,
    ProtectedName(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => write!(f, "The name is empty"),
            Self::DuplicateName(name) => write!(f, "\"{name}\" is already in use"),
            Self::InUse(name) => write!(f, "\"{name}\" is in use and cannot be deleted"),
            Self::NotFound(name) => write!(f, "\"{name}\" was not found"),
            Self::InvalidArrayLength => write!(f, "The array length must be at least 1"),
            Self::ProtectedName(name) => {
                write!(f, "\"{name}\" is protected and cannot be changed")
            }
        }
    }
}

impl std::error::Error for EditError {}

pub fn create_variable(
    project: &mut Project,
    name: impl Into<String>,
    kind: VarKind,
) -> Result<(), EditError> {
    let name = name.into();
    validate_name(&name)?;
    if matches!(kind, VarKind::Array { len: 0 }) {
        return Err(EditError::InvalidArrayLength);
    }
    if project.vars.iter().any(|var| var.name == name) {
        return Err(EditError::DuplicateName(name));
    }
    project.vars.push(Var { name, kind });
    Ok(())
}

pub fn rename_variable(
    project: &mut Project,
    old: &str,
    new: impl Into<String>,
) -> Result<(), EditError> {
    let new = new.into();
    validate_name(&new)?;
    if old == new {
        return Ok(());
    }
    if !project.vars.iter().any(|var| var.name == old) {
        return Err(EditError::NotFound(old.to_owned()));
    }
    if is_camera_variable(old) {
        return Err(EditError::ProtectedName(old.to_owned()));
    }
    if project.vars.iter().any(|var| var.name == new) {
        return Err(EditError::DuplicateName(new));
    }
    if let Some(var) = project.vars.iter_mut().find(|var| var.name == old) {
        var.name = new.clone();
    }
    rename_variable_in_blocks(&mut project.init, old, &new, false);
    rename_variable_in_blocks(&mut project.frame, old, &new, false);
    for function in &mut project.functions {
        let shadowed = function.locals.iter().any(|name| name == old)
            || function.outputs.iter().any(|name| name == old);
        rename_variable_in_blocks(&mut function.body, old, &new, shadowed);
    }
    Ok(())
}

pub fn delete_variable(project: &mut Project, name: &str) -> Result<(), EditError> {
    if !project.vars.iter().any(|var| var.name == name) {
        return Err(EditError::NotFound(name.to_owned()));
    }
    if is_camera_variable(name) {
        return Err(EditError::ProtectedName(name.to_owned()));
    }
    if variable_used_in_blocks(&project.init, name, false)
        || variable_used_in_blocks(&project.frame, name, false)
        || project.functions.iter().any(|function| {
            let shadowed = function.locals.iter().any(|local| local == name)
                || function.outputs.iter().any(|output| output == name);
            variable_used_in_blocks(&function.body, name, shadowed)
        })
    {
        return Err(EditError::InUse(name.to_owned()));
    }
    project.vars.retain(|var| var.name != name);
    Ok(())
}

pub fn create_function(
    project: &mut Project,
    name: impl Into<String>,
    params: Vec<String>,
) -> Result<(), EditError> {
    let name = name.into();
    validate_name(&name)?;
    if project
        .functions
        .iter()
        .any(|function| function.name == name)
    {
        return Err(EditError::DuplicateName(name));
    }
    project.functions.push(Function {
        name,
        params,
        template: None,
        outputs: Vec::new(),
        locals: Vec::new(),
        body: Vec::new(),
        role: FunctionRole::User,
    });
    Ok(())
}

pub fn rename_function(
    project: &mut Project,
    old: &str,
    new: impl Into<String>,
) -> Result<(), EditError> {
    let new = new.into();
    validate_name(&new)?;
    if old == new {
        return Ok(());
    }
    if !project
        .functions
        .iter()
        .any(|function| function.name == old)
    {
        return Err(EditError::NotFound(old.to_owned()));
    }
    if project
        .functions
        .iter()
        .any(|function| function.name == new)
    {
        return Err(EditError::DuplicateName(new));
    }
    if project
        .functions
        .iter()
        .find(|function| function.name == old)
        .is_some_and(|function| function.role != FunctionRole::User)
    {
        return Err(EditError::ProtectedName(old.to_owned()));
    }
    if let Some(function) = project
        .functions
        .iter_mut()
        .find(|function| function.name == old)
    {
        function.name = new.clone();
    }
    rename_function_in_blocks(&mut project.init, old, &new);
    rename_function_in_blocks(&mut project.frame, old, &new);
    for function in &mut project.functions {
        rename_function_in_blocks(&mut function.body, old, &new);
    }
    Ok(())
}

pub fn delete_function(project: &mut Project, name: &str) -> Result<(), EditError> {
    if !project
        .functions
        .iter()
        .any(|function| function.name == name)
    {
        return Err(EditError::NotFound(name.to_owned()));
    }
    if project
        .functions
        .iter()
        .find(|function| function.name == name)
        .is_some_and(|function| function.role != FunctionRole::User)
    {
        return Err(EditError::ProtectedName(name.to_owned()));
    }
    if function_used_in_blocks(&project.init, name)
        || function_used_in_blocks(&project.frame, name)
        || project
            .functions
            .iter()
            .any(|function| function_used_in_blocks(&function.body, name))
    {
        return Err(EditError::InUse(name.to_owned()));
    }
    project.functions.retain(|function| function.name != name);
    Ok(())
}

fn is_camera_variable(name: &str) -> bool {
    ez_core::builtin::CAMERA_VARS
        .iter()
        .any(|(camera, _)| *camera == name)
}

fn validate_name(name: &str) -> Result<(), EditError> {
    if name.trim().is_empty() {
        Err(EditError::EmptyName)
    } else {
        Ok(())
    }
}

fn rename_variable_in_blocks(blocks: &mut [Block], old: &str, new: &str, shadowed: bool) {
    for block in blocks {
        rename_variable_in_stmt(&mut block.stmt, old, new, shadowed);
    }
}

fn rename_variable_in_stmt(stmt: &mut Stmt, old: &str, new: &str, shadowed: bool) {
    match stmt {
        Stmt::Assign { to, value, .. } => {
            rename_place(to, old, new, shadowed);
            rename_variable_in_expr(value, old, new, shadowed);
        }
        Stmt::Push { list, value } => {
            if !shadowed && list == old {
                *list = new.to_owned();
            }
            rename_variable_in_expr(value, old, new, shadowed);
        }
        Stmt::Clear { list } => {
            if !shadowed && list == old {
                *list = new.to_owned();
            }
        }
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            rename_variable_in_expr(cond, old, new, shadowed);
            rename_variable_in_blocks(then, old, new, shadowed);
            rename_variable_in_blocks(otherwise, old, new, shadowed);
        }
        Stmt::Repeat { times, body } => {
            rename_variable_in_expr(times, old, new, shadowed);
            rename_variable_in_blocks(body, old, new, shadowed);
        }
        Stmt::RepeatUntil { cond, body } => {
            rename_variable_in_expr(cond, old, new, shadowed);
            rename_variable_in_blocks(body, old, new, shadowed);
        }
        Stmt::Call { args, outputs, .. } => {
            for arg in args {
                rename_variable_in_expr(arg, old, new, shadowed);
            }
            rename_outputs(outputs, old, new, shadowed);
        }
        Stmt::Builtin { args, outputs, .. } => {
            for arg in args.iter_mut().flatten() {
                rename_variable_in_expr(arg, old, new, shadowed);
            }
            rename_outputs(outputs, old, new, shadowed);
        }
        Stmt::Return | Stmt::Comment { .. } => {}
    }
}

fn rename_outputs(outputs: &mut [Output], old: &str, new: &str, shadowed: bool) {
    for output in outputs {
        rename_place(&mut output.to, old, new, shadowed);
    }
}

fn rename_place(place: &mut Place, old: &str, new: &str, shadowed: bool) {
    if !shadowed && place.var == old {
        place.var = new.to_owned();
    }
    if let Some(index) = &mut place.index {
        rename_variable_in_expr(index, old, new, shadowed);
    }
}

fn rename_variable_in_expr(expr: &mut Expr, old: &str, new: &str, shadowed: bool) {
    match expr {
        Expr::Read { place } => rename_place(place, old, new, shadowed),
        Expr::Binary { a, b, .. } => {
            rename_variable_in_expr(a, old, new, shadowed);
            rename_variable_in_expr(b, old, new, shadowed);
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            rename_variable_in_expr(a, old, new, shadowed);
        }
        Expr::ListLength { list } => {
            if !shadowed && list == old {
                *list = new.to_owned();
            }
        }
        Expr::Num { .. }
        | Expr::Text { .. }
        | Expr::Bool { .. }
        | Expr::Arg { .. }
        | Expr::Clock { .. } => {}
    }
}

fn variable_used_in_blocks(blocks: &[Block], name: &str, shadowed: bool) -> bool {
    blocks
        .iter()
        .any(|block| variable_used_in_stmt(&block.stmt, name, shadowed))
}

fn variable_used_in_stmt(stmt: &Stmt, name: &str, shadowed: bool) -> bool {
    match stmt {
        Stmt::Assign { to, value, .. } => {
            place_used(to, name, shadowed) || variable_used_in_expr(value, name, shadowed)
        }
        Stmt::Push { list, value } => {
            (!shadowed && list == name) || variable_used_in_expr(value, name, shadowed)
        }
        Stmt::Clear { list } => !shadowed && list == name,
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            variable_used_in_expr(cond, name, shadowed)
                || variable_used_in_blocks(then, name, shadowed)
                || variable_used_in_blocks(otherwise, name, shadowed)
        }
        Stmt::Repeat { times, body } => {
            variable_used_in_expr(times, name, shadowed)
                || variable_used_in_blocks(body, name, shadowed)
        }
        Stmt::RepeatUntil { cond, body } => {
            variable_used_in_expr(cond, name, shadowed)
                || variable_used_in_blocks(body, name, shadowed)
        }
        Stmt::Call { args, outputs, .. } => {
            args.iter()
                .any(|arg| variable_used_in_expr(arg, name, shadowed))
                || outputs
                    .iter()
                    .any(|output| place_used(&output.to, name, shadowed))
        }
        Stmt::Builtin { args, outputs, .. } => {
            args.iter()
                .flatten()
                .any(|arg| variable_used_in_expr(arg, name, shadowed))
                || outputs
                    .iter()
                    .any(|output| place_used(&output.to, name, shadowed))
        }
        Stmt::Return | Stmt::Comment { .. } => false,
    }
}

fn place_used(place: &Place, name: &str, shadowed: bool) -> bool {
    (!shadowed && place.var == name)
        || place
            .index
            .as_ref()
            .is_some_and(|index| variable_used_in_expr(index, name, shadowed))
}

fn variable_used_in_expr(expr: &Expr, name: &str, shadowed: bool) -> bool {
    match expr {
        Expr::Read { place } => place_used(place, name, shadowed),
        Expr::Binary { a, b, .. } => {
            variable_used_in_expr(a, name, shadowed) || variable_used_in_expr(b, name, shadowed)
        }
        Expr::Not { a } | Expr::Math { a, .. } | Expr::Length { a } => {
            variable_used_in_expr(a, name, shadowed)
        }
        Expr::ListLength { list } => !shadowed && list == name,
        Expr::Num { .. }
        | Expr::Text { .. }
        | Expr::Bool { .. }
        | Expr::Arg { .. }
        | Expr::Clock { .. } => false,
    }
}

fn rename_function_in_blocks(blocks: &mut [Block], old: &str, new: &str) {
    for block in blocks {
        rename_function_in_stmt(&mut block.stmt, old, new);
    }
}

fn rename_function_in_stmt(stmt: &mut Stmt, old: &str, new: &str) {
    match stmt {
        Stmt::If {
            then, otherwise, ..
        } => {
            rename_function_in_blocks(then, old, new);
            rename_function_in_blocks(otherwise, old, new);
        }
        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
            rename_function_in_blocks(body, old, new);
        }
        Stmt::Call { function, .. } if function == old => {
            *function = new.to_owned();
        }
        _ => {}
    }
}

pub(crate) fn function_used_in_blocks(blocks: &[Block], name: &str) -> bool {
    blocks
        .iter()
        .any(|block| function_used_in_stmt(&block.stmt, name))
}

fn function_used_in_stmt(stmt: &Stmt, name: &str) -> bool {
    match stmt {
        Stmt::If {
            then, otherwise, ..
        } => function_used_in_blocks(then, name) || function_used_in_blocks(otherwise, name),
        Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
            function_used_in_blocks(body, name)
        }
        Stmt::Call { function, .. } => function == name,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ez_core::{Assign, BlockId, FORMAT, Stage, Timeline};

    fn test_project() -> Project {
        let read_score = || Expr::Read {
            place: Place {
                var: "score".to_owned(),
                index: None,
            },
        };
        let assign_score = |id| Block {
            id: BlockId(id),
            stmt: Stmt::Assign {
                how: Assign::Set,
                to: Place {
                    var: "score".to_owned(),
                    index: None,
                },
                value: read_score(),
            },
        };
        Project {
            format: FORMAT,
            name: "test".to_owned(),
            stage: Stage {
                width: 1280,
                height: 720,
                fps: 60.0,
            },
            timeline: Timeline {
                bpm: 120.0,
                offset: 0.0,
                end: 1.0,
                music: None,
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: vec![Var {
                name: "score".to_owned(),
                kind: VarKind::Scalar,
            }],
            functions: vec![
                Function {
                    name: "use score".to_owned(),
                    params: Vec::new(),
                    template: None,
                    outputs: Vec::new(),
                    locals: Vec::new(),
                    body: vec![assign_score(2)],
                    role: FunctionRole::User,
                },
                Function {
                    name: "shadow score".to_owned(),
                    params: Vec::new(),
                    template: None,
                    outputs: Vec::new(),
                    locals: vec!["score".to_owned()],
                    body: vec![assign_score(3)],
                    role: FunctionRole::User,
                },
            ],
            init: vec![assign_score(1)],
            frame: Vec::new(),
            costumes: Vec::new(),
            sounds: Vec::new(),
        }
    }

    #[test]
    fn rename_variable_reaches_init_and_function_references() {
        let mut project = test_project();
        rename_variable(&mut project, "score", "total").expect("rename");

        assert_eq!(project.vars[0].name, "total");
        let names = |blocks: &[Block]| {
            blocks
                .iter()
                .map(|block| match &block.stmt {
                    Stmt::Assign { to, value, .. } => {
                        let read = match value {
                            Expr::Read { place } => place.var.as_str(),
                            _ => "",
                        };
                        (to.var.clone(), read.to_owned())
                    }
                    _ => (String::new(), String::new()),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&project.init),
            vec![("total".to_owned(), "total".to_owned())]
        );
        assert_eq!(
            names(&project.functions[0].body),
            vec![("total".to_owned(), "total".to_owned())]
        );
        assert_eq!(
            names(&project.functions[1].body),
            vec![("score".to_owned(), "score".to_owned())],
            "関数の局所変数に隠れた名前はグローバルの改名で変えない"
        );
    }
}
