//! まとめた入力欄を、式を入れられる通常の入力へ戻す。

use std::collections::BTreeSet;

use ez_core::{Block as ProjectBlock, BlockId, Expr, Project, Stmt};
use rw_blocks::blocks_model::{Block as WorkspaceBlock, Field, Input, Workspace};

use crate::definitions::{color_field_name, menu_field, param_input, time_field};
use crate::schema::{
    TIME_BIT, builtin_opcode, color_bit, default_expr, effective_num, expr_key, hsva_to_hex,
    is_color_start, is_time_pair, menu_bit, number_text, parse_builtin_opcode,
};

pub(crate) fn expand_builtin_inputs(
    workspace: &mut Workspace,
    project: &Project,
    internal: &str,
    block_id: BlockId,
) -> bool {
    let Some(project_block) = find_block(project, block_id) else {
        return false;
    };
    let Stmt::Builtin { builtin, args, .. } = &project_block.stmt else {
        return false;
    };
    let Some(workspace_block) = workspace.blocks.get(internal) else {
        return false;
    };
    let Some((opcode_builtin, bits)) = parse_builtin_opcode(&workspace_block.opcode) else {
        return false;
    };
    if bits == 0 || opcode_builtin != *builtin {
        return false;
    }

    let params = builtin.params();
    let mut inputs = Vec::new();
    let mut fields = Vec::new();
    let mut attrs = Vec::new();
    let mut new_blocks = Vec::new();
    let mut reserved = BTreeSet::new();
    let mut index = 0;
    while index < params.len() {
        let param = &params[index];
        if bits & TIME_BIT != 0 && is_time_pair(params, index) {
            fields.push(time_field(param));
            attrs.extend([
                format!("ez_time_start_{}", param.name),
                format!("ez_time_length_{}", param.name),
                format!("ez_time_range_{}", param.name),
                format!("ez_time_none_{}", param.name),
            ]);
            for offset in 0..2 {
                let param = &params[index + offset];
                let value = args.get(index + offset).and_then(Option::as_ref);
                let (name, input, mut blocks) = optional_constant_input(
                    workspace,
                    &mut reserved,
                    internal,
                    &param_input(param),
                    value,
                    &default_expr(param),
                );
                inputs.push((name, input));
                new_blocks.append(&mut blocks);
            }
            index += 2;
            continue;
        }
        if bits & color_bit(params, index) != 0 && is_color_start(params, index) {
            fields.push(color_field_name(param));
            attrs.extend([
                format!("ez_h_{}", param.name),
                format!("ez_s_{}", param.name),
                format!("ez_v_{}", param.name),
                format!("ez_a_{}", param.name),
                format!("ez_color_{}", param.name),
                format!("ez_color_none_{}", param.name),
            ]);
            for offset in 0..4 {
                let param = &params[index + offset];
                let value = args.get(index + offset).and_then(Option::as_ref);
                let (name, input, mut blocks) = optional_constant_input(
                    workspace,
                    &mut reserved,
                    internal,
                    &param_input(param),
                    value,
                    &default_expr(param),
                );
                inputs.push((name, input));
                new_blocks.append(&mut blocks);
            }
            index += 4;
            continue;
        }
        if bits & menu_bit(params, index) != 0
            && matches!(
                param.kind,
                ez_core::ParamKind::Choice(_) | ez_core::ParamKind::Costume
            )
        {
            fields.push(menu_field(param));
            attrs.extend([
                format!("ez_menu_none_{}", param.name),
                format!("ez_menu_default_{}", param.name),
            ]);
            let value = args.get(index).and_then(Option::as_ref);
            let (name, input, mut blocks) = optional_constant_input(
                workspace,
                &mut reserved,
                internal,
                &param_input(param),
                value,
                &default_expr(param),
            );
            inputs.push((name, input));
            new_blocks.append(&mut blocks);
        }
        index += 1;
    }

    {
        let block = workspace
            .blocks
            .get_mut(internal)
            .expect("さっき確かめたブロックがある");
        block.opcode = builtin_opcode(*builtin, 0);
        for field in fields {
            block.fields.remove(&field);
        }
        for attr in attrs {
            block.attrs.remove(&attr);
        }
        for (name, input) in inputs {
            block.inputs.insert(name, input);
        }
    }
    for (id, block) in new_blocks {
        workspace.blocks.insert(id, block);
    }
    true
}

