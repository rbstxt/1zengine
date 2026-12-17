//! rw-blocks のワークスペースを `Project` に戻す。

use std::collections::{BTreeMap, BTreeSet};

use ez_core::{
    Block as ProjectBlock, BlockId, Builtin, Expr, Function, FunctionRole, Output, ParamKind,
    Place, Project, Stmt, Var, VarKind,
};
use rw_blocks::blocks_model::{Block as WorkspaceBlock, Workspace};

use crate::BlockSection;
use crate::definitions::{bool_field, color_field_name, menu_field, param_input, time_field};
use crate::ops::function_used_in_blocks;
use crate::schema::{
    OP_FRAME, OP_FUNCTION, OP_INIT, TIME_BIT, assign_from_key, clock_from_key, color_bit, expr_key,
    fallback_proccode, function_name_from_proccode, hex_to_hsva, is_color_start, is_time_pair,
    math_from_key, menu_bit, parse_assign_opcode, parse_binary_opcode, parse_block_ref,
    parse_builtin_opcode, parse_call_opcode, parse_time_range,
};

#[derive(Clone, Debug)]
pub(crate) struct WorkspaceConversion {
    pub(crate) project: Project,
    /// rw-blocks 内部 ID から `Project` の `BlockId` への対応。
    pub(crate) id_map: BTreeMap<String, BlockId>,
}

pub(crate) fn workspace_to_project(
    workspace: &Workspace,
    base: &Project,
    previous_ids: &BTreeMap<String, BlockId>,
) -> WorkspaceConversion {
    workspace_to_project_inner(workspace, base, previous_ids, None)
}

pub(crate) fn section_workspace_to_project(
    workspace: &Workspace,
    base: &Project,
    previous_ids: &BTreeMap<String, BlockId>,
    section: BlockSection,
) -> WorkspaceConversion {
    workspace_to_project_inner(workspace, base, previous_ids, Some(section))
}

fn workspace_to_project_inner(
    workspace: &Workspace,
    base: &Project,
    previous_ids: &BTreeMap<String, BlockId>,
    section: Option<BlockSection>,
) -> WorkspaceConversion {
    let mut project = Project {
        format: base.format,
        name: base.name.clone(),
        stage: base.stage,
        timeline: base.timeline.clone(),
        vars: parse_variables(workspace),
        functions: Vec::new(),
        init: Vec::new(),
        frame: Vec::new(),
        costumes: base.costumes.clone(),
        sounds: base.sounds.clone(),
    };

    let mut ids = IdAllocator::new(base, previous_ids);
    let system_functions: BTreeSet<String> = base
        .functions
        .iter()
        .filter(|function| function.role == FunctionRole::System)
        .map(|function| function.name.clone())
        .collect();
    let sentinels = function_sentinels(workspace, base);
    let mut replacements: BTreeMap<usize, Function> = BTreeMap::new();
    let mut parsed_functions = BTreeSet::new();
    let mut renames = BTreeMap::new();
    for (index, _, function) in &sentinels {
        if let Some(old) = base.functions.get(*index)
            && old.name != function.name
        {
            renames.insert(old.name.clone(), function.name.clone());
        }
    }
    for (index, root, mut function) in sentinels {
        if let Some(block) = workspace.blocks.get(&root) {
            parsed_functions.insert(index);
            if let Some(next) = &block.next {
                function.body = parse_chain(workspace, next, &mut ids, &renames);
            }
        }
        replacements.insert(index, function);
    }

    let mut functions = Vec::new();
    for (index, original) in base.functions.iter().enumerate() {
        if original.role == FunctionRole::User {
            if let Some(replacement) = replacements.remove(&index) {
                functions.push(replacement);
                continue;
            }
            let deleted_here = section == Some(BlockSection::Function(index));
            let used = function_used_in_blocks(&base.init, &original.name)
                || function_used_in_blocks(&base.frame, &original.name)
                || base
                    .functions
                    .iter()
                    .any(|function| function_used_in_blocks(&function.body, &original.name));
            if !deleted_here || used {
                functions.push(original.clone());
            }
        } else {
            functions.push(original.clone());
        }
    }
    functions.extend(replacements.into_values());
    project.functions = functions;

    // パレットから置いたばかりのブロックや、いったん外したブロックも消さない。
    // 孤立した文は、開いている場所の後ろへ移す。
    let mut orphans = Vec::new();
    for root in &workspace.roots {
        let Some(block) = workspace.blocks.get(root) else {
            continue;
        };
        if matches!(
            block.opcode.as_str(),
            OP_INIT | OP_FRAME | OP_FUNCTION | "procedures_definition"
        ) {
            continue;
        }
        if is_statement_opcode(&block.opcode) {
            let mut chain = parse_chain(workspace, root, &mut ids, &renames);
            merge_nested_system_calls(base, &mut chain, &system_functions);
            orphans.append(&mut chain);
        }
    }

    match section {
        None => {
            project.init = section_chain(workspace, OP_INIT, &mut ids, &renames);
            project.frame = section_chain(workspace, OP_FRAME, &mut ids, &renames);
            project.frame.extend(orphans);
            merge_system_calls(&base.init, &mut project.init, &system_functions);
            merge_system_calls(&base.frame, &mut project.frame, &system_functions);
        }
        Some(BlockSection::Init) => {
            project.init = section_chain(workspace, OP_INIT, &mut ids, &renames);
            project.init.extend(orphans);
            project.frame = base.frame.clone();
            merge_system_calls(&base.init, &mut project.init, &system_functions);
        }
        Some(BlockSection::Frame) => {
            project.init = base.init.clone();
            project.frame = section_chain(workspace, OP_FRAME, &mut ids, &renames);
            project.frame.extend(orphans);
            merge_system_calls(&base.frame, &mut project.frame, &system_functions);
        }
        Some(BlockSection::Function(active)) => {
            project.init = base.init.clone();
            project.frame = base.frame.clone();
            if let Some(function) = project
                .functions
                .get_mut(active)
                .filter(|function| function.role == FunctionRole::User)
            {
                function.body.extend(orphans);
                if parsed_functions.contains(&active)
                    && let Some(original) = base.functions.get(active)
                {
                    merge_system_calls(&original.body, &mut function.body, &system_functions);
                }
            }
        }
    }
    if section.is_none_or(|section| !matches!(section, BlockSection::Function(_))) {
        for index in parsed_functions {
            if let (Some(original), Some(function)) =
                (base.functions.get(index), project.functions.get_mut(index))
            {
                merge_system_calls(&original.body, &mut function.body, &system_functions);
            }
        }
    }

    for (old, new) in &renames {
        rename_function_in_blocks(&mut project.init, old, new);
        rename_function_in_blocks(&mut project.frame, old, new);
        for function in &mut project.functions {
            rename_function_in_blocks(&mut function.body, old, new);
        }
    }

    WorkspaceConversion {
        project,
        id_map: ids.map,
    }
}

