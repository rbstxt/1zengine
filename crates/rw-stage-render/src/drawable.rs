// Drawable state, transform matrix, inverse matrix, convex hull & tight bounds.
// Reference:
// - scratch-render src/Drawable.js:1-751
// - scratch-render src/RenderConstants.js:12
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

use crate::bounds::{Rectangle, build_convex_hull_from_rows};
use crate::effects::{EffectTransform, EffectUniforms, GraphicEffect, effect_mask};
use crate::math::Mat4;
use crate::skin::{ID_NONE, Skin, SkinId};

/// Unique identifier for a drawable (`scratch-render src/Drawable.js:66`).
pub type DrawableId = i32;

/// Floating-point error allowance near `0` in `getLocalPosition`
/// (`scratch-render src/Drawable.js:15`).
const FLOATING_POINT_ERROR_ALLOWANCE: f64 = 1e-6;

/// A renderable sprite / stage / pen object in `StageRenderer`.
/// Exact port of `scratch-render src/Drawable.js:56-751`.
#[derive(Clone, Debug)]
pub struct Drawable {
    id: DrawableId,
    skin_id: Option<SkinId>,
    position: [f64; 2],
    scale: [f64; 2],
    direction: f64,
    visible: bool,
    pub interactive: bool,
    high_quality: bool,

    /// Active graphic effects bitmask (`Drawable.js:115`).
    enabled_effects: u32,
    effect_uniforms: EffectUniforms,
    silhouette_color: [f32; 4],

    // Cached transform components (Drawable.js:101-109)
    model_matrix: Mat4,
    inverse_matrix: Mat4,
    rotation_matrix: [f64; 4], // [c, s, -s, c] -> m00, m01, m10, m11
    rotation_adjusted: [f64; 2],
    skin_scale: [f64; 2],
    transform_dirty: bool,
    rotation_transform_dirty: bool,
    rotation_center_dirty: bool,
    skin_scale_dirty: bool,
    inverse_transform_dirty: bool,

    // Cached convex hull in skin pixel space (top-down) & transformed Scratch space (Drawable.js:118-125)
    convex_hull_points: Option<Vec<[f64; 2]>>,
    convex_hull_dirty: bool,
    transformed_hull_points: Vec<[f64; 2]>,
    transformed_hull_dirty: bool,
}

impl Drawable {
    /// Create a new `Drawable` with Scratch defaults (`pos=[0,0], scale=[100,100], dir=90, visible=true`)
    /// (`scratch-render src/Drawable.js:64-138`).
    pub fn new(id: DrawableId) -> Self {
        Self {
            id,
            skin_id: None,
            position: [0.0, 0.0],
            scale: [100.0, 100.0],
            direction: 90.0,
            visible: true,
            interactive: true,
            high_quality: false,
            enabled_effects: 0,
            effect_uniforms: EffectUniforms::default(),
            silhouette_color: Self::color4f_from_id(id),
            model_matrix: Mat4::identity(),
            inverse_matrix: Mat4::identity(),
            rotation_matrix: [1.0, 0.0, 0.0, 1.0],
            rotation_adjusted: [0.0, 0.0],
            skin_scale: [0.0, 0.0],
            transform_dirty: true,
            rotation_transform_dirty: true,
            rotation_center_dirty: true,
            skin_scale_dirty: true,
            inverse_transform_dirty: true,
            convex_hull_points: None,
            convex_hull_dirty: true,
            transformed_hull_points: Vec::new(),
            transformed_hull_dirty: true,
        }
    }

    #[inline]
    pub fn id(&self) -> DrawableId {
        self.id
    }

    #[inline]
    pub fn skin_id(&self) -> Option<SkinId> {
        self.skin_id
    }

    #[inline]
    pub fn position(&self) -> [f64; 2] {
        self.position
    }

    #[inline]
    pub fn scale(&self) -> [f64; 2] {
        self.scale
    }

    #[inline]
    pub fn direction(&self) -> f64 {
        self.direction
    }

    #[inline]
    pub fn visible(&self) -> bool {
        self.visible
    }

    #[inline]
    pub fn enabled_effects(&self) -> u32 {
        self.enabled_effects
    }

