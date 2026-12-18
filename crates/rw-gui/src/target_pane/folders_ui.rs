//! Shared per-pane state, prompt modals, and context menu helpers for the `folders` addon.

use std::collections::HashSet;

use egui::{Id, Pos2, Ui};
use rw_addons::folders::{self, ReorderPlan};
use rw_bridge::Runtime;
use rw_core::{Alert, AppState, PromptRequest};
use serde_json::json;

use super::widgets::{self, ContextMenuItem, raw};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderTargetKind {
    Sprite,
    Costume,
    Sound,
}

impl FolderTargetKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Sprite => "sprite",
            Self::Costume => "costume",
            Self::Sound => "sound",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum PendingFolderPrompt {
    Create {
        request_id: u64,
        kind: FolderTargetKind,
        target_id: Option<String>,
        item_key: serde_json::Value,
        select_open: bool,
    },
    Rename {
        request_id: u64,
        kind: FolderTargetKind,
        target_id: Option<String>,
        old_folder: String,
    },
}

#[derive(Clone, Default)]
pub(crate) struct FolderPaneState {
    pub project_gen: u64,
    pub open_folders: HashSet<String>,
    pub prev_selected: Option<String>,
    pub pending_prompt: Option<PendingFolderPrompt>,
    pub last_synced_folder: Option<Option<String>>,
}

pub(crate) fn load_pane_state(
    ui: &Ui,
    pane_id: Id,
    project_gen: u64,
    selected_key: Option<&str>,
    selected_folder: Option<&str>,
) -> FolderPaneState {
    let mut pane = ui
        .data_mut(|d| d.remove_temp::<FolderPaneState>(pane_id))
        .unwrap_or_default();
    if pane.project_gen != project_gen {
        pane.project_gen = project_gen;
        pane.open_folders.clear();
        pane.prev_selected = None;
        pane.pending_prompt = None;
        pane.last_synced_folder = None;
    }
    // Auto-open the selected item's folder on initial mount or when selection changes
    // (matches upstream folders/userscript.js:588-650).
    if selected_key != pane.prev_selected.as_deref() {
        pane.prev_selected = selected_key.map(ToOwned::to_owned);
        if let Some(folder) = selected_folder {
            pane.open_folders.insert(folder.to_owned());
        }
    }
    pane
}

pub(crate) fn save_pane_state(ui: &Ui, pane_id: Id, pane: FolderPaneState) {
    ui.data_mut(|d| d.insert_temp(pane_id, pane));
}

pub(crate) fn sync_current_folder(
    pane: &mut FolderPaneState,
    kind: FolderTargetKind,
    selected_folder: Option<&str>,
    folders_enabled: bool,
) {
    let active = if folders_enabled {
        selected_folder
            .filter(|f| pane.open_folders.contains(*f))
            .map(ToOwned::to_owned)
    } else {
        None
    };
    if pane.last_synced_folder.as_ref() != Some(&active) {
        pane.last_synced_folder = Some(active.clone());
        rw_addons::Addons::set_current_folder(kind.as_str(), active.as_deref());
    }
}

pub(crate) fn poll_folder_prompt(
    state: &mut AppState,
    pane: &mut FolderPaneState,
    rt: &mut dyn Runtime,
) {
    let Some(pending) = pane.pending_prompt.clone() else {
        return;
    };
    let req_id = match &pending {
        PendingFolderPrompt::Create { request_id, .. }
        | PendingFolderPrompt::Rename { request_id, .. } => *request_id,
    };
    let Some(outcome) = state.modals.take_prompt_result_matching(req_id) else {
        // Clear pending if modal was cancelled/closed without submitting.
        if !state.modals.is_open(rw_core::ModalKind::Prompt) {
            pane.pending_prompt = None;
        }
        return;
    };
    pane.pending_prompt = None;
    let new_folder = outcome.value.trim().to_owned();
    if !folders::is_valid_folder_name(&new_folder) {
        let msg = rw_i18n::addon_msg_or("folders/name-not-allowed", "Invalid folder name");
        state.modals.alert(Alert::warn(msg));
        return;
    }
    let folder_val = (!new_folder.is_empty()).then_some(new_folder);
    match pending {
        PendingFolderPrompt::Create {
            kind,
            target_id,
            item_key,
            select_open,
            ..
        } => {
            if select_open && let Some(ref folder) = folder_val {
                pane.open_folders.insert(folder.clone());
            }
            rt.send(raw(
                "setItemFolder",
                json!([kind.as_str(), target_id, item_key, folder_val]).to_string(),
            ));
        }
        PendingFolderPrompt::Rename {
            kind,
            target_id,
            old_folder,
            ..
        } => {
            let was_open = pane.open_folders.remove(&old_folder);
            if was_open && let Some(ref next) = folder_val {
                pane.open_folders.insert(next.clone());
            }
            rt.send(raw(
                "renameFolder",
                json!([kind.as_str(), target_id, old_folder, folder_val]).to_string(),
            ));
        }
    }
}

