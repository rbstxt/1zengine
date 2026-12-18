// StageRenderer (scene graph, layer groups, batched per-frame command queue, pen operations,
// fencing, CPU software rasterizer) and GpuStageRenderer (wgpu 30 GPU render pipeline borrowing
// egui's existing wgpu::Device & wgpu::Queue and rendering directly into a wgpu::TextureView).
//
// Reference:
// - scratch-render src/RenderWebGL.js:115-2453
// - scratch-render src/PenSkin.js:1-565
// - scratch-render src/shaders/sprite.vert & sprite.frag
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::bounds::{Rectangle, fence_position};
use crate::drawable::{Drawable, DrawableId};
use crate::effects::{DrawMode, EffectTransform, GraphicEffect, effect_mask};
use crate::math::{Mat4, clamp_u8_round};
use crate::platform::{RasterizedImage, SvgRasterizer, TextBubbleKind, TextRasterizer};
use crate::skin::{
    BitmapSkin, ID_NONE, PenAttributes, PenSkin, Skin, SkinId, SvgRasterizeOptions, SvgSkin,
};
use crate::touching::{
    MASK_TOUCHING_COLOR_TOLERANCE, StageQueryContext, drawable_touching_client,
    drawable_touching_point, is_touching_color, is_touching_drawables, pick, sample_color_4b,
};

/// WGSL shader source for sprites, pen lines, and stage background.
pub const SPRITE_WGSL: &str = include_str!("shaders/sprite.wgsl");

/// Default Scratch / TurboWarp layer groups, back-to-front
/// (`scratch-vm` / `scratch-render` standard ordering).
pub const DEFAULT_LAYER_GROUPS: [&str; 4] = ["background", "video", "pen", "sprite"];

/// Batched per-frame command sent across the JS<->wasm or JS<->V8 boundary in ONE call per frame
/// to eliminate per-setter FFI overhead (`docs/architecture.md`).
#[derive(Clone, Debug, PartialEq)]
pub enum DrawableCommand {
    /// Update a drawable's Scratch stage position (`RenderWebGL.updateDrawablePosition`).
    UpdatePosition {
        drawable_id: DrawableId,
        position: [f64; 2],
    },
    /// Update a drawable's direction in degrees (`RenderWebGL.updateDrawableDirection`).
    UpdateDirection {
        drawable_id: DrawableId,
        direction: f64,
    },
    /// Update a drawable's scale percentage `[sx, sy]` (`RenderWebGL.updateDrawableScale`).
    UpdateScale {
        drawable_id: DrawableId,
        scale: [f64; 2],
    },
    /// Update direction and scale together (`RenderWebGL.updateDrawableDirectionScale`).
    UpdateDirectionScale {
        drawable_id: DrawableId,
        direction: f64,
        scale: [f64; 2],
    },
    /// Update a single graphic effect (`RenderWebGL.updateDrawableEffect`).
    UpdateEffect {
        drawable_id: DrawableId,
        effect: GraphicEffect,
        value: f64,
    },
    /// Reset all graphic effects on a drawable to `0`.
    ClearEffects { drawable_id: DrawableId },
    /// Update a drawable's visibility (`RenderWebGL.updateDrawableVisible`).
    UpdateVisible {
        drawable_id: DrawableId,
        visible: bool,
    },
    /// Rebind a drawable to a skin (`RenderWebGL.updateDrawableSkinId`).
    UpdateSkinId {
        drawable_id: DrawableId,
        skin_id: SkinId,
    },
    /// Reorder a drawable within its layer group (`RenderWebGL.setDrawableOrder`).
    SetDrawableOrder {
        drawable_id: DrawableId,
        order: i64,
        group: String,
        is_relative: bool,
        min_in_group: Option<usize>,
    },
    /// Clear a pen skin (`RenderWebGL.penClear`).
    PenClear { pen_skin_id: SkinId },
    /// Draw a pen point (`RenderWebGL.penPoint`).
    PenPoint {
        pen_skin_id: SkinId,
        attrs: PenAttributes,
        x: f64,
        y: f64,
    },
    /// Draw a pen line (`RenderWebGL.penLine`).
    PenLine {
        pen_skin_id: SkinId,
        attrs: PenAttributes,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    },
    /// Stamp a drawable onto a pen layer (`RenderWebGL.penStamp`).
    PenStamp {
        pen_skin_id: SkinId,
        stamp_drawable_id: DrawableId,
    },
}

/// Layer group entry matching `RenderWebGL._layerGroups` (`RenderWebGL.js:201-210`).
#[derive(Clone, Debug)]
struct LayerGroup {
    group_index: usize,
    draw_list_offset: usize,
}

/// Per-pixel texture coordinate of the sprite quad, interpolated the way WebGL does.
///
/// `sprite.vert:79-80` copies the per-vertex `a_texCoord` into `v_texCoord` and the
/// rasterizer interpolates it linearly across each of the quad's two triangles, so the value
/// at a pixel centre is the affine function of the framebuffer position pinned down by the
/// quad corners (`RenderWebGL.js:2006-2024`). Recovering it from the inverse model matrix is
/// mathematically the same for the affine matrices `Drawable._calculateTransform` produces,
/// but it rounds differently, and `fract(u_mosaic * texcoord0)` (`sprite.frag:121-123`) has a
/// tie on every mosaic block seam: the two routes then pick texels from opposite sides of the
/// seam. Solving the corner basis in `f64` with divisions keeps the dyadic coordinates a
/// stage-aligned quad produces exact, which is what the reference frame has.
struct QuadTexCoord {
    /// Framebuffer position of the `(-0.5, -0.5)` vertex, whose texcoord is `(1, 0)`.
    corner: [f64; 2],
    /// Corner offsets to the `(0.5, -0.5)` vertex `(0, 0)` and the `(-0.5, 0.5)` `(1, 1)`.
    edge_x: [f64; 2],
    edge_y: [f64; 2],
    /// Corner area; texcoords solve `p = corner + a * edge_x + b * edge_y`.
    det: f64,
}

impl QuadTexCoord {
    #[allow(clippy::too_many_arguments)]
    fn new(
        model: &Mat4,
        x_left: f64,
        stage_w: f64,
        y_top: f64,
        stage_h: f64,
        width: f64,
        height: f64,
    ) -> Self {
        let m = &model.0;
        // Horizontal/vertical stage mapping, the same viewport transform the shader's
        // `u_projectionMatrix` produces (`RenderWebGL.js:468-478`).
        let to_fb = |local: [f64; 2]| {
            let world_x = (local[0] * m[0] as f64) + (local[1] * m[4] as f64) + (m[12] as f64);
            let world_y = (local[0] * m[1] as f64) + (local[1] * m[5] as f64) + (m[13] as f64);
            [
                (world_x - x_left) / stage_w * width,
                (y_top - world_y) / stage_h * height,
            ]
        };
        let corner = to_fb([-0.5, -0.5]);
        let edge_x = {
            let v = to_fb([0.5, -0.5]);
            [v[0] - corner[0], v[1] - corner[1]]
        };
        let edge_y = {
            let v = to_fb([-0.5, 0.5]);
            [v[0] - corner[0], v[1] - corner[1]]
        };
        let det = (edge_x[0] * edge_y[1]) - (edge_y[0] * edge_x[1]);
        Self {
            corner,
            edge_x,
            edge_y,
            det,
        }
    }

    /// `v_texCoord` at the centre of the pixel `(px, py)`.
    fn at(&self, px: f64, py: f64) -> [f64; 2] {
        let dx = (px + 0.5) - self.corner[0];
        let dy = (py + 0.5) - self.corner[1];
        if self.det == 0.0 {
            return [0.5, 0.5];
        }
        // Barycentric weights of the two quad edges (`a` runs from texcoord u=1 to u=0).
        let a = ((dx * self.edge_y[1]) - (self.edge_y[0] * dy)) / self.det;
        let b = ((self.edge_x[0] * dy) - (self.edge_x[1] * dx)) / self.det;
        [1.0 - a, b]
    }
}

/// Core stage renderer managing coordinates, layer groups, drawables, skins, pen layer,
/// fencing, collision queries, batched per-frame updates, and headless software rendering.
pub struct StageRenderer {
    // Stage coordinate space (RenderWebGL.js:468-478)
    x_left: f64,
    x_right: f64,
    y_bottom: f64,
    y_top: f64,
    native_size: [u32; 2],
    projection: Mat4,