    #[inline]
    pub fn effect_uniforms(&self) -> &EffectUniforms {
        &self.effect_uniforms
    }

    #[inline]
    pub fn silhouette_color(&self) -> [f32; 4] {
        self.silhouette_color
    }

    pub fn set_high_quality(&mut self, high_quality: bool) {
        self.high_quality = high_quality;
    }

    pub fn set_transform_dirty(&mut self) {
        self.transform_dirty = true;
        self.inverse_transform_dirty = true;
        self.transformed_hull_dirty = true;
    }

    pub fn set_convex_hull_dirty(&mut self) {
        self.convex_hull_dirty = true;
    }

    pub fn set_skin_id(&mut self, skin_id: Option<SkinId>) {
        if self.skin_id != skin_id {
            self.skin_id = skin_id;
            self.skin_was_altered();
        }
    }

    /// Respond to a skin mutation (`scratch-render src/Drawable.js:680-686`).
    pub fn skin_was_altered(&mut self) {
        self.rotation_center_dirty = true;
        self.skin_scale_dirty = true;
        self.set_convex_hull_dirty();
        self.set_transform_dirty();
    }

    /// Update position, rounding to integer unless high-quality render is enabled
    /// (`scratch-render src/Drawable.js:214-227`).
    pub fn update_position(&mut self, position: [f64; 2]) -> bool {
        if self.position[0] != position[0] || self.position[1] != position[1] {
            if self.high_quality {
                self.position = position;
            } else {
                // JS Math.round(x) rounds half towards +infinity: floor(x + 0.5)
                self.position[0] = (position[0] + 0.5).floor();
                self.position[1] = (position[1] + 0.5).floor();
            }
            self.set_transform_dirty();
            true
        } else {
            false
        }
    }

    /// Update direction in Scratch degrees (`90` = right, clockwise)
    /// (`scratch-render src/Drawable.js:233-240`).
    pub fn update_direction(&mut self, direction: f64) -> bool {
        if self.direction != direction {
            self.direction = direction;
            self.rotation_transform_dirty = true;
            self.set_transform_dirty();
            true
        } else {
            false
        }
    }

    /// Update scale percentages `[sx, sy]` (`[100, 100]` = 1x)
    /// (`scratch-render src/Drawable.js:246-256`).
    pub fn update_scale(&mut self, scale: [f64; 2]) -> bool {
        if self.scale[0] != scale[0] || self.scale[1] != scale[1] {
            self.scale = scale;
            self.rotation_center_dirty = true;
            self.skin_scale_dirty = true;
            self.set_transform_dirty();
            true
        } else {
            false
        }
    }

    /// Update visibility (`scratch-render src/Drawable.js:262-268`).
    pub fn update_visible(&mut self, visible: bool) -> bool {
        if self.visible != visible {
            self.visible = visible;
            self.set_convex_hull_dirty();
            true
        } else {
            false
        }
    }

    /// Update a graphic effect (`scratch-render src/Drawable.js:275-288`).
    pub fn update_effect(&mut self, effect: GraphicEffect, raw_value: f64) {
        if raw_value != 0.0 && !raw_value.is_nan() {
            self.enabled_effects |= effect.mask();
        } else {
            self.enabled_effects &= !effect.mask();
        }
        self.effect_uniforms.set(effect, raw_value);
        if effect.shape_changes() {
            self.set_convex_hull_dirty();
        }
    }

    /// Clear all graphic effects back to `0`.
    pub fn clear_effects(&mut self) {
        if (self.enabled_effects & effect_mask::SHAPE_CHANGING) != 0 {
            self.set_convex_hull_dirty();
        }
        self.enabled_effects = 0;
        self.effect_uniforms = EffectUniforms::default();
    }

