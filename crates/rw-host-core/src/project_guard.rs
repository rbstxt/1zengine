// SPDX-License-Identifier: GPL-3.0-only
//! Pre-work ceilings for untrusted project input (`.sb3` archives, `project.json`, block graphs)
//! and for uploaded `.sprite3` archives and SVG costumes.
//!
//! This is the Rust half of `web/project-guard.js`; the two must stay in sync, including the
//! comments that justify each number against real projects.
//!
//! ## Why this exists
//!
//! Scratch project #700594743 ("多分1000405ブロックある。") is a 77.8 KB `project.json` with only
//! 1,413 block records, but several blocks' `next` pointers share the same tail. A recursive
//! `next`/input walk that does not track block ownership expands that graph to 998,471 copies
//! (and 470M+ duplicate-id checks). TurboWarp's player opens it in ~2 s because a player never
//! builds a block workspace; an editor that eagerly serializes it hangs instead.
//!
//! RustWarp therefore (1) never materializes a workspace outside editor mode
//! (`crates/rw-native-runtime/js/host.js`), and (2) rejects pathological input here, before any
//! heavy work, with an iterative single-owner walk that visits each block record at most once.
//!
//! Real-project floors used to pick the ceilings:
//! - #700594743 playback: 77.8 KB project.json, 1 target, 1,413 block records, 1,411-block
//!   linear `next` path.
//! - Paper Minecraft (#10128407): ~4.2 MB .sb3, 30 targets, 748 costumes, 90 sounds,
//!   ~15k block records.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde_json::Value;

/// Ceilings for project input, mirroring `PROJECT_LIMITS` in `web/project-guard.js`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectLimits {
    /// Compressed `.sb3` bytes. Paper Minecraft is ~4.2 MB; Scratch's upload cap is 50 MB.
    pub max_compressed_bytes: usize,
    /// Total inflated bytes across every archive entry (zip-bomb guard).
    pub max_uncompressed_total: usize,
    /// Any single inflated entry (costume, sound, ...).
    pub max_entry_bytes: usize,
    /// `project.json` bytes before `serde_json`.
    pub max_project_json_bytes: usize,
    /// `*.svg` costume entries (rasterized on load).
    pub max_svg_bytes: usize,
    /// SVG element nesting. The paint editor's vector importer caps parse depth at
    /// `MAX_SVG_DEPTH = 128` (`rw-paint` `vector.rs`), so deeper markup can only fail later,
    /// after the upload already reached the VM.
    pub max_svg_depth: usize,
    /// Elements in one SVG. Far above a real costume (~2,000 nodes) and below anything that
    /// would make rasterization or the paint editor unusable.
    pub max_svg_elements: usize,
    /// Archive entries (costumes + sounds + project.json). Paper Minecraft has ~850.
    pub max_zip_entries: usize,
    /// Targets, stage included. Paper Minecraft has 30.
    pub max_targets: usize,
    /// Block records across every target.
    pub max_total_blocks: usize,
    /// Block records in one target. The runtime may still run a sprite this large. The editor
    /// view caps what it lays out (`MAX_INGEST_BLOCKS` in `rw-blocks` `model.rs`, 50_000) and
    /// reports the dropped tail.
    pub max_target_blocks: usize,
    /// Nested expression and statement inputs. `next` chains are iterative and never count.
    /// Same number as `MAX_INPUT_DEPTH` (`rw-blocks` `model.rs`).
    pub max_input_depth: usize,
    /// List length. TurboWarp's debugger addon warns at 200,000 items, so that is the practical
    /// upper bound Scratch projects rely on
    /// (`reference/scratch-gui/src/addons/addons/debugger/userscript.js:709`).
    pub max_list_items: usize,
    /// Costumes per target / across the project. Paper Minecraft: 748 in total.
    pub max_costumes_per_target: usize,
    pub max_costumes_total: usize,
    /// Sounds per target / across the project. Paper Minecraft: 90 in total.
    pub max_sounds_per_target: usize,
    pub max_sounds_total: usize,
}

impl Default for ProjectLimits {
    fn default() -> Self {
        Self {
            max_compressed_bytes: 100 * 1024 * 1024,
            max_uncompressed_total: 256 * 1024 * 1024,
            max_entry_bytes: 64 * 1024 * 1024,
            max_project_json_bytes: 32 * 1024 * 1024,
            max_svg_bytes: 16 * 1024 * 1024,
            max_svg_depth: 128,
            max_svg_elements: 100_000,
            max_zip_entries: 10_000,
            max_targets: 1_000,
            max_total_blocks: 250_000,
            max_target_blocks: 250_000,
            max_input_depth: 500,
            max_list_items: 200_000,
            max_costumes_per_target: 2_000,
            max_costumes_total: 10_000,
            max_sounds_per_target: 1_000,
            max_sounds_total: 5_000,
        }
    }
}

/// TurboWarp's invalid-project message for a shared block (`web/project-guard.js`).
pub const BLOCK_SHARED_MESSAGE: &str = "A block belongs to more than one script.";
/// TurboWarp's invalid-project message for a cyclic block graph.
pub const BLOCK_CYCLE_MESSAGE: &str = "Project contains a loop in its scripts.";
/// Message for the block-count ceiling.
pub const BLOCK_LIMIT_MESSAGE: &str = "Project exceeds the maximum block limit.";
/// Message for the input-nesting ceiling.
pub const BLOCK_DEPTH_MESSAGE: &str = "Project exceeds the maximum script nesting limit.";

/// A rejected project, carrying the message for the invalid-project dialog
/// (`rw-gui/src/modals/dialogs.rs`, "Could not load project:").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRejected {
    message: String,
}

impl ProjectRejected {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// Consume the rejection, returning the message to show.
    pub fn into_message(self) -> String {
        self.message
    }
}

impl fmt::Display for ProjectRejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProjectRejected {}

fn megabytes(bytes: usize) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb.fract() == 0.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