    // Background color (premultiplied float + 3-byte, RenderWebGL.js:428-442)
    background_color4f: [f32; 4],
    background_color3b: [u8; 3],

    // Scene state (RenderWebGL.js:187-216)
    drawables: HashMap<DrawableId, Drawable>,
    skins: HashMap<SkinId, Skin>,
    draw_list: Vec<DrawableId>,
    group_ordering: Vec<String>,
    layer_groups: HashMap<String, LayerGroup>,
    next_drawable_id: DrawableId,
    next_skin_id: SkinId,
    pen_skin_id: Option<SkinId>,

    // TurboWarp / Scratch flags (RenderWebGL.js:250-301)
    pub use_high_quality_render: bool,
    pub offscreen_touching: bool,
    pub allow_private_skin_access: bool,
    pub svg_options: SvgRasterizeOptions,
    pub dirty: bool,
}

impl Default for StageRenderer {
    fn default() -> Self {
        Self::new(-240.0, 240.0, -180.0, 180.0)
    }
}

impl StageRenderer {
    /// Create a stage renderer with custom logical bounds (default `-240..240`, `-180..180`,
    /// or any TurboWarp custom stage size such as `-320..320`, `-180..180`).
    /// Exact port of `RenderWebGL` constructor (`scratch-render src/RenderWebGL.js:175-302`).
    pub fn new(x_left: f64, x_right: f64, y_bottom: f64, y_top: f64) -> Self {
        let mut renderer = Self {
            x_left,
            x_right,
            y_bottom,
            y_top,
            native_size: [480, 360],
            projection: Mat4::identity(),
            background_color4f: [1.0, 1.0, 1.0, 1.0],
            background_color3b: [255, 255, 255],
            drawables: HashMap::new(),
            skins: HashMap::new(),
            draw_list: Vec::new(),
            group_ordering: Vec::new(),
            layer_groups: HashMap::new(),
            next_drawable_id: ID_NONE + 1,
            next_skin_id: ID_NONE + 1,
            pen_skin_id: None,
            use_high_quality_render: false,
            offscreen_touching: false,
            allow_private_skin_access: true,
            svg_options: SvgRasterizeOptions::default(),
            dirty: true,
        };
        renderer.set_background_color(1.0, 1.0, 1.0, 1.0);
        renderer.set_stage_size(x_left, x_right, y_bottom, y_top);
        renderer.set_layer_group_ordering(&DEFAULT_LAYER_GROUPS);
        renderer
    }

    /// Create a stage renderer with a given TurboWarp stage width & height centered at `(0, 0)`.
    pub fn with_stage_dimensions(width: u32, height: u32) -> Self {
        let hw = width as f64 / 2.0;
        let hh = height as f64 / 2.0;
        Self::new(-hw, hw, -hh, hh)
    }

    // -------------------------------------------------------------------------
    // Batched per-frame command application
    // -------------------------------------------------------------------------

    /// Apply a batch of high-frequency per-frame drawable & pen commands in order.
    /// Designed to be called once per frame across the JS<->wasm / JS<->V8 boundary.
    pub fn apply_batch(&mut self, cmds: &[DrawableCommand]) {
        for cmd in cmds {
            match cmd {
                DrawableCommand::UpdatePosition {
                    drawable_id,
                    position,
                } => self.update_drawable_position(*drawable_id, *position),
                DrawableCommand::UpdateDirection {
                    drawable_id,
                    direction,
                } => self.update_drawable_direction(*drawable_id, *direction),
                DrawableCommand::UpdateScale { drawable_id, scale } => {
                    self.update_drawable_scale(*drawable_id, *scale)
                }
                DrawableCommand::UpdateDirectionScale {
                    drawable_id,
                    direction,
                    scale,
                } => self.update_drawable_direction_scale(*drawable_id, *direction, *scale),
                DrawableCommand::UpdateEffect {
                    drawable_id,
                    effect,
                    value,
                } => self.update_drawable_effect(*drawable_id, *effect, *value),
                DrawableCommand::ClearEffects { drawable_id } => {
                    self.clear_drawable_effects(*drawable_id)
                }
                DrawableCommand::UpdateVisible {
                    drawable_id,
                    visible,
                } => self.update_drawable_visible(*drawable_id, *visible),
                DrawableCommand::UpdateSkinId {
                    drawable_id,
                    skin_id,
                } => self.update_drawable_skin_id(*drawable_id, *skin_id),
                DrawableCommand::SetDrawableOrder {
                    drawable_id,
                    order,
                    group,
                    is_relative,
                    min_in_group,
                } => {
                    self.set_drawable_order(
                        *drawable_id,
                        *order,
                        group,
                        *is_relative,
                        *min_in_group,
                    );
                }
                DrawableCommand::PenClear { pen_skin_id } => self.pen_clear(*pen_skin_id),
                DrawableCommand::PenPoint {
                    pen_skin_id,
                    attrs,
                    x,
                    y,
                } => self.pen_point(*pen_skin_id, *attrs, *x, *y),
                DrawableCommand::PenLine {
                    pen_skin_id,
                    attrs,
                    x0,
                    y0,
                    x1,
                    y1,
                } => self.pen_line(*pen_skin_id, *attrs, *x0, *y0, *x1, *y1),
                DrawableCommand::PenStamp {
                    pen_skin_id,
                    stamp_drawable_id,
                } => self.pen_stamp(*pen_skin_id, *stamp_drawable_id),
            }
        }
    }

    /// Decode and apply a flat `&[f32]` command buffer (from Web `Float32Array` or V8 `Float32Array`).
    /// Returns the number of decoded commands applied.
    pub fn apply_flat_commands(&mut self, data: &[f32]) -> usize {
        let cmds = crate::batch::decode_flat_commands(data);
        let count = cmds.len();
        self.apply_batch(&cmds);
        count
    }

    // -------------------------------------------------------------------------
    // Stage coordinates & configuration
    // -------------------------------------------------------------------------

    /// Set logical stage bounds (`scratch-render src/RenderWebGL.js:468-478`).
    pub fn set_stage_size(&mut self, x_left: f64, x_right: f64, y_bottom: f64, y_top: f64) {
        self.x_left = x_left;
        self.x_right = x_right;
        self.y_bottom = y_bottom;
        self.y_top = y_top;

        // RenderWebGL.js:475
        self.projection = Mat4::ortho(
            x_left as f32,
            x_right as f32,
            y_bottom as f32,
            y_top as f32,
            -1.0,
            1.0,
        );
        let nw = (x_right - x_left).abs().round().max(1.0) as u32;
        let nh = (y_top - y_bottom).abs().round().max(1.0) as u32;
        self.native_size = [nw, nh];

        // Notify pen skins of native size change (PenSkin.js:460-468)
        let mut altered_skins = Vec::new();
        for (&sid, skin) in &mut self.skins {
            if let Skin::Pen(pen) = skin {
                pen.on_native_size_changed(nw, nh);
                altered_skins.push(sid);
            }
        }
        for sid in altered_skins {
            self.skin_was_altered(sid);
        }
        self.dirty = true;
    }

    /// Set logical stage size by width & height centered at `(0, 0)`.
    pub fn set_stage_dimensions(&mut self, width: u32, height: u32) {
        let hw = width as f64 / 2.0;
        let hh = height as f64 / 2.0;
        self.set_stage_size(-hw, hw, -hh, hh);
    }

    #[inline]
    pub fn native_size(&self) -> [u32; 2] {
        self.native_size
    }

    #[inline]
    pub fn stage_bounds(&self) -> Rectangle {
        Rectangle::from_bounds(self.x_left, self.x_right, self.y_bottom, self.y_top)
    }

    #[inline]
    pub fn projection_matrix(&self) -> Mat4 {
        self.projection
    }

    /// Set stage background color (`scratch-render src/RenderWebGL.js:428-442`).
    pub fn set_background_color(&mut self, red: f32, green: f32, blue: f32, alpha: f32) {
        self.dirty = true;
        self.background_color4f = [red * alpha, green * alpha, blue * alpha, alpha];
        self.background_color3b = [
            clamp_u8_round((red * alpha * 255.0) as f64),
            clamp_u8_round((green * alpha * 255.0) as f64),
            clamp_u8_round((blue * alpha * 255.0) as f64),
        ];
    }

