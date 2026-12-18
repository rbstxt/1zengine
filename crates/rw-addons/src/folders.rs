//! The folder addon stores folder names in sprite, costume and sound names.
//!
//! Ported from `reference/scratch-gui/src/addons/addons/folders/userscript.js` (GPL-3.0).

use std::collections::{HashMap, HashSet};

use egui::{Color32, ImageSource, load::Bytes};

use crate::SettingsStore;

const DIVIDER: &str = "//";
const RESERVED: [&str; 5] = ["_mouse_", "_stage_", "_edge_", "_myself_", "_random_"];

#[derive(Debug, PartialEq, Eq)]
pub enum AssetRow<'a> {
    Item {
        index: usize,
        label: &'a str,
    },
    Folder {
        name: &'a str,
        items: Vec<(usize, &'a str)>,
    },
}

/// Contiguous display model matching upstream `processItems` (`folders/userscript.js`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayItem {
    Folder {
        name: String,
        occurrence: usize,
        open: bool,
        /// Real 0-based indices into the underlying sprites/costumes/sounds slice.
        members: Vec<usize>,
    },
    Item {
        real_index: usize,
        label: String,
        in_folder: Option<String>,
    },
}

/// Atomic reorder plan computed from display-space drag indices (`abstractReorder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderPlan {
    /// Real 0-based indices being moved (1 item, or all members of a dragged folder).
    pub moving_indices: Vec<usize>,
    /// 0-based insertion index into the array AFTER removing `moving_indices`.
    pub insert_index: usize,
    /// Target folder for non-folder items (`None` = root). Ignored if `!update_folder`.
    pub new_folder: Option<String>,
    /// True only when a non-folder item moved into/out of/between folders.
    pub update_folder: bool,
}

pub fn split_name(name: &str) -> (Option<&str>, &str) {
    match name.split_once(DIVIDER) {
        Some((folder, item)) if !folder.is_empty() => (Some(folder), item),
        _ => (None, name),
    }
}

/// Empty string is valid (means removing the folder).
pub fn is_valid_folder_name(name: &str) -> bool {
    !name.contains(DIVIDER) && !name.ends_with('/')
}

pub fn ensure_not_reserved(name: &str) -> String {
    if name.is_empty() || RESERVED.contains(&name) {
        format!("{name}2")
    } else {
        name.to_owned()
    }
}

pub fn set_folder_of_name(name: &str, folder: Option<&str>) -> String {
    let (_, base) = split_name(name);
    match folder.filter(|f| !f.is_empty()) {
        Some(folder) => format!("{folder}{DIVIDER}{base}"),
        None => base.to_owned(),
    }
}

pub fn set_folder_of_sprite_name(name: &str, folder: Option<&str>) -> String {
    ensure_not_reserved(&set_folder_of_name(name, folder))
}

pub fn rename_into_folder(name: &str, folder: Option<&str>) -> Option<String> {
    let (_, item) = split_name(name);
    let folder = folder.filter(|folder| !folder.is_empty());
    Some(match folder {
        Some(folder) if !is_valid_folder_name(folder) => return None,
        Some(folder) => format!("{folder}{DIVIDER}{item}"),
        None if RESERVED.contains(&item) => format!("{item}2"),
        None if item.is_empty() => String::from("2"),
        None => item.to_owned(),
    })
}

/// Java `String.hashCode()` over UTF-16 code units (exact match to JS `hashCode`).
pub fn hash_code(s: &str) -> i32 {
    let mut hash = 0_i32;
    for unit in s.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    hash
}

fn mulberry32_next(a: &mut u32) -> f64 {
    *a = a.wrapping_add(0x6d2b_79f5);
    let mut t = *a;
    t = (t ^ (t >> 15)).wrapping_mul(t | 1);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
    f64::from(t ^ (t >> 14)) / 4_294_967_296.0
}

/// Deterministic folder hue in `[0, 360)` matching `getFolderHue` (`folders/userscript.js:160-207`).
pub fn folder_hue(folder_name: &str) -> f32 {
    let mut seed = hash_code(folder_name) as u32;
    for _ in 0..4 {
        let _ = mulberry32_next(&mut seed);
    }
    (mulberry32_next(&mut seed) * 360.0) as f32
}

