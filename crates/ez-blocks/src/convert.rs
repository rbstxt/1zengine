//! `Project` と rw-blocks ワークスペースの往復変換。

use std::collections::BTreeMap;

use ez_core::{BlockId, Project};
use rw_blocks::blocks_model::Workspace;

use crate::BlockSection;

use crate::definitions::definitions_json;
use crate::xml_read::{WorkspaceConversion, section_workspace_to_project, workspace_to_project};
use crate::xml_write::{Positions, section_workspace_xml, toolbox_xml, workspace_xml};

#[derive(Clone, Debug)]
pub struct WorkspaceDocument {
    pub workspace_xml: String,
    pub toolbox_xml: String,
    pub definitions_json: String,
}

/// `Project` 全体を編集用の XML とブロック定義に変える。
///
/// この変換はプロジェクトを開いたとき、または変数と関数の構成が変わったときだけ行う。
pub fn document_for_project(
    project: &Project,
    positions: &BTreeMap<String, (f32, f32)>,
) -> WorkspaceDocument {
    WorkspaceDocument {
        workspace_xml: workspace_xml(project, positions),
        toolbox_xml: toolbox_xml(project),
        definitions_json: definitions_json(project),
    }
}

/// 1 つの編集場所だけを XML に変える。パレットと定義はどの場所でも同じものを返す。
pub fn document_for_section(
    project: &Project,
    section: BlockSection,
    positions: &BTreeMap<String, (f32, f32)>,
) -> WorkspaceDocument {
    WorkspaceDocument {
        workspace_xml: section_workspace_xml(project, section, positions),
        toolbox_xml: toolbox_xml(project),
        definitions_json: definitions_json(project),
    }
}

/// ワークスペースを `base` の隠れた関数やプロジェクト情報と合体して `Project` に戻す。
///
/// `previous_ids` には前回の変換で得た内部 ID の対応を渡す。新しいブロックには、
/// 既存のどの `BlockId` とも重ならない単調増加の番号を付ける。
pub fn project_from_workspace(
    workspace: &Workspace,
    base: &Project,
    previous_ids: &BTreeMap<String, BlockId>,
) -> (Project, BTreeMap<String, BlockId>) {
    let WorkspaceConversion { project, id_map } =
        workspace_to_project(workspace, base, previous_ids);
    (project, id_map)
}

/// 1 つの編集場所のワークスペースを `Project` に戻す。他の場所は `base` を保つ。
pub fn project_from_section_workspace(
    workspace: &Workspace,
    base: &Project,
    previous_ids: &BTreeMap<String, BlockId>,
    section: BlockSection,
) -> (Project, BTreeMap<String, BlockId>) {
    let WorkspaceConversion { project, id_map } =
        section_workspace_to_project(workspace, base, previous_ids, section);
    (project, id_map)
}

/// 現在のワークスペースにあるルートブロックの位置を拾う。
pub(crate) fn root_positions(workspace: &Workspace) -> Positions {
    workspace
        .roots
        .iter()
        .filter_map(|id| {
            workspace
                .blocks
                .get(id)
                .map(|block| (id.clone(), (block.at.x, block.at.y)))
        })
        .collect()
}
