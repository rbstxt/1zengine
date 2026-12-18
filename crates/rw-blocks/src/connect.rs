use egui::{Pos2, Rect, Vec2, vec2};
use serde_json::Value;

use crate::{
    definitions::{Definitions, Shape, definition},
    geometry::NOTCH,
    layout::{Layout, permits_boolean_only},
    model::{Id, Socket, Workspace},
};

// scratch-blocks/core/constants.js
pub(crate) const SNAP_RADIUS: f32 = 48.0;
const CONNECTING_RADIUS: f32 = 68.0;
const CONNECTION_PREFERENCE: f32 = 20.0;

/// `Blockly.InsertionMarkerManager.getCandidate_` starts at `SNAP_RADIUS`, then shrinks the
/// search radius to the best distance found so far (`core/insertion_marker_manager.js:365-403`,
/// `core/connection_db.js:235-286`). `CONNECTING_SNAP_RADIUS` applies while a preview is shown so
/// the moving insertion marker cannot drop the connection it currently owns
/// (`core/insertion_marker_manager.js:392-403`).
fn start_radius(previous: Option<&Snap>) -> f32 {
    if previous.is_some() {
        CONNECTING_RADIUS
    } else {
        SNAP_RADIUS
    }
}

fn notch_x(outline: &crate::geometry::Outline) -> f32 {
    if outline.rtl {
        outline.size.x - NOTCH
    } else {
        NOTCH
    }
}

fn reporter_x(outline: &crate::geometry::Outline) -> f32 {
    if outline.rtl { outline.size.x } else { 0.0 }
}

/// The workspace position of a connection on a laid-out block (`RenderedConnection.x_/y_`).
/// Next connections sit below the block's notch column, previous connections in it, and value
/// inputs on the input outline (`core/block_render_svg_vertical.js` connection placement).
fn connection_point(layout: &Layout, socket: &Socket) -> Option<Pos2> {
    match socket {
        Socket::Next(parent) => {
            let block = layout.block(parent)?;
            Some(
                block.at
                    + vec2(
                        notch_x(&block.measure.outline),
                        block.measure.outline.size.y,
                    ),
            )
        }
        Socket::Input(parent, name) => {
            let block = layout.block(parent)?;
            let port = block
                .measure
                .ports
                .iter()
                .find(|port| matches!(&port.socket, Socket::Input(_, n) if n == name))?;
            Some(block.at + port.at.to_vec2())
        }
    }
}

/// The offset from a block's top-left to the connection that `bumpAwayFrom_` measures
/// (`core/rendered_connection.js:71-108`).
fn connection_offset(layout: &Layout, id: &str) -> Option<Vec2> {
    let block = layout.block(id)?;
    let shape = block.measure.outline.shape;
    if shape.previous() {
        Some(vec2(notch_x(&block.measure.outline), 0.0))
    } else if shape.reporter() {
        Some(vec2(
            reporter_x(&block.measure.outline),
            block.measure.outline.size.y / 2.0,
        ))
    } else {
        None
    }
}

