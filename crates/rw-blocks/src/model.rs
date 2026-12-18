use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

use egui::{Pos2, Vec2, pos2};
use roxmltree::{Document, Node, NodeId};
use serde_json::{Value, json};

use crate::definitions::{Definitions, Shape, definition};

pub type Id = String;

/// Hard caps applied while ingesting an untrusted workspace payload (P0 malicious-project defense).
///
/// Real projects stay far below these: the largest shipped sprite workspaces reach ~16k blocks.
/// Anything above a cap is truncated deterministically (never silently expanded), so a hostile
/// project cannot freeze, exhaust memory or overflow the stack in the editor.
///
/// One workspace is one target. The project guard still allows 250_000 block records in one
/// sprite (`PROJECT_LIMITS.maxTargetBlocks` in `web/project-guard.js`,
/// `ProjectLimits::max_target_blocks`): the runtime may run a project that large. Only this
/// editor view is capped, at 50_000. `Layout::build` reserves `block_count * 48` `SolidVertex`
/// values (28 bytes each; `geometry.rs`) and `block_count * 120` `u32` indices (`layout.rs`)
/// before drawing anything. It triangulates offscreen blocks, and the first visible draw
/// uploads that whole batch (`render.rs`). 250_000 blocks would reserve about 435 MiB of CPU
/// vertex/index buffers; Paper Minecraft's ~15k blocks is about 26 MiB. Every kept block also
/// allocates a `Measure` and an id. Records past 50_000 are still parsed and counted on
/// [`IngestReport::dropped_blocks`], so the load notice reports the tail.
pub(crate) const MAX_INGEST_BLOCKS: usize = 50_000;
/// roxmltree node budget for one workspace document (elements, attributes, text nodes).
pub(crate) const MAX_INGEST_XML_NODES: u32 = 1_500_000;
/// `<mutation>` subtrees are stored as nested [`Xml`] and written/dropped recursively.
pub(crate) const MAX_MUTATION_DEPTH: usize = 32;
/// Deepest nested input kept from one block graph.
///
/// Matches `PROJECT_LIMITS.maxInputDepth` in `web/project-guard.js` and
/// `ProjectLimits::max_input_depth` (500). scratch-vm has no numeric cap. Its compiler walks
/// `next` in a loop (`irgen.js` `walkStack`) and recurses for every input: value inputs through
/// `descendInput` (`operator_add`) and statement inputs through `descendSubstack` →
/// `descendStackedBlock` (`control_forever`'s `SUBSTACK`). Both kinds of input count here; `next`
/// does not. 500 stays under a typical JS call-stack overflow, which is what those recursive
/// walks hit. A block past this depth is dropped and reported, never kept silently.
pub(crate) const MAX_INPUT_DEPTH: usize = 500;
/// Largest compact `RWB1` workspace payload accepted from the web host.
pub(crate) const MAX_INGEST_BINARY_BYTES: usize = 64 * 1024 * 1024;

/// What an ingestion pass had to drop or repair, so the UI can tell the user once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IngestReport {
    /// Blocks kept in the resulting workspace.
    pub blocks: usize,
    /// Declared roots that no longer exist in the payload (for example a root id repeated inside a
    /// `<next>` chain), so the editor can mention them instead of silently losing a stack.
    pub dropped_roots: usize,
    /// Blocks dropped while the block budget was exhausted.
    pub dropped_blocks: usize,
    /// Edges pointing back at an ancestor (an endless `next`/input loop when laid out).
    pub cycles: usize,
    /// Edges reusing a block that another parent already owns.
    pub shared: usize,
    /// Edges pointing at blocks that are not part of the payload.
    pub dangling: usize,
    /// Blocks dropped because they exceeded [`MAX_INPUT_DEPTH`].
    pub deep_inputs: usize,
    /// Deepest input nesting that was kept.
    pub max_depth: usize,
}

impl IngestReport {
    pub fn is_clean(&self) -> bool {
        self.dropped_roots == 0
            && self.dropped_blocks == 0
            && self.cycles == 0
            && self.shared == 0
            && self.dangling == 0
            && self.deep_inputs == 0
    }

    /// One-line, user-facing description of what was repaired. `None` when nothing was dropped.
    pub fn notice(&self) -> Option<String> {
        if self.is_clean() {
            return None;
        }
        let mut reasons = Vec::new();
        let skipped = self.dropped_blocks + self.dropped_roots;
        if skipped > 0 {
            reasons.push(format!("{skipped} blocks skipped"));
        }
        if self.cycles > 0 {
            reasons.push(format!("{} block loops removed", self.cycles));
        }
        if self.shared > 0 {
            reasons.push(format!("{} shared blocks unlinked", self.shared));
        }
        if self.dangling > 0 {
            reasons.push(format!("{} missing blocks unlinked", self.dangling));
        }
        if self.deep_inputs > 0 {
            reasons.push(format!(
                "{} blocks past depth {} dropped",
                self.deep_inputs, MAX_INPUT_DEPTH
            ));
        }
        Some(format!(
            "This project's scripts are too large or malformed for the editor; {} were repaired so it stays responsive ({} blocks kept).",
            reasons.join(", "),
            self.blocks
        ))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub text: String,
    pub id: Option<Id>,
    pub variable_type: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub statement: bool,
    pub active: Option<Id>,
    pub shadow: Option<Id>,
}

impl Input {
    pub fn visible(&self) -> Option<&Id> {
        self.active.as_ref().or(self.shadow.as_ref())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub opcode: String,
    pub at: Pos2,
    pub shadow: bool,
    pub fields: BTreeMap<String, Field>,
    pub inputs: BTreeMap<String, Input>,
    pub next: Option<Id>,
    pub mutation: Option<Xml>,
    pub attrs: BTreeMap<String, String>,
}

impl Block {
    pub fn shape(&self, definitions: &Definitions) -> Shape {
        match self.opcode.as_str() {
            "control_stop"
                if self
                    .fields
                    .get("STOP_OPTION")
                    .is_some_and(|f| f.text.starts_with("other scripts")) =>
            {
                Shape::Stack
            }
            "procedures_call" => match self.mutation.as_ref().and_then(|m| m.attr("return")) {
                Some("1" | "true") => Shape::Round,
                Some("2") => Shape::Boolean,
                _ => Shape::Stack,
            },
            _ => definition(definitions, &self.opcode)
                .map(|d| d.shape)
                .unwrap_or_default(),
        }
    }

    pub fn children(&self) -> impl Iterator<Item = &Id> {
        self.inputs
            .values()
            .flat_map(|i| i.active.iter().chain(i.shadow.iter()))
            .chain(self.next.iter())
    }