pub(crate) fn expand_builtin_color(
    workspace: &mut Workspace,
    project: &Project,
    internal: &str,
    block_id: BlockId,
    color: &str,
) -> bool {
    let Some(project_block) = find_block(project, block_id) else {
        return false;
    };
    let Stmt::Builtin { builtin, args, .. } = &project_block.stmt else {
        return false;
    };
    let Some(workspace_block) = workspace.blocks.get(internal) else {
        return false;
    };
    let Some((opcode_builtin, bits)) = parse_builtin_opcode(&workspace_block.opcode) else {
        return false;
    };
    if opcode_builtin != *builtin {
        return false;
    }
    let params = builtin.params();
    let Some(index) = builtin
        .param_index(color)
        .filter(|index| is_color_start(params, *index))
    else {
        return false;
    };
    let bit = color_bit(params, index);
    if bits & bit == 0 {
        return false;
    }

    let mut inputs = Vec::new();
    let mut new_blocks = Vec::new();
    let mut reserved = BTreeSet::new();
    for offset in 0..4 {
        let param = &params[index + offset];
        let value = args.get(index + offset).and_then(Option::as_ref);
        let (name, input, mut blocks) = optional_constant_input(
            workspace,
            &mut reserved,
            internal,
            &param_input(param),
            value,
            &default_expr(param),
        );
        inputs.push((name, input));
        new_blocks.append(&mut blocks);
    }
    let param = &params[index];
    let attrs = [
        format!("ez_h_{}", param.name),
        format!("ez_s_{}", param.name),
        format!("ez_v_{}", param.name),
        format!("ez_a_{}", param.name),
        format!("ez_color_{}", param.name),
        format!("ez_color_none_{}", param.name),
    ];
    {
        let block = workspace
            .blocks
            .get_mut(internal)
            .expect("さっき確かめたブロックがある");
        block.opcode = builtin_opcode(*builtin, bits & !bit);
        block.fields.remove(&color_field_name(param));
        for attr in attrs {
            block.attrs.remove(&attr);
        }
        for (name, input) in inputs {
            block.inputs.insert(name, input);
        }
    }
    for (id, block) in new_blocks {
        workspace.blocks.insert(id, block);
    }
    true
}

pub(crate) fn collapse_builtin_color(
    workspace: &mut Workspace,
    project: &Project,
    internal: &str,
    block_id: BlockId,
    color: &str,
) -> bool {
    let Some(project_block) = find_block(project, block_id) else {
        return false;
    };
    let Stmt::Builtin { builtin, args, .. } = &project_block.stmt else {
        return false;
    };
    let Some(workspace_block) = workspace.blocks.get(internal) else {
        return false;
    };
    let Some((opcode_builtin, bits)) = parse_builtin_opcode(&workspace_block.opcode) else {
        return false;
    };
    if opcode_builtin != *builtin {
        return false;
    }
    let params = builtin.params();
    let Some(index) = builtin
        .param_index(color)
        .filter(|index| is_color_start(params, *index))
    else {
        return false;
    };
    let bit = color_bit(params, index);
    if bits & bit != 0 {
        return false;
    }
    let Some((h, s, v, a)) = (0..4)
        .map(|offset| effective_num(args, params, index + offset))
        .collect::<Option<Vec<_>>>()
        .and_then(|values| match values.as_slice() {
            [h, s, v, a] => Some((*h, *s, *v, *a)),
            _ => None,
        })
    else {
        return false;
    };

    let mut remove_blocks = Vec::new();
    {
        let block = workspace
            .blocks
            .get_mut(internal)
            .expect("さっき確かめたブロックがある");
        for offset in 0..4 {
            let input_name = param_input(&params[index + offset]);
            if let Some(input) = block.inputs.remove(&input_name) {
                remove_blocks.extend(input.active.into_iter().chain(input.shadow));
            }
        }
        let param = &params[index];
        block.opcode = builtin_opcode(*builtin, bits | bit);
        block.fields.insert(
            color_field_name(param),
            Field {
                text: hsva_to_hex(h, s, v, a),
                ..Field::default()
            },
        );
        for (key, value) in [("ez_h", h), ("ez_s", s), ("ez_v", v), ("ez_a", a)] {
            block
                .attrs
                .insert(format!("{key}_{}", param.name), number_text(value));
        }
        let hex = hsva_to_hex(h, s, v, a);
        block.attrs.insert(format!("ez_color_{}", param.name), hex);
        let missing: Vec<String> = (index..=index + 3)
            .filter(|i| args.get(*i).and_then(Option::as_ref).is_none())
            .map(|i| (i - index).to_string())
            .collect();
        if missing.is_empty() {
            block.attrs.remove(&format!("ez_color_none_{}", param.name));
        } else {
            block
                .attrs
                .insert(format!("ez_color_none_{}", param.name), missing.join(","));
        }
    }
    for id in remove_blocks {
        workspace.blocks.remove(&id);
    }
    true
}