    #[inline]
    pub fn background_color4f(&self) -> [f32; 4] {
        self.background_color4f
    }

    /// Toggle TurboWarp high-quality rendering (`scratch-render src/RenderWebGL.js:336-358`).
    pub fn set_use_high_quality_render(&mut self, enabled: bool) {
        self.dirty = true;
        self.use_high_quality_render = enabled;
        for drawable in self.drawables.values_mut() {
            drawable.set_high_quality(enabled);
        }
    }

    fn query_context(&self) -> StageQueryContext {
        StageQueryContext {
            x_left: self.x_left,
            x_right: self.x_right,
            y_bottom: self.y_bottom,
            y_top: self.y_top,
            native_size: [self.native_size[0] as f64, self.native_size[1] as f64],
            background_color4f: self.background_color4f,
            background_color3b: self.background_color3b,
            offscreen_touching: self.offscreen_touching,
            allow_private_skin_access: self.allow_private_skin_access,
        }
    }

    // -------------------------------------------------------------------------
    // Layer groups & draw list ordering (RenderWebGL.js:758-926)
    // -------------------------------------------------------------------------

    /// Configure ordered layer groups (back-to-front) (`scratch-render src/RenderWebGL.js:762-770`).
    pub fn set_layer_group_ordering(&mut self, groups: &[&str]) {
        self.group_ordering = groups.iter().map(|s| (*s).to_string()).collect();
        self.layer_groups.clear();
        for (i, name) in self.group_ordering.iter().enumerate() {
            self.layer_groups.insert(
                name.clone(),
                LayerGroup {
                    group_index: i,
                    draw_list_offset: 0,
                },
            );
        }
    }

    #[inline]
    pub fn draw_list(&self) -> &[DrawableId] {
        &self.draw_list
    }

    fn end_index_for_group(&self, group: &LayerGroup) -> usize {
        if group.group_index == self.group_ordering.len().saturating_sub(1) {
            self.draw_list.len()
        } else {
            let next_name = &self.group_ordering[group.group_index + 1];
            self.layer_groups[next_name].draw_list_offset
        }
    }

    fn update_offsets(&mut self, is_add: bool, group_index: usize) {
        for i in (group_index + 1)..self.group_ordering.len() {
            let later = &self.group_ordering[i];
            if let Some(lg) = self.layer_groups.get_mut(later) {
                if is_add {
                    lg.draw_list_offset += 1;
                } else {
                    lg.draw_list_offset = lg.draw_list_offset.saturating_sub(1);
                }
            }
        }
    }

    /// Create a new drawable in `group` (`scratch-render src/RenderWebGL.js:708-723`).
    pub fn create_drawable(&mut self, group: &str) -> Option<DrawableId> {
        let lg = self.layer_groups.get(group)?;
        let group_index = lg.group_index;
        let insert_idx = self.end_index_for_group(lg);

        let id = self.next_drawable_id;
        self.next_drawable_id += 1;

        let mut drawable = Drawable::new(id);
        drawable.set_high_quality(self.use_high_quality_render);
        self.drawables.insert(id, drawable);
        self.draw_list.insert(insert_idx, id);
        self.update_offsets(true, group_index);
        self.dirty = true;
        Some(id)
    }

    /// Destroy a drawable and remove it from the draw list (`scratch-render src/RenderWebGL.js:812-854`).
    pub fn destroy_drawable(&mut self, drawable_id: DrawableId, group: &str) -> bool {
        let Some(lg) = self.layer_groups.get(group) else {
            return false;
        };
        let group_index = lg.group_index;
        let start = lg.draw_list_offset;
        let end = self.end_index_for_group(lg);

        self.drawables.remove(&drawable_id);
        self.dirty = true;

        if let Some(rel) = self.draw_list[start..end]
            .iter()
            .position(|&id| id == drawable_id)
        {
            self.draw_list.remove(start + rel);
            self.update_offsets(false, group_index);
            return true;
        }
        if let Some(idx) = self.draw_list.iter().position(|&id| id == drawable_id) {
            self.draw_list.remove(idx);
            for name in &self.group_ordering {
                if let Some(g) = self.layer_groups.get_mut(name)
                    && g.draw_list_offset > idx
                {
                    g.draw_list_offset -= 1;
                }
            }
            return true;
        }
        false
    }

    /// Return absolute index of `drawable_id` in `draw_list` (`RenderWebGL.js:862-864`).
    pub fn get_drawable_order(&self, drawable_id: DrawableId) -> Option<usize> {
        self.draw_list.iter().position(|&id| id == drawable_id)
    }

    /// Reorder a drawable within its layer group (`scratch-render src/RenderWebGL.js:882-926`).
    pub fn set_drawable_order(
        &mut self,
        drawable_id: DrawableId,
        order: i64,
        group: &str,
        is_relative: bool,
        min_in_group: Option<usize>,
    ) -> Option<usize> {
        let lg = self.layer_groups.get(group)?;
        let start_index = lg.draw_list_offset;
        let end_index = self.end_index_for_group(lg);

        let rel = self.draw_list[start_index..end_index]
            .iter()
            .position(|&id| id == drawable_id)?;
        let old_index = start_index + rel;

        self.dirty = true;
        if order == 0 && is_relative {
            return Some(old_index);
        }
        if order == 0 && !is_relative && old_index == start_index {
            return Some(old_index);
        }

        self.draw_list.remove(old_index);
        let new_end = end_index - 1;
        let mut new_index = if is_relative {
            old_index as i64 + order
        } else {
            order
        };

        let possible_min = min_in_group.unwrap_or(0) + start_index;
        let min_idx = if possible_min >= start_index && possible_min < end_index {
            possible_min
        } else {
            start_index
        };

        new_index = new_index.max(min_idx as i64).min(new_end as i64);
        let final_idx = new_index as usize;
        self.draw_list.insert(final_idx, drawable_id);
        Some(final_idx)
    }

    // -------------------------------------------------------------------------
    // Skin management (RenderWebGL.js:570-701)
    // -------------------------------------------------------------------------

    /// Create a `BitmapSkin` (`scratch-render src/RenderWebGL.js:570-576`).
    pub fn create_bitmap_skin(
        &mut self,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        costume_resolution: Option<u32>,
        rotation_center: Option<[f64; 2]>,
    ) -> SkinId {
        let id = self.next_skin_id;
        self.next_skin_id += 1;
        let mut skin = BitmapSkin::new(id);
        skin.set_bitmap(width, height, rgba8, costume_resolution, rotation_center);
        self.skins.insert(id, Skin::Bitmap(skin));
        id
    }

    /// Update an existing bitmap skin or replace it (`RenderWebGL.js:650-659`).
    pub fn update_bitmap_skin(
        &mut self,
        skin_id: SkinId,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        costume_resolution: Option<u32>,
        rotation_center: Option<[f64; 2]>,
    ) {
        if let Some(Skin::Bitmap(skin)) = self.skins.get_mut(&skin_id) {
            skin.set_bitmap(width, height, rgba8, costume_resolution, rotation_center);
        } else {
            let mut skin = BitmapSkin::new(skin_id);
            skin.set_bitmap(width, height, rgba8, costume_resolution, rotation_center);
            self.skins.insert(skin_id, Skin::Bitmap(skin));
        }
        self.skin_was_altered(skin_id);
    }