/// `Blockly.Connection.prototype.isConnectionAllowed` rules for a statement insertion into an
/// occupied `next` connection (`core/connection.js:435-501`, `case NEXT_STATEMENT`).
fn statement_insert_allowed(
    root_shape: Shape,
    definitions: &Definitions,
    first_statement_empty: bool,
    occupant: Option<&crate::model::Block>,
) -> bool {
    let Some(occupant) = occupant else {
        return true;
    };
    // Scratch-specific: a c-block with an empty first substack may not be dropped over an
    // occupied next connection (`core/connection.js:468-478`).
    if first_statement_empty {
        return false;
    }
    // Don't let a terminal block bump a real block with a next connection out of the middle of
    // a stack, but replacing a shadow or another terminal block is fine
    // (`core/connection.js:479-488`).
    if !root_shape.next() && !occupant.shadow && occupant.shape(definitions).next() {
        return false;
    }
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Dock {
    At(Socket, bool),
    Before(Id),
    Surround { target: Id, input: String },
}

#[derive(Clone)]
pub(crate) struct Snap {
    pub dock: Dock,
    pub at: Pos2,
}

fn types_match(check: &Value, output: &Value, shape: Shape) -> bool {
    if permits_boolean_only(check) {
        return shape == Shape::Boolean;
    }
    if check.is_null() || output.is_null() || output.is_boolean() {
        return true;
    }
    let matches = |required: &Value| {
        required == output
            || output
                .as_array()
                .is_some_and(|values| values.contains(required))
    };
    check
        .as_array()
        .map_or_else(|| matches(check), |values| values.iter().any(matches))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn find(
    layout: &Layout,
    drag: &Layout,
    workspace: &Workspace,
    floating: &Workspace,
    definitions: &Definitions,
    source: &str,
    at: Pos2,
    previous: Option<&Snap>,
) -> Option<Snap> {
    let root = drag.block(source)?;
    let root_block = floating.blocks.get(source)?;
    let shape = root.measure.outline.shape;
    let tail = drag.block(floating.stack_tail(source))?;
    let tail_shape = tail.measure.outline.shape;
    let tail_offset =
        tail.at - root.at + vec2(notch_x(&tail.measure.outline), tail.measure.outline.size.y);
    let previous_point = shape
        .previous()
        .then(|| at + vec2(notch_x(&root.measure.outline), 0.0));
    let output_point = shape.reporter().then(|| {
        at + vec2(
            reporter_x(&root.measure.outline),
            root.measure.outline.size.y / 2.0,
        )
    });
    // Only the first statement input is an available insertion point: `canConnectToPrevious_`
    // rejects the second branch of an if/else (`core/connection.js:387-407`). An occupied input
    // has no free connection, so it cannot act as the local connection
    // (`core/connection.js:375-380`).
    let first_statement = root.measure.ports.iter().find_map(|port| {
        if let Socket::Input(_, name) = &port.socket
            && port.statement
        {
            return Some((name, port.at));
        }
        None
    });
    let first_statement_empty = first_statement.is_some_and(|(name, _)| {
        root_block
            .inputs
            .get(name)
            .and_then(crate::model::Input::visible)
            .is_none()
    });
    let statement_point = first_statement
        .filter(|_| first_statement_empty)
        .map(|(_, port)| at + port.to_vec2());
    // `lastConnectionInStack` (`core/block.js:401-413`); its connection is a local next
    // connection that can attach a standalone target stack after this one.
    let tail_next = tail_shape.next().then(|| at + tail_offset);
    let output =
        definition(definitions, &root_block.opcode).map_or(&Value::Null, |def| &def.output);
    let limit = start_radius(previous);
    let is_dragged = |id: &str| floating.blocks.contains_key(id);

    let mut best: Option<(f32, Snap)> = None;
    let mut consider = |dock: Dock, destination: Pos2, local: Pos2| {
        let distance = local.distance(destination);
        if distance > limit {
            return;
        }
        // `shouldUpdatePreviews_` keeps the current preview unless a new connection is at least
        // `CURRENT_CONNECTION_PREFERENCE` closer (`core/insertion_marker_manager.js:317-355`).
        // Output connections always switch (`:324-328`).
        let retained = !shape.reporter() && previous.is_some_and(|previous| previous.dock == dock);
        let rank = distance - if retained { CONNECTION_PREFERENCE } else { 0.0 };
        if best.as_ref().is_none_or(|(score, _)| rank < *score) {
            best = Some((
                rank,
                Snap {
                    dock,
                    at: destination - (local - at),
                },
            ));
        }
    };

    // 候補は接続点ごとに小さい範囲で集める。端と端を結ぶ大きな矩形で探すと、長い塊の
    // 高さぜんぶが走査範囲になり、塊の下のほうにある無関係なブロックまで毎フレーム調べる。
    let mut nearby: Vec<(&Id, &crate::layout::PlacedBlock)> = Vec::new();
    let mut seen: rustc_hash::FxHashSet<&str> = Default::default();
    for point in [previous_point, output_point, statement_point, tail_next]
        .into_iter()
        .flatten()
    {
        for (root_id, target) in layout.query_rect(Rect::from_pos(point).expand(limit)) {
            if seen.insert(target.id.as_str()) {
                nearby.push((root_id, target));
            }
        }
    }
    for (root_id, target) in nearby {
        if target.id.as_str() == source || is_dragged(&target.id) {
            continue;
        }
        let Some(target_block) = workspace.blocks.get(&target.id) else {
            continue;
        };
        // Insertion markers and the immutable custom-block prototype never take part in snapping
        // (`core/insertion_marker_manager.js:487-491`, `core/connection.js:320-330`).
        if target_block.shadow || target_block.opcode == "procedures_prototype" {
            continue;
        }
        let target_shape = target.measure.outline.shape;
        let target_notch = vec2(notch_x(&target.measure.outline), 0.0);
        let target_next = target.at
            + vec2(
                notch_x(&target.measure.outline),
                target.measure.outline.size.y,
            );

        // Local previous connection -> target next connection. This covers appending below a
        // block and splicing a stack into the middle of an existing stack.
        if let Some(local) = previous_point {
            if target_shape.next() {
                let socket = Socket::Next(target.id.clone());
                let occupant = target_block
                    .next
                    .as_deref()
                    .and_then(|id| workspace.blocks.get(id));
                if statement_insert_allowed(
                    shape,
                    definitions,
                    first_statement_empty,
                    occupant,
                ) {
                    consider(Dock::At(socket, true), target_next, local);
                }
            }
            // A C-block mouth is a NEXT_STATEMENT connection too. The dragged
            // previous notch docks to it the same way it docks to a block's next
            // notch (`reference/scratch-blocks/core/connection.js` isConnectionAllowed
            // NEXT_STATEMENT ~468-488; the mouth's connection sits at the statement
            // notch, `reference/scratch-blocks/core/block_render_svg_vertical.js`
            // ~1348-1359). `custom_block` is the procedures prototype, which never
            // takes part in snapping.
            for port in &target.measure.ports {
                if !port.statement {
                    continue;
                }
                let Socket::Input(_, name) = &port.socket else {
                    continue;
                };
                if name.as_str() == "custom_block" {
                    continue;
                }
                let occupant = target_block
                    .inputs
                    .get(name)
                    .and_then(|input| input.visible())
                    .and_then(|id| workspace.blocks.get(id));
                if statement_insert_allowed(
                    shape,
                    definitions,
                    first_statement_empty,
                    occupant,
                ) {
                    consider(
                        Dock::At(port.socket.clone(), true),
                        target.at + port.at.to_vec2(),
                        local,
                    );
                }
            }
        }
        // Local output connection -> value input.
        if let Some(local) = output_point {
            for port in &target.measure.ports {
                let Socket::Input(_, name) = &port.socket else {
                    continue;
                };
                if port.statement
                    || name.as_str() == "custom_block"
                    || !types_match(&port.check, output, shape)
                {
                    continue;
                }
                let active = target_block
                    .inputs
                    .get(name)
                    .and_then(|input| input.visible());
                if let Some(occupant) = active.and_then(|id| workspace.blocks.get(id))
                    && !occupant.shadow
                    && occupant
                        .attrs
                        .get("movable")
                        .is_some_and(|value| value == "false")
                {
                    continue;
                }
                consider(
                    Dock::At(port.socket.clone(), false),
                    target.at + port.at.to_vec2(),
                    local,
                );
            }
        }
        // A candidate previous connection is only free when the target block has no parent, i.e.
        // it is a script root (`core/connection.js:375-380`, `core/connection.js:405-417`).
        if root_id.as_str() != target.id.as_str() || !target_shape.previous() {
            continue;
        }
        // Local first statement input -> target previous connection surrounds the target stack.
        if let Some(local) = statement_point
            && let Some((name, _)) = first_statement
        {
            consider(
                Dock::Surround {
                    target: target.id.clone(),
                    input: name.as_str().to_owned(),
                },
                target.at + target_notch,
                local,
            );
        }
        // Local tail next connection -> target previous connection inserts the dragged stack
        // before the target (`core/connection.js:409-417`).
        if let Some(local) = tail_next {
            consider(
                Dock::Before(target.id.clone()),
                target.at + target_notch,
                local,
            );
        }
    }
    best.map(|(_, snap)| snap)
}

/// Single-script drag insertion preview overlay (O(single script) instead of rebuilding all blocks).
pub(crate) struct DragPreview {
    pub hidden_script: Option<usize>,
    pub overlay: Layout,
}

/// Lay out ONLY the affected stationary script with a temporary marker connected. The real
/// workspace and VM event group are untouched until the user releases the drag.
#[allow(clippy::too_many_arguments)]
pub(crate) fn preview(
    ctx: &egui::Context,
    workspace: &Workspace,
    layout: &Layout,
    drag: &crate::Drag,
    snap: &Snap,
    definitions: &Definitions,
    palette: crate::Palette,
    state: &rw_core::AppState,
) -> Option<DragPreview> {
    let (id, at, target_block) = match &snap.dock {
        Dock::At(_, false) => return None,
        Dock::At(socket, true) => {
            // `shouldReplace_` replaces only when the dragged *top* block is terminal and the
            // target next connection is occupied (`core/insertion_marker_manager.js:412-439`).
            // A multi-block stack keeps its insertion marker even if its tail is a cap.
            let root = drag.workspace.blocks.get(&drag.root)?;
            if !root.shape(definitions).next() && occupant(workspace, socket).is_some() {
                return None;
            }
            (&drag.root, snap.at, socket.parent().as_str())
        }
        Dock::Before(target) => {
            let tail = drag.workspace.stack_tail(&drag.root);
            let block = drag.layout.block(tail)?;
            (&block.id, snap.at + block.at.to_vec2(), target.as_str())
        }
        Dock::Surround { target, .. } => (&drag.root, snap.at, target.as_str()),
    };
    let width = drag.layout.block(id)?.measure.outline.size.x;
    let mut block = drag.workspace.blocks.get(id)?.clone();
    // Scratch creates a fresh block and copies its mutation, leaving the fields at their
    // defaults and retaining the dragged block's minimum width (core/insertion_marker_manager.js:262–273).
    block.fields.clear();
    block.next = None;
    block.inputs.clear();
    let mut floating = Workspace::default();
    floating.blocks.insert(id.clone(), block);
    floating.roots.push(id.clone());
    let mut placement = snap.clone();
    placement.at = at;

    let hidden_script = layout.script_index_of(target_block)?;
    let mut sub_workspace = workspace.single_script(&layout.scripts[hidden_script].root);
    drop(
        &mut sub_workspace,
        floating,
        id,
        at,
        Some(placement),
        layout,
        definitions,
    );
    // 挿入先の脚本だけが変わるので、前回の配置から測り置きと頂点を使い回す。
    let overlay = Layout::build_reusing(
        ctx,
        &sub_workspace,
        definitions,
        palette,
        None,
        |block, arg| crate::toolbox::menu_options(&sub_workspace, state, block, arg),
        Some((id, width)),
        crate::layout::context_flatten(ctx),
        Some((layout, [Some(hidden_script), None])),
    );
    Some(DragPreview {
        hidden_script: Some(hidden_script),
        overlay,
    })
}

pub(crate) fn occupant<'a>(workspace: &'a Workspace, socket: &Socket) -> Option<&'a Id> {
    match socket {
        Socket::Input(parent, name) => workspace.blocks.get(parent)?.inputs.get(name)?.visible(),
        Socket::Next(parent) => workspace.blocks.get(parent)?.next.as_ref(),
    }
}

