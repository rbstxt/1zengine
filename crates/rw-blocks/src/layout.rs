use std::{
    collections::BTreeSet,
    ops::Range,
    sync::{Arc, Weak},
};

use egui::{Color32, Context, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use rustc_hash::{FxHashMap, FxHashSet};
use rw_addons::theme::StackAppearance;
use rw_theme::text::{self, Font, TextDirection, TextStyle, Weight};
use serde_json::Value;

use crate::{
    definitions::{
        Arg, CALLBACK_OPTION_VALUE, Definition, Definitions, Palette, RowAlign, Shape,
        block_msg_or, definition, message, parse_color, value_text,
    },
    geometry::{self, *},
    model::{Block, Id, ProcPart, Socket, Workspace, parse_proccode},
};

#[derive(Clone, Debug)]
pub(crate) enum Visual {
    Text {
        text: String,
        at: Pos2,
        size: f32,
        color: Color32,
        /// CSS `direction` this label shapes with.
        direction: TextDirection,
    },
    Image {
        source: String,
        rect: Rect,
        flip_x: bool,
    },
    Separator {
        rect: Rect,
        color: Color32,
    },
    DropdownBox {
        rect: Rect,
        fill: Color32,
        border: Color32,
    },
    ColorSwatch {
        rect: Rect,
        color: Color32,
        border: Color32,
    },
    Checkbox {
        rect: Rect,
        fill: Color32,
        border: Color32,
    },
    Matrix {
        at: Pos2,
        cells: [bool; 25],
        off: Color32,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct FieldHit {
    pub arg: Arg,
    pub rect: Rect,
}

#[derive(Clone)]
pub(crate) struct Port {
    pub socket: Socket,
    pub at: Pos2,
    pub statement: bool,
    pub check: Value,
}

#[derive(Clone)]
pub(crate) struct PlacedBlock {
    pub id: Id,
    pub at: Pos2,
    /// Outline bounds in workspace units (includes the hat/notch overhang).
    pub bounds: Rect,
    /// `bounds` widened for everything painted outside the outline (1wu stroke, glyph ink,
    /// chevrons, icons), used by the per-frame viewport culling.
    pub ink: Rect,
    /// Solid index slice for this block inside [`SolidBatch`].
    pub index_range: Range<u32>,
    pub path_vertices: Range<usize>,
    /// Text runs for this block inside [`TextScene`].
    pub run_range: Range<usize>,
    /// Fallback SVG icons for this block inside [`Layout::fallback_images`].
    pub image_range: Range<usize>,
    pub measure: Arc<Measure>,
    /// 測りと頂点を作り置くための指紋。ブロックと子の入力が前回と同じときだけ再利用する。
    pub fingerprint: u64,
    /// `Blockly.Block.prototype.getColourTertiary()` for this block (scratch-blocks
    /// core/block.js:799-806): its category's tertiary colour, or the parent's tertiary when the
    /// block renders shadowed (`core/block_svg.js:338-346`). An attached comment strokes its bubble
    /// and connector line with this (`core/scratch_block_comment.js:286-294`).
    pub tertiary: Color32,
}

/// A contiguous run of placed blocks with their union bounds.
///
/// Stacks are frequently very tall (a hostile project can chain thousands of blocks), so painting,
/// text rasterization and hit-testing walk chunks: only chunks whose ink intersects the viewport
/// are touched, and the rest cost one rectangle test each.
pub(crate) struct Chunk {
    /// Union of the member blocks' outline bounds.
    pub bounds: Rect,
    /// Union of the member blocks' [`PlacedBlock::ink`].
    pub ink: Rect,
    /// Range into [`Script::blocks`].
    pub blocks: Range<usize>,
    /// Solid index range for the member blocks.
    pub indices: Range<u32>,
    /// Text run range for the member blocks.
    pub runs: Range<usize>,
    /// Fallback image range for the member blocks.
    pub images: Range<usize>,
}

/// Blocks per [`Chunk`]: 32 keeps a tall stack at ~1 chunk per screenful at the default zoom while
/// making the per-frame chunk scan negligible for normal scripts.
pub(crate) const CHUNK_BLOCKS: usize = 32;
/// Safety margin around a block's ink bounds: covers the outline stroke plus antialiasing at any
/// zoom, dropdown chevrons and the custom-block-text shadow offset.
pub(crate) const CULL_MARGIN: f32 = 4.0;

#[derive(Clone)]
pub(crate) struct Measure {
    pub outline: Outline,
    /// Cat-hat body outlines for the ear-flick frames. `None` unless this is a cat-block hat, in
    /// which case `[left-down, right-down]` mirror `cat-blocks/userscript.js:146-171`.
    pub cat_flick_outlines: Option<[Outline; 2]>,
    pub colors: [Color32; 3],
    pub quaternary: Color32,
    pub arrow_color: Color32,
    pub empty_color: Color32,
    pub decorations: Vec<Visual>,
    pub fields: Vec<FieldHit>,
    pub ports: Vec<Port>,
    pub children: Vec<(Id, Vec2)>,
    pub empty: Vec<(Outline, Vec2)>,
    pub stack_height: f32,
    pub stack_width: f32,
    pub tail_has_next: bool,
}

/// Mirrors `Blockly.scratchBlocksUtils.isShadowArgumentReporter`: shadow argument reporters inside
/// `procedures_prototype` render with their own primary fill and tertiary stroke rather than as
/// shadowed blocks.
fn is_shadow_argument_reporter(block: &Block) -> bool {
    block.shadow
        && matches!(
            block.opcode.as_str(),
            "argument_reporter_boolean" | "argument_reporter_string_number"
        )
}

/// Mirrors `Blockly.BlockSvg.prototype.updateColour`'s `renderShadowed`, plus `scratch-vm`'s
/// `serialization/sb3.js` invariant that `procedures_prototype` is always a shadow block.
fn renders_as_shadow(block: &Block) -> bool {
    (block.shadow || block.opcode == "procedures_prototype") && !is_shadow_argument_reporter(block)
}

/// Unified world-space solid geometry for the entire workspace (blocks, borders, sockets,
/// separators, dropdown boxes, matrices, and dropdown arrows) uploaded once per layout.
#[derive(Clone, Default)]
pub(crate) struct SolidBatch {
    pub vertices: Vec<SolidVertex>,
    pub indices: Vec<u32>,
    /// Vertex slice per script (used when translating flyout/workspace scripts).
    pub script_vertex_ranges: Vec<Range<usize>>,
    /// Index slice per script (used for per-script frustum culling & draw-call coalescing).
    pub script_index_ranges: Vec<Range<u32>>,
    /// Monotonic revision bumped by `Layout::translate_script` for surgical GPU vertex updates.
    pub revision: u64,
    /// `(revision, script_idx)` log of recent script translations for partial `queue.write_buffer`.
    pub translated_scripts: Vec<(u64, usize)>,
}

#[derive(Clone, Copy)]
pub(crate) struct TextRun {
    pub string_id: u32,
    pub world_pos: Pos2,
    pub world_size: f32,
    pub world_advance: f32,
    pub color: Color32,
    /// CSS `direction` this run shapes with (see [`block_field_direction`]).
    pub direction: TextDirection,
}

/// Unified world-space text scene with deduplicated unique strings for GPU atlas rendering.
#[derive(Clone, Default)]
pub(crate) struct TextScene {
    pub unique_strings: Vec<String>,
    pub runs: Vec<TextRun>,
    pub script_run_ranges: Vec<Range<usize>>,
    pub weight: Weight,
    pub shadow: bool,
    /// Monotonic revision bumped by `Layout::translate_script` for surgical GPU text vertex updates.
    pub revision: u64,
    /// `(revision, script_idx, delta)` log of recent script translations.
    pub translated_scripts: Vec<(u64, usize, Vec2)>,
}

#[derive(Clone)]
pub(crate) struct ImageInstance {
    pub source: String,
    pub rect: Rect,
    pub opacity: f32,
    pub flip_x: bool,
}

pub(crate) struct Script {
    pub opacity: f32,
    pub root: Id,
    pub blocks: Vec<PlacedBlock>,
    pub bounds: Rect,
    pub image_range: Range<usize>,
    /// Contiguous block groups with precomputed bounds, used for per-frame viewport culling.
    pub chunks: Vec<Chunk>,
}

/// Group a script's placed blocks into [`CHUNK_BLOCKS`]-sized runs with precomputed bounds.
///
/// The chunks let painting, text rasterization and hit-testing skip whole screenfuls of a very tall
/// stack with one rectangle test instead of walking every block in it.
fn build_chunks(script: &Script, index_start: u32, run_start: usize) -> Vec<Chunk> {
    let mut chunks = Vec::with_capacity(script.blocks.len().div_ceil(CHUNK_BLOCKS));
    for (chunk_idx, blocks) in script.blocks.chunks(CHUNK_BLOCKS).enumerate() {
        let first = chunk_idx * CHUNK_BLOCKS;
        let last = first + blocks.len();
        let bounds = blocks
            .iter()
            .fold(Rect::NOTHING, |acc, block| acc.union(block.bounds));
        let ink = blocks
            .iter()
            .fold(Rect::NOTHING, |acc, block| acc.union(block.ink));
        let indices = blocks.first().map_or(index_start, |b| b.index_range.start)
            ..blocks.last().map_or(index_start, |b| b.index_range.end);
        let runs = blocks.first().map_or(run_start, |b| b.run_range.start)
            ..blocks.last().map_or(run_start, |b| b.run_range.end);
        let images = blocks.first().map_or(0, |b| b.image_range.start)
            ..blocks.last().map_or(0, |b| b.image_range.end);
        chunks.push(Chunk {
            bounds,
            ink,
            blocks: first..last,
            indices,
            runs,
            images,
        });
    }
    chunks
}

impl Measure {
    /// Bounds of everything this block paints, in workspace units.
    ///
    /// Fed into [`PlacedBlock::ink`] so culling cannot clip a glyph, chevron, icon or the 1wu
    /// outline stroke. Text widths are over-estimated here on purpose: a too-wide box only culls
    /// in a few more blocks at the viewport edge, a too-narrow one would clip text.
    pub fn ink_bounds(&self, at: Pos2) -> Rect {
        let mut ink = self.outline.bounds();
        for decoration in &self.decorations {
            match decoration {
                Visual::Text {
                    at: pos,
                    size,
                    text,
                    ..
                } => {
                    // `pos` is the left-anchored top row of the label, and `text` is painted from an
                    // alphabetic baseline ~0.26em below it, so glyph ink extends both above and below
                    // the box. Pad generously: an over-wide box only culls in a few more blocks, a
                    // narrow one would clip a glyph.
                    let width = (text.chars().count() as f32) * size + size;
                    ink = ink.union(Rect::from_min_size(*pos, vec2(width, *size)).expand(*size));
                }
                Visual::Image { rect, .. }
                | Visual::Separator { rect, .. }
                | Visual::DropdownBox { rect, .. }
                | Visual::ColorSwatch { rect, .. }
                | Visual::Checkbox { rect, .. } => ink = ink.union(*rect),
                Visual::Matrix { at: pos, .. } => {
                    ink = ink.union(Rect::from_min_size(
                        *pos,
                        vec2(crate::special_fields::MATRIX_WIDTH, 26.0),
                    ));
                }
            }
        }
        for (empty, offset) in &self.empty {
            ink = ink.union(empty.bounds().translate(*offset));
        }
        // Nested children (input reporters, statement stacks) are placed as their own
        // [`PlacedBlock`] right after their parent, so their ink belongs to their own block and to
        // the same chunk range. Unioning a child's stack extent here would make every block in a
        // long chain span the whole remaining stack (a block's `stack_height`/`stack_width` include
        // its `next` subtree), collapsing chunk culling to "everything is visible".
        ink.translate(at.to_vec2())
    }
}

const SPATIAL_CELL_SIZE: f32 = 256.0;

#[derive(Default)]
pub(crate) struct SpatialGrid {
    cells: FxHashMap<(i32, i32), Vec<(u32, u32)>>,
}

impl SpatialGrid {
    fn cell_range(bounds: Rect) -> (i32, i32, i32, i32) {
        let min_x = (bounds.min.x / SPATIAL_CELL_SIZE).floor() as i32;
        let max_x = (bounds.max.x / SPATIAL_CELL_SIZE).floor() as i32;
        let min_y = (bounds.min.y / SPATIAL_CELL_SIZE).floor() as i32;
        let max_y = (bounds.max.y / SPATIAL_CELL_SIZE).floor() as i32;
        (min_x, max_x, min_y, max_y)
    }

    fn build(scripts: &[Script]) -> Self {
        let total_blocks: usize = scripts.iter().map(|s| s.blocks.len()).sum();
        let mut cells: FxHashMap<(i32, i32), Vec<(u32, u32)>> =
            FxHashMap::with_capacity_and_hasher((total_blocks / 4).max(16), Default::default());
        for (si, script) in scripts.iter().enumerate() {
            let si = si as u32;
            for (bi, block) in script.blocks.iter().enumerate() {
                let bi = bi as u32;
                let (x0, x1, y0, y1) = Self::cell_range(block.bounds);
                // Clamp pathological huge blocks so they don't blow up grid insertion
                let span_x = (x1 - x0).min(64);
                let span_y = (y1 - y0).min(64);
                for cy in y0..=(y0 + span_y) {
                    for cx in x0..=(x0 + span_x) {
                        cells.entry((cx, cy)).or_default().push((si, bi));
                    }
                }
            }
        }
        Self { cells }
    }

    fn query_point(&self, at: Pos2) -> Option<&[(u32, u32)]> {
        let cx = (at.x / SPATIAL_CELL_SIZE).floor() as i32;
        let cy = (at.y / SPATIAL_CELL_SIZE).floor() as i32;
        self.cells.get(&(cx, cy)).map(Vec::as_slice)
    }
}

#[derive(Default)]
pub(crate) struct Layout {
    pub(crate) visibility: std::cell::RefCell<crate::render::VisibilityCache>,
    pub scripts: Vec<Script>,
    pub bounds: Option<Rect>,
    pub(crate) block_index: FxHashMap<Id, (usize, usize)>,
    pub(crate) solid: Arc<SolidBatch>,
    pub(crate) text: Arc<TextScene>,
    pub(crate) fallback_images: Vec<ImageInstance>,
    spatial: SpatialGrid,
    /// 文字幅の表。配置を作り直しても引き継ぎ、Canvas の measureText を繰り返さない。
    pub(crate) width_cache: Arc<std::sync::Mutex<FxHashMap<String, f32>>>,
    width_cache_salt: u64,
}

/// Transient path fills, kept in the original draw order and reused while the scene is unchanged.
pub(crate) type PathFills = Arc<[(Range<usize>, Color32)]>;

pub(crate) struct TintedSolid {
    source: Weak<SolidBatch>,
    running: BTreeSet<Id>,
    flash: Option<Id>,
    fills: Option<PathFills>,
}

impl TintedSolid {
    pub(crate) fn resolve(
        cached: &mut Option<Self>,
        layout: &Layout,
        running: &BTreeSet<Id>,
        flash: Option<&str>,
    ) -> Option<PathFills> {
        if running.is_empty() && flash.is_none() {
            *cached = None;
            return None;
        }
        let source = Arc::downgrade(&layout.solid);
        if let Some(previous) = cached.as_ref()
            && Weak::ptr_eq(&previous.source, &source)
            && &previous.running == running
            && previous.flash.as_deref() == flash
        {
            return previous.fills.clone();
        }
        let fills: PathFills = running
            .iter()
            .map(String::as_str)
            .filter(|id| Some(*id) != flash)
            .chain(flash)
            .filter_map(|id| {
                let block = layout.block(id)?;
                let fill = if Some(id) == flash {
                    Color32::from_rgb(0xff, 0xff, 0x80) // find-bar/blockly/BlockFlasher.js:27
                } else {
                    block.measure.colors[1] // scratch-blocks core/block_svg.js:225–228 and block_render_svg_vertical.js:525–531
                };
                Some((block.path_vertices.clone(), fill))
            })
            .collect();
        let fills = (!fills.is_empty()).then_some(fills);
        *cached = Some(Self {
            source,
            running: running.clone(),
            flash: flash.map(str::to_owned),
            fills: fills.clone(),
        });
        fills
    }
}

pub(crate) fn tint_vertices(vertices: &mut [SolidVertex], fill: Color32) {
    for vertex in vertices {
        if matches!(vertex.extrude[0], 0.0 | AA_FILL_INSET | AA_FILL_FRINGE) {
            vertex.color = fill.to_array();
        }
    }
}

/// egui context key the editor publishes the current `zoom × pixels_per_point` under
/// (`Editor::show`, see [`geometry::Flatten`]).
pub(crate) const FLATTEN_KEY: &str = "rw_blocks_flatten_px_per_point";

/// Set the on-screen scale workspace outlines are flattened for this frame.
pub(crate) fn set_context_flatten(ctx: &Context, zoom: f32, pixels_per_point: f32) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new(FLATTEN_KEY),
            Flatten::new(zoom, pixels_per_point),
        )
    });
}

/// The flattening scale to bake curves for: the value published by the editor, or the canonical
/// default zoom at DPR 1 for offscreen callers (tests, native previews).
pub(crate) fn context_flatten(ctx: &Context) -> Flatten {
    ctx.data(|d| d.get_temp::<Flatten>(egui::Id::new(FLATTEN_KEY)))
        .unwrap_or(Flatten::CANONICAL)
}

/// 測り（輪郭、欄の幅、子の位置）に効く入力だけの指紋。子の指紋を再帰的に含めるので、
/// 子孫のどれかが変われば祖先の指紋も変わる。
fn measure_fingerprint(salt: u64, block: &Block, fingerprints: &FxHashMap<&str, u64>) -> u64 {
    use std::hash::{Hash, Hasher};
    fn child(fingerprints: &FxHashMap<&str, u64>, id: &str) -> u64 {
        fingerprints.get(id).copied().unwrap_or_else(|| {
            let mut hasher = rustc_hash::FxHasher::default();
            id.hash(&mut hasher);
            hasher.finish()
        })
    }
    let mut hasher = rustc_hash::FxHasher::default();
    salt.hash(&mut hasher);
    block.opcode.hash(&mut hasher);
    block.shadow.hash(&mut hasher);
    for (name, field) in &block.fields {
        name.hash(&mut hasher);
        field.text.hash(&mut hasher);
        field.id.hash(&mut hasher);
        field.variable_type.hash(&mut hasher);
    }
    if let Some(mutation) = &block.mutation {
        mutation.to_xml().hash(&mut hasher);
    }
    for (name, value) in &block.attrs {
        name.hash(&mut hasher);
        value.hash(&mut hasher);
    }
    for (name, input) in &block.inputs {
        name.hash(&mut hasher);
        input.statement.hash(&mut hasher);
        input
            .active
            .as_deref()
            .map(|id| child(fingerprints, id))
            .hash(&mut hasher);
        input
            .shadow
            .as_deref()
            .map(|id| child(fingerprints, id))
            .hash(&mut hasher);
    }
    block
        .next
        .as_deref()
        .map(|id| child(fingerprints, id))
        .hash(&mut hasher);
    hasher.finish()
}