fn optional_constant_input(
    workspace: &Workspace,
    reserved: &mut BTreeSet<String>,
    parent: &str,
    name: &str,
    value: Option<&Expr>,
    default: &Expr,
) -> (String, Input, Vec<(String, WorkspaceBlock)>) {
    let shadow_id = unique_id(workspace, reserved, &format!("{parent}_{name}_s"));
    let mut shadow = primitive_block(default, true);
    shadow.attrs.insert("ez_none".to_owned(), "1".to_owned());
    shadow
        .attrs
        .insert("ez_default".to_owned(), expr_key(default));
    let mut blocks = vec![(shadow_id.clone(), shadow)];
    let active = value.map(|expr| {
        let id = unique_id(workspace, reserved, &format!("{parent}_{name}_a"));
        let expr = if is_constant(expr) {
            (*expr).clone()
        } else {
            (*default).clone()
        };
        blocks.push((id.clone(), primitive_block(&expr, false)));
        id
    });
    (
        name.to_owned(),
        Input {
            statement: false,
            active,
            shadow: Some(shadow_id),
        },
        blocks,
    )
}

fn unique_id(workspace: &Workspace, reserved: &mut BTreeSet<String>, base: &str) -> String {
    if !workspace.blocks.contains_key(base) && reserved.insert(base.to_owned()) {
        return base.to_owned();
    }
    for index in 2.. {
        let id = format!("{base}_{index}");
        if !workspace.blocks.contains_key(&id) && reserved.insert(id.clone()) {
            return id;
        }
    }
    unreachable!()
}

fn primitive_block(expr: &Expr, shadow: bool) -> WorkspaceBlock {
    let (opcode, name, text) = match expr {
        Expr::Num { value } => ("math_number", "NUM", number_text(*value)),
        Expr::Bool { value } => (
            "ez_bool",
            "VALUE",
            if *value { "true" } else { "false" }.to_owned(),
        ),
        Expr::Text { value } => ("text", "TEXT", value.clone()),
        _ => ("text", "TEXT", String::new()),
    };
    WorkspaceBlock {
        opcode: opcode.to_owned(),
        shadow,
        fields: [(
            name.to_owned(),
            Field {
                text,
                ..Field::default()
            },
        )]
        .into_iter()
        .collect(),
        ..WorkspaceBlock::default()
    }
}

fn is_constant(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Num { .. } | Expr::Text { .. } | Expr::Bool { .. }
    )
}

fn find_block(project: &Project, id: BlockId) -> Option<&ProjectBlock> {
    find_in_blocks(&project.init, id)
        .or_else(|| find_in_blocks(&project.frame, id))
        .or_else(|| {
            project
                .functions
                .iter()
                .find_map(|function| find_in_blocks(&function.body, id))
        })
}