    pub fn argument_ids(&self) -> Vec<String> {
        self.mutation
            .as_ref()
            .map(|mutation| mutation.argument_list("argumentids"))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Xml {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Xml>,
    pub text: String,
}

impl Xml {
    pub fn new(tag: &str) -> Self {
        Self {
            tag: tag.to_owned(),
            ..Self::default()
        }
    }

    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }

    fn argument_list(&self, key: &str) -> Vec<String> {
        self.attr(key)
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default()
    }

    /// Parse a `<mutation>` subtree without recursion. The DOM is already built, so this walks
    /// `descendants()` once and links each element to its parent through the DOM's own parent
    /// pointers, which keeps hostile nesting from overflowing the wasm stack.
    ///
    /// Subtrees deeper than [`MAX_MUTATION_DEPTH`] are dropped: `Xml` is serialized and dropped
    /// recursively, so its depth has to stay bounded even for a truncated mutation.
    fn parse(node: Node<'_, '_>) -> Self {
        let mut nodes: Vec<Self> = Vec::new();
        let mut index_of: HashMap<NodeId, usize> = HashMap::new();
        let mut children_of: Vec<Vec<usize>> = Vec::new();
        let mut depth_of: HashMap<NodeId, usize> = HashMap::new();
        for element in node.descendants().filter(Node::is_element) {
            let depth = element
                .parent()
                .and_then(|parent| depth_of.get(&parent.id()).copied())
                .map_or(0, |depth| depth + 1);
            if depth > MAX_MUTATION_DEPTH {
                continue;
            }
            let index = nodes.len();
            nodes.push(Self {
                tag: element.tag_name().name().to_owned(),
                attrs: attributes(element),
                text: element
                    .children()
                    .filter(Node::is_text)
                    .filter_map(|n| n.text())
                    .collect(),
                children: Vec::new(),
            });
            children_of.push(Vec::new());
            // `index_of` only holds kept elements, so a skipped ancestor detaches its subtree.
            if let Some(parent) = element
                .parent()
                .and_then(|parent| index_of.get(&parent.id()).copied())
            {
                children_of[parent].push(index);
            }
            depth_of.insert(element.id(), depth);
            index_of.insert(element.id(), index);
        }
        let mut arena: Vec<Option<Self>> = nodes.into_iter().map(Some).collect();
        // Children always have a larger index than their parent, so a reverse sweep finalizes
        // every subtree before it is attached (no recursion, no repeated moves).
        for index in (0..arena.len()).rev() {
            let children: Vec<Self> = children_of[index]
                .iter()
                .filter_map(|&child| arena[child].take())
                .collect();
            if let Some(node) = arena[index].as_mut() {
                node.children = children;
            }
        }
        arena.first_mut().and_then(Option::take).unwrap_or_default()
    }

    fn write(&self, out: &mut String) {
        // Iterative pre-order serialization: `<mutation>` nesting is untrusted input and must not
        // recurse on the wasm stack.
        enum Step<'a> {
            Open(&'a Xml),
            Close(&'a str),
        }
        let mut stack = vec![Step::Open(self)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Open(node) => {
                    let _ = write!(out, "<{}", node.tag);
                    for (key, value) in &node.attrs {
                        attr(out, key, value);
                    }
                    out.push('>');
                    escape(out, &node.text);
                    stack.push(Step::Close(&node.tag));
                    for child in node.children.iter().rev() {
                        stack.push(Step::Open(child));
                    }
                }
                Step::Close(tag) => {
                    let _ = write!(out, "</{tag}>");
                }
            }
        }
    }

    pub fn to_xml(&self) -> String {
        let mut xml = String::new();
        self.write(&mut xml);
        xml
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variable {
    pub name: String,
    pub kind: String,
    pub local: bool,
    pub cloud: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub block: Option<Id>,
    pub text: String,
    pub at: Pos2,
    pub size: Vec2,
    pub minimized: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub blocks: BTreeMap<Id, Block>,
    pub roots: Vec<Id>,
    pub variables: BTreeMap<Id, Variable>,
    pub comments: BTreeMap<Id, Comment>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Socket {
    Next(Id),
    Input(Id, String),
}

impl Socket {
    pub fn parent(&self) -> &Id {
        match self {
            Self::Next(id) | Self::Input(id, _) => id,
        }
    }

    fn event(&self, event: &mut Value, parent: &str, input: &str) {
        event[parent] = json!(self.parent());
        if let Self::Input(_, name) = self {
            event[input] = json!(name);
        }
    }
}

fn attributes(node: Node<'_, '_>) -> BTreeMap<String, String> {
    node.attributes()
        .map(|a| (a.name().to_owned(), a.value().to_owned()))
        .collect()
}

fn number(node: Node<'_, '_>, key: &str, fallback: f32) -> f32 {
    node.attribute(key)
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|x| x.is_finite())
        .unwrap_or(fallback)
}

fn parse_comment(node: Node<'_, '_>, block: Option<Id>) -> Comment {
    Comment {
        block,
        text: node.text().unwrap_or_default().to_owned(),
        at: pos2(number(node, "x", 0.0), number(node, "y", 0.0)),
        size: egui::vec2(number(node, "w", 160.0), number(node, "h", 80.0)),
        minimized: node.attribute("minimized") == Some("true"),
    }
}

impl Workspace {
    /// Parse an untrusted Scratch workspace XML payload.
    ///
    /// The document is parsed with a hard node budget, and the resulting graph is validated once
    /// for cycles, shared children, dangling edges and excessive input nesting. Every walk here is
    /// iterative, so the 1,411-block chain in `#700594743` decodes in linear time without any
    /// recursion on the wasm stack.
    pub fn parse(xml: &str) -> Result<Self, roxmltree::Error> {
        Self::parse_reported(xml).map(|(workspace, _)| workspace)
    }

    /// [`Workspace::parse`] plus the [`IngestReport`] describing anything that had to be repaired.
    pub fn parse_reported(xml: &str) -> Result<(Self, IngestReport), roxmltree::Error> {
        let document = Document::parse_with_options(
            xml,
            roxmltree::ParsingOptions {
                allow_dtd: false,
                nodes_limit: MAX_INGEST_XML_NODES,
            },
        )?;
        let mut workspace = Self::default();
        let mut report = IngestReport::default();
        for node in document.root_element().children().filter(Node::is_element) {
            match node.tag_name().name() {
                "block" | "shadow" => workspace.add_root(node),
                "variables" => {
                    for var in node.children().filter(|n| n.has_tag_name("variable")) {
                        if let Some(id) = var.attribute("id") {
                            workspace.variables.insert(
                                id.to_owned(),
                                Variable {
                                    name: var.text().unwrap_or_default().to_owned(),
                                    kind: var.attribute("type").unwrap_or_default().to_owned(),
                                    local: var.attribute("islocal") == Some("true"),
                                    cloud: var.attribute("iscloud") == Some("true"),
                                },
                            );
                        }
                    }
                }
                "comment" => {
                    let id = node
                        .attribute("id")
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("comment-{}", workspace.comments.len()));
                    workspace.comments.insert(id, parse_comment(node, None));
                }
                _ => {}
            }
        }
        workspace.finish_ingest(&mut report);
        Ok((workspace, report))
    }

    /// Enforce the invariants the rest of the editor relies on and record what had to change.
    ///
    /// A block may have at most one parent (the reference block model is a forest of stacks), the
    /// graph must be acyclic, every referenced id must exist, and the total block count is capped.
    /// Enforcing it once at ingest means every later pass (`Layout::build`, `descendants`,
    /// drag/drop, `block_xml`) can walk the graph without re-checking and without risking an
    /// infinite loop, an unbounded expansion, or a stack overflow.
    pub fn finish_ingest(&mut self, report: &mut IngestReport) {
        // 1. Drop edges that point at blocks the payload does not contain.
        let present: BTreeSet<Id> = self.blocks.keys().cloned().collect();
        for block in self.blocks.values_mut() {
            if block
                .next
                .as_ref()
                .is_some_and(|next| !present.contains(next))
            {
                block.next = None;
                report.dangling += 1;
            }
            for input in block.inputs.values_mut() {
                if input
                    .active
                    .as_ref()
                    .is_some_and(|id| !present.contains(id))
                {
                    input.active = None;
                    report.dangling += 1;
                }
                if input
                    .shadow
                    .as_ref()
                    .is_some_and(|id| !present.contains(id))
                {
                    input.shadow = None;
                    report.dangling += 1;
                }
            }
        }

        // A `next` edge continues the same stack. Every input nests one level, statement inputs
        // included: scratch-vm recurses on `SUBSTACK` the same way it recurses on a reporter.
        fn outgoing(block: &Block) -> Vec<(bool, Id)> {
            let mut out: Vec<(bool, Id)> = Vec::new();
            for input in block.inputs.values() {
                for child in input.active.iter().chain(input.shadow.iter()) {
                    out.push((true, child.clone()));
                }
            }
            if let Some(next) = &block.next {
                out.push((false, next.clone()));
            }
            out
        }

        /// Collect blocks that this over-deep child will actually remove.
        ///
        /// `kept` is every block a surviving owner already reaches (ancestors on the walk path are
        /// recorded there before their children run). A back-link or a shared child lands in that
        /// set. Counting it used to inflate `deep_inputs` while cleanup left the block in place
        /// through that owner. Stopping at the boundary also keeps the walk off the owner's other
        /// children. `already` holds earlier rejections so a payload of over-deep branches stays
        /// linear.
        fn collect_subtree(
            blocks: &BTreeMap<Id, Block>,
            already: &BTreeSet<Id>,
            kept: &HashMap<Id, Id>,
            root: &Id,
            out: &mut BTreeSet<Id>,
        ) {
            let mut pending = vec![root.clone()];
            while let Some(id) = pending.pop() {
                if already.contains(&id) || kept.contains_key(&id) || !out.insert(id.clone()) {
                    continue;
                }
                let Some(block) = blocks.get(&id) else {
                    continue;
                };
                pending.extend(outgoing(block).into_iter().map(|(_, child)| child));
            }
        }

        // 2. Iterative depth-first walk from every declared root, then from any block the roots did
        //    not reach (an orphan stack still needs an entry point). `on_stack` holds the current
        //    path, which is what separates a real back-edge from a merely shared child. Keeping only
        //    the discovering edge makes the result a forest, so every later traversal is linear.
        #[derive(Clone, Copy)]
        enum Frame {
            Enter,
            Exit,
        }

        let mut owner: HashMap<Id, Id> = HashMap::new();
        let mut discovered: Vec<Id> = Vec::with_capacity(self.blocks.len().min(MAX_INGEST_BLOCKS));
        let mut roots: Vec<Id> = Vec::new();
        let mut stack: Vec<(Id, usize, Frame)> = Vec::new();
        let mut on_stack: BTreeSet<Id> = BTreeSet::new();
        // Blocks dropped for exceeding `MAX_INPUT_DEPTH`; never re-promoted to roots.
        let mut rejected: BTreeSet<Id> = BTreeSet::new();

        let pending_roots: Vec<Id> = self.roots.clone();
        let mut next_root = 0usize;
        loop {
            while let Some((id, depth, frame)) = stack.pop() {
                match frame {
                    Frame::Exit => {
                        on_stack.remove(&id);
                    }
                    Frame::Enter => {
                        if !on_stack.insert(id.clone()) {
                            continue;
                        }
                        stack.push((id.clone(), depth, Frame::Exit));
                        let Some(block) = self.blocks.get(&id) else {
                            continue;
                        };
                        let edges = outgoing(block);
                        // The drop is per child, not per edge. One child can sit in both a
                        // `SUBSTACK` (which deepens) and `next` (which does not). Deciding from
                        // the edge that happens to be walked first, then keeping every edge whose
                        // owner is this block, reports the drop and still leaves the over-depth
                        // input in place.
                        let mut drop_children = BTreeSet::new();
                        for (deepens, child) in &edges {
                            if *deepens
                                && depth + 1 > MAX_INPUT_DEPTH
                                && !on_stack.contains(child)
                                && !owner.contains_key(child)
                                && !rejected.contains(child)
                            {
                                drop_children.insert(child.clone());
                            }
                        }
                        for child in &drop_children {
                            if rejected.contains(child) {
                                continue;
                            }
                            let mut dropped = BTreeSet::new();
                            collect_subtree(&self.blocks, &rejected, &owner, child, &mut dropped);
                            report.deep_inputs += dropped.len();
                            rejected.extend(dropped);
                        }
                        for (deepens, child) in edges {
                            let child_depth = if deepens { depth + 1 } else { depth };
                            // A dropped child is removed from every parent edge, including the
                            // same parent's `next`.
                            if rejected.contains(&child) {
                                continue;
                            }
                            if on_stack.contains(&child) {
                                report.cycles += 1;
                                continue;
                            }
                            if owner.contains_key(&child) {
                                report.shared += 1;
                                continue;
                            }
                            if discovered.len() >= MAX_INGEST_BLOCKS {
                                report.dropped_blocks += 1;
                                continue;
                            }
                            owner.insert(child.clone(), id.clone());
                            discovered.push(child.clone());
                            report.max_depth = report.max_depth.max(child_depth);
                            stack.push((child, child_depth, Frame::Enter));
                        }
                    }
                }
            }

            // Next declared root, then the next never-reached, never-rejected block as a fresh root.
            let mut next_seed = None;
            while next_root < pending_roots.len() {
                let root = pending_roots[next_root].clone();
                next_root += 1;
                // A declared root that names no block cannot seed a stack: keeping it would put an
                // id that is not in `blocks` into `roots` (and into `reachable`), so `roots` would
                // stop being exactly the parentless blocks and `dropped_roots` would not count it.
                if owner.contains_key(&root)
                    || rejected.contains(&root)
                    || !self.blocks.contains_key(&root)
                {
                    continue;
                }
                next_seed = Some(root);
                break;
            }
            if next_seed.is_none() {
                next_seed = self
                    .blocks
                    .keys()
                    .find(|id| !owner.contains_key(*id) && !rejected.contains(*id))
                    .cloned();
            }
            let Some(seed) = next_seed else {
                break;
            };
            if discovered.len() >= MAX_INGEST_BLOCKS {
                // Budget exhausted: the remaining unreached stacks are skipped, not silently kept.
                let remaining = self
                    .blocks
                    .keys()
                    .filter(|id| !owner.contains_key(*id) && !rejected.contains(*id))
                    .count();
                report.dropped_blocks += remaining;
                break;
            }
            roots.push(seed.clone());
            owner.insert(seed.clone(), String::new());
            discovered.push(seed.clone());
            stack.push((seed, 0, Frame::Enter));
        }

        // 3. Apply the surviving edges: anything whose target is owned by a different block is cut,
        //    turning the payload into a forest of stacks the layout can walk in linear time.
        let reachable: BTreeSet<Id> = discovered.into_iter().collect();
        self.blocks.retain(|id, _| reachable.contains(id));
        for (id, block) in self.blocks.iter_mut() {
            if block
                .next
                .as_ref()
                .is_some_and(|next| owner.get(next) != Some(id))
            {
                block.next = None;
            }
            for input in block.inputs.values_mut() {
                if input
                    .active
                    .as_ref()
                    .is_some_and(|child| owner.get(child) != Some(id))
                {
                    input.active = None;
                }
                if input
                    .shadow
                    .as_ref()
                    .is_some_and(|child| owner.get(child) != Some(id))
                {
                    input.shadow = None;
                }
            }
        }
        let mut seen_roots = BTreeSet::new();
        let kept_roots: Vec<Id> = roots
            .into_iter()
            .filter(|root| reachable.contains(root) && seen_roots.insert(root.clone()))
            .collect();
        report.dropped_roots += self.roots.len().saturating_sub(kept_roots.len());
        self.roots = kept_roots;
        self.comments.retain(|_, comment| {
            comment
                .block
                .as_ref()
                .is_none_or(|id| reachable.contains(id))
        });
        report.blocks = self.blocks.len();
    }

    /// Fill in the shadow `text` inputs that a `generateshadows` `procedures_call` is supposed to
    /// carry (`blocks_vertical/procedures.js:462-486`, `api.js:493-501`).
    pub(crate) fn restore_call_shadows(&mut self) {
        let targets: Vec<Id> = self
            .blocks
            .iter()
            .filter(|(_, block)| block.opcode == "procedures_call")
            .map(|(id, _)| id.clone())
            .collect();
        let mut sequence = 0usize;
        for id in targets {
            let Some(block) = self.blocks.get(&id) else {
                continue;
            };
            let Some(mutation) = block.mutation.as_ref() else {
                continue;
            };
            if mutation.attr("generateshadows") != Some("true") {
                continue;
            }
            let code = mutation.attr("proccode").unwrap_or_default().to_owned();
            // Only the debugger's addon blocks are repaired here: ordinary custom blocks always
            // ship their shadows, and inventing them would mutate projects that were saved
            // without the addon (scratch-blocks only attaches the shadows while building the
            // palette, `api.js:493-501`).
            if !rw_addons::debugger::is_addon_block(&code) {
                continue;
            }
            let slots = mutation.argument_list("argumentids");
            let defaults: Vec<String> = mutation
                .attr("argumentdefaults")
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            let kinds: Vec<char> = parse_proccode(&code)
                .into_iter()
                .filter_map(|part| match part {
                    ProcPart::Arg(kind) => Some(kind),
                    ProcPart::Label(_) => None,
                })
                .collect();
            for (index, (slot, kind)) in slots.iter().zip(kinds.iter()).enumerate() {
                if *kind == 'b' || slot.is_empty() {
                    continue;
                }
                let occupied = self
                    .blocks
                    .get(&id)
                    .and_then(|block| block.inputs.get(slot))
                    .is_some_and(|input| input.shadow.is_some() || input.active.is_some());
                if occupied {
                    continue;
                }
                if self.blocks.len() >= MAX_INGEST_BLOCKS {
                    break;
                }
                let child_id = loop {
                    sequence += 1;
                    let candidate = format!("{id}-addon-shadow-{sequence}");
                    if !self.blocks.contains_key(&candidate) {
                        break candidate;
                    }
                };
                let value = defaults.get(index).cloned().unwrap_or_default();
                self.blocks.insert(
                    child_id.clone(),
                    Block {
                        opcode: "text".into(),
                        shadow: true,
                        fields: BTreeMap::from([(
                            "TEXT".into(),
                            Field {
                                text: value,
                                ..Field::default()
                            },
                        )]),
                        ..Block::default()
                    },
                );
                if let Some(block) = self.blocks.get_mut(&id) {
                    block.inputs.insert(
                        slot.clone(),
                        Input {
                            shadow: Some(child_id),
                            ..Input::default()
                        },
                    );
                }
            }
        }
    }

    /// Decode the compact "RWB1" binary workspace payload produced by `web/workspace-binary.js`.
    pub fn from_binary(data: &[u8]) -> Option<Self> {
        Some(Self::decode_binary(data, MAX_INGEST_BLOCKS)?.0)
    }

    /// [`Workspace::from_binary`] plus the [`IngestReport`] describing anything that was repaired.
    pub fn from_binary_reported(data: &[u8]) -> Option<(Self, IngestReport)> {
        Self::decode_binary(data, MAX_INGEST_BLOCKS)
    }

    /// Mirror scratch-blocks' procedures.js populateArgumentOnPrototype_ for loaded prototypes.
    pub fn restore_prototype_arguments(&mut self) {
        let prototypes: Vec<_> = self
            .blocks
            .iter()
            .filter(|(_, block)| block.opcode == "procedures_prototype")
            .map(|(id, _)| id.clone())
            .collect();
        let mut sequence = 0;
        let mut displaced = false;
        for prototype in prototypes {
            let Some(mutation) = self.blocks[&prototype].mutation.as_ref() else {
                continue;
            };
            let Some(code) = mutation.attr("proccode") else {
                continue;
            };
            let kinds = parse_proccode(code)
                .into_iter()
                .filter_map(|part| match part {
                    ProcPart::Arg(kind) => Some(kind),
                    ProcPart::Label(_) => None,
                });
            let ids = mutation.argument_list("argumentids");
            let names = mutation.argument_list("argumentnames");
            let mut seen_slots = BTreeSet::new();
            let mut used_reporters = BTreeSet::new();
            for (index, (kind, slot)) in kinds.zip(ids).enumerate() {
                if !seen_slots.insert(slot.clone()) || slot.is_empty() {
                    continue;
                }
                let opcode = if kind == 'b' {
                    "argument_reporter_boolean"
                } else {
                    "argument_reporter_string_number"
                };
                let input = self.blocks[&prototype].inputs.get(&slot);
                let existing = input
                    .into_iter()
                    .flat_map(|input| input.active.iter().chain(input.shadow.iter()))
                    .find(|id| {
                        !used_reporters.contains(*id)
                            && self
                                .blocks
                                .get(*id)
                                .is_some_and(|block| block.opcode == opcode)
                    })
                    .cloned();
                let reporter = if let Some(id) = existing {
                    id
                } else {
                    if self.blocks.len() >= MAX_INGEST_BLOCKS {
                        continue;
                    }
                    loop {
                        sequence += 1;
                        let id = format!("rustwarp-prototype-argument-{sequence}");
                        if let std::collections::btree_map::Entry::Vacant(entry) =
                            self.blocks.entry(id.clone())
                        {
                            entry.insert(Block {
                                opcode: opcode.into(),
                                ..Block::default()
                            });
                            break id;
                        }
                    }
                };
                used_reporters.insert(reporter.clone());
                let block = self.blocks.get_mut(&reporter).unwrap();
                block.shadow = true;
                if let Some(name) = names.get(index) {
                    block
                        .fields
                        .entry("VALUE".into())
                        .or_default()
                        .text
                        .clone_from(name);
                }
                let previous = self.blocks.get_mut(&prototype).unwrap().inputs.insert(
                    slot,
                    Input {
                        shadow: Some(reporter.clone()),
                        ..Input::default()
                    },
                );
                displaced |= previous.is_some_and(|input| {
                    input
                        .active
                        .into_iter()
                        .chain(input.shadow)
                        .any(|id| id != reporter)
                });
            }
        }
        if displaced {
            let reachable: BTreeSet<_> = self
                .roots
                .iter()
                .flat_map(|root| self.descendants(root))
                .map(str::to_owned)
                .collect();
            self.blocks.retain(|id, _| reachable.contains(id));
            self.comments.retain(|_, comment| {
                comment
                    .block
                    .as_ref()
                    .is_none_or(|id| reachable.contains(id))
            });
        }
    }

    /// Decode an `RWB1` payload, inserting at most `max_blocks` block records.
    ///
    /// The block array is the last section of the payload, so a later field cannot be read as
    /// another block: nothing follows the array. Every record is still parsed, including ones
    /// past `max_blocks`, because a record that cannot be parsed must reject the payload. An
    /// early stop would accept a truncated tail. Records past the cap are not inserted.
    /// [`Self::finish_ingest`] never sees them, so their count is added to
    /// [`IngestReport::dropped_blocks`] after that pass.
    fn decode_binary(data: &[u8], max_blocks: usize) -> Option<(Self, IngestReport)> {
        if data.len() > MAX_INGEST_BINARY_BYTES {
            return None;
        }
        const MAGIC: u32 = 0x5257_4231; // "RWB1"
        const NONE: u32 = u32::MAX;

        struct Reader<'a> {
            buf: &'a [u8],
            pos: usize,
        }
        impl<'a> Reader<'a> {
            fn remaining(&self) -> usize {
                self.buf.len().saturating_sub(self.pos)
            }
            fn u8(&mut self) -> Option<u8> {
                let v = *self.buf.get(self.pos)?;
                self.pos += 1;
                Some(v)
            }
            fn u16(&mut self) -> Option<u16> {
                let end = self.pos.checked_add(2)?;
                let s = self.buf.get(self.pos..end)?;
                self.pos = end;
                Some(u16::from_le_bytes([s[0], s[1]]))
            }
            fn u32(&mut self) -> Option<u32> {
                let end = self.pos.checked_add(4)?;
                let s = self.buf.get(self.pos..end)?;
                self.pos = end;
                Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            }
            fn f32(&mut self) -> Option<f32> {
                let v = f32::from_bits(self.u32()?);
                Some(if v.is_finite() { v } else { 0.0 })
            }
            fn str_raw(&mut self) -> Option<String> {
                let len = self.u32()? as usize;
                let end = self.pos.checked_add(len)?;
                let s = self.buf.get(self.pos..end)?;
                self.pos = end;
                Some(String::from_utf8_lossy(s).into_owned())
            }
        }

        const MAX_PREALLOC: usize = 65_536;
        /// Bound on `<mutation>` elements read from one payload so a hostile binary cannot spend
        /// unbounded time or memory building nested trees.
        const MAX_XML_ELEMENTS: usize = 16_384;

        /// Read one pre-order serialized `<mutation>` subtree without recursion.
        ///
        /// The encoder writes each node as `tag, attrs, text, child_count, children…`, so nesting is
        /// bounded by [`MAX_MUTATION_DEPTH`] and the total element count by [`MAX_XML_ELEMENTS`];
        /// a payload past either limit is rejected instead of building a tree that would overflow
        /// the stack when it is later dropped or serialized.
        fn read_xml(r: &mut Reader<'_>, strings: &[String]) -> Option<Xml> {
            let mut elements = 0usize;
            // `(node, children still to read)`
            let mut stack: Vec<(Xml, u16)> = Vec::new();
            loop {
                elements += 1;
                if elements > MAX_XML_ELEMENTS || stack.len() > MAX_MUTATION_DEPTH {
                    return None;
                }
                let tag = strings.get(r.u32()? as usize)?.clone();
                let attr_count = r.u16()? as usize;
                let mut attrs = BTreeMap::new();
                for _ in 0..attr_count.min(MAX_PREALLOC) {
                    let k = strings.get(r.u32()? as usize)?.clone();
                    let v = strings.get(r.u32()? as usize)?.clone();
                    attrs.insert(k, v);
                }
                let text = strings.get(r.u32()? as usize)?.clone();
                let child_count = r.u16()?;
                let node = Xml {
                    tag,
                    attrs,
                    children: Vec::with_capacity(
                        (child_count as usize)
                            .min(r.remaining() / 8)
                            .min(MAX_PREALLOC),
                    ),
                    text,
                };
                stack.push((node, child_count));
                // Close every finished node, then read the next pending sibling.
                loop {
                    let Some((_, remaining)) = stack.last_mut() else {
                        return None;
                    };
                    if *remaining > 0 {
                        *remaining -= 1;
                        break;
                    }
                    let (done, _) = stack.pop()?;
                    match stack.last_mut() {
                        Some((parent, _)) => parent.children.push(done),
                        None => return Some(done),
                    }
                }
            }
        }

        let mut r = Reader { buf: data, pos: 0 };
        if r.u32()? != MAGIC {
            return None;
        }
        let str_count = r.u32()? as usize;
        let mut strings = Vec::with_capacity(str_count.min(r.remaining() / 4).min(MAX_PREALLOC));
        for _ in 0..str_count {
            strings.push(r.str_raw()?);
        }
        let get_str = |idx: u32| -> Option<String> { strings.get(idx as usize).cloned() };
        let get_opt_str = |idx: u32| -> Option<Option<String>> {
            if idx == NONE {
                Some(None)
            } else {
                Some(Some(strings.get(idx as usize)?.clone()))
            }
        };

        let mut workspace = Self::default();

        let var_count = r.u32()? as usize;
        for _ in 0..var_count {
            let id = get_str(r.u32()?)?;
            let name = get_str(r.u32()?)?;
            let kind = get_str(r.u32()?)?;
            let flags = r.u8()?;
            workspace.variables.insert(
                id,
                Variable {
                    name,
                    kind,
                    local: (flags & 1) != 0,
                    cloud: (flags & 2) != 0,
                },
            );
        }

        let comment_count = r.u32()? as usize;
        for _ in 0..comment_count {
            let id = get_str(r.u32()?)?;
            let block = get_opt_str(r.u32()?)?;
            let text = get_str(r.u32()?)?;
            let x = r.f32()?;
            let y = r.f32()?;
            let w = r.f32()?;
            let h = r.f32()?;
            let minimized = r.u8()? != 0;
            workspace.comments.insert(
                id,
                Comment {
                    block,
                    text,
                    at: pos2(x, y),
                    size: egui::vec2(w, h),
                    minimized,
                },
            );
        }

        let root_count = r.u32()? as usize;
        workspace
            .roots
            .reserve(root_count.min(r.remaining() / 4).min(MAX_PREALLOC));
        for _ in 0..root_count {
            workspace.roots.push(get_str(r.u32()?)?);
        }

        let block_count = r.u32()? as usize;
        let mut skipped = 0usize;
        for index in 0..block_count {
            let id = get_str(r.u32()?)?;
            let opcode = get_str(r.u32()?)?;
            let x = r.f32()?;
            let y = r.f32()?;
            let flags = r.u8()?;
            let shadow = (flags & 1) != 0;
            let has_next = (flags & 2) != 0;
            let has_mutation = (flags & 4) != 0;
            let next = if has_next {
                Some(get_str(r.u32()?)?)
            } else {
                None
            };

            let field_count = r.u16()? as usize;
            let mut fields = BTreeMap::new();
            for _ in 0..field_count {
                let name = get_str(r.u32()?)?;
                let text = get_str(r.u32()?)?;
                let fid = get_opt_str(r.u32()?)?;
                let variable_type = get_opt_str(r.u32()?)?;
                fields.insert(
                    name,
                    Field {
                        text,
                        id: fid,
                        variable_type,
                    },
                );
            }

            let input_count = r.u16()? as usize;
            let mut inputs = BTreeMap::new();
            for _ in 0..input_count {
                let name = get_str(r.u32()?)?;
                let active = get_opt_str(r.u32()?)?;
                let shadow_id = get_opt_str(r.u32()?)?;
                let statement = r.u8()? != 0;
                inputs.insert(
                    name,
                    Input {
                        statement,
                        active,
                        shadow: shadow_id,
                    },
                );
            }

            let mutation = if has_mutation {
                Some(read_xml(&mut r, &strings)?)
            } else {
                None
            };

            if index < max_blocks {
                workspace.blocks.insert(
                    id,
                    Block {
                        opcode,
                        at: pos2(x, y),
                        shadow,
                        fields,
                        inputs,
                        next,
                        mutation,
                        attrs: BTreeMap::new(),
                    },
                );
            } else {
                skipped += 1;
            }
        }

        let mut seen_roots = BTreeSet::new();
        workspace
            .roots
            .retain(|id| workspace.blocks.contains_key(id) && seen_roots.insert(id.clone()));
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        // Records never inserted are invisible to `finish_ingest`, so count them here.
        report.dropped_blocks = report.dropped_blocks.saturating_add(skipped);
        Some((workspace, report))
    }

    pub fn add_root(&mut self, node: Node<'_, '_>) {
        let mut seen = BTreeSet::new();
        // Also cap per call so a single hostile root cannot allocate the whole node budget's worth
        // of blocks before `finish_ingest` gets a chance to trim it.
        let budget = MAX_INGEST_BLOCKS.saturating_sub(self.blocks.len());
        let ids: HashMap<_, _> = node
            .descendants()
            .filter(|n| n.has_tag_name("block") || n.has_tag_name("shadow"))
            .take(budget)
            .enumerate()
            .map(|(i, node)| {
                let mut id = node
                    .attribute("id")
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("@{}-{i}", self.roots.len()));
                while self.blocks.contains_key(&id) || !seen.insert(id.clone()) {
                    id.push('@');
                }
                (node.id(), id)
            })
            .collect();
        for node in node
            .descendants()
            .filter(|node| ids.contains_key(&node.id()))
        {
            let id = ids[&node.id()].clone();
            let mut block = Block {
                opcode: node.attribute("type").unwrap_or_default().to_owned(),
                at: pos2(number(node, "x", 0.0), number(node, "y", 0.0)),
                shadow: node.has_tag_name("shadow"),
                attrs: attributes(node),
                ..Block::default()
            };
            for key in ["x", "y", "id", "type"] {
                block.attrs.remove(key);
            }
            for c in node.children().filter(Node::is_element) {
                match c.tag_name().name() {
                    "field" => {
                        if let Some(name) = c.attribute("name") {
                            block.fields.insert(
                                name.to_owned(),
                                Field {
                                    text: c.text().unwrap_or_default().to_owned(),
                                    id: c.attribute("id").map(str::to_owned),
                                    variable_type: c.attribute("variabletype").map(str::to_owned),
                                },
                            );
                        }
                    }
                    "mutation" => block.mutation = Some(Xml::parse(c)),
                    "value" | "statement" => {
                        if let Some(name) = c.attribute("name") {
                            let child = |tag| {
                                c.children()
                                    .find(|n| n.has_tag_name(tag))
                                    .and_then(|n| ids.get(&n.id()))
                                    .cloned()
                            };
                            block.inputs.insert(
                                name.to_owned(),
                                Input {
                                    statement: c.has_tag_name("statement"),
                                    active: child("block"),
                                    shadow: child("shadow"),
                                },
                            );
                        }
                    }
                    "next" => block.next = c.children().find_map(|n| ids.get(&n.id())).cloned(),
                    "comment" => {
                        let comment_id = c
                            .attribute("id")
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("comment-{id}"));
                        self.comments
                            .insert(comment_id, parse_comment(c, Some(id.clone())));
                    }
                    _ => {}
                }
            }
            self.blocks.insert(id, block);
        }
        if let Some(root) = ids.get(&node.id()) {
            self.roots.push(root.clone());
        }
    }