/// Pre-parse checks on raw project bytes: compressed size. Reading only the length keeps this
/// free even for a hostile input.
pub fn guard_archive(bytes: &[u8], limits: ProjectLimits) -> Result<(), ProjectRejected> {
    if bytes.len() > limits.max_compressed_bytes {
        return Err(ProjectRejected::new(format!(
            "The project archive is larger than the {} limit.",
            megabytes(limits.max_compressed_bytes)
        )));
    }
    Ok(())
}

/// Ceilings on an inflated `project.json` string, checked before `serde_json` parses it.
pub fn guard_project_json_bytes(len: usize, limits: ProjectLimits) -> Result<(), ProjectRejected> {
    if len > limits.max_project_json_bytes {
        return Err(ProjectRejected::new(format!(
            "project.json is larger than the {} limit.",
            megabytes(limits.max_project_json_bytes)
        )));
    }
    Ok(())
}

/// Enforce the target/asset/list/block ceilings on a parsed `project.json`.
///
/// `validate_blocks` is `true` only in editor mode: the player never builds a workspace, so a
/// project TurboWarp's player runs must keep loading there (`#700594743` plays fine).
pub fn guard_project_json(
    project_json: &Value,
    limits: ProjectLimits,
    validate_blocks: bool,
) -> Result<(), ProjectRejected> {
    let Some(targets) = project_json.get("targets").and_then(Value::as_array) else {
        return Ok(());
    };
    if targets.len() > limits.max_targets {
        return Err(ProjectRejected::new(format!(
            "The project has more than {} sprites.",
            limits.max_targets
        )));
    }
    let mut total_blocks = 0usize;
    let mut total_costumes = 0usize;
    let mut total_sounds = 0usize;
    for target in targets {
        let counted = guard_target(target, limits, validate_blocks)?;
        total_blocks += counted.blocks;
        total_costumes += counted.costumes;
        total_sounds += counted.sounds;
        if total_blocks > limits.max_total_blocks {
            return Err(ProjectRejected::new(format!(
                "{} ({})",
                BLOCK_LIMIT_MESSAGE.trim_end_matches('.'),
                limits.max_total_blocks
            )));
        }
    }
    if total_costumes > limits.max_costumes_total {
        return Err(ProjectRejected::new(format!(
            "The project has more than {} costumes.",
            limits.max_costumes_total
        )));
    }
    if total_sounds > limits.max_sounds_total {
        return Err(ProjectRejected::new(format!(
            "The project has more than {} sounds.",
            limits.max_sounds_total
        )));
    }
    Ok(())
}

/// Enforce the per-target ceilings on a single `.sprite3` `sprite.json`.
///
/// `vm.addSprite` (scratch-parser `unzip.js`, then `sb3.deserialize`) ran none of the
/// `project.json` checks, so a sprite could carry a 200,000-item list, a cyclic script or a giant
/// SVG costume into a project that refuses the same content as `.sb3` (bug #50). This applies the
/// same per-target limits to the one target before the buffer reaches the VM.
pub fn guard_sprite_json(
    sprite_json: &Value,
    limits: ProjectLimits,
    validate_blocks: bool,
) -> Result<(), ProjectRejected> {
    if !sprite_json.is_object() {
        return Ok(());
    }
    guard_target(sprite_json, limits, validate_blocks)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Default)]
struct TargetCounts {
    blocks: usize,
    costumes: usize,
    sounds: usize,
}

/// Per-target checks shared by `project.json` and `sprite.json`.
fn guard_target(
    target: &Value,
    limits: ProjectLimits,
    validate_blocks: bool,
) -> Result<TargetCounts, ProjectRejected> {
    if !target.is_object() {
        return Ok(TargetCounts::default());
    }
    let costumes = target
        .get("costumes")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let sounds = target
        .get("sounds")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    if costumes > limits.max_costumes_per_target {
        return Err(ProjectRejected::new(format!(
            "A sprite has more than {} costumes.",
            limits.max_costumes_per_target
        )));
    }
    if sounds > limits.max_sounds_per_target {
        return Err(ProjectRejected::new(format!(
            "A sprite has more than {} sounds.",
            limits.max_sounds_per_target
        )));
    }
    if let Some(lists) = target.get("lists").and_then(Value::as_object) {
        for (key, list) in lists {
            let Some(list) = list.as_array() else {
                continue;
            };
            let name = list.first().and_then(Value::as_str).unwrap_or(key.as_str());
            if let Some(items) = list.get(1).and_then(Value::as_array)
                && items.len() > limits.max_list_items
            {
                return Err(ProjectRejected::new(format!(
                    "List '{name}' has more than {} items.",
                    limits.max_list_items
                )));
            }
        }
    }
    let Some(blocks) = target.get("blocks").and_then(Value::as_object) else {
        return Ok(TargetCounts {
            blocks: 0,
            costumes,
            sounds,
        });
    };
    if blocks.len() > limits.max_target_blocks {
        return Err(ProjectRejected::new(format!(
            "{} ({})",
            BLOCK_LIMIT_MESSAGE.trim_end_matches('.'),
            limits.max_target_blocks
        )));
    }
    let blocks = if validate_blocks {
        count_reachable_blocks(blocks, limits)?
    } else {
        blocks.len()
    };
    Ok(TargetCounts {
        blocks,
        costumes,
        sounds,
    })
}

fn is_block_record(value: &Value) -> bool {
    value.is_object()
}