impl Layout {
    pub fn build(
        ctx: &Context,
        workspace: &Workspace,
        definitions: &Definitions,
        palette: Palette,
        appearance: Option<StackAppearance>,
        choices: impl Fn(&Block, &Arg) -> Vec<(String, String)>,
    ) -> Self {
        Self::build_with_marker(
            ctx,
            workspace,
            definitions,
            palette,
            appearance,
            choices,
            None,
        )
    }

    pub fn build_with_marker(
        ctx: &Context,
        workspace: &Workspace,
        definitions: &Definitions,
        palette: Palette,
        appearance: Option<StackAppearance>,
        choices: impl Fn(&Block, &Arg) -> Vec<(String, String)>,
        marker: Option<(&str, f32)>,
    ) -> Self {
        Self::build_with_flatten(
            ctx,
            workspace,
            definitions,
            palette,
            appearance,
            choices,
            marker,
            context_flatten(ctx),
        )
    }

    // スクリプトの前にある頂点数や文字数だけが変わるため、各範囲の起点を移す。
    fn append_script(
        &mut self,
        old: &Layout,
        index: usize,
        solid: &mut SolidBatch,
        text: &mut TextScene,
        strings: &mut FxHashMap<String, u32>,
    ) {
        let source = &old.scripts[index];
        let vertices = old.solid.script_vertex_ranges[index].clone();
        let indices = old.solid.script_index_ranges[index].clone();
        let runs = old.text.script_run_ranges[index].clone();
        let v = solid.vertices.len();
        let i = solid.indices.len() as u32;
        let t = text.runs.len();
        let image = self.fallback_images.len();
        solid
            .vertices
            .extend_from_slice(&old.solid.vertices[vertices.clone()]);
        solid.indices.extend(
            old.solid.indices[indices.start as usize..indices.end as usize]
                .iter()
                .map(|&id| id - vertices.start as u32 + v as u32),
        );
        solid.script_vertex_ranges.push(v..solid.vertices.len());
        solid
            .script_index_ranges
            .push(i..solid.indices.len() as u32);
        for mut run in old.text.runs[runs.clone()].iter().copied() {
            let label = &old.text.unique_strings[run.string_id as usize];
            run.string_id = if let Some(&id) = strings.get(label) {
                id
            } else {
                let id = text.unique_strings.len() as u32;
                text.unique_strings.push(label.clone());
                strings.insert(label.clone(), id);
                id
            };
            text.runs.push(run);
        }
        text.script_run_ranges.push(t..text.runs.len());
        self.fallback_images
            .extend_from_slice(&old.fallback_images[source.image_range.clone()]);
        let mut script = Script {
            opacity: source.opacity,
            root: source.root.clone(),
            blocks: source.blocks.clone(),
            bounds: source.bounds,
            image_range: image..self.fallback_images.len(),
            chunks: Vec::new(),
        };
        fn rebase(range: &mut Range<usize>, old: usize, new: usize) {
            *range = range.start - old + new..range.end - old + new;
        }
        for (n, block) in script.blocks.iter_mut().enumerate() {
            rebase(&mut block.path_vertices, vertices.start, v);
            rebase(&mut block.run_range, runs.start, t);
            rebase(&mut block.image_range, source.image_range.start, image);
            block.index_range = block.index_range.start - indices.start + i
                ..block.index_range.end - indices.start + i;
            self.block_index
                .insert(block.id.clone(), (self.scripts.len(), n));
        }
        script.chunks = build_chunks(&script, i, t);
        self.bounds = Some(
            self.bounds
                .map_or(script.bounds, |b| b.union(script.bounds)),
        );
        self.scripts.push(script);
    }

    /// 連続するブロックの並びだけを切り出す。頂点は前回の配置と共有し、文字と画像だけ移す。
    /// 掴んだ塊を平行移動で描くためのもので、頂点の複製も再三角分割もしない。
    pub(crate) fn slice_script(
        &self,
        script_idx: usize,
        range: Range<usize>,
        delta: Vec2,
        opacity: f32,
    ) -> Option<Layout> {
        let source = self.scripts.get(script_idx)?;
        if range.end > source.blocks.len() || range.is_empty() {
            return None;
        }
        let mut text_scene = TextScene {
            unique_strings: Vec::new(),
            runs: Vec::new(),
            script_run_ranges: Vec::new(),
            weight: self.text.weight,
            shadow: self.text.shadow,
            revision: 0,
            translated_scripts: Vec::new(),
        };
        let mut string_ids: FxHashMap<String, u32> = FxHashMap::default();
        let mut fallback_images: Vec<ImageInstance> = Vec::new();
        let mut blocks: Vec<PlacedBlock> = Vec::with_capacity(range.len());
        let mut bounds = Rect::NOTHING;
        for old_block in &source.blocks[range.clone()] {
            let mut block = old_block.clone();
            block.at += delta;
            block.bounds = block.bounds.translate(delta);
            block.ink = block.ink.translate(delta);
            let runs_start = text_scene.runs.len();
            for run in &self.text.runs[old_block.run_range.clone()] {
                let label = &self.text.unique_strings[run.string_id as usize];
                let string_id = if let Some(&sid) = string_ids.get(label.as_str()) {
                    sid
                } else {
                    let sid = text_scene.unique_strings.len() as u32;
                    text_scene.unique_strings.push(label.clone());
                    string_ids.insert(label.clone(), sid);
                    sid
                };
                text_scene.runs.push(TextRun {
                    string_id,
                    world_pos: run.world_pos + delta,
                    world_size: run.world_size,
                    world_advance: run.world_advance,
                    color: run.color,
                    direction: run.direction,
                });
            }
            block.run_range = runs_start..text_scene.runs.len();
            let images_start = fallback_images.len();
            for image in &self.fallback_images[old_block.image_range.clone()] {
                fallback_images.push(ImageInstance {
                    source: image.source.clone(),
                    rect: image.rect.translate(delta),
                    opacity,
                    flip_x: image.flip_x,
                });
            }
            block.image_range = images_start..fallback_images.len();
            bounds = bounds.union(block.bounds);
            blocks.push(block);
        }
        text_scene.script_run_ranges.push(0..text_scene.runs.len());
        let index_start = blocks.first().map_or(0, |b| b.index_range.start);
        let mut script = Script {
            opacity,
            root: blocks.first()?.id.clone(),
            blocks,
            bounds,
            image_range: 0..fallback_images.len(),
            chunks: Vec::new(),
        };
        script.chunks = build_chunks(&script, index_start, 0);
        let mut block_index: FxHashMap<Id, (usize, usize)> =
            FxHashMap::with_capacity_and_hasher(script.blocks.len(), Default::default());
        for (n, block) in script.blocks.iter().enumerate() {
            block_index.insert(block.id.clone(), (0, n));
        }
        Some(Layout {
            visibility: Default::default(),
            scripts: vec![script],
            bounds: Some(bounds),
            block_index,
            solid: Arc::clone(&self.solid),
            text: Arc::new(text_scene),
            fallback_images,
            // ドラッグ中の配置は空間索引では探さないので作らない。
            spatial: SpatialGrid::default(),
            width_cache: Arc::clone(&self.width_cache),
            width_cache_salt: self.width_cache_salt,
        })
    }