    /// Mark an existing bitmap skin as a say/think bubble.
    ///
    /// `TextBubbleSkin.getTexture` re-rasterizes the bubble at the drawn scale
    /// (`scratch-render src/TextBubbleSkin.js:265-292`); the renderer does the same on both the
    /// CPU and GPU draw paths, and the skin keeps the exact float size from `_size`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_text_bubble_skin(
        &mut self,
        skin_id: SkinId,
        kind: TextBubbleKind,
        text: String,
        points_left: bool,
        size: [f64; 2],
        rendered_scale: f64,
        rasterizer: std::sync::Arc<dyn TextRasterizer + Send + Sync>,
    ) {
        if let Some(Skin::Bitmap(skin)) = self.skins.get_mut(&skin_id) {
            skin.set_text_bubble(kind, text, points_left, size, rendered_scale, rasterizer);
        }
    }

    /// Create a `PenSkin` matching the current stage native size (`RenderWebGL.js:597-606`).
    pub fn create_pen_skin(&mut self) -> SkinId {
        let id = self.next_skin_id;
        self.next_skin_id += 1;
        let skin = PenSkin::new(id, self.native_size[0], self.native_size[1]);
        self.skins.insert(id, Skin::Pen(skin));
        self.pen_skin_id = Some(id);
        id
    }

    /// Create an `SvgSkin` rasterized with native `resvg` + `tiny-skia` (`RenderWebGL.js:585-591`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn create_svg_skin(
        &mut self,
        svg_bytes: &[u8],
        rotation_center: Option<[f64; 2]>,
    ) -> Result<SkinId, String> {
        let id = self.next_skin_id;
        self.next_skin_id += 1;
        let mut skin = SvgSkin::new(id);
        skin.set_svg(svg_bytes, rotation_center, &self.svg_options)?;
        self.skins.insert(id, Skin::Svg(Box::new(skin)));
        Ok(id)
    }

    /// Create an `SvgSkin` using an injected platform [`SvgRasterizer`] (both native & `wasm32`).
    pub fn create_svg_skin_with_rasterizer(
        &mut self,
        svg_bytes: &[u8],
        rotation_center: Option<[f64; 2]>,
        rasterizer: &dyn SvgRasterizer,
    ) -> Result<SkinId, String> {
        let id = self.next_skin_id;
        self.next_skin_id += 1;
        let mut skin = SvgSkin::new(id);
        skin.set_svg_with_rasterizer(svg_bytes, rotation_center, &self.svg_options, rasterizer)?;
        self.skins.insert(id, Skin::Svg(Box::new(skin)));
        Ok(id)
    }

    /// Create an `SvgSkin` from pre-rasterized browser pixels (Web `<img>` + `createImageBitmap`).
    pub fn create_svg_skin_from_rasterized(
        &mut self,
        natural_size: [f64; 2],
        viewbox_origin: [f64; 2],
        rotation_center: Option<[f64; 2]>,
        image: RasterizedImage,
        mip_scale: f64,
    ) -> SkinId {
        let id = self.next_skin_id;
        self.next_skin_id += 1;
        let mut skin = SvgSkin::new(id);
        skin.set_rasterized(
            natural_size,
            viewbox_origin,
            rotation_center,
            image,
            mip_scale,
        );
        self.skins.insert(id, Skin::Svg(Box::new(skin)));
        id
    }

    /// Update an existing SVG skin using native `resvg` (`RenderWebGL.js:631-640`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn update_svg_skin(
        &mut self,
        skin_id: SkinId,
        svg_bytes: &[u8],
        rotation_center: Option<[f64; 2]>,
    ) -> Result<(), String> {
        let opts = self.svg_options.clone();
        if let Some(Skin::Svg(skin)) = self.skins.get_mut(&skin_id) {
            skin.set_svg(svg_bytes, rotation_center, &opts)?;
        } else {
            let mut skin = SvgSkin::new(skin_id);
            skin.set_svg(svg_bytes, rotation_center, &opts)?;
            self.skins.insert(skin_id, Skin::Svg(Box::new(skin)));
        }
        self.skin_was_altered(skin_id);
        Ok(())
    }

    /// Update an existing SVG skin using an injected [`SvgRasterizer`] (both native & `wasm32`).
    pub fn update_svg_skin_with_rasterizer(
        &mut self,
        skin_id: SkinId,
        svg_bytes: &[u8],
        rotation_center: Option<[f64; 2]>,
        rasterizer: &dyn SvgRasterizer,
    ) -> Result<(), String> {
        let opts = self.svg_options.clone();
        if let Some(Skin::Svg(skin)) = self.skins.get_mut(&skin_id) {
            skin.set_svg_with_rasterizer(svg_bytes, rotation_center, &opts, rasterizer)?;
        } else {
            let mut skin = SvgSkin::new(skin_id);
            skin.set_svg_with_rasterizer(svg_bytes, rotation_center, &opts, rasterizer)?;
            self.skins.insert(skin_id, Skin::Svg(Box::new(skin)));
        }
        self.skin_was_altered(skin_id);
        Ok(())
    }

    /// Update an existing SVG skin from pre-rasterized browser pixels (Web `<img>` / `createImageBitmap`).
    pub fn update_svg_skin_from_rasterized(
        &mut self,
        skin_id: SkinId,
        natural_size: [f64; 2],
        viewbox_origin: [f64; 2],
        rotation_center: Option<[f64; 2]>,
        image: RasterizedImage,
        mip_scale: f64,
    ) {
        if let Some(Skin::Svg(skin)) = self.skins.get_mut(&skin_id) {
            skin.set_rasterized(
                natural_size,
                viewbox_origin,
                rotation_center,
                image,
                mip_scale,
            );
        } else {
            let mut skin = SvgSkin::new(skin_id);
            skin.set_rasterized(
                natural_size,
                viewbox_origin,
                rotation_center,
                image,
                mip_scale,
            );
            self.skins.insert(skin_id, Skin::Svg(Box::new(skin)));
        }
        self.skin_was_altered(skin_id);
    }

    /// Destroy a skin (`RenderWebGL.js:697-701`).
    pub fn destroy_skin(&mut self, skin_id: SkinId) {
        self.skins.remove(&skin_id);
        if self.pen_skin_id == Some(skin_id) {
            self.pen_skin_id = None;
        }
        for drawable in self.drawables.values_mut() {
            if drawable.skin_id() == Some(skin_id) {
                drawable.set_skin_id(None);
            }
        }
        self.dirty = true;
    }

    pub fn get_skin(&self, skin_id: SkinId) -> Option<&Skin> {
        self.skins.get(&skin_id)
    }

    pub fn get_skin_mut(&mut self, skin_id: SkinId) -> Option<&mut Skin> {
        self.skins.get_mut(&skin_id)
    }

    pub fn get_skin_size(&self, skin_id: SkinId) -> Option<[f64; 2]> {
        self.skins.get(&skin_id).map(|s| s.size())
    }

    /// Return the natural size of the skin currently bound to `drawable_id`
    /// (`scratch-render src/RenderWebGL.js:1049-1052`).
    pub fn get_current_skin_size(&self, drawable_id: DrawableId) -> Option<[f64; 2]> {
        let skin_id = self.drawables.get(&drawable_id)?.skin_id()?;
        self.get_skin_size(skin_id)
    }

    pub fn get_skin_rotation_center(&self, skin_id: SkinId) -> Option<[f64; 2]> {
        self.skins
            .get(&skin_id)
            .map(|s| s.calculate_rotation_center())
    }

    #[inline]
    pub fn drawable_count(&self) -> usize {
        self.drawables.len()
    }

    #[inline]
    pub fn skin_count(&self) -> usize {
        self.skins.len()
    }

    /// Every drawable whose skin rasterized to nothing, as `(drawable_id, width, height)`.
    ///
    /// Empty costumes are invisible by accident (`<image>` a rasterizer could not decode, a text
    /// costume with an unavailable font, a corrupt bitmap) rather than by design like the stage's
    /// 1x1 blank backdrop, so callers filter by size when that is expected.
    pub fn blank_skins(&self) -> Vec<(DrawableId, u32, u32)> {
        self.drawables
            .values()
            .filter_map(|drawable| {
                let skin = self.skins.get(&drawable.skin_id()?)?;
                if !skin.is_blank() {
                    return None;
                }
                let [width, height] = skin.size();
                Some((drawable.id(), width.max(0.0) as u32, height.max(0.0) as u32))
            })
            .collect()
    }

    /// Whether the skin's silhouette is entirely transparent.
    pub fn skin_is_blank(&self, skin_id: SkinId) -> bool {
        self.skins.get(&skin_id).is_some_and(Skin::is_blank)
    }

    pub fn mark_skin_as_private(&mut self, skin_id: SkinId) {
        if let Some(skin) = self.skins.get_mut(&skin_id) {
            skin.set_private(true);
        }
    }

    fn skin_was_altered(&mut self, skin_id: SkinId) {
        self.dirty = true;
        for drawable in self.drawables.values_mut() {
            if drawable.skin_id() == Some(skin_id) {
                drawable.skin_was_altered();
            }
        }
    }

    // -------------------------------------------------------------------------
    // Drawable updates (RenderWebGL.js:1749-1850)
    // -------------------------------------------------------------------------

    pub fn get_drawable(&self, drawable_id: DrawableId) -> Option<&Drawable> {
        self.drawables.get(&drawable_id)
    }

    pub fn update_drawable_skin_id(&mut self, drawable_id: DrawableId, skin_id: SkinId) {
        if let Some(d) = self.drawables.get_mut(&drawable_id) {
            d.set_skin_id(Some(skin_id));
            self.dirty = true;
        }
    }

    pub fn update_drawable_position(&mut self, drawable_id: DrawableId, position: [f64; 2]) {
        if let Some(d) = self.drawables.get_mut(&drawable_id)
            && d.update_position(position)
        {
            self.dirty = true;
        }
    }

    pub fn update_drawable_direction(&mut self, drawable_id: DrawableId, direction: f64) {
        if let Some(d) = self.drawables.get_mut(&drawable_id)
            && d.update_direction(direction)
        {
            self.dirty = true;
        }
    }

    pub fn update_drawable_scale(&mut self, drawable_id: DrawableId, scale: [f64; 2]) {
        if let Some(d) = self.drawables.get_mut(&drawable_id)
            && d.update_scale(scale)
        {
            self.dirty = true;
        }
    }

    pub fn update_drawable_direction_scale(
        &mut self,
        drawable_id: DrawableId,
        direction: f64,
        scale: [f64; 2],
    ) {
        self.update_drawable_direction(drawable_id, direction);
        self.update_drawable_scale(drawable_id, scale);
    }

    pub fn update_drawable_visible(&mut self, drawable_id: DrawableId, visible: bool) {
        if let Some(d) = self.drawables.get_mut(&drawable_id)
            && d.update_visible(visible)
        {
            self.dirty = true;
        }
    }

    pub fn update_drawable_effect(
        &mut self,
        drawable_id: DrawableId,
        effect: GraphicEffect,
        value: f64,
    ) {
        if let Some(d) = self.drawables.get_mut(&drawable_id) {
            d.update_effect(effect, value);
            self.dirty = true;
        }
    }

    pub fn clear_drawable_effects(&mut self, drawable_id: DrawableId) {
        if let Some(d) = self.drawables.get_mut(&drawable_id) {
            d.clear_effects();
            self.dirty = true;
        }
    }

    pub fn mark_drawable_as_noninteractive(&mut self, drawable_id: DrawableId) {
        if let Some(d) = self.drawables.get_mut(&drawable_id) {
            d.interactive = false;
        }
    }

    // -------------------------------------------------------------------------
    // Bounds & Fencing (RenderWebGL.js:984-1042, 1858-1887)
    // -------------------------------------------------------------------------

    /// Tight convex-hull bounding box in Scratch stage coordinates
    /// (`scratch-render src/RenderWebGL.js:984-1009`).
    pub fn get_bounds(&mut self, drawable_id: DrawableId) -> Option<Rectangle> {
        let drawable = self.drawables.get_mut(&drawable_id)?;
        let skin_id = drawable.skin_id()?;
        let skin = self.skins.get_mut(&skin_id)?;
        Some(drawable.get_tight_bounding_box(skin))
    }

    /// Alias for `get_bounds` (tight convex-hull bounding box).
    pub fn get_tight_bounding_box(&mut self, drawable_id: DrawableId) -> Option<Rectangle> {
        self.get_bounds(drawable_id)
    }

    /// Rough AABB of the transformed skin quad (`Drawable.getAABB`).
    pub fn get_aabb(&mut self, drawable_id: DrawableId) -> Option<Rectangle> {
        let drawable = self.drawables.get_mut(&drawable_id)?;
        let skin = drawable.skin_id().and_then(|sid| self.skins.get(&sid));
        Some(drawable.get_aabb(skin))
    }

    /// Tight bounds of the upper 8px slice for speech bubbles
    /// (`scratch-render src/RenderWebGL.js:1017-1042`).
    pub fn get_bounds_for_bubble(&mut self, drawable_id: DrawableId) -> Option<Rectangle> {
        let drawable = self.drawables.get_mut(&drawable_id)?;
        let skin_id = drawable.skin_id()?;
        let skin = self.skins.get_mut(&skin_id)?;
        Some(drawable.get_bounds_for_bubble(skin))
    }

    /// Fence `position` so at least `min(FENCE_WIDTH, floor(min(w, h)/2))` px of the drawable
    /// remains onscreen (`scratch-render src/RenderWebGL.js:1858-1887`).
    pub fn get_fenced_position_of_drawable(
        &mut self,
        drawable_id: DrawableId,
        position: [f64; 2],
    ) -> [f64; 2] {
        let Some(drawable) = self.drawables.get_mut(&drawable_id) else {
            return position;
        };
        let Some(skin_id) = drawable.skin_id() else {
            return position;
        };
        let Some(skin) = self.skins.get(&skin_id) else {
            return position;
        };
        let aabb = drawable.get_aabb(Some(skin));
        fence_position(
            drawable.position(),
            &aabb,
            position,
            self.x_right,
            self.y_top,
        )
    }

    // -------------------------------------------------------------------------
    // Pen operations (RenderWebGL.js:1893-1992)
    // -------------------------------------------------------------------------

    /// Clear a pen skin (`scratch-render src/RenderWebGL.js:1893-1897`).
    pub fn pen_clear(&mut self, pen_skin_id: SkinId) {
        if let Some(Skin::Pen(pen)) = self.skins.get_mut(&pen_skin_id) {
            pen.clear();
            self.dirty = true;
        }
    }

    /// Draw a pen dot at `(x, y)` (`scratch-render src/RenderWebGL.js:1906-1910`).
    pub fn pen_point(&mut self, pen_skin_id: SkinId, attrs: PenAttributes, x: f64, y: f64) {
        if let Some(Skin::Pen(pen)) = self.skins.get_mut(&pen_skin_id) {
            pen.draw_point(attrs, x, y);
            self.dirty = true;
        }
    }

    /// Draw a pen line segment from `(x0, y0)` to `(x1, y1)` (`RenderWebGL.js:1921-1925`).
    pub fn pen_line(
        &mut self,
        pen_skin_id: SkinId,
        attrs: PenAttributes,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) {
        if let Some(Skin::Pen(pen)) = self.skins.get_mut(&pen_skin_id) {
            pen.draw_line(attrs, x0, y0, x1, y1);
            self.dirty = true;
        }
    }

    /// Stamp a drawable (ignoring its visibility flag, matching Scratch!) onto the pen layer.
    /// Exact port of `RenderWebGL.penStamp` (`scratch-render src/RenderWebGL.js:1932-1992`).
    pub fn pen_stamp(&mut self, pen_skin_id: SkinId, stamp_drawable_id: DrawableId) {
        let Some(stamp_skin_id) = self
            .drawables
            .get(&stamp_drawable_id)
            .and_then(|d| d.skin_id())
        else {
            return;
        };
        if stamp_skin_id == pen_skin_id {
            return;
        }
        let Some(stamp_size) = self.skins.get(&stamp_skin_id).map(|s| s.size()) else {
            return;
        };
        if stamp_size[0] <= 0.0 || stamp_size[1] <= 0.0 {
            return;
        }

        // Compute clamped stamp bounds (RenderWebGL.js:1942-1950)
        let mut bounds = {
            let d = self.drawables.get_mut(&stamp_drawable_id).unwrap();
            let s = self.skins.get(&stamp_skin_id).unwrap();
            d.get_fast_bounds(Some(s))
        };
        if !self.offscreen_touching {
            bounds.clamp(self.x_left, self.x_right, self.y_bottom, self.y_top);
        }
        if bounds.width() == 0.0 || bounds.height() == 0.0 {
            return;
        }

        let (pen_w, pen_h, quality) = match self.skins.get(&pen_skin_id) {
            Some(Skin::Pen(p)) => (
                p.buffer_size()[0],
                p.buffer_size()[1],
                p.render_quality() as f64,
            ),
            _ => return,
        };

        let stamp_scale = self.drawables[&stamp_drawable_id].scale();
        let effective_scale = [stamp_scale[0] * quality, stamp_scale[1] * quality];
        if let Some(s) = self.skins.get_mut(&stamp_skin_id) {
            s.update_silhouette(effective_scale);
        }
        let mut stamp_clone = self.drawables[&stamp_drawable_id].clone();
        let stamp_skin_snapshot = {
            let s = self.skins.get(&stamp_skin_id).unwrap();
            stamp_clone.update_matrix(Some(s));
            (
                s.size(),
                s.use_nearest(
                    effective_scale,
                    stamp_clone.direction(),
                    stamp_clone.enabled_effects(),
                ),
                s.silhouette().clone(),
            )
        };

        let half_w = self.native_size[0] as f64 * 0.5 * quality;
        let half_h = self.native_size[1] as f64 * 0.5 * quality;

        let px_min = ((bounds.left * quality + half_w).floor() as i32).clamp(0, pen_w as i32 - 1);
        let px_max = ((bounds.right * quality + half_w).ceil() as i32).clamp(0, pen_w as i32 - 1);
        let py_min = ((half_h - bounds.top * quality).floor() as i32).clamp(0, pen_h as i32 - 1);
        let py_max = ((half_h - bounds.bottom * quality).ceil() as i32).clamp(0, pen_h as i32 - 1);

        let (_, inv) = stamp_clone.update_matrix(None);
        let m = &inv.0;
        let enabled_effects = stamp_clone.enabled_effects();
        let uniforms = *stamp_clone.effect_uniforms();
        let (skin_size, use_nearest, silhouette) = stamp_skin_snapshot;

        let Some(Skin::Pen(pen)) = self.skins.get_mut(&pen_skin_id) else {
            return;
        };
        let dst_pixels = pen.pixels_mut();

        for py in py_min..=py_max {
            let world_y = (half_h - (py as f64 + 0.5)) / quality;
            for px in px_min..=px_max {
                let world_x = ((px as f64 + 0.5) - half_w) / quality;

                let d = (world_x * m[3] as f64) + (world_y * m[7] as f64) + (m[15] as f64);
                let mut u = 0.5
                    - (((world_x * m[0] as f64) + (world_y * m[4] as f64) + (m[12] as f64)) / d);
                let mut v = (((world_x * m[1] as f64) + (world_y * m[5] as f64) + (m[13] as f64))
                    / d)
                    + 0.5;
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    continue;
                }
                if enabled_effects != 0 {
                    let uv = EffectTransform::transform_point(
                        enabled_effects,
                        &uniforms,
                        skin_size,
                        [u, v],
                    );
                    u = uv[0];
                    v = uv[1];
                }
                let mut sample = if use_nearest {
                    silhouette.texel_nearest([u, v])
                } else {
                    silhouette.texel_linear([u, v])
                };
                if enabled_effects != 0 {
                    sample = EffectTransform::transform_color(
                        enabled_effects,
                        &uniforms,
                        sample,
                        effect_mask::ALL,
                    );
                }
                if sample[3] == 0 {
                    continue;
                }

                // Premultiplied source-over blend (GL_ONE, GL_ONE_MINUS_SRC_ALPHA)
                let sr = sample[0] as f64 / 255.0;
                let sg = sample[1] as f64 / 255.0;
                let sb = sample[2] as f64 / 255.0;
                let sa = sample[3] as f64 / 255.0;
                let inv_sa = 1.0 - sa;

                let idx = ((py as usize) * (pen_w as usize) + (px as usize)) * 4;
                let dr = dst_pixels[idx] as f64 / 255.0;
                let dg = dst_pixels[idx + 1] as f64 / 255.0;
                let db = dst_pixels[idx + 2] as f64 / 255.0;
                let da = dst_pixels[idx + 3] as f64 / 255.0;

                dst_pixels[idx] = clamp_u8_round((sr + dr * inv_sa) * 255.0);
                dst_pixels[idx + 1] = clamp_u8_round((sg + dg * inv_sa) * 255.0);
                dst_pixels[idx + 2] = clamp_u8_round((sb + db * inv_sa) * 255.0);
                dst_pixels[idx + 3] = clamp_u8_round((sa + da * inv_sa) * 255.0);
            }
        }
        self.dirty = true;
    }

    // -------------------------------------------------------------------------
    // Collision & hit-testing (RenderWebGL.js:1082-1461)
    // -------------------------------------------------------------------------

    /// Check if `drawable_id` is touching any visible drawable in `candidate_ids`
    /// (or all drawables in `draw_list` when `candidate_ids` is `None`).
    pub fn is_touching_drawables(
        &mut self,
        drawable_id: DrawableId,
        candidate_ids: Option<&[DrawableId]>,
    ) -> bool {
        let ctx = self.query_context();
        let list: Vec<DrawableId> = match candidate_ids {
            Some(ids) => ids.to_vec(),
            None => self.draw_list.clone(),
        };
        is_touching_drawables(
            &ctx,
            drawable_id,
            &list,
            &mut self.drawables,
            &mut self.skins,
        )
    }

    /// Check if `drawable_id` (optionally masked to `mask3b`) is touching `color3b`
    /// under Scratch's 5-bit R / 5-bit G / 4-bit B tolerance (`0xF8 / 0xF8 / 0xF0`).
    pub fn is_touching_color(
        &mut self,
        drawable_id: DrawableId,
        color3b: [u8; 3],
        mask3b: Option<[u8; 3]>,
    ) -> bool {
        let ctx = self.query_context();
        let list = self.draw_list.clone();
        is_touching_color(
            &ctx,
            drawable_id,
            &list,
            color3b,
            mask3b,
            &mut self.drawables,
            &mut self.skins,
        )
    }

    /// Point hit-test in Scratch stage coordinates (`RenderWebGL.drawableTouching`).
    pub fn drawable_touching_point(
        &mut self,
        drawable_id: DrawableId,
        scratch_x: f64,
        scratch_y: f64,
    ) -> bool {
        drawable_touching_point(
            drawable_id,
            scratch_x,
            scratch_y,
            &mut self.drawables,
            &mut self.skins,
        )
    }

    /// Client-space hit-test (`RenderWebGL.drawableTouching`).
    #[allow(clippy::too_many_arguments)]
    pub fn drawable_touching(
        &mut self,
        drawable_id: DrawableId,
        client_width: f64,
        client_height: f64,
        center_x: f64,
        center_y: f64,
        touch_width: f64,
        touch_height: f64,
    ) -> bool {
        let ctx = self.query_context();
        drawable_touching_client(
            &ctx,
            drawable_id,
            client_width,
            client_height,
            center_x,
            center_y,
            touch_width,
            touch_height,
            &mut self.drawables,
            &mut self.skins,
        )
    }

    /// Pick the topmost visible non-100%-ghosted drawable under client coordinates
    /// (`RenderWebGL.pick`).
    #[allow(clippy::too_many_arguments)]
    pub fn pick(
        &mut self,
        client_width: f64,
        client_height: f64,
        center_x: f64,
        center_y: f64,
        touch_width: f64,
        touch_height: f64,
        candidate_ids: Option<&[DrawableId]>,
    ) -> DrawableId {
        let ctx = self.query_context();
        let draw_list = self.draw_list.clone();
        pick(
            &ctx,
            client_width,
            client_height,
            center_x,
            center_y,
            touch_width,
            touch_height,
            candidate_ids,
            &draw_list,
            &mut self.drawables,
            &mut self.skins,
        )
    }

    /// Sample composited RGBA8 stage color at a Scratch world coordinate `[x, y]`.
    pub fn sample_stage_color(&mut self, scratch_x: f64, scratch_y: f64) -> [u8; 4] {
        let ctx = self.query_context();
        let top_first: Vec<DrawableId> = self
            .draw_list
            .iter()
            .rev()
            .copied()
            .filter(|id| self.drawables.get(id).is_some_and(|d| d.visible()))
            .collect();
        sample_color_4b(
            &ctx,
            [scratch_x, scratch_y],
            &top_first,
            &mut self.drawables,
            &mut self.skins,
        )
    }

    // -------------------------------------------------------------------------
    // Headless software CPU rasterizer (for CI / headless tests & CPU fallback)
    // -------------------------------------------------------------------------

    /// Render the entire stage (background + all visible drawables in `draw_list` order
    /// with transforms, all 7 graphic effects, and premultiplied alpha blending) into a
    /// top-down RGBA8 buffer of size `width * height * 4`.
    pub fn render_to_rgba8(&mut self, width: u32, height: u32) -> Vec<u8> {
        let w = width.max(1) as usize;
        let h = height.max(1) as usize;
        let bg = [
            clamp_u8_round(self.background_color4f[0] as f64 * 255.0),
            clamp_u8_round(self.background_color4f[1] as f64 * 255.0),
            clamp_u8_round(self.background_color4f[2] as f64 * 255.0),
            clamp_u8_round(self.background_color4f[3] as f64 * 255.0),
        ];
        let mut out = vec![0u8; w * h * 4];
        for px in out.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&bg);
        }

        let scale_x = width as f64 / self.native_size[0] as f64;
        let scale_y = height as f64 / self.native_size[1] as f64;
        let stage_w = self.x_right - self.x_left;
        let stage_h = self.y_top - self.y_bottom;

        // Back-to-front draw_list order
        let list = self.draw_list.clone();
        for id in list {
            let Some(drawable) = self.drawables.get_mut(&id) else {
                continue;
            };
            if !drawable.visible() {
                continue;
            }
            let Some(skin_id) = drawable.skin_id() else {
                continue;
            };
            let Some(skin) = self.skins.get_mut(&skin_id) else {
                continue;
            };
            let dscale = [drawable.scale()[0] * scale_x, drawable.scale()[1] * scale_y];
            skin.update_silhouette(dscale);
            skin.ensure_draw_scale(dscale);
            let model = drawable.calculate_transform(Some(skin));
            let quad = QuadTexCoord::new(
                &model,
                self.x_left,
                stage_w,
                self.y_top,
                stage_h,
                width as f64,
                height as f64,
            );
            let aabb = drawable.get_aabb(Some(skin));
            let use_nearest =
                skin.use_nearest(dscale, drawable.direction(), drawable.enabled_effects());
            let enabled = drawable.enabled_effects();
            let uniforms = *drawable.effect_uniforms();
            let skin_size = skin.size();
            let sil = skin.silhouette();

            let px_min = (((aabb.left - self.x_left) / stage_w * width as f64).floor() as i32)
                .clamp(0, w as i32 - 1);
            let px_max = (((aabb.right - self.x_left) / stage_w * width as f64).ceil() as i32)
                .clamp(0, w as i32 - 1);
            let py_min = (((self.y_top - aabb.top) / stage_h * height as f64).floor() as i32)
                .clamp(0, h as i32 - 1);
            let py_max = (((self.y_top - aabb.bottom) / stage_h * height as f64).ceil() as i32)
                .clamp(0, h as i32 - 1);

            for py in py_min..=py_max {
                for px in px_min..=px_max {
                    let [mut u, mut v] = quad.at(px as f64, py as f64);
                    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                        continue;
                    }
                    if enabled != 0 {
                        let uv =
                            EffectTransform::transform_point(enabled, &uniforms, skin_size, [u, v]);
                        u = uv[0];
                        v = uv[1];
                    }
                    let mut sample = if use_nearest {
                        sil.texel_nearest([u, v])
                    } else {
                        sil.texel_linear([u, v])
                    };
                    if enabled != 0 {
                        sample = EffectTransform::transform_color(
                            enabled,
                            &uniforms,
                            sample,
                            effect_mask::ALL,
                        );
                    }
                    if sample[3] == 0 {
                        continue;
                    }
                    let sr = sample[0] as f64 / 255.0;
                    let sg = sample[1] as f64 / 255.0;
                    let sb = sample[2] as f64 / 255.0;
                    let sa = sample[3] as f64 / 255.0;
                    let inv_sa = 1.0 - sa;

                    let idx = (py as usize * w + px as usize) * 4;
                    let dr = out[idx] as f64 / 255.0;
                    let dg = out[idx + 1] as f64 / 255.0;
                    let db = out[idx + 2] as f64 / 255.0;
                    let da = out[idx + 3] as f64 / 255.0;

                    out[idx] = clamp_u8_round((sr + dr * inv_sa) * 255.0);
                    out[idx + 1] = clamp_u8_round((sg + dg * inv_sa) * 255.0);
                    out[idx + 2] = clamp_u8_round((sb + db * inv_sa) * 255.0);
                    out[idx + 3] = clamp_u8_round((sa + da * inv_sa) * 255.0);
                }
            }
        }
        self.dirty = false;
        out
    }
}