/// Reject a `next`/input cycle that no `topLevel` root reaches.
///
/// `count_reachable_blocks` walks only from the script roots, so two orphan records pointing at
/// each other (`a.next = b`, `b.next = a`, neither `topLevel`) slipped through: scratch-vm installs
/// both and any later stack walk that starts from an orphan spins forever (bug #39). This pass
/// visits every record the root walk did not reach with an explicit stack and an on-path set, so it
/// stays linear and non-recursive. Only a cycle is an error; a shared orphan is tolerated as before.
/// Mirrors `assertNoOrphanCycles` in `web/project-guard.js`.
fn reject_orphan_cycles<'a>(
    blocks: &'a serde_json::Map<String, Value>,
    reachable: &HashSet<&'a str>,
) -> Result<(), ProjectRejected> {
    let mut done: HashSet<&'a str> = reachable.clone();
    for start in blocks.keys() {
        let Some(start_block) = blocks.get(start) else {
            continue;
        };
        if done.contains(start.as_str()) || !is_block_record(start_block) {
            continue;
        }
        let mut on_path: HashSet<&str> = HashSet::new();
        let mut stack: Vec<WalkFrame<'_>> = vec![WalkFrame {
            id: start.as_str(),
            depth: 0,
            exit: false,
        }];
        while let Some(frame) = stack.pop() {
            let id = frame.id;
            if frame.exit {
                on_path.remove(id);
                continue;
            }
            let Some(block) = blocks.get(id) else {
                continue;
            };
            if !is_block_record(block) {
                continue;
            }
            if on_path.contains(id) {
                return Err(ProjectRejected::new(BLOCK_CYCLE_MESSAGE));
            }
            if done.contains(id) {
                continue;
            }
            done.insert(id);
            on_path.insert(id);
            stack.push(WalkFrame {
                id,
                depth: 0,
                exit: true,
            });
            if let Some(next) = block.get("next").and_then(Value::as_str) {
                stack.push(WalkFrame {
                    id: next,
                    depth: 0,
                    exit: false,
                });
            }
            for child in input_refs(block) {
                stack.push(WalkFrame {
                    id: child,
                    depth: 0,
                    exit: false,
                });
            }
        }
    }
    Ok(())
}

/// Serialized SB3 input descriptor kinds that name a block id (`scratch-vm/src/serialization/sb3.js`).
const INPUT_SAME_BLOCK_SHADOW: u64 = 1;
const INPUT_BLOCK_NO_SHADOW: u64 = 2;
const INPUT_DIFF_BLOCK_SHADOW: u64 = 3;

/// SB3 descriptor kind, matching scratch-vm's `===` and `web/project-guard.js`.
///
/// JSON may spell an integer as `4` or `4.0`. `Value::as_u64` only sees the first form, so a
/// numeric literal `[1, [4.0, "0"]]` was not a primitive and the depth check let it through at
/// 500. `4.5` is not kind 4 (`4.5 === 4` is false in `deserializeInputDesc`).
fn descriptor_kind(value: &Value) -> Option<u64> {
    if let Some(kind) = value.as_u64() {
        return Some(kind);
    }
    let kind = value.as_f64()?;
    if !kind.is_finite() || kind < 0.0 {
        return None;
    }
    let integral = kind.trunc();
    if integral != kind || integral > 13.0 {
        return None;
    }
    Some(integral as u64)
}

/// Child block ids of one record, for both the serialized SB3 shape and the hydrated shape.
fn input_refs(block: &Value) -> Vec<&str> {
    let mut refs = Vec::new();
    let Some(inputs) = block.get("inputs").and_then(Value::as_object) else {
        return refs;
    };
    for input in inputs.values() {
        if let Some(desc) = input.as_array() {
            let kind = desc.first().and_then(descriptor_kind).unwrap_or(0);
            match kind {
                INPUT_SAME_BLOCK_SHADOW | INPUT_BLOCK_NO_SHADOW => {
                    if let Some(id) = desc.get(1).and_then(Value::as_str) {
                        refs.push(id);
                    }
                }
                INPUT_DIFF_BLOCK_SHADOW => {
                    if let Some(id) = desc.get(1).and_then(Value::as_str) {
                        refs.push(id);
                    }
                    if let Some(shadow) = desc.get(2).and_then(Value::as_str)
                        && Some(shadow) != desc.get(1).and_then(Value::as_str)
                    {
                        refs.push(shadow);
                    }
                }
                // Not a block id. A primitive that becomes a shadow is nested in a kind 1–3
                // slot; `input_has_primitive_literal` counts that depth.
                _ => {}
            }
        } else if input.is_object() {
            let block = input.get("block").and_then(Value::as_str);
            let shadow = input.get("shadow").and_then(Value::as_str);
            if let Some(id) = block {
                refs.push(id);
            }
            if let Some(id) = shadow
                && Some(id) != block
            {
                refs.push(id);
            }
        }
    }
    refs
}

/// Kind 4–13 primitive descriptor (`sb3.js` `primitiveOpcodeInfoMap`).
fn is_primitive_desc(value: &Value) -> bool {
    let Some(desc) = value.as_array() else {
        return false;
    };
    let Some(kind) = desc.first().and_then(descriptor_kind) else {
        return false;
    };
    (4..=13).contains(&kind) && desc.len() >= 2
}

/// True when a serialized input will hydrate into a block that is not a record in the map yet.
///
/// Matches `web/project-guard.js` `hasPrimitiveLiteralInput`: a kind 4–13 array nested in a
/// kind 1–3 slot. `deserializeInputDesc` makes that array its own block at `depth + 1`.
fn input_has_primitive_literal(block: &Value) -> bool {
    let Some(inputs) = block.get("inputs").and_then(Value::as_object) else {
        return false;
    };
    inputs.values().any(|input| {
        let Some(desc) = input.as_array() else {
            return false;
        };
        match desc.first().and_then(descriptor_kind).unwrap_or(0) {
            1 | 2 => desc.get(1).is_some_and(is_primitive_desc),
            3 => {
                desc.get(1).is_some_and(is_primitive_desc)
                    || desc.get(2).is_some_and(is_primitive_desc)
            }
            _ => false,
        }
    })
}

struct WalkFrame<'a> {
    id: &'a str,
    depth: usize,
    exit: bool,
}

/// Iterative single-owner block walk; returns the reachable block count.
///
/// `owned` visits each record at most once, so the shared-suffix DAG in `#700594743` is rejected
/// on its first second reference (~1,413 steps) instead of expanding to 998,471 copies. Repeats of
/// a block still on the walk path are cycles; every other repeat means two parents own it.
pub fn count_reachable_blocks(
    blocks: &serde_json::Map<String, Value>,
    limits: ProjectLimits,
) -> Result<usize, ProjectRejected> {
    let roots: Vec<&str> = blocks
        .iter()
        .filter(|(_, block)| {
            is_block_record(block) && block.get("topLevel") == Some(&Value::Bool(true))
        })
        .map(|(id, _)| id.as_str())
        .collect();
    walk_blocks(blocks, &roots, limits)
}

