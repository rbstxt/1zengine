use std::{
    collections::BTreeSet,
    ops::Range,
    sync::{Arc, Weak},
};

use bytemuck::{Pod, Zeroable};
use egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use egui_wgpu::{Callback, CallbackResources, CallbackTrait, ScreenDescriptor};
use rustc_hash::FxHashMap;
use rw_theme::{
    blocks::BlockTheme,
    text::{self, Font, Overflow, TextDirection, TextStyle},
};
use wgpu::util::DeviceExt;

use crate::{
    geometry::SolidVertex,
    layout::{Layout, PathFills, SolidBatch, TextScene, tint_vertices},
    model::Id,
};

#[path = "group_opacity.rs"]
pub(crate) mod group_opacity;

/// Block label base font size in workspace units: `.blocklyText { font-size: 12pt; }` = 16px at 96dpi
/// (reference/scratch-blocks/core/css.js:471).
#[cfg(all(test, not(target_arch = "wasm32")))]
const BLOCK_BASE_FONT_SIZE_WU: f32 = 16.0;
/// Sample the primary font's x-height with subpixel precision before scaling the
/// SVG baseline (reference/scratch-blocks/core/field.js:251-254 and workspace_svg.js:878-880).
#[cfg(any(target_arch = "wasm32", test))]
const X_HEIGHT_SAMPLE_SCALE: f32 = 16.0;
/// `custom-block-text` addon text shadow: `text-shadow: 1px 1px 0 rgba(0, 0, 0, 0.4)`
/// (reference/scratch-gui/src/addons/addons/custom-block-text/userscript.js:42).
const TEXT_SHADOW_ALPHA: u8 = 102;
const TEXT_SHADOW_OFFSET_WU: f32 = 1.0;

/// Debounce window before re-rasterizing the GPU text atlas at a new settled zoom scale.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
/// First-paint timing for `?perf=1` browsers. The block renderer uploads its
/// pipelines, solid geometry and text atlas inside egui's paint callback, which
/// runs after the egui pass ends, so these spans are not part of the pass time.
#[cfg(target_arch = "wasm32")]
mod perf {
    use std::cell::Cell;

    use wasm_bindgen::JsCast as _;

    thread_local! {
        static PROFILING: Cell<Option<bool>> = const { Cell::new(None) };
        static FIRST_PREPARE: Cell<bool> = const { Cell::new(true) };
    }

    fn profiling() -> bool {
        PROFILING.with(|slot| {
            if let Some(enabled) = slot.get() {
                return enabled;
            }
            let enabled = js_sys::Reflect::get(
                &js_sys::global(),
                &wasm_bindgen::JsValue::from_str("__rustwarpPerfSpan"),
            )
            .ok()
            .is_some_and(|hook| hook.is_function());
            slot.set(Some(enabled));
            enabled
        })
    }

    /// `Some(start)` only for the first paint callback of a profiled page.
    pub(super) fn first_prepare() -> Option<f64> {
        if !FIRST_PREPARE.with(|pending| pending.replace(false)) || !profiling() {
            return None;
        }
        Some(js_sys::Date::now())
    }

    pub(super) fn mark(start: Option<f64>) -> Option<f64> {
        start.map(|_| js_sys::Date::now())
    }

    /// Emits a startup mark through the `?perf=1` hook, if present.
    pub(super) fn mark_js(name: &str) {
        if !profiling() {
            return;
        }
        let global = js_sys::global();
        let Some(callback) = js_sys::Reflect::get(
            &global,
            &wasm_bindgen::JsValue::from_str("__rustwarpStartupMark"),
        )
        .ok()
        .and_then(|callback| callback.dyn_into::<js_sys::Function>().ok()) else {
            return;
        };
        let _ = callback.call1(&global, &wasm_bindgen::JsValue::from_str(name));
    }

    pub(super) fn span(name: &str, start: Option<f64>) {
        let Some(start) = start else {
            return;
        };
        let global = js_sys::global();
        let Some(callback) = js_sys::Reflect::get(
            &global,
            &wasm_bindgen::JsValue::from_str("__rustwarpPerfSpan"),
        )
        .ok()
        .and_then(|callback| callback.dyn_into::<js_sys::Function>().ok()) else {
            return;
        };
        let _ = callback.call3(
            &global,
            &wasm_bindgen::JsValue::from_str(name),
            &wasm_bindgen::JsValue::from_f64(start),
            &wasm_bindgen::JsValue::from_f64(js_sys::Date::now()),
        );
    }
}

pub(crate) const ATLAS_ZOOM_DEBOUNCE_SECS: f64 = 0.12;
#[cfg(target_arch = "wasm32")]
const ATLAS_ZOOM_REPAINT_MS: u64 = 135;

/// Small/unzoomed scenes (such as the flyout) pack all unique labels once; larger or zoomed
/// workspaces pack only runs inside the margin-expanded viewport and append incrementally on pan.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
const FULL_SCENE_MAX_STRINGS: usize = 200;
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
const FULL_SCENE_MAX_RUNS: usize = 500;
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
const FULL_SCENE_MAX_SCALE: f32 = 2.0;

/// 5 mip levels (0..=4) mean level 4 averages 16×16 level-0 texels; 16px transparent gutter
/// between every shelf/cell guarantees zero mipmap cross-bleed across all 5 levels.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
const ATLAS_MIPS: u32 = 5;
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
const ATLAS_PAD: u32 = 1 << (ATLAS_MIPS - 1);
/// Per-cell padding around `actualBoundingBox` ink bounds: 1px ink/AA slack + 1px guaranteed
/// transparent border ring enforced by Canvas2D `ctx.clip()`.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
const CELL_BORDER: i32 = 2;

/// SVG positions fields at fractional X coordinates (scratch-blocks/core/field.js:243-254).
/// Use the same quarter-device-pixel text phases as the Canvas text renderer in rw-theme.
#[cfg(any(target_arch = "wasm32", test))]
const TEXT_X_PHASES: u8 = 4;

#[cfg(any(target_arch = "wasm32", test))]
fn text_x_phase(x_px: f64) -> u8 {
    let phases = f64::from(TEXT_X_PHASES);
    (x_px * phases + 0.5).floor().rem_euclid(phases) as u8
}

#[cfg(target_arch = "wasm32")]
fn text_phase_offset(phase: u8) -> f32 {
    f32::from(phase) / f32::from(TEXT_X_PHASES)
}