    /// Recalculate the model matrix matching `Drawable._calculateTransform`
    /// (`scratch-render src/Drawable.js:321-459`).
    pub fn calculate_transform(&mut self, skin: Option<&Skin>) -> Mat4 {
        if !self.transform_dirty {
            return self.model_matrix;
        }

        // Rotation around Z by (270 - direction) degrees (Drawable.js:322-353)
        if self.rotation_transform_dirty {
            let rotation = (270.0 - self.direction) * std::f64::consts::PI / 180.0;
            let c = rotation.cos();
            let s = rotation.sin();
            self.rotation_matrix = [c, s, -s, c];
            self.rotation_transform_dirty = false;
        }

        if let Some(skin) = skin {
            let skin_size = skin.size();
            if self.rotation_center_dirty {
                // Drawable.js:375-389
                let rc = skin.rotation_center();
                self.rotation_adjusted[0] = (rc[0] - (skin_size[0] / 2.0)) * self.scale[0] / 100.0;
                self.rotation_adjusted[1] =
                    -((rc[1] - (skin_size[1] / 2.0)) * self.scale[1] / 100.0);
                self.rotation_center_dirty = false;
            }
            if self.skin_scale_dirty {
                // Drawable.js:403-409
                self.skin_scale[0] = skin_size[0] * self.scale[0] / 100.0;
                self.skin_scale[1] = skin_size[1] * self.scale[1] / 100.0;
                self.skin_scale_dirty = false;
            }
        }

        // Compose column-major 4x4 model matrix (Drawable.js:441-456)
        let scale0 = self.skin_scale[0];
        let scale1 = self.skin_scale[1];
        let r00 = self.rotation_matrix[0];
        let r01 = self.rotation_matrix[1];
        let r10 = self.rotation_matrix[2];
        let r11 = self.rotation_matrix[3];
        let adj0 = self.rotation_adjusted[0];
        let adj1 = self.rotation_adjusted[1];
        let pos0 = self.position[0];
        let pos1 = self.position[1];

        let mut m = Mat4::identity().0;
        m[0] = (scale0 * r00) as f32;
        m[1] = (scale0 * r01) as f32;
        m[4] = (scale1 * r10) as f32;
        m[5] = (scale1 * r11) as f32;
        m[12] = ((r00 * adj0) + (r10 * adj1) + pos0) as f32;
        m[13] = ((r01 * adj0) + (r11 * adj1) + pos1) as f32;

        self.model_matrix = Mat4(m);
        self.transform_dirty = false;
        self.model_matrix
    }

    /// Ensure both model matrix and its inverse are up to date
    /// (`scratch-render src/Drawable.js:639-654`).
    pub fn update_matrix(&mut self, skin: Option<&Skin>) -> (Mat4, Mat4) {
        let model = self.calculate_transform(skin);
        if self.inverse_transform_dirty {
            let mut inv_src = model;
            inv_src.0[10] = 1.0; // Drawable.js:650
            self.inverse_matrix = inv_src.inverse();
            self.inverse_transform_dirty = false;
        }
        (self.model_matrix, self.inverse_matrix)
    }

    /// Convert a Scratch world position `[x, y]` into normalized texture UV `[u, v]`
    /// after applying the inverse model matrix and spatial graphic effects.
    ///
    /// Exact port of `getLocalPosition` (`scratch-render src/Drawable.js:27-54`).
    pub fn local_position(&mut self, skin: &Skin, world_pos: [f64; 2]) -> [f64; 2] {
        let (_, inv) = self.update_matrix(Some(skin));
        let m = &inv.0;
        let v0 = world_pos[0];
        let v1 = world_pos[1];
        // Drawable.js:34-39
        let d = (v0 * m[3] as f64) + (v1 * m[7] as f64) + (m[15] as f64);
        let mut u = 0.5 - (((v0 * m[0] as f64) + (v1 * m[4] as f64) + (m[12] as f64)) / d);
        let mut v = (((v0 * m[1] as f64) + (v1 * m[5] as f64) + (m[13] as f64)) / d) + 0.5;

        // Drawable.js:43-44
        if u.abs() < FLOATING_POINT_ERROR_ALLOWANCE {
            u = 0.0;
        }
        if v.abs() < FLOATING_POINT_ERROR_ALLOWANCE {
            v = 0.0;
        }

        // Drawable.js:47-52
        if self.enabled_effects != 0 && (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
            return EffectTransform::transform_point(
                self.enabled_effects,
                &self.effect_uniforms,
                skin.size(),
                [u, v],
            );
        }
        [u, v]
    }