fn walk_blocks<'a>(
    blocks: &'a serde_json::Map<String, Value>,
    roots: &[&'a str],
    limits: ProjectLimits,
) -> Result<usize, ProjectRejected> {
    let mut owned: HashSet<&'a str> = HashSet::with_capacity(roots.len().max(16));
    walk_blocks_into(blocks, roots, limits, &mut owned)?;
    // Script roots never reach orphan records; a loop between two of them still hangs any later
    // stack walk, so it is rejected here too (bug #39).
    reject_orphan_cycles(blocks, &owned)?;
    Ok(owned.len())
}

fn walk_blocks_into<'a>(
    blocks: &'a serde_json::Map<String, Value>,
    roots: &[&'a str],
    limits: ProjectLimits,
    owned: &mut HashSet<&'a str>,
) -> Result<(), ProjectRejected> {
    let mut on_chain: HashSet<&str> = HashSet::with_capacity(32);
    let mut stack: Vec<WalkFrame<'_>> = Vec::with_capacity(64);
    for id in roots.iter().rev() {
        stack.push(WalkFrame {
            id,
            depth: 0,
            exit: false,
        });
    }
    while let Some(frame) = stack.pop() {
        let id = frame.id;
        if frame.exit {
            on_chain.remove(id);
            continue;
        }
        let Some(block) = blocks.get(id) else {
            // `scratch-vm` tolerates dangling ids (`blocks.js:1188-1190`); so do we.
            continue;
        };
        if !is_block_record(block) {
            continue;
        }
        if owned.contains(id) {
            return Err(ProjectRejected::new(if on_chain.contains(id) {
                BLOCK_CYCLE_MESSAGE
            } else {
                BLOCK_SHARED_MESSAGE
            }));
        }
        owned.insert(id);
        if owned.len() > limits.max_total_blocks {
            return Err(ProjectRejected::new(format!(
                "{} ({})",
                BLOCK_LIMIT_MESSAGE.trim_end_matches('.'),
                limits.max_total_blocks
            )));
        }
        if frame.depth > limits.max_input_depth {
            return Err(ProjectRejected::new(format!(
                "{} ({})",
                BLOCK_DEPTH_MESSAGE.trim_end_matches('.'),
                limits.max_input_depth
            )));
        }
        on_chain.insert(id);
        stack.push(WalkFrame {
            id,
            depth: frame.depth,
            exit: true,
        });
        // A serialized primitive literal becomes a shadow block at `depth + 1`
        // (`deserializeInputDesc` in scratch-vm `sb3.js`). It is not a record in this map.
        if input_has_primitive_literal(block) && frame.depth + 1 > limits.max_input_depth {
            return Err(ProjectRejected::new(format!(
                "{} ({})",
                BLOCK_DEPTH_MESSAGE.trim_end_matches('.'),
                limits.max_input_depth
            )));
        }
        let mut children: Vec<WalkFrame<'_>> = input_refs(block)
            .into_iter()
            .map(|child| WalkFrame {
                id: child,
                depth: frame.depth + 1,
                exit: false,
            })
            .collect();
        if let Some(next) = block.get("next").and_then(Value::as_str) {
            // A `next` chain keeps the same nesting depth: 1,411 sequential blocks are fine and
            // never recurse.
            children.push(WalkFrame {
                id: next,
                depth: frame.depth,
                exit: false,
            });
        }
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    Ok(())
}

/// Which assets an archive declares, for the per-entry ceilings `rw-host-core` applies while it
/// inflates (`Sb3Project::from_zip_bytes`).
pub fn guard_entry(
    name: &str,
    compressed: usize,
    uncompressed: usize,
    limits: ProjectLimits,
) -> Result<(), ProjectRejected> {
    if compressed > limits.max_entry_bytes || uncompressed > limits.max_entry_bytes {
        return Err(ProjectRejected::new(format!(
            "'{name}' is larger than the {} file limit.",
            megabytes(limits.max_entry_bytes)
        )));
    }
    if name.to_ascii_lowercase().ends_with(".svg") && uncompressed > limits.max_svg_bytes {
        return Err(ProjectRejected::new(format!(
            "'{name}' is larger than the {} SVG limit.",
            megabytes(limits.max_svg_bytes)
        )));
    }
    if is_project_json_name(name) && uncompressed > limits.max_project_json_bytes {
        return Err(ProjectRejected::new(format!(
            "project.json is larger than the {} limit.",
            megabytes(limits.max_project_json_bytes)
        )));
    }
    Ok(())
}

/// `project.json` or `<single_dir>/project.json` (`web/fast-sb3.js:238-245`).
///
/// Must accept exactly `web/project-guard.js:140-142` `/^([^/]*\/)?project\.json$/`: its
/// `([^/]*\/)?` group matches the empty string, so `/project.json` is a `project.json` too — the
/// leading slash is a "directory" of length zero. `sb3::match_project_json_prefix` selected that
/// spelling while this predicate did not, so `/project.json` was a second `project.json` the
/// duplicate guard never counted (bug #37). Verified against the reference regex:
/// `project.json` ✓, `/project.json` ✓, `nested/project.json` ✓, `a/b/project.json` ✗.
pub fn is_project_json_name(name: &str) -> bool {
    if name == "project.json" {
        return true;
    }
    match name.strip_suffix("project.json") {
        Some(dir) => dir.strip_suffix('/').is_some_and(|dir| !dir.contains('/')),
        None => false,
    }
}

/// A `.sprite3` archive's `sprite.json` (`vm.addSprite` → scratch-parser `unzip.js`).
pub fn is_sprite_json_name(name: &str) -> bool {
    name == "sprite.json"
}

/// `project.json` / `sprite.json` (`web/project-guard.js` `isArchiveJsonName`).
pub fn is_archive_json_name(name: &str) -> bool {
    is_project_json_name(name) || is_sprite_json_name(name)
}

/// Return the archive entry names that appear more than once, case-insensitively.
///
/// A repeated path lets the guard read one entry while JSZip/scratch-vm reads another: JSZip keeps
/// the last `project.json` while a central-directory scan may keep the first, so an attacker can
/// show the guard a benign file and the VM a malicious one (bug #37). Mirrors
/// `duplicateEntryNames` in `web/project-guard.js`.
pub fn duplicate_entry_names<'a, I>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut seen: HashSet<String> = HashSet::new();
    let mut duplicates: Vec<String> = Vec::new();
    for name in names {
        let key = name.to_ascii_lowercase();
        if !seen.insert(key) && !duplicates.iter().any(|existing| existing == name) {
            duplicates.push(name.to_owned());
        }
    }
    duplicates
}