    /// Bake the outline curves for an explicit on-screen scale.
    ///
    /// The workspace stores `zoom × ppp` in context data (`Editor::show`); callers that layout for
    /// a fixed scale — the flyout always renders at `BLOCKS_DEFAULT_SCALE`
    /// (`scratch-gui/src/lib/layout-constants.js:39`) — pass their own [`Flatten`].
    #[allow(clippy::too_many_arguments)]
    pub fn build_with_flatten(
        ctx: &Context,
        workspace: &Workspace,
        definitions: &Definitions,
        palette: Palette,
        appearance: Option<StackAppearance>,
        choices: impl Fn(&Block, &Arg) -> Vec<(String, String)>,
        marker: Option<(&str, f32)>,
        flatten: Flatten,
    ) -> Self {
        Self::build_reusing(
            ctx,
            workspace,
            definitions,
            palette,
            appearance,
            choices,
            marker,
            flatten,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_reusing(
        ctx: &Context,
        workspace: &Workspace,
        definitions: &Definitions,
        palette: Palette,
        appearance: Option<StackAppearance>,
        choices: impl Fn(&Block, &Arg) -> Vec<(String, String)>,
        marker: Option<(&str, f32)>,
        flatten: Flatten,
        previous: Option<(&Layout, [Option<usize>; 2])>,
    ) -> Self {
        #[cfg(test)]
        crate::LAYOUT_BUILDS.with(|count| count.set(count.get() + 1));
        let block_count = workspace.blocks.len();
        let settings = rw_addons::Addons::settings_for(ctx);
        // Read the debugger-block patch flag once per layout build (`api.js:509-534`).
        let debugger_blocks = rw_addons::debugger::addon_blocks_active(ctx);
        let text_style = block_text_style(settings.as_deref(), FIELD_TEXT_FONT_SIZE);
        let shadow_text = settings.as_deref().is_some_and(|settings| {
            settings.enabled("custom-block-text")
                && settings.bool_setting("custom-block-text", "shadow")
        });

        let mut result = Self {
            visibility: Default::default(),
            scripts: Vec::with_capacity(workspace.roots.len()),
            bounds: None,
            block_index: FxHashMap::with_capacity_and_hasher(block_count, Default::default()),
            solid: Arc::new(SolidBatch::default()),
            text: Arc::new(TextScene::default()),
            fallback_images: Vec::new(),
            spatial: SpatialGrid::default(),
            width_cache: Arc::default(),
            width_cache_salt: 0,
        };

        let mut solid = SolidBatch {
            vertices: Vec::with_capacity(block_count * 48),
            indices: Vec::with_capacity(block_count * 120),
            script_vertex_ranges: Vec::with_capacity(workspace.roots.len()),
            script_index_ranges: Vec::with_capacity(workspace.roots.len()),
            revision: 0,
            translated_scripts: Vec::new(),
        };
        let mut text_scene = TextScene {
            unique_strings: Vec::with_capacity(256),
            runs: Vec::with_capacity(block_count * 2),
            script_run_ranges: Vec::with_capacity(workspace.roots.len()),
            weight: text_style.weight,
            shadow: shadow_text,
            revision: 0,
            translated_scripts: Vec::new(),
        };
        let mut string_ids: FxHashMap<String, u32> = FxHashMap::default();
        let mut measures: FxHashMap<&str, Arc<Measure>> =
            FxHashMap::with_capacity_and_hasher(block_count, Default::default());
        let mut visiting: FxHashSet<&str> = FxHashSet::default();
        let mut scratch = TriangulateScratch::default();
        let default_def = Definition::default();
        let rtl = rw_i18n::is_rtl();
        // 作り置きの測りは、パレット・文字・輪郭の分割段階が前回と同じときだけ使う。
        let salt = {
            use std::hash::{Hash, Hasher};
            let mut hasher = rustc_hash::FxHasher::default();
            palette.palette_key().hash(&mut hasher);
            flatten.px_per_wu.to_bits().hash(&mut hasher);
            rtl.hash(&mut hasher);
            shadow_text.hash(&mut hasher);
            debugger_blocks.hash(&mut hasher);
            text_style.size.to_bits().hash(&mut hasher);
            format!("{:?}", text_style.weight).hash(&mut hasher);
            hasher.finish()
        };
        // 文字幅の表は、書体や大きさの段階が同じときだけ前回から引き継ぐ。
        let width_cache: Arc<std::sync::Mutex<FxHashMap<String, f32>>> = match previous {
            Some((old, _)) if old.width_cache_salt == salt => Arc::clone(&old.width_cache),
            _ => Arc::default(),
        };
        result.width_cache = Arc::clone(&width_cache);
        result.width_cache_salt = salt;
        let mut width_cache_guard = width_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fingerprints: FxHashMap<&str, u64> = FxHashMap::default();

        for root in &workspace.roots {
            if let Some((old, changed)) = previous
                && let Some(index) = old.script_index_of(root)
                && !changed.contains(&Some(index))
                && old.scripts[index].root == *root
            {
                result.append_script(old, index, &mut solid, &mut text_scene, &mut string_ids);
                continue;
            }
            let mut pending: Vec<(&str, bool)> = vec![(root.as_str(), false)];
            while let Some((id, ready)) = pending.pop() {
                if measures.contains_key(id) {
                    visiting.remove(id);
                    continue;
                }
                let Some(block) = workspace.blocks.get(id) else {
                    visiting.remove(id);
                    continue;
                };
                if ready {
                    visiting.remove(id);
                    let fingerprint = measure_fingerprint(salt, block, &fingerprints);
                    fingerprints.insert(id, fingerprint);
                    let reused = previous
                        .and_then(|(old, _)| old.block(id))
                        .filter(|placed| placed.fingerprint == fingerprint)
                        .map(|placed| Arc::clone(&placed.measure));
                    let mut measure = reused.unwrap_or_else(|| {
                        let home = definition(definitions, &block.opcode).unwrap_or(&default_def);
                        Arc::new(Measure::new(
                            ctx,
                            id,
                            block,
                            home,
                            workspace,
                            definitions,
                            palette,
                            settings.as_deref(),
                            text_style,
                            &measures,
                            &mut width_cache_guard,
                            &choices,
                            rtl,
                            debugger_blocks,
                            flatten,
                        ))
                    });
                    if let Some((marker_id, width)) = marker
                        && id == marker_id
                    {
                        let measure = Arc::make_mut(&mut measure);
                        measure.outline.size.x = measure.outline.size.x.max(width);
                        measure.stack_width = measure.stack_width.max(width);
                        measure.decorations.clear();
                        measure.empty.clear();
                    }
                    measures.insert(id, measure);
                    continue;
                }
                if !visiting.insert(id) {
                    continue;
                }
                pending.push((id, true));
                pending.extend(
                    block
                        .inputs
                        .values()
                        .filter_map(|i| i.visible())
                        .chain(block.next.iter())
                        .filter(|child| {
                            !measures.contains_key(child.as_str())
                                && !visiting.contains(child.as_str())
                        })
                        .map(|id| (id.as_str(), false)),
                );
            }
            visiting.clear();
            let Some(block) = workspace.blocks.get(root) else {
                continue;
            };
            let appearance = appearance.unwrap_or_else(|| {
                if block.shape(definitions) == Shape::Hat || block.opcode == "procedures_definition"
                {
                    StackAppearance::Script
                } else {
                    StackAppearance::Orphan
                }
            });
            let opacity = settings
                .as_deref()
                .map_or(1.0, |settings| settings.block_opacity(appearance));
            let zebra = settings.as_deref().filter(|settings| {
                settings.enabled("zebra-striping") && appearance != StackAppearance::Flyout
            });

            let v_start = solid.vertices.len();
            let i_start = solid.indices.len() as u32;
            let t_start = text_scene.runs.len();
            let img_start = result.fallback_images.len();

            let mut script = Script {
                opacity,
                root: root.clone(),
                blocks: Vec::new(),
                bounds: Rect::NOTHING,
                image_range: img_start..img_start,
                chunks: Vec::new(),
            };

            let mut placed_ids: FxHashSet<&str> = FxHashSet::default();
            type PlaceEntry<'a> = (&'a str, Pos2, Option<Color32>, Option<(Color32, usize)>);
            let mut place_stack: Vec<PlaceEntry<'_>> = vec![(root.as_str(), block.at, None, None)];
            while let Some((id, at, parent_tertiary, surround)) = place_stack.pop() {
                if !placed_ids.insert(id) {
                    continue;
                }
                let Some(measure) = measures.get(id) else {
                    continue;
                };
                let Some(block) = workspace.blocks.get(id) else {
                    continue;
                };
                let original = measure.colors[0];
                let depth = surround.map_or(0, |(color, depth)| {
                    if block.shadow || block.opcode == "procedures_prototype" {
                        depth
                    } else if color == original {
                        depth + 1
                    } else {
                        0
                    }
                });
                let mut visual = Arc::clone(measure);
                if let Some(settings) = zebra.filter(|_| depth % 2 != 0) {
                    let visual = Arc::make_mut(&mut visual);
                    let shade = |color| settings.zebra_color(color, depth);
                    visual.colors = visual.colors.map(shade);
                    visual.quaternary = shade(visual.quaternary);
                    visual.empty_color = shade(visual.empty_color);
                    // The CSS `filter` reaches each input's whole field group
                    // (`zebra-striping/userscript.js:28-41`), which includes the label glyphs,
                    // the dropdown chevron and the dropdown box, so those colours take the same
                    // `brightness() saturate()` transform as the block path.
                    visual.arrow_color = shade(visual.arrow_color);
                    for decoration in &mut visual.decorations {
                        match decoration {
                            Visual::Separator { color, .. } => *color = shade(*color),
                            Visual::Matrix { off, .. } => *off = shade(*off),
                            Visual::DropdownBox { fill, border, .. }
                            | Visual::ColorSwatch {
                                color: fill,
                                border,
                                ..
                            }
                            | Visual::Checkbox { fill, border, .. } => {
                                *fill = shade(*fill);
                                *border = shade(*border);
                            }
                            Visual::Text { color, .. } => *color = shade(*color),
                            // Multi-colour SVG field icons (green flag, rotate arrows) are left
                            // untinted; a single brightness/saturate on their fill would not match
                            // the CSS filter's per-pixel result.
                            Visual::Image { .. } => {}
                        }
                    }
                }
                let stroke = if block.opcode == "colour_picker" {
                    palette.get("colourPickerStroke")
                } else if renders_as_shadow(block) {
                    parent_tertiary.unwrap_or(visual.colors[2])
                } else {
                    visual.colors[2]
                };
                if visual.colors[2] != stroke {
                    Arc::make_mut(&mut visual).colors[2] = stroke;
                }
                // `Block.getColourTertiary()` (scratch-blocks core/block.js:799-806). A shadow block's
                // tertiary is overwritten with its parent's when it connects
                // (`core/block_svg.js:338-346`), which is what `updateColour` then strokes it with
                // (`core/block_render_svg_vertical.js:503-511`); a shadow colour picker still keeps
                // that tertiary even though it paints with `colourPickerStroke` (`:512-519`).
                let tertiary = if renders_as_shadow(block) {
                    parent_tertiary.unwrap_or(measure.colors[2])
                } else {
                    measure.colors[2]
                };
                let bounds = measure.outline.bounds().translate(at.to_vec2());
                let block_i_start = solid.indices.len() as u32;
                let block_t_start = text_scene.runs.len();
                let block_img_start = result.fallback_images.len();
                let mut item = PlacedBlock {
                    id: id.to_owned(),
                    at,
                    bounds,
                    ink: bounds.expand(CULL_MARGIN).union(measure.ink_bounds(at)),
                    index_range: block_i_start..block_i_start,
                    path_vertices: solid.vertices.len()..solid.vertices.len(),
                    run_range: block_t_start..block_t_start,
                    image_range: block_img_start..block_img_start,
                    measure: visual,
                    fingerprint: fingerprints.get(id).copied().unwrap_or(0),
                    tertiary,
                };
                script.bounds = script.bounds.union(item.bounds);
                let visual = &item.measure;
                let is_marker = marker.is_some_and(|(marker_id, _)| id == marker_id);
                // 前回と同じ測りで、色も変えていないブロックは、頂点と文字と画像を移すだけにする。
                let reused_block = if !is_marker && Arc::ptr_eq(&item.measure, measure) {
                    previous
                        .and_then(|(old, _)| old.block(id))
                        .filter(|placed| {
                            placed.fingerprint == item.fingerprint
                                && Arc::ptr_eq(&placed.measure, measure)
                        })
                } else {
                    None
                };
                if let Some(prev) = reused_block {
                    let (old, _) = previous.expect("reuse source");
                    let delta = at.to_vec2() - prev.at.to_vec2();
                    let span_end = old
                        .block_index
                        .get(id)
                        .and_then(|&(si, bi)| {
                            let script = &old.scripts[si];
                            if bi + 1 < script.blocks.len() {
                                Some(script.blocks[bi + 1].path_vertices.start)
                            } else {
                                Some(old.solid.script_vertex_ranges[si].end)
                            }
                        })
                        .unwrap_or(prev.path_vertices.end);
                    let v_start = solid.vertices.len();
                    if delta == Vec2::ZERO {
                        solid.vertices.extend_from_slice(
                            &old.solid.vertices[prev.path_vertices.start..span_end],
                        );
                    } else {
                        solid.vertices.extend(
                            old.solid.vertices[prev.path_vertices.start..span_end]
                                .iter()
                                .map(|v| {
                                    let mut v = *v;
                                    v.pos[0] += delta.x;
                                    v.pos[1] += delta.y;
                                    v
                                }),
                        );
                    }
                    solid.indices.extend(
                        old.solid.indices
                            [prev.index_range.start as usize..prev.index_range.end as usize]
                            .iter()
                            .map(|&index| index - prev.path_vertices.start as u32 + v_start as u32),
                    );
                    item.path_vertices.end = v_start + prev.path_vertices.len();
                    for run in &old.text.runs[prev.run_range.clone()] {
                        let label = &old.text.unique_strings[run.string_id as usize];
                        let string_id = if let Some(&sid) = string_ids.get(label.as_str()) {
                            sid
                        } else {
                            let sid = text_scene.unique_strings.len() as u32;
                            text_scene.unique_strings.push(label.clone());
                            string_ids.insert(label.clone(), sid);
                            sid
                        };
                        text_scene.runs.push(TextRun {
                            string_id,
                            world_pos: run.world_pos + delta,
                            world_size: run.world_size,
                            world_advance: run.world_advance,
                            color: run.color,
                            direction: run.direction,
                        });
                    }
                    for image in &old.fallback_images[prev.image_range.clone()] {
                        result.fallback_images.push(ImageInstance {
                            source: image.source.clone(),
                            rect: image.rect.translate(delta),
                            opacity,
                            flip_x: image.flip_x,
                        });
                    }
                } else {
                    triangulate_outline(
                        &visual.outline,
                        at.to_vec2(),
                        if is_marker {
                            palette.insertion_marker()
                        } else {
                            visual.colors[0]
                        },
                        if is_marker {
                            Stroke::NONE
                        } else {
                            Stroke::new(1.0, stroke)
                        },
                        &mut solid.vertices,
                        &mut solid.indices,
                        &mut scratch,
                    );
                    item.path_vertices.end = solid.vertices.len();
                    for (empty, offset) in &visual.empty {
                        triangulate_outline(
                            empty,
                            at.to_vec2() + *offset,
                            visual.empty_color,
                            Stroke::NONE,
                            &mut solid.vertices,
                            &mut solid.indices,
                            &mut scratch,
                        );
                    }
                    // Bake all solid decorations (separators, dropdown boxes, matrices, dropdown arrows)
                    // and collect deduplicated world-space text runs directly into the GPU batches.
                    for decoration in &visual.decorations {
                        match decoration {
                            Visual::Text {
                                text,
                                at: local_at,
                                size,
                                color,
                                direction,
                            } => {
                                if !text.is_empty() {
                                    let string_id =
                                        if let Some(&sid) = string_ids.get(text.as_str()) {
                                            sid
                                        } else {
                                            let sid = text_scene.unique_strings.len() as u32;
                                            text_scene.unique_strings.push(text.clone());
                                            string_ids.insert(text.clone(), sid);
                                            sid
                                        };
                                    text_scene.runs.push(TextRun {
                                        string_id,
                                        world_pos: *local_at + at.to_vec2(),
                                        world_size: *size,
                                        world_advance: cached_width(
                                            ctx,
                                            text,
                                            text_style.direction(*direction),
                                            &mut width_cache_guard,
                                        ),
                                        color: *color,
                                        direction: *direction,
                                    });
                                }
                            }
                            Visual::Separator { rect, color } => {
                                push_rect(
                                    &mut solid.vertices,
                                    &mut solid.indices,
                                    rect.translate(at.to_vec2()),
                                    *color,
                                );
                            }
                            Visual::DropdownBox { rect, fill, border } => {
                                push_rounded_rect(
                                    &mut solid.vertices,
                                    &mut solid.indices,
                                    rect.translate(at.to_vec2()),
                                    CORNER, // scratch-blocks/core/field_dropdown.js:142-143 (rx = ry = CORNER_RADIUS)
                                    *fill,
                                    Stroke::new(1.0, *border),
                                    &mut scratch,
                                    flatten,
                                );
                            }
                            Visual::ColorSwatch {
                                rect,
                                color,
                                border,
                            } => {
                                push_rounded_rect(
                                    &mut solid.vertices,
                                    &mut solid.indices,
                                    rect.translate(at.to_vec2()),
                                    rect.height() * 0.5,
                                    *color,
                                    Stroke::new(1.0, *border),
                                    &mut scratch,
                                    flatten,
                                );
                            }
                            Visual::Checkbox { rect, fill, border } => {
                                push_rounded_rect(
                                    &mut solid.vertices,
                                    &mut solid.indices,
                                    rect.translate(at.to_vec2()),
                                    2.0,
                                    *fill,
                                    Stroke::new(1.0, *border),
                                    &mut scratch,
                                    flatten,
                                );
                            }
                            Visual::Matrix {
                                at: local_at,
                                cells,
                                off,
                            } => {
                                push_matrix(
                                    &mut solid.vertices,
                                    &mut solid.indices,
                                    *local_at + at.to_vec2(),
                                    cells,
                                    *off,
                                    1.0,
                                );
                            }
                            Visual::Image {
                                source,
                                rect,
                                flip_x,
                            } => {
                                let world_rect = rect.translate(at.to_vec2());
                                if source == "dropdown-arrow.svg" {
                                    push_dropdown_arrow(
                                        &mut solid.vertices,
                                        &mut solid.indices,
                                        world_rect,
                                        1.0,
                                        visual.arrow_color,
                                        flatten,
                                    );
                                } else {
                                    result.fallback_images.push(ImageInstance {
                                        source: source.clone(),
                                        rect: world_rect,
                                        opacity,
                                        flip_x: *flip_x,
                                    });
                                }
                            }
                        }
                    }
                }

                place_stack.extend(measure.children.iter().rev().map(|(child, offset)| {
                    let surround = if block.next.as_ref() == Some(child) {
                        surround
                    } else {
                        Some((original, depth))
                    };
                    (child.as_str(), at + *offset, Some(tertiary), surround)
                }));
                item.index_range = block_i_start..solid.indices.len() as u32;
                item.run_range = block_t_start..text_scene.runs.len();
                item.image_range = block_img_start..result.fallback_images.len();
                result
                    .block_index
                    .insert(item.id.clone(), (result.scripts.len(), script.blocks.len()));
                script.blocks.push(item);
            }
            let v_end = solid.vertices.len();
            let i_end = solid.indices.len() as u32;
            let t_end = text_scene.runs.len();
            script.image_range = img_start..result.fallback_images.len();
            let chunks = build_chunks(&script, i_start, t_start);
            script.chunks = chunks;

            solid.script_vertex_ranges.push(v_start..v_end);
            solid.script_index_ranges.push(i_start..i_end);
            text_scene.script_run_ranges.push(t_start..t_end);

            result.bounds = Some(
                result
                    .bounds
                    .map_or(script.bounds, |bounds| bounds.union(script.bounds)),
            );
            result.scripts.push(script);
        }

        result.solid = Arc::new(solid);
        result.text = Arc::new(text_scene);
        result.spatial = SpatialGrid::build(&result.scripts);
        result
    }

    /// Translate one script's bounds, blocks, solid vertices, text runs, and images by `delta`
    /// (used by `Flyout::build` when positioning stacked toolbox templates).
    pub(crate) fn translate_script(&mut self, script_idx: usize, delta: Vec2) {
        if delta == Vec2::ZERO {
            return;
        }
        *self.visibility.get_mut() = Default::default();
        let script = &mut self.scripts[script_idx];
        script.bounds = script.bounds.translate(delta);
        for block in &mut script.blocks {
            block.at += delta;
            block.bounds = block.bounds.translate(delta);
            block.ink = block.ink.translate(delta);
        }
        for chunk in &mut script.chunks {
            chunk.bounds = chunk.bounds.translate(delta);
            chunk.ink = chunk.ink.translate(delta);
        }
        let img_range = script.image_range.clone();
        for img in &mut self.fallback_images[img_range] {
            img.rect = img.rect.translate(delta);
        }
        let solid = Arc::make_mut(&mut self.solid);
        let v_range = solid.script_vertex_ranges[script_idx].clone();
        for v in &mut solid.vertices[v_range] {
            v.pos[0] += delta.x;
            v.pos[1] += delta.y;
        }
        solid.revision = solid.revision.wrapping_add(1);
        if solid.translated_scripts.len() >= 128 {
            solid.translated_scripts.drain(..64);
        }
        solid.translated_scripts.push((solid.revision, script_idx));
        let text = Arc::make_mut(&mut self.text);
        let t_range = text.script_run_ranges[script_idx].clone();
        for run in &mut text.runs[t_range] {
            run.world_pos += delta;
        }
        text.revision = text.revision.wrapping_add(1);
        if text.translated_scripts.len() >= 128 {
            text.translated_scripts.drain(..64);
        }
        text.translated_scripts
            .push((text.revision, script_idx, delta));
    }

    /// Recompute global bounds and spatial hash grid after batch script translations.
    pub(crate) fn rebuild_spatial_index(&mut self) {
        self.bounds = self.scripts.iter().fold(None, |acc, s| {
            Some(acc.map_or(s.bounds, |b| b.union(s.bounds)))
        });
        self.spatial = SpatialGrid::build(&self.scripts);
    }

    pub fn block(&self, id: &str) -> Option<&PlacedBlock> {
        let &(script, block) = self.block_index.get(id)?;
        self.scripts.get(script)?.blocks.get(block)
    }

    pub fn script_index_of(&self, id: &str) -> Option<usize> {
        self.block_index.get(id).map(|&(script, _)| script)
    }

    /// Point hit-test restricted to `viewport` in workspace coordinates.
    ///
    /// A pointer can only select what it could have painted, so callers pass the visible viewport
    /// (which they already clip to). Stacks and blocks outside it are skipped without touching
    /// their geometry, keeping hit-testing O(visible).
    pub fn hit_in(&self, at: Pos2, viewport: Rect) -> Option<&PlacedBlock> {
        let candidates = self.spatial.query_point(at)?;
        for &(si, bi) in candidates.iter().rev() {
            let script = &self.scripts[si as usize];
            if !script.bounds.intersects(viewport) {
                continue;
            }
            let block = &script.blocks[bi as usize];
            if block.ink.intersects(viewport)
                && block.bounds.contains(at)
                && block.measure.outline.hit(at - block.at.to_vec2())
            {
                return Some(block);
            }
        }
        None
    }

    /// Visit intersecting blocks in cell traversal order. Each block belongs to the
    /// first cell shared by its bounds and the query, so multi-cell entries need no seen set.
    pub fn query_rect(&self, bounds: Rect) -> impl Iterator<Item = (&Id, &PlacedBlock)> {
        let bounds = bounds.expand(CULL_MARGIN);
        let (x0, x1, y0, y1) = SpatialGrid::cell_range(bounds);
        (y0..=y1).flat_map(move |y| {
            (x0..=x1).flat_map(move |x| {
                self.spatial
                    .cells
                    .get(&(x, y))
                    .into_iter()
                    .flatten()
                    .filter_map(move |&(si, bi)| {
                        let script = &self.scripts[si as usize];
                        let block = &script.blocks[bi as usize];
                        if !block.bounds.intersects(bounds) {
                            return None;
                        }
                        let (bx, _, by, _) = SpatialGrid::cell_range(block.bounds);
                        (x == x0.max(bx) && y == y0.max(by)).then_some((&script.root, block))
                    })
            })
        })
    }

    /// Chunks whose ink intersects `viewport`, in painting order.
    ///
    /// One entry per [`CHUNK_BLOCKS`]-sized run, so a 2,000-block stack that fills the screen yields
    /// a handful of entries per frame instead of 2,000.
    pub fn visible_chunks<'a>(&'a self, viewport: Rect) -> Vec<(&'a Script, &'a Chunk)> {
        let mut out = Vec::new();
        for script in &self.scripts {
            if !script.bounds.intersects(viewport) {
                continue;
            }
            for chunk in &script.chunks {
                if chunk.ink.intersects(viewport) {
                    out.push((script, chunk));
                }
            }
        }
        out
    }
}

#[derive(Clone)]
pub(crate) enum Token {
    Label(String),
    Arg(Box<Arg>),
}

#[derive(Default)]
pub(crate) struct Row {
    pub inline: Vec<Token>,
    pub statement: Option<String>,
    align: RowAlign,
}

fn interpolate(message: &str, args: &[Arg]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = message;
    let mut label = String::new();
    while let Some((text, tail)) = rest.split_once('%') {
        label.push_str(text);
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if let Some(arg) = tail[..digits]
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| args.get(i))
        {
            if !label.trim().is_empty() {
                tokens.push(Token::Label(label.trim().to_owned()));
            }
            label.clear();
            tokens.push(Token::Arg(Box::new(arg.clone())));
            rest = &tail[digits..];
        } else if let Some(tail) = tail.strip_prefix('%') {
            label.push('%');
            rest = tail;
        } else {
            label.push('%');
            rest = tail;
        }
    }
    label.push_str(rest);
    if !label.trim().is_empty() {
        tokens.push(Token::Label(label.trim().to_owned()));
    }
    tokens
}

fn output_index_label_number(name: &str) -> Option<usize> {
    for prefix in ["OUTIDXOPEN", "OUTIDXCLOSE", "OUTINDEX"] {
        if let Some(rest) = name.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.bytes().all(|byte| byte.is_ascii_digit())
        {
            return rest.parse().ok();
        }
    }
    None
}

fn output_target_is_indexed(block: &Block, workspace: &Workspace, index: usize) -> bool {
    let Some(variable) = block.fields.get(&format!("OUT{index}")) else {
        return false;
    };
    workspace
        .variables
        .values()
        .find(|candidate| candidate.name == variable.text)
        .is_some_and(|candidate| candidate.kind == "list" || candidate.kind.starts_with("array:"))
}

pub(crate) fn ez_checkbox_input(block: &Block, arg: &Arg, workspace: &Workspace) -> bool {
    if block.opcode.starts_with("ez_builtin_")
        && arg.kind == "input_value"
        && permits_boolean_only(&arg.check)
        && arg.name.starts_with("P_")
    {
        return true;
    }
    // 自作関数の呼び出しでは、真偽値の影ブロックをチェックボックスとして出す。
    block.opcode.starts_with("ez_call_")
        && arg.name.starts_with("ARG")
        && block
            .inputs
            .get(&arg.name)
            .and_then(|input| input.shadow.as_ref())
            .and_then(|id| workspace.blocks.get(id))
            .is_some_and(|child| child.opcode == "ez_bool")
}

fn ez_checkbox_field(input_name: &str) -> String {
    let name = input_name.strip_prefix("P_").unwrap_or(input_name);
    format!("B_{name}")
}

fn ez_checkbox_checked(workspace: &Workspace, block: &Block, input_name: &str) -> bool {
    let field = ez_checkbox_field(input_name);
    if let Some(field) = block.fields.get(&field) {
        return field.text == "true";
    }
    block
        .inputs
        .get(input_name)
        .and_then(|input| input.shadow.as_ref())
        .and_then(|shadow| workspace.blocks.get(shadow))
        .and_then(|shadow| shadow.fields.get("VALUE"))
        .is_some_and(|field| field.text == "true")
}

fn non_default_number(block: &Block, workspace: &Workspace, name: &str, default: f64) -> bool {
    block
        .inputs
        .get(name)
        .and_then(|input| input.visible())
        .and_then(|id| workspace.blocks.get(id))
        .is_some_and(|input| {
            input.opcode != "math_number"
                || input
                    .fields
                    .get("NUM")
                    .and_then(|field| field.text.parse::<f64>().ok())
                    != Some(default)
        })
}

fn hide_ez_arg(block: &Block, workspace: &Workspace, arg: &Arg) -> bool {
    if let Some(index) = output_index_label_number(&arg.name) {
        return !output_target_is_indexed(block, workspace, index);
    }
    if let Some(rest) = arg.name.strip_prefix("OUTHOW")
        && !rest.is_empty()
        && rest.bytes().all(|byte| byte.is_ascii_digit())
        && (block.opcode.starts_with("ez_builtin_rotate_")
            || block.opcode.starts_with("ez_builtin_bezier_"))
    {
        return block
            .fields
            .get(&arg.name)
            .is_none_or(|field| field.text == "set");
    }
    if matches!(arg.name.as_str(), "P_speed" | "L_SPEED")
        && (block.opcode.starts_with("ez_builtin_easing_")
            || block.opcode.starts_with("ez_builtin_batch_easing_"))
    {
        return !non_default_number(block, workspace, "P_speed", 1.0)
            && block
                .fields
                .get("F_kind")
                .is_some_and(|field| field.text != "Elastic");
    }
    if arg.name == "P_length" && block.opcode.starts_with("ez_builtin_shockwave_") {
        return true;
    }
    if matches!(arg.name.as_str(), "P_grid" | "L_GRID_PERCENT")
        && block.opcode.starts_with("ez_builtin_shockwave_")
    {
        return !non_default_number(block, workspace, "P_grid", 0.0)
            && block
                .fields
                .get("F_shape")
                .is_some_and(|field| !field.text.starts_with("grid:"));
    }
    if matches!(arg.name.as_str(), "P_offset_power" | "L_OFFSET_POWER")
        && block.opcode.starts_with("ez_builtin_batch_easing_")
    {
        return !non_default_number(block, workspace, "P_offset_power", 1.0)
            && block
                .fields
                .get("F_order")
                .is_some_and(|field| !matches!(field.text.as_str(), "curve_in" | "curve_out"));
    }
    false
}