    pub fn parents(&self) -> BTreeMap<&str, Socket> {
        let mut parents = BTreeMap::new();
        for (id, block) in &self.blocks {
            if let Some(next) = &block.next {
                parents.insert(next.as_str(), Socket::Next(id.clone()));
            }
            for (name, input) in &block.inputs {
                for child in input.active.iter().chain(input.shadow.iter()) {
                    parents.insert(child.as_str(), Socket::Input(id.clone(), name.clone()));
                }
            }
        }
        parents
    }

    pub fn descendants<'a>(&'a self, root: &'a str) -> BTreeSet<&'a str> {
        let mut ids = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if let Some(block) = self.blocks.get(id).filter(|_| ids.insert(id)) {
                pending.extend(block.children().map(String::as_str));
            }
        }
        ids
    }

    pub fn stack_tail<'a>(&'a self, root: &'a str) -> &'a str {
        let mut id = root;
        let mut visited = BTreeSet::new();
        visited.insert(id);
        while let Some(next) = self.blocks.get(id).and_then(|b| b.next.as_deref()) {
            if !visited.insert(next) {
                break;
            }
            id = next;
        }
        id
    }

    /// Zero-allocation single-block parent lookup (avoids building a full workspace parent map).
    pub fn parent_of(&self, target: &str) -> Option<Socket> {
        for (parent, block) in &self.blocks {
            if block.next.as_deref() == Some(target) {
                return Some(Socket::Next(parent.clone()));
            }
            for (name, input) in &block.inputs {
                if input.active.as_deref() == Some(target)
                    || input.shadow.as_deref() == Some(target)
                {
                    return Some(Socket::Input(parent.clone(), name.clone()));
                }
            }
        }
        None
    }