pub(crate) fn drop(
    workspace: &mut Workspace,
    floating: Workspace,
    root: &str,
    at: Pos2,
    snap: Option<Snap>,
    layout: &Layout,
    definitions: &Definitions,
) {
    let tail = floating.stack_tail(root).to_owned();
    let has_next = floating
        .blocks
        .get(&tail)
        .is_some_and(|b| b.shape(definitions).next());
    workspace.blocks.extend(floating.blocks);
    workspace.comments.extend(floating.comments);
    if !workspace.roots.iter().any(|r| r == root) {
        workspace.roots.push(root.to_owned());
    }
    let Some(root_blk) = workspace.blocks.get_mut(root) else {
        return;
    };
    root_blk.at = at;
    let Some(snap) = snap else { return };
    match snap.dock {
        Dock::At(socket, statement) => {
            if let Some(replaced) = workspace.connect(root, &socket, statement, snap.at) {
                if statement && has_next {
                    workspace.connect(&replaced, &Socket::Next(tail), true, snap.at);
                } else if let (Some(port), Some(offset)) = (
                    connection_point(layout, &socket),
                    connection_offset(layout, &replaced),
                ) {
                    // `Connection.connect_` bumps a displaced orphan away from the parent
                    // connection along both axes by `SNAP_RADIUS`
                    // (`core/connection.js:200-219`, `core/rendered_connection.js:97-102`).
                    if let Some(block) = workspace.blocks.get_mut(&replaced) {
                        block.at = port - offset + Vec2::splat(SNAP_RADIUS);
                    }
                }
            }
        }
        Dock::Before(block) => {
            if let Some(root_blk) = workspace.blocks.get_mut(root) {
                root_blk.at = snap.at;
            }
            workspace.connect(&block, &Socket::Next(tail), true, snap.at);
        }
        Dock::Surround { target, input } => {
            let parent = workspace.parent_of(target.as_str());
            workspace.connect(
                &target,
                &Socket::Input(root.to_owned(), input),
                true,
                snap.at,
            );
            if let Some(parent) = parent {
                workspace.connect(root, &parent, true, snap.at);
            } else if let Some(root_blk) = workspace.blocks.get_mut(root) {
                root_blk.at = snap.at;
            }
        }
    }
}