/// Box-filtered stroke extrusion parameters for the CPU (egui mesh) fallback path.
///
/// The WebGPU path (`blocks.wgsl`) evaluates the exact per-pixel edge coverage instead; this
/// approximation is only used when no wgpu device is available (native/tests).
///
/// Matches scratch-blocks SVG `<g transform="translate(...) scale(zoom)">` with
/// `.blocklyPath { stroke-width: 1px; }`
/// (reference/scratch-blocks/core/css.js:385, core/workspace_svg.js:878-880).
///
/// Returns `(world_half, world_aa, coverage)` such that for any stroke of world width
/// `stroke_wu` at `px_per_wu = zoom * ppp`, the integrated physical pixel width is
/// `coverage * (2 * stroke_wu * world_half + world_aa) * px_per_wu == stroke_wu * px_per_wu`.
pub(crate) fn stroke_params(stroke_wu: f32, px_per_wu: f32) -> (f32, f32, f32) {
    if stroke_wu <= 0.0 {
        return (0.0, 0.0, 1.0);
    }
    let px_per_wu = px_per_wu.max(0.001);
    let stroke_px = stroke_wu * px_per_wu;
    let world_half = (0.5 - 0.5 / stroke_px).max(0.0);
    let world_aa = 1.0 / px_per_wu;
    let coverage = stroke_px.clamp(0.0, 1.0);
    (world_half, world_aa, coverage)
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
fn expand_pack_world(world: Rect) -> Rect {
    let mx = (world.width() * 0.5).max(256.0);
    let my = (world.height() * 0.5).max(256.0);
    Rect::from_min_max(
        pos2(world.min.x - mx, world.min.y - my),
        pos2(world.max.x + mx, world.max.y + my),
    )
}

/// Labels are left-anchored (`Align2::LEFT_CENTER`), so expand further left than right
/// to include long labels that begin left of the viewport and extend into it.
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
fn run_query_rect(world: Rect) -> Rect {
    Rect::from_min_max(
        pos2(world.min.x - 1024.0, world.min.y - 128.0),
        pos2(world.max.x + 128.0, world.max.y + 128.0),
    )
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
fn should_pack_full_scene(unique_strings: usize, runs: usize, build_scale: f32) -> bool {
    unique_strings <= FULL_SCENE_MAX_STRINGS
        && runs <= FULL_SCENE_MAX_RUNS
        && build_scale <= FULL_SCENE_MAX_SCALE
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
struct AtlasShelf {
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    shelf_h: u32,
    generation: u64,
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
impl AtlasShelf {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            cursor_x: ATLAS_PAD,
            cursor_y: ATLAS_PAD,
            shelf_h: 0,
            generation: 1,
        }
    }

    fn reset(&mut self) {
        self.cursor_x = ATLAS_PAD;
        self.cursor_y = ATLAS_PAD;
        self.shelf_h = 0;
        self.generation = self.generation.wrapping_add(1);
    }

    fn peek_next_y(&self, w: u32) -> u32 {
        if self.cursor_x + w + ATLAS_PAD > self.width {
            self.cursor_y + self.shelf_h + ATLAS_PAD
        } else {
            self.cursor_y
        }
    }

    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0
            || h == 0
            || w.saturating_add(ATLAS_PAD * 2) > self.width
            || h.saturating_add(ATLAS_PAD * 2) > self.height
        {
            return None;
        }
        if self.cursor_x + w + ATLAS_PAD > self.width {
            self.cursor_x = ATLAS_PAD;
            self.cursor_y += self.shelf_h + ATLAS_PAD;
            self.shelf_h = 0;
        }
        if self.cursor_y + h + ATLAS_PAD > self.height {
            return None;
        }
        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += w + ATLAS_PAD;
        self.shelf_h = self.shelf_h.max(h);
        Some((x, y))
    }
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
struct BatchZoomState {
    atlas_generation: u64,
    built_scale: f32,
    last_requested_scale: f32,
    scale_changed_at: f64,
    packed_world: Option<Rect>,
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum TextBatchBuild {
    Keep,
    Rebuild {
        scale: f32,
        preserve_debounce: Option<(f32, f64)>,
    },
}

#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
fn decide_text_batch_build(
    existing: Option<&mut BatchZoomState>,
    atlas_generation: u64,
    text_rev_desync: bool,
    world: Rect,
    missing_visible_script: bool,
    effective_scale: f32,
    now: f64,
) -> TextBatchBuild {
    if text_rev_desync {
        return TextBatchBuild::Rebuild {
            scale: effective_scale,
            preserve_debounce: None,
        };
    }
    let Some(state) = existing else {
        return TextBatchBuild::Rebuild {
            scale: effective_scale,
            preserve_debounce: None,
        };
    };
    if state.atlas_generation != atlas_generation {
        return TextBatchBuild::Rebuild {
            scale: effective_scale,
            preserve_debounce: None,
        };
    }

    let viewport_uncovered = state
        .packed_world
        .is_some_and(|pw| !pw.contains_rect(world))
        || missing_visible_script;
    let scale_matches = (effective_scale - state.built_scale).abs() < 0.01;

    if scale_matches {
        state.last_requested_scale = effective_scale;
        state.scale_changed_at = now;
        return if viewport_uncovered {
            TextBatchBuild::Rebuild {
                scale: state.built_scale,
                preserve_debounce: None,
            }
        } else {
            TextBatchBuild::Keep
        };
    }

    // Never rebuild mid-gesture just because zoom jumped past 2x: keep scaling the mipmapped
    // atlas smoothly until zoom settles for `ATLAS_ZOOM_DEBOUNCE_SECS`.
    if (effective_scale - state.last_requested_scale).abs() > 0.005 {
        state.last_requested_scale = effective_scale;
        state.scale_changed_at = now;
        return if viewport_uncovered {
            TextBatchBuild::Rebuild {
                scale: state.built_scale,
                preserve_debounce: Some((state.last_requested_scale, state.scale_changed_at)),
            }
        } else {
            TextBatchBuild::Keep
        };
    }

    if now - state.scale_changed_at >= ATLAS_ZOOM_DEBOUNCE_SECS {
        TextBatchBuild::Rebuild {
            scale: effective_scale,
            preserve_debounce: None,
        }
    } else if viewport_uncovered {
        TextBatchBuild::Rebuild {
            scale: state.built_scale,
            preserve_debounce: Some((state.last_requested_scale, state.scale_changed_at)),
        }
    } else {
        TextBatchBuild::Keep
    }
}

fn active_block_theme(ctx: &egui::Context) -> BlockTheme {
    ctx.data(|data| data.get_temp::<BlockTheme>(egui::Id::unique("rw_block_theme")))
        .unwrap_or(BlockTheme::Three)
}

#[derive(Clone, Copy)]
pub(crate) struct View {
    pub origin: Pos2,
    pub zoom: f32,
}

impl View {
    pub fn point(self, at: Pos2) -> Pos2 {
        self.origin + at.to_vec2() * self.zoom
    }

    pub fn world(self, at: Pos2) -> Pos2 {
        ((at - self.origin) / self.zoom).to_pos2()
    }

    pub fn rect(self, rect: Rect) -> Rect {
        Rect::from_min_max(self.point(rect.min), self.point(rect.max))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GridSpec {
    pub color: Color32,
    pub size: f32,
    pub view: View,
    pub cover: Option<GridCover>,
}

pub(crate) const GRID_SPACING: f32 = 40.0; // scratch-gui/src/containers/blocks.jsx:788

struct GridGeometry {
    period: f32,
    center: Pos2,
    half_length: f32,
    half_stroke: f32,
}

impl GridSpec {
    fn geometry(self) -> GridGeometry {
        let scale = self.view.zoom;
        // scratch-blocks/core/grid.js:136-153,167-174.
        let offset = ((self.size / 2.0).floor() + 0.5) * scale;
        let length = 2.0; // scratch-gui/src/containers/blocks.jsx:789
        GridGeometry {
            period: self.size * scale,
            center: self.view.origin + egui::Vec2::splat(offset),
            half_length: length / 2.0 * scale,
            half_stroke: scale / 2.0,
        }
    }
}

/// The flyout path lies over the main workspace's SVG grid and background
/// (scratch-blocks/core/flyout_base.js:294-298, core/workspace_svg.js:448-454).
#[derive(Clone, Copy)]
pub(crate) struct GridCover {
    pub workspace: Color32,
    pub flyout: Color32,
}

impl GridCover {
    pub const OPACITY: f32 = 0.8; // scratch-blocks/core/css.js:748-751

    fn color_at_coverage(self, grid: Color32, coverage: f32) -> Color32 {
        let mix = |background: u8, dot: u8, cover: u8| {
            let background = f32::from(background);
            let underlay = background + (f32::from(dot) - background) * coverage;
            (underlay + (f32::from(cover) - underlay) * Self::OPACITY).round() as u8
        };
        Color32::from_rgb(
            mix(self.workspace.r(), grid.r(), self.flyout.r()),
            mix(self.workspace.g(), grid.g(), self.flyout.g()),
            mix(self.workspace.b(), grid.b(), self.flyout.b()),
        )
    }

    pub(crate) fn background(self) -> Color32 {
        self.color_at_coverage(self.workspace, 0.0)
    }
}

/// Append `range`, merging it into the previous one when they are contiguous (keeps the draw-call
/// count at one when a whole script is visible).
fn push_coalesced(ranges: &mut Vec<Range<u32>>, range: Range<u32>) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = ranges.last_mut()
        && last.end == range.start
    {
        last.end = range.end;
        return;
    }
    ranges.push(range);
}

/// Draw the workspace or flyout (optional procedural grid + unified solid block geometry +
/// GPU-batched world-space text atlas + rare fallback SVG icons).
///
/// On WebGPU (`format.is_some()`), panning and zooming perform ZERO CPU iteration over blocks or
/// text labels: only a 48-byte uniform upload + 1..3 GPU draw calls!
#[allow(clippy::too_many_arguments)]
#[derive(Default)]
pub(crate) struct VisibilityCache {
    last: Option<(Rect, Vec<usize>, Arc<Visibility>)>,
}

impl VisibilityCache {
    fn resolve(&mut self, layout: &Layout, world: Rect, skipped: &[usize]) -> Arc<Visibility> {
        if let Some((previous_world, previous_skipped, visibility)) = &self.last
            && *previous_world == world
            && previous_skipped == skipped
        {
            return Arc::clone(visibility);
        }
        let visibility = Arc::new(Visibility::collect(layout, world, skipped));
        self.last = Some((world, skipped.to_vec(), Arc::clone(&visibility)));
        visibility
    }
}

struct Visibility {
    ranges: Vec<Range<u32>>,
    scripts: Vec<(usize, Rect)>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pack_script_ids: Vec<usize>,
    overlap_layers: std::sync::OnceLock<Vec<DrawLayer>>,
}

impl Visibility {
    fn collect(layout: &Layout, world: Rect, skip_scripts: &[usize]) -> Self {
        #[cfg(test)]
        if !layout.scripts.is_empty() {
            crate::VISIBILITY_BUILDS.with(|count| count.set(count.get() + 1));
        }
        // Coalesce visible script index ranges into minimal draw ranges (1 range when zoomed out!).
        // Also collect scripts inside the expanded `pack_world` margin for viewport-culled text
        // atlas packing, and detect overlapping visible scripts for exact back-to-front Z-order.
        let pack_world = expand_pack_world(world);
        let mut visible_ranges: Vec<Range<u32>> = Vec::new();
        let mut visible_scripts: Vec<(usize, Rect)> = Vec::new();
        let mut pack_script_ids: Vec<usize> = Vec::new();
        for (idx, script) in layout.scripts.iter().enumerate() {
            if skip_scripts.contains(&idx) {
                continue;
            }
            if script.bounds.intersects(pack_world) {
                pack_script_ids.push(idx);
            }
            if !script.bounds.intersects(world) {
                continue;
            }
            // Only the chunks that intersect the viewport are submitted, so a tall stack that is half
            // scrolled away never draws its off-screen half. When every block is visible the chunk
            // ranges coalesce back into one per-script range, preserving the previous draw-call count.
            let mut any = false;
            for chunk in &script.chunks {
                if chunk.indices.is_empty() || !chunk.ink.intersects(world) {
                    continue;
                }
                any = true;
                push_coalesced(&mut visible_ranges, chunk.indices.clone());
            }
            if any {
                visible_scripts.push((idx, script.bounds));
            }
        }

        Self {
            ranges: visible_ranges,
            scripts: visible_scripts,
            pack_script_ids,
            overlap_layers: Default::default(),
        }
    }
}

fn overlap_layers(
    layout: &Layout,
    world: Rect,
    visible_scripts: &[(usize, Rect)],
) -> Vec<DrawLayer> {
    let mut overlap_layers: Vec<DrawLayer> = Vec::new();
    if visible_scripts.len() > 1 {
        let mut current_bounds: Vec<Rect> = Vec::new();
        let mut layers: Vec<Vec<usize>> = Vec::new();
        for &(idx, bounds) in visible_scripts {
            let intersects_current = current_bounds.iter().any(|b| b.intersects(bounds));
            if intersects_current || layers.is_empty() {
                if intersects_current {
                    current_bounds.clear();
                    layers.push(Vec::new());
                } else {
                    layers.push(Vec::new());
                }
            }
            current_bounds.push(bounds);
            if let Some(layer) = layers.last_mut() {
                layer.push(idx);
            }
        }
        if layers.len() > 1 {
            for scripts in layers {
                let mut solid_ranges: Vec<Range<u32>> = Vec::new();
                for &idx in &scripts {
                    // Same per-chunk selection as the single-layer path, otherwise an overlapping
                    // script would submit its off-screen chunks here and undo the culling.
                    let Some(script) = layout.scripts.get(idx) else {
                        continue;
                    };
                    for chunk in &script.chunks {
                        if chunk.indices.is_empty() || !chunk.ink.intersects(world) {
                            continue;
                        }
                        push_coalesced(&mut solid_ranges, chunk.indices.clone());
                    }
                }
                overlap_layers.push(DrawLayer {
                    solid_ranges,
                    scripts,
                });
            }
        }
    }

    overlap_layers
}

pub(crate) fn draw(
    painter: &Painter,
    layout: &Layout,
    rect: Rect,
    view: View,
    format: Option<wgpu::TextureFormat>,
    slot: egui::Id,
    grid: Option<GridSpec>,
    skip_scripts: &[usize],
    path_fills: Option<PathFills>,
    glowing_scripts: Option<&BTreeSet<Id>>,
    group_filters: Vec<(usize, group_opacity::Image)>,
) {
    let clip = painter.clip_rect().intersect(rect);
    if !clip.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(clip);
    let solid = &layout.solid;
    let world = Rect::from_min_max(view.world(clip.min), view.world(clip.max)).expand(2.0);
    let now = painter.ctx().input(|i| i.time);

    // Schedule a repaint after the 120 ms atlas debounce window whenever zoom changes on wasm32.
    // Re-arm remaining delay on intermediate frames (e.g. pointer moves) so the settled crisp
    // rebuild is always guaranteed to run once zooming stops.
    #[cfg(target_arch = "wasm32")]
    {
        let zoom_q = (view.zoom * painter.pixels_per_point() * 1000.0).round() as u32;
        let zoom_key = slot.with("rw_zoom_debounce");
        let prev = painter.ctx().data(|d| d.get_temp::<(u32, f64)>(zoom_key));
        match prev {
            Some((prev_q, _)) if prev_q != zoom_q => {
                painter
                    .ctx()
                    .data_mut(|d| d.insert_temp(zoom_key, (zoom_q, now)));
                painter
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(ATLAS_ZOOM_REPAINT_MS));
            }
            Some((_, changed_at)) => {
                let elapsed = now - changed_at;
                let target = ATLAS_ZOOM_DEBOUNCE_SECS + 0.015;
                if elapsed >= 0.0 && elapsed < target {
                    let remaining_ms = ((target - elapsed) * 1000.0).ceil().max(1.0) as u64;
                    painter
                        .ctx()
                        .request_repaint_after(std::time::Duration::from_millis(remaining_ms));
                }
            }
            None => {
                painter
                    .ctx()
                    .data_mut(|d| d.insert_temp(zoom_key, (zoom_q, now - 1.0)));
            }
        }
    }

    let visibility = layout
        .visibility
        .borrow_mut()
        .resolve(layout, world, skip_scripts);
    let groups = format
        .filter(|_| {
            !group_filters.is_empty()
                || visibility
                    .scripts
                    .iter()
                    .any(|&(idx, _)| layout.scripts[idx].opacity < 1.0)
        })
        .map(|_| {
            group_opacity::Scene::collect(
                &painter,
                layout,
                &visibility.scripts,
                world,
                view,
                slot,
                glowing_scripts,
                group_filters,
            )
        });

    if let Some(format) = format {
        let has_grid = grid.is_some();
        let has_solid = !visibility.ranges.is_empty();
        let has_text = !layout.text.runs.is_empty() && has_solid;
        let grouped = groups.is_some();
        if has_grid || has_solid || grouped {
            if !grouped {
                visibility
                    .overlap_layers
                    .get_or_init(|| overlap_layers(layout, world, &visibility.scripts));
            }
            painter.add(Callback::new_paint_callback(
                clip,
                PaintWorkspace {
                    solid: Arc::clone(solid),
                    path_fills,
                    visibility: Arc::clone(&visibility),
                    world,
                    groups,
                    text: Arc::clone(&layout.text),
                    draw_text: has_text && cfg!(target_arch = "wasm32"),
                    view,
                    rect: clip,
                    format,
                    slot,
                    grid,
                    now,
                },
            ));
        }

        if grouped {
            return;
        }

        // On native (non-wasm32), fall back to culled egui text painting since Canvas2D is web-only.
        #[cfg(not(target_arch = "wasm32"))]
        if has_text {
            draw_text_fallback(&painter, layout, world, view, skip_scripts);
        }
    } else {
        // Software / test fallback (no wgpu device).
        if let Some(g) = grid {
            draw_grid_fallback(&painter, clip, g);
        }
        let px_per_wu = (view.zoom * painter.pixels_per_point()).max(0.001);
        let emit_solid_mesh = |batch: &SolidBatch, ranges: &[Range<u32>]| {
            let mut mesh = egui::Mesh::default();
            mesh.vertices.reserve(batch.vertices.len());
            let mut tinted_vertices = Vec::new();
            let vertices = if let Some(fills) = &path_fills {
                tinted_vertices.clone_from(&batch.vertices);
                for (range, fill) in fills.iter() {
                    tint_vertices(&mut tinted_vertices[range.clone()], *fill);
                }
                &tinted_vertices
            } else {
                &batch.vertices
            };
            for v in vertices {
                // egui meshes carry no analytic edge coverage, so the CPU fallback reproduces the
                // pre-AA hard-edged look: fill inset/fringe vertices collapse onto the hard fill
                // and only the stroke core survives.
                let (offset, coverage) = if v.extrude[0] > -50.0 {
                    let (world_half, world_aa, coverage) =
                        stroke_params(v.extrude[0].abs(), px_per_wu);
                    let offset = v.extrude[0] * world_half + v.extrude[1] * world_aa;
                    let fringe = v.extrude[0] != 0.0 && v.extrude[1].abs() > 0.5;
                    (offset, if fringe { 0.0 } else { coverage })
                } else if v.extrude[0] < -150.0 {
                    (0.0, 0.0)
                } else {
                    (0.0, 1.0)
                };
                let p = view.point(pos2(
                    v.pos[0] + v.normal[0] * offset,
                    v.pos[1] + v.normal[1] * offset,
                ));
                let scale_ch = |c: u8| (f32::from(c) * coverage).round() as u8;
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: p,
                    uv: egui::epaint::WHITE_UV,
                    color: Color32::from_rgba_premultiplied(
                        scale_ch(v.color[0]),
                        scale_ch(v.color[1]),
                        scale_ch(v.color[2]),
                        scale_ch(v.color[3]),
                    ),
                });
            }
            for range in ranges {
                let start = range.start as usize;
                let end = (range.end as usize).min(batch.indices.len());
                if start < end {
                    mesh.indices.extend_from_slice(&batch.indices[start..end]);
                }
            }
            mesh
        };
        if !visibility.ranges.is_empty() {
            let mut mesh = emit_solid_mesh(solid, &visibility.ranges);
            for (script, range) in layout.scripts.iter().zip(&solid.script_vertex_ranges) {
                if script.opacity < 1.0 {
                    for vertex in &mut mesh.vertices[range.clone()] {
                        vertex.color = vertex.color.gamma_multiply(script.opacity);
                    }
                }
            }
            painter.add(Shape::mesh(mesh));
            draw_text_fallback(&painter, layout, world, view, skip_scripts);
        }
    }

    // Rare non-dropdown-arrow SVG icons (green-flag.svg, repeat.svg, rotate-*, extension icons).
    // Typically 0-30 items even in a 15,936-block sprite!
    let skip_images: Vec<_> = skip_scripts
        .iter()
        .filter_map(|&script| layout.scripts.get(script).map(|sc| &sc.image_range))
        .collect();
    for (idx, img) in layout.fallback_images.iter().enumerate() {
        if skip_images.iter().any(|range| range.contains(&idx)) || !img.rect.intersects(world) {
            continue;
        }
        if format.is_none() && img.opacity < 1.0 {
            let mut faded = painter.clone();
            faded.multiply_opacity(img.opacity);
            paint_media_flipped(&faded, &img.source, view.rect(img.rect), img.flip_x, true);
        } else {
            paint_media_flipped(&painter, &img.source, view.rect(img.rect), img.flip_x, true);
        }
    }

    if has_cat_faces(layout, &visibility.scripts) {
        draw_cat_faces(
            &painter,
            layout,
            &visibility.scripts,
            view,
            slot,
            glowing_scripts,
            |source, rect, flip_x, tint| {
                paint_svg_tinted(&painter, source, rect, flip_x, true, tint)
            },
        );
    }
}

fn has_cat_faces(layout: &Layout, scripts: &[(usize, Rect)]) -> bool {
    scripts.iter().any(|&(index, _)| {
        layout.scripts[index]
            .blocks
            .first()
            .is_some_and(|block| block.measure.outline.cat_ears.is_some())
    })
}

/// Draw the cat-block hat overlays for the visible scripts.
///
/// Port of `cat-blocks/userscript.js:118-226`:
/// * the pink ear pads (`ears.svg`) sit above the black body path the geometry already drew;
/// * hovering the *face* blinks for 100 ms (`:118-137`), and hover is tested against the face
///   ellipse only — the ears no longer count;
/// * hovering each ear pad flicks exactly that ear for 50 ms (`:139-182`), independently per ear;
/// * `watch` tracks the cursor inside a `2×5` ellipse (`:187-225`), suppressed while the stack
///   glows (`:301-320`).
///
/// The body path itself (`geometry::CatEars`) is not re-rasterized per frame; the flick is drawn
/// as the alternate ear pad colouring over the resting outline, matching the authored pad swap.
fn draw_cat_faces(
    painter: &Painter,
    layout: &Layout,
    visible_scripts: &[(usize, Rect)],
    view: View,
    slot: egui::Id,
    glowing_scripts: Option<&BTreeSet<Id>>,
    mut emit: impl FnMut(egui::ImageSource<'static>, Rect, bool, Color32),
) {
    const EARS: egui::ImageSource<'static> = egui::include_image!("../assets/cat-blocks/ears.svg");
    const FACE: egui::ImageSource<'static> = egui::include_image!("../assets/cat-blocks/face.svg");
    const BLINK: egui::ImageSource<'static> =
        egui::include_image!("../assets/cat-blocks/blink.svg");
    // userscript.js:118-136 (hover blink), 139-182 (per-ear flick), 183-185 (RTL face
    // translation), 197-223 (elliptical cursor tracking), 253-255 (face center).
    let ctx = painter.ctx();
    let watch = rw_addons::Addons::settings_for(ctx)
        .and_then(|settings| settings.cat_blocks())
        .unwrap_or(false);
    let pointer = ctx.pointer_hover_pos();
    let now = ctx.input(|input| input.time);
    for &(index, _) in visible_scripts {
        let script = &layout.scripts[index];
        let Some(block) = script.blocks.first() else {
            continue;
        };
        let outline = &block.measure.outline;
        if outline.cat_ears.is_none() {
            continue;
        }
        let origin = block.at + vec2(if outline.rtl { outline.size.x } else { 0.0 }, 0.0);
        let ears_left = if outline.rtl { -96.0 } else { 0.0 };
        let face_left = if outline.rtl { -87.0 } else { 0.0 };
        let ears = view.rect(Rect::from_min_size(
            origin + vec2(ears_left, -crate::geometry::CAT_HAT_HEIGHT),
            vec2(96.0, crate::geometry::CAT_HAT_HEIGHT),
        ));
        let face = view.rect(Rect::from_min_size(
            origin + vec2(face_left, -9.0),
            vec2(87.0, 10.0),
        ));
        if !ears.union(face).intersects(painter.clip_rect()) {
            continue;
        }

        // The two ear-pad hit regions are `ears.svg`'s two authored `path` elements. `ear` is the
        // right pad and `ear2` the left (`userscript.js:111-112,139-182`), and each is only that
        // outline's bounds — `y -24.10..-8.11`, ~11 units wide. The eyes and mouth sit below
        // `y -8.11` inside the same 96x31 hat box, so testing the whole box made hovering an eye
        // flick its ear (bug #33). `ears` is painted flipped when RTL (userscript.js:113-116),
        // which mirrors the pads about the block's right edge.
        let (hat_x, hat_y) = (origin.x, origin.y);
        let pad_world = |x: [f32; 2]| {
            let (min_x, max_x) = if outline.rtl {
                (hat_x - x[1], hat_x - x[0])
            } else {
                (hat_x + x[0], hat_x + x[1])
            };
            Rect::from_min_max(
                view.point(pos2(min_x, hat_y + crate::geometry::CAT_EAR_Y[0])),
                view.point(pos2(max_x, hat_y + crate::geometry::CAT_EAR_Y[1])),
            )
        };
        let right_pad = pad_world(crate::geometry::CAT_EAR_RIGHT_X);
        let left_pad = pad_world(crate::geometry::CAT_EAR_LEFT_X);
        let pointer_on_pad =
            |pad: Rect| pointer.is_some_and(|p| painter.clip_rect().contains(p) && pad.contains(p));

        // Per-ear flick state: (was_hover_left, flick_left, was_hover_right, flick_right).
        let ear_id = slot.with(("cat-ears", &script.root));
        let (mut was_left, mut flick_left, mut was_right, mut flick_right) = ctx.data(|data| {
            data.get_temp::<(bool, f64, bool, f64)>(ear_id)
                .unwrap_or_default()
        });
        let over_left = pointer_on_pad(left_pad);
        let over_right = pointer_on_pad(right_pad);
        if over_left && !was_left {
            flick_left = now + 0.05;
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if over_right && !was_right {
            flick_right = now + 0.05;
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if over_left != was_left || over_right != was_right {
            was_left = over_left;
            was_right = over_right;
            ctx.data_mut(|data| {
                data.insert_temp(ear_id, (was_left, flick_left, was_right, flick_right))
            });
        }
        let left_flicking = now < flick_left;
        let right_flicking = now < flick_right;

        let mut look = egui::Vec2::ZERO;
        if watch
            && let Some(pointer) = pointer
            && !glowing_scripts.is_some_and(|glows| glows.contains(&script.root))
        {
            let delta = view.world(pointer) - (origin + vec2(face_left + 43.5, -4.0));
            let theta = delta.x.atan2(delta.y);
            let (sin, cos) = theta.sin_cos();
            let distance = delta.length();
            let radius = 10.0 / ((5.0 * cos).powi(2) + (2.0 * sin).powi(2)).sqrt();
            look = vec2(sin, cos) * (view.zoom * radius * distance / (distance + 1.0));
        }
        // Only the face blinks; hovering the ears no longer triggers it
        // (`userscript.js:121-127` reads `svgFace.eye`, and `:282-286` skips the flick pads).
        let face_hovered =
            pointer.is_some_and(|p| painter.clip_rect().contains(p) && face.contains(p));
        let id = slot.with(("cat-blink", &script.root));
        let (was_hovered, mut blink_until) = ctx
            .data(|data| data.get_temp::<(bool, f64)>(id))
            .unwrap_or_default();
        if face_hovered && !was_hovered {
            blink_until = now + 0.1;
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if face_hovered != was_hovered {
            ctx.data_mut(|data| data.insert_temp(id, (face_hovered, blink_until)));
        }
        // `cat-blocks/userscript.js:143-160,165-181`: each ear flicks independently for 50 ms by
        // swapping its body-path cubic. Redraw the hat band with the flick outline, clipped to the
        // ears rectangle so the block's labels/fields below are untouched. The pink pads stay.
        if (left_flicking || right_flicking)
            && let Some(flicks) = &block.measure.cat_flick_outlines
        {
            let at = if outline.rtl {
                block.at + vec2(outline.size.x, 0.0)
            } else {
                block.at
            };
            // Left flick uses `[0]`, right flick uses `[1]`; if both are held, prefer the most
            // recent frame by the later deadline.
            let flick = if left_flicking && right_flicking {
                if flick_left >= flick_right {
                    &flicks[0]
                } else {
                    &flicks[1]
                }
            } else if left_flicking {
                &flicks[0]
            } else {
                &flicks[1]
            };
            let mut mesh = egui::Mesh::default();
            let pts: Vec<Pos2> = flick
                .points()
                .into_iter()
                .map(|p| view.point(p + at.to_vec2()))
                .collect();
            crate::geometry::triangulate_polygon_to_egui(
                &mut mesh,
                &pts,
                Vec2::ZERO,
                block.measure.colors[0],
                Stroke::new(view.zoom, block.measure.colors[2]),
            );
            painter
                .with_clip_rect(painter.clip_rect().intersect(ears))
                .add(egui::Shape::mesh(mesh));
        }
        emit(EARS, ears, outline.rtl, Color32::WHITE);
        let face = face.translate(look);
        emit(
            if now < blink_until { BLINK } else { FACE },
            face,
            false,
            Color32::WHITE,
        );
    }
}

/// SVG's middle baseline is half of the primary font's x-height below the anchor
/// (reference/scratch-blocks/core/field.js:251-254 and field_label.js:90-93).
/// Canvas ink bounds at the output size are already pixel-quantized. Sample the
/// outline at a larger size so the baseline is rounded once, at placement.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn middle_baseline_offset(
    x_height_sample: Option<f64>,
    sample_scale: f32,
    line_height: f32,
    line_baseline: f32,
) -> f32 {
    x_height_sample
        .filter(|&ascent| ascent.is_finite() && ascent > 0.0)
        .map_or(line_baseline - line_height * 0.5, |sample| {
            sample as f32 / sample_scale * 0.5
        })
}

// Preserve the SVG text-anchor="middle" after shaping at output scale
// (scratch-blocks/core/field.js:243-254,437-463 and field_label.js:87-93).
fn centered_text_offset(layout_advance: f32, raster_advance: f32) -> f32 {
    (layout_advance - raster_advance) * 0.5
}

/// Compare the SVG character boxes at the same anchor. The SVG start position
/// is relative to the selected dominant baseline, so it cannot tell the atlas
/// where to place Canvas2D's alphabetic baseline.
/// See scratch-blocks/core/field.js:247-255, field_label.js:87-94.
#[cfg(any(target_arch = "wasm32", test))]
fn svg_baseline_delta(alphabetic_top: f64, aligned_top: f64) -> Option<f32> {
    let delta = (aligned_top - alphabetic_top) as f32;
    delta.is_finite().then_some(delta)
}

#[cfg(target_arch = "wasm32")]
fn svg_baseline_offset(style: TextStyle, scale: f32, baseline: &str) -> Option<f32> {
    use crate::browser_text::{call, property};
    use js_sys::{Reflect, wasm_bindgen::JsValue};

    let document = property(&js_sys::global(), "document")?;
    let body = property(&document, "body")?;
    let create_svg = |tag: &str| {
        call(
            &document,
            "createElementNS",
            ["http://www.w3.org/2000/svg".into(), tag.into()],
        )
    };
    let attribute = |element: &JsValue, name: &str, value: &str| {
        call(element, "setAttribute", [name.into(), value.into()])
    };
    let svg = create_svg("svg")?;
    let group = create_svg("g")?;
    attribute(
        &svg,
        "style",
        "position:absolute;visibility:hidden;pointer-events:none",
    )?;
    // Let SVG scale the authored font as Scratch Blocks does (workspace_svg.js:878-880).
    attribute(&group, "transform", &format!("scale({scale})"))?;
    call(&svg, "appendChild", [group.clone()])?;
    let font = format!("font:{}", style.canvas_font());
    let make_label = |baseline: &str| {
        let label = create_svg("text")?;
        attribute(&label, "style", &font)?;
        attribute(&label, "dominant-baseline", baseline)?;
        attribute(&label, "x", "0")?;
        attribute(&label, "y", "0")?;
        Reflect::set(&label, &"textContent".into(), &"x".into()).ok()?;
        call(&group, "appendChild", [label.clone()])?;
        Some(label)
    };
    let alphabetic = make_label("alphabetic")?;
    let aligned = make_label(baseline)?;
    call(&body, "appendChild", [svg.clone()])?;
    let top = |label: &JsValue| {
        let extent = call(label, "getExtentOfChar", [0.into()])?;
        property(&extent, "y")?.as_f64()
    };
    let baseline = top(&alphabetic)
        .zip(top(&aligned))
        .and_then(|(alphabetic, aligned)| svg_baseline_delta(alphabetic, aligned));
    let _ = call(&svg, "remove", []);
    baseline
}

#[allow(dead_code)]
// Scratch keeps the SVG text visible at every workspace scale (core/workspace_svg.js:878–880).
fn draw_text_fallback(
    painter: &Painter,
    layout: &Layout,
    world: Rect,
    view: View,
    skip_scripts: &[usize],
) {
    for (idx, script) in layout.scripts.iter().enumerate() {
        if skip_scripts.contains(&idx) || !script.bounds.intersects(world) {
            continue;
        }
        if script.opacity < 1.0 {
            let mut faded = painter.clone();
            faded.multiply_opacity(script.opacity);
            draw_script_text_fallback(&faded, layout, idx, world, view);
        } else {
            draw_script_text_fallback(painter, layout, idx, world, view);
        }
    }
}

fn draw_script_text_fallback(
    painter: &Painter,
    layout: &Layout,
    idx: usize,
    world: Rect,
    view: View,
) {
    let text_scene = &layout.text;
    let range = text_scene.script_run_ranges[idx].clone();
    for run in &text_scene.runs[range] {
        if !world.expand(200.0).contains(run.world_pos) {
            continue;
        }
        let text = &text_scene.unique_strings[run.string_id as usize];
        let style = TextStyle::new(Font::Blocks, run.world_size * view.zoom)
            .weight(text_scene.weight)
            .direction(run.direction);
        // Match SVG `dominant-baseline: middle` (`field.js:252`, `field_label.js:92`):
        // alphabetic baseline sits at `y + x_height / 2` (~0.26 * font_size for sans-serif).
        let anchor = view.point(run.world_pos);
        let baseline_pos = pos2(
            anchor.x
                + centered_text_offset(
                    run.world_advance * view.zoom,
                    text::measure_width(painter.ctx(), text, style),
                ),
            anchor.y + style.size * 0.26,
        );
        if text_scene.shadow {
            text::paint_baseline(
                painter,
                baseline_pos + egui::Vec2::splat(TEXT_SHADOW_OFFSET_WU * view.zoom),
                text,
                style,
                Color32::from_black_alpha(TEXT_SHADOW_ALPHA),
            );
        }
        text::paint_baseline(painter, baseline_pos, text, style, run.color);
    }
}

fn draw_grid_fallback(painter: &Painter, rect: Rect, grid: GridSpec) {
    let GridGeometry {
        period,
        center,
        half_length,
        half_stroke,
    } = grid.geometry();
    if period <= 0.0 {
        return;
    }
    let color = grid
        .cover
        .map_or(grid.color, |cover| cover.color_at_coverage(grid.color, 1.0));
    // The 100% SVG background clips the pattern, including strokes centered just
    // outside it (scratch-blocks/core/workspace_svg.js:448-454, core/grid.js:136-153).
    let bounds = rect.expand(half_length);
    let mut x = bounds.left() + (center.x - bounds.left()).rem_euclid(period);
    let start_y = bounds.top() + (center.y - bounds.top()).rem_euclid(period);
    let horizontal = vec2(half_length, half_stroke);
    let vertical = vec2(half_stroke, half_length);
    while x < bounds.right() {
        let mut y = start_y;
        while y < bounds.bottom() {
            let center = pos2(x, y);
            // Two butt-capped SVG lines (scratch-blocks/core/grid.js:152-153,215-221).
            for half_size in [horizontal, vertical] {
                let arm = Rect::from_min_max(center - half_size, center + half_size);
                painter.add(
                    egui::epaint::RectShape::filled(arm, 0.0, color).with_round_to_pixels(false),
                );
            }
            y += period;
        }
        x += period;
    }
}

pub(crate) fn paint_text(
    painter: &Painter,
    at: Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    color: Color32,
) {
    if value.is_empty() {
        return;
    }
    let layout = text::layout(painter.ctx(), value, style, Overflow::Visible);
    layout.paint(painter, align.anchor_size(at, layout.size).min, color);
}

/// The flyout anchors text at its authored box midpoint with the SVG central
/// baseline (scratch-blocks/core/flyout_button.js:206-222).
pub(crate) fn paint_flyout_text(
    painter: &Painter,
    at: Pos2,
    value: &str,
    world_style: TextStyle,
    zoom: f32,
    color: Color32,
) {
    if value.is_empty() {
        return;
    }
    let style = TextStyle {
        size: world_style.size * zoom,
        ..world_style
    };
    let ctx = painter.ctx();
    let layout = text::layout(ctx, value, style, Overflow::Visible);
    let Some(line) = layout.lines.first() else {
        return;
    };
    if layout.lines.len() != 1 {
        layout.paint(
            painter,
            Align2::CENTER_CENTER.anchor_size(at, layout.size).min,
            color,
        );
        return;
    }
    let centered = line.baseline - line.height * 0.5;
    #[cfg(target_arch = "wasm32")]
    let centered = {
        let id = egui::Id::new((
            "flyout central baseline",
            world_style.font,
            world_style.weight,
            world_style.size.to_bits(),
            zoom.to_bits(),
        ));
        let cached = ctx.data(|d| d.get_temp::<Option<f32>>(id));
        let offset = cached.unwrap_or_else(|| {
            let offset = svg_baseline_offset(world_style, zoom, "central");
            ctx.data_mut(|d| d.insert_temp(id, offset));
            offset
        });
        offset.map_or(centered, |offset| offset * zoom)
    };
    let baseline = pos2(at.x - line.width * 0.5, at.y + centered);
    text::paint_baseline(painter, baseline, value, style, color);
}

macro_rules! media_files {
    ($file:expr; $($name:literal),+ $(,)?) => {
        match $file {
            $($name => Some(egui::ImageSource::Bytes {
                uri: std::borrow::Cow::Borrowed(concat!("bytes://blockly/", $name)),
                bytes: egui::load::Bytes::Static(include_bytes!(concat!("../data/media/", $name))),
            }),)+
            _ => None,
        }
    };
}

pub(crate) fn media_for_theme_and_icons(
    file: &str,
    theme: BlockTheme,
    dark_icons_override: Option<bool>,
) -> Option<egui::ImageSource<'static>> {
    let bare = file.strip_prefix("media://").unwrap_or(file);
    // scratch-gui/src/addons/addons/editor-theme3/theme3.js:150-151,250-262,333-349
    let is_theme3_icon = matches!(
        bare,
        "repeat.svg"
            | "rotate-left.svg"
            | "rotate-right.svg"
            | "extensions/pen-block-icon.svg"
            | "extensions/music-block-icon.svg"
            | "extensions/text2speech-block-icon.svg"
            | "extensions/translate-block-icon.svg"
            | "extensions/videoSensing-block-icon.svg"
    );
    let effective_theme = match (is_theme3_icon, dark_icons_override) {
        (true, Some(true)) => BlockTheme::HighContrast,
        (true, Some(false)) => BlockTheme::Three,
        _ => theme,
    };
    media_for_theme(bare, effective_theme)
}

pub(crate) fn media_for_theme(file: &str, theme: BlockTheme) -> Option<egui::ImageSource<'static>> {
    let file = file.strip_prefix("media://").unwrap_or(file);
    if let Some(bytes) = theme.media_override(file) {
        return Some(egui::ImageSource::Bytes {
            uri: std::borrow::Cow::Owned(format!("bytes://blockly-hc/{file}")),
            bytes: egui::load::Bytes::Static(bytes),
        });
    }
    let ext_id = match file {
        "extensions/pen-block-icon.svg" => Some("pen"),
        "extensions/music-block-icon.svg" => Some("music"),
        "extensions/text2speech-block-icon.svg" => Some("text2speech"),
        "extensions/translate-block-icon.svg" => Some("translate"),
        "extensions/videoSensing-block-icon.svg" => Some("videoSensing"),
        _ => None,
    };
    if let Some(id) = ext_id
        && let Some(bytes) = theme.extension_icon(id)
    {
        return Some(egui::ImageSource::Bytes {
            uri: std::borrow::Cow::Owned(format!("bytes://blockly-hc/ext/{id}.svg")),
            bytes: egui::load::Bytes::Static(bytes),
        });
    }
    media_files!(file;
        "comment-arrow-down.svg", "comment-arrow-up.svg", "delete-x.svg", "dropdown-arrow-dark.svg",
        "dropdown-arrow.svg", "eyedropper.svg", "green-flag.svg", "repeat.svg", "rotate-left.svg",
        "rotate-right.svg", "status-not-ready.svg", "status-ready.svg", "zoom-in.svg",
        "zoom-out.svg", "zoom-reset.svg", "icons/remove.svg",
        "zoom-in-dark.svg", "zoom-out-dark.svg", "zoom-reset-dark.svg",
        "extensions/pen-block-icon.svg", "extensions/music-block-icon.svg", "extensions/microbit-block-icon.svg", "extensions/wedo2-block-icon.svg"
    )
}

#[allow(dead_code)]
pub(crate) fn media(file: &str) -> Option<egui::ImageSource<'static>> {
    media_for_theme(file, BlockTheme::Three)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    size: [f32; 2],
    pan: [f32; 2],
    zoom: f32,
    srgb: u32,
    grid_spacing: f32,
    ppp: f32,
    grid_color: [f32; 4],
    grid_center: [f32; 2],
    grid_half_length: f32,
    snap_text: f32,
    grid_workspace: [f32; 4],
    grid_flyout: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TextVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [u8; 4],
}

struct GpuSolidBatch {
    source: Weak<SolidBatch>,
    source_ptr: usize,
    uploaded_revision: u64,
    path_fills: Option<PathFills>,
    vertex_len: usize,
    vertex_capacity: usize,
    index_capacity: usize,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

/// 次に作り直すときの容量。ぴったりだと毎回作り直しになるため、余裕を持たせる。
fn grown_capacity(len: usize) -> usize {
    (len.saturating_mul(3) / 2 + 1).next_power_of_two().max(len)
}

#[cfg(target_arch = "wasm32")]
const MAX_ATLAS_WIDTH: u32 = 2048;
#[cfg(target_arch = "wasm32")]
const MAX_ATLAS_HEIGHT: u32 = 4096;
#[cfg(target_arch = "wasm32")]
const STRIP_MAX_HEIGHT: u32 = 2048;

#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy)]
struct AtlasGlyph {
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    /// Offset from text left-center world anchor in world units at the atlas build scale.
    offset_min: [f32; 2],
    size: [f32; 2],
}

#[cfg(target_arch = "wasm32")]
#[derive(Clone, PartialEq, Eq, Hash)]
struct AtlasKey {
    text: String,
    weight: rw_theme::text::Weight,
    /// Quantized rasterization scale (zoom * ppp * 1000).
    scale_q: u32,
    /// Base world font size bits (usually 16.0).
    font_size_bits: u32,
    phase_x: u8,
    /// CSS `direction` the run shapes with (scratch-blocks/core/field.js:641-648).
    rtl: bool,
}

#[cfg(target_arch = "wasm32")]
struct GpuTextAtlas {
    shelf: AtlasShelf,
    texture: wgpu::Texture,
    mip_views: Vec<wgpu::TextureView>,
    bind_group: wgpu::BindGroup,
    mip_sampler: wgpu::Sampler,
    entries: FxHashMap<AtlasKey, AtlasGlyph>,
    last_used: f64,
}

#[cfg(target_arch = "wasm32")]
struct GpuTextBatch {
    source: Weak<TextScene>,
    zoom_state: BatchZoomState,
    uploaded_revision: u64,
    cpu_verts: Vec<TextVertex>,
    raster_origin_x: f32,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    script_vertex_ranges: Vec<Range<usize>>,
    script_index_ranges: Vec<Range<u32>>,
}

struct Pipelines {
    solid: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    text: wgpu::RenderPipeline,
    view_bgl: wgpu::BindGroupLayout,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    atlas_bgl: wgpu::BindGroupLayout,
    #[cfg(target_arch = "wasm32")]
    mip: wgpu::RenderPipeline,
    #[cfg(target_arch = "wasm32")]
    mip_bgl: wgpu::BindGroupLayout,
}

struct Uniforms {
    uploaded: Option<Uniform>,
    buffer: wgpu::Buffer,
    binding: wgpu::BindGroup,
}

#[derive(Default)]
struct Gpu {
    pipelines: FxHashMap<wgpu::TextureFormat, Pipelines>,
    group_outputs: FxHashMap<egui::Id, group_opacity::Output>,
    group_pipelines: FxHashMap<wgpu::TextureFormat, group_opacity::Pipelines>,
    solid_batches: FxHashMap<(usize, egui::Id), GpuSolidBatch>,
    uniforms: FxHashMap<(egui::Id, wgpu::TextureFormat), Uniforms>,
    /// Dedicated GPU text atlas per render slot (workspace, flyout, drag, preview) so
    /// separate slots can never clobber or ping-pong reset each other's texture.
    #[cfg(target_arch = "wasm32")]
    atlases: FxHashMap<egui::Id, GpuTextAtlas>,
    #[cfg(target_arch = "wasm32")]
    text_batches: FxHashMap<(usize, egui::Id), GpuTextBatch>,
}

struct DrawLayer {
    solid_ranges: Vec<Range<u32>>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    scripts: Vec<usize>,
}

struct PaintWorkspace {
    solid: Arc<SolidBatch>,
    path_fills: Option<PathFills>,
    visibility: Arc<Visibility>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    world: Rect,
    groups: Option<group_opacity::Scene>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    text: Arc<TextScene>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    draw_text: bool,
    view: View,
    rect: Rect,
    format: wgpu::TextureFormat,
    slot: egui::Id,
    grid: Option<GridSpec>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    now: f64,
}

impl PaintWorkspace {
    fn solid_key(&self) -> (usize, egui::Id) {
        // バッファはスロットごとに使い回す。配置が変わっても作り直さず書き込む。
        (0, self.slot)
    }
}

impl CallbackTrait for PaintWorkspace {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        #[cfg(target_arch = "wasm32")]
        let perf_start = perf::first_prepare();

        if !resources.contains::<Gpu>() {
            resources.insert(Gpu::default());
        }
        let gpu = resources
            .get_mut::<Gpu>()
            .expect("block renderer initialized");

        // バッファはスロットごとに使い回すため、配置が落ちてもここでは捨てない。
        #[cfg(target_arch = "wasm32")]
        {
            gpu.text_batches.retain(|_, b| b.source.strong_count() != 0);
            let now = self.now;
            let active_slot = self.slot;
            gpu.atlases.retain(|slot, atlas| {
                *slot == active_slot
                    || now - atlas.last_used < 30.0
                    || gpu.text_batches.keys().any(|(_, s)| s == slot)
            });
        }

        #[cfg(target_arch = "wasm32")]
        let perf_pipelines = perf::mark(perf_start);
        let pipelines = gpu
            .pipelines
            .entry(self.format)
            .or_insert_with(|| create_pipelines(device, self.format));
        #[cfg(target_arch = "wasm32")]
        perf::span("first-paint-pipelines", perf_pipelines);

        // 1. Upload unified solid geometry ONCE per Layout, and apply surgical script
        // translations via partial `queue.write_buffer` when `Layout::translate_script` ran.
        if !self.solid.indices.is_empty() {
            let key = self.solid_key();
            let source_ptr = Arc::as_ptr(&self.solid) as usize;
            let need_capacity = gpu.solid_batches.get(&key).is_none_or(|b| {
                b.vertex_capacity < self.solid.vertices.len()
                    || b.index_capacity < self.solid.indices.len()
            });
            if need_capacity {
                // 同じ頂点を別の表示先が既に送出していれば、色を変えない限り再送出しない。
                let reusable = self.path_fills.is_none().then(|| {
                    let source = Arc::downgrade(&self.solid);
                    gpu.solid_batches.values().find_map(|batch| {
                        (batch.path_fills.is_none()
                            && batch.vertex_capacity >= self.solid.vertices.len()
                            && batch.index_capacity >= self.solid.indices.len()
                            && Weak::ptr_eq(&batch.source, &source))
                        .then(|| {
                            (
                                batch.uploaded_revision,
                                batch.vertex_capacity,
                                batch.index_capacity,
                                batch.vertices.clone(),
                                batch.indices.clone(),
                            )
                        })
                    })
                });
                if let Some(Some((
                    uploaded_revision,
                    vertex_capacity,
                    index_capacity,
                    vertices,
                    indices,
                ))) = reusable
                {
                    gpu.solid_batches.insert(
                        key,
                        GpuSolidBatch {
                            source: Arc::downgrade(&self.solid),
                            source_ptr,
                            uploaded_revision,
                            path_fills: None,
                            vertex_len: self.solid.vertices.len(),
                            vertex_capacity,
                            index_capacity,
                            vertices,
                            indices,
                        },
                    );
                } else {
                    let vertex_capacity = grown_capacity(self.solid.vertices.len());
                    let index_capacity = grown_capacity(self.solid.indices.len());
                    let mut vertex_contents =
                        vec![0u8; vertex_capacity * std::mem::size_of::<SolidVertex>()];
                    let vertex_bytes = bytemuck::cast_slice(&self.solid.vertices);
                    vertex_contents[..vertex_bytes.len()].copy_from_slice(vertex_bytes);
                    let mut index_contents = vec![0u8; index_capacity * std::mem::size_of::<u32>()];
                    let index_bytes = bytemuck::cast_slice(&self.solid.indices);
                    index_contents[..index_bytes.len()].copy_from_slice(index_bytes);
                    gpu.solid_batches.insert(
                        key,
                        GpuSolidBatch {
                            source: Arc::downgrade(&self.solid),
                            source_ptr,
                            uploaded_revision: self.solid.revision,
                            path_fills: None,
                            vertex_len: self.solid.vertices.len(),
                            vertex_capacity,
                            index_capacity,
                            vertices: device.create_buffer_init(
                                &wgpu::util::BufferInitDescriptor {
                                    label: Some("RustWarp workspace solid vertices"),
                                    contents: &vertex_contents,
                                    usage: wgpu::BufferUsages::VERTEX
                                        | wgpu::BufferUsages::COPY_DST,
                                },
                            ),
                            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("RustWarp workspace solid indices"),
                                contents: &index_contents,
                                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                            }),
                        },
                    );
                }
            }
            let batch = gpu
                .solid_batches
                .get_mut(&key)
                .expect("solid buffer initialized");
            let source_changed = batch.source_ptr != source_ptr;
            let geometry_changed = source_changed || batch.uploaded_revision != self.solid.revision;
            let fills_changed = match (&batch.path_fills, &self.path_fills) {
                (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
                (None, None) => false,
                _ => true,
            };
            let write_vertices = |start, vertices: &[SolidVertex]| {
                queue.write_buffer(
                    &batch.vertices,
                    (start * size_of::<SolidVertex>()) as u64,
                    bytemuck::cast_slice(vertices),
                );
            };
            if fills_changed && let Some(old_fills) = &batch.path_fills {
                for (range, _) in old_fills.iter() {
                    if !range.is_empty() {
                        write_vertices(range.start, &self.solid.vertices[range.clone()]);
                    }
                }
            }
            if geometry_changed && source_changed {
                queue.write_buffer(
                    &batch.vertices,
                    0,
                    bytemuck::cast_slice(&self.solid.vertices),
                );
                queue.write_buffer(&batch.indices, 0, bytemuck::cast_slice(&self.solid.indices));
            } else if geometry_changed {
                let first_logged = self
                    .solid
                    .translated_scripts
                    .first()
                    .map_or(u64::MAX, |&(rev, _)| rev);
                if batch.uploaded_revision.wrapping_add(1) >= first_logged {
                    for &(rev, script_idx) in &self.solid.translated_scripts {
                        if rev <= batch.uploaded_revision {
                            continue;
                        }
                        if let Some(v_range) = self.solid.script_vertex_ranges.get(script_idx)
                            && v_range.start < v_range.end
                            && v_range.end <= self.solid.vertices.len()
                        {
                            let byte_offset = (v_range.start * size_of::<SolidVertex>()) as u64;
                            queue.write_buffer(
                                &batch.vertices,
                                byte_offset,
                                bytemuck::cast_slice(&self.solid.vertices[v_range.clone()]),
                            );
                        }
                    }
                } else {
                    queue.write_buffer(
                        &batch.vertices,
                        0,
                        bytemuck::cast_slice(&self.solid.vertices),
                    );
                }
            }
            if (geometry_changed || fills_changed)
                && let Some(new_fills) = &self.path_fills
            {
                let mut vertices = Vec::new();
                for (range, color) in new_fills.iter().filter(|(range, _)| !range.is_empty()) {
                    vertices.clear();
                    vertices.extend_from_slice(&self.solid.vertices[range.clone()]);
                    tint_vertices(&mut vertices, *color);
                    write_vertices(range.start, &vertices);
                }
            }
            batch.uploaded_revision = self.solid.revision;
            batch.source_ptr = source_ptr;
            batch.vertex_len = self.solid.vertices.len();
            batch.path_fills.clone_from(&self.path_fills);
        }

        // 2. On wasm32, prepare/cache the per-slot world-space GPU Text Atlas & quad buffer!
        #[cfg(target_arch = "wasm32")]
        let perf_text = perf::mark(perf_start);
        let ppp = screen.pixels_per_point.max(0.001);
        #[cfg(target_arch = "wasm32")]
        let mut snap_text = false;
        #[cfg(not(target_arch = "wasm32"))]
        let snap_text = false;
        #[cfg(target_arch = "wasm32")]
        if self.draw_text && !self.text.runs.is_empty() {
            let atlas_bgl = &pipelines.atlas_bgl;
            let mip_pipeline = &pipelines.mip;
            let mip_bgl = &pipelines.mip_bgl;
            let atlas = gpu
                .atlases
                .entry(self.slot)
                .or_insert_with(|| GpuTextAtlas::new(device, atlas_bgl, self.now));
            atlas.last_used = self.now;

            let effective_scale = (self.view.zoom * ppp).max(0.1);
            // Translation shifts the phase only when it lands between device pixels.
            let raster_origin_x = (self.view.origin.x * ppp).rem_euclid(1.0);
            let batch_key = (Arc::as_ptr(&self.text) as usize, self.slot);

            // Apply surgical script translations directly to cached GPU text vertices.
            let mut text_rev_desync = gpu.text_batches.get(&batch_key).is_some_and(|batch| {
                batch.zoom_state.built_scale == effective_scale
                    && batch.raster_origin_x != raster_origin_x
            });
            if let Some(existing) = gpu.text_batches.get_mut(&batch_key)
                && existing.zoom_state.atlas_generation == atlas.shelf.generation
                && existing.uploaded_revision != self.text.revision
                && !text_rev_desync
            {
                let first_logged = self
                    .text
                    .translated_scripts
                    .first()
                    .map_or(u64::MAX, |&(rev, _, _)| rev);
                let uploaded_revision = existing.uploaded_revision;
                let updates = self
                    .text
                    .translated_scripts
                    .iter()
                    .filter(|&&(rev, _, _)| rev > uploaded_revision);
                // A subpixel move can change a glyph's raster phase. Rebuild
                // that batch so its quads point at the correct atlas cells.
                if existing.uploaded_revision.wrapping_add(1) >= first_logged
                    && updates.clone().all(|&(_, _, delta)| {
                        (delta.x * existing.zoom_state.built_scale).fract() == 0.0
                    })
                {
                    for &(_, script_idx, delta) in updates {
                        if let Some(v_range) =
                            existing.script_vertex_ranges.get(script_idx).cloned()
                            && v_range.start < v_range.end
                            && v_range.end <= existing.cpu_verts.len()
                        {
                            for v in &mut existing.cpu_verts[v_range.clone()] {
                                v.pos[0] += delta.x;
                                v.pos[1] += delta.y;
                            }
                            let byte_offset = (v_range.start * size_of::<TextVertex>()) as u64;
                            queue.write_buffer(
                                &existing.vertices,
                                byte_offset,
                                bytemuck::cast_slice(&existing.cpu_verts[v_range]),
                            );
                        }
                    }
                    existing.uploaded_revision = self.text.revision;
                } else {
                    text_rev_desync = true;
                }
            }

            let missing_visible_script = gpu.text_batches.get(&batch_key).is_some_and(|existing| {
                existing.zoom_state.packed_world.is_some()
                    && self.visibility.scripts.iter().any(|&(idx, _)| {
                        !self
                            .text
                            .script_run_ranges
                            .get(idx)
                            .is_none_or(Range::is_empty)
                            && existing
                                .script_vertex_ranges
                                .get(idx)
                                .is_none_or(Range::is_empty)
                    })
            });

            let decision = decide_text_batch_build(
                gpu.text_batches
                    .get_mut(&batch_key)
                    .map(|b| &mut b.zoom_state),
                atlas.shelf.generation,
                text_rev_desync,
                self.world,
                missing_visible_script,
                effective_scale,
                self.now,
            );

            // 初回は見えている範囲だけ詰める。余白分はスクロールで必要になったときに足す。
            let first_pack = !gpu.text_batches.contains_key(&batch_key);
            if let TextBatchBuild::Rebuild {
                scale: build_scale,
                preserve_debounce,
            } = decision
                && let Some(batch) = build_text_batch(
                    device,
                    queue,
                    encoder,
                    atlas,
                    mip_pipeline,
                    mip_bgl,
                    &self.text,
                    self.world,
                    if first_pack {
                        self.world
                    } else {
                        expand_pack_world(self.world)
                    },
                    &self.visibility.pack_script_ids,
                    build_scale,
                    raster_origin_x,
                    self.now,
                    preserve_debounce,
                )
            {
                gpu.text_batches.insert(batch_key, batch);
            }
            if let Some(batch) = gpu.text_batches.get(&batch_key)
                && batch.zoom_state.atlas_generation == atlas.shelf.generation
            {
                snap_text = (effective_scale - batch.zoom_state.built_scale).abs() < 0.02;
            }
        }

        #[cfg(target_arch = "wasm32")]
        perf::span("first-paint-text", perf_text);

        // 3. Write the view and grid uniform for this pan and zoom.
        let left = (self.rect.min.x * ppp).round().max(0.0);
        let top = (self.rect.min.y * ppp).round().max(0.0);
        let right = (self.rect.max.x * ppp)
            .round()
            .min(screen.size_in_pixels[0] as f32);
        let bottom = (self.rect.max.y * ppp)
            .round()
            .min(screen.size_in_pixels[1] as f32);
        let vp_min = pos2(left / ppp, top / ppp);
        let vp_size = [(right - left).max(1.0) / ppp, (bottom - top).max(1.0) / ppp];
        let pan = self.view.origin - vp_min;
        let (grid_spacing, grid_color, grid_center, grid_half_length) = match self.grid {
            Some(g) => {
                let c = g.color.to_array();
                let geometry = g.geometry();
                let center = geometry.center - vp_min;
                (
                    geometry.period,
                    [
                        f32::from(c[0]) / 255.0,
                        f32::from(c[1]) / 255.0,
                        f32::from(c[2]) / 255.0,
                        f32::from(c[3]) / 255.0,
                    ],
                    [center.x, center.y],
                    geometry.half_length,
                )
            }
            None => (0.0, [0.0; 4], [0.0, 0.0], 1.0),
        };
        let flags = u32::from(self.format.is_srgb());
        let (grid_workspace, grid_flyout) =
            self.grid
                .and_then(|grid| grid.cover)
                .map_or(([0.0; 4], [0.0; 4]), |cover| {
                    let workspace = cover.workspace.to_array().map(|c| f32::from(c) / 255.0);
                    let mut flyout = cover.flyout.to_array().map(|c| f32::from(c) / 255.0);
                    flyout[3] = GridCover::OPACITY;
                    (workspace, flyout)
                });
        let uniform = Uniform {
            size: vp_size,
            pan: [pan.x, pan.y],
            zoom: self.view.zoom,
            srgb: flags,
            grid_spacing,
            ppp,
            grid_color,
            grid_center,
            grid_half_length,
            snap_text: if snap_text { 1.0 } else { 0.0 },
            grid_workspace,
            grid_flyout,
        };
        let view_bgl = &pipelines.view_bgl;
        let draw = gpu
            .uniforms
            .entry((self.slot, self.format))
            .or_insert_with(|| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("RustWarp workspace view"),
                    size: size_of::<Uniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("RustWarp workspace view"),
                    layout: view_bgl,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                });
                Uniforms {
                    uploaded: None,
                    buffer,
                    binding,
                }
            });
        if draw.uploaded.as_ref().map(bytemuck::bytes_of) != Some(bytemuck::bytes_of(&uniform)) {
            queue.write_buffer(&draw.buffer, 0, bytemuck::bytes_of(&uniform));
            draw.uploaded = Some(uniform);
        }

        if let Some(groups) = &self.groups {
            let group_pipelines = gpu
                .group_pipelines
                .entry(self.format)
                .or_insert_with(|| group_opacity::Pipelines::new(device, self.format, pipelines));
            #[cfg(target_arch = "wasm32")]
            let text = gpu.atlases.get(&self.slot).and_then(|atlas| {
                gpu.text_batches
                    .get(&(Arc::as_ptr(&self.text) as usize, self.slot))
                    .filter(|batch| batch.zoom_state.atlas_generation == atlas.shelf.generation)
                    .map(|batch| (atlas, batch))
            });
            let output = groups.prepare(
                device,
                queue,
                encoder,
                self.format,
                pipelines,
                group_pipelines,
                &draw.binding,
                uniform,
                vp_min,
                gpu.solid_batches.get(&self.solid_key()),
                #[cfg(target_arch = "wasm32")]
                text,
                gpu.group_outputs.remove(&self.slot),
            );
            gpu.group_outputs.insert(self.slot, output);
        } else {
            gpu.group_outputs.remove(&self.slot);
        }

        #[cfg(target_arch = "wasm32")]
        {
            perf::span("first-paint-prepare", perf_start);
            if perf_start.is_some() {
                perf::mark_js("first-paint-prepared");
            }
        }

        Vec::new()
    }

    fn paint(
        &self,
        _: egui::epaint::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(gpu) = resources.get::<Gpu>() else {
            return;
        };
        let Some(pipelines) = gpu.pipelines.get(&self.format) else {
            return;
        };
        let Some(draw) = gpu.uniforms.get(&(self.slot, self.format)) else {
            return;
        };

        // Pass 1: Procedural background grid (1 draw call, 3 vertices!)
        if self.grid.is_some() {
            pass.set_pipeline(&pipelines.grid);
            pass.set_bind_group(0, &draw.binding, &[]);
            pass.draw(0..3, 0..1);
        }

        if self.groups.is_some() {
            if let Some(output) = gpu.group_outputs.get(&self.slot) {
                let pipeline = &gpu.group_pipelines[&self.format].composite;
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &output.binding, &[]);
                pass.draw(0..3, 0..1);
            }
            return;
        }

        if let Some(layers) = self
            .visibility
            .overlap_layers
            .get()
            .filter(|layers| !layers.is_empty())
        {
            // Overlapping visible scripts: interleave solid + text per back-to-front layer so
            // lower scripts' text never bleeds through higher scripts' bodies.
            let solid_batch = gpu.solid_batches.get(&self.solid_key());
            #[cfg(target_arch = "wasm32")]
            let text_ready = if self.draw_text {
                gpu.atlases.get(&self.slot).and_then(|atlas| {
                    gpu.text_batches
                        .get(&(Arc::as_ptr(&self.text) as usize, self.slot))
                        .filter(|b| {
                            b.index_count > 0
                                && b.zoom_state.atlas_generation == atlas.shelf.generation
                        })
                        .map(|b| (atlas, b))
                })
            } else {
                None
            };
            for layer in layers {
                if !layer.solid_ranges.is_empty()
                    && let Some(batch) = solid_batch
                {
                    pass.set_pipeline(&pipelines.solid);
                    pass.set_bind_group(0, &draw.binding, &[]);
                    pass.set_vertex_buffer(0, batch.vertices.slice(..));
                    pass.set_index_buffer(batch.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for range in &layer.solid_ranges {
                        pass.draw_indexed(range.clone(), 0, 0..1);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                if let Some((atlas, tbatch)) = text_ready {
                    let mut text_ranges: Vec<Range<u32>> = Vec::new();
                    for &script_idx in &layer.scripts {
                        let Some(range) = tbatch.script_index_ranges.get(script_idx) else {
                            continue;
                        };
                        if range.is_empty() {
                            continue;
                        }
                        if let Some(last) = text_ranges.last_mut()
                            && last.end == range.start
                        {
                            last.end = range.end;
                        } else {
                            text_ranges.push(range.clone());
                        }
                    }
                    if !text_ranges.is_empty() {
                        pass.set_pipeline(&pipelines.text);
                        pass.set_bind_group(0, &draw.binding, &[]);
                        pass.set_bind_group(1, &atlas.bind_group, &[]);
                        pass.set_vertex_buffer(0, tbatch.vertices.slice(..));
                        pass.set_index_buffer(tbatch.indices.slice(..), wgpu::IndexFormat::Uint32);
                        for range in &text_ranges {
                            pass.draw_indexed(range.clone(), 0, 0..1);
                        }
                    }
                }
            }
            return;
        }

        // Pass 2: Unified solid block geometry (1 buffer bind, 1 draw call when zoomed out!)
        if !self.visibility.ranges.is_empty()
            && let Some(batch) = gpu.solid_batches.get(&self.solid_key())
        {
            pass.set_pipeline(&pipelines.solid);
            pass.set_bind_group(0, &draw.binding, &[]);
            pass.set_vertex_buffer(0, batch.vertices.slice(..));
            pass.set_index_buffer(batch.indices.slice(..), wgpu::IndexFormat::Uint32);
            for range in &self.visibility.ranges {
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }

        // Pass 3: World-space GPU Text Atlas (per-slot atlas + generation guard, frustum-culled!)
        #[cfg(target_arch = "wasm32")]
        if self.draw_text
            && let Some(atlas) = gpu.atlases.get(&self.slot)
            && let Some(batch) = gpu
                .text_batches
                .get(&(Arc::as_ptr(&self.text) as usize, self.slot))
            && batch.index_count > 0
            && batch.zoom_state.atlas_generation == atlas.shelf.generation
        {
            let mut text_ranges: Vec<Range<u32>> = Vec::new();
            for &(script_idx, _) in &self.visibility.scripts {
                let Some(range) = batch.script_index_ranges.get(script_idx) else {
                    continue;
                };
                if range.is_empty() {
                    continue;
                }
                if let Some(last) = text_ranges.last_mut()
                    && last.end == range.start
                {
                    last.end = range.end;
                } else {
                    text_ranges.push(range.clone());
                }
            }
            if !text_ranges.is_empty() {
                pass.set_pipeline(&pipelines.text);
                pass.set_bind_group(0, &draw.binding, &[]);
                pass.set_bind_group(1, &atlas.bind_group, &[]);
                pass.set_vertex_buffer(0, batch.vertices.slice(..));
                pass.set_index_buffer(batch.indices.slice(..), wgpu::IndexFormat::Uint32);
                for range in &text_ranges {
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl GpuTextAtlas {
    fn new(device: &wgpu::Device, atlas_bgl: &wgpu::BindGroupLayout, now: f64) -> Self {
        let max_dim = device.limits().max_texture_dimension_2d;
        let width = max_dim.min(MAX_ATLAS_WIDTH);
        let height = max_dim.min(MAX_ATLAS_HEIGHT);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("RustWarp block text atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: ATLAS_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let full_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mip_views = (0..ATLAS_MIPS)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("RustWarp block text sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let mip_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("RustWarp atlas mip sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RustWarp block text atlas bind group"),
            layout: atlas_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            shelf: AtlasShelf::new(width, height),
            texture,
            mip_views,
            bind_group,
            mip_sampler,
            entries: FxHashMap::default(),
            last_used: now,
        }
    }

    /// Clear all mip levels to transparent and submit immediately so the clear executes
    /// strictly BEFORE subsequent `queue.write_texture` / `copy_external_image_to_texture` calls.
    fn clear_all_mips(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut clear_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("RustWarp block text atlas clear"),
        });
        for view in &self.mip_views {
            let _rpass = clear_encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("RustWarp atlas mip clear pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
        }
        queue.submit(std::iter::once(clear_encoder.finish()));
    }

    fn reset(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.entries.clear();
        self.shelf.reset();
        self.clear_all_mips(device, queue);
    }

    fn peek_next_y(&self, w: u32) -> u32 {
        self.shelf.peek_next_y(w)
    }

    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        self.shelf.alloc(w, h)
    }

    fn generate_mipmaps(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        mip_pipeline: &wgpu::RenderPipeline,
        mip_bgl: &wgpu::BindGroupLayout,
    ) {
        for level in 1..ATLAS_MIPS as usize {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RustWarp atlas mip bg"),
                layout: mip_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.mip_views[level - 1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.mip_sampler),
                    },
                ],
            });
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("RustWarp atlas mip pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.mip_views[level],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(mip_pipeline);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.draw(0..3, 0..1);
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(clippy::too_many_arguments)]
fn build_text_batch(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    atlas: &mut GpuTextAtlas,
    mip_pipeline: &wgpu::RenderPipeline,
    mip_bgl: &wgpu::BindGroupLayout,
    scene: &Arc<TextScene>,
    world: Rect,
    pack_world: Rect,
    pack_script_ids: &[usize],
    build_scale: f32,
    raster_origin_x: f32,
    now: f64,
    preserve_debounce: Option<(f32, f64)>,
) -> Option<GpuTextBatch> {
    let atlas_w = atlas.shelf.width;
    let atlas_h = atlas.shelf.height;
    let max_cell_w = atlas_w.saturating_sub(ATLAS_PAD * 2).max(64);
    let max_cell_h = STRIP_MAX_HEIGHT
        .min(atlas_h)
        .saturating_sub(ATLAS_PAD * 2)
        .max(32);
    let cell_border_px = (CELL_BORDER as u32) * 2;
    let max_chunk_w = f64::from(max_cell_w.saturating_sub(cell_border_px + 2).max(32));
    let max_chunk_h = f64::from(max_cell_h.saturating_sub(cell_border_px + 2).max(24));

    let full_scene =
        should_pack_full_scene(scene.unique_strings.len(), scene.runs.len(), build_scale);
    let pack_world_opt = (!full_scene).then_some(pack_world);
    let visible_query = run_query_rect(world);
    let margin_query = run_query_rect(pack_world);

    // 1. Collect unique (string_id, world_size) pairs and tile oversized strings into chunks
    // so arbitrarily long labels render continuously at arbitrary zoom * DPR without clamping.
    #[derive(Default)]
    struct RasterRun {
        center_offset: f32,
        chunks: Vec<PackItem>,
    }
    #[derive(Clone)]
    struct PackItem {
        key: AtlasKey,
        x_offset_wu: f32,
        style: TextStyle,
        raster_scale: f32,
        ink: text::TextInk,
        left: i32,
        top: i32,
        w: u32,
        h: u32,
    }

    // Same string can shape differently as a label vs a number field, so the direction is part
    // of the raster cache key.
    let mut chunk_map: FxHashMap<(u32, u32, bool), RasterRun> = FxHashMap::default();
    let mut to_pack: Vec<PackItem> = Vec::new();
    let mut seen_pack: FxHashMap<AtlasKey, ()> = FxHashMap::default();

    let push_chunk = |chunk_text: &str,
                      x_offset_wu: f32,
                      world_size: f32,
                      size_bits: u32,
                      direction: TextDirection,
                      chunks: &mut Vec<PackItem>| {
        if chunk_text.is_empty() {
            return;
        }
        let base_style = TextStyle::new(Font::Blocks, world_size * build_scale)
            .weight(scene.weight)
            .direction(direction);
        let Some(mut ink) = text::measure_ink(chunk_text, base_style) else {
            return;
        };
        if !ink.ink_left.is_finite()
            || !ink.ink_right.is_finite()
            || !ink.ink_ascent.is_finite()
            || !ink.ink_descent.is_finite()
            || !ink.line_height.is_finite()
            || !ink.baseline.is_finite()
        {
            return;
        }
        let mut raster_scale = 1.0_f32;
        let pad_f = f64::from(CELL_BORDER * 2) + 2.0;
        let raw_w = ink.ink_left + ink.ink_right + pad_f;
        let raw_h = ink.ink_ascent + ink.ink_descent + pad_f;
        let mut style = base_style;
        let scale_w = if raw_w > max_chunk_w && raw_w > 0.0 {
            max_chunk_w / raw_w
        } else {
            1.0
        };
        let scale_h = if raw_h > max_chunk_h && raw_h > 0.0 {
            max_chunk_h / raw_h
        } else {
            1.0
        };
        let min_dim_scale = scale_w.min(scale_h);
        if min_dim_scale < 1.0 {
            raster_scale = min_dim_scale.clamp(0.05, 1.0) as f32;
            style = TextStyle::new(Font::Blocks, world_size * build_scale * raster_scale)
                .weight(scene.weight)
                .direction(direction);
            let Some(scaled_ink) = text::measure_ink(chunk_text, style) else {
                return;
            };
            ink = scaled_ink;
        }
        if ink.ink_left + ink.ink_right <= 0.0 || ink.ink_ascent + ink.ink_descent <= 0.0 {
            return;
        }
        let left = (-ink.ink_left).floor() as i32 - CELL_BORDER;
        let right = ink.ink_right.ceil() as i32 + CELL_BORDER;
        let top = (-ink.ink_ascent).floor() as i32 - CELL_BORDER;
        let bottom = ink.ink_descent.ceil() as i32 + CELL_BORDER;
        let Some(w) = right
            .checked_sub(left)
            .and_then(|d| u32::try_from(d).ok())
            .filter(|&v| v >= 4 && v <= max_cell_w)
        else {
            return;
        };
        let Some(h) = bottom
            .checked_sub(top)
            .and_then(|d| u32::try_from(d).ok())
            .filter(|&v| v >= 4 && v <= max_cell_h)
        else {
            return;
        };
        let key_scale_q = (build_scale * raster_scale * 1000.0).round().max(1.0) as u32;
        chunks.push(PackItem {
            key: AtlasKey {
                text: chunk_text.to_owned(),
                weight: scene.weight,
                scale_q: key_scale_q,
                font_size_bits: size_bits,
                phase_x: 0,
                rtl: direction.is_rtl(),
            },
            x_offset_wu,
            style,
            raster_scale,
            ink,
            left,
            top,
            w,
            h,
        });
    };

    let raster_run = |run: &crate::layout::TextRun, size_bits| {
        let Some(full_text) = scene.unique_strings.get(run.string_id as usize) else {
            return RasterRun::default();
        };
        if full_text.is_empty() {
            return RasterRun::default();
        }
        let world_size = run.world_size;
        let direction = run.direction;
        let style = TextStyle::new(Font::Blocks, world_size * build_scale)
            .weight(scene.weight)
            .direction(direction);
        let mut chunks = Vec::new();
        let pad_f = f64::from(CELL_BORDER * 2) + 2.0;
        let ink = text::measure_ink(full_text, style);
        let fits_single = ink.is_some_and(|ink| {
            ink.ink_left.is_finite()
                && ink.ink_right.is_finite()
                && (ink.ink_left + ink.ink_right + pad_f) <= max_chunk_w
        });
        if fits_single {
            push_chunk(
                full_text,
                0.0,
                world_size,
                size_bits,
                direction,
                &mut chunks,
            );
        } else {
            // Greedy binary split along char boundaries so each chunk fits in `max_chunk_w`.
            let char_starts: Vec<usize> = full_text
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(full_text.len()))
                .collect();
            let mut idx = 0usize;
            let mut x_offset_wu = 0.0_f32;
            while idx + 1 < char_starts.len() {
                let start_byte = char_starts[idx];
                let mut lo = idx + 1;
                let mut hi = char_starts.len() - 1;
                let mut best = idx + 1;
                while lo <= hi {
                    let mid = (lo + hi) / 2;
                    let slice = &full_text[start_byte..char_starts[mid]];
                    let fits = text::measure_ink(slice, style).is_some_and(|ink| {
                        ink.ink_left.is_finite()
                            && ink.ink_right.is_finite()
                            && (ink.ink_left + ink.ink_right + pad_f) <= max_chunk_w
                    });
                    if fits {
                        best = mid;
                        lo = mid + 1;
                    } else if mid == idx + 1 {
                        best = mid;
                        break;
                    } else {
                        hi = mid - 1;
                    }
                }
                let slice = &full_text[start_byte..char_starts[best]];
                push_chunk(
                    slice,
                    x_offset_wu,
                    world_size,
                    size_bits,
                    direction,
                    &mut chunks,
                );
                let advance_px = text::measure_ink(slice, style)
                    .map(|ink| ink.width)
                    .filter(|a| a.is_finite() && *a > 0.0)
                    .unwrap_or(0.0);
                x_offset_wu += advance_px / build_scale.max(0.001);
                idx = best;
            }
        }
        let center_offset = ink
            .filter(|ink| ink.width.is_finite() && ink.width > 0.0)
            .map_or(0.0, |ink| {
                centered_text_offset(run.world_advance, ink.width as f32 / build_scale)
            });
        RasterRun {
            center_offset,
            chunks,
        }
    };

    let chunk_key = |chunk: &PackItem, x: f32| {
        let mut key = chunk.key.clone();
        if chunk.raster_scale == 1.0 {
            let x_px = f64::from(x) * f64::from(build_scale) + f64::from(raster_origin_x);
            key.phase_x = text_x_phase(x_px);
        }
        key
    };
    let mut collect_run = |run: &crate::layout::TextRun| {
        let pair = (
            run.string_id,
            run.world_size.to_bits(),
            run.direction.is_rtl(),
        );
        let raster = chunk_map
            .entry(pair)
            .or_insert_with(|| raster_run(run, pair.1));
        for chunk in &raster.chunks {
            let x = run.world_pos.x + raster.center_offset + chunk.x_offset_wu;
            let key = chunk_key(chunk, x);
            if seen_pack.insert(key.clone(), ()).is_none() {
                to_pack.push(PackItem {
                    key,
                    ..chunk.clone()
                });
            }
        }
    };

    if full_scene {
        for run in &scene.runs {
            collect_run(run);
        }
    } else {
        // Pack on-screen runs first so visible labels are always prioritized over off-screen margin.
        for &script_idx in pack_script_ids {
            let Some(run_range) = scene.script_run_ranges.get(script_idx) else {
                continue;
            };
            let Some(runs_slice) = scene.runs.get(run_range.clone()) else {
                continue;
            };
            for run in runs_slice {
                if visible_query.contains(run.world_pos) {
                    collect_run(run);
                }
            }
        }
        for &script_idx in pack_script_ids {
            let Some(run_range) = scene.script_run_ranges.get(script_idx) else {
                continue;
            };
            let Some(runs_slice) = scene.runs.get(run_range.clone()) else {
                continue;
            };
            for run in runs_slice {
                if margin_query.contains(run.world_pos) && !visible_query.contains(run.world_pos) {
                    collect_run(run);
                }
            }
        }
    }

    // 2. Pack missing entries directly into horizontal atlas bands; restart cleanly on reset.
    struct PendingUpload {
        key: AtlasKey,
        style: TextStyle,
        atlas_x: u32,
        atlas_y: u32,
        w: u32,
        h: u32,
        ink_left: i32,
        ink_top: i32,
        glyph: AtlasGlyph,
    }

    let mut pending: Vec<PendingUpload> = Vec::new();
    let mut band_y0 = 0u32;
    let mut band_first_x0 = 0u32;
    let mut band_max_x = 0u32;
    let mut band_max_y = 0u32;
    let mut uploaded_any = false;
    let inv_w = 1.0 / atlas_w as f32;
    let inv_h = 1.0 / atlas_h as f32;
    let use_external_copy = device.limits().max_compute_workgroups_per_dimension > 0;

    let flush_band = |pending: &mut Vec<PendingUpload>,
                      band_y0: &mut u32,
                      band_first_x0: &mut u32,
                      band_max_x: &mut u32,
                      band_max_y: &mut u32,
                      atlas: &mut GpuTextAtlas,
                      uploaded_any: &mut bool| {
        if pending.is_empty() {
            return;
        }
        let y0 = *band_y0;
        let first_x0 = *band_first_x0;
        let bw = (*band_max_x).clamp(1, atlas_w);
        let bh = band_max_y
            .saturating_sub(y0)
            .clamp(1, STRIP_MAX_HEIGHT.min(atlas_h.saturating_sub(y0).max(1)));
        let draws: Vec<text::AtlasDraw<'_>> = pending
            .iter()
            .map(|p| {
                let rel_y = p.atlas_y.saturating_sub(y0);
                text::AtlasDraw {
                    text: &p.key.text,
                    style: p.style,
                    origin_x: f64::from(p.atlas_x) - f64::from(p.ink_left)
                        + f64::from(text_phase_offset(p.key.phase_x)),
                    origin_y: f64::from(rel_y) - f64::from(p.ink_top),
                    scale: 1.0,
                    // Inset clip by 1px inside `CELL_BORDER = 2` so every cell's outermost
                    // 1px border is strictly transparent and tall glyphs cannot leak out.
                    clip_rect: [
                        f64::from(p.atlas_x) + 1.0,
                        f64::from(rel_y) + 1.0,
                        f64::from(p.w.saturating_sub(2)),
                        f64::from(p.h.saturating_sub(2)),
                    ],
                }
            })
            .collect();

        let mut copy_regions: Vec<(u32, u32, u32, u32, u32, u32)> = Vec::new();
        if first_x0 == 0 {
            if y0 + bh <= atlas_h {
                copy_regions.push((0, 0, 0, y0, bw, bh));
            }
        } else {
            let mut first_max_x = first_x0;
            let mut first_h = 0u32;
            let mut rest_y0 = u32::MAX;
            let mut rest_max_x = 0u32;
            for p in pending.iter() {
                if p.atlas_y == y0 {
                    first_max_x = first_max_x.max(p.atlas_x.saturating_add(p.w));
                    first_h = first_h.max(p.h);
                } else {
                    rest_y0 = rest_y0.min(p.atlas_y);
                    rest_max_x = rest_max_x.max(p.atlas_x.saturating_add(p.w));
                }
            }
            let first_w = first_max_x
                .saturating_sub(first_x0)
                .min(bw.saturating_sub(first_x0));
            let first_h = first_h.min(bh).min(atlas_h.saturating_sub(y0));
            if first_w > 0 && first_h > 0 && first_x0 + first_w <= atlas_w {
                copy_regions.push((first_x0, 0, first_x0, y0, first_w, first_h));
            }
            if rest_y0 < u32::MAX
                && let Some(rel_y) = rest_y0.checked_sub(y0)
            {
                let rest_w = rest_max_x.min(bw).min(atlas_w);
                let rest_h = (*band_max_y)
                    .saturating_sub(rest_y0)
                    .min(bh.saturating_sub(rel_y))
                    .min(atlas_h.saturating_sub(rest_y0));
                if rest_w > 0 && rest_h > 0 {
                    copy_regions.push((0, rel_y, 0, rest_y0, rest_w, rest_h));
                }
            }
        }

        let mut ok = false;
        if use_external_copy && let Some(canvas) = text::rasterize_atlas_canvas(bw, bh, &draws) {
            for &(src_x, src_y, dst_x, dst_y, copy_w, copy_h) in &copy_regions {
                queue.copy_external_image_to_texture(
                    &wgpu::CopyExternalImageSourceInfo {
                        source: wgpu::ExternalImageSource::HTMLCanvasElement(canvas.clone()),
                        origin: wgpu::Origin2d { x: src_x, y: src_y },
                        flip_y: false,
                    },
                    wgpu::CopyExternalImageDestInfo {
                        texture: &atlas.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: dst_x,
                            y: dst_y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                        color_space: wgpu::PredefinedColorSpace::Srgb,
                        premultiplied_alpha: true,
                    },
                    wgpu::Extent3d {
                        width: copy_w,
                        height: copy_h,
                        depth_or_array_layers: 1,
                    },
                );
            }
            ok = true;
        } else if let Some(rgba) = text::rasterize_atlas_batch(bw, bh, &draws) {
            let row_bytes = bw.saturating_mul(4);
            for &(src_x, src_y, dst_x, dst_y, copy_w, copy_h) in &copy_regions {
                let Some(start) = src_y
                    .checked_mul(bw)
                    .and_then(|p| p.checked_add(src_x))
                    .and_then(|p| p.checked_mul(4))
                    .map(|b| b as usize)
                else {
                    continue;
                };
                let needed_bytes = (copy_h.saturating_sub(1) as usize)
                    .saturating_mul(row_bytes as usize)
                    .saturating_add(copy_w.saturating_mul(4) as usize);
                if let Some(slice) = rgba.get(start..)
                    && slice.len() >= needed_bytes
                {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &atlas.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: dst_x,
                                y: dst_y,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        slice,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(row_bytes),
                            rows_per_image: None,
                        },
                        wgpu::Extent3d {
                            width: copy_w,
                            height: copy_h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            ok = true;
        }
        if ok {
            for p in pending.drain(..) {
                atlas.entries.insert(p.key, p.glyph);
            }
            *uploaded_any = true;
        } else {
            pending.clear();
        }
        *band_y0 = 0;
        *band_first_x0 = 0;
        *band_max_x = 0;
        *band_max_y = 0;
    };

    let mut did_reset = false;
    let mut overflowed_after_reset = false;
    let mut baseline_cache: FxHashMap<u32, Option<f32>> = FxHashMap::default();
    'pack: loop {
        for item in &to_pack {
            if atlas.entries.contains_key(&item.key) {
                continue;
            }
            let w = item.w;
            let h = item.h;

            // Flush before allocating if the next glyph would push the current band past STRIP_MAX_HEIGHT.
            if !pending.is_empty() {
                let next_y = atlas.peek_next_y(w);
                if next_y + h > band_y0 + STRIP_MAX_HEIGHT {
                    flush_band(
                        &mut pending,
                        &mut band_y0,
                        &mut band_first_x0,
                        &mut band_max_x,
                        &mut band_max_y,
                        atlas,
                        &mut uploaded_any,
                    );
                }
            }

            let prev_x = atlas.shelf.cursor_x;
            let prev_y = atlas.shelf.cursor_y;
            let (ax, ay) = match atlas.alloc(w, h) {
                Some(pos) => pos,
                None => {
                    if did_reset {
                        // Atlas genuinely cannot fit more unique strings in a single build; stop safely.
                        overflowed_after_reset = true;
                        break 'pack;
                    }
                    // Clear GPU texture to transparent and restart `to_pack` from scratch.
                    atlas.reset(device, queue);
                    pending.clear();
                    band_y0 = 0;
                    band_first_x0 = 0;
                    band_max_x = 0;
                    band_max_y = 0;
                    did_reset = true;
                    continue 'pack;
                }
            };

            if pending.is_empty() {
                band_y0 = ay;
                band_first_x0 = if ay == prev_y && prev_x > ATLAS_PAD {
                    ax
                } else {
                    0
                };
                band_max_x = ax + w;
                band_max_y = ay + h;
            } else {
                band_max_x = band_max_x.max(ax + w);
                band_max_y = band_max_y.max(ay + h);
            }

            let raster_scale = build_scale * item.raster_scale;
            let svg_baseline = *baseline_cache
                .entry(item.style.size.to_bits())
                .or_insert_with(|| {
                    let world_style = TextStyle {
                        size: f32::from_bits(item.key.font_size_bits),
                        ..item.style
                    };
                    svg_baseline_offset(world_style, raster_scale, "middle")
                        .map(|offset| offset * raster_scale)
                });
            let baseline_from_center = svg_baseline.unwrap_or_else(|| {
                let sample_style = TextStyle {
                    size: item.style.size * X_HEIGHT_SAMPLE_SCALE,
                    ..item.style
                };
                middle_baseline_offset(
                    text::measure_ink("x", sample_style).map(|m| m.ink_ascent),
                    X_HEIGHT_SAMPLE_SCALE,
                    item.ink.line_height,
                    item.ink.baseline,
                )
            });
            let inv_scale = 1.0 / raster_scale.max(0.001);
            let glyph = AtlasGlyph {
                uv_min: [ax as f32 * inv_w, ay as f32 * inv_h],
                uv_max: [(ax + w) as f32 * inv_w, (ay + h) as f32 * inv_h],
                offset_min: [
                    (item.left as f32 - text_phase_offset(item.key.phase_x)) * inv_scale,
                    (baseline_from_center + item.top as f32) * inv_scale,
                ],
                size: [w as f32 * inv_scale, h as f32 * inv_scale],
            };
            pending.push(PendingUpload {
                key: item.key.clone(),
                style: item.style,
                atlas_x: ax,
                atlas_y: ay,
                w,
                h,
                ink_left: item.left,
                ink_top: item.top,
                glyph,
            });
        }
        break 'pack;
    }

    flush_band(
        &mut pending,
        &mut band_y0,
        &mut band_first_x0,
        &mut band_max_x,
        &mut band_max_y,
        atlas,
        &mut uploaded_any,
    );
    if uploaded_any {
        atlas.generate_mipmaps(device, encoder, mip_pipeline, mip_bgl);
    }

    // 3. Emit world-space text quads into a GPU vertex + index buffer (all runs for small
    // scenes, or only runs inside the expanded viewport for large/zoomed workspaces).
    let quad_mult = if scene.shadow { 2 } else { 1 };
    let est_runs = if full_scene {
        scene.runs.len()
    } else {
        scene.runs.len().min(512)
    };
    let mut verts: Vec<TextVertex> = Vec::with_capacity(est_runs * 4 * quad_mult);
    let mut idxs: Vec<u32> = Vec::with_capacity(est_runs * 6 * quad_mult);

    let shadow_col = Color32::from_black_alpha(TEXT_SHADOW_ALPHA).to_array();
    let mut script_vertex_ranges = Vec::with_capacity(scene.script_run_ranges.len());
    let mut script_index_ranges = Vec::with_capacity(scene.script_run_ranges.len());
    let mut pack_cursor = 0usize;
    for (script_idx, run_range) in scene.script_run_ranges.iter().enumerate() {
        let v_start = verts.len();
        let i_start = idxs.len() as u32;
        if !full_scene {
            while pack_cursor < pack_script_ids.len() && pack_script_ids[pack_cursor] < script_idx {
                pack_cursor += 1;
            }
            if pack_script_ids.get(pack_cursor) != Some(&script_idx) {
                script_vertex_ranges.push(v_start..v_start);
                script_index_ranges.push(i_start..i_start);
                continue;
            }
        }
        let Some(runs_slice) = scene.runs.get(run_range.clone()) else {
            script_vertex_ranges.push(v_start..v_start);
            script_index_ranges.push(i_start..i_start);
            continue;
        };
        for run in runs_slice {
            if !full_scene && !margin_query.contains(run.world_pos) {
                continue;
            }
            let pair = (
                run.string_id,
                run.world_size.to_bits(),
                run.direction.is_rtl(),
            );
            let Some(raster) = chunk_map.get(&pair) else {
                continue;
            };
            for chunk in &raster.chunks {
                let x = run.world_pos.x + raster.center_offset + chunk.x_offset_wu;
                let Some(&g) = atlas.entries.get(&chunk_key(chunk, x)) else {
                    continue;
                };
                let x0 = x + g.offset_min[0];
                let y0 = run.world_pos.y + g.offset_min[1];
                let x1 = x0 + g.size[0];
                let y1 = y0 + g.size[1];

                if scene.shadow {
                    let base = verts.len() as u32;
                    verts.extend_from_slice(&[
                        TextVertex {
                            pos: [x0 + TEXT_SHADOW_OFFSET_WU, y0 + TEXT_SHADOW_OFFSET_WU],
                            uv: [g.uv_min[0], g.uv_min[1]],
                            color: shadow_col,
                        },
                        TextVertex {
                            pos: [x1 + TEXT_SHADOW_OFFSET_WU, y0 + TEXT_SHADOW_OFFSET_WU],
                            uv: [g.uv_max[0], g.uv_min[1]],
                            color: shadow_col,
                        },
                        TextVertex {
                            pos: [x1 + TEXT_SHADOW_OFFSET_WU, y1 + TEXT_SHADOW_OFFSET_WU],
                            uv: [g.uv_max[0], g.uv_max[1]],
                            color: shadow_col,
                        },
                        TextVertex {
                            pos: [x0 + TEXT_SHADOW_OFFSET_WU, y1 + TEXT_SHADOW_OFFSET_WU],
                            uv: [g.uv_min[0], g.uv_max[1]],
                            color: shadow_col,
                        },
                    ]);
                    idxs.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                }

                let col = run.color.to_array();
                let base = verts.len() as u32;
                verts.extend_from_slice(&[
                    TextVertex {
                        pos: [x0, y0],
                        uv: [g.uv_min[0], g.uv_min[1]],
                        color: col,
                    },
                    TextVertex {
                        pos: [x1, y0],
                        uv: [g.uv_max[0], g.uv_min[1]],
                        color: col,
                    },
                    TextVertex {
                        pos: [x1, y1],
                        uv: [g.uv_max[0], g.uv_max[1]],
                        color: col,
                    },
                    TextVertex {
                        pos: [x0, y1],
                        uv: [g.uv_min[0], g.uv_max[1]],
                        color: col,
                    },
                ]);
                idxs.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        script_vertex_ranges.push(v_start..verts.len());
        script_index_ranges.push(i_start..idxs.len() as u32);
    }

    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("RustWarp workspace text vertices"),
        contents: bytemuck::cast_slice(&verts),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("RustWarp workspace text indices"),
        contents: bytemuck::cast_slice(&idxs),
        usage: wgpu::BufferUsages::INDEX,
    });
    let (last_requested_scale, scale_changed_at) = preserve_debounce.unwrap_or((build_scale, now));
    let packed_world = if overflowed_after_reset {
        Some(world)
    } else {
        pack_world_opt
    };
    Some(GpuTextBatch {
        source: Arc::downgrade(scene),
        zoom_state: BatchZoomState {
            atlas_generation: atlas.shelf.generation,
            built_scale: build_scale,
            last_requested_scale,
            scale_changed_at,
            packed_world,
        },
        uploaded_revision: scene.revision,
        cpu_verts: verts,
        raster_origin_x,
        vertices,
        indices,
        index_count: idxs.len() as u32,
        script_vertex_ranges,
        script_index_ranges,
    })
}

fn create_pipelines(device: &wgpu::Device, format: wgpu::TextureFormat) -> Pipelines {
    let module = device.create_shader_module(wgpu::include_wgsl!("blocks.wgsl"));

    let view_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("RustWarp workspace view bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });

    let atlas_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("RustWarp block text atlas bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let solid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("RustWarp solid pipeline layout"),
        bind_group_layouts: &[Some(&view_bgl)],
        immediate_size: 0,
    });

    let text_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("RustWarp text pipeline layout"),
        bind_group_layouts: &[Some(&view_bgl), Some(&atlas_bgl)],
        immediate_size: 0,
    });

    let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);

    let solid = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("RustWarp block geometry"),
        layout: Some(&solid_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<SolidVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x2,
                    1 => Float32x2,
                    2 => Float32x2,
                    3 => Unorm8x4
                ],
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    let grid = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("RustWarp procedural grid"),
        layout: Some(&solid_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_grid"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_grid"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    let text = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("RustWarp block text atlas"),
        layout: Some(&text_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_text"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<TextVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_text"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    #[cfg(target_arch = "wasm32")]
    let mip_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("RustWarp mip bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    #[cfg(target_arch = "wasm32")]
    let mip_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("RustWarp mip pipeline layout"),
        bind_group_layouts: &[Some(&mip_bgl)],
        immediate_size: 0,
    });
    #[cfg(target_arch = "wasm32")]
    let mip = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("RustWarp atlas mipmap generator"),
        layout: Some(&mip_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_mip"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_mip"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    Pipelines {
        solid,
        grid,
        text,
        view_bgl,
        atlas_bgl,
        #[cfg(target_arch = "wasm32")]
        mip,
        #[cfg(target_arch = "wasm32")]
        mip_bgl,
    }
}

pub(crate) fn paint_media(painter: &Painter, source: &str, rect: Rect) {
    paint_media_flipped(painter, source, rect, false, false);
}

fn paint_media_flipped(
    painter: &Painter,
    source: &str,
    rect: Rect,
    flip_x: bool,
    field_image: bool,
) {
    if let Some(source) = media_source(painter.ctx(), source) {
        paint_svg(painter, source, rect, flip_x, field_image);
    }
}

fn media_source(ctx: &egui::Context, source: &str) -> Option<egui::ImageSource<'static>> {
    let theme = active_block_theme(ctx);
    let dark_icons = rw_addons::Addons::settings_for(ctx)
        .and_then(|settings| settings.field_colors())
        .map(|fc| fc.dark_icons);
    media_for_theme_and_icons(source, theme, dark_icons).or_else(|| extension_image(ctx, source))
}

fn paint_svg(
    painter: &Painter,
    source: egui::ImageSource<'_>,
    rect: Rect,
    flip_x: bool,
    fractional_sampling: bool,
) {
    paint_svg_tinted(
        painter,
        source,
        rect,
        flip_x,
        fractional_sampling,
        Color32::WHITE,
    );
}

fn paint_svg_tinted(
    painter: &Painter,
    source: egui::ImageSource<'_>,
    rect: Rect,
    flip_x: bool,
    fractional_sampling: bool,
    tint: Color32,
) {
    let size_hint = media_size_hint(rect, painter.pixels_per_point(), fractional_sampling);
    if let Ok(egui::load::TexturePoll::Ready { texture }) =
        source.load(painter.ctx(), egui::TextureOptions::LINEAR, size_hint)
    {
        let uv = if flip_x {
            Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0))
        } else {
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
        };
        painter.image(texture.id, rect, uv, tint);
    }
}