fn find_in_blocks(blocks: &[ProjectBlock], id: BlockId) -> Option<&ProjectBlock> {
    for block in blocks {
        if block.id == id {
            return Some(block);
        }
        let nested = match &block.stmt {
            Stmt::If {
                then, otherwise, ..
            } => find_in_blocks(then, id).or_else(|| find_in_blocks(otherwise, id)),
            Stmt::Repeat { body, .. } | Stmt::RepeatUntil { body, .. } => find_in_blocks(body, id),
            _ => None,
        };
        if nested.is_some() {
            return nested;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ez_core::{Block, BlockId, Builtin, Expr, FORMAT, Project, Stage, Stmt, Timeline};
    use rw_blocks::blocks_model::Workspace;

    use super::{collapse_builtin_color, expand_builtin_color, expand_builtin_inputs};
    use crate::convert::{document_for_project, project_from_workspace};

    fn project() -> Project {
        let mut args = vec![None; Builtin::Easing.params().len()];
        args[Builtin::Easing.param_index("start").unwrap()] = Some(Expr::Num { value: 4.0 });
        args[Builtin::Easing.param_index("length").unwrap()] = Some(Expr::Num { value: 4.0 });
        Project {
            format: FORMAT,
            name: "expand".to_owned(),
            stage: Stage {
                width: 480,
                height: 360,
                fps: 60.0,
            },
            timeline: Timeline {
                bpm: 120.0,
                offset: 0.0,
                end: 8.0,
                music: None,
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: Vec::new(),
            functions: Vec::new(),
            init: Vec::new(),
            frame: vec![Block {
                id: BlockId(1),
                stmt: Stmt::Builtin {
                    builtin: Builtin::Easing,
                    args,
                    outputs: Vec::new(),
                },
            }],
            costumes: Vec::new(),
            sounds: Vec::new(),
        }
    }

    #[test]
    fn collapsed_inputs_expand_without_changing_the_project() {
        let project = project();
        let document = document_for_project(&project, &BTreeMap::new());
        let mut workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
        assert!(workspace.blocks["b1"].opcode.ends_with("_5"));

        assert!(expand_builtin_inputs(
            &mut workspace,
            &project,
            "b1",
            BlockId(1)
        ));
        let block = &workspace.blocks["b1"];
        assert!(block.opcode.ends_with("_0"));
        assert!(block.inputs.contains_key("P_start"));
        assert!(block.inputs.contains_key("P_length"));
        assert!(block.inputs.contains_key("P_kind"));

        let (roundtrip, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
        assert_eq!(roundtrip, project);
    }

    #[test]
    fn color_inputs_expand_and_collapse_without_changing_the_project() {
        let mut args = vec![None; Builtin::HsvaQueue.params().len()];
        args[Builtin::HsvaQueue.param_index("h").unwrap()] = Some(Expr::Num { value: 20.0 });
        args[Builtin::HsvaQueue.param_index("s").unwrap()] = Some(Expr::Num { value: 50.0 });
        args[Builtin::HsvaQueue.param_index("v").unwrap()] = Some(Expr::Num { value: 80.0 });
        args[Builtin::HsvaQueue.param_index("a").unwrap()] = Some(Expr::Num { value: 10.0 });
        let mut project = project();
        project.frame[0].stmt = Stmt::Builtin {
            builtin: Builtin::HsvaQueue,
            args,
            outputs: Vec::new(),
        };
        let document = document_for_project(&project, &BTreeMap::new());
        let mut workspace = Workspace::parse(&document.workspace_xml).expect("XML が読める");
        let collapsed_opcode = workspace.blocks["b1"].opcode.clone();
        assert!(collapsed_opcode.ends_with("_6"));

        assert!(expand_builtin_color(
            &mut workspace,
            &project,
            "b1",
            BlockId(1),
            "h"
        ));
        let block = &workspace.blocks["b1"];
        assert!(block.opcode.ends_with("_4"));
        for name in ["P_h", "P_s", "P_v", "P_a"] {
            assert!(block.inputs.contains_key(name), "{name} がない");
        }
        let (expanded, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
        assert_eq!(expanded, project);

        assert!(collapse_builtin_color(
            &mut workspace,
            &expanded,
            "b1",
            BlockId(1),
            "h"
        ));
        let block = &workspace.blocks["b1"];
        assert_eq!(block.opcode, collapsed_opcode);
        assert!(block.fields.contains_key("C_h"));
        for name in ["P_h", "P_s", "P_v", "P_a"] {
            assert!(!block.inputs.contains_key(name), "{name} が残っている");
        }
        let (roundtrip, _) = project_from_workspace(&workspace, &project, &BTreeMap::new());
        assert_eq!(roundtrip, project);
    }
}