/// Match `BlockSvg.prototype.bumpNeighbours_` and `RenderedConnection.prototype.bumpAwayFrom_`:
/// push unconnected overlapping connections from nearby trees out of `SNAP_RADIUS`.
/// Returns `(script_idx, shift)` pairs so callers can translate scripts in-place without rebuilding.
pub(crate) fn bump_neighbours(
    workspace: &mut Workspace,
    layout: &Layout,
    definitions: &Definitions,
    target_root: &str,
) -> Vec<(usize, Vec2)> {
    use rustc_hash::{FxHashMap, FxHashSet};

    let Some(my_idx) = layout.script_index_of(target_root) else {
        return Vec::new();
    };
    let my_script = &layout.scripts[my_idx];
    let search_bounds = my_script.bounds.expand(SNAP_RADIUS * 2.0);

    // Collect only scripts within bump range via the O(1) spatial grid.
    let mut candidate_scripts: FxHashSet<usize> = FxHashSet::default();
    candidate_scripts.insert(my_idx);
    for (root_id, _) in layout.query_rect(search_bounds) {
        if let Some(idx) = layout.script_index_of(root_id) {
            candidate_scripts.insert(idx);
        }
    }
    if candidate_scripts.len() <= 1 {
        return Vec::new();
    }

    #[derive(Clone, Copy)]
    struct Conn {
        script_idx: usize,
        pos: Pos2,
        superior: bool,
        statement: bool,
        connected: bool,
    }

    let collect_script = |script_idx: usize, out: &mut Vec<Conn>| {
        let script = &layout.scripts[script_idx];
        for block in &script.blocks {
            if script_idx != my_idx && !block.bounds.intersects(search_bounds) {
                continue;
            }
            let Some(model) = workspace.blocks.get(&block.id) else {
                continue;
            };
            if model.shadow {
                continue;
            }
            let shape = model.shape(definitions);
            for port in &block.measure.ports {
                let connected = occupant(workspace, &port.socket)
                    .and_then(|id| workspace.blocks.get(id))
                    .is_some_and(|child| !child.shadow);
                out.push(Conn {
                    script_idx,
                    pos: block.at + port.at.to_vec2(),
                    superior: true,
                    statement: port.statement,
                    connected,
                });
            }
            let inferior_connected = script.root != block.id;
            if shape.previous() {
                out.push(Conn {
                    script_idx,
                    pos: block.at + vec2(NOTCH, 0.0),
                    superior: false,
                    statement: true,
                    connected: inferior_connected,
                });
            } else if shape.reporter() {
                out.push(Conn {
                    script_idx,
                    pos: block.at + vec2(0.0, block.measure.outline.size.y / 2.0),
                    superior: false,
                    statement: false,
                    connected: inferior_connected,
                });
            }
        }
    };

    let mut mine_conns = Vec::new();
    collect_script(my_idx, &mut mine_conns);
    let mut other_conns = Vec::new();
    let mut other_scripts: Vec<usize> = candidate_scripts
        .into_iter()
        .filter(|&idx| idx != my_idx)
        .collect();
    other_scripts.sort_unstable();
    for idx in other_scripts {
        collect_script(idx, &mut other_conns);
    }

    let is_movable = |ws: &Workspace, root: &str| {
        ws.blocks
            .get(root)
            .is_some_and(|b| b.attrs.get("movable").is_none_or(|v| v != "false"))
    };

    let mut shifts: FxHashMap<usize, Vec2> = FxHashMap::default();
    for mine in &mine_conns {
        for other in &other_conns {
            if mine.superior == other.superior || mine.statement != other.statement {
                continue;
            }
            if mine.connected && other.connected {
                continue;
            }
            let my_pos = mine.pos + shifts.get(&mine.script_idx).copied().unwrap_or(Vec2::ZERO);
            let other_pos =
                other.pos + shifts.get(&other.script_idx).copied().unwrap_or(Vec2::ZERO);
            if my_pos.distance(other_pos) > SNAP_RADIUS {
                continue;
            }
            let (static_idx, static_pos, inferior_idx, inferior_pos) = if mine.superior {
                (mine.script_idx, my_pos, other.script_idx, other_pos)
            } else {
                (other.script_idx, other_pos, mine.script_idx, my_pos)
            };
            let inferior_root = layout.scripts[inferior_idx].root.as_str();
            let static_root = layout.scripts[static_idx].root.as_str();
            let (moved_idx, dx, dy) = if is_movable(workspace, inferior_root) {
                (
                    inferior_idx,
                    (static_pos.x + SNAP_RADIUS) - inferior_pos.x,
                    (static_pos.y + SNAP_RADIUS) - inferior_pos.y,
                )
            } else if is_movable(workspace, static_root) {
                (
                    static_idx,
                    (inferior_pos.x + SNAP_RADIUS) - static_pos.x,
                    -((inferior_pos.y + SNAP_RADIUS) - static_pos.y),
                )
            } else {
                continue;
            };
            let delta = vec2(dx, dy);
            *shifts.entry(moved_idx).or_insert(Vec2::ZERO) += delta;
            let moved_root = layout.scripts[moved_idx].root.as_str();
            if let Some(block) = workspace.blocks.get_mut(moved_root) {
                block.at += delta;
            }
        }
    }
    shifts.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::changes;
    use egui::pos2;

    #[test]
    fn checks_keep_booleans_out_of_typed_number_inputs() {
        assert!(!types_match(
            &Value::from("Boolean"),
            &Value::from("Number"),
            Shape::Round
        ));
        assert!(types_match(
            &Value::from("Boolean"),
            &Value::from("Boolean"),
            Shape::Boolean
        ));
        assert!(types_match(
            &Value::Null,
            &Value::from("Boolean"),
            Shape::Boolean
        ));
        assert!(!types_match(
            &Value::from("Number"),
            &Value::from("Boolean"),
            Shape::Boolean
        ));
    }

    #[test]
    fn inserts_between_statements_and_moves_existing_children() {
        let before = Workspace::parse(
            r#"<xml><block id="hat" type="event_whenflagclicked"><next>
            <block id="after" type="motion_movesteps"/></next></block></xml>"#,
        )
        .unwrap();
        let mut workspace = before.clone();
        let floating =
            Workspace::parse(r#"<xml><block id="insert" type="motion_movesteps"/></xml>"#).unwrap();
        drop(
            &mut workspace,
            floating,
            "insert",
            Pos2::ZERO,
            Some(Snap {
                dock: Dock::At(Socket::Next("hat".to_owned()), true),
                at: pos2(0.0, 48.0),
            }),
            &Layout::default(),
            &Definitions::default(),
        );
        assert_eq!(workspace.blocks["hat"].next.as_deref(), Some("insert"));
        assert_eq!(workspace.blocks["insert"].next.as_deref(), Some("after"));
        assert_eq!(workspace.roots, ["hat"]);
        let events = changes(&before, &workspace);
        assert_eq!(events[0]["oldParentId"], "hat");
        assert_eq!(events[1]["type"], "create");
        assert!(
            events
                .iter()
                .any(|ev| ev["blockId"] == "after" && ev["newParentId"] == "insert")
        );
    }

    #[test]
    fn statement_preview_moves_the_following_block_without_editing_the_workspace() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let workspace = Workspace::parse(
            r#"<xml><block id="hat" type="event_whenflagclicked"><next>
            <block id="after" type="motion_movesteps"/></next></block></xml>"#,
        )
        .unwrap();
        let floating =
            Workspace::parse(r#"<xml><block id="insert" type="motion_movesteps"/></xml>"#).unwrap();
        let ctx = egui::Context::default();
        let theme = rw_theme::Theme::default();
        theme.install(&ctx);
        let palette = crate::Palette::new(&theme, false, false);
        let definitions = Definitions::default();
        let build = |workspace| {
            Layout::build(&ctx, workspace, &definitions, palette, None, |_, _| {
                Vec::new()
            })
        };
        ctx.run_ui(Default::default(), |_| {
            let layout = build(&workspace);
            let at = layout.block("after").unwrap().at;
            let snap = Snap {
                dock: Dock::At(Socket::Next("hat".into()), true),
                at,
            };
            let drag = crate::Drag {
                root: "insert".into(),
                layout: build(&floating),
                workspace: floating.clone(),
                before: None,
                patch: None,
                deletable: true,
                procedure_blocked: false,
                offset: Vec2::ZERO,
                at,
                origin_at: at,
                hidden_script: None,
                click_to_drop: false,
                snap: None,
                preview: None,
            };

            let marker = preview(
                &ctx,
                &workspace,
                &layout,
                &drag,
                &snap,
                &definitions,
                palette,
                &rw_core::AppState::default(),
            )
            .unwrap();
            assert_eq!(marker.overlay.block("insert").unwrap().at, at);
            assert!(marker.overlay.block("after").unwrap().at.y > at.y);
            assert_eq!(layout.block("after").unwrap().at, at);
            assert!(!workspace.blocks.contains_key("insert"));
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn surrounds_existing_statement_stack_and_keeps_its_previous_link() {
        let mut workspace = Workspace::parse(
            r#"<xml><block id="hat" type="event_whenflagclicked"><next>
            <block id="stack" type="motion_movesteps"/></next></block></xml>"#,
        )
        .unwrap();
        let floating =
            Workspace::parse(r#"<xml><block id="wrapper" type="control_repeat"/></xml>"#).unwrap();
        drop(
            &mut workspace,
            floating,
            "wrapper",
            Pos2::ZERO,
            Some(Snap {
                dock: Dock::Surround {
                    target: "stack".into(),
                    input: "SUBSTACK".into(),
                },
                at: Pos2::ZERO,
            }),
            &Layout::default(),
            &Definitions::default(),
        );
        assert_eq!(workspace.roots, ["hat"]);
        assert_eq!(workspace.blocks["hat"].next.as_deref(), Some("wrapper"));
        assert_eq!(
            workspace.blocks["wrapper"].inputs["SUBSTACK"]
                .active
                .as_deref(),
            Some("stack")
        );
    }

    #[test]
    fn moving_a_reporter_restores_the_original_shadow_and_rejects_cycles() {
        let mut workspace = Workspace::parse(r#"<xml><block id="a" type="motion_movesteps">
            <value name="STEPS"><shadow id="default" type="math_number"/><block id="b" type="operator_add"/></value>
            </block></xml>"#).unwrap();
        let socket = Socket::Input("b".into(), "NUM1".into());
        workspace.connect("a", &socket, false, Pos2::ZERO);
        assert_eq!(workspace.roots, ["a"]);
        workspace.detach("b", pos2(50.0, 100.0));
        assert_eq!(
            workspace.blocks["a"].inputs["STEPS"]
                .visible()
                .map(String::as_str),
            Some("default")
        );
        assert_eq!(workspace.roots, ["a", "b"]);
    }

    #[test]
    fn bumps_overlapping_unconnected_neighbours_and_reverses_for_immovable() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut workspace = Workspace::parse(
            r#"<xml>
            <block id="a" type="event_whenflagclicked" x="0" y="0"/>
            <block id="b" type="motion_movesteps" x="10" y="50"/>
            </xml>"#,
        )
        .unwrap();
        let ctx = egui::Context::default();
        let theme = rw_theme::Theme::default();
        theme.install(&ctx);
        let palette = crate::Palette::new(&theme, false, false);
        let definitions = Definitions::default();
        ctx.run_ui(Default::default(), |_| {
            let layout = Layout::build(&ctx, &workspace, &definitions, palette, None, |_, _| {
                Vec::new()
            });
            bump_neighbours(&mut workspace, &layout, &definitions, "b");
            // `b`'s previous notch at (10+32, 50) was within SNAP_RADIUS of `a`'s next notch at (32, 48).
            // Inferior root `b` should bump to (a_next + SNAP_RADIUS) - b_notch_offset = (48, 96).
            assert!((workspace.blocks["b"].at.x - 48.0).abs() < 0.01);
            assert!((workspace.blocks["b"].at.y - 96.0).abs() < 0.01);

            // If `b` is immovable, bumping reverses and moves `a` upward instead.
            workspace.blocks.get_mut("b").unwrap().at = pos2(10.0, 50.0);
            workspace
                .blocks
                .get_mut("b")
                .unwrap()
                .attrs
                .insert("movable".into(), "false".into());
            let layout = Layout::build(&ctx, &workspace, &definitions, palette, None, |_, _| {
                Vec::new()
            });
            bump_neighbours(&mut workspace, &layout, &definitions, "a");
            assert_eq!(workspace.blocks["b"].at, pos2(10.0, 50.0));
            assert!(workspace.blocks["a"].at.y < 0.0);
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn terminal_tail_stack_preview_follows_the_top_block_connection() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let workspace = Workspace::parse(
            r#"<xml><block id="hat" type="event_whenflagclicked"><next>
            <block id="after" type="motion_movesteps"/></next></block></xml>"#,
        )
        .unwrap();
        // A two-block stack whose tail is terminal (`control_forever` has no next notch), but
        // whose *top* block has a next connection. `shouldReplace_` looks at the top block
        // (`core/insertion_marker_manager.js:412-439`), so this inserts (marker) and `connect_`
        // bumps the displaced non-terminal block (`core/connection.js:176-199`).
        let floating = Workspace::parse(
            r#"<xml><block id="head" type="motion_movesteps"><next>
            <block id="cap" type="control_forever"/></next></block></xml>"#,
        )
        .unwrap();
        let terminal = Workspace::parse(
            r#"<xml><block id="stop" type="control_stop">
            <field name="STOP_OPTION">this script</field></block></xml>"#,
        )
        .unwrap();
        let ctx = egui::Context::default();
        let theme = rw_theme::Theme::default();
        theme.install(&ctx);
        let palette = crate::Palette::new(&theme, false, false);
        let definitions = Definitions::default();
        ctx.run_ui(Default::default(), |_| {
            let ws_layout = Layout::build(&ctx, &workspace, &definitions, palette, None, |_, _| {
                Vec::new()
            });
            let drag_layout =
                Layout::build(&ctx, &floating, &definitions, palette, None, |_, _| {
                    Vec::new()
                });
            let terminal_layout =
                Layout::build(&ctx, &terminal, &definitions, palette, None, |_, _| {
                    Vec::new()
                });
            let at = ws_layout.block("after").unwrap().at;
            let snap = find(
                &ws_layout,
                &drag_layout,
                &workspace,
                &floating,
                &definitions,
                "head",
                at,
                None,
            )
            .expect("non-terminal top block inserts into an occupied next connection");
            assert_eq!(snap.dock, Dock::At(Socket::Next("hat".into()), true));
            let drag = crate::Drag {
                root: "head".into(),
                layout: drag_layout,
                workspace: floating.clone(),
                before: None,
                patch: None,
                deletable: true,
                procedure_blocked: false,
                offset: Vec2::ZERO,
                at,
                origin_at: at,
                hidden_script: None,
                click_to_drop: false,
                snap: None,
                preview: None,
            };
            assert!(
                preview(
                    &ctx,
                    &workspace,
                    &ws_layout,
                    &drag,
                    &snap,
                    &definitions,
                    palette,
                    &rw_core::AppState::default(),
                )
                .is_some(),
                "multi-block stack keeps an insertion marker even with a terminal tail"
            );

            // A terminal single block replacing an occupied terminal next connection is a
            // replacement, so it shows the replacement glow and no insertion marker.
            let terminal_ws = Workspace::parse(
                r#"<xml><block id="hat" type="event_whenflagclicked"><next>
                <block id="after" type="control_stop">
                <field name="STOP_OPTION">this script</field></block></next></block></xml>"#,
            )
            .unwrap();
            let terminal_ws_layout =
                Layout::build(&ctx, &terminal_ws, &definitions, palette, None, |_, _| {
                    Vec::new()
                });
            let snap = find(
                &terminal_ws_layout,
                &terminal_layout,
                &terminal_ws,
                &terminal,
                &definitions,
                "stop",
                at,
                None,
            )
            .expect("terminal block replaces a connected terminal block");
            assert_eq!(snap.dock, Dock::At(Socket::Next("hat".into()), true));
            let drag = crate::Drag {
                root: "stop".into(),
                layout: Layout::build(&ctx, &terminal, &definitions, palette, None, |_, _| {
                    Vec::new()
                }),
                workspace: terminal.clone(),
                before: None,
                patch: None,
                deletable: true,
                procedure_blocked: false,
                offset: Vec2::ZERO,
                at,
                origin_at: at,
                hidden_script: None,
                click_to_drop: false,
                snap: None,
                preview: None,
            };
            assert!(
                preview(
                    &ctx,
                    &terminal_ws,
                    &terminal_ws_layout,
                    &drag,
                    &snap,
                    &definitions,
                    palette,
                    &rw_core::AppState::default(),
                )
                .is_none()
            );

            // The same terminal block must not displace a non-terminal block from mid-stack.
            let snap = find(
                &ws_layout,
                &terminal_layout,
                &workspace,
                &terminal,
                &definitions,
                "stop",
                at,
                None,
            );
            assert_ne!(
                snap.as_ref().map(|s| &s.dock),
                Some(&Dock::At(Socket::Next("hat".into()), true))
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn c_block_auto_wraps_standalone_stack_into_substack() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let workspace = Workspace::parse(
            r#"<xml><block id="standalone" type="motion_movesteps" x="100" y="100"/></xml>"#,
        )
        .unwrap();
        let floating =
            Workspace::parse(r#"<xml><block id="loop" type="control_forever"/></xml>"#).unwrap();
        let ctx = egui::Context::default();
        let theme = rw_theme::Theme::default();
        theme.install(&ctx);
        let palette = crate::Palette::new(&theme, false, false);
        let definitions = Definitions::default();
        ctx.run_ui(Default::default(), |_| {
            let ws_layout = Layout::build(&ctx, &workspace, &definitions, palette, None, |_, _| {
                Vec::new()
            });
            let drag_layout =
                Layout::build(&ctx, &floating, &definitions, palette, None, |_, _| {
                    Vec::new()
                });
            // Drop C-block slightly above/overlapping the standalone block's top bar.
            let target_at = ws_layout.block("standalone").unwrap().at;
            let drop_at = target_at - vec2(12.0, 36.0);
            let snap = find(
                &ws_layout,
                &drag_layout,
                &workspace,
                &floating,
                &definitions,
                "loop",
                drop_at,
                None,
            )
            .expect("C-block snaps to wrap standalone stack");
            assert_eq!(
                snap.dock,
                Dock::Surround {
                    target: "standalone".into(),
                    input: "SUBSTACK".into(),
                }
            );
            let mut next = workspace.clone();
            drop(
                &mut next,
                floating.clone(),
                "loop",
                drop_at,
                Some(snap),
                &ws_layout,
                &definitions,
            );
            assert_eq!(next.roots, ["loop"]);
            assert_eq!(
                next.blocks["loop"].inputs["SUBSTACK"].active.as_deref(),
                Some("standalone")
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn dragged_previous_snaps_into_c_block_mouth() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = rw_theme::Theme::default();
        theme.install(&ctx);
        let palette = crate::Palette::new(&theme, false, false);
        let definitions = Definitions::default();
        let floating =
            Workspace::parse(r#"<xml><block id="move" type="motion_movesteps"/></xml>"#).unwrap();

        let snap_into = |workspace_xml: &str, target: &str, input: &str| {
            let workspace = Workspace::parse(workspace_xml).unwrap();
            let mut connected = None;
            ctx.run_ui(Default::default(), |_| {
                let ws_layout =
                    Layout::build(&ctx, &workspace, &definitions, palette, None, |_, _| {
                        Vec::new()
                    });
                let drag_layout =
                    Layout::build(&ctx, &floating, &definitions, palette, None, |_, _| {
                        Vec::new()
                    });
                let host = ws_layout.block(target).unwrap();
                let port = host
                    .measure
                    .ports
                    .iter()
                    .find(|port| matches!(&port.socket, Socket::Input(_, name) if name == input))
                    .unwrap_or_else(|| panic!("{target} is missing statement input {input}"));
                let notch = notch_x(&drag_layout.block("move").unwrap().measure.outline);
                // Place the dragged previous notch on the statement-input connection.
                let drop_at = host.at + port.at.to_vec2() - vec2(notch, 0.0);
                let snap = find(
                    &ws_layout,
                    &drag_layout,
                    &workspace,
                    &floating,
                    &definitions,
                    "move",
                    drop_at,
                    None,
                )
                .unwrap_or_else(|| panic!("{target}.{input} did not accept the previous notch"));
                assert_eq!(
                    snap.dock,
                    Dock::At(Socket::Input(target.into(), input.into()), true)
                );
                let mut next = workspace.clone();
                drop(
                    &mut next,
                    floating.clone(),
                    "move",
                    drop_at,
                    Some(snap),
                    &ws_layout,
                    &definitions,
                );
                connected = Some(next);
            })
            .drop_without_applying_deltas();
            connected.expect("layout ran")
        };

        let forever = snap_into(
            r#"<xml><block id="loop" type="control_forever"/></xml>"#,
            "loop",
            "SUBSTACK",
        );
        assert_eq!(forever.roots, ["loop"]);
        assert_eq!(
            forever.blocks["loop"].inputs["SUBSTACK"].active.as_deref(),
            Some("move")
        );
        assert_eq!(forever.blocks["move"].next, None);

        let branch = snap_into(
            r#"<xml><block id="branch" type="control_if_else"/></xml>"#,
            "branch",
            "SUBSTACK2",
        );
        assert_eq!(branch.roots, ["branch"]);
        assert_eq!(
            branch.blocks["branch"].inputs["SUBSTACK2"].active.as_deref(),
            Some("move")
        );
        assert_eq!(
            branch.blocks["branch"]
                .inputs
                .get("SUBSTACK")
                .and_then(|input| input.active.as_deref()),
            None
        );

        let occupied = snap_into(
            r#"<xml><block id="loop" type="control_forever"><statement name="SUBSTACK">
            <block id="old" type="motion_movesteps"/></statement></block></xml>"#,
            "loop",
            "SUBSTACK",
        );
        assert_eq!(occupied.roots, ["loop"]);
        assert_eq!(
            occupied.blocks["loop"].inputs["SUBSTACK"].active.as_deref(),
            Some("move")
        );
        assert_eq!(occupied.blocks["move"].next.as_deref(), Some("old"));
    }
}