pub(crate) fn rows(
    block: &Block,
    def: &Definition,
    workspace: &Workspace,
    debugger_blocks: bool,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut inline = Vec::new();
    let mut tokens: Vec<(Token, RowAlign)> = Vec::new();
    if matches!(
        block.opcode.as_str(),
        "procedures_call" | "procedures_prototype" | "procedures_declaration"
    ) {
        let proccode = block
            .mutation
            .as_ref()
            .and_then(|m| m.attr("proccode"))
            .unwrap_or("block");
        // `api.js:527-538`: the call block renders the addon block's localized display name
        // instead of its procedure code.
        let code = if block.opcode == "procedures_call" && debugger_blocks {
            rw_addons::debugger::addon_block_display(proccode).unwrap_or(proccode)
        } else {
            proccode
        };
        let ids = block.argument_ids();
        let mut args = ids.iter();
        for part in parse_proccode(code) {
            match part {
                ProcPart::Label(text) => {
                    tokens.push((Token::Label(text), RowAlign::Left));
                }
                ProcPart::Arg(kind) => {
                    if let Some(id) = args.next() {
                        tokens.push((
                            Token::Arg(Box::new(Arg {
                                kind: "input_value".to_owned(),
                                name: id.clone(),
                                check: if kind == 'b' {
                                    Value::from("Boolean")
                                } else {
                                    Value::Null
                                },
                                ..Arg::default()
                            })),
                            RowAlign::Left,
                        ));
                    }
                }
            }
        }
    } else if def.rows.is_empty() {
        tokens.push((Token::Label(block.opcode.replace('_', " ")), RowAlign::Left));
        for name in block.fields.keys() {
            tokens.push((
                Token::Arg(Box::new(Arg {
                    kind: "field_input".into(),
                    name: name.clone(),
                    ..Arg::default()
                })),
                RowAlign::Left,
            ));
        }
    } else {
        for (raw_msg, args, align) in &def.rows {
            let resolved = message(raw_msg);
            for token in interpolate(&resolved, args) {
                if matches!(&token, Token::Arg(arg) if hide_ez_arg(block, workspace, arg)) {
                    continue;
                }
                tokens.push((token, *align));
            }
        }
    }
    for name in block.inputs.keys() {
        let fallback = Arg {
            name: name.clone(),
            kind: if block.inputs[name].statement {
                "input_statement"
            } else {
                "input_value"
            }
            .into(),
            ..Arg::default()
        };
        if hide_ez_arg(block, workspace, &fallback) {
            continue;
        }
        if !tokens
            .iter()
            .any(|(token, _)| matches!(token, Token::Arg(arg) if arg.name == *name))
        {
            tokens.push((Token::Arg(Box::new(fallback)), RowAlign::Left));
        }
    }
    let mut row_align = RowAlign::Left;
    for (token, align) in tokens {
        match token {
            Token::Arg(arg) if arg.kind == "input_statement" => {
                if !inline.is_empty() {
                    rows.push(Row {
                        inline: std::mem::take(&mut inline),
                        statement: None,
                        align: row_align,
                    });
                    row_align = RowAlign::Left;
                }
                rows.push(Row {
                    inline: Vec::new(),
                    statement: Some(arg.name),
                    align: RowAlign::Left,
                });
            }
            Token::Arg(ref arg) if arg.kind == "input_dummy" => {}
            other => {
                if align != RowAlign::Left {
                    row_align = align;
                }
                inline.push(other);
            }
        }
    }
    if !inline.is_empty() || rows.is_empty() {
        rows.push(Row {
            inline,
            statement: None,
            align: row_align,
        });
    }
    rows
}

/// Outer-edge padding for reporters based on `SHAPE_IN_SHAPE_PADDING`
/// (`scratch-blocks/core/block_render_svg_vertical.js:448-467`).
fn output_padding(outer: Shape, inner: Option<Shape>, height: f32, m: BlockMetrics) -> f32 {
    let p = m.scale.padding;
    match (outer, inner) {
        (Shape::Boolean, Some(Shape::Boolean)) => 2.0 * GRID_UNIT * p, // 8wu (block_render_svg_vertical.js:452)
        (Shape::Boolean, None) => 5.0 * GRID_UNIT * p, // 20wu (block_render_svg_vertical.js:451)
        (Shape::Boolean, _) => 5.0 * GRID_UNIT * p + (height - m.reporter_height).max(0.0) / 2.0,
        (Shape::Round, Some(Shape::Round)) => 1.0 * GRID_UNIT * p, // 4wu (block_render_svg_vertical.js:459)
        (Shape::Round, Some(Shape::Square)) => 2.0 * GRID_UNIT * p, // 8wu (block_render_svg_vertical.js:460)
        (Shape::Round, _) => 3.0 * GRID_UNIT * p, // 12wu (block_render_svg_vertical.js:457-458)
        (Shape::Square, _) => 2.0 * GRID_UNIT * p, // 8wu (block_render_svg_vertical.js:463-466)
        _ => m.padding,
    }
}

/// High-contrast `quaternary` color table matching
/// `scratch-gui/src/lib/themes/blocks/high-contrast.js:13-82,135-140`.
fn high_contrast_quaternary(category: &str, primary: Color32) -> Color32 {
    match category {
        "motion" => Color32::from_rgb(0xCC, 0xE1, 0xFF), // high-contrast.js:17
        "looks" => Color32::from_rgb(0xEE, 0xE5, 0xFF),  // high-contrast.js:23
        "sounds" => Color32::from_rgb(0xFF, 0xCC, 0xFF), // high-contrast.js:29
        "control" => Color32::from_rgb(0xFF, 0xE3, 0xB3), // high-contrast.js:35
        "event" => Color32::from_rgb(0xFF, 0xF2, 0xCC),  // high-contrast.js:41
        "sensing" => Color32::from_rgb(0xC2, 0xE2, 0xF0), // high-contrast.js:47
        "pen" => Color32::from_rgb(0xA3, 0xF5, 0xDE),    // high-contrast.js:53
        "operators" => Color32::from_rgb(0xDA, 0xF1, 0xDA), // high-contrast.js:59
        "data" => Color32::from_rgb(0xFF, 0xE5, 0xCC),   // high-contrast.js:65
        "data_lists" => Color32::from_rgb(0xFF, 0xDD, 0xCC), // high-contrast.js:71
        "more" => Color32::from_rgb(0xFF, 0xE5, 0xEA),   // high-contrast.js:77
        "addons" => Color32::from_rgb(0x9E, 0xE2, 0xDB), // high-contrast.js:82
        _ => {
            // Custom extensions lighten primary by blending 60% white (high-contrast.js:135-140).
            let mix = |c: u8| ((c as f32) * 0.4 + 255.0 * 0.6).round() as u8;
            Color32::from_rgb(mix(primary.r()), mix(primary.g()), mix(primary.b()))
        }
    }
}

/// Fast O(1) display label resolution for dropdown/variable fields without allocating and sorting
/// hundreds of costumes/variables per block.
pub(crate) fn resolve_menu_label(
    workspace: &Workspace,
    block: &Block,
    arg: &Arg,
    field: Option<&crate::model::Field>,
    value: &str,
    choices: &impl Fn(&Block, &Arg) -> Vec<(String, String)>,
) -> String {
    if arg.kind == "field_variable" {
        if let Some(var) = workspace.variables.get(value) {
            return var.name.clone();
        }
        if let Some(f) = field {
            return f.text.clone();
        }
    }
    // Check static options directly from arg.options JSON without allocating a Vec.
    if let Some(arr) = arg.options.as_array() {
        let mut first_valid: Option<String> = None;
        for opt in arr {
            if let Some(pair) = opt.as_array()
                && let Some(raw_label) = pair.first().and_then(Value::as_str)
            {
                let is_callback = matches!(pair.get(1), Some(Value::Null));
                if is_callback {
                    continue;
                }
                let label = message(raw_label);
                if first_valid.is_none() {
                    first_valid = Some(label.clone().into_owned());
                }
                match pair.get(1) {
                    Some(Value::String(v)) if v == value => return label.into_owned(),
                    Some(other) if value_text(other) == value => return label.into_owned(),
                    None if value.is_empty() => return label.into_owned(),
                    _ => {}
                }
            }
        }
        if arg.dynamic_menu.is_empty() {
            if let Some(f) = field {
                return f.text.clone();
            }
            if let Some(first) = first_valid {
                return first;
            }
            return value.to_owned();
        }
    }
    // Dynamic menus with localized canonical values (`sensing_of` properties, backdropsMenu):
    if arg.dynamic_menu == "properties" {
        let key = match value {
            "backdrop #" => Some("SENSING_OF_BACKDROPNUMBER"),
            "backdrop name" => Some("SENSING_OF_BACKDROPNAME"),
            "volume" => Some("SENSING_OF_VOLUME"),
            "x position" => Some("SENSING_OF_XPOSITION"),
            "y position" => Some("SENSING_OF_YPOSITION"),
            "direction" => Some("SENSING_OF_DIRECTION"),
            "costume #" => Some("SENSING_OF_COSTUMENUMBER"),
            "costume name" => Some("SENSING_OF_COSTUMENAME"),
            "size" => Some("SENSING_OF_SIZE"),
            _ => None,
        };
        if let Some(msg_key) = key {
            return block_msg_or(msg_key, value).into_owned();
        }
    } else if arg.dynamic_menu == "backdropsMenu" {
        let key = match value {
            "next backdrop" => Some("LOOKS_NEXTBACKDROP"),
            "previous backdrop" => Some("LOOKS_PREVIOUSBACKDROP"),
            "random backdrop" => Some("LOOKS_RANDOMBACKDROP"),
            _ => None,
        };
        if let Some(msg_key) = key {
            return block_msg_or(msg_key, value).into_owned();
        }
    }
    // Dynamic menu: all remaining dynamic entries have label == value, so an explicit field.text is exact.
    if let Some(f) = field {
        return f.text.clone();
    }
    // Fallback (rare: flyout or block missing field)
    let options = choices(block, arg);
    options
        .iter()
        .find(|(_, v)| v != CALLBACK_OPTION_VALUE && v == value)
        .map(|(s, _)| s.to_owned())
        .or_else(|| {
            options
                .iter()
                .find(|(_, v)| v != CALLBACK_OPTION_VALUE)
                .map(|(s, _)| s.to_owned())
        })
        .unwrap_or_else(|| value.to_owned())
}

fn cached_width(
    ctx: &Context,
    text: &str,
    style: TextStyle,
    cache: &mut FxHashMap<String, f32>,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    // The shaped width can differ per direction (a trailing space advances differently inside a
    // bidi embedding, scratch-blocks/core/field.js:641-648), so only runs without a direction
    // override share the plain-text cache entry.
    let key = if style.direction.is_none() {
        text.to_owned()
    } else {
        format!("{text}\u{0}{}", style.resolved_direction().is_rtl())
    };
    if let Some(&w) = cache.get(&key) {
        return w;
    }
    let w = text::measure_width(ctx, text, style);
    if text.len() <= 256 {
        cache.insert(key, w);
    }
    w
}