    /// Extract a minimal workspace containing only the single script rooted at `root`
    /// plus variable metadata (used for O(1) drag snap previews).
    pub fn single_script(&self, root: &str) -> Self {
        let ids = self.descendants(root);
        let mut ws = Self {
            variables: self.variables.clone(),
            ..Self::default()
        };
        if self.blocks.contains_key(root) {
            ws.roots.push(root.to_owned());
        }
        for id in ids {
            if let Some(block) = self.blocks.get(id) {
                ws.blocks.insert(id.to_owned(), block.clone());
            }
        }
        ws
    }

    pub fn duplicate_source(&self, root: &str) -> Self {
        let mut source = self.single_script(root);
        // The context-menu duplicate clones block XML, which omits empty comment text.
        // scratch-blocks core/scratch_blocks_utils.js:184–197, core/xml.js:194–196,276–281,
        // core/block_svg.js:916–922 (trailing whitespace is trimmed).
        source.comments.extend(
            self.comments
                .iter()
                .filter(|(_, comment)| {
                    comment
                        .block
                        .as_ref()
                        .is_some_and(|id| source.blocks.contains_key(id))
                        && !comment.text.trim_end().is_empty()
                })
                .map(|(id, comment)| (id.clone(), comment.clone())),
        );
        source
    }

    pub fn delete_count(&self, id: &str, heal: bool) -> usize {
        let Some(root) = self.blocks.get(id) else {
            return 0;
        };
        let mut deleted = self.descendants(id);
        if heal && let Some(next) = root.next.as_deref() {
            let kept = self.descendants(next);
            deleted.retain(|block_id| !kept.contains(block_id));
        }
        deleted
            .into_iter()
            .filter(|block_id| self.blocks.get(*block_id).is_some_and(|b| !b.shadow))
            .count()
    }

    /// Remove `id` from whatever slot holds it and make it a root at `at`.
    ///
    /// The slot has to match the edge `parent_of` reported: an input has two (`active` for the
    /// block the user dragged in, `shadow` for the default it replaced), and clearing the wrong
    /// one leaves `id` attached to its parent *and* listed in `roots`, which is exactly the
    /// "block in two places" state the forest invariant forbids.
    pub fn detach(&mut self, id: &str, at: Pos2) {
        let parent = self.parent_of(id);
        if let Some(socket) = parent
            && let Some(old_parent) = self.blocks.get_mut(socket.parent())
        {
            match socket {
                Socket::Next(_) => old_parent.next = None,
                Socket::Input(_, name) => {
                    if let Some(input) = old_parent.inputs.get_mut(&name) {
                        if input.active.as_deref() == Some(id) {
                            input.active = None;
                        } else if input.shadow.as_deref() == Some(id) {
                            input.shadow = None;
                        }
                    }
                }
            }
        }
        if let Some(block) = self.blocks.get_mut(id) {
            block.at = at;
            if !self.roots.iter().any(|root| root == id) {
                self.roots.push(id.to_owned());
            }
        }
    }