fn hsla_to_color32(hue_deg: f32, sat: f32, light: f32, alpha: u8) -> Color32 {
    let h = ((hue_deg % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = light - c * 0.5;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let to_u8 = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(to_u8(r1), to_u8(g1), to_u8(b1), alpha)
}

/// Standard tile tint: `hsla(hue, 100%, 85%, 0.5)`.
pub fn folder_color(folder_name: &str) -> Color32 {
    hsla_to_color32(folder_hue(folder_name), 1.0, 0.85, 128)
}

/// Raised highlight tint: `hsla(hue, 100%, 77%, 1.0)`.
pub fn folder_raised_color(folder_name: &str) -> Color32 {
    hsla_to_color32(folder_hue(folder_name), 1.0, 0.77, 255)
}

/// Upstream `folders/folder.svg` icon for opened folder tiles.
pub fn folder_icon() -> ImageSource<'static> {
    ImageSource::Bytes {
        uri: "bytes://addon-folders/folder.svg".into(),
        bytes: Bytes::Static(include_bytes!("../assets/icons/folder.svg")),
    }
}

/// Unique folder names in order of appearance.
pub fn all_folder_names(display: &[DisplayItem]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in display {
        if let DisplayItem::Folder { name, .. } = item
            && seen.insert(name.clone())
        {
            out.push(name.clone());
        }
    }
    out
}

/// Exact port of `abstractReorder` (`folders/userscript.js:1025-1144`).
pub fn plan_reorder(
    display: &[DisplayItem],
    total_real: usize,
    from_display: usize,
    to_display: usize,
) -> Option<ReorderPlan> {
    if display.is_empty() {
        return None;
    }
    let from = from_display.min(display.len() - 1);
    let to = to_display.min(display.len() - 1);
    if from == to {
        return None;
    }

    let (is_folder, moving_indices, orig_in_folder) = match &display[from] {
        DisplayItem::Folder { members, .. } => {
            if members.is_empty() {
                return None;
            }
            (true, members.clone(), None)
        }
        DisplayItem::Item {
            real_index,
            in_folder,
            ..
        } => (false, vec![*real_index], in_folder.clone()),
    };

    if let DisplayItem::Item { real_index, .. } = &display[to]
        && moving_indices.contains(real_index)
    {
        return None;
    }

    let remaining: Vec<usize> = (0..total_real)
        .filter(|idx| !moving_indices.contains(idx))
        .collect();

    let (insert_index, new_folder) = if to == 0 {
        (0, None)
    } else if to == display.len() - 1 {
        (remaining.len(), None)
    } else {
        match &display[to] {
            DisplayItem::Item {
                real_index,
                in_folder,
                ..
            } => {
                let pos = remaining.iter().position(|&r| r == *real_index)?;
                let insert_index = if to > from { pos + 1 } else { pos };
                (insert_index, in_folder.clone())
            }
            DisplayItem::Folder {
                name,
                open,
                members,
                ..
            } => {
                let (anchor, offset, target_folder) = if to < from {
                    (*members.first()?, 0usize, None)
                } else if *open {
                    (*members.first()?, 0usize, Some(name.clone()))
                } else {
                    (*members.last()?, 1usize, None)
                };
                let insert_index = match remaining.iter().position(|&r| r == anchor) {
                    Some(pos) => pos + offset,
                    // Edge case: dragging first member onto its own folder tile unwraps it.
                    None => (anchor + offset).min(remaining.len()),
                };
                (insert_index, target_folder)
            }
        }
    };

    // Folders cannot be nested inside other folders.
    if is_folder && new_folder.is_some() {
        return None;
    }

    let update_folder = !is_folder && orig_in_folder != new_folder;
    Some(ReorderPlan {
        moving_indices,
        insert_index,
        new_folder,
        update_folder,
    })
}

impl SettingsStore {
    /// Supply items in VM order. Ordinals always refer to that original list.
    /// Keep the expanded state per pane and per editing target in the caller.
    pub fn asset_rows<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<AssetRow<'a>> {
        let mut folders = HashMap::new();
        let mut rows = Vec::new();
        for (index, name) in names.into_iter().enumerate() {
            let (folder, label) = if self.enabled("folders") {
                split_name(name)
            } else {
                (None, name)
            };
            if let Some(folder) = folder {
                if let Some(row) = folders.get(folder).copied() {
                    if let AssetRow::Folder { items, .. } = &mut rows[row] {
                        items.push((index, label));
                    }
                } else {
                    folders.insert(folder, rows.len());
                    rows.push(AssetRow::Folder {
                        name: folder,
                        items: vec![(index, label)],
                    });
                }
            } else {
                rows.push(AssetRow::Item { index, label });
            }
        }
        rows
    }

    /// Contiguous folder display list matching upstream `processItems`.
    pub fn folder_display_items<'a>(
        &self,
        names: &[&'a str],
        open_folders: &HashSet<String>,
    ) -> Vec<DisplayItem> {
        if !self.enabled("folders") {
            return names
                .iter()
                .enumerate()
                .map(|(real_index, &name)| DisplayItem::Item {
                    real_index,
                    label: name.to_owned(),
                    in_folder: None,
                })
                .collect();
        }
        let mut result = Vec::with_capacity(names.len());
        let mut occurrences: HashMap<&'a str, usize> = HashMap::new();
        let mut i = 0;
        while i < names.len() {
            let (folder, label) = split_name(names[i]);
            if let Some(folder_name) = folder {
                let occurrence = *occurrences.entry(folder_name).or_insert(0);
                *occurrences.get_mut(folder_name).unwrap() += 1;
                let mut members = vec![i];
                let mut member_labels = vec![(i, label)];
                i += 1;
                while i < names.len() {
                    let (next_folder, next_label) = split_name(names[i]);
                    if next_folder == Some(folder_name) {
                        members.push(i);
                        member_labels.push((i, next_label));
                        i += 1;
                    } else {
                        break;
                    }
                }
                let open = open_folders.contains(folder_name);
                result.push(DisplayItem::Folder {
                    name: folder_name.to_owned(),
                    occurrence,
                    open,
                    members,
                });
                if open {
                    for (real_index, item_label) in member_labels {
                        result.push(DisplayItem::Item {
                            real_index,
                            label: item_label.to_owned(),
                            in_folder: Some(folder_name.to_owned()),
                        });
                    }
                }
            } else {
                result.push(DisplayItem::Item {
                    real_index: i,
                    label: label.to_owned(),
                    in_folder: None,
                });
                i += 1;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_code_and_hue_match_js() {
        // Verified directly against JS String.hashCode + mulberry32 (discard 4, take 5th * 360)
        assert_eq!(hash_code("Hero"), 2_245_658);
        assert_eq!(hash_code("Poses"), 77_302_242);
        assert_eq!(hash_code("SFX"), 82_021);
        assert!((folder_hue("Hero") - 71.76154).abs() < 1e-3);
        assert!((folder_hue("Poses") - 20.77943).abs() < 1e-3);
        assert!((folder_hue("SFX") - 14.38739).abs() < 1e-3);
        assert_eq!(folder_color("Hero").a(), 128);
        assert_eq!(folder_raised_color("Hero").a(), 255);
    }

    #[test]
    fn moving_a_costume_replaces_or_removes_its_folder_prefix() {
        assert_eq!(set_folder_of_name("Idle", Some("Poses")), "Poses//Idle");
        assert_eq!(
            set_folder_of_name("Old//Idle", Some("Poses")),
            "Poses//Idle"
        );
        assert_eq!(set_folder_of_name("Poses//Idle", None), "Idle");
    }

    #[test]
    fn contiguous_grouping_and_plan_reorder() {
        let mut store = SettingsStore::default();
        store.set_enabled("folders", Some(true)).unwrap();
        let names = [
            "RootA",
            "Hero//Cat",
            "Hero//Dog",
            "RootB",
            "Closed//X",
            "Closed//Y",
        ];
        let mut open = HashSet::new();
        open.insert("Hero".to_owned());
        let display = store.folder_display_items(&names, &open);
        // [0]=RootA, [1]=Folder(Hero, open), [2]=Cat, [3]=Dog, [4]=RootB, [5]=Folder(Closed, closed)
        assert_eq!(display.len(), 6);
        assert_eq!(all_folder_names(&display), vec!["Hero", "Closed"]);

        // Drag RootA (0) onto open Folder Hero (1) -> inserts at 0 inside Hero
        let p = plan_reorder(&display, names.len(), 0, 1).unwrap();
        assert_eq!(p.moving_indices, vec![0]);
        assert_eq!(p.insert_index, 0);
        assert_eq!(p.new_folder.as_deref(), Some("Hero"));
        assert!(p.update_folder);

        // Drag Cat (2, first member) onto own folder Hero (1) -> unwraps before Hero
        let p = plan_reorder(&display, names.len(), 2, 1).unwrap();
        assert_eq!(p.moving_indices, vec![1]);
        assert_eq!(p.insert_index, 1);
        assert_eq!(p.new_folder, None);
        assert!(p.update_folder);

        // Drag RootB (4) onto Closed folder (5, last display item) -> end of root
        let p = plan_reorder(&display, names.len(), 4, 5).unwrap();
        assert_eq!(p.moving_indices, vec![3]);
        assert_eq!(p.insert_index, 5);
        assert_eq!(p.new_folder, None);
        assert!(!p.update_folder);

        // Drag Closed folder (5) into Hero's member Cat (2) -> rejected (no nested folders)
        assert_eq!(plan_reorder(&display, names.len(), 5, 2), None);

        // Drag Hero folder (1) into own member Dog (3) -> rejected
        assert_eq!(plan_reorder(&display, names.len(), 1, 3), None);

        // Drag Closed folder (5) to RootA (0) -> moves [4, 5] to 0
        let p = plan_reorder(&display, names.len(), 5, 0).unwrap();
        assert_eq!(p.moving_indices, vec![4, 5]);
        assert_eq!(p.insert_index, 0);
        assert!(!p.update_folder);
    }
}