impl Measure {
    #[allow(clippy::too_many_arguments)]
    fn new(
        ctx: &Context,
        id: &str,
        block: &Block,
        def: &Definition,
        workspace: &Workspace,
        definitions: &Definitions,
        palette: Palette,
        settings: Option<&rw_addons::SettingsStore>,
        text_style: TextStyle,
        measured: &FxHashMap<&str, Arc<Measure>>,
        width_cache: &mut FxHashMap<String, f32>,
        choices: &impl Fn(&Block, &Arg) -> Vec<(String, String)>,
        rtl: bool,
        debugger_blocks: bool,
        flatten: Flatten,
    ) -> Self {
        let square_setting = match block.opcode.as_str() {
            "text" | "argument_editor_string_number" => Some("text"),
            "math_number"
            | "math_integer"
            | "math_whole_number"
            | "math_positive_number"
            | "math_angle"
            | "note" => Some("number"),
            "colour_picker" => Some("color"),
            _ => None,
        };
        let square = settings.is_some_and(|settings| {
            settings.enabled("editor-square-inputs")
                && square_setting
                    .is_some_and(|key| settings.bool_setting("editor-square-inputs", key))
        });
        let shape = if square {
            Shape::Square
        } else {
            block.shape(definitions)
        };
        let shadow_field = renders_as_shadow(block);
        let input_text = block.opcode == "text"
            || block.opcode == "note"
            || block.opcode.starts_with("math_")
            || block.opcode.starts_with("argument_editor_")
            || def.category == "textfield";
        let define_hat = block.opcode == "procedures_definition";
        let shape_scale = settings.map_or(
            rw_addons::theme::ShapeScale::DEFAULT,
            rw_addons::SettingsStore::shape_scale,
        );
        let m = BlockMetrics::from(shape_scale);
        let cat_ears = (settings
            .and_then(rw_addons::SettingsStore::cat_blocks)
            .is_some()
            && (define_hat || shape == Shape::Hat))
            .then_some(crate::geometry::CatEars::Up);
        // scratch-gui addons/api.js:503-525 (`BlockSvg.prototype.updateColour`): a
        // `procedures_call` whose procedure code belongs to an addon block takes the addon
        // category's colours (`theme.getBlockColors().addons`) instead of `more`.
        let addon_block = block.opcode == "procedures_call"
            && debugger_blocks
            && block
                .mutation
                .as_ref()
                .and_then(|m| m.attr("proccode"))
                .is_some_and(rw_addons::debugger::is_addon_block);
        let mut colors = if addon_block {
            palette.category("addons")
        } else {
            palette.block(def)
        };
        let block_colors = settings.and_then(|settings| {
            if addon_block {
                return settings.block_colors("addons", None);
            }
            let ext_override = if def.extension
                && def.category != "addons"
                && def.category != "a-b"
                && settings
                    .color_setting("editor-theme3", "Pen-color")
                    .is_none()
            {
                Some(colors[0])
            } else {
                None
            };
            settings.block_colors(&def.category, ext_override)
        });
        let field_colors = settings.and_then(rw_addons::SettingsStore::field_colors);
        let theme3_text_mode = settings
            .filter(|s| s.enabled("editor-theme3"))
            .map(|s| s.string_setting("editor-theme3", "text"));
        let colored_text_mode = matches!(theme3_text_mode, Some("colorOnWhite" | "colorOnBlack"));
        let is_high_contrast = palette.get("text") == Color32::BLACK;
        let mut empty_color = colors[2];
        // Three and Dark themes use tertiary (`colors[2]`) as `quaternary` for open dropdown fill
        // (scratch-gui/src/lib/themes/blocks/three.js, dark.js); HighContrast defines explicit light
        // `quaternary` colors (scratch-gui/src/lib/themes/blocks/high-contrast.js:13-82).
        let mut quaternary = if is_high_contrast {
            high_contrast_quaternary(&def.category, colors[0])
        } else {
            colors[2]
        };
        if let Some(custom) = block_colors {
            colors = [custom.primary, custom.secondary, custom.tertiary];
            quaternary = custom.quaternary;
            empty_color = if colored_text_mode {
                custom.quaternary
            } else {
                custom.tertiary
            };
        }
        if input_text {
            colors
                .fill(field_colors.map_or_else(|| palette.get("textField"), |custom| custom.input));
            quaternary = colors[0];
            empty_color = colors[2];
        } else if block.opcode == "colour_picker" {
            colors[0] = block
                .fields
                .get("COLOUR")
                .and_then(|f| parse_color(&f.text))
                .unwrap_or(Color32::RED);
        } else if shadow_field {
            colors[0] = colors[1];
        }
        // 影でない文字入力の欄は CSS の `.blocklyEditableText>.blocklyEditableLabel` で白文字になる
        // (scratch-blocks/core/field_textinput.js:120-122, core/css.js:482-489)。
        let text_color = if input_text {
            if block.shadow {
                field_colors
                    .map_or_else(|| palette.get("textFieldText"), |custom| custom.input_text)
            } else {
                palette.get("text")
            }
        } else {
            block_colors.map_or_else(|| palette.get("text"), |custom| custom.text)
        };
        // Dropdown chevron color:
        // - White (`dropdown-arrow.svg`) by default on colored blocks (`scratch-blocks/media/dropdown-arrow.svg`)
        // - Black (`#000`) under High Contrast (`scratch-gui/src/lib/themes/blocks/high-contrast-media/blocks-media/dropdown-arrow.svg`)
        // - `textFieldText` (`#575E75` light / `#E5E5E5` dark / `#000` HC) on `field_numberdropdown` (`scratch-blocks/core/field_textdropdown.js:99`)
        let arrow_color = if field_colors.is_some_and(|fc| fc.dark_icons)
            || input_text
            || is_high_contrast
            || text_color == Color32::BLACK
        {
            text_color
        } else {
            Color32::WHITE
        };
        let dropdown_fill = if matches!(
            theme3_text_mode,
            Some("black" | "colorOnWhite" | "colorOnBlack")
        ) {
            quaternary
        } else {
            colors[0]
        };
        let rows = rows(block, def, workspace, debugger_blocks);
        let has_mouth = rows.iter().any(|row| row.statement.is_some());
        // Block labels live in Scratch Blocks' RTL block, so they take the block's own direction
        // (a plain `\u202B` RTL embedding covers them; only editable `math_number` fields get the
        // LTR exception, see [`block_field_direction`]).
        let label_direction = block_field_label_direction(rtl);
        let mut width = if has_mouth {
            m.mouth_width
        } else if shape == Shape::Hat {
            START_HAT_MIN_WIDTH * shape_scale.padding.max(1.0)
        } else if shape.reporter() {
            if shadow_field {
                m.shadow_width
            } else {
                m.reporter_width
            }
        } else {
            m.stack_width
        };
        let mut y = 0.0;
        let mut mouths = Vec::new();
        let mut children = Vec::new();
        let mut empty = Vec::new();
        let mut ports = Vec::new();
        let mut fields = Vec::new();
        let mut decorations = Vec::new();
        struct AlignedRow {
            align: RowAlign,
            row_end: f32,
            decorations: Range<usize>,
            fields: Range<usize>,
            children: Range<usize>,
        }
        let mut inherited_width: f32 = 0.0;
        let mut aligned_rows: Vec<AlignedRow> = Vec::new();
        if define_hat {
            // Scratch Blocks renders `procedures_definition` on a single inline row:
            // `[leading label (e.g. "define")] [custom_block prototype] [trailing label (e.g. "を定義")]`
            let raw_msg = def
                .rows
                .first()
                .map(|(m, _, _)| m.as_str())
                .unwrap_or("%{BKY_PROCEDURES_DEFINITION}");
            let resolved = message(raw_msg);
            let (leading, trailing) = match resolved.split_once("%1") {
                Some((l, t)) => (l.trim(), t.trim()),
                None => (resolved.trim(), ""),
            };
            let child = block
                .inputs
                .get("custom_block")
                .and_then(|i| i.visible())
                .and_then(|cid| measured.get(cid.as_str()).map(|m| (cid, m)));
            let proto_w = child.map_or(m.stack_width, |(_, cm)| cm.stack_width);
            let proto_h = child.map_or(m.stack_height, |(_, cm)| cm.outline.size.y);
            let body_h = (proto_h + 16.0 * shape_scale.padding).max(m.stack_height);
            // Match `block_render_svg_vertical.js`: the prototype connects at `cursorY = 0`
            // (directly below the 20px top hat arc, leaving 16px beneath `proto_h` for its
            // 8px bottom notch + 8px padding) and labels sit at `MIN_STATEMENT_INPUT_HEIGHT` (24px).
            let cy = m.mouth_height;
            let mut x = m.padding;
            if !leading.is_empty() {
                decorations.push(Visual::Text {
                    text: leading.to_owned(),
                    // scratch-blocks/core/field_label.js:90, block_render_svg_vertical.js:378
                    at: pos2(x, cy + FIELD_TOP_PADDING),
                    size: text_style.size,
                    color: text_color,
                    direction: label_direction,
                });
                x += cached_width(
                    ctx,
                    leading,
                    text_style.direction(label_direction),
                    width_cache,
                ) + m.padding;
            }
            if let Some((child_id, _)) = child {
                children.push((child_id.clone(), vec2(x, 0.0)));
            }
            ports.push(Port {
                socket: Socket::Input(id.to_owned(), "custom_block".into()),
                at: pos2(x, cy),
                statement: true,
                check: Value::Null,
            });
            x += proto_w;
            // `renderDefineBlock_` places a trailing label (locales whose message is `%1 …`) at
            // `rightSide + 3 * SEP_SPACE_X`, where `rightSide` is the prototype's edge plus
            // `DEFINE_BLOCK_PADDING_RIGHT` (8) minus `DEFINE_HAT_CORNER_RADIUS` (20), so 12wu after
            // the prototype. The painted edge ends `fieldWidth + 24wu` after the prototype
            // (core/block_render_svg_vertical.js:1606-1621).
            if !trailing.is_empty() {
                x += 1.5 * m.padding;
                decorations.push(Visual::Text {
                    text: trailing.to_owned(),
                    // scratch-blocks/core/field_label.js:90, block_render_svg_vertical.js:378
                    at: pos2(x, cy + FIELD_TOP_PADDING),
                    size: text_style.size,
                    color: text_color,
                    direction: label_direction,
                });
                x += cached_width(
                    ctx,
                    trailing,
                    text_style.direction(label_direction),
                    width_cache,
                ) + 0.5 * m.padding;
            }
            // The **painted** right edge is `statementEdge + protoWidth + DEFINE_BLOCK_PADDING_RIGHT`
            // (core/block_render_svg_vertical.js:1603-1618); `MIN_BLOCK_X_WITH_STATEMENT` only floors
            // the *unconnected* case and the block's bbox (`this.width`, `computeRightEdge_`). Using
            // the 160wu floor as the outline width left a large empty area right of a short
            // prototype, which is bug #1208.
            let define_edge = if child.is_some() {
                x + m.padding
            } else {
                width.max(x + m.padding)
            };
            // `stack_width` still reports `max(MIN_BLOCK_X_WITH_STATEMENT, statementEdge + proto)`
            // so the flyout hit box, insertion markers and cleanup match `getHeightWidth()`.
            inherited_width = inherited_width.max(m.mouth_width);
            width = define_edge;
            y = body_h;
        } else {
            for (index, row) in rows.iter().enumerate() {
                let following = rows.get(index + 1);
                if let Some(name) = &row.statement {
                    let child = block
                        .inputs
                        .get(name)
                        .and_then(|i| i.visible())
                        .and_then(|id| measured.get(id.as_str()).map(|cm| (id, cm)));
                    let has_bottom_notch = child.is_none_or(|(_, cm)| cm.tail_has_next);
                    let height = child.map_or(m.mouth_height, |(_, cm)| {
                        (cm.stack_height
                            - if has_bottom_notch {
                                m.notch_height
                            } else {
                                0.0
                            })
                        .max(m.mouth_height)
                    });
                    if let Some((child_id, cm)) = child {
                        children.push((child_id.clone(), vec2(m.mouth_edge, y)));
                        inherited_width = inherited_width.max(m.mouth_edge + cm.stack_width);
                    }
                    ports.push(Port {
                        socket: Socket::Input(id.to_owned(), name.clone()),
                        at: pos2(m.mouth_edge + m.notch, y),
                        statement: true,
                        check: Value::Null,
                    });
                    if define_hat {
                        width = if let Some((_, cm)) = child {
                            m.mouth_edge + cm.stack_width + m.padding
                        } else {
                            width + m.padding
                        };
                        y += height + 16.0 * shape_scale.padding;
                    } else {
                        mouths.push(Mouth {
                            top: y,
                            height,
                            edge: m.mouth_edge,
                            bottom_notch: has_bottom_notch,
                        });
                        y += height;
                        if following.is_none_or(|row| row.statement.is_some()) {
                            y += m.mouth_foot;
                        }
                    }
                    continue;
                }
                let after_mouth = index > 0 && rows[index - 1].statement.is_some();
                let mut height = if shape.reporter() {
                    if shadow_field {
                        m.shadow_height
                    } else if def.extension {
                        m.reporter_height + m.padding
                    } else {
                        m.reporter_height
                    }
                } else if after_mouth {
                    m.mouth_foot
                } else if def.extension && shape.previous() {
                    m.stack_height + m.padding
                } else {
                    m.stack_height
                };
                if !row.inline.is_empty() {
                    height = height.max(text_style.size + m.row_padding);
                }
                let input = |arg: &Arg| {
                    let child = block
                        .inputs
                        .get(&arg.name)
                        .and_then(|i| i.visible())
                        .and_then(|child| measured.get(child.as_str()).map(|cm| (child, cm)));
                    let shape = child.map_or_else(
                        || {
                            if permits_boolean_only(&arg.check) {
                                Shape::Boolean
                            } else {
                                Shape::Round
                            }
                        },
                        |(_, cm)| cm.outline.shape,
                    );
                    let empty_width = match shape {
                        Shape::Square => INPUT_SHAPE_SQUARE_WIDTH, // scratch-blocks/core/block_render_svg_vertical.js:297,938
                        Shape::Boolean => INPUT_SHAPE_HEXAGONAL_WIDTH, // scratch-blocks/core/block_render_svg_vertical.js:276,936
                        _ => INPUT_SHAPE_ROUND_WIDTH, // scratch-blocks/core/block_render_svg_vertical.js:318,940
                    };
                    let size = child.map_or(
                        vec2(empty_width * shape_scale.padding, m.socket_height),
                        |(_, cm)| vec2(cm.stack_width, cm.stack_height),
                    );
                    (child, shape, size)
                };
                let is_value_slot = |arg: &Arg| {
                    arg.kind == "input_value"
                        || (arg.kind == "field_dropdown"
                            && !block.fields.contains_key(&arg.name)
                            && block
                                .inputs
                                .get(&arg.name)
                                .and_then(|i| i.visible())
                                .is_some())
                };
                for token in &row.inline {
                    if let Token::Arg(arg) = token {
                        height = height.max(if is_value_slot(arg) {
                            input(arg).2.y + m.row_padding
                        } else {
                            arg.height
                        });
                    }
                }
                let padding = |token: Option<&Token>| {
                    if !shape.reporter() || shadow_field {
                        return m.padding;
                    }
                    if let Some(Token::Arg(arg)) =
                        token.filter(|t| matches!(t, Token::Arg(a) if is_value_slot(a)))
                    {
                        let (_, inner, size) = input(arg);
                        output_padding(shape, Some(inner), size.y + m.row_padding, m)
                    } else {
                        output_padding(shape, None, height, m)
                    }
                };
                let dec_start = decorations.len();
                let field_start = fields.len();
                let child_start = children.len();
                let mut x = padding(row.inline.first());
                // The leading icon occupies one extra grid unit on extension reporters.
                // scratch-blocks/core/block_render_svg_vertical.js:658-665,1281-1285
                if def.extension && shape.reporter() && index == 0 {
                    x += GRID_UNIT;
                }
                let cy = y + height / 2.0;
                let mut previous_editable = false;
                for (i, token) in row.inline.iter().enumerate() {
                    match token {
                        Token::Label(text) => {
                            let text = block_field_display_text(text);
                            decorations.push(Visual::Text {
                                text: text.to_string(),
                                // scratch-blocks/core/field_label.js:90, block_render_svg_vertical.js:378
                                at: pos2(x, cy + FIELD_TOP_PADDING),
                                size: text_style.size,
                                color: text_color,
                                direction: label_direction,
                            });
                            x += cached_width(
                                ctx,
                                &text,
                                text_style.direction(label_direction),
                                width_cache,
                            );
                            previous_editable = false;
                        }
                        Token::Arg(arg) if is_value_slot(arg) => {
                            previous_editable = false;
                            if shape.previous() {
                                // scratch-blocks/core/block_render_svg_vertical.js:409,901
                                x = x.max(m.input_and_field_min_x);
                            }
                            let checkbox = ez_checkbox_input(block, arg, workspace)
                                && block
                                    .inputs
                                    .get(&arg.name)
                                    .and_then(|input| input.active.as_ref())
                                    .is_none();
                            ports.push(Port {
                                socket: Socket::Input(id.to_owned(), arg.name.clone()),
                                at: pos2(x, cy),
                                statement: false,
                                check: arg.check.clone(),
                            });
                            if checkbox {
                                const CHECKBOX_SIDE: f32 = 12.0;
                                let rect = Rect::from_center_size(
                                    pos2(x + CHECKBOX_SIDE * 0.5, cy),
                                    Vec2::splat(CHECKBOX_SIDE),
                                );
                                let checked = ez_checkbox_checked(workspace, block, &arg.name);
                                decorations.push(Visual::Checkbox {
                                    rect,
                                    fill: if checked { colors[2] } else { Color32::WHITE },
                                    border: colors[2],
                                });
                                if checked {
                                    decorations.push(Visual::Text {
                                        text: "✓".to_owned(),
                                        at: pos2(rect.left() + 1.5, cy + FIELD_TOP_PADDING),
                                        size: text_style.size,
                                        color: Color32::WHITE,
                                        direction: label_direction,
                                    });
                                }
                                let mut hit = arg.as_ref().clone();
                                hit.kind = "field_checkbox".to_owned();
                                hit.name = ez_checkbox_field(&arg.name);
                                fields.push(FieldHit { arg: hit, rect });
                                x += CHECKBOX_SIDE + 2.0;
                            } else {
                                let (child, slot_shape, size) = input(arg);
                                let offset = vec2(x, cy - size.y / 2.0);
                                if let Some((child, _)) = child {
                                    children.push((child.clone(), offset));
                                } else {
                                    empty.push((
                                        Outline {
                                            size,
                                            shape: slot_shape,
                                            mouths: Vec::new(),
                                            define_hat: false,
                                            rtl,
                                            scale: shape_scale,
                                            cat_ears: None,
                                            flatten,
                                        },
                                        offset,
                                    ));
                                }
                                x += size.x;
                            }
                        }
                        Token::Arg(arg) if arg.kind == "field_image" => {
                            previous_editable = false;
                            let size = vec2(arg.width, arg.height);
                            // Only offset the leading extension header icon on row 0; footer icons
                            // such as BlockType.LOOP `media://repeat.svg` stay vertically centered in
                            // the C-block footer row (scratch-blocks/core/block_render_svg_vertical.js:718-728).
                            let icon_y_offset =
                                if def.extension && shape.previous() && index == 0 && i == 0 {
                                    GRID_UNIT
                                } else {
                                    0.0
                                };
                            // scratch-blocks/core/field_image.js:73-74 and
                            // core/block_render_svg_vertical.js:758-765 require an explicit opt-in.
                            let flip_x = rtl && arg.flip_rtl;
                            decorations.push(Visual::Image {
                                source: arg.src.clone(),
                                rect: Rect::from_min_size(
                                    pos2(x, cy - size.y / 2.0 + icon_y_offset),
                                    size,
                                ),
                                flip_x,
                            });
                            x += size.x;
                        }
                        Token::Arg(arg) if arg.kind == "field_vertical_separator" => {
                            previous_editable = false;
                            let is_hat = !shape.previous() && shape.next();
                            // scratch-blocks/core/block_render_svg_vertical.js:149 (ICON_SEPARATOR_HEIGHT = 40wu)
                            let sep_h = if is_hat {
                                ICON_SEPARATOR_HEIGHT - CORNER
                            } else {
                                ICON_SEPARATOR_HEIGHT
                            };
                            let sep_top = cy - ICON_SEPARATOR_HEIGHT * 0.5;
                            decorations.push(Visual::Separator {
                                rect: Rect::from_min_size(pos2(x - 0.5, sep_top), vec2(1.0, sep_h)),
                                color: colors[1],
                            });
                            x += 1.0;
                        }
                        Token::Arg(arg) => {
                            if shape.previous()
                                && !matches!(
                                    arg.kind.as_str(),
                                    "field_label" | "field_label_serializable"
                                )
                            {
                                // scratch-blocks/core/block_render_svg_vertical.js:409,901
                                x = x.max(m.input_and_field_min_x);
                            }
                            let editable = !matches!(
                                arg.kind.as_str(),
                                "field_label"
                                    | "field_label_serializable"
                                    | "field_variable_getter"
                                    | "field_image"
                                    | "field_vertical_separator"
                                    | "field_colour_slider"
                            );
                            // 隣り合う編集できる欄の間にもう 8wu 空く
                            // (scratch-blocks/core/block_render_svg_vertical.js:874,905)。
                            if previous_editable && editable {
                                x += m.padding;
                            }
                            previous_editable = editable;
                            let start = x;
                            let field = block.fields.get(&arg.name);
                            let value = field
                                .map(|f| f.id.as_ref().unwrap_or(&f.text).clone())
                                .unwrap_or_else(|| arg.default_value());
                            let menu = is_menu(arg);
                            let text = if menu {
                                resolve_menu_label(workspace, block, arg, field, &value, choices)
                            } else {
                                field.map(|f| f.text.clone()).unwrap_or(value)
                            };
                            if arg.kind == "field_matrix" {
                                let width = crate::special_fields::MATRIX_WIDTH;
                                // scratch-blocks/core/field_matrix.js:230-245
                                decorations.push(Visual::Matrix {
                                    at: pos2(x + 4.0, cy - 13.0),
                                    cells: crate::special_fields::matrix(&text),
                                    off: colors[2],
                                });
                                decorations.push(Visual::Image {
                                    source: "dropdown-arrow.svg".into(),
                                    rect: Rect::from_min_size(
                                        pos2(
                                            x + 38.0,
                                            cy - FIELD_HEIGHT * 0.5
                                                + (FIELD_HEIGHT - FIELD_DROPDOWN_ARROW_SIZE) * 0.5,
                                        ),
                                        Vec2::splat(FIELD_DROPDOWN_ARROW_SIZE),
                                    ),
                                    flip_x: false,
                                });
                                fields.push(FieldHit {
                                    arg: arg.as_ref().clone(),
                                    rect: Rect::from_min_size(
                                        pos2(x, cy - FIELD_HEIGHT * 0.5),
                                        vec2(width, FIELD_HEIGHT),
                                    ),
                                });
                                x += width
                                    + if i + 1 == row.inline.len() {
                                        0.0
                                    } else {
                                        PADDING
                                    };
                                continue;
                            }
                            let color = arg.kind == "field_colour_slider";
                            let display = if color {
                                std::borrow::Cow::Borrowed("")
                            } else {
                                block_field_display_text(&text)
                            };
                            let field_direction = block_field_direction(&block.opcode, rtl);
                            let text_width = cached_width(
                                ctx,
                                &display,
                                text_style.direction(field_direction),
                                width_cache,
                            );
                            // scratch-blocks/core/block_render_svg_vertical.js:336,342,348,354
                            let base = text_width
                                + if editable {
                                    m.editable_field_padding
                                } else {
                                    0.0
                                };
                            // Dropdown arrow span: DROPDOWN_ARROW_PADDING(8) + ARROW_SIZE(12) = 20wu
                            // (scratch-blocks/core/field_dropdown.js:125, block_render_svg_vertical.js:354)
                            let arrow = if menu {
                                m.dropdown_arrow_padding + FIELD_DROPDOWN_ARROW_SIZE
                            } else {
                                0.0
                            };
                            // 影でないブロックへ直に置いた文字の欄も箱を持つ
                            // (scratch-blocks/core/field_textinput.js:127-139)
                            let text_box =
                                !shadow_field && !menu && (arg.kind == "field_input" || input_text);
                            let boxed = menu && !block.shadow || text_box;
                            // BOX_FIELD_PADDING (8wu) on both sides (scratch-blocks/core/field.js:494-497)
                            let box_padding = if boxed {
                                2.0 * m.box_field_padding
                            } else {
                                0.0
                            };
                            // 影の colour_picker は MIN_BLOCK_X_SHADOW_OUTPUT (40wu) まで広がる
                            // (scratch-blocks/core/block_render_svg_vertical.js:1014-1027)。
                            let field_width = if color {
                                m.shadow_width.max(m.field_width)
                            } else if menu && input_text {
                                // field_numberdropdown / field_textdropdown: text pill + dropdown arrow
                                // (scratch-blocks/core/field_textdropdown.js:76)
                                (base + arrow).max(m.field_width)
                            } else if input_text && !boxed {
                                base.max(m.field_width)
                            } else {
                                base + arrow + box_padding
                            };
                            if input_text && !menu && shadow_field && row.inline.len() == 1 {
                                x = x.max((SHADOW_WIDTH - field_width) / 2.0);
                            }
                            let field_left = x;
                            if text_box {
                                decorations.push(Visual::Separator {
                                    rect: Rect::from_min_size(
                                        pos2(field_left, cy - FIELD_HEIGHT * 0.5),
                                        vec2(field_width, FIELD_HEIGHT),
                                    ),
                                    color: colors[2],
                                });
                            } else if boxed {
                                decorations.push(Visual::DropdownBox {
                                    rect: Rect::from_min_size(
                                        pos2(field_left, cy - FIELD_HEIGHT * 0.5),
                                        vec2(field_width, FIELD_HEIGHT),
                                    ),
                                    fill: dropdown_fill,
                                    border: colors[2],
                                });
                            }
                            if color {
                                // 入力に入った colour_picker の影と同じ形と縁。
                                decorations.push(Visual::ColorSwatch {
                                    rect: Rect::from_min_size(
                                        pos2(field_left, cy - FIELD_HEIGHT * 0.5),
                                        vec2(field_width, FIELD_HEIGHT),
                                    ),
                                    color: parse_color(&text).unwrap_or(Color32::RED),
                                    border: palette.get("colourPickerStroke"),
                                });
                            }
                            decorations.push(Visual::Text {
                                text: display.into_owned(),
                                // scratch-blocks/core/field.js:251, block_render_svg_vertical.js:378
                                at: pos2(
                                    field_left + (field_width - text_width - arrow) / 2.0,
                                    cy + FIELD_TOP_PADDING,
                                ),
                                size: text_style.size,
                                color: text_color,
                                direction: field_direction,
                            });
                            if menu {
                                // scratch-blocks/core/field_dropdown.js:125,129 (ARROW_SIZE=12, ARROW_Y=11)
                                let arrow_x = if input_text {
                                    field_left + field_width
                                        - FIELD_DROPDOWN_ARROW_SIZE
                                        - DROPDOWN_ARROW_PADDING * 0.5
                                } else {
                                    field_left
                                        + base
                                        + DROPDOWN_ARROW_PADDING * 0.5
                                        + box_padding * 0.5
                                };
                                decorations.push(Visual::Image {
                                    source: "dropdown-arrow.svg".into(),
                                    rect: Rect::from_min_size(
                                        pos2(
                                            arrow_x,
                                            cy - FIELD_HEIGHT * 0.5 + FIELD_DROPDOWN_ARROW_Y,
                                        ),
                                        Vec2::splat(FIELD_DROPDOWN_ARROW_SIZE),
                                    ),
                                    flip_x: false,
                                });
                            }
                            x += field_width;
                            if arg.kind != "field_variable_getter"
                                && arg.kind != "field_label_serializable"
                            {
                                // scratch-blocks/core/field.js:689: shadow input click target is the full shadow block.
                                let hit_rect = if shadow_field && row.inline.len() == 1 {
                                    Rect::from_min_max(
                                        pos2(0.0, cy - FIELD_HEIGHT * 0.5),
                                        pos2(
                                            (x + m.padding).max(m.shadow_width),
                                            cy + FIELD_HEIGHT * 0.5,
                                        ),
                                    )
                                } else if boxed {
                                    Rect::from_min_size(
                                        pos2(field_left, cy - FIELD_HEIGHT * 0.5),
                                        vec2(field_width, FIELD_HEIGHT),
                                    )
                                } else {
                                    Rect::from_min_max(
                                        pos2(start - 2.0, cy - FIELD_HEIGHT * 0.5),
                                        pos2(x + 2.0, cy + FIELD_HEIGHT * 0.5),
                                    )
                                };
                                fields.push(FieldHit {
                                    arg: arg.as_ref().clone(),
                                    rect: hit_rect,
                                });
                            }
                        }
                    }
                    if i + 1 != row.inline.len() {
                        x += m.padding;
                    }
                }
                let row_end = x + padding(row.inline.last());
                let align = row.align;
                if align != RowAlign::Left {
                    aligned_rows.push(AlignedRow {
                        align,
                        row_end,
                        decorations: dec_start..decorations.len(),
                        fields: field_start..fields.len(),
                        children: child_start..children.len(),
                    });
                }
                width = width.max(row_end);
                y += height;
            }
        }
        if define_hat && y == 0.0 {
            y = m.stack_height;
        }
        if shape.reporter() {
            // computeRightEdge_ floors output blocks at MIN_BLOCK_X_OUTPUT (48) or, for a
            // single-field shadow, MIN_BLOCK_X_SHADOW_OUTPUT (40).
            // scratch-blocks/core/block_render_svg_vertical.js:1014-1027.
            // Round and hex caps are bottomEdge/2 drawn inside that width
            // (block_render_svg_vertical.js:1148-1152), not a floor of the row height.
            let min_output = if shadow_field {
                m.shadow_width
            } else {
                m.reporter_width
            };
            width = width.max(min_output);
        }
        for aligned in aligned_rows {
            let extra = (width - aligned.row_end).max(0.0);
            let dx = match aligned.align {
                RowAlign::Right => extra,
                RowAlign::Centre => extra / 2.0,
                RowAlign::Left => 0.0,
            };
            if dx > 0.0 {
                let shift = vec2(dx, 0.0);
                for visual in &mut decorations[aligned.decorations] {
                    match visual {
                        Visual::Text { at, .. } | Visual::Matrix { at, .. } => *at += shift,
                        Visual::Image { rect, .. }
                        | Visual::Separator { rect, .. }
                        | Visual::DropdownBox { rect, .. }
                        | Visual::ColorSwatch { rect, .. }
                        | Visual::Checkbox { rect, .. } => *rect = rect.translate(shift),
                    }
                }
                for field in &mut fields[aligned.fields] {
                    field.rect = field.rect.translate(shift);
                }
                for (_, offset) in &mut children[aligned.children] {
                    *offset += shift;
                }
            }
        }
        if shape.next() {
            ports.push(Port {
                socket: Socket::Next(id.to_owned()),
                at: pos2(m.notch, y),
                statement: true,
                check: Value::Null,
            });
        }
        let mut stack_height = y + if shape.next() { m.notch_height } else { 0.0 };
        let mut stack_width = width.max(inherited_width);
        let mut tail_has_next = shape.next();
        if let Some((next, next_m)) = block
            .next
            .as_ref()
            .and_then(|id| measured.get(id.as_str()).map(|cm| (id, cm)))
        {
            children.push((next.clone(), vec2(0.0, y)));
            stack_height = y + next_m.stack_height;
            stack_width = stack_width.max(next_m.stack_width);
            tail_has_next = next_m.tail_has_next;
        }
        if rtl {
            let mirror_rect = |r: Rect| {
                Rect::from_min_max(
                    pos2(width - r.max.x, r.min.y),
                    pos2(width - r.min.x, r.max.y),
                )
            };
            for visual in &mut decorations {
                match visual {
                    Visual::Text {
                        text,
                        at,
                        direction,
                        ..
                    } => {
                        let tw =
                            cached_width(ctx, text, text_style.direction(*direction), width_cache);
                        at.x = width - (at.x + tw);
                    }
                    Visual::Image { rect, .. }
                    | Visual::Separator { rect, .. }
                    | Visual::DropdownBox { rect, .. }
                    | Visual::ColorSwatch { rect, .. }
                    | Visual::Checkbox { rect, .. } => *rect = mirror_rect(*rect),
                    Visual::Matrix { at, .. } => at.x = width - (at.x + 26.0),
                }
            }
            for field in &mut fields {
                field.rect = mirror_rect(field.rect);
            }
            for port in &mut ports {
                port.at.x = width - port.at.x;
            }
            for (empty_outline, offset) in &mut empty {
                offset.x = width - (offset.x + empty_outline.size.x);
                empty_outline.rtl = true;
            }
            for (child_id, offset) in &mut children {
                let child_w = measured
                    .get(child_id.as_str())
                    .map_or(0.0, |cm| cm.outline.size.x);
                if block.next.as_ref() == Some(child_id) {
                    offset.x = width - child_w;
                } else {
                    offset.x = width - (offset.x + child_w);
                }
            }
        }
        let outline = Outline {
            size: vec2(width, y),
            shape,
            mouths,
            define_hat,
            rtl,
            scale: shape_scale,
            cat_ears,
            flatten,
        };
        let cat_flick_outlines = outline.cat_ears.map(|_| {
            let mut left = outline.clone();
            left.cat_ears = Some(crate::geometry::CatEars::LeftDown);
            let mut right = outline.clone();
            right.cat_ears = Some(crate::geometry::CatEars::RightDown);
            [left, right]
        });
        Self {
            outline,
            cat_flick_outlines,
            colors,
            quaternary,
            arrow_color,
            empty_color,
            decorations,
            fields,
            ports,
            children,
            empty,
            stack_height,
            stack_width,
            tail_has_next,
        }
    }
}