pub(crate) fn open_folder_context_menu(ui: &Ui, menu_id: Id, pos: Pos2, folder_name: &str) {
    let rename_label = rw_i18n::addon_msg_or("folders/rename-folder", "rename folder");
    let remove_label = rw_i18n::addon_msg_or("folders/remove-folder", "remove folder");
    widgets::open_context_menu(
        ui,
        menu_id,
        pos,
        vec![
            ContextMenuItem::local(rename_label, false, format!("folder:rename:{folder_name}")),
            ContextMenuItem::local(remove_label, false, format!("folder:remove:{folder_name}")),
        ],
    );
}

pub(crate) fn append_asset_folder_menu_items(
    items: &mut Vec<ContextMenuItem>,
    current_folder: Option<&str>,
    all_folders: &[String],
    item_key: &str,
) {
    let create_label = rw_i18n::addon_msg_or("folders/create-folder", "create folder");
    items.push(ContextMenuItem::local(
        create_label,
        true,
        format!("folder:create:{item_key}"),
    ));
    if current_folder.is_some() {
        let remove_label =
            rw_i18n::addon_msg_or("folders/remove-from-folder", "remove from folder");
        items.push(ContextMenuItem::local(
            remove_label,
            false,
            format!("folder:set:{item_key}:"),
        ));
    }
    for folder in all_folders {
        if current_folder == Some(folder.as_str()) {
            continue;
        }
        let translated = rw_i18n::addon_msg_args("folders/add-to-folder", &[("folder", folder)]);
        let label = if translated.is_empty() || translated == "folders/add-to-folder" {
            format!("add to folder: {folder}")
        } else {
            translated
        };
        items.push(ContextMenuItem::local(
            label,
            false,
            format!("folder:set:{item_key}:{folder}"),
        ));
    }
}

/// Handle a `MenuResult::Local(action)` returned from a sprite/costume/sound context menu.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_folder_menu_action(
    action: &str,
    kind: FolderTargetKind,
    target_id: Option<String>,
    selected_item_key: Option<&str>,
    default_item_name: impl FnOnce(&str) -> String,
    modals: &mut rw_core::Modals,
    pane: &mut FolderPaneState,
    rt: &mut dyn Runtime,
) {
    if let Some(old_folder) = action.strip_prefix("folder:rename:") {
        let title = rw_i18n::addon_msg_or("folders/rename-folder-prompt-title", "Rename Folder");
        let label = rw_i18n::addon_msg_or("folders/rename-folder-prompt", "Rename folder to:");
        let req_id = modals.request_prompt(PromptRequest::text(0, title, label, old_folder));
        pane.pending_prompt = Some(PendingFolderPrompt::Rename {
            request_id: req_id,
            kind,
            target_id,
            old_folder: old_folder.to_owned(),
        });
    } else if let Some(old_folder) = action.strip_prefix("folder:remove:") {
        pane.open_folders.remove(old_folder);
        rt.send(raw(
            "renameFolder",
            json!([
                kind.as_str(),
                target_id,
                old_folder,
                serde_json::Value::Null
            ])
            .to_string(),
        ));
    } else if let Some(item_key) = action.strip_prefix("folder:create:") {
        let title = rw_i18n::addon_msg_or("folders/name-prompt-title", "Create Folder");
        let label = rw_i18n::addon_msg_or("folders/name-prompt", "Name of folder:");
        let default_name = default_item_name(item_key);
        let req_id = modals.request_prompt(PromptRequest::text(0, title, label, default_name));
        let key_json = match kind {
            FolderTargetKind::Sprite => json!(item_key),
            FolderTargetKind::Costume | FolderTargetKind::Sound => {
                json!(item_key.parse::<usize>().unwrap_or(0))
            }
        };
        pane.pending_prompt = Some(PendingFolderPrompt::Create {
            request_id: req_id,
            kind,
            target_id,
            item_key: key_json,
            select_open: selected_item_key == Some(item_key),
        });
    } else if let Some(rest) = action.strip_prefix("folder:set:")
        && let Some((item_key, folder)) = rest.split_once(':')
    {
        let folder_val = (!folder.is_empty()).then_some(folder);
        if selected_item_key == Some(item_key)
            && let Some(f) = folder_val
        {
            pane.open_folders.insert(f.to_owned());
        }
        let key_json = match kind {
            FolderTargetKind::Sprite => json!(item_key),
            FolderTargetKind::Costume | FolderTargetKind::Sound => {
                json!(item_key.parse::<usize>().unwrap_or(0))
            }
        };
        rt.send(raw(
            "setItemFolder",
            json!([kind.as_str(), target_id, key_json, folder_val]).to_string(),
        ));
    }
}

pub(crate) fn send_folder_reorder(
    rt: &mut dyn Runtime,
    kind: FolderTargetKind,
    target_id: Option<&str>,
    plan: &ReorderPlan,
) {
    rt.send(raw(
        "applyFolderReorder",
        json!([{
            "kind": kind.as_str(),
            "targetId": target_id,
            "movingIndices": plan.moving_indices,
            "insertIndex": plan.insert_index,
            "newFolder": plan.new_folder,
            "updateFolder": plan.update_folder,
        }])
        .to_string(),
    ));
}

pub(crate) fn folder_details(open: bool) -> &'static str {
    if open {
        rw_i18n::addon_msg_or("folders/open-folder", "Opened")
    } else {
        rw_i18n::addon_msg_or("folders/closed-folder", "Folder")
    }
}