// =============================================================================
// wgpu 30 GPU Stage Renderer (borrows egui's existing wgpu::Device & wgpu::Queue
// and renders directly into a target wgpu::TextureView — no separate canvas!)
// =============================================================================

/// Uniform buffer matching `SpriteUniforms` in `src/shaders/sprite.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteUniforms {
    pub u_projection_matrix: [[f32; 4]; 4],
    pub u_model_matrix: [[f32; 4]; 4],
    pub u_silhouette_color: [f32; 4],
    pub u_color_mask_and_tol: [f32; 4],
    pub u_background_color: [f32; 4],
    pub u_skin_and_stage_size: [f32; 4],
    pub u_effects_a: [f32; 4],
    pub u_effects_b: [f32; 4],
    pub u_flags: [u32; 4],
    /// Quad corners in framebuffer pixels, matching [`QuadTexCoord`]`(corner = xy, edge_x = zw)`.
    pub u_quad_a: [f32; 4],
    /// `edge_y = xy`, `det = z`, so the fragment shader can solve `v_texCoord` itself.
    pub u_quad_b: [f32; 4],
}

/// Quad vertex matching `RenderWebGL._createGeometry` (`RenderWebGL.js:2002-2028`).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct QuadVertex {
    pub position: [f32; 2],
    pub tex_coord: [f32; 2],
}