pub(crate) fn permits_boolean_only(check: &Value) -> bool {
    check == "Boolean"
        || check
            .as_array()
            .is_some_and(|values| values.as_slice() == [Value::from("Boolean")])
}

pub(crate) fn is_menu(arg: &Arg) -> bool {
    matches!(
        arg.kind.as_str(),
        "field_dropdown" | "field_dropdown_search" | "field_numberdropdown" | "field_variable"
    )
}

/// The CSS `direction` a block's non-field label text shapes with.
///
/// Scratch Blocks renders its workspace under `<container dir="LTR">`
/// (`scratch-blocks/core/inject.js:88-92`) and re-orders right-to-left text itself: a label's plain
/// `textContent` inherits the block's direction, which is RTL only for right-to-left locales.
/// Labels never carry the numeric exception below.
pub(crate) fn block_field_label_direction(rtl: bool) -> TextDirection {
    if rtl {
        TextDirection::Rtl
    } else {
        TextDirection::Ltr
    }
}

/// The CSS `direction` a block's field text shapes with.
///
/// Scratch Blocks wraps every field in a bidi embedding when its block is RTL
/// (`scratch-blocks/core/field.js:641-648`): `\\u{202A}…\\u{202C}` (LTR) for an editable
/// `math_number` field, `\\u{202B}…\\u{202C}` (RTL) for everything else. Without the `math_number`
/// exception the neutral `-` of a negative coordinate is reordered behind the digits, which is how
/// the palette painted `-23` as `23-` in Arabic/Hebrew locales.
pub(crate) fn block_field_direction(opcode: &str, rtl: bool) -> TextDirection {
    if opcode == "math_number" {
        // `text = '\\u202A' + text + '\\u202C'` (scratch-blocks/core/field.js:643-644).
        TextDirection::Ltr
    } else {
        block_field_label_direction(rtl)
    }
}

fn block_field_display_text(text: &str) -> std::borrow::Cow<'_, str> {
    // scratch-blocks/core/field.js:715-730 measures and renders the text after replacing
    // ECMAScript whitespace with NBSP, including the placeholder for an empty field.
    const NBSP: char = '\u{00A0}';
    let is_whitespace = |c: char| {
        matches!(
            c,
            '\t'..='\r' | ' ' | '\u{1680}' | '\u{2000}'..='\u{200A}' |
            '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
        )
    };
    if text.is_empty() {
        "\u{00A0}".into()
    } else if text.contains(is_whitespace) {
        text.chars()
            .map(|c| if is_whitespace(c) { NBSP } else { c })
            .collect::<String>()
            .into()
    } else {
        text.into()
    }
}

pub(crate) fn block_text_style(
    settings: Option<&rw_addons::SettingsStore>,
    size: f32,
) -> TextStyle {
    let Some(settings) = settings.filter(|settings| settings.enabled("custom-block-text")) else {
        // scratch-blocks/core/css.js:468-472 sets the Helvetica stack and weight 500.
        return TextStyle::new(Font::Blocks, size).weight(Weight::Medium);
    };
    let size = size * settings.number_setting("custom-block-text", "size") as f32 / 100.0;
    let weight = if settings.bool_setting("custom-block-text", "bold") {
        Weight::Bold
    } else {
        Weight::Medium
    };
    TextStyle::new(Font::Blocks, size).weight(weight)
}

pub(crate) fn text_width(ctx: &Context, value: &str, size: f32) -> f32 {
    text::measure_width(
        ctx,
        value,
        TextStyle::new(Font::Blocks, size).weight(Weight::Medium),
    )
}

pub(crate) fn tessellate(
    mesh: &mut egui::Mesh,
    path: &[Pos2],
    offset: Vec2,
    fill: Color32,
    stroke: Stroke,
) {
    geometry::triangulate_polygon_to_egui(mesh, path, offset, fill, stroke);
}

#[cfg(test)]
mod tests {
    use rw_theme::{Accent, Mode, Theme, blocks::BlockTheme};

    use super::*;

    fn build_layout(xml: &str, mode: Mode, blocks: BlockTheme) -> Layout {
        let _locale = rw_i18n::test_util::locale_guard("en");
        build_layout_in_current_locale(xml, mode, blocks)
    }