    /// Test whether a Scratch world point `[x, y]` touches an opaque pixel of this drawable
    /// (`scratch-render src/Drawable.js:512-522, 659-675`).
    pub fn is_touching_point(&mut self, skin: &mut Skin, world_pos: [f64; 2]) -> bool {
        skin.update_silhouette(self.scale);
        let uv = self.local_position(skin, world_pos);
        if skin.use_nearest(self.scale, self.direction, self.enabled_effects) {
            skin.silhouette().is_touching_nearest(uv)
        } else {
            skin.silhouette().is_touching_linear(uv)
        }
    }

    /// Sample premultiplied RGBA8 color of this drawable at Scratch world point `[x, y]`
    /// (`scratch-render src/Drawable.js:729-748`).
    pub fn sample_color_4b(
        &mut self,
        skin: &mut Skin,
        world_pos: [f64; 2],
        effect_mask_filter: u32,
    ) -> [u8; 4] {
        skin.update_silhouette(self.scale);
        let uv = self.local_position(skin, world_pos);
        if !(0.0..=1.0).contains(&uv[0]) || !(0.0..=1.0).contains(&uv[1]) {
            return [0, 0, 0, 0];
        }
        // Drawable.js:740-744 uses nearest for sampleColor4b
        let color = skin.silhouette().color_at_nearest(uv);
        if self.enabled_effects == 0 {
            return color;
        }
        EffectTransform::transform_color(
            self.enabled_effects,
            &self.effect_uniforms,
            color,
            effect_mask_filter,
        )
    }

    /// Rough axis-aligned bounding box of the transformed skin quad
    /// (`scratch-render src/Drawable.js:580-588`).
    pub fn get_aabb(&mut self, skin: Option<&Skin>) -> Rectangle {
        let m = self.calculate_transform(skin);
        Rectangle::from_model_matrix(&m)
    }

    /// Whether the convex hull needs recalculation (`scratch-render src/Drawable.js:465-467`).
    pub fn needs_convex_hull_points(&self) -> bool {
        self.convex_hull_dirty
            || self
                .convex_hull_points
                .as_ref()
                .is_none_or(|pts| pts.is_empty())
    }

    /// Set convex hull points in skin pixel space (`scratch-render src/Drawable.js:481-492`).
    pub fn set_convex_hull_points(&mut self, points: Vec<[f64; 2]>) {
        self.transformed_hull_points = vec![[0.0, 0.0]; points.len()];
        self.convex_hull_points = Some(points);
        self.convex_hull_dirty = false;
        self.transformed_hull_dirty = true;
    }

    /// Compute and cache convex hull points from the skin silhouette & spatial effects
    /// (`scratch-render src/RenderWebGL.js:2202-2328`).
    pub fn ensure_convex_hull(&mut self, skin: &mut Skin) {
        if !self.needs_convex_hull_points() {
            return;
        }
        let [w_f, h_f] = skin.size();
        let width = w_f.round() as usize;
        let height = h_f.round() as usize;
        if !self.visible || width == 0 || height == 0 {
            self.set_convex_hull_points(Vec::new());
            return;
        }

        skin.update_silhouette(self.scale);
        let sil = skin.silhouette();
        let mut rows = Vec::new();

        // Scan each row top-down (RenderWebGL.js:2253-2314)
        for y in 0..height {
            let v = y as f64 / h_f;
            let mut left_x = None;
            for x in 0..width {
                let uv = EffectTransform::transform_point(
                    self.enabled_effects,
                    &self.effect_uniforms,
                    [w_f, h_f],
                    [x as f64 / w_f, v],
                );
                if sil.is_touching_linear(uv) {
                    left_x = Some(x as f64);
                    break;
                }
            }
            let Some(lx) = left_x else {
                continue;
            };
            let mut rx = lx;
            for x in (0..width).rev() {
                let uv = EffectTransform::transform_point(
                    self.enabled_effects,
                    &self.effect_uniforms,
                    [w_f, h_f],
                    [x as f64 / w_f, v],
                );
                if sil.is_touching_linear(uv) {
                    rx = x as f64;
                    break;
                }
            }
            rows.push((y as f64, lx, rx));
        }

        let hull = build_convex_hull_from_rows(rows);
        self.set_convex_hull_points(hull);
    }