/// Reject an archive that repeats an entry name (`project.json` shadowing, bug #37).
///
/// Also rejects an archive with more than one entry matching the `project.json` / `sprite.json`
/// pattern: `dir/project.json` + `project.json` are distinct names, but scratch-parser's
/// `unzip.js` takes the *first* regex match while the guard's `entries.get("project.json")` takes
/// the root file, so the guard can validate a benign `{}` while the VM opens the malicious
/// `dir/project.json`. Mirrors `guardDuplicateEntries` in `web/project-guard.js`.
pub fn guard_duplicate_entries<'a, I>(names: I) -> Result<(), ProjectRejected>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut seen: HashSet<String> = HashSet::new();
    let mut duplicates: Vec<String> = Vec::new();
    let mut project_jsons = 0usize;
    let mut sprite_jsons = 0usize;
    for name in names {
        let key = name.to_ascii_lowercase();
        if !seen.insert(key) && !duplicates.iter().any(|existing| existing == name) {
            duplicates.push(name.to_owned());
        }
        if is_project_json_name(name) {
            project_jsons += 1;
        }
        if match_sprite_json_name(name) {
            sprite_jsons += 1;
        }
    }
    if let Some(name) = duplicates.first() {
        return Err(ProjectRejected::new(format!(
            "The archive contains more than one '{name}' entry."
        )));
    }
    if project_jsons > 1 {
        return Err(ProjectRejected::new(
            "The archive contains more than one project.json.",
        ));
    }
    if sprite_jsons > 1 {
        return Err(ProjectRejected::new(
            "The archive contains more than one sprite.json.",
        ));
    }
    Ok(())
}

/// `sprite.json` or `<single_dir>/sprite.json`, the layout scratch-parser's `unzip.js` accepts.
///
/// Same shape as [`is_project_json_name`]: the `([^/]*\/)?` group accepts an empty directory, so
/// `/sprite.json` is selected by `sb3::match_sprite_json_prefix` and by scratch-parser's
/// `/^([^/]*\/)?sprite\.json$/` (`web/project-guard.js:193-195`).
fn match_sprite_json_name(name: &str) -> bool {
    if name == "sprite.json" {
        return true;
    }
    match name.strip_suffix("sprite.json") {
        Some(dir) => dir.strip_suffix('/').is_some_and(|dir| !dir.contains('/')),
        None => false,
    }
}

/// Element count and maximum nesting depth of an SVG, scanned without building a DOM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SvgComplexity {
    pub elements: usize,
    pub depth: usize,
}

/// Rough element/depth scan of SVG markup, matching `scanSvgComplexity` in
/// `web/project-guard.js`: comments, CDATA, processing instructions and declarations are skipped,
/// self-closing tags close immediately, and a stray close tag never drives the depth below zero.
pub fn scan_svg_complexity(text: &str) -> SvgComplexity {
    let bytes = text.as_bytes();
    let mut elements = 0usize;
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let Some(offset) = text[index..].find('<') else {
            break;
        };
        let open = index + offset;
        let rest = &text[open..];
        let skip = if rest.starts_with("<!--") {
            rest.find("-->").map(|end| end + 3)
        } else if rest.starts_with("<![CDATA[") {
            rest.find("]]>").map(|end| end + 3)
        } else if rest.starts_with("<?") {
            rest.find("?>").map(|end| end + 2)
        } else if rest.starts_with("<!") {
            rest.find('>').map(|end| end + 1)
        } else {
            None
        };
        if let Some(skip) = skip {
            index = open + skip;
            continue;
        }
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let tag = &rest[..=tag_end];
        let closing = tag.as_bytes().get(1) == Some(&b'/');
        let self_closing = tag.len() >= 2 && tag.as_bytes()[tag.len() - 2] == b'/';
        if closing {
            depth = depth.saturating_sub(1);
        } else {
            elements += 1;
            depth += 1;
            max_depth = max_depth.max(depth);
            if self_closing {
                depth = depth.saturating_sub(1);
            }
        }
        index = open + tag_end + 1;
    }
    SvgComplexity {
        elements,
        depth: max_depth,
    }
}

/// Enforce the SVG byte-size, element-count and nesting ceilings on one uploaded costume.
///
/// `.sb3` loading checks the size from the ZIP central directory (`guard_entry`); upload paths
/// (sprite/costume/backdrop, including a `.sprite3` entry) only have the decoded bytes, so this is
/// the equivalent check before the VM or the paint editor sees them (bug #51). Mirrors
/// `guardSvgUpload` in `web/project-guard.js`.
pub fn guard_svg_upload(
    name: &str,
    bytes: &[u8],
    limits: ProjectLimits,
) -> Result<SvgComplexity, ProjectRejected> {
    if bytes.len() > limits.max_svg_bytes {
        return Err(ProjectRejected::new(format!(
            "'{name}' is larger than the {} SVG limit.",
            megabytes(limits.max_svg_bytes)
        )));
    }
    let text = String::from_utf8_lossy(bytes);
    let complexity = scan_svg_complexity(&text);
    if complexity.elements > limits.max_svg_elements {
        return Err(ProjectRejected::new(format!(
            "'{name}' has more than {} SVG elements.",
            limits.max_svg_elements
        )));
    }
    if complexity.depth > limits.max_svg_depth {
        return Err(ProjectRejected::new(format!(
            "'{name}' exceeds the maximum SVG nesting depth ({}).",
            limits.max_svg_depth
        )));
    }
    Ok(complexity)
}