/// Exact Scratch quad vertices (`scratch-render src/RenderWebGL.js:2006-2024`).
pub const SPRITE_QUAD_VERTICES: [QuadVertex; 6] = [
    QuadVertex {
        position: [-0.5, -0.5],
        tex_coord: [1.0, 0.0],
    },
    QuadVertex {
        position: [0.5, -0.5],
        tex_coord: [0.0, 0.0],
    },
    QuadVertex {
        position: [-0.5, 0.5],
        tex_coord: [1.0, 1.0],
    },
    QuadVertex {
        position: [-0.5, 0.5],
        tex_coord: [1.0, 1.0],
    },
    QuadVertex {
        position: [0.5, -0.5],
        tex_coord: [0.0, 0.0],
    },
    QuadVertex {
        position: [0.5, 0.5],
        tex_coord: [0.0, 1.0],
    },
];

struct GpuSkinCacheEntry {
    revision: u64,
    external: bool,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group_nearest: wgpu::BindGroup,
    bind_group_linear: wgpu::BindGroup,
}

/// GPU renderer built on `wgpu = "30"` that borrows egui's existing `&wgpu::Device` &
/// `&wgpu::Queue` and renders a `StageRenderer` directly into any `&wgpu::TextureView`
/// (usable as an egui user texture on both Web and Native with zero separate canvas overlay!).
pub struct GpuStageRenderer {
    sprite_pipeline: wgpu::RenderPipeline,
    uniform_bind_group_layout: wgpu::BindGroupLayout,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    sampler_nearest: wgpu::Sampler,
    sampler_linear: wgpu::Sampler,
    quad_vertex_buffer: wgpu::Buffer,
    skin_cache: HashMap<SkinId, GpuSkinCacheEntry>,
}