    pub fn connect(&mut self, id: &str, socket: &Socket, statement: bool, at: Pos2) -> Option<Id> {
        if id == socket.parent()
            || !self.blocks.contains_key(socket.parent())
            || !self.blocks.contains_key(id)
            || self.descendants(id).contains(socket.parent().as_str())
        {
            return None;
        }

        self.detach(id, at);
        let parent = self.blocks.get_mut(socket.parent())?;
        let replaced = match socket {
            Socket::Next(_) => parent.next.replace(id.to_owned()),
            Socket::Input(_, name) => {
                let input = parent.inputs.entry(name.clone()).or_default();
                input.statement = statement;
                input.active.replace(id.to_owned())
            }
        };
        self.roots.retain(|root| root != id);
        if let Some(block) = self.blocks.get_mut(id) {
            block.at = Pos2::ZERO;
        }
        if let Some(replaced) = &replaced {
            if !self.roots.iter().any(|root| root == replaced) {
                self.roots.push(replaced.clone());
            }
            if let Some(block) = self.blocks.get_mut(replaced) {
                block.at = at + egui::vec2(48.0, 48.0);
            }
        }
        replaced
    }

    pub fn remove_tree(&mut self, id: &str) {
        let ids: BTreeSet<_> = self
            .descendants(id)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.detach(id, Pos2::ZERO);
        self.roots.retain(|root| root != id);
        self.blocks.retain(|id, _| !ids.contains(id));
        self.comments
            .retain(|_, c| c.block.as_ref().is_none_or(|id| !ids.contains(id)));
    }

    pub fn import(
        &mut self,
        source: &Self,
        root: &str,
        at: Pos2,
        include_next: bool,
        mut key: impl FnMut() -> Id,
    ) -> Option<Id> {
        let first = source.blocks.get(root)?;
        let mut ids = source.descendants(root);
        if !include_next && let Some(next) = &first.next {
            for id in source.descendants(next) {
                ids.remove(id);
            }
        }
        let mapping: BTreeMap<_, _> = ids.into_iter().map(|id| (id, key())).collect();
        for (&id, new_id) in &mapping {
            let Some(orig) = source.blocks.get(id) else {
                continue;
            };
            let mut block = orig.clone();
            block.next = block
                .next
                .as_deref()
                .and_then(|id| mapping.get(id))
                .cloned();
            for input in block.inputs.values_mut() {
                input.active = input
                    .active
                    .as_deref()
                    .and_then(|id| mapping.get(id))
                    .cloned();
                input.shadow = input
                    .shadow
                    .as_deref()
                    .and_then(|id| mapping.get(id))
                    .cloned();
            }
            self.blocks.insert(new_id.clone(), block);
        }
        for comment in source.comments.values() {
            if let Some(id) = comment.block.as_deref().and_then(|id| mapping.get(id)) {
                let mut comment = comment.clone();
                comment.block = Some(id.clone());
                comment.at += at - first.at;
                self.comments.insert(key(), comment);
            }
        }
        let root = mapping.get(root)?.clone();
        let block = self.blocks.get_mut(&root)?;
        block.at = at;
        block.shadow = false;
        self.roots.push(root.clone());
        Some(root)
    }