/// Convenience wrapper that keeps `HashMap`-based asset maps honest about the total budget.
pub fn guard_asset_total(
    assets: &HashMap<String, Vec<u8>>,
    limits: ProjectLimits,
) -> Result<(), ProjectRejected> {
    let total: usize = assets.values().map(Vec::len).sum();
    if total > limits.max_uncompressed_total {
        return Err(ProjectRejected::new(format!(
            "The project expands to more than {}.",
            megabytes(limits.max_uncompressed_total)
        )));
    }
    Ok(())
}

/// Where a project load came from, used to decide whether the block graph must be validated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectLoadMode {
    /// The editor builds a block workspace, so the block graph must be walked.
    Editor,
    /// Player / fullscreen / embed: TurboWarp's player never builds a workspace, and neither
    /// does RustWarp, so the block-graph walk is skipped.
    Player,
}

impl ProjectLoadMode {
    pub fn validate_blocks(self) -> bool {
        self == Self::Editor
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(next: Option<&str>, top_level: bool) -> Value {
        json!({
            "opcode": "motion_movesteps",
            "next": next,
            "parent": null,
            "inputs": {},
            "fields": {},
            "shadow": false,
            "topLevel": top_level,
        })
    }

    /// The `#700594743` topology: one chain whose tail is shared by many roots.
    fn shared_suffix_bomb(chain: usize, branches: usize) -> serde_json::Map<String, Value> {
        let mut blocks = serde_json::Map::new();
        for i in 0..chain {
            let next = if i + 1 < chain {
                Some(format!("d{}", i + 1))
            } else {
                None
            };
            blocks.insert(format!("d{i}"), record(next.as_deref(), false));
        }
        for i in 0..branches {
            blocks.insert(format!("r{i}"), record(Some("d0"), true));
        }
        blocks
    }

    fn linear_chain(length: usize) -> serde_json::Map<String, Value> {
        let mut blocks = serde_json::Map::new();
        for i in 0..length {
            let next = if i + 1 < length {
                Some(format!("c{}", i + 1))
            } else {
                None
            };
            blocks.insert(format!("c{i}"), record(next.as_deref(), i == 0));
        }
        blocks
    }

    #[test]
    fn rejects_the_700594743_shared_suffix_dag_immediately() {
        let blocks = shared_suffix_bomb(24, 20);
        let started = std::time::Instant::now();
        let err = count_reachable_blocks(&blocks, ProjectLimits::default())
            .expect_err("shared suffix must be rejected");
        assert_eq!(err.message(), BLOCK_SHARED_MESSAGE);
        assert!(
            started.elapsed().as_millis() < 50,
            "rejection must be immediate"
        );
    }

    #[test]
    fn rejects_the_real_700594743_record_count_without_expanding_it() {
        let blocks = shared_suffix_bomb(1_400, 13);
        assert_eq!(blocks.len(), 1_413);
        let started = std::time::Instant::now();
        assert!(count_reachable_blocks(&blocks, ProjectLimits::default()).is_err());
        assert!(started.elapsed().as_millis() < 50);
    }

    #[test]
    fn rejects_a_cyclic_next_chain() {
        let blocks: serde_json::Map<String, Value> = json!({
            "a": record(Some("b"), true),
            "b": record(Some("c"), false),
            "c": record(Some("a"), false),
        })
        .as_object()
        .unwrap()
        .clone();
        let err = count_reachable_blocks(&blocks, ProjectLimits::default()).unwrap_err();
        assert_eq!(err.message(), BLOCK_CYCLE_MESSAGE);
    }

    #[test]
    fn walks_a_1411_block_linear_next_chain_without_recursion() {
        let blocks = linear_chain(1_411);
        assert_eq!(
            count_reachable_blocks(&blocks, ProjectLimits::default()).unwrap(),
            1_411
        );
    }

    #[test]
    fn rejects_input_nesting_beyond_the_depth_cap() {
        let mut blocks = serde_json::Map::new();
        let depth = 40usize;
        blocks.insert(
            "root".into(),
            json!({
                "next": null, "topLevel": true,
                "inputs": {"NUM1": [3, "n0", "n0"]},
            }),
        );
        for i in 0..depth {
            let child = if i + 1 < depth {
                format!("n{}", i + 1)
            } else {
                "leaf".into()
            };
            blocks.insert(
                format!("n{i}"),
                json!({
                    "next": null, "topLevel": false,
                    "inputs": {"NUM1": [3, child, "shadowMissing"]},
                }),
            );
        }
        let limits = ProjectLimits {
            max_input_depth: 10,
            ..ProjectLimits::default()
        };
        let err = count_reachable_blocks(&blocks, limits).unwrap_err();
        assert!(err.message().contains("nesting"), "got {}", err.message());
    }

    fn nested_operator_add(depth: usize, leaf_literal: bool) -> serde_json::Map<String, Value> {
        let mut blocks = serde_json::Map::new();
        for i in 0..=depth {
            let inputs = if i < depth {
                json!({"NUM1": [2, format!("n{}", i + 1)]})
            } else if leaf_literal {
                json!({"NUM1": [1, [4, "0"]]})
            } else {
                json!({})
            };
            blocks.insert(
                format!("n{i}"),
                json!({
                    "opcode": "operator_add",
                    "next": null,
                    "topLevel": i == 0,
                    "inputs": inputs,
                }),
            );
        }
        blocks
    }

    #[test]
    fn numeric_literal_at_the_leaf_counts_as_a_shadow_block() {
        // `[1, [4, "0"]]` hydrates to a `math_number` one level deeper than the leaf.
        // Depth 500 plus that literal is 501. Depth 499 plus the literal stays at 500.
        let over = nested_operator_add(500, true);
        let err = count_reachable_blocks(&over, ProjectLimits::default()).unwrap_err();
        assert!(err.message().contains("nesting"), "{}", err.message());

        let under = nested_operator_add(499, true);
        assert_eq!(
            count_reachable_blocks(&under, ProjectLimits::default()).unwrap(),
            500
        );
    }

    #[test]
    fn decimal_primitive_kind_counts_as_a_shadow_block() {
        // `4.0` is an integral f64. scratch-vm (`=== 4`) and the JS guard both treat
        // `[1, [4.0, "0"]]` as primitive kind 4. `Value::as_u64` used to ignore it, so a
        // leaf at depth 500 was accepted.
        let mut over = nested_operator_add(500, false);
        let literal: Value = serde_json::from_str(r#"[1, [4.0, "0"]]"#).unwrap();
        over.get_mut("n500").unwrap()["inputs"] = json!({ "NUM1": literal });
        let err = count_reachable_blocks(&over, ProjectLimits::default()).unwrap_err();
        assert!(err.message().contains("nesting"), "{}", err.message());

        let mut under = nested_operator_add(499, false);
        let literal: Value = serde_json::from_str(r#"[1.0, [4.0, "0"]]"#).unwrap();
        under.get_mut("n499").unwrap()["inputs"] = json!({ "NUM1": literal });
        assert_eq!(
            count_reachable_blocks(&under, ProjectLimits::default()).unwrap(),
            500
        );

        // `4.5 === 4` is false, so this is not a shadow block and depth 500 stays legal.
        let mut fractional = nested_operator_add(500, false);
        let literal: Value = serde_json::from_str(r#"[1, [4.5, "0"]]"#).unwrap();
        fractional.get_mut("n500").unwrap()["inputs"] = json!({ "NUM1": literal });
        assert_eq!(
            count_reachable_blocks(&fractional, ProjectLimits::default()).unwrap(),
            501
        );
    }

    #[test]
    fn primitive_literals_are_not_blocks() {
        let blocks: serde_json::Map<String, Value> = json!({
            "a": {
                "next": null, "topLevel": true,
                "inputs": {
                    "OPERAND1": [1, [4, "10"]],
                    "OPERAND2": [1, [10, "hello"]],
                },
            },
        })
        .as_object()
        .unwrap()
        .clone();
        assert_eq!(
            count_reachable_blocks(&blocks, ProjectLimits::default()).unwrap(),
            1
        );
    }

    #[test]
    fn tolerates_dangling_ids_like_scratch_vm() {
        let blocks: serde_json::Map<String, Value> = json!({
            "a": {
                "next": "missing", "topLevel": true,
                "inputs": {"NUM": [3, "gone", "gone"]},
            },
        })
        .as_object()
        .unwrap()
        .clone();
        assert_eq!(
            count_reachable_blocks(&blocks, ProjectLimits::default()).unwrap(),
            1
        );
    }

    #[test]
    fn rejects_a_graph_above_the_block_cap() {
        let blocks = linear_chain(200);
        let limits = ProjectLimits {
            max_total_blocks: 50,
            ..ProjectLimits::default()
        };
        let err = count_reachable_blocks(&blocks, limits).unwrap_err();
        assert!(
            err.message().contains("maximum block limit"),
            "got {}",
            err.message()
        );
    }

    #[test]
    fn rejects_oversized_archives_and_entries() {
        let limits = ProjectLimits::default();
        assert!(guard_archive(&vec![0u8; limits.max_compressed_bytes + 1], limits).is_err());
        assert!(guard_archive(b"tiny", limits).is_ok());
        assert!(guard_project_json_bytes(limits.max_project_json_bytes + 1, limits).is_err());
        assert!(guard_project_json_bytes(1_000, limits).is_ok());
        assert!(
            guard_entry("a.png", 10, limits.max_entry_bytes + 1, limits).is_err(),
            "entry above the per-entry ceiling"
        );
        assert!(guard_entry("c.svg", 10, limits.max_svg_bytes + 1, limits).is_err());
        assert!(
            guard_entry(
                "project.json",
                10,
                limits.max_project_json_bytes + 1,
                limits
            )
            .is_err()
        );
        assert!(guard_entry("ok.svg", 10, 1_000, limits).is_ok());
    }

    #[test]
    fn guard_project_json_enforces_lists_targets_and_blocks() {
        let limits = ProjectLimits::default();
        let ok = json!({"targets": [{
            "isStage": true, "blocks": {}, "costumes": [], "sounds": [],
            "lists": {"l1": ["items", ["a", "b"]]},
        }]});
        assert!(guard_project_json(&ok, limits, true).is_ok());

        let big_list = json!({"targets": [{
            "isStage": true, "blocks": {},
            "lists": {"big": ["big", vec!["x"; limits.max_list_items + 1]]},
        }]});
        assert!(guard_project_json(&big_list, limits, true).is_err());

        let targets = json!({"targets": vec![json!({"blocks": {}}); limits.max_targets + 1]});
        assert!(guard_project_json(&targets, limits, true).is_err());

        let bomb = json!({"targets": [{
            "isStage": true, "blocks": shared_suffix_bomb(24, 20),
        }]});
        assert!(guard_project_json(&bomb, limits, true).is_err());
        // The player never builds a workspace, so it accepts the same block graph.
        assert!(guard_project_json(&bomb, limits, false).is_ok());
    }

    #[test]
    fn project_json_name_matching_matches_the_zip_layouts_sb3_uses() {
        assert!(is_project_json_name("project.json"));
        assert!(is_project_json_name("nested/project.json"));
        assert!(!is_project_json_name("a/b/project.json"));
        assert!(!is_project_json_name("project.json.bak"));
        // `([^/]*\/)?` matches an empty directory, so the leading-slash spelling is a
        // `project.json` for the reference regex too (web/project-guard.js:140-142), and
        // `sb3::match_project_json_prefix` selects it. Counting it here is what closes the #37
        // bypass for `("/project.json", "project.json")`.
        assert!(is_project_json_name("/project.json"));
        assert!(!is_project_json_name("//project.json"));
    }

    #[test]
    fn load_mode_decides_whether_blocks_are_validated() {
        assert!(ProjectLoadMode::Editor.validate_blocks());
        assert!(!ProjectLoadMode::Player.validate_blocks());
    }

    #[test]
    fn duplicate_entry_names_are_case_insensitive() {
        let duplicates = duplicate_entry_names([
            "project.json",
            "dir/project.json",
            "PROJECT.JSON",
            "a.svg",
            "a.svg",
        ]);
        assert_eq!(
            duplicates,
            vec!["PROJECT.JSON".to_owned(), "a.svg".to_owned()]
        );
    }

    #[test]
    fn guard_duplicate_entries_rejects_shadowed_project_json() {
        // Distinct names, same pattern: the #37 bypass.
        let err = guard_duplicate_entries(["dir/project.json", "project.json"]).unwrap_err();
        assert_eq!(
            err.message(),
            "The archive contains more than one project.json."
        );
        let err = guard_duplicate_entries(["project.json", "project.json"]).unwrap_err();
        assert!(err.message().contains("more than one 'project.json' entry"));
        assert!(guard_duplicate_entries(["project.json", "a.svg", "b.png"]).is_ok());

        // Pinned from `the_duplicate_guard_covers_every_project_json_candidate`: the empty
        // "directory" of `/project.json` is still a `project.json`, whatever the zip says first.
        let err = guard_duplicate_entries(["/project.json", "project.json"]).unwrap_err();
        assert_eq!(
            err.message(),
            "The archive contains more than one project.json."
        );
    }

    #[test]
    fn guard_duplicate_entries_rejects_shadowed_sprite_json() {
        let err = guard_duplicate_entries(["dir/sprite.json", "sprite.json"]).unwrap_err();
        assert_eq!(
            err.message(),
            "The archive contains more than one sprite.json."
        );
    }

    #[test]
    fn orphan_cycles_are_rejected_by_the_project_guard() {
        // `a -> b -> b`, neither block topLevel: the root walk reaches nothing.
        let blocks = serde_json::Map::from_iter([
            (
                "a".to_owned(),
                json!({"opcode": "motion_movesteps", "next": "b", "topLevel": false, "inputs": {}}),
            ),
            (
                "b".to_owned(),
                json!({"opcode": "motion_movesteps", "next": "b", "topLevel": false, "inputs": {}}),
            ),
        ]);
        let project = json!({"targets": [{"isStage": true, "blocks": blocks}]});
        let err = guard_project_json(&project, ProjectLimits::default(), true).unwrap_err();
        assert_eq!(err.message(), BLOCK_CYCLE_MESSAGE);

        // A linear orphan chain is fine.
        let blocks = serde_json::Map::from_iter([
            (
                "a".to_owned(),
                json!({"opcode": "motion_movesteps", "next": "b", "topLevel": false, "inputs": {}}),
            ),
            (
                "b".to_owned(),
                json!({"opcode": "motion_movesteps", "next": null, "topLevel": false, "inputs": {}}),
            ),
        ]);
        let project = json!({"targets": [{"isStage": true, "blocks": blocks}]});
        assert!(guard_project_json(&project, ProjectLimits::default(), true).is_ok());
    }

    #[test]
    fn guard_sprite_json_enforces_per_target_limits() {
        let limits = ProjectLimits::default();
        let huge_list = json!({
            "isStage": false, "blocks": {}, "costumes": [], "sounds": [],
            "lists": {"big": ["big", vec!["x"; limits.max_list_items + 1]]},
        });
        assert!(guard_sprite_json(&huge_list, limits, true).is_err());

        let cyclic = json!({
            "isStage": false, "costumes": [], "sounds": [], "lists": {},
            "blocks": {
                "a": {"opcode": "event_whenflagclicked", "next": "b", "topLevel": true},
                "b": {"opcode": "motion_movesteps", "next": "b", "topLevel": false},
            },
        });
        assert_eq!(
            guard_sprite_json(&cyclic, limits, true)
                .unwrap_err()
                .message(),
            BLOCK_CYCLE_MESSAGE
        );

        let normal = json!({
            "isStage": false, "costumes": [{"name": "c"}], "sounds": [], "lists": {}, "blocks": {},
        });
        assert!(guard_sprite_json(&normal, limits, true).is_ok());
    }

    #[test]
    fn scan_svg_complexity_counts_elements_and_depth() {
        assert_eq!(
            scan_svg_complexity("<svg><g><rect/></g><rect/></svg>"),
            SvgComplexity {
                elements: 4,
                depth: 3
            }
        );
        assert_eq!(
            scan_svg_complexity("<svg/>"),
            SvgComplexity {
                elements: 1,
                depth: 1
            }
        );
        // Comments and CDATA do not count as elements.
        assert_eq!(
            scan_svg_complexity("<svg><!-- <rect> --><![CDATA[<x>]]></svg>"),
            SvgComplexity {
                elements: 1,
                depth: 1
            }
        );
    }

    #[test]
    fn guard_svg_upload_enforces_size_and_complexity() {
        let limits = ProjectLimits::default();
        assert!(guard_svg_upload("small.svg", b"<svg><rect/></svg>", limits).is_ok());

        // Use a tiny byte ceiling so the test does not allocate 16 MB.
        let tiny = ProjectLimits {
            max_svg_bytes: 64,
            ..ProjectLimits::default()
        };
        assert!(guard_svg_upload("big.svg", &vec![b'<'; 65], tiny).is_err());

        let deep = format!(
            "<svg>{}<rect/>{}</svg>",
            "<g>".repeat(200),
            "</g>".repeat(200)
        );
        let err = guard_svg_upload("deep.svg", deep.as_bytes(), limits).unwrap_err();
        assert!(err.message().contains("nesting"), "got {}", err.message());

        let mut wide = String::from("<svg>");
        wide.push_str(&"<rect/>".repeat(limits.max_svg_elements + 1));
        wide.push_str("</svg>");
        let err = guard_svg_upload("wide.svg", wide.as_bytes(), limits).unwrap_err();
        assert!(err.message().contains("elements"), "got {}", err.message());
    }
}