    /// Transform convex hull points into Scratch stage space
    /// (`scratch-render src/Drawable.js:611-633`).
    fn transformed_hull_points(&mut self, skin: &Skin) -> &[[f64; 2]] {
        let model = self.calculate_transform(Some(skin));
        if !self.transformed_hull_dirty {
            return &self.transformed_hull_points;
        }
        let skin_size = skin.size();
        if skin_size[0] <= 0.0 || skin_size[1] <= 0.0 {
            self.transformed_hull_points.clear();
            self.transformed_hull_dirty = false;
            return &self.transformed_hull_points;
        }

        // Drawable.js:618-628 (ortho(-1, 1, -1, 1, -1, 1) is identity on x/y)
        let half_x_pixel = 1.0 / skin_size[0] / 2.0;
        let half_y_pixel = 1.0 / skin_size[1] / 2.0;

        if let Some(hull) = &self.convex_hull_points {
            self.transformed_hull_points.resize(hull.len(), [0.0, 0.0]);
            for (i, &[px, py]) in hull.iter().enumerate() {
                let local_x = 0.5 + (-px / skin_size[0]) - half_x_pixel;
                let local_y = (py / skin_size[1]) - 0.5 + half_y_pixel;
                let [tx, ty] = model.transform_point_2d(local_x as f32, local_y as f32);
                self.transformed_hull_points[i] = [tx as f64, ty as f64];
            }
        }
        self.transformed_hull_dirty = false;
        &self.transformed_hull_points
    }

    /// Tight bounding box from the transformed convex hull (`scratch-render src/Drawable.js:532-544`).
    /// Falls back to `get_aabb` if hull is empty (matching `Drawable.getFastBounds`, `Drawable.js:597-602`).
    pub fn get_tight_bounding_box(&mut self, skin: &mut Skin) -> Rectangle {
        self.ensure_convex_hull(skin);
        if self.needs_convex_hull_points() {
            return self.get_aabb(Some(skin));
        }
        let pts = self.transformed_hull_points(skin);
        if pts.is_empty() {
            return self.get_aabb(Some(skin));
        }
        Rectangle::from_points_aabb(pts)
    }

    /// Best available bounds without forcing a convex hull recompute
    /// (`scratch-render src/Drawable.js:597-602`).
    pub fn get_fast_bounds(&mut self, skin: Option<&Skin>) -> Rectangle {
        if let Some(skin) = skin
            && !self.needs_convex_hull_points()
        {
            let pts = self.transformed_hull_points(skin);
            if !pts.is_empty() {
                return Rectangle::from_points_aabb(pts);
            }
        }
        self.get_aabb(skin)
    }

    /// Tight bounding box of the upper 8px slice for speech bubble placement
    /// (`scratch-render src/Drawable.js:553-568`).
    pub fn get_bounds_for_bubble(&mut self, skin: &mut Skin) -> Rectangle {
        self.ensure_convex_hull(skin);
        if self.needs_convex_hull_points() {
            return self.get_aabb(Some(skin));
        }
        let pts = self.transformed_hull_points(skin);
        if pts.is_empty() {
            return self.get_aabb(Some(skin));
        }
        const SLICE: f64 = 8.0; // Drawable.js:560
        let max_y = pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        let filtered: Vec<[f64; 2]> = pts
            .iter()
            .copied()
            .filter(|p| p[1] > max_y - SLICE)
            .collect();
        if filtered.is_empty() {
            Rectangle::from_points_aabb(pts)
        } else {
            Rectangle::from_points_aabb(&filtered)
        }
    }

    /// Encode a `DrawableId` into an RGBA float silhouette color
    /// (`scratch-render src/Drawable.js:694-700`).
    pub fn color4f_from_id(id: DrawableId) -> [f32; 4] {
        let shifted = id - ID_NONE;
        let r = (shifted & 255) as f32 / 255.0;
        let g = ((shifted >> 8) & 255) as f32 / 255.0;
        let b = ((shifted >> 16) & 255) as f32 / 255.0;
        [r, g, b, 1.0]
    }

    /// Decode an RGB byte triplet back to a `DrawableId`
    /// (`scratch-render src/Drawable.js:711-717`).
    pub fn color3b_to_id(r: u8, g: u8, b: u8) -> DrawableId {
        let id = (r as i32) | ((g as i32) << 8) | ((b as i32) << 16);
        id + ID_NONE
    }
}