    /// For callers that already hold a locale guard, whose lock is not reentrant.
    fn build_layout_in_current_locale(xml: &str, mode: Mode, blocks: BlockTheme) -> Layout {
        let ws = Workspace::parse(xml).expect("valid test workspace XML");
        let theme = Theme::new(mode, Accent::Red, blocks);
        let ctx = Context::default();
        theme.install(&ctx);
        let mut out = None;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::new(
                &theme,
                blocks == BlockTheme::Dark,
                blocks == BlockTheme::HighContrast,
            );
            out = Some(Layout::build(
                ui.ctx(),
                &ws,
                &Definitions::new(),
                palette,
                None,
                |_, _| Vec::new(),
            ));
        })
        .drop_without_applying_deltas();
        out.expect("layout built")
    }

    #[test]
    fn reused_script_matches_full_rebuild_after_index_shift() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut ws = Workspace::parse(
            r#"<xml>
            <block id="a" type="motion_movesteps" x="40" y="40"/>
            <block id="b" type="event_whenflagclicked" x="40" y="180">
              <next><block id="c" type="motion_turnright"/></next>
            </block>
        </xml>"#,
        )
        .unwrap();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let build = |ws: &Workspace, old: Option<&Layout>| {
                Layout::build_reusing(
                    ui.ctx(),
                    ws,
                    &Definitions::new(),
                    Palette::new(&theme, false, false),
                    None,
                    |_, _| Vec::new(),
                    None,
                    Flatten::CANONICAL,
                    old.map(|layout| (layout, [Some(0), None])),
                )
            };
            let old = build(&ws, None);
            ws.blocks.get_mut("a").unwrap().opcode = "event_whenflagclicked".into();
            let actual = build(&ws, Some(&old));
            let expected = build(&ws, None);
            assert!(Arc::ptr_eq(
                &old.block("c").unwrap().measure,
                &actual.block("c").unwrap().measure
            ));
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&actual.solid.vertices),
                bytemuck::cast_slice::<_, u8>(&expected.solid.vertices)
            );
            assert_eq!(actual.solid.indices, expected.solid.indices);
            assert_eq!(
                actual.solid.script_vertex_ranges,
                expected.solid.script_vertex_ranges
            );
            assert_eq!(
                actual.text.script_run_ranges,
                expected.text.script_run_ranges
            );
            assert_eq!(actual.text.unique_strings, expected.text.unique_strings);
            assert_eq!(
                actual.block("c").unwrap().image_range,
                expected.block("c").unwrap().image_range
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn reused_blocks_match_full_rebuild_when_middle_of_chain_is_removed() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut ws = Workspace::parse(
            r#"<xml>
            <block id="hat" type="event_whenflagclicked" x="40" y="40">
              <next><block id="b1" type="motion_movesteps"><field name="STEPS">1</field>
              <next><block id="b2" type="motion_turnright"><field name="DEGREES">2</field>
              <next><block id="b3" type="motion_goto"><field name="TO">x</field></block></next>
              </block></next></block></next>
            </block>
        </xml>"#,
        )
        .unwrap();
        // 作り置きは平行移動の足し算をするので、位置は丸め誤差の範囲で比べる。
        // 色・法線・押し出し・個数・順番は完全に一致させる。
        fn assert_vertices_match(actual: &Layout, expected: &Layout) {
            assert_eq!(
                actual.solid.vertices.len(),
                expected.solid.vertices.len(),
                "頂点数"
            );
            for (i, (a, b)) in actual
                .solid
                .vertices
                .iter()
                .zip(&expected.solid.vertices)
                .enumerate()
            {
                let pos_diff = (a.pos[0] - b.pos[0]).abs().max((a.pos[1] - b.pos[1]).abs());
                assert!(
                    pos_diff <= 0.01
                        && a.normal == b.normal
                        && a.extrude == b.extrude
                        && a.color == b.color,
                    "頂点{i}が違う: pos差={pos_diff} {a:?} vs {b:?}"
                );
            }
        }
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let build = |ws: &Workspace, old: Option<&Layout>| {
                Layout::build_reusing(
                    ui.ctx(),
                    ws,
                    &Definitions::new(),
                    Palette::new(&theme, false, false),
                    None,
                    |_, _| Vec::new(),
                    None,
                    Flatten::CANONICAL,
                    old.map(|layout| (layout, [Some(0), None])),
                )
            };
            let old = build(&ws, None);
            // 真ん中の b2 を外し、b1 の次に b3 をつなぐ。
            ws.blocks.remove("b2");
            ws.blocks.get_mut("b1").unwrap().next = Some("b3".into());
            let actual = build(&ws, Some(&old));
            let expected = build(&ws, None);
            assert!(
                Arc::ptr_eq(
                    &old.block("b3").unwrap().measure,
                    &actual.block("b3").unwrap().measure
                ),
                "変わらない末尾は測り置きを使う"
            );
            assert!(
                !Arc::ptr_eq(
                    &old.block("b1").unwrap().measure,
                    &actual.block("b1").unwrap().measure
                ),
                "子が変わった祖先は測り直す"
            );
            assert!(actual.block("b2").is_none());
            assert_vertices_match(&actual, &expected);
            assert_eq!(actual.solid.indices, expected.solid.indices);
            assert_eq!(actual.text.unique_strings, expected.text.unique_strings);
            assert_eq!(actual.text.runs.len(), expected.text.runs.len());
            for (a, b) in actual.text.runs.iter().zip(&expected.text.runs) {
                assert_eq!(
                    (
                        a.string_id,
                        a.world_pos,
                        a.world_size,
                        a.world_advance,
                        a.color
                    ),
                    (
                        b.string_id,
                        b.world_pos,
                        b.world_size,
                        b.world_advance,
                        b.color
                    )
                );
            }
            assert_eq!(
                actual.block("b3").unwrap().at,
                expected.block("b3").unwrap().at
            );

            // 外した塊だけを取り出した配置も、作り置きと全面再構築で一致する。
            let mut floating = Workspace::default();
            let src = Workspace::parse(
                r#"<xml>
                <block id="b2" type="motion_turnright"><field name="DEGREES">2</field>
                <next><block id="b3" type="motion_goto"><field name="TO">x</field></block></next>
                </block>
            </xml>"#,
            )
            .unwrap();
            floating.blocks = src.blocks.clone();
            floating.roots = src.roots.clone();
            let slice_actual = Layout::build_reusing(
                ui.ctx(),
                &floating,
                &Definitions::new(),
                Palette::new(&theme, false, false),
                None,
                |_, _| Vec::new(),
                None,
                Flatten::CANONICAL,
                Some((&old, [Some(0), None])),
            );
            let slice_expected = Layout::build(
                ui.ctx(),
                &floating,
                &Definitions::new(),
                Palette::new(&theme, false, false),
                None,
                |_, _| Vec::new(),
            );
            assert!(Arc::ptr_eq(
                &old.block("b3").unwrap().measure,
                &slice_actual.block("b3").unwrap().measure
            ));
            assert_vertices_match(&slice_actual, &slice_expected);
            assert_eq!(slice_actual.solid.indices, slice_expected.solid.indices);
        })
        .drop_without_applying_deltas();
    }

    /// Bug #6: `touching [mouse-pointer v]?`, `touching [colour v]?` and `[ ] > [ ]` are all
    /// `OUTPUT_SHAPE_HEXAGONAL` reporters with one inline row, so scratch-blocks gives them the
    /// identical `MIN_BLOCK_Y_REPORTER` body (`core/block_render_svg_vertical.js:962-976`) and the
    /// same `computeRightEdge_` floor (`:1014-1027`). Their measured heights, their `at.y` and the
    /// y of their inline input must therefore be equal — the reported 1-2px lift means one of them
    /// is being measured taller, which moves its top edge up after grid snapping.
    #[test]
    fn boolean_reporters_with_one_inline_row_share_their_vertical_geometry() {
        let layout = build_layout(
            r#"<xml>
                <block id="touch_obj" type="sensing_touchingobject" x="40" y="40">
                    <value name="TOUCHINGOBJECTMENU">
                        <shadow id="obj_menu" type="sensing_touchingobjectmenu">
                            <field name="TOUCHINGOBJECTMENU">_mouse_</field>
                        </shadow>
                    </value>
                </block>
                <block id="touch_col" type="sensing_touchingcolor" x="40" y="160">
                    <value name="COLOR"><shadow id="picker" type="colour_picker"/></value>
                </block>
                <block id="gt" type="operator_gt" x="40" y="280">
                    <value name="OPERAND1"><shadow id="n1" type="math_number"/></value>
                    <value name="OPERAND2"><shadow id="n2" type="math_number"/></value>
                </block>
            </xml>"#,
            Mode::Light,
            BlockTheme::Three,
        );
        let measure = |id: &str| layout.block(id).unwrap_or_else(|| panic!("{id} laid out"));
        let obj = measure("touch_obj");
        let col = measure("touch_col");
        let gt = measure("gt");
        // Same output shape: all three are hexagonal.
        for (name, block) in [
            ("touching mouse-pointer", obj),
            ("touching colour", col),
            ("gt", gt),
        ] {
            assert_eq!(
                block.measure.outline.shape,
                Shape::Boolean,
                "{name} must be a hexagonal boolean reporter"
            );
        }
        // Same row height -> same outline height (notch-less reporters add nothing below).
        assert_eq!(
            obj.measure.outline.size.y, col.measure.outline.size.y,
            "touching mouse-pointer vs touching colour height"
        );
        assert_eq!(
            gt.measure.outline.size.y, col.measure.outline.size.y,
            "gt vs touching colour height"
        );
        // `MIN_BLOCK_Y_REPORTER` is 40wu (`block_render_svg_vertical.js:100`).
        assert_eq!(obj.measure.outline.size.y, REPORTER_HEIGHT);
        // Every boolean reporter's inline value port sits on the block's vertical centre
        // (`renderDrawRight_`'s `connectionY = cursorY + row.height / 2`, with `cursorY = 0` on the
        // single inline row, `block_render_svg_vertical.js:1300-1312`). Because the port Y is
        // `row.height / 2`, it is the row height itself, so a differing value is the measuring bug.
        let value_port_y = |block: &PlacedBlock| {
            block
                .measure
                .ports
                .iter()
                .find(|port| !port.statement)
                .map(|port| port.at.y)
                .expect("an inline value input")
        };
        let obj_port = value_port_y(obj);
        assert_eq!(obj_port * 2.0, obj.measure.outline.size.y);
        for (name, block) in [("touching colour", col), ("gt", gt)] {
            assert_eq!(
                value_port_y(block),
                obj_port,
                "{name} inline input is not on the same row centre as touching mouse-pointer"
            );
        }
    }

    #[test]
    fn block_field_whitespace_is_normalized_before_shaping() {
        assert_eq!(block_field_display_text("ひょうじ"), "ひょうじ");
        assert_eq!(block_field_display_text("ର ପ୍ରଭାବ କୁ"), "ର\u{a0}ପ୍ରଭାବ\u{a0}କୁ");
        assert_eq!(block_field_display_text("a\u{3000}\tb"), "a\u{a0}\u{a0}b");
        assert_eq!(block_field_display_text(""), "\u{a0}");
    }

    #[test]
    fn flashing_a_procedure_definition_preserves_prototype_and_argument_vertices() {
        let xml = r#"<xml>
            <block id="def" type="procedures_definition" x="0" y="0">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="demo %s" argumentids='["a"]' argumentnames='["t"]'
                                  argumentdefaults='[""]' warp="false"/>
                        <value name="a"><shadow id="arg" type="argument_reporter_string_number">
                            <field name="VALUE">t</field>
                        </shadow></value>
                    </shadow>
                </statement>
            </block>
        </xml>"#;
        let layout = build_layout(xml, Mode::Light, BlockTheme::Three);
        let def = layout.block("def").unwrap();
        let arg = layout.block("arg").unwrap();
        let mut cached = None;
        let tinted =
            TintedSolid::resolve(&mut cached, &layout, &BTreeSet::new(), Some("def")).unwrap();
        let mut vertices = layout.solid.vertices.clone();
        for (range, fill) in tinted.iter() {
            tint_vertices(&mut vertices[range.clone()], *fill);
        }
        assert!(
            vertices[def.path_vertices.clone()]
                .iter()
                .any(|v| { v.color == Color32::from_rgb(0xff, 0xff, 0x80).to_array() })
        );
        for (index, (before, after)) in layout.solid.vertices.iter().zip(&vertices).enumerate() {
            if !def.path_vertices.contains(&index) || before.extrude[0].abs() == 1.0 {
                assert_eq!(before.color, after.color);
            }
        }
        let label_x = arg
            .measure
            .decorations
            .iter()
            .find_map(|decoration| match decoration {
                Visual::Text { text, at, .. } if text == "t" => Some(at.x),
                _ => None,
            })
            .unwrap();
        // 引数 reporter の dummy 入力は左寄せなので、丸い出力の左余白 12wu から始まる
        // (scratch-blocks/core/block_render_svg_vertical.js:448-460,1691-1698)。
        assert!((label_x - 12.0).abs() < 0.01, "label_x = {label_x}");
    }

    /// Output blocks use `MIN_BLOCK_X_OUTPUT` / `MIN_BLOCK_X_SHADOW_OUTPUT`, not the row height.
    /// scratch-blocks `computeRightEdge_` (block_render_svg_vertical.js:1014-1027). Round and hex
    /// caps are drawn inside that width (block_render_svg_vertical.js:1148-1152).
    #[test]
    fn reporter_width_uses_output_minimum_not_row_height() {
        let mut xml = String::from(
            r#"<xml>
            <block id="arg_s" type="argument_reporter_string_number" x="0" y="0">
                <field name="VALUE">x</field>
            </block>
            <block id="arg_b" type="argument_reporter_boolean" x="0" y="80">
                <field name="VALUE">b</field>
            </block>
            <block id="holder" type="motion_movesteps" x="0" y="160">
                <value name="STEPS"><shadow id="num" type="math_number"><field name="NUM">1</field></shadow></value>
            </block>
            <block id="round" type="operator_round" x="0" y="240">
                <value name="NUM">"#,
        );
        xml.push_str("<block id=\"h0\" type=\"looks_hide\">");
        for index in 1..8 {
            xml.push_str(&format!(
                "<next><block id=\"h{index}\" type=\"looks_hide\">"
            ));
        }
        xml.push_str("</block>");
        for _ in 1..8 {
            xml.push_str("</next></block>");
        }
        xml.push_str("</value></block></xml>");

        let layout = build_layout(&xml, Mode::Light, BlockTheme::Three);

        for id in ["arg_s", "arg_b"] {
            let block = layout.block(id).unwrap();
            let size = block.measure.outline.size;
            assert!(
                size.x + 0.01 >= REPORTER_WIDTH,
                "{id} width {} is below MIN_BLOCK_X_OUTPUT ({REPORTER_WIDTH})",
                size.x
            );
            assert!(
                size.y + 0.01 < REPORTER_WIDTH,
                "{id} height {} should be the 40px reporter row, not the min width",
                size.y
            );
            assert!(
                size.x > size.y,
                "{id} was widened to its row height ({}); MIN_BLOCK_X_OUTPUT is {REPORTER_WIDTH}",
                size.y
            );
        }

        let num = layout.block("num").unwrap();
        assert_eq!(num.measure.outline.size.x, SHADOW_WIDTH);
        assert_eq!(num.measure.outline.size.y, SHADOW_HEIGHT);

        // A round reporter wrapped around a tall narrow stack used to be forced to `width = height`.
        let round = layout.block("round").unwrap();
        let size = round.measure.outline.size;
        assert!(
            size.x + 1.0 < size.y,
            "operator_round width {} must stay under its height {} (caps are drawn inside the width)",
            size.x,
            size.y
        );
        assert!(
            size.x + 0.01 >= REPORTER_WIDTH,
            "operator_round width {} is below MIN_BLOCK_X_OUTPUT",
            size.x
        );
    }

    #[test]
    fn c_block_statements_start_on_the_same_rows_as_their_notches() {
        let layout = build_layout(
            r#"<xml>
                <block id="if" type="control_if_else">
                    <statement name="SUBSTACK"><block id="then" type="motion_movesteps"/></statement>
                    <statement name="SUBSTACK2"><block id="otherwise" type="motion_movesteps"/></statement>
                </block>
            </xml>"#,
            Mode::Dark,
            BlockTheme::Dark,
        );
        let parent = layout.block("if").unwrap();
        let mouths = &parent.measure.outline.mouths;
        // scratch-blocks/core/block_render_svg_vertical.js:75,81,851-857,1338-1359.
        assert_eq!(mouths[0].top, STACK_HEIGHT);
        assert_eq!(mouths[0].height, STACK_HEIGHT);
        assert_eq!(mouths[1].top, STACK_HEIGHT + mouths[0].height + MOUTH_FOOT);
        for (mouth, id) in mouths.iter().zip(["then", "otherwise"]) {
            let child = layout.block(id).unwrap();
            assert_eq!(child.at - parent.at, vec2(MOUTH_EDGE, mouth.top));
            assert!(mouth.bottom_notch);
        }
    }

    #[test]
    fn procedure_blocks_match_turbowarp_colors_across_all_block_themes() {
        // Mirrors real Scratch/TurboWarp custom block structure:
        // - `procedures_definition` wrapping `<shadow type="procedures_prototype">` with
        //   shadow `argument_reporter_boolean` and `argument_reporter_string_number`
        // - `<block type="procedures_prototype">` (non-shadow Spork/malformed variant, which
        //   still must render as shadowed using `more.secondary` per scratch-vm sb3.js)
        // - `procedures_call` with a shadow `text` input and an empty boolean socket
        // - standalone non-shadow `argument_reporter_boolean` and `argument_reporter_string_number`
        let xml = r#"<xml>
            <block id="def" type="procedures_definition" x="40" y="40">
                <statement name="custom_block">
                    <shadow id="proto" type="procedures_prototype">
                        <mutation proccode="!!! Shutter %b %s" argumentids='["b1","s1"]' argumentnames='["a","x"]' argumentdefaults='["false",""]' warp="false"/>
                        <value name="b1">
                            <shadow id="arg_b_shadow" type="argument_reporter_boolean">
                                <field name="VALUE">a</field>
                            </shadow>
                        </value>
                        <value name="s1">
                            <shadow id="arg_s_shadow" type="argument_reporter_string_number">
                                <field name="VALUE">x</field>
                            </shadow>
                        </value>
                    </shadow>
                </statement>
                <next>
                    <block id="call" type="procedures_call">
                        <mutation proccode="!!! Shutter %b %s" argumentids='["b1","s1"]' warp="false"/>
                        <value name="s1">
                            <shadow id="call_text" type="text">
                                <field name="TEXT">hi</field>
                            </shadow>
                        </value>
                    </block>
                </next>
            </block>
            <block id="def_nonshadow_proto" type="procedures_definition" x="40" y="240">
                <statement name="custom_block">
                    <block id="proto_nonshadow" type="procedures_prototype">
                        <mutation proccode="spork" argumentids='[]' argumentnames='[]' argumentdefaults='[]' warp="false"/>
                    </block>
                </statement>
            </block>
            <block id="arg_b_free" type="argument_reporter_boolean" x="40" y="400">
                <field name="VALUE">a</field>
            </block>
            <block id="arg_s_free" type="argument_reporter_string_number" x="40" y="480">
                <field name="VALUE">x</field>
            </block>
            <block id="arg_ed_b" type="argument_editor_boolean" x="40" y="560">
                <field name="TEXT">flag</field>
            </block>
            <block id="arg_ed_s" type="argument_editor_string_number" x="40" y="640">
                <field name="TEXT">label</field>
            </block>
        </xml>"#;

        struct Expected {
            theme: BlockTheme,
            mode: Mode,
            primary: Color32,
            secondary: Color32,
            tertiary: Color32,
            text: Color32,
            text_field: Color32,
            text_field_text: Color32,
        }

        let cases = [
            Expected {
                theme: BlockTheme::Three,
                mode: Mode::Light,
                primary: Color32::from_rgb(0xFF, 0x66, 0x80),
                secondary: Color32::from_rgb(0xFF, 0x4D, 0x6A),
                tertiary: Color32::from_rgb(0xFF, 0x33, 0x55),
                text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_field: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_field_text: Color32::from_rgb(0x57, 0x5E, 0x75),
            },
            Expected {
                theme: BlockTheme::Three,
                mode: Mode::Dark,
                primary: Color32::from_rgb(0xFF, 0x66, 0x80),
                secondary: Color32::from_rgb(0xFF, 0x4D, 0x6A),
                tertiary: Color32::from_rgb(0xFF, 0x33, 0x55),
                text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_field: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_field_text: Color32::from_rgb(0x57, 0x5E, 0x75),
            },
            Expected {
                theme: BlockTheme::Dark,
                mode: Mode::Dark,
                primary: Color32::from_rgb(0x33, 0x14, 0x19),
                secondary: Color32::from_rgb(0x4C, 0x4C, 0x4C),
                tertiary: Color32::from_rgb(0xFF, 0x66, 0x80),
                text: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xB3),
                text_field: Color32::from_rgb(0x4C, 0x4C, 0x4C),
                text_field_text: Color32::from_rgb(0xE5, 0xE5, 0xE5),
            },
            Expected {
                theme: BlockTheme::HighContrast,
                mode: Mode::Light,
                primary: Color32::from_rgb(0xFF, 0x99, 0xAA),
                secondary: Color32::from_rgb(0xFF, 0xCC, 0xD5),
                tertiary: Color32::from_rgb(0xFF, 0x33, 0x55),
                text: Color32::from_rgb(0x00, 0x00, 0x00),
                text_field: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_field_text: Color32::from_rgb(0x00, 0x00, 0x00),
            },
        ];

        for c in cases {
            let layout = build_layout(xml, c.mode, c.theme);

            // `procedures_definition`: fill = more.primary, border = more.tertiary
            let def = layout.block("def").unwrap();
            assert_eq!(def.measure.colors[0], c.primary, "{:?} def fill", c.theme);
            assert_eq!(
                def.measure.colors[2], c.tertiary,
                "{:?} def border",
                c.theme
            );

            // `procedures_prototype` (shadow): fill = more.secondary, border = more.tertiary
            let proto = layout.block("proto").unwrap();
            assert_eq!(
                proto.measure.colors[0], c.secondary,
                "{:?} proto fill",
                c.theme
            );
            assert_eq!(
                proto.measure.colors[2], c.tertiary,
                "{:?} proto border",
                c.theme
            );

            // `procedures_prototype` (even if non-shadow): fill = more.secondary, border = more.tertiary
            let proto_ns = layout.block("proto_nonshadow").unwrap();
            assert_eq!(
                proto_ns.measure.colors[0], c.secondary,
                "{:?} non-shadow proto fill",
                c.theme
            );
            assert_eq!(
                proto_ns.measure.colors[2], c.tertiary,
                "{:?} non-shadow proto border",
                c.theme
            );

            // `procedures_call`: fill = more.primary, border = more.tertiary
            let call = layout.block("call").unwrap();
            assert_eq!(call.measure.colors[0], c.primary, "{:?} call fill", c.theme);
            assert_eq!(
                call.measure.colors[2], c.tertiary,
                "{:?} call border",
                c.theme
            );
            assert_eq!(
                call.measure.empty_color, c.tertiary,
                "{:?} call empty boolean socket",
                c.theme
            );

            // Shadow text input inside `procedures_call` inherits parent's tertiary border
            let call_text = layout.block("call_text").unwrap();
            assert_eq!(
                call_text.measure.colors[0], c.text_field,
                "{:?} call_text fill",
                c.theme
            );
            assert_eq!(
                call_text.measure.colors[2], c.tertiary,
                "{:?} call_text border",
                c.theme
            );

            // `argument_reporter_boolean` (shadow in prototype AND free): primary fill, tertiary border
            for id in ["arg_b_shadow", "arg_b_free"] {
                let b = layout.block(id).unwrap();
                assert_eq!(b.measure.colors[0], c.primary, "{:?} {id} fill", c.theme);
                assert_eq!(b.measure.colors[2], c.tertiary, "{:?} {id} border", c.theme);
            }

            // `argument_reporter_string_number` (shadow in prototype AND free): primary fill, tertiary border
            for id in ["arg_s_shadow", "arg_s_free"] {
                let s = layout.block(id).unwrap();
                assert_eq!(s.measure.colors[0], c.primary, "{:?} {id} fill", c.theme);
                assert_eq!(s.measure.colors[2], c.tertiary, "{:?} {id} border", c.theme);
            }

            // `argument_editor_*`: textField fill + textFieldText text color
            for id in ["arg_ed_b", "arg_ed_s"] {
                let ed = layout.block(id).unwrap();
                assert_eq!(
                    ed.measure.colors[0], c.text_field,
                    "{:?} {id} fill",
                    c.theme
                );
                let text_dec = ed.measure.decorations.iter().find_map(|d| match d {
                    Visual::Text { color, .. } => Some(*color),
                    _ => None,
                });
                assert_eq!(
                    text_dec,
                    Some(c.text_field_text),
                    "{:?} {id} text color",
                    c.theme
                );
            }

            // Verify GPU SolidBatch actually emitted primary, secondary, and tertiary vertices
            let v_range = layout.solid.script_vertex_ranges[0].clone();
            let script_verts = &layout.solid.vertices[v_range];
            assert!(
                script_verts.iter().any(|v| v.color == c.primary.to_array()),
                "{:?} GPU batch missing primary fill vertices",
                c.theme
            );
            assert!(
                script_verts
                    .iter()
                    .any(|v| v.color == c.secondary.to_array()),
                "{:?} GPU batch missing secondary (prototype) fill vertices",
                c.theme
            );
            assert!(
                script_verts
                    .iter()
                    .any(|v| v.color == c.tertiary.to_array()),
                "{:?} GPU batch missing tertiary border vertices",
                c.theme
            );

            // Verify procedure label text color in TextScene
            let define_run = layout
                .text
                .runs
                .iter()
                .find(|r| layout.text.unique_strings[r.string_id as usize] == "define")
                .expect("define text run");
            assert_eq!(define_run.color, c.text, "{:?} define text color", c.theme);

            // Verify prototype vertical alignment inside procedures_definition:
            // prototype top aligns with `def.at.y`, leaving 8px clearance below its bottom notch.
            assert_eq!(proto.at.y, def.at.y);
            assert!(
                proto.bounds.max.y + 8.0 <= def.at.y + def.measure.outline.size.y + 0.01,
                "prototype bottom notch ({}) must not collide with definition bottom ({})",
                proto.bounds.max.y,
                def.at.y + def.measure.outline.size.y
            );
        }
    }

    /// A `procedures_definition` hat must hug its prototype: the painted right edge is
    /// `statementEdge + protoWidth + DEFINE_BLOCK_PADDING_RIGHT` (minus the corner radius that the
    /// arc adds back), never the `MIN_BLOCK_X_WITH_STATEMENT` (160wu) statement floor.
    ///
    /// Bug #1208 (`定義 Render`) left a large empty area right of a short prototype because the
    /// 160wu floor was used as the outline width.
    #[test]
    fn define_hat_hugs_its_prototype_for_short_and_long_names() {
        struct Hat {
            width: f32,
            stack_width: f32,
            proto_width: f32,
            /// Prototype's painted right edge relative to the definition's own left edge.
            proto_right: f32,
        }
        let build = |name: &str| {
            let xml = format!(
                r#"<xml>
                    <block id="def" type="procedures_definition" x="40" y="40">
                        <statement name="custom_block">
                            <shadow id="proto" type="procedures_prototype">
                                <mutation proccode="{name}" argumentids='[]' argumentnames='[]' argumentdefaults='[]' warp="false"/>
                            </shadow>
                        </statement>
                    </block>
                </xml>"#
            );
            let layout = build_layout_in_current_locale(&xml, Mode::Light, BlockTheme::Three);
            let def = layout.block("def").unwrap();
            let proto = layout.block("proto").unwrap();
            Hat {
                width: def.measure.outline.size.x,
                stack_width: def.measure.stack_width,
                proto_width: proto.measure.outline.size.x,
                proto_right: (proto.at.x - def.at.x) + proto.measure.outline.size.x,
            }
        };
        for locale in ["en", "ja"] {
            let _locale = rw_i18n::test_util::locale_guard(locale);
            let sep = 2.0 * GRID_UNIT; // SEP_SPACE_X = DEFINE_BLOCK_PADDING_RIGHT (block_render_svg_vertical.js:45,499)
            let short = build("Render");
            let long = build("A much longer procedure name here");
            for (label, hat) in [("short", &short), ("long", &long)] {
                // The right padding from the prototype's painted right edge to the hat's right
                // edge is exactly `DEFINE_BLOCK_PADDING_RIGHT` (2 grid units = 8wu).
                let padding = hat.width - hat.proto_right;
                assert!(
                    (padding - sep).abs() < 0.51,
                    "{locale}/{label}: define hat right padding must be {sep}wu, got {padding} \
                     (hat {} / proto right {})",
                    hat.width,
                    hat.proto_right
                );
                // The hat is wider than its prototype, and the bbox keeps the statement floor for
                // hit-testing and cleanup.
                assert!(hat.width > hat.proto_width);
                assert!(hat.stack_width >= hat.width - 0.01);
            }
            // A longer name paints a wider hat (monotone in the prototype width).
            assert!(
                long.width > short.width + 40.0,
                "{locale}: longer name must widen the hat, got {} -> {}",
                short.width,
                long.width
            );
            // A short prototype must not keep the 160wu statement floor's empty area.
            assert!(
                short.width < 160.0,
                "{locale}: short define hat kept the 160wu floor, got {}",
                short.width
            );
        }
    }

    /// An attached comment is stroked with its block's `getColourTertiary()`
    /// (scratch-blocks core/scratch_block_comment.js:286-294, core/scratch_bubble.js:641-649), so the
    /// layout has to expose that per block.
    #[test]
    fn placed_blocks_report_the_tertiary_colour_attached_comments_stroke_with() {
        let xml = r#"<xml>
            <block id="motion" type="motion_movesteps" x="0" y="0">
                <value name="STEPS"><shadow id="shadow_num" type="math_number"><field name="NUM">10</field></shadow></value>
            </block>
            <block id="looks" type="looks_nextcostume" x="0" y="120"/>
            <block id="events" type="event_whenflagclicked" x="0" y="240">
                <next><block id="control" type="control_wait">
                    <value name="DURATION"><shadow id="control_num" type="math_number"><field name="NUM">1</field></shadow></value>
                </block></next>
            </block>
        </xml>"#;
        let layout = build_layout(xml, Mode::Light, BlockTheme::Three);

        // scratch-blocks/core/colours.js:26-30,36-40,66-70 (motion / looks / events tertiary).
        for (id, tertiary) in [
            ("motion", Color32::from_rgb(0x33, 0x73, 0xCC)),
            ("looks", Color32::from_rgb(0x77, 0x4D, 0xCB)),
            ("events", Color32::from_rgb(0xCC, 0x99, 0x00)),
            ("control", Color32::from_rgb(0xCF, 0x8B, 0x17)),
        ] {
            let block = layout.block(id).unwrap();
            assert_eq!(block.tertiary, tertiary, "{id} tertiary");
            assert_eq!(
                block.measure.colors[2], tertiary,
                "{id} paints that same tertiary as its outline stroke"
            );
        }

        // A shadow inherits its *parent's* tertiary when it connects
        // (scratch-blocks core/block_svg.js:338-346), which is what an attached comment on it uses.
        assert_eq!(
            layout.block("shadow_num").unwrap().tertiary,
            Color32::from_rgb(0x33, 0x73, 0xCC),
            "shadow in a motion block takes the motion tertiary"
        );
        assert_eq!(
            layout.block("control_num").unwrap().tertiary,
            Color32::from_rgb(0xCF, 0x8B, 0x17),
            "shadow in a control block takes the control tertiary"
        );
    }

    /// A linear `next` chain is the shape of the `#700594743` payload: many statements stacked in
    /// one script. The length is bounded here by the XML reader (see the note below), which is what
    /// a page load would hit too; the point of the case is that layout, chunking and culling stay
    /// linear in the chain length rather than collapsing to the whole stack.
    fn linear_chain_xml(blocks: usize) -> String {
        let mut xml =
            String::from("<xml><block id=\"b0\" type=\"event_whenflagclicked\" x=\"0\" y=\"0\">");
        xml.push_str("<next>");
        for index in 1..blocks {
            xml.push_str(&format!(
                "<block id=\"b{index}\" type=\"motion_movesteps\"><next>"
            ));
        }
        // Every `<block>` carries its own `<next>` (empty on the tail), so closing has to unwind
        // the innermost `next` before the block that owns it.
        for _ in 1..=blocks {
            xml.push_str("</next></block>");
        }
        xml.push_str("</xml>");
        xml
    }

    /// Longest chain these tests build.
    ///
    /// `Workspace::parse` still goes through `roxmltree`, whose parser recurses on element depth and
    /// overflows a 2 MiB test-thread stack somewhere between 160 and 190 chained blocks. That reader
    /// limit is a separate, tracked problem; bounding the fixture here keeps the assertions about
    /// *layout* (chunk count, per-block ink, culling) meaningful without re-testing the reader.
    const CHAIN: usize = 120;

    #[test]
    fn a_linear_chain_lays_out_as_one_chunked_script() {
        let xml = linear_chain_xml(CHAIN);
        let workspace = Workspace::parse(&xml).expect("linear chain parses");
        assert_eq!(workspace.blocks.len(), CHAIN);
        assert_eq!(workspace.roots.len(), 1);

        let layout = build_layout(&xml, Mode::Light, BlockTheme::Three);
        let script = &layout.scripts[0];
        assert_eq!(script.blocks.len(), CHAIN);
        assert_eq!(script.chunks.len(), CHAIN.div_ceil(CHUNK_BLOCKS));
        let last = &script.blocks[script.blocks.len() - 1];
        assert!(script.bounds.contains_rect(last.bounds));
        // The stack really is much taller than the blocks in it.
        assert!(script.bounds.height() > (CHAIN as f32) * 10.0);
        // A block's ink must stay local to the block: a whole-subtree ink would make the height
        // assertion below meaningless and would defeat chunk culling in `render`.
        for block in &script.blocks {
            assert!(
                block.ink.height() < script.bounds.height() / 4.0,
                "block {} ink spans {} of a {} stack",
                block.id,
                block.ink.height(),
                script.bounds.height()
            );
        }
    }

    #[test]
    fn viewport_culling_skips_off_screen_chunks_but_never_visible_ones() {
        let layout = build_layout(&linear_chain_xml(CHAIN), Mode::Light, BlockTheme::Three);
        let script = &layout.scripts[0];
        let head = script.blocks.first().expect("head block").bounds;
        let tail = script.blocks.last().expect("tail block").bounds;
        assert!(!head.intersects(tail), "the chain must span many viewports");

        let at_top = layout.visible_chunks(head.expand(8.0));
        assert!(!at_top.is_empty());
        assert!(at_top.len() < script.chunks.len());
        assert!(
            at_top
                .iter()
                .all(|(_, chunk)| chunk.bounds.min.y <= head.max.y + 16.0)
        );

        let at_bottom = layout.visible_chunks(tail.expand(8.0));
        assert!(!at_bottom.is_empty());
        assert!(at_bottom.len() < script.chunks.len());
        assert!(
            at_bottom
                .iter()
                .all(|(_, chunk)| chunk.bounds.max.y >= tail.min.y - 16.0)
        );

        // Neither end touches more than half the stack's chunks.
        assert!(at_top.len() + at_bottom.len() < script.chunks.len());
        // The visible text runs of one end are a fraction of the script's runs.
        let run_count = |range: &std::ops::Range<usize>| range.end - range.start;
        let visible_runs: usize = at_top.iter().map(|(_, chunk)| run_count(&chunk.runs)).sum();
        let total_runs: usize = layout.text.script_run_ranges[0].len();
        assert!(visible_runs * 2 < total_runs);
    }

    #[test]
    fn spatial_drag_query_yields_each_nearby_block_once() {
        let mut xml = linear_chain_xml(CHAIN);
        let tail = xml.len() - "</xml>".len();
        let second = linear_chain_xml(CHAIN)
            .replace("id=\"b", "id=\"other")
            .replace("x=\"0\"", "x=\"1000\"");
        xml.insert_str(
            tail,
            second
                .trim_start_matches("<xml>")
                .trim_end_matches("</xml>"),
        );
        let layout = build_layout(&xml, Mode::Light, BlockTheme::Three);
        assert_eq!(
            layout
                .scripts
                .iter()
                .map(|script| script.blocks.len())
                .sum::<usize>(),
            240
        );
        let viewport = Rect::from_min_max(pos2(-100.0, 250.0), pos2(600.0, 550.0));
        let results: Vec<_> = layout
            .query_rect(viewport)
            .map(|(_, block)| &block.id)
            .collect();
        let expected: FxHashSet<_> = layout
            .scripts
            .iter()
            .flat_map(|script| &script.blocks)
            .filter(|block| block.bounds.intersects(viewport.expand(CULL_MARGIN)))
            .map(|block| &block.id)
            .collect();
        assert_eq!(results.len(), expected.len());
        assert!(results.into_iter().all(|id| expected.contains(id)));
        assert!(!expected.is_empty() && expected.len() < 24);
    }

    #[test]
    fn chunk_ranges_match_the_blocks_they_cover() {
        let layout = build_layout(&linear_chain_xml(CHAIN), Mode::Light, BlockTheme::Three);
        let script = &layout.scripts[0];
        let text = &layout.text;
        for chunk in &script.chunks {
            let blocks = &script.blocks[chunk.blocks.clone()];
            let expected_runs: usize = blocks
                .iter()
                .map(|block| block.run_range.end - block.run_range.start)
                .sum();
            assert_eq!(chunk.runs.end - chunk.runs.start, expected_runs);
            // Every run in the chunk lies inside the chunk ink, so culling can never drop a glyph.
            for run in &text.runs[chunk.runs.clone()] {
                assert!(
                    chunk.ink.expand(1.0).contains(run.world_pos),
                    "run at {:?} escapes chunk ink {:?}",
                    run.world_pos,
                    chunk.ink
                );
            }
        }
    }

    #[test]
    fn hit_testing_respects_the_viewport() {
        let layout = build_layout(&linear_chain_xml(CHAIN), Mode::Light, BlockTheme::Three);
        let script = &layout.scripts[0];
        let tail = script.blocks.last().expect("tail block");
        let inside = tail.bounds.center();
        assert_eq!(
            layout
                .hit_in(inside, tail.bounds.expand(32.0))
                .map(|b| b.id.as_str()),
            Some(tail.id.as_str())
        );
        // A viewport that excludes the tail block (scrolled away) must not hit it.
        assert!(
            layout
                .hit_in(inside, script.blocks[0].bounds.expand(32.0))
                .is_none()
        );
    }

    /// A block's number field must shape left-to-right in right-to-left locales.
    ///
    /// Scratch Blocks wraps an editable `math_number` field in an LTR embedding
    /// (`scratch-blocks/core/field.js:641-648`) precisely so negative values keep their sign in
    /// front. Shaping the run with the GUI locale's CSS `direction: "rtl"` instead moves the
    /// neutral `-` behind the digits: the palette painted the sprite's `-23` as `23-` in Arabic
    /// and Hebrew. This checks the reference rule for every numeric block the motion palette
    /// fills from the sprite position (`motion_gotoxy`, `motion_glidesecstoxy`, `motion_setx`,
    /// `motion_sety`, `motion_changexby`, `motion_changeyby`) plus the plain `math_number` shadow
    /// that carries the value.
    #[test]
    fn negative_number_fields_keep_their_sign_in_rtl_locales() {
        // The value an RTL locale must never reorder.
        for value in ["-23", "-5", "-100.5"] {
            // `math_number` shadows hold the digits: upstream forces LTR for them.
            assert_eq!(
                block_field_direction("math_number", true),
                TextDirection::Ltr,
                "{value}: a math_number field must stay LTR"
            );
            // The same holds in an LTR locale.
            assert_eq!(
                block_field_direction("math_number", false),
                TextDirection::Ltr
            );
            // The value text itself keeps its leading minus; only the shaping direction changes.
            assert!(value.starts_with('-'));
            assert!(value.chars().skip(1).any(|c| c.is_ascii_digit()));
        }

        // Non-numeric fields inside an Arabic/Hebrew block are RTL (the field's plain embedding,
        // `scratch-blocks/core/field.js:645-646`), and LTR otherwise.
        for opcode in [
            "motion_gotoxy",
            "motion_glidesecstoxy",
            "motion_setx",
            "motion_sety",
            "motion_changexby",
            "motion_changeyby",
            "looks_sayforsecs",
            "data_setvariableto",
        ] {
            assert_eq!(
                block_field_direction(opcode, true),
                TextDirection::Rtl,
                "{opcode}"
            );
            assert_eq!(
                block_field_direction(opcode, false),
                TextDirection::Ltr,
                "{opcode}"
            );
        }

        // Block labels follow the block: RTL for an RTL locale, LTR for an LTR one.
        assert_eq!(block_field_label_direction(true), TextDirection::Rtl);
        assert_eq!(block_field_label_direction(false), TextDirection::Ltr);
    }

    /// End-to-end: the palette's `go to x: (…) y: (…)` block hands its number fields an LTR run
    /// in an RTL locale, so `-23`/`-5`/`-100.5` cannot be painted as `23-`/`5-`/`100.5-`.
    #[test]
    fn palette_motion_fields_shape_ltr_in_rtl_locales() {
        let _locale = rw_i18n::test_util::locale_guard("en");

        let workspace = Workspace::parse(
            r#"<xml>
            <block id="go" type="motion_gotoxy">
                <value name="X"><shadow id="sx" type="math_number"><field name="NUM">-23</field></shadow></value>
                <value name="Y"><shadow id="sy" type="math_number"><field name="NUM">-100.5</field></shadow></value>
            </block>
            <block id="setx" type="motion_setx">
                <value name="X"><shadow id="setx_num" type="math_number"><field name="NUM">-5</field></shadow></value>
            </block>
            </xml>"#,
        )
        .expect("valid test workspace XML");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);

        // `(direction, text)` for every run, keyed back to the deduplicated string table.
        let runs = |ctx: &Context| {
            let mut out = Vec::new();
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let layout = Layout::build(
                    ui.ctx(),
                    &workspace,
                    &Definitions::new(),
                    Palette::new(&theme, false, false),
                    None,
                    |_, _| Vec::new(),
                );
                for run in &layout.text.runs {
                    out.push((
                        run.direction,
                        layout.text.unique_strings[run.string_id as usize].clone(),
                    ));
                }
            })
            .drop_without_applying_deltas();
            out
        };

        // Arabic is a right-to-left locale, so the labels inside the block go RTL while the number
        // fields keep upstream's LTR embedding.
        assert!(rw_i18n::set_locale_code("ar"));
        let arabic = runs(&ctx);
        for value in ["-23", "-5", "-100.5"] {
            let (direction, _) = arabic
                .iter()
                .find(|(_, text)| text == value)
                .unwrap_or_else(|| panic!("{value} run missing from the Arabic layout"));
            assert_eq!(
                *direction,
                TextDirection::Ltr,
                "{value} must shape LTR so the minus stays in front"
            );
        }
        assert!(
            arabic
                .iter()
                .any(|(direction, _)| *direction == TextDirection::Rtl),
            "the Arabic labels inside the block still shape RTL"
        );

        // English is left-to-right: every run is LTR.
        assert!(rw_i18n::set_locale_code("en"));
        for (direction, text) in runs(&ctx) {
            assert_eq!(
                direction,
                TextDirection::Ltr,
                "{text} must shape LTR in an LTR locale"
            );
        }
    }
}