fn media_size_hint(rect: Rect, pixels_per_point: f32, field_image: bool) -> egui::load::SizeHint {
    let phys = media_raster_size(rect, pixels_per_point, field_image);
    egui::load::SizeHint::Size {
        width: phys.x as u32,
        height: phys.y as u32,
        maintain_aspect_ratio: true,
    }
}

fn media_raster_size(rect: Rect, pixels_per_point: f32, field_image: bool) -> egui::Vec2 {
    let size = rect.size() * pixels_per_point;
    let min = rect.min.to_vec2() * pixels_per_point;
    let max = rect.max.to_vec2() * pixels_per_point;
    // A FieldImage is translated in SVG without snapping (scratch-blocks/core/
    // block_render_svg_vertical.js:741-765, field_image.js:97-103). At a fractional
    // device pixel, use two texture samples per pixel rather than resampling an
    // already-antialiased 1x edge at the shifted location.
    let fractional = [min.x, min.y, max.x, max.y]
        .into_iter()
        .any(|edge| (edge - edge.round()).abs() > f32::EPSILON);
    let sampling = if field_image && fractional { 2.0 } else { 1.0 };
    (size * sampling).ceil().max(egui::Vec2::splat(1.0))
}

fn extension_image(ctx: &egui::Context, url: &str) -> Option<egui::ImageSource<'static>> {
    if !url.starts_with("data:image/") {
        return None;
    }
    let key = egui::Id::unique(("scratch extension icon", url));
    if let Some(cached) = ctx.data(|data| data.get_temp::<egui::ImageSource<'static>>(key)) {
        return Some(cached);
    }
    let data = data_url::DataUrl::process(url).ok()?;
    let extension = match data.mime_type().subtype.as_str() {
        "svg+xml" => "svg",
        "png" => "png",
        "jpeg" => "jpg",
        "webp" => "webp",
        _ => return None,
    };
    let (bytes, _) = data.decode_to_vec().ok()?;
    let image = egui::ImageSource::Bytes {
        uri: format!("bytes://scratch-extension/{:x}.{extension}", key.value()).into(),
        bytes: bytes.into(),
    };
    ctx.data_mut(|data| data.insert_temp(key, image.clone()));
    Some(image)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn horizontal_text_phase_is_stable_under_integer_device_pixel_translation() {
        use super::{BLOCK_BASE_FONT_SIZE_WU, text_x_phase};

        // 12pt labels at the Scratch GUI default zoom (scratch-blocks/core/
        // css.js:471, scratch-gui/src/lib/layout-constants.js:39). Moving the
        // matching SVG transform by a whole pixel must reuse the atlas entry.
        let x = f64::from(BLOCK_BASE_FONT_SIZE_WU * crate::DEFAULT_START_ZOOM);
        assert_eq!(text_x_phase(x), 3);
        assert_eq!(text_x_phase(x - f64::from(BLOCK_BASE_FONT_SIZE_WU)), 3);
        assert_eq!(text_x_phase(x + 0.25), 0);
    }

    #[test]
    fn workspace_grid_uses_svg_geometry_and_theme_colors_at_each_zoom() {
        use super::*;
        use crate::{Editor, Palette};
        use rw_theme::{Mode, Theme};

        // Default and terminal zooms: scratch-gui/src/lib/layout-constants.js:39
        // and scratch-blocks/core/options.js:183-191.
        for (zoom, period, half_length, half_stroke, offset) in [
            (0.3, 12.0, 0.3, 0.15, 6.15),
            (0.675, 27.0, 0.675, 0.3375, 13.8375),
            (1.0, 40.0, 1.0, 0.5, 20.5),
            (2.0, 80.0, 2.0, 1.0, 41.0),
            (3.0, 120.0, 3.0, 1.5, 61.5),
        ] {
            let mut editor = Editor::default();
            editor.zoom = zoom;
            let workspace = Rect::from_min_size(pos2(311.0, 93.0), vec2(470.0, 594.0));
            // Negative ties round toward +infinity (scratch-blocks/core/grid.js:183-186).
            editor.pan = vec2(-27.5, 12.5);
            let origin = pos2(284.0, 106.0);
            let view = editor.view(workspace);

            // scratch-gui/src/containers/blocks.jsx:155-163,787-791,
            // lib/themes/blocks/three.js:77,83,124, lib/themes/gui/dark.js:51,55,72,
            // and lib/themes/index.js:49-54,116-122.
            for (mode, high_contrast, background, flyout, dots) in [
                (Mode::Light, false, 0xf9, 0xf9, 0xdd),
                (Mode::Light, true, 0xf9, 0xf9, 0xdd),
                (Mode::Dark, false, 0x1e, 0x11, 0x48),
                (Mode::Dark, true, 0x1e, 0x11, 0x48),
            ] {
                let theme = Theme {
                    mode,
                    ..Theme::default()
                };
                let palette = Palette::new(&theme, false, high_contrast);
                let grid = GridSpec {
                    color: palette.get("gridColor"),
                    size: GRID_SPACING,
                    view,
                    cover: None,
                };
                let g = grid.geometry();
                assert_eq!(grid.color, Color32::from_gray(dots));
                assert_eq!(palette.get("workspace"), Color32::from_gray(background));
                assert_eq!(palette.get("flyout"), Color32::from_gray(flyout));
                assert_eq!(g.period, period);
                assert_eq!(g.half_length, half_length);
                assert_eq!(g.half_stroke, half_stroke);
                assert_eq!(g.center, origin + egui::Vec2::splat(offset));
            }
        }
    }

    #[test]
    fn workspace_shader_parses_and_validates() {
        use wgpu::naga::{front::wgsl, valid};
        let module = wgsl::parse_str(include_str!("blocks.wgsl")).unwrap();
        valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    fn svg_baseline_delta_uses_box_positions_and_accepts_zero_offset() {
        use super::svg_baseline_delta;

        // Synthetic extents at the same y anchor (field.js:247-255). The box
        // moves down by a fractional amount even though neither top is positive.
        assert_eq!(svg_baseline_delta(-24.0, -15.75), Some(8.25));
        assert_eq!(svg_baseline_delta(-24.0, -24.0), Some(0.0));
        assert_eq!(svg_baseline_delta(-24.0, f64::NAN), None);
    }

    #[test]
    fn middle_baseline_preserves_fractional_x_height_until_placement() {
        use super::{X_HEIGHT_SAMPLE_SCALE, middle_baseline_offset};

        // Measured x-height near 8.45 CSS px at .blocklyText's 12pt size
        // (scratch-blocks/core/css.js:471). Match field.js:251-254 under the
        // single workspace scale in workspace_svg.js:878-880.
        let scale = f64::from(X_HEIGHT_SAMPLE_SCALE);
        for (zoom, expected) in [(1.0_f64, 4.0), (2.0, 8.0), (3.0, 13.0)] {
            let sample_ascent = (8.45 * zoom * scale).round();
            let offset =
                middle_baseline_offset(Some(sample_ascent), X_HEIGHT_SAMPLE_SCALE, 0.0, 0.0);
            assert_eq!(offset.round(), expected);
        }
    }

    #[test]
    fn flyout_cover_blends_the_workspace_and_dot_before_rounding() {
        use super::{Color32, GridCover};

        // scratch-gui/src/lib/themes/gui/dark.js:51,55,72.
        let cover = GridCover {
            workspace: Color32::from_gray(30),
            flyout: Color32::from_gray(17),
        };
        let grid = Color32::from_gray(72);
        // .blocklyFlyoutBackground blends with 80% opacity (scratch-blocks/core/css.js:748-751).
        assert_eq!(cover.background(), Color32::from_gray(20));
        assert_eq!(cover.color_at_coverage(grid, 0.5), Color32::from_gray(24));
        assert_eq!(cover.color_at_coverage(grid, 1.0), Color32::from_gray(28));
    }

    #[test]
    fn zoom_shaping_keeps_a_number_field_centered() {
        use super::centered_text_offset;

        // FIELD_WIDTH (scratch-blocks/core/block_render_svg_vertical.js:336) sets the minimum
        // center; at render time the center is independent of the shaped advance (field.js:438-463).
        let left = 8.0;
        let layout_advance = 24.0;
        let raster_advance = 25.0;
        let offset = centered_text_offset(layout_advance, raster_advance);
        assert_eq!(
            left + offset + raster_advance / 2.0,
            left + layout_advance / 2.0
        );
    }

    #[test]
    fn green_flag_texture_preserves_fractional_svg_field_position() {
        use super::{Rect, media_raster_size, pos2};
        use egui::vec2;

        // The hat's FieldImage is 24 x 24 (scratch-blocks/blocks_vertical/event.js:81-88).
        let size = vec2(24.0, 24.0) * crate::DEFAULT_MAX_ZOOM;
        let aligned = Rect::from_min_size(pos2(8.0, 12.0), size);
        let translated = aligned.translate(vec2(0.5, 0.0));
        assert_eq!(media_raster_size(aligned, 1.0, true), size);
        assert_eq!(media_raster_size(translated, 1.0, true), size * 2.0);
        assert_eq!(media_raster_size(translated, 2.0, true), size * 2.0);
    }

    #[test]
    fn high_contrast_media_overrides_and_extension_icons_resolve() {
        use super::{BlockTheme, media_for_theme};
        let media_files = [
            "comment-arrow-down.svg",
            "comment-arrow-up.svg",
            "delete-x.svg",
            "dropdown-arrow.svg",
            "eyedropper.svg",
            "icons/arrow_button.svg",
            "repeat.svg",
            "rotate-left.svg",
            "rotate-right.svg",
            "zoom-in.svg",
            "zoom-out.svg",
            "zoom-reset.svg",
        ];
        for file in media_files {
            let src = media_for_theme(file, BlockTheme::HighContrast)
                .unwrap_or_else(|| panic!("missing HC media override for {file}"));
            let egui::ImageSource::Bytes { uri, .. } = src else {
                panic!("expected bytes source for {file}");
            };
            assert!(
                uri.starts_with("bytes://blockly-hc/"),
                "unexpected uri {uri}"
            );
        }
        let ext_files = [
            "extensions/pen-block-icon.svg",
            "extensions/music-block-icon.svg",
            "extensions/text2speech-block-icon.svg",
            "extensions/translate-block-icon.svg",
            "extensions/videoSensing-block-icon.svg",
        ];
        for file in ext_files {
            let src = media_for_theme(file, BlockTheme::HighContrast)
                .unwrap_or_else(|| panic!("missing HC extension icon for {file}"));
            let egui::ImageSource::Bytes { uri, .. } = src else {
                panic!("expected bytes source for {file}");
            };
            assert!(
                uri.starts_with("bytes://blockly-hc/ext/"),
                "unexpected uri {uri}"
            );
        }
    }

    #[test]
    fn editor_theme3_dark_icons_override_switches_turn_repeat_and_extension_icons() {
        use super::{BlockTheme, media_for_theme_and_icons};

        for icon in [
            "rotate-right.svg",
            "rotate-left.svg",
            "repeat.svg",
            "media://repeat.svg",
        ] {
            // editor-theme3 `text: "black"` / `"colorOnWhite"` (`dark_icons = true`) on Three theme
            // must resolve to the black HighContrast SVG bytes (`#000` fill, distinct URI).
            let dark = media_for_theme_and_icons(icon, BlockTheme::Three, Some(true))
                .unwrap_or_else(|| panic!("missing dark icon for {icon}"));
            let egui::ImageSource::Bytes { uri, bytes } = dark else {
                panic!("expected bytes source for dark {icon}");
            };
            assert!(
                uri.starts_with("bytes://blockly-hc/"),
                "expected hc uri for {icon}, got {uri}"
            );
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(svg.contains("#000"), "expected dark fill in {icon} SVG");

            // editor-theme3 `text: "white"` / `"colorOnBlack"` (`dark_icons = false`) on HighContrast
            // theme must force white icons (`bytes://blockly/...`).
            let light = media_for_theme_and_icons(icon, BlockTheme::HighContrast, Some(false))
                .unwrap_or_else(|| panic!("missing light icon for {icon}"));
            let egui::ImageSource::Bytes { uri: light_uri, .. } = light else {
                panic!("expected bytes source for light {icon}");
            };
            assert!(
                light_uri.starts_with("bytes://blockly/"),
                "expected default white uri for {icon}, got {light_uri}"
            );
        }

        // Non-theme3 icons (e.g. zoom-in.svg) must keep the base BlockTheme untouched.
        let zoom = media_for_theme_and_icons("zoom-in.svg", BlockTheme::Three, Some(true))
            .expect("zoom-in.svg resolves");
        let egui::ImageSource::Bytes { uri, .. } = zoom else {
            panic!("expected bytes source for zoom-in.svg");
        };
        assert!(
            uri.starts_with("bytes://blockly/"),
            "unexpected override for zoom-in.svg: {uri}"
        );
    }

    #[test]
    fn uniform_stroke_scaling_matches_svg_across_zoom_levels() {
        use super::stroke_params;

        // Fill vertices (`stroke_wu == 0`) are never extruded or attenuated.
        assert_eq!(stroke_params(0.0, 0.3), (0.0, 0.0, 1.0));
        assert_eq!(stroke_params(0.0, 3.0), (0.0, 0.0, 1.0));

        // `.blocklyPath { stroke-width: 1px; }` (scratch-blocks core/css.js:385) scaled uniformly
        // across min/default/1x/2x/max zoom (options.js:184,189; layout-constants.js:39) at DPR 1 & 2.
        let zooms = [0.3_f32, 0.675, 1.0, 2.0, 3.0];
        let ppps = [1.0_f32, 2.0];
        for &ppp in &ppps {
            for &zoom in &zooms {
                let px_per_wu = zoom * ppp;
                let (world_half, world_aa, coverage) = stroke_params(1.0, px_per_wu);
                let integrated_px = coverage * (2.0 * world_half + world_aa) * px_per_wu;
                assert!(
                    (integrated_px - px_per_wu).abs() < 1e-4,
                    "zoom={zoom} ppp={ppp}: expected integrated physical stroke width {px_per_wu}, got {integrated_px}"
                );
                // When zoomed out (`px_per_wu < 1.0`), core never inflates beyond 0 and coverage attenuates linearly.
                if px_per_wu < 1.0 {
                    assert_eq!(
                        world_half, 0.0,
                        "zoom={zoom} ppp={ppp}: subpixel core must not inflate"
                    );
                    assert!((coverage - px_per_wu).abs() < 1e-5);
                } else {
                    assert!((coverage - 1.0).abs() < 1e-5);
                }

                // Verify discrete pixel-center sum across subpixel offsets is invariant == `px_per_wu`.
                let core_half_px = world_half * px_per_wu;
                let aa_px = world_aa * px_per_wu;
                for &subpixel in &[0.0_f32, 0.25, 0.5, 0.75] {
                    let mut sum = 0.0_f32;
                    for pixel in -8..=8 {
                        let d = ((pixel as f32 + 0.5) - subpixel).abs();
                        let alpha = if d <= core_half_px {
                            coverage
                        } else if d < core_half_px + aa_px {
                            coverage * (1.0 - (d - core_half_px) / aa_px)
                        } else {
                            0.0
                        };
                        sum += alpha;
                    }
                    assert!(
                        (sum - px_per_wu).abs() < 1e-4,
                        "zoom={zoom} ppp={ppp} subpixel={subpixel}: discrete sum {sum} != {px_per_wu}"
                    );
                }
            }
        }
    }

    #[test]
    fn analytic_edge_coverage_matches_skia_box_coverage() {
        // Mirror of `edge_coverage` in blocks.wgsl: (distance px, unused, extent px, mode).
        // `extent` is `fwidth(aa.x)`, i.e. how many device pixels the pixel footprint spans along
        // the edge normal; it is 1 for an axis-aligned edge in both the x and y direction.
        // The stroke filter has its own test below.
        fn coverage([d, _half, extent, mode]: [f32; 4]) -> f32 {
            let extent = extent.max(0.001);
            if mode > 1.5 {
                return (0.5 - d / extent).clamp(0.0, 1.0);
            }
            1.0
        }

        // Filled edge: exact half-plane area inside the pixel for a path crossing it at `phase`.
        for phase in 0..=8 {
            let edge = phase as f32 / 8.0;
            let got = coverage([edge - 0.5, 0.0, 1.0, 2.0]);
            let want = 1.0 - edge;
            assert!((got - want).abs() < 1e-5, "phase={edge}: {got} != {want}");
        }

        // A 45 degree edge spans sqrt(2) px along its normal, so its fill edge ramps over sqrt(2)
        // px instead of 1.
        let diagonal = 2.0_f32.sqrt();
        let fill_inside = coverage([-diagonal * 0.5, 0.0, diagonal, 2.0]);
        assert!(
            (fill_inside - 1.0).abs() < 1e-5,
            "diagonal fill {fill_inside}"
        );
        let fill_edge = coverage([0.0, 0.0, diagonal, 2.0]);
        assert!(
            (fill_edge - 0.5).abs() < 1e-5,
            "diagonal fill edge {fill_edge}"
        );
    }

    #[test]
    fn thin_axis_aligned_outline_resolves_stable_sample_hits() {
        // Mirror blocks.wgsl's projection of the four Vulkan samples onto an axis.
        fn coverage(distance: f32, width: f32) -> f32 {
            let half = width * 0.5;
            let core = (half - 0.5).max(0.0);
            let ramp = width.min(1.0) * (1.0 + core - distance.abs()).clamp(0.0, 1.0);
            let edges = [
                (-half - distance + 0.375) * 4.0,
                (half - distance + 0.375) * 4.0,
            ];
            let [lo, hi] = edges.map(|edge| edge.ceil().clamp(0.0, 4.0));
            let [a, b] = edges.map(|edge| (edge - edge.round()).abs());
            let t = ((a.min(b) - 0.125) / 0.125).clamp(0.0, 1.0);
            let stable = t * t * (3.0 - 2.0 * t);
            let phase = (distance - distance.round()).abs();
            let t = ((0.5 - half - phase) / 0.03125).clamp(0.0, 1.0);
            let weight = stable * t * t * (3.0 - 2.0 * t);
            ramp + weight * ((hi - lo) * 0.25 - ramp)
        }

        // At default zoom (scratch-gui src/lib/layout-constants.js:39), the path passes
        // three samples in one row and none in the next, as in dark-colour-fields.
        assert_eq!(coverage(-0.125, 0.675), 0.75);
        assert_eq!(coverage(0.875, 0.675), 0.0);

        // When the stroke crosses a row boundary, both rows use the hairline ramp,
        // even if the edge is stable against the sample grid.
        for distance in [0.1875, 0.375] {
            let a = coverage(-distance, 0.675);
            let b = coverage(1.0 - distance, 0.675);
            assert!((a - 0.675 * (1.0 - distance)).abs() < 1e-6);
            assert!((a + b - 0.675).abs() < 1e-6);
        }

        // A two-pixel stroke still has an opaque core and the original one-pixel ramp.
        assert_eq!(coverage(0.5, 2.0), 1.0);
        assert_eq!(coverage(1.0, 2.0), 0.5);
        assert_eq!(coverage(1.5, 2.0), 0.0);
    }

    #[test]
    fn atlas_shelf_enforces_mip_safe_padding_and_reset() {
        use super::{ATLAS_MIPS, ATLAS_PAD, AtlasShelf, CELL_BORDER};

        assert_eq!(ATLAS_PAD, 1 << (ATLAS_MIPS - 1));
        assert_eq!(ATLAS_PAD, 16);
        const {
            assert!(
                CELL_BORDER >= 2,
                "cell border must leave >=1px transparent guard ring inside clip"
            )
        };

        let mut shelf = AtlasShelf::new(256, 256);
        assert_eq!(shelf.generation, 1);

        let (x0, y0) = shelf.alloc(100, 32).expect("first alloc fits");
        assert_eq!((x0, y0), (ATLAS_PAD, ATLAS_PAD));

        let (x1, y1) = shelf
            .alloc(80, 40)
            .expect("second alloc fits on same shelf");
        assert_eq!(y1, y0);
        assert!(
            x1 >= x0 + 100 + ATLAS_PAD,
            "horizontal gutter must be >= {ATLAS_PAD}px"
        );

        // Next 80px-wide entry wraps to a new shelf; peek_next_y must agree with alloc.
        let predicted_y = shelf.peek_next_y(80);
        let (x2, y2) = shelf.alloc(80, 24).expect("third alloc wraps shelf");
        assert_eq!(y2, predicted_y);
        assert_eq!(x2, ATLAS_PAD);
        assert!(
            y2 >= y0 + 40 + ATLAS_PAD,
            "vertical shelf gutter must be >= {ATLAS_PAD}px"
        );

        // Oversized entry exceeding width - 2*ATLAS_PAD is rejected cleanly.
        assert!(shelf.alloc(256 - ATLAS_PAD, 16).is_none());

        shelf.reset();
        assert_eq!(shelf.generation, 2);
        assert_eq!(shelf.alloc(32, 32), Some((ATLAS_PAD, ATLAS_PAD)));
    }

    #[test]
    fn zoom_debounce_waits_for_settle_without_mid_gesture_rebuilds_or_scale_cap() {
        use super::{
            ATLAS_ZOOM_DEBOUNCE_SECS, BatchZoomState, TextBatchBuild, decide_text_batch_build,
        };
        use egui::{Rect, pos2};

        let world = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
        let packed = Rect::from_min_max(pos2(-200.0, -150.0), pos2(600.0, 450.0));

        // Initial build when no batch exists uses exact `effective_scale` (even at min zoom 0.3).
        assert_eq!(
            decide_text_batch_build(None, 1, false, world, false, 0.3, 1.0),
            TextBatchBuild::Rebuild {
                scale: 0.3,
                preserve_debounce: None,
            }
        );

        // At min zoom 0.3, staying at 0.3 must NOT trigger repeated rebuilds!
        let mut min_state = BatchZoomState {
            atlas_generation: 1,
            built_scale: 0.3,
            last_requested_scale: 0.3,
            scale_changed_at: 1.0,
            packed_world: Some(packed),
        };
        assert_eq!(
            decide_text_batch_build(Some(&mut min_state), 1, false, world, false, 0.3, 2.0),
            TextBatchBuild::Keep
        );

        // Continuous zoom from 1.0 -> 3.0 -> 6.0 (Retina maxScale 3.0 * DPR 2.0) must NOT
        // trigger mid-gesture rebuilds even when ratio > 2.0!
        let mut state = BatchZoomState {
            atlas_generation: 1,
            built_scale: 1.0,
            last_requested_scale: 1.0,
            scale_changed_at: 10.0,
            packed_world: Some(packed),
        };
        for (i, &scale) in [1.5_f32, 2.5, 4.0, 6.0].iter().enumerate() {
            let t = 10.0 + (i as f64 + 1.0) * 0.016;
            assert_eq!(
                decide_text_batch_build(Some(&mut state), 1, false, world, false, scale, t),
                TextBatchBuild::Keep,
                "active zoom to {scale} must not rebuild mid-gesture"
            );
        }
        // Before debounce completes (e.g. +50ms), still Keep.
        assert_eq!(
            decide_text_batch_build(Some(&mut state), 1, false, world, false, 6.0, 10.114),
            TextBatchBuild::Keep
        );
        // Once debounce settles (>= 120ms), rebuild ONCE at exact 6.0 (no 3.0 cap!).
        assert_eq!(
            decide_text_batch_build(
                Some(&mut state),
                1,
                false,
                world,
                false,
                6.0,
                10.064 + ATLAS_ZOOM_DEBOUNCE_SECS + 0.001,
            ),
            TextBatchBuild::Rebuild {
                scale: 6.0,
                preserve_debounce: None,
            }
        );

        // Panning outside `packed_world` at the settled scale appends at `built_scale` (6.0).
        let mut settled = BatchZoomState {
            atlas_generation: 1,
            built_scale: 6.0,
            last_requested_scale: 6.0,
            scale_changed_at: 11.0,
            packed_world: Some(packed),
        };
        let panned_world = Rect::from_min_max(pos2(500.0, 0.0), pos2(900.0, 300.0));
        assert_eq!(
            decide_text_batch_build(Some(&mut settled), 1, false, panned_world, false, 6.0, 12.0),
            TextBatchBuild::Rebuild {
                scale: 6.0,
                preserve_debounce: None,
            }
        );

        // Atlas generation mismatch forces immediate rebuild.
        assert_eq!(
            decide_text_batch_build(Some(&mut settled), 2, false, world, false, 6.0, 12.0),
            TextBatchBuild::Rebuild {
                scale: 6.0,
                preserve_debounce: None,
            }
        );
    }

    #[test]
    fn viewport_pack_policy_culls_large_or_zoomed_scenes() {
        use super::{expand_pack_world, run_query_rect, should_pack_full_scene};
        use egui::{Rect, pos2};

        // Small flyout at 1.35x packs full scene.
        assert!(should_pack_full_scene(80, 120, 1.35));
        // Large workspace (e.g. Somato Labyrinth) or heavily zoomed scene uses viewport culling.
        assert!(!should_pack_full_scene(1500, 15000, 1.35));
        assert!(!should_pack_full_scene(80, 120, 6.0));

        let world = Rect::from_min_max(pos2(100.0, 200.0), pos2(500.0, 500.0));
        let pack = expand_pack_world(world);
        assert!(pack.contains_rect(world));
        assert!(pack.width() >= world.width() * 2.0);
        assert!(pack.height() >= world.height() * 2.0);

        // Left-anchored labels starting left of `pack.min.x` are still captured by `run_query_rect`.
        let query = run_query_rect(pack);
        assert!(query.contains(pos2(pack.min.x - 500.0, pack.center().y)));
    }
}