fn rename_function_in_blocks(blocks: &mut [ProjectBlock], old: &str, new: &str) {
    for block in blocks {
        match &mut block.stmt {
            Stmt::Call { function, .. } if function == old => *function = new.to_owned(),
            Stmt::If {
                then, otherwise, ..
            } => {
                rename_function_in_blocks(then, old, new);
                rename_function_in_blocks(otherwise, old, new);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                rename_function_in_blocks(body, old, new);
            }
            _ => {}
        }
    }
}

fn merge_nested_system_calls(
    base: &Project,
    parsed: &mut [ProjectBlock],
    system_functions: &BTreeSet<String>,
) {
    for block in parsed {
        if let Some(original) = find_project_block(base, block.id) {
            merge_stmt_system_calls(&mut block.stmt, &original.stmt, system_functions);
        }
    }
}

fn find_project_block(project: &Project, id: BlockId) -> Option<&ProjectBlock> {
    find_in_chain(&project.init, id)
        .or_else(|| find_in_chain(&project.frame, id))
        .or_else(|| {
            project
                .functions
                .iter()
                .find_map(|function| find_in_chain(&function.body, id))
        })
}

fn find_in_chain(blocks: &[ProjectBlock], id: BlockId) -> Option<&ProjectBlock> {
    for block in blocks {
        if block.id == id {
            return Some(block);
        }
        let found = match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => find_in_chain(then, id).or_else(|| find_in_chain(otherwise, id)),
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => find_in_chain(body, id),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn merge_system_calls(
    base: &[ProjectBlock],
    parsed: &mut Vec<ProjectBlock>,
    system_functions: &BTreeSet<String>,
) {
    let originals: BTreeMap<BlockId, &ProjectBlock> =
        base.iter().map(|block| (block.id, block)).collect();
    for block in parsed.iter_mut() {
        if let Some(original) = originals.get(&block.id) {
            merge_stmt_system_calls(&mut block.stmt, &original.stmt, system_functions);
        }
    }
    let mut positions: BTreeMap<BlockId, usize> = parsed
        .iter()
        .enumerate()
        .map(|(index, block)| (block.id, index))
        .collect();
    for (index, original) in base.iter().enumerate() {
        if !is_system_call(original, system_functions) || positions.contains_key(&original.id) {
            continue;
        }
        let predecessor = base[..index]
            .iter()
            .rev()
            .find_map(|block| positions.get(&block.id));
        let successor = base[index + 1..]
            .iter()
            .find_map(|block| positions.get(&block.id));
        let insertion = if let Some(position) = predecessor {
            *position + 1
        } else if let Some(position) = successor {
            *position
        } else {
            parsed.len()
        };
        let at = insertion.min(parsed.len());
        for position in positions.values_mut() {
            if *position >= at {
                *position += 1;
            }
        }
        positions.insert(original.id, at);
        parsed.insert(at, original.clone());
    }
}

fn merge_stmt_system_calls(
    edited: &mut Stmt,
    original: &Stmt,
    system_functions: &BTreeSet<String>,
) {
    match (edited, original) {
        (
            Stmt::If {
                then, otherwise, ..
            },
            Stmt::If {
                then: original_then,
                otherwise: original_otherwise,
                ..
            },
        ) => {
            merge_system_calls(original_then, then, system_functions);
            merge_system_calls(original_otherwise, otherwise, system_functions);
        }
        (Stmt::Repeat { body, .. }, Stmt::Repeat { body: original, .. })
        | (Stmt::RepeatUntil { body, .. }, Stmt::RepeatUntil { body: original, .. }) => {
            merge_system_calls(original, body, system_functions);
        }
        _ => {}
    }
}

fn is_system_call(block: &ProjectBlock, system_functions: &BTreeSet<String>) -> bool {
    matches!(&block.stmt, Stmt::Call { function, .. } if system_functions.contains(function))
}

fn parse_variables(workspace: &Workspace) -> Vec<Var> {
    let mut entries: Vec<_> = workspace.variables.iter().collect();
    entries.sort_by_key(|(id, _)| variable_key(id));
    entries
        .into_iter()
        .map(|(_, variable)| Var {
            name: variable.name.clone(),
            kind: parse_variable_kind(&variable.kind),
        })
        .collect()
}

fn variable_key(id: &str) -> (u8, usize, String) {
    if let Some(index) = id
        .strip_prefix('v')
        .and_then(|index| index.parse::<usize>().ok())
    {
        (0, index, String::new())
    } else {
        (1, 0, id.to_owned())
    }
}

fn parse_variable_kind(kind: &str) -> VarKind {
    if kind == "list" {
        VarKind::List
    } else if let Some(len) = kind
        .strip_prefix("array:")
        .and_then(|len| len.parse::<usize>().ok())
    {
        VarKind::Array { len }
    } else {
        VarKind::Scalar
    }
}

fn function_sentinels(workspace: &Workspace, base: &Project) -> Vec<(usize, String, Function)> {
    let mut result = Vec::new();
    for root in &workspace.roots {
        let Some(block) = workspace.blocks.get(root) else {
            continue;
        };
        if block.opcode == OP_FUNCTION {
            // 移行前のワークスペースだけを読む保険。新しく書く帽子は procedures_definition。
            let index = attr(block, "ez_index")
                .and_then(|index| index.parse::<usize>().ok())
                .unwrap_or(base.functions.len() + result.len());
            let name = field(block, "NAME")
                .filter(|name| !name.is_empty())
                .or_else(|| attr(block, "ez_name").map(str::to_owned))
                .unwrap_or_default();
            result.push((
                index,
                root.clone(),
                Function {
                    name,
                    params: json_list(block, "ez_params"),
                    template: None,
                    outputs: json_list(block, "ez_outputs"),
                    locals: json_list(block, "ez_locals"),
                    body: Vec::new(),
                    role: FunctionRole::User,
                },
            ));
            continue;
        }
        if block.opcode != "procedures_definition" {
            continue;
        }
        let Some(prototype_id) = block
            .inputs
            .get("custom_block")
            .and_then(|input| input.visible())
        else {
            continue;
        };
        let Some(prototype) = workspace.blocks.get(prototype_id) else {
            continue;
        };
        let mutation = prototype.mutation.as_ref();
        let mutation_attr = |key: &str| mutation.and_then(|mutation| mutation.attr(key));
        let index = mutation_attr("ezindex")
            .or_else(|| attr(block, "ez_index"))
            .and_then(|index| index.parse::<usize>().ok())
            .unwrap_or(base.functions.len() + result.len());
        let proccode = mutation_attr("proccode").unwrap_or("block name");
        let params: Vec<String> = mutation_attr("argumentnames")
            .and_then(|json| serde_json::from_str::<Vec<String>>(json).ok())
            .unwrap_or_default();
        let stored_name = mutation_attr("ezname");
        // 帽子の proccode が保存した名前から作った形のときだけ、元の名前と template なしを保つ。
        // proccode を編集したらそちらが正になる。
        let generated = mutation_attr("ezgenerated") == Some("1")
            && stored_name.is_some_and(|name| fallback_proccode(name, &params) == proccode);
        let name = if generated {
            stored_name.map(str::to_owned).unwrap_or_default()
        } else {
            function_name_from_proccode(proccode, &params)
        };
        let mutation_list = |key: &str| {
            mutation_attr(key)
                .and_then(|json| serde_json::from_str::<Vec<String>>(json).ok())
                .unwrap_or_default()
        };
        result.push((
            index,
            root.clone(),
            Function {
                name,
                params,
                template: (!generated).then(|| proccode.to_owned()),
                outputs: mutation_list("ezoutputs"),
                locals: mutation_list("ezlocals"),
                body: Vec::new(),
                role: FunctionRole::User,
            },
        ));
    }
    result
}

fn json_list(block: &WorkspaceBlock, key: &str) -> Vec<String> {
    attr(block, key)
        .and_then(|json| serde_json::from_str::<Vec<String>>(json).ok())
        .unwrap_or_default()
}

fn section_chain(
    workspace: &Workspace,
    opcode: &str,
    ids: &mut IdAllocator<'_>,
    renames: &BTreeMap<String, String>,
) -> Vec<ProjectBlock> {
    for root in &workspace.roots {
        let Some(block) = workspace.blocks.get(root) else {
            continue;
        };
        if block.opcode == opcode {
            return block
                .next
                .as_ref()
                .map(|next| parse_chain(workspace, next, ids, renames))
                .unwrap_or_default();
        }
    }
    Vec::new()
}

fn parse_chain(
    workspace: &Workspace,
    start: &str,
    ids: &mut IdAllocator<'_>,
    renames: &BTreeMap<String, String>,
) -> Vec<ProjectBlock> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    let mut cursor = Some(start.to_owned());
    while let Some(id) = cursor {
        if !seen.insert(id.clone()) {
            break;
        }
        let Some(block) = workspace.blocks.get(&id) else {
            break;
        };
        if let Some(stmt) = parse_stmt(workspace, block, renames, ids) {
            result.push(ProjectBlock {
                id: ids.id_for(&id),
                stmt,
            });
        }
        cursor = block.next.clone();
    }
    result
}

fn parse_stmt(
    workspace: &Workspace,
    block: &WorkspaceBlock,
    renames: &BTreeMap<String, String>,
    ids: &mut IdAllocator<'_>,
) -> Option<Stmt> {
    if let Some((how, indexed)) = parse_assign_opcode(&block.opcode) {
        let index = indexed.then(|| {
            Box::new(input_expr(
                workspace,
                block,
                "INDEX",
                Expr::Num { value: 1.0 },
            ))
        });
        return Some(Stmt::Assign {
            to: Place {
                var: field(block, "VAR").unwrap_or_default(),
                index,
            },
            how,
            value: input_expr(workspace, block, "VALUE", Expr::Num { value: 0.0 }),
        });
    }
    match block.opcode.as_str() {
        "ez_push" => Some(Stmt::Push {
            list: field(block, "LIST").unwrap_or_default(),
            value: input_expr(workspace, block, "VALUE", Expr::Num { value: 0.0 }),
        }),
        "ez_clear" => Some(Stmt::Clear {
            list: field(block, "LIST").unwrap_or_default(),
        }),
        "ez_if" | "ez_if_else" => Some(Stmt::If {
            cond: input_expr(workspace, block, "COND", Expr::Bool { value: false }),
            then: statement_chain(workspace, block, "THEN", renames, ids),
            otherwise: statement_chain(workspace, block, "ELSE", renames, ids),
        }),
        "ez_repeat" => Some(Stmt::Repeat {
            times: input_expr(workspace, block, "TIMES", Expr::Num { value: 0.0 }),
            body: statement_chain(workspace, block, "BODY", renames, ids),
        }),
        "ez_repeat_until" => Some(Stmt::RepeatUntil {
            cond: input_expr(workspace, block, "COND", Expr::Bool { value: false }),
            body: statement_chain(workspace, block, "BODY", renames, ids),
        }),
        "ez_return" => Some(Stmt::Return),
        "ez_comment" => Some(Stmt::Comment {
            text: field(block, "TEXT").unwrap_or_default(),
        }),
        _ if parse_call_opcode(&block.opcode).is_some() => {
            Some(parse_call(workspace, block, renames))
        }
        _ if parse_builtin_opcode(&block.opcode).is_some() => parse_builtin(workspace, block),
        _ => None,
    }
}

fn parse_call(
    workspace: &Workspace,
    block: &WorkspaceBlock,
    renames: &BTreeMap<String, String>,
) -> Stmt {
    let original_name = attr(block, "ez_function")
        .map(str::to_owned)
        .unwrap_or_default();
    let function = renames
        .get(&original_name)
        .cloned()
        .unwrap_or(original_name);
    let argc = attr(block, "ez_argc")
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or_else(|| count_numbered_inputs(block, "ARG"));
    let args = (0..argc)
        .map(|index| {
            input_expr(
                workspace,
                block,
                &format!("ARG{index}"),
                Expr::Num { value: 0.0 },
            )
        })
        .collect();
    let outc = attr(block, "ez_outc")
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or_else(|| count_numbered_fields(block, "OUT"));
    let outputs = (0..outc)
        .filter_map(|index| parse_output(workspace, block, index))
        .collect();
    Stmt::Call {
        function,
        args,
        outputs,
    }
}

fn parse_builtin(workspace: &Workspace, block: &WorkspaceBlock) -> Option<Stmt> {
    let (builtin, bits) = parse_builtin_opcode(&block.opcode)?;
    let params = builtin.params();
    let argc = attr(block, "ez_argc")
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(params.len());
    let mut args = vec![None; params.len()];
    let mut index = 0;
    while index < params.len() {
        let param = &params[index];
        if bits & TIME_BIT != 0 && is_time_pair(params, index) {
            let (start, length) = parse_time_field(block, param);
            set_arg(&mut args, index, start.map(|value| Expr::Num { value }));
            set_arg(
                &mut args,
                index + 1,
                length.map(|value| Expr::Num { value }),
            );
            index += 2;
            continue;
        }
        if bits & color_bit(params, index) != 0 && is_color_start(params, index) {
            let (h, s, v, a) = parse_color_field(block, param);
            for (offset, value) in [h, s, v, a].into_iter().enumerate() {
                set_arg(
                    &mut args,
                    index + offset,
                    value.map(|value| Expr::Num { value }),
                );
            }
            index += 4;
            continue;
        }
        let direct_menu = bits & menu_bit(params, index) != 0
            && matches!(
                param.kind,
                ez_core::ParamKind::Choice(_) | ez_core::ParamKind::Costume
            );
        let value = if param.kind == ParamKind::Flag {
            if let Some(expr) = optional_input_expr(workspace, block, &param_input(param)) {
                Some(expr)
            } else if let Some(text) = field(block, &bool_field(param)) {
                let unchanged_default = attr(block, &format!("ez_bool_none_{}", param.name))
                    == Some("1")
                    && attr(block, &format!("ez_bool_default_{}", param.name))
                        == Some(text.as_str());
                if unchanged_default {
                    None
                } else {
                    Some(Expr::Bool {
                        value: text == "true",
                    })
                }
            } else {
                None
            }
        } else if direct_menu {
            let text = field(block, &menu_field(param)).unwrap_or_default();
            let unchanged_default = attr(block, &format!("ez_menu_none_{}", param.name))
                == Some("1")
                && attr(block, &format!("ez_menu_default_{}", param.name)) == Some(text.as_str());
            if unchanged_default {
                None
            } else {
                let text = if builtin == Builtin::Shockwave && param.name == "shape" {
                    text.strip_prefix("grid:")
                        .map(str::to_owned)
                        .unwrap_or(text)
                } else {
                    text
                };
                Some(Expr::Text { value: text })
            }
        } else {
            optional_input_expr(workspace, block, &param_input(param))
        };
        let value = if builtin == Builtin::Shockwave
            && param.name == "grid"
            && let Some(shape) = field(block, "F_shape")
        {
            let grid_type = shape.starts_with("grid:");
            match (grid_type, value) {
                (true, None) => Some(Expr::Num { value: 10.0 }),
                (true, Some(Expr::Num { value: 0.0 })) => Some(Expr::Num { value: 10.0 }),
                (false, Some(Expr::Num { value })) if value != 0.0 => None,
                (_, value) => value,
            }
        } else {
            value
        };
        set_arg(&mut args, index, value);
        index += 1;
    }
    while args.len() > argc && args.last().is_some_and(Option::is_none) {
        args.pop();
    }
    let outc = builtin.outputs().len();
    let outputs = (0..outc)
        .filter_map(|index| parse_output(workspace, block, index))
        .collect();
    Some(Stmt::Builtin {
        builtin,
        args,
        outputs,
    })
}

fn set_arg(args: &mut [Option<Expr>], index: usize, value: Option<Expr>) {
    if let Some(slot) = args.get_mut(index) {
        *slot = value;
    }
}

fn parse_time_field(block: &WorkspaceBlock, param: &ez_core::Param) -> (Option<f64>, Option<f64>) {
    let text = field(block, &time_field(param)).unwrap_or_default();
    let unchanged = attr(block, &format!("ez_time_range_{}", param.name)) == Some(text.as_str());
    let missing = if unchanged {
        missing_offsets(attr(block, &format!("ez_time_none_{}", param.name)))
    } else {
        BTreeSet::new()
    };
    let original = if let (Some(start), Some(length)) = (
        attr(block, &format!("ez_time_start_{}", param.name))
            .and_then(|value| value.parse::<f64>().ok()),
        attr(block, &format!("ez_time_length_{}", param.name))
            .and_then(|value| value.parse::<f64>().ok()),
    ) {
        Some((start, length))
    } else {
        None
    };
    let (pair, missing) = if unchanged && let Some(pair) = original {
        (pair, missing)
    } else if let Some(pair) = parse_time_range(&text) {
        (pair, BTreeSet::new())
    } else if let Some(pair) = original {
        (
            pair,
            missing_offsets(attr(block, &format!("ez_time_none_{}", param.name))),
        )
    } else {
        ((0.0, 1.0), BTreeSet::new())
    };
    (
        (!missing.contains(&0)).then_some(pair.0),
        (!missing.contains(&1)).then_some(pair.1),
    )
}

fn parse_color_field(
    block: &WorkspaceBlock,
    param: &ez_core::Param,
) -> (Option<f64>, Option<f64>, Option<f64>, Option<f64>) {
    let text = field(block, &color_field_name(param)).unwrap_or_default();
    let unchanged = attr(block, &format!("ez_color_{}", param.name)) == Some(text.as_str());
    let missing = if unchanged {
        missing_offsets(attr(block, &format!("ez_color_none_{}", param.name)))
    } else {
        BTreeSet::new()
    };
    let original = if let (Some(h), Some(s), Some(v), Some(a)) = (
        attr(block, &format!("ez_h_{}", param.name)).and_then(|value| value.parse::<f64>().ok()),
        attr(block, &format!("ez_s_{}", param.name)).and_then(|value| value.parse::<f64>().ok()),
        attr(block, &format!("ez_v_{}", param.name)).and_then(|value| value.parse::<f64>().ok()),
        attr(block, &format!("ez_a_{}", param.name)).and_then(|value| value.parse::<f64>().ok()),
    ) {
        Some((h, s, v, a))
    } else {
        None
    };
    let (hsva, missing) = if unchanged && let Some(hsva) = original {
        (hsva, missing)
    } else if let Some(hsva) = hex_to_hsva(&text) {
        (hsva, missing)
    } else if let Some(hsva) = original {
        (
            hsva,
            missing_offsets(attr(block, &format!("ez_color_none_{}", param.name))),
        )
    } else {
        ((0.0, 100.0, 100.0, 0.0), BTreeSet::new())
    };
    (
        (!missing.contains(&0)).then_some(hsva.0),
        (!missing.contains(&1)).then_some(hsva.1),
        (!missing.contains(&2)).then_some(hsva.2),
        (!missing.contains(&3)).then_some(hsva.3),
    )
}

fn missing_offsets(text: Option<&str>) -> BTreeSet<usize> {
    text.into_iter()
        .flat_map(|text| text.split(','))
        .filter_map(|part| part.parse::<usize>().ok())
        .collect()
}

fn parse_output(workspace: &Workspace, block: &WorkspaceBlock, index: usize) -> Option<Output> {
    let var = field(block, &format!("OUT{index}"))?;
    if var.is_empty() {
        return None;
    }
    let how = field(block, &format!("OUTHOW{index}"))
        .and_then(|key| assign_from_key(&key))
        .unwrap_or_default();
    let place_index = block
        .inputs
        .get(&format!("OUTINDEX{index}"))
        .and_then(|input| input.visible())
        .map(|_| {
            Box::new(input_expr(
                workspace,
                block,
                &format!("OUTINDEX{index}"),
                Expr::Num { value: 1.0 },
            ))
        });
    Some(Output {
        to: Place {
            var,
            index: place_index,
        },
        how,
    })
}

fn statement_chain(
    workspace: &Workspace,
    block: &WorkspaceBlock,
    name: &str,
    renames: &BTreeMap<String, String>,
    ids: &mut IdAllocator<'_>,
) -> Vec<ProjectBlock> {
    let Some(input) = block.inputs.get(name) else {
        return Vec::new();
    };
    let Some(start) = input.visible() else {
        return Vec::new();
    };
    parse_chain(workspace, start, ids, renames)
}

fn is_statement_opcode(opcode: &str) -> bool {
    parse_assign_opcode(opcode).is_some()
        || matches!(
            opcode,
            "ez_push"
                | "ez_clear"
                | "ez_if"
                | "ez_if_else"
                | "ez_repeat"
                | "ez_repeat_until"
                | "ez_return"
                | "ez_comment"
        )
        || parse_call_opcode(opcode).is_some()
        || parse_builtin_opcode(opcode).is_some()
}

fn optional_input_expr(workspace: &Workspace, block: &WorkspaceBlock, name: &str) -> Option<Expr> {
    let input = block.inputs.get(name)?;
    if let Some(active) = &input.active {
        return workspace
            .blocks
            .get(active)
            .map(|block| parse_expr(workspace, block));
    }
    let shadow = input.shadow.as_ref()?;
    let shadow_block = workspace.blocks.get(shadow)?;
    let expr = parse_expr(workspace, shadow_block);
    let unchanged_default = attr(shadow_block, "ez_none") == Some("1")
        && attr(shadow_block, "ez_default") == Some(expr_key(&expr).as_str());
    if unchanged_default { None } else { Some(expr) }
}

fn input_expr(workspace: &Workspace, block: &WorkspaceBlock, name: &str, fallback: Expr) -> Expr {
    let Some(input) = block.inputs.get(name) else {
        return fallback;
    };
    let Some(child) = input.visible() else {
        return fallback;
    };
    workspace
        .blocks
        .get(child)
        .map(|block| parse_expr(workspace, block))
        .unwrap_or(fallback)
}

fn parse_expr(workspace: &Workspace, block: &WorkspaceBlock) -> Expr {
    match block.opcode.as_str() {
        "math_number" | "math_positive_number" | "math_whole_number" | "math_integer" => {
            Expr::Num {
                value: field(block, "NUM")
                    .and_then(|value| value.parse::<f64>().ok())
                    .unwrap_or(0.0),
            }
        }
        "text" => Expr::Text {
            value: field(block, "TEXT").unwrap_or_default(),
        },
        "ez_bool" => Expr::Bool {
            value: field(block, "VALUE").as_deref() == Some("true"),
        },
        "ez_var" => Expr::Read {
            place: Place {
                var: field(block, "VAR").unwrap_or_default(),
                index: None,
            },
        },
        "data_variable" => Expr::Read {
            place: Place {
                var: field(block, "VARIABLE")
                    .or_else(|| field(block, "VAR"))
                    .unwrap_or_default(),
                index: None,
            },
        },
        "data_listcontents" => Expr::Read {
            place: Place {
                var: field(block, "LIST").unwrap_or_default(),
                index: None,
            },
        },
        "ez_var_at" => Expr::Read {
            place: Place {
                var: field(block, "VAR").unwrap_or_default(),
                index: Some(Box::new(input_expr(
                    workspace,
                    block,
                    "INDEX",
                    Expr::Num { value: 1.0 },
                ))),
            },
        },
        "argument_reporter_string_number" | "argument_reporter_boolean" => Expr::Arg {
            name: field(block, "VALUE")
                .or_else(|| field(block, "NAME"))
                .unwrap_or_default(),
        },
        "ez_arg" => Expr::Arg {
            name: field(block, "NAME").unwrap_or_default(),
        },
        "ez_clock" => Expr::Clock {
            clock: field(block, "CLOCK")
                .and_then(|value| clock_from_key(&value))
                .unwrap_or(ez_core::Clock::Beat),
        },
        "ez_clock_beat" => Expr::Clock {
            clock: ez_core::Clock::Beat,
        },
        "ez_clock_seconds" => Expr::Clock {
            clock: ez_core::Clock::Seconds,
        },
        "ez_clock_section" => Expr::Clock {
            clock: ez_core::Clock::Section,
        },
        "ez_clock_lyric" => Expr::Clock {
            clock: ez_core::Clock::Lyric,
        },
        "ez_not" => Expr::Not {
            a: Box::new(input_expr(
                workspace,
                block,
                "A",
                Expr::Bool { value: false },
            )),
        },
        "ez_round" => Expr::Math {
            kind: ez_core::MathOp::Round,
            a: Box::new(input_expr(workspace, block, "A", Expr::Num { value: 0.0 })),
        },
        "ez_math" => Expr::Math {
            kind: field(block, "KIND")
                .and_then(|value| math_from_key(&value))
                .unwrap_or(ez_core::MathOp::Abs),
            a: Box::new(input_expr(workspace, block, "A", Expr::Num { value: 0.0 })),
        },
        "ez_length" => Expr::Length {
            a: Box::new(input_expr(
                workspace,
                block,
                "A",
                Expr::Text {
                    value: String::new(),
                },
            )),
        },
        "ez_list_length" => Expr::ListLength {
            list: field(block, "LIST").unwrap_or_default(),
        },
        opcode => {
            if let Some(kind) = parse_binary_opcode(opcode) {
                let boolean = matches!(kind, ez_core::BinaryOp::And | ez_core::BinaryOp::Or);
                let fallback = if boolean {
                    Expr::Bool { value: false }
                } else {
                    Expr::Num { value: 0.0 }
                };
                Expr::Binary {
                    kind,
                    a: Box::new(input_expr(workspace, block, "A", fallback.clone())),
                    b: Box::new(input_expr(workspace, block, "B", fallback)),
                }
            } else {
                Expr::Num { value: 0.0 }
            }
        }
    }
}

fn field(block: &WorkspaceBlock, name: &str) -> Option<String> {
    block.fields.get(name).map(|field| field.text.clone())
}

fn attr<'a>(block: &'a WorkspaceBlock, name: &str) -> Option<&'a str> {
    block.attrs.get(name).map(String::as_str)
}