    pub fn block_xml(&self, root: &str, include: impl Fn(&str) -> bool) -> (String, Vec<String>) {
        enum Item<'a> {
            Block(&'a str, bool),
            Open(&'a str, Option<&'a str>),
            Close(&'a str),
        }
        let mut out = String::new();
        let mut ids = Vec::new();
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        let mut stack = vec![Item::Block(root, true)];
        while let Some(item) = stack.pop() {
            match item {
                Item::Open(tag, name) => {
                    let _ = write!(out, "<{tag}");
                    if let Some(name) = name {
                        attr(&mut out, "name", name);
                    }
                    out.push('>');
                }
                Item::Close(tag) => {
                    let _ = write!(out, "</{tag}>");
                }
                Item::Block(id, top) => {
                    if !visited.insert(id) {
                        continue;
                    }
                    let Some(block) = self.blocks.get(id).filter(|_| include(id)) else {
                        continue;
                    };
                    let tag = if block.shadow { "shadow" } else { "block" };
                    ids.push(id.to_owned());
                    let _ = write!(out, "<{tag}");
                    attr(&mut out, "id", id);
                    attr(&mut out, "type", &block.opcode);
                    if top {
                        attr(&mut out, "x", &rounded(block.at.x).to_string());
                        attr(&mut out, "y", &rounded(block.at.y).to_string());
                    }
                    for (key, value) in &block.attrs {
                        attr(&mut out, key, value);
                    }
                    out.push('>');
                    if let Some(mutation) = &block.mutation {
                        mutation.write(&mut out);
                    }
                    for (name, field) in &block.fields {
                        out.push_str("<field");
                        attr(&mut out, "name", name);
                        if let Some(id) = &field.id {
                            attr(&mut out, "id", id);
                        }
                        if let Some(kind) = &field.variable_type {
                            attr(&mut out, "variabletype", kind);
                        }
                        out.push('>');
                        escape(&mut out, &field.text);
                        out.push_str("</field>");
                    }
                    stack.push(Item::Close(tag));
                    if let Some(next) = block.next.as_deref().filter(|id| include(id)) {
                        stack.extend([
                            Item::Close("next"),
                            Item::Block(next, false),
                            Item::Open("next", None),
                        ]);
                    }
                    for (name, input) in block.inputs.iter().rev() {
                        let active = input.active.as_deref().filter(|id| include(id));
                        let shadow = input.shadow.as_deref().filter(|id| include(id));
                        if active.is_none() && shadow.is_none() {
                            continue;
                        }
                        let tag = if input.statement {
                            "statement"
                        } else {
                            "value"
                        };
                        stack.push(Item::Close(tag));
                        if let Some(id) = active {
                            stack.push(Item::Block(id, false));
                        }
                        if let Some(id) = shadow {
                            stack.push(Item::Block(id, false));
                        }
                        stack.push(Item::Open(tag, Some(name)));
                    }
                }
            }
        }
        (out, ids)
    }
}

#[inline]
#[doc(hidden)]
pub fn is_valid_xml_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

pub fn escape(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ if is_valid_xml_char(ch) => out.push(ch),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcPart {
    Label(String),
    Arg(char),
}

/// Parse a Scratch procedure `proccode` while honoring escaped `\%s`, `\%b`, `\%n`.
pub fn parse_proccode(proccode: &str) -> Vec<ProcPart> {
    let mut parts = Vec::new();
    let mut label = String::new();
    let bytes = proccode.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 2 < bytes.len() && bytes[i + 1] == b'%' {
            let next = bytes[i + 2];
            if matches!(next, b's' | b'b' | b'n') {
                label.push('%');
                label.push(next as char);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'%' && i + 1 < bytes.len() && matches!(bytes[i + 1], b's' | b'b' | b'n') {
            if !label.trim().is_empty() {
                parts.push(ProcPart::Label(label.trim().to_owned()));
            }
            label.clear();
            parts.push(ProcPart::Arg(bytes[i + 1] as char));
            i += 2;
            continue;
        }
        let ch = proccode[i..].chars().next().unwrap();
        label.push(ch);
        i += ch.len_utf8();
    }
    if !label.trim().is_empty() {
        parts.push(ProcPart::Label(label.trim().to_owned()));
    }
    parts
}

/// Escape literal `%s` / `%b` / `%n` inside a procedure label segment.
pub fn escape_proccode_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let bytes = label.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() && matches!(bytes[i + 1], b's' | b'b' | b'n') {
            out.push('\\');
            out.push('%');
            out.push(bytes[i + 1] as char);
            i += 2;
        } else {
            let ch = label[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn attr(out: &mut String, key: &str, value: &str) {
    let _ = write!(out, " {key}=\"");
    escape(out, value);
    out.push('"');
}

fn rounded(value: f32) -> i64 {
    (value + 0.5).floor() as i64
}

fn coordinates(at: Pos2) -> String {
    format!("{},{}", rounded(at.x), rounded(at.y))
}

pub(crate) fn changes(before: &Workspace, after: &Workspace) -> Vec<Value> {
    let mut events = Vec::new();
    let old_parents = before.parents();
    let new_parents = after.parents();
    for (id, var) in &after.variables {
        if let Some(old) = before.variables.get(id) {
            if old.name != var.name {
                events.push(
                    json!({"type":"var_rename","varId":id,"oldName":old.name,"newName":var.name}),
                );
            }
        } else {
            events.push(json!({"type":"var_create","varId":id,"varType":var.kind,"varName":var.name,"isLocal":var.local,"isCloud":var.cloud}));
        }
    }
    for (id, block) in &before.blocks {
        let parent = old_parents.get(id.as_str());
        let Some(new) = after.blocks.get(id) else {
            if let Some(parent) = parent.filter(|p| after.blocks.contains_key(p.parent())) {
                let mut event = json!({"type":"move","blockId":id});
                parent.event(&mut event, "oldParentId", "oldInputName");
                events.push(event);
            }
            continue;
        };
        if let Some(parent) = parent.filter(|p| Some(*p) != new_parents.get(id.as_str())) {
            let mut event = json!({"type":"move","blockId":id,"newCoordinate":coordinates(new.at)});
            parent.event(&mut event, "oldParentId", "oldInputName");
            events.push(event);
        } else if parent.is_none() && !new_parents.contains_key(id.as_str()) && new.at != block.at {
            events.push(json!({"type":"move","blockId":id,"newCoordinate":coordinates(new.at)}));
        }
    }
    for (id, comment) in &before.comments {
        if !after.comments.contains_key(id) {
            events.push(json!({"type":"comment_delete","commentId":id,"blockId":comment.block,"text":comment.text,
                "xy":{"x":comment.at.x,"y":comment.at.y},"width":comment.size.x,"height":comment.size.y,"minimized":comment.minimized}));
        }
    }
    for id in before
        .blocks
        .keys()
        .filter(|id| !after.blocks.contains_key(*id))
    {
        if old_parents
            .get(id.as_str())
            .is_none_or(|p| after.blocks.contains_key(p.parent()))
        {
            let (_, ids) = before.block_xml(id, |id| !after.blocks.contains_key(id));
            events.push(json!({"type":"delete","blockId":id,"ids":ids}));
        }
    }
    for id in after
        .blocks
        .keys()
        .filter(|id| !before.blocks.contains_key(*id))
    {
        if new_parents
            .get(id.as_str())
            .is_none_or(|p| before.blocks.contains_key(p.parent()))
        {
            let (xml, ids) = after.block_xml(id, |id| !before.blocks.contains_key(id));
            events.push(json!({"type":"create","blockId":id,"ids":ids,"xml":xml}));
        }
    }
    for (id, parent) in &new_parents {
        if old_parents.get(id) == Some(parent) {
            continue;
        }
        if before.blocks.contains_key(*id) || before.blocks.contains_key(parent.parent()) {
            let mut event = json!({"type":"move","blockId":id});
            parent.event(&mut event, "newParentId", "newInputName");
            events.push(event);
        }
    }
    // Scratch VM clears the old port's active block on detach. Re-attach the
    // preserved shadow when the input becomes empty so it still runs its default.
    for (parent_id, block) in &after.blocks {
        let Some(old) = before.blocks.get(parent_id) else {
            continue;
        };
        for (name, input) in &block.inputs {
            let Some(shadow) = &input.shadow else {
                continue;
            };
            if input.active.is_none()
                && old
                    .inputs
                    .get(name)
                    .is_some_and(|old| old.active.is_some() && old.shadow.as_ref() == Some(shadow))
            {
                events.push(json!({"type":"move","blockId":shadow,"newParentId":parent_id,"newInputName":name}));
            }
        }
    }
    for (id, new) in &after.blocks {
        let Some(old) = before.blocks.get(id) else {
            continue;
        };
        if old.mutation != new.mutation {
            events.push(json!({"type":"change","blockId":id,"element":"mutation",
                "oldValue":old.mutation.as_ref().map(Xml::to_xml),"newValue":new.mutation.as_ref().map(Xml::to_xml)}));
        }
        for (name, field) in &new.fields {
            let old_value = old
                .fields
                .get(name)
                .map(|f| f.id.as_ref().unwrap_or(&f.text));
            if old_value != Some(field.id.as_ref().unwrap_or(&field.text)) {
                events.push(
                    json!({"type":"change","blockId":id,"element":"field","name":name,
                    "oldValue":old_value,
                    "newValue":field.id.as_ref().unwrap_or(&field.text)}),
                );
            }
        }
    }
    for (id, comment) in &after.comments {
        if let Some(old) = before.comments.get(id) {
            if comment.at != old.at {
                events.push(json!({"type":"comment_move","commentId":id,"blockId":comment.block,
                    "oldCoordinate_":{"x":old.at.x,"y":old.at.y},"newCoordinate_":{"x":comment.at.x,"y":comment.at.y}}));
            }
            if (comment.size, comment.minimized, &comment.text)
                != (old.size, old.minimized, &old.text)
            {
                events.push(json!({"type":"comment_change","commentId":id,"blockId":comment.block,
                    "newContents_":{"width":comment.size.x,"height":comment.size.y,"minimized":comment.minimized,"text":comment.text}}));
            }
        } else {
            events.push(json!({"type":"comment_create","commentId":id,"blockId":comment.block,"text":comment.text,
                "xy":{"x":comment.at.x,"y":comment.at.y},"width":comment.size.x,"height":comment.size.y,"minimized":comment.minimized}));
        }
    }
    for (id, var) in &before.variables {
        if !after.variables.contains_key(id) {
            events.push(json!({"type":"var_delete","varId":id,"varType":var.kind,"varName":var.name,"isLocal":var.local,"isCloud":var.cloud}));
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_omits_blank_comments_and_keeps_written_comments_on_their_blocks() {
        let original = Workspace::parse(
            r#"<xml>
            <block type="event_whenflagclicked" id="hat"><comment id="blank"></comment>
                <next><block type="motion_movesteps" id="move"><comment id="written">Walk</comment>
                    <next><block type="motion_turnright" id="turn"><comment id="space">   </comment></block></next>
                </block></next>
            </block>
            <comment id="loose">Independent note</comment>
            </xml>"#,
        )
        .unwrap();
        let source = original.duplicate_source("hat");
        let mut destination = original.clone();
        let mut keys = ["hat-copy", "move-copy", "turn-copy", "note-copy"].into_iter();
        let root = destination
            .import(&source, "hat", Pos2::ZERO, true, || {
                keys.next().unwrap().to_owned()
            })
            .unwrap();

        assert_eq!(destination.blocks[&root].next.as_deref(), Some("move-copy"));
        assert_eq!(
            destination.blocks["move-copy"].next.as_deref(),
            Some("turn-copy")
        );
        assert_eq!(
            destination.comments["note-copy"].block.as_deref(),
            Some("move-copy")
        );
        assert_eq!(destination.comments["note-copy"].text, "Walk");
        let mut expected = original.comments;
        expected.insert(
            "note-copy".into(),
            destination.comments["note-copy"].clone(),
        );
        assert_eq!(destination.comments, expected);
    }

    #[test]
    fn carries_project_xml_fields_shadows_mutations_and_comments() {
        let workspace = Workspace::parse(r#"<xml xmlns="http://www.w3.org/1999/xhtml">
            <variables><variable type="list" id="v" islocal="true">a &amp; b</variable></variables>
            <comment id="c" x="12" y="8" w="200" h="100">hello &lt;world&gt;</comment>
            <block type="motion_movesteps" id="id with &quot;quotes&quot;" x="40" y="-20">
                <mutation test="&amp;&quot;">&lt;x&gt;</mutation>
                <value name="STEPS">
                    <shadow type="math_number" id="s"><field name="NUM">10</field></shadow>
                    <block type="data_listcontents" id="r"><field name="LIST" id="v" variabletype="list">a &amp; b</field></block>
                </value>
            </block>
        </xml>"#).unwrap();
        assert!(workspace.variables["v"].local);
        assert_eq!(workspace.comments["c"].text, "hello <world>");
        let id = &workspace.roots[0];
        assert_eq!(workspace.blocks[id].at, pos2(40.0, -20.0));
        let (xml, ids) = workspace.block_xml(id, |_| true);
        assert_eq!(ids, [id.as_str(), "s", "r"]);
        let round_trip = Workspace::parse(&format!("<xml>{xml}</xml>")).unwrap();
        assert_eq!(workspace.blocks, round_trip.blocks);
    }

    #[test]
    fn removing_an_attached_reporter_disconnects_it_and_reveals_its_shadow_in_the_vm() {
        let before = Workspace::parse(
            r#"<xml>
            <block type="motion_movesteps" id="parent"><value name="STEPS">
                <shadow type="math_number" id="shadow"/><block type="operator_add" id="reporter"/>
            </value></block></xml>"#,
        )
        .unwrap();
        let mut after = before.clone();
        after.remove_tree("reporter");
        let events = changes(&before, &after);
        assert_eq!(
            events[0],
            json!({"type":"move","blockId":"reporter","oldParentId":"parent","oldInputName":"STEPS"})
        );
        assert_eq!(events[1]["type"], "delete");
        assert_eq!(
            events[2],
            json!({"type":"move","blockId":"shadow","newParentId":"parent","newInputName":"STEPS"})
        );
    }

    /// A linear `next` chain, where every `<block>` owns its own `<next>` element.
    ///
    /// The length is kept well inside what `roxmltree` can parse on a 2 MiB test-thread stack
    /// (it recurses on element depth); the graph-repair behaviour under test does not depend on
    /// the chain being thousands long.
    fn chain(blocks: usize) -> String {
        let mut xml = String::from("<xml><block id=\"b0\" type=\"event_whenflagclicked\"><next>");
        for index in 1..blocks {
            xml.push_str(&format!(
                "<block id=\"b{index}\" type=\"motion_movesteps\"><next>"
            ));
        }
        for _ in 1..=blocks {
            xml.push_str("</next></block>");
        }
        xml.push_str("</xml>");
        xml
    }

    #[test]
    fn linear_next_chain_is_ingested_without_dropping_blocks() {
        let (workspace, report) = Workspace::parse_reported(&chain(120)).expect("chain parses");
        assert_eq!(workspace.blocks.len(), 120);
        assert_eq!(workspace.roots.len(), 1);
        assert!(
            report.is_clean(),
            "clean chain must not be repaired: {report:?}"
        );
        // `next` continues a stack rather than nesting expressions.
        assert_eq!(report.max_depth, 0);
    }

    #[test]
    fn duplicate_ids_in_a_nested_chain_do_not_form_a_loop() {
        // XML cannot express a graph cycle (every `<block>` node is distinct), only duplicate ids.
        // The parser must rename the duplicates rather than letting them alias into a loop.
        let xml = r#"<xml>
            <block id="b0" type="event_whenflagclicked"><next>
                <block id="b1" type="motion_movesteps"><next>
                    <block id="b0" type="motion_turnright"/>
                </next></block>
            </next></block>
        </xml>"#;
        let (workspace, report) = Workspace::parse_reported(xml).expect("duplicate chain parses");
        assert_eq!(workspace.blocks.len(), 3);
        assert_eq!(report.cycles, 0);
        let mut seen = BTreeSet::new();
        let mut next = workspace.roots.first().cloned();
        while let Some(id) = next {
            assert!(seen.insert(id.clone()), "walk revisited {id}");
            next = workspace
                .blocks
                .get(&id)
                .and_then(|block| block.next.clone());
        }
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn a_shared_child_is_unlinked_to_keep_the_graph_a_forest() {
        // XML cannot express sharing (a repeated `id` is renamed, see the duplicate-id test above),
        // so the invariant is exercised on a hand-built graph: `a` and `c` both claim `b`.
        let mut workspace = Workspace::default();
        for (id, next) in [("a", "b"), ("b", ""), ("c", "b")] {
            workspace.blocks.insert(
                id.to_owned(),
                Block {
                    opcode: "motion_movesteps".into(),
                    next: (!next.is_empty()).then(|| next.to_owned()),
                    ..Block::default()
                },
            );
        }
        workspace.roots.push("a".into());
        workspace.roots.push("c".into());

        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        assert_eq!(workspace.blocks.len(), 3);
        assert!(
            report.shared >= 1,
            "shared child must be reported: {report:?}"
        );
        // Exactly one parent may own `b`, so every later traversal is a forest walk.
        let owners = workspace
            .blocks
            .values()
            .filter(|block| block.next.as_deref() == Some("b"))
            .count();
        assert_eq!(owners, 1);
    }

    #[test]
    fn duplicate_ids_are_renamed_so_each_block_keeps_one_parent() {
        // A repeated `id` must not alias two blocks into one: the second copy is renamed, so both
        // stacks survive with their own child.
        let xml = r#"<xml>
            <block id="a" type="event_whenflagclicked"><next>
                <block id="b" type="motion_movesteps"/>
            </next></block>
            <block id="c" type="event_whenkeypressed"><next>
                <block id="b" type="motion_movesteps"/>
            </next></block>
        </xml>"#;
        let (workspace, report) = Workspace::parse_reported(xml).expect("shared xml parses");
        assert_eq!(workspace.blocks.len(), 4, "both copies of `b` are kept");
        assert!(report.cycles == 0 && report.shared == 0);
        let b_owners = workspace
            .blocks
            .values()
            .filter(|block| {
                block
                    .next
                    .as_deref()
                    .is_some_and(|next| next.starts_with('b'))
            })
            .count();
        assert_eq!(b_owners, 2, "each stack keeps its own renamed child");
    }

    #[test]
    fn deeply_nested_expression_payload_is_bounded() {
        // Built as a graph rather than XML: the nesting cap is a graph property, and reaching it
        // through the XML reader would first hit that reader's own depth limit.
        let mut workspace = Workspace::default();
        workspace.roots.push("e0".into());
        let depth_cap = MAX_INPUT_DEPTH;
        for index in 0..=depth_cap + 40 {
            let child = format!("e{}", index + 1);
            let mut inputs = BTreeMap::new();
            inputs.insert(
                "INPUT".to_owned(),
                Input {
                    statement: false,
                    active: Some(child),
                    shadow: None,
                },
            );
            workspace.blocks.insert(
                format!("e{index}"),
                Block {
                    opcode: "operator_not".into(),
                    inputs,
                    ..Block::default()
                },
            );
        }

        let started = std::time::Instant::now();
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "bounded ingest took {elapsed:?}"
        );
        assert!(report.deep_inputs > 0, "nesting must be capped: {report:?}");
        assert!(
            report.max_depth <= MAX_INPUT_DEPTH,
            "kept depth {} exceeds the cap",
            report.max_depth
        );
        // Everything kept hangs off the single root; nothing was promoted to an overlapping root.
        assert_eq!(workspace.roots, vec!["e0".to_string()]);
        assert_eq!(workspace.descendants("e0").len(), workspace.blocks.len());
        assert_eq!(workspace.blocks.len(), MAX_INPUT_DEPTH + 1);
    }

    #[test]
    fn dangling_and_cyclic_edges_are_cut_by_finish_ingest() {
        // XML cannot reference a block that is not in the payload, but the binary host payload and
        // in-editor edits can, so `finish_ingest` is exercised directly on a hand-built graph.
        let mut workspace = Workspace::default();
        workspace.blocks.insert(
            "a".into(),
            Block {
                opcode: "event_whenflagclicked".into(),
                next: Some("b".into()),
                ..Block::default()
            },
        );
        workspace.blocks.insert(
            "b".into(),
            Block {
                opcode: "motion_movesteps".into(),
                next: Some("gone".into()),
                ..Block::default()
            },
        );
        workspace.roots.push("a".into());
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);

        assert_eq!(workspace.blocks.len(), 2);
        assert_eq!(report.dangling, 1);
        assert_eq!(workspace.blocks["b"].next, None);

        // Now a genuine cycle: b points back at a.
        let mut workspace = Workspace::default();
        workspace.blocks.insert(
            "a".into(),
            Block {
                opcode: "event_whenflagclicked".into(),
                next: Some("b".into()),
                ..Block::default()
            },
        );
        workspace.blocks.insert(
            "b".into(),
            Block {
                opcode: "motion_movesteps".into(),
                next: Some("a".into()),
                ..Block::default()
            },
        );
        workspace.roots.push("a".into());
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        assert_eq!(report.cycles, 1);
        let mut walked = 0usize;
        let mut next = Some("a".to_string());
        let mut visited = BTreeSet::new();
        while let Some(id) = next {
            assert!(visited.insert(id.clone()), "cycle survived");
            walked += 1;
            next = workspace
                .blocks
                .get(&id)
                .and_then(|block| block.next.clone());
        }
        assert_eq!(walked, 2);
    }

    #[test]
    fn report_notice_is_silent_for_clean_workspaces() {
        let (_, report) = Workspace::parse_reported(&chain(50)).expect("chain parses");
        assert_eq!(report.notice(), None);
    }

    #[test]
    fn mutation_subtrees_are_depth_limited() {
        // Build a deeper-than-allowed mutation tree directly; `to_xml` is what must stay bounded.
        let mut nested = Xml::new("a");
        for _ in 0..(3 * MAX_MUTATION_DEPTH) {
            let mut parent = Xml::new("a");
            parent.children.push(nested);
            nested = parent;
        }
        let mut block = Block {
            opcode: "procedures_call".into(),
            ..Block::default()
        };
        block.mutation = Some(nested);
        let mut workspace = Workspace::default();
        workspace.roots.push("m".into());
        workspace.blocks.insert("m".into(), block);

        // Ingestion does not rewrite mutation trees, so the guarantee under test is that parsing
        // and re-serializing one never recurses: `Xml::parse` and `Xml::write` both iterate.
        let mutation = workspace.blocks["m"]
            .mutation
            .as_ref()
            .expect("mutation kept");
        let xml = mutation.to_xml();
        assert!(xml.starts_with("<a>"));
        assert!(xml.ends_with("</a>"));
    }

    #[test]
    fn binary_payload_with_a_cycle_is_repaired() {
        // Hand-build a two-block RWB1 payload where both blocks point at each other.
        let mut strings: Vec<String> = Vec::new();
        let mut intern = |value: &str| -> u32 {
            if let Some(index) = strings.iter().position(|s| s == value) {
                return index as u32;
            }
            strings.push(value.to_owned());
            (strings.len() - 1) as u32
        };
        let b0 = intern("b0");
        let b1 = intern("b1");
        let opcode0 = intern("event_whenflagclicked");
        let opcode1 = intern("motion_movesteps");

        let mut body = Vec::new();
        let mut u32le = |body: &mut Vec<u8>, value: u32| {
            body.extend_from_slice(&value.to_le_bytes());
        };
        // Variables, comments, roots.
        u32le(&mut body, 0);
        u32le(&mut body, 0);
        u32le(&mut body, 1);
        u32le(&mut body, b0);
        // Blocks.
        u32le(&mut body, 2);
        for (id, opcode, next) in [(b0, opcode0, b1), (b1, opcode1, b0)] {
            u32le(&mut body, id);
            u32le(&mut body, opcode);
            body.extend_from_slice(&0f32.to_le_bytes());
            body.extend_from_slice(&0f32.to_le_bytes());
            body.push(0b10); // has_next, not shadow, no mutation
            u32le(&mut body, next);
            body.extend_from_slice(&0u16.to_le_bytes()); // fields
            body.extend_from_slice(&0u16.to_le_bytes()); // inputs
        }

        let mut payload = Vec::new();
        payload.extend_from_slice(&0x5257_4231u32.to_le_bytes());
        payload.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        for string in &strings {
            payload.extend_from_slice(&(string.len() as u32).to_le_bytes());
            payload.extend_from_slice(string.as_bytes());
        }
        payload.extend_from_slice(&body);

        let (workspace, report) =
            Workspace::from_binary_reported(&payload).expect("cycle payload decodes");
        assert_eq!(workspace.blocks.len(), 2);
        assert_eq!(report.cycles, 1, "the repair must survive on the report");
        assert!(
            report.notice().is_some(),
            "a repaired binary load must notify"
        );
        let mut seen = BTreeSet::new();
        let mut next = workspace.roots.first().cloned();
        while let Some(id) = next {
            assert!(seen.insert(id.clone()), "binary cycle survived");
            next = workspace
                .blocks
                .get(&id)
                .and_then(|block| block.next.clone());
        }
    }

    /// `depth` is the nesting of the innermost block. `n0` is depth 0 and contains `n1`.
    fn nested_input_chain(opcode: &str, input: &str, statement: bool, depth: usize) -> Workspace {
        let mut workspace = Workspace::default();
        workspace.roots.push("n0".into());
        for index in 0..=depth {
            let mut inputs = BTreeMap::new();
            if index < depth {
                inputs.insert(
                    input.to_owned(),
                    Input {
                        statement,
                        active: Some(format!("n{}", index + 1)),
                        shadow: None,
                    },
                );
            }
            workspace.blocks.insert(
                format!("n{index}"),
                Block {
                    opcode: opcode.to_owned(),
                    inputs,
                    ..Block::default()
                },
            );
        }
        workspace
    }

    #[test]
    fn editor_block_cap_stays_below_the_project_guard() {
        // `web/project-guard.js` `maxTargetBlocks` stays 250_000 so the runtime can open the
        // project. This view keeps 50_000 and reports the rest. Depth still matches the guard.
        assert_eq!(MAX_INGEST_BLOCKS, 50_000);
        assert_eq!(MAX_INPUT_DEPTH, 500);
        assert!(60_000 > MAX_INGEST_BLOCKS);
        assert!(60_000 < 250_000);
    }

    #[test]
    fn five_hundred_one_nested_control_forever_is_capped_and_reported() {
        let mut workspace = nested_input_chain("control_forever", "SUBSTACK", true, 501);
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        assert!(report.deep_inputs > 0, "{report:?}");
        assert_eq!(report.max_depth, MAX_INPUT_DEPTH);
        assert!(workspace.blocks.contains_key("n500"));
        assert!(!workspace.blocks.contains_key("n501"));
        assert_eq!(workspace.blocks.len(), MAX_INPUT_DEPTH + 1);
        assert_eq!(workspace.roots, vec!["n0".to_string()]);
        let notice = report
            .notice()
            .expect("nesting past the cap must be announced");
        assert!(notice.contains("depth 500"), "{notice}");
    }

    #[test]
    fn over_depth_child_reachable_via_substack_and_next_is_removed_from_both() {
        // The leaf sits at depth MAX_INPUT_DEPTH. Its `SUBSTACK` would place `extra` one past
        // the cap; its `next` would place the same child at a legal depth. Dropping `extra`
        // has to clear both edges. Keeping it on `next` used to leave the `SUBSTACK` too,
        // because cleanup retains every edge owned by this block.
        let mut workspace =
            nested_input_chain("control_forever", "SUBSTACK", true, MAX_INPUT_DEPTH);
        let leaf = format!("n{MAX_INPUT_DEPTH}");
        workspace
            .blocks
            .get_mut(&leaf)
            .expect("leaf")
            .inputs
            .insert(
                "SUBSTACK".into(),
                Input {
                    statement: true,
                    active: Some("extra".into()),
                    shadow: None,
                },
            );
        workspace.blocks.get_mut(&leaf).expect("leaf").next = Some("extra".into());
        workspace.blocks.insert(
            "extra".into(),
            Block {
                opcode: "motion_movesteps".into(),
                next: Some("tail".into()),
                ..Block::default()
            },
        );
        workspace.blocks.insert(
            "tail".into(),
            Block {
                opcode: "motion_movesteps".into(),
                ..Block::default()
            },
        );

        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        assert!(
            report.deep_inputs >= 2,
            "child and its tail are dropped: {report:?}"
        );
        assert!(!workspace.blocks.contains_key("extra"));
        assert!(!workspace.blocks.contains_key("tail"));
        assert_eq!(workspace.blocks[&leaf].next, None);
        assert_eq!(
            workspace.blocks[&leaf]
                .inputs
                .get("SUBSTACK")
                .and_then(|input| input.active.as_deref()),
            None
        );
        for block in workspace.blocks.values() {
            assert_ne!(block.next.as_deref(), Some("extra"));
            assert_ne!(block.next.as_deref(), Some("tail"));
            for input in block.inputs.values() {
                assert_ne!(input.active.as_deref(), Some("extra"));
                assert_ne!(input.shadow.as_deref(), Some("extra"));
            }
        }
        assert!(report.notice().is_some());
    }

    #[test]
    fn over_depth_back_link_and_shared_child_count_only_blocks_removed() {
        // `over` is one past the cap. It points back at ancestor `n0` and at `kept`, which is
        // already a root, plus an exclusive tail `gone` that also links back at `n0`. Cleanup
        // keeps `n0` and `kept` through those owners. The drop count is only `over` and `gone`.
        let mut workspace = nested_input_chain("operator_add", "NUM1", false, MAX_INPUT_DEPTH);
        workspace.roots.insert(0, "kept".into());
        workspace.blocks.insert(
            "kept".into(),
            Block {
                opcode: "motion_movesteps".into(),
                ..Block::default()
            },
        );
        let leaf = format!("n{MAX_INPUT_DEPTH}");
        workspace
            .blocks
            .get_mut(&leaf)
            .expect("leaf")
            .inputs
            .insert(
                "NUM2".into(),
                Input {
                    statement: false,
                    active: Some("over".into()),
                    shadow: None,
                },
            );
        let mut over_inputs = BTreeMap::new();
        over_inputs.insert(
            "BACK".into(),
            Input {
                statement: false,
                active: Some("n0".into()),
                shadow: None,
            },
        );
        over_inputs.insert(
            "SHARED".into(),
            Input {
                statement: false,
                active: Some("kept".into()),
                shadow: None,
            },
        );
        workspace.blocks.insert(
            "over".into(),
            Block {
                opcode: "operator_add".into(),
                inputs: over_inputs,
                next: Some("gone".into()),
                ..Block::default()
            },
        );
        workspace.blocks.insert(
            "gone".into(),
            Block {
                opcode: "motion_movesteps".into(),
                next: Some("n0".into()),
                ..Block::default()
            },
        );

        let before = workspace.blocks.len();
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        let removed = before - workspace.blocks.len();
        assert_eq!(removed, 2, "only the exclusive over-depth blocks go away");
        assert_eq!(
            report.deep_inputs, removed,
            "the notice must not count blocks a kept owner still reaches: {report:?}"
        );
        assert!(workspace.blocks.contains_key("n0"));
        assert!(workspace.blocks.contains_key("kept"));
        assert!(workspace.blocks.contains_key(&leaf));
        assert!(!workspace.blocks.contains_key("over"));
        assert!(!workspace.blocks.contains_key("gone"));
        assert_eq!(workspace.blocks["n0"].next, None);
        assert!(workspace.roots.iter().any(|id| id == "kept"));
        assert!(workspace.roots.iter().any(|id| id == "n0"));
        assert_eq!(
            workspace.blocks[&leaf]
                .inputs
                .get("NUM2")
                .and_then(|input| input.active.as_deref()),
            None
        );
        assert_eq!(report.cycles, 0, "{report:?}");
        assert_eq!(report.shared, 0, "{report:?}");
    }

    #[test]
    fn five_hundred_one_nested_operator_add_is_capped_and_reported() {
        let mut workspace = nested_input_chain("operator_add", "NUM1", false, 501);
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        assert!(report.deep_inputs > 0, "{report:?}");
        assert_eq!(report.max_depth, MAX_INPUT_DEPTH);
        assert!(workspace.blocks.contains_key("n500"));
        assert!(!workspace.blocks.contains_key("n501"));
        assert_eq!(workspace.blocks.len(), MAX_INPUT_DEPTH + 1);
        assert!(report.notice().is_some());
    }

    #[test]
    fn five_hundred_nested_statement_and_value_inputs_are_kept() {
        for (opcode, input, statement) in [
            ("control_forever", "SUBSTACK", true),
            ("operator_add", "NUM1", false),
        ] {
            let mut workspace = nested_input_chain(opcode, input, statement, 500);
            let mut report = IngestReport::default();
            workspace.finish_ingest(&mut report);
            assert!(report.is_clean(), "{opcode} was repaired: {report:?}");
            assert_eq!(report.max_depth, 500, "{opcode}");
            assert_eq!(workspace.blocks.len(), 501, "{opcode}");
        }
    }

    #[test]
    fn a_next_chain_of_control_forever_does_not_count_as_nesting() {
        // 501 `control_forever` blocks joined by `next`, not `SUBSTACK`, stay at depth 0.
        let mut workspace = Workspace::default();
        workspace.roots.push("n0".into());
        for index in 0..=501 {
            workspace.blocks.insert(
                format!("n{index}"),
                Block {
                    opcode: "control_forever".into(),
                    next: (index < 501).then(|| format!("n{}", index + 1)),
                    ..Block::default()
                },
            );
        }
        let mut report = IngestReport::default();
        workspace.finish_ingest(&mut report);
        assert!(report.is_clean(), "{report:?}");
        assert_eq!(report.max_depth, 0);
        assert_eq!(workspace.blocks.len(), 502);
    }

    /// One `RWB1` block. A field makes the record variable-length, so a skip that assumes a
    /// fixed size falls out of alignment with the next record.
    struct BinBlock {
        id: &'static str,
        opcode: &'static str,
        next: Option<&'static str>,
        field: Option<(&'static str, &'static str)>,
    }

    fn encode_blocks(blocks: &[BinBlock]) -> Vec<u8> {
        let mut strings: Vec<String> = Vec::new();
        let mut intern = |value: &str| -> u32 {
            if let Some(index) = strings.iter().position(|existing| existing == value) {
                return index as u32;
            }
            strings.push(value.to_owned());
            (strings.len() - 1) as u32
        };
        let mut u32le = |body: &mut Vec<u8>, value: u32| {
            body.extend_from_slice(&value.to_le_bytes());
        };
        let mut u16le = |body: &mut Vec<u8>, value: u16| {
            body.extend_from_slice(&value.to_le_bytes());
        };
        let mut body = Vec::new();
        u32le(&mut body, 0); // variables
        u32le(&mut body, 0); // comments
        u32le(&mut body, 1); // one root
        u32le(&mut body, intern(blocks[0].id));
        u32le(&mut body, blocks.len() as u32);
        for block in blocks {
            u32le(&mut body, intern(block.id));
            u32le(&mut body, intern(block.opcode));
            body.extend_from_slice(&0f32.to_le_bytes());
            body.extend_from_slice(&0f32.to_le_bytes());
            body.push(if block.next.is_some() { 0b10 } else { 0 });
            if let Some(next) = block.next {
                u32le(&mut body, intern(next));
            }
            if let Some((name, text)) = block.field {
                u16le(&mut body, 1);
                u32le(&mut body, intern(name));
                u32le(&mut body, intern(text));
                u32le(&mut body, u32::MAX);
                u32le(&mut body, u32::MAX);
            } else {
                u16le(&mut body, 0);
            }
            u16le(&mut body, 0); // inputs
        }
        let mut payload = Vec::new();
        payload.extend_from_slice(&0x5257_4231u32.to_le_bytes());
        payload.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        for string in &strings {
            payload.extend_from_slice(&(string.len() as u32).to_le_bytes());
            payload.extend_from_slice(string.as_bytes());
        }
        payload.extend_from_slice(&body);
        payload
    }

    #[test]
    fn binary_records_past_the_cap_are_consumed_and_reported() {
        let payload = encode_blocks(&[
            BinBlock {
                id: "b0",
                opcode: "event_whenflagclicked",
                next: Some("b1"),
                field: Some(("LABEL", "kept")),
            },
            BinBlock {
                id: "b1",
                opcode: "motion_movesteps",
                next: Some("b2"),
                field: None,
            },
            BinBlock {
                id: "b2",
                opcode: "motion_movesteps",
                next: Some("b3"),
                field: Some(("STEPS", "10")),
            },
            BinBlock {
                id: "b3",
                opcode: "motion_turnright",
                next: None,
                field: Some(("DEGREES", "15")),
            },
        ]);
        let (workspace, report) =
            Workspace::decode_binary(&payload, 2).expect("the tail records still parse");
        assert_eq!(workspace.blocks.len(), 2);
        assert_eq!(workspace.blocks["b0"].fields["LABEL"].text, "kept");
        assert!(!workspace.blocks.contains_key("b2"));
        assert!(!workspace.blocks.contains_key("b3"));
        assert_eq!(
            workspace.blocks["b1"].next, None,
            "the edge into a skipped block is cut"
        );
        assert_eq!(report.dropped_blocks, 2, "{report:?}");
        let notice = report.notice().expect("truncation must be announced");
        assert!(notice.contains("skipped"), "{notice}");

        // A short read of the same stream is a hard failure, not a silent prefix. Chopping the
        // last record (variable-length, past the cap) must be observed.
        assert!(
            Workspace::decode_binary(&payload[..payload.len() - 8], 2).is_none(),
            "an unreadable record past the cap must not be ignored"
        );
    }

    /// scratch-blocks attaches an empty `text` shadow to every `%s` argument of a
    /// `generateshadows` call when it builds the palette (`blocks_vertical/procedures.js:462-486`);
    /// the debugger's `log`/`warn`/`error`/timer blocks need that repair, and no other procedure
    /// call may be touched.
    #[test]
    fn restore_call_shadows_fills_addon_block_inputs_only() {
        let xml = r#"<xml>
            <block id="addon" type="procedures_call">
                <mutation generateshadows="true" proccode="{zwsp}{zwsp}log{zwsp}{zwsp} %s"
                    argumentids='["arg0"]' argumentdefaults='[""]' warp="false"/>
            </block>
            <block id="timer" type="procedures_call">
                <mutation generateshadows="true" proccode="{zwsp}{zwsp}start timer{zwsp}{zwsp} %s"
                    argumentids='["arg0"]' argumentdefaults='["timer1"]' warp="false"/>
            </block>
            <block id="custom" type="procedures_call">
                <mutation generateshadows="true" proccode="my block %s"
                    argumentids='["arg0"]' argumentdefaults='[""]' warp="false"/>
            </block>
            <block id="boolean" type="procedures_call">
                <mutation generateshadows="true" proccode="{zwsp}{zwsp}breakpoint{zwsp}{zwsp}"
                    argumentids='[]' argumentdefaults='[]' warp="false"/>
            </block>
        </xml>"#
            .replace("{zwsp}", "\u{200B}");
        let mut workspace = Workspace::parse(&xml).expect("valid workspace xml");
        assert!(
            workspace.blocks["addon"].inputs.is_empty(),
            "loading a project must not invent blocks; only the palette repairs its calls"
        );
        workspace.restore_call_shadows();
        // `.sa-pause`/breakpoint has no arguments, so nothing to attach.
        assert!(workspace.blocks["boolean"].inputs.is_empty());
        // The ordinary custom block is left alone: a project saved without the addon keeps its
        // exact shape.
        assert!(workspace.blocks["custom"].inputs.is_empty());
        for id in ["addon", "timer"] {
            let input = workspace.blocks[id]
                .inputs
                .get("arg0")
                .unwrap_or_else(|| panic!("{id} must gain a shadow input"));
            let shadow = input.shadow.as_ref().expect("shadow block id");
            let child = &workspace.blocks[shadow];
            assert!(child.shadow, "{id} shadow must be a shadow");
            assert_eq!(child.opcode, "text");
            assert!(input.active.is_none());
        }
        assert_eq!(
            workspace.blocks[&workspace.blocks["timer"].inputs["arg0"]
                .shadow
                .clone()
                .unwrap()]
                .fields["TEXT"]
                .text,
            "timer1",
            "argumentdefaults fill the shadow value"
        );
        assert_eq!(
            workspace.blocks[&workspace.blocks["addon"].inputs["arg0"]
                .shadow
                .clone()
                .unwrap()]
                .fields["TEXT"]
                .text,
            "",
            "an empty default is an empty shadow"
        );
        // Running it twice is idempotent.
        let mut again = workspace.clone();
        let before = again.blocks.len();
        again.restore_call_shadows();
        assert_eq!(again.blocks.len(), before);
    }
}