impl GpuStageRenderer {
    /// Initialize wgpu 30 pipelines, samplers, and vertex buffers for `target_format`.
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rw-stage-render/sprite.wgsl"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_WGSL.into()),
        });

        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("rw-stage-render/uniform-bgl"),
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

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("rw-stage-render/texture-bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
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

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rw-stage-render/sprite-pipeline-layout"),
            bind_group_layouts: &[
                Some(&uniform_bind_group_layout),
                Some(&texture_bind_group_layout),
            ],
            immediate_size: 0,
        });

        // Premultiplied alpha blending: GL_ONE, GL_ONE_MINUS_SRC_ALPHA (RenderWebGL.js:285)
        let premul_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };

        let sprite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rw-stage-render/sprite-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sprite"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<QuadVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sprite"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(premul_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rw-stage-render/sampler-nearest"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let sampler_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rw-stage-render/sampler-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let quad_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rw-stage-render/quad-vb"),
            contents: bytemuck::cast_slice(&SPRITE_QUAD_VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            sprite_pipeline,
            uniform_bind_group_layout,
            texture_bind_group_layout,
            sampler_nearest,
            sampler_linear,
            quad_vertex_buffer,
            skin_cache: HashMap::new(),
        }
    }

    /// Register an externally uploaded `wgpu::Texture` (e.g. via WebGPU
    /// `queue.copy_external_image_to_texture` from a browser `ImageBitmap`) for `skin_id`.
    pub fn register_external_texture(
        &mut self,
        device: &wgpu::Device,
        skin_id: SkinId,
        revision: u64,
        texture: wgpu::Texture,
    ) {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group_nearest = self.make_texture_bind_group(device, &view, &self.sampler_nearest);
        let bind_group_linear = self.make_texture_bind_group(device, &view, &self.sampler_linear);
        self.skin_cache.insert(
            skin_id,
            GpuSkinCacheEntry {
                revision,
                external: true,
                _texture: texture,
                view,
                bind_group_nearest,
                bind_group_linear,
            },
        );
    }

    fn make_texture_bind_group(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rw-stage-render/skin-bg"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn sync_skin_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        skin_id: SkinId,
        skin: &mut Skin,
        scale: [f64; 2],
    ) {
        if let Some(existing) = self.skin_cache.get(&skin_id)
            && existing.external
        {
            return;
        }
        // Keep the skin's textures in step with the size it is drawn at *before* the cache check:
        // an SVG skin rasterizes a new power-of-two MIP through `ensure_mip` and bumps `revision`
        // (`scratch-render src/SVGSkin.js:157-186`). Checking the cache first would keep the
        // texture the first rendered size happened to need, so a stage rendered at 480x360 and
        // then at 960x720 would draw every vector costume from the 480x360 texture.
        skin.update_silhouette(scale);
        // A text bubble re-rasterizes at the drawn scale (`TextBubbleSkin.getTexture`), which
        // changes the revision, so let the skin react before the cache check below.
        skin.ensure_draw_scale(scale);
        let rev = skin.revision();
        if let Some(existing) = self.skin_cache.get(&skin_id)
            && existing.revision == rev
        {
            return;
        }
        let (w, h, rgba8_premul) = skin.premultiplied_texture_data(scale);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rw-stage-render/skin-tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba8_premul,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group_nearest = self.make_texture_bind_group(device, &view, &self.sampler_nearest);
        let bind_group_linear = self.make_texture_bind_group(device, &view, &self.sampler_linear);
        self.skin_cache.insert(
            skin_id,
            GpuSkinCacheEntry {
                revision: skin.revision(),
                external: false,
                _texture: texture,
                view,
                bind_group_nearest,
                bind_group_linear,
            },
        );
    }

    /// Encode a full stage render pass into `target_view` using egui's shared `device` & `queue`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_view(
        &mut self,
        stage: &mut StageRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        viewport_width: u32,
        viewport_height: u32,
    ) {
        self.skin_cache
            .retain(|sid, _| stage.skins.contains_key(sid));

        let proj = stage.projection_matrix().to_cols_array_2d();
        let bg = stage.background_color4f();
        let stage_size = [stage.native_size()[0] as f32, stage.native_size()[1] as f32];
        let scale_x = viewport_width as f64 / stage.native_size()[0].max(1) as f64;
        let scale_y = viewport_height as f64 / stage.native_size()[1].max(1) as f64;

        struct DrawCall {
            skin_id: SkinId,
            use_nearest: bool,
            uniform_bg: wgpu::BindGroup,
        }

        let mut draw_calls = Vec::new();
        let list = stage.draw_list.clone();
        for id in list {
            let Some(drawable) = stage.drawables.get_mut(&id) else {
                continue;
            };
            if !drawable.visible() {
                continue;
            }
            let Some(skin_id) = drawable.skin_id() else {
                continue;
            };
            let Some(skin) = stage.skins.get_mut(&skin_id) else {
                continue;
            };
            let dscale = [drawable.scale()[0] * scale_x, drawable.scale()[1] * scale_y];
            let model_matrix = drawable.calculate_transform(Some(skin));
            let model = model_matrix.to_cols_array_2d();
            let quad = QuadTexCoord::new(
                &model_matrix,
                stage.x_left,
                stage.x_right - stage.x_left,
                stage.y_top,
                stage.y_top - stage.y_bottom,
                viewport_width as f64,
                viewport_height as f64,
            );
            let skin_size = skin.size();
            let use_nearest =
                skin.use_nearest(dscale, drawable.direction(), drawable.enabled_effects());
            let eff = *drawable.effect_uniforms();
            let enabled = drawable.enabled_effects();
            let sil_color = drawable.silhouette_color();

            self.sync_skin_texture(device, queue, skin_id, skin, dscale);

            let uniform_data = SpriteUniforms {
                u_projection_matrix: proj,
                u_model_matrix: model,
                u_silhouette_color: sil_color,
                u_color_mask_and_tol: [0.0, 0.0, 0.0, MASK_TOUCHING_COLOR_TOLERANCE],
                u_background_color: bg,
                u_skin_and_stage_size: [
                    skin_size[0] as f32,
                    skin_size[1] as f32,
                    stage_size[0],
                    stage_size[1],
                ],
                u_effects_a: [eff.u_color, eff.u_fisheye, eff.u_whirl, eff.u_pixelate],
                u_effects_b: [eff.u_mosaic, eff.u_brightness, eff.u_ghost, 0.0],
                u_flags: [DrawMode::Default as u32, enabled, 0, 0],
                u_quad_a: [
                    quad.corner[0] as f32,
                    quad.corner[1] as f32,
                    quad.edge_x[0] as f32,
                    quad.edge_x[1] as f32,
                ],
                u_quad_b: [
                    quad.edge_y[0] as f32,
                    quad.edge_y[1] as f32,
                    quad.det as f32,
                    0.0,
                ],
            };
            let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rw-stage-render/sprite-uniform-buf"),
                contents: bytemuck::bytes_of(&uniform_data),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rw-stage-render/sprite-uniform-bg"),
                layout: &self.uniform_bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                }],
            });
            draw_calls.push(DrawCall {
                skin_id,
                use_nearest,
                uniform_bg,
            });
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rw-stage-render/stage-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: bg[0] as f64,
                        g: bg[1] as f64,
                        b: bg[2] as f64,
                        a: bg[3] as f64,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.sprite_pipeline);
        pass.set_vertex_buffer(0, self.quad_vertex_buffer.slice(..));
        for call in &draw_calls {
            if let Some(entry) = self.skin_cache.get(&call.skin_id) {
                let _ = &entry.view;
                let tex_bg = if call.use_nearest {
                    &entry.bind_group_nearest
                } else {
                    &entry.bind_group_linear
                };
                pass.set_bind_group(0, &call.uniform_bg, &[]);
                pass.set_bind_group(1, tex_bg, &[]);
                pass.draw(0..6, 0..1);
            }
        }
        stage.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{Mat4, QuadTexCoord};

    /// A 96x96 quad centred on the stage: the rasterizer's texcoords are the affine function of
    /// the framebuffer position, and a pixel centre that lands exactly on a texel boundary keeps
    /// the dyadic value the reference frame has (`fract(u_mosaic * texcoord0)` ties there).
    #[test]
    fn quad_tex_coord_is_exact_on_texel_boundaries() {
        let mut model = Mat4::identity();
        model.0[0] = 96.0;
        model.0[5] = 96.0;
        let quad = QuadTexCoord::new(&model, -240.0, 480.0, 180.0, 360.0, 480.0, 360.0);

        // The quad covers framebuffer x 192..288, y 132..228; the pixel centre at x = 193.5 is
        // 1.5 px in, i.e. texcoord 63/64, and a 2x mosaic block seam sits exactly there.
        let [u, v] = quad.at(193.0, 200.0);
        assert_eq!(u, 63.0 / 64.0);
        assert_eq!((2.0 * u).fract() * 32.0, 31.0);
        assert_eq!(v, 2640.0 / 9216.0);

        // The `(-0.5, -0.5)` vertex carries texcoord `(1, 0)` and sits at the quad's framebuffer
        // bottom-left corner, so one pixel in from it is `u = 1 - 0.5/96`, `v = 0.5/96`.
        let [u, v] = quad.at(192.0, 227.0);
        assert_eq!(u, 1.0 - (0.5 / 96.0));
        assert_eq!(v, 0.5 / 96.0);
    }
}