fn count_numbered_inputs(block: &WorkspaceBlock, prefix: &str) -> usize {
    block
        .inputs
        .keys()
        .filter(|name| {
            name.strip_prefix(prefix).is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
        .count()
}

fn count_numbered_fields(block: &WorkspaceBlock, prefix: &str) -> usize {
    block
        .fields
        .keys()
        .filter(|name| {
            name.strip_prefix(prefix).is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
        .count()
}

struct IdAllocator<'a> {
    previous: &'a BTreeMap<String, BlockId>,
    used: BTreeSet<u32>,
    next: u32,
    map: BTreeMap<String, BlockId>,
}

impl<'a> IdAllocator<'a> {
    fn new(base: &Project, previous: &'a BTreeMap<String, BlockId>) -> Self {
        let mut used = BTreeSet::new();
        collect_project_ids(base, &mut used);
        let next = used.iter().next_back().map_or(1, |id| id + 1);
        Self {
            previous,
            used,
            next,
            map: BTreeMap::new(),
        }
    }

    fn id_for(&mut self, internal: &str) -> BlockId {
        if let Some(id) = self.previous.get(internal).copied() {
            self.used.insert(id.0);
            self.map.insert(internal.to_owned(), id);
            return id;
        }
        if let Some(id) = parse_block_ref(internal) {
            self.used.insert(id.0);
            self.map.insert(internal.to_owned(), id);
            return id;
        }
        while self.used.contains(&self.next) {
            self.next += 1;
        }
        let id = BlockId(self.next);
        self.used.insert(self.next);
        self.next += 1;
        self.map.insert(internal.to_owned(), id);
        id
    }
}

fn collect_project_ids(project: &Project, ids: &mut BTreeSet<u32>) {
    collect_block_ids(&project.init, ids);
    collect_block_ids(&project.frame, ids);
    for function in &project.functions {
        collect_block_ids(&function.body, ids);
    }
}

fn collect_block_ids(blocks: &[ProjectBlock], ids: &mut BTreeSet<u32>) {
    for block in blocks {
        ids.insert(block.id.0);
        match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => {
                collect_block_ids(then, ids);
                collect_block_ids(otherwise, ids);
            }
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => {
                collect_block_ids(body, ids);
            }
            _ => {}
        }
    }
}
