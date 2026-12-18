// `wasm-bindgen` exports for Web (`?renderer=rust`) consumers of `rw-stage-render`.
// Compiled strictly on `wasm32-unknown-unknown` with zero native-only rasterizer deps.
//
// License: GPL-3.0-only (RustWarp).

use wasm_bindgen::prelude::*;

use crate::batch::order_float_to_i64;
use crate::platform::RasterizedImage;
use crate::renderer::StageRenderer;
use crate::skin::ID_NONE;

/// WebAssembly facade over [`StageRenderer`] consumed by `web/rust-stage-bridge.js`.
#[wasm_bindgen]
pub struct WasmStageRenderer {
    inner: StageRenderer,
}

#[wasm_bindgen]
impl WasmStageRenderer {
    /// Create a new stage renderer with Scratch stage bounds (default `-240, 240, -180, 180`).
    #[wasm_bindgen(constructor)]
    pub fn new(x_left: f64, x_right: f64, y_bottom: f64, y_top: f64) -> Self {
        Self {
            inner: StageRenderer::new(x_left, x_right, y_bottom, y_top),
        }
    }

    pub fn set_stage_size(&mut self, x_left: f64, x_right: f64, y_bottom: f64, y_top: f64) {
        self.inner.set_stage_size(x_left, x_right, y_bottom, y_top);
    }

    pub fn get_native_size(&self) -> Box<[u32]> {
        let [w, h] = self.inner.native_size();
        Box::new([w, h])
    }

    pub fn set_background_color(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.inner.set_background_color(r, g, b, a);
    }

    pub fn set_use_high_quality_render(&mut self, enabled: bool) {
        self.inner.set_use_high_quality_render(enabled);
    }

    pub fn set_offscreen_touching(&mut self, enabled: bool) {
        self.inner.offscreen_touching = enabled;
    }

    pub fn set_private_skin_access(&mut self, allow: bool) {
        self.inner.allow_private_skin_access = allow;
    }

    pub fn set_layer_group_ordering(&mut self, groups: js_sys::Array) {
        let owned: Vec<String> = groups
            .iter()
            .filter_map(|v| v.as_string())
            .collect();
        if !owned.is_empty() {
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            self.inner.set_layer_group_ordering(&refs);
        }
    }

    pub fn create_drawable(&mut self, group: &str) -> i32 {
        self.inner.create_drawable(group).unwrap_or(ID_NONE)
    }

    pub fn destroy_drawable(&mut self, drawable_id: i32, group: &str) -> bool {
        self.inner.destroy_drawable(drawable_id, group)
    }

    pub fn get_drawable_order(&self, drawable_id: i32) -> i32 {
        self.inner
            .get_drawable_order(drawable_id)
            .map_or(ID_NONE, |idx| idx as i32)
    }

    pub fn set_drawable_order(
        &mut self,
        drawable_id: i32,
        order: f64,
        group: &str,
        is_relative: bool,
        min_in_group: i32,
    ) -> i32 {
        let min = if min_in_group >= 0 {
            Some(min_in_group as usize)
        } else {
            None
        };
        self.inner
            .set_drawable_order(drawable_id, order_float_to_i64(order), group, is_relative, min)
            .map_or(ID_NONE, |idx| idx as i32)
    }

    pub fn mark_drawable_as_noninteractive(&mut self, drawable_id: i32) {
        self.inner.mark_drawable_as_noninteractive(drawable_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_bitmap_skin(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        resolution: u32,
        has_center: bool,
        center_x: f64,
        center_y: f64,
    ) -> i32 {
        let center = has_center.then_some([center_x, center_y]);
        let res = (resolution > 0).then_some(resolution);
        self.inner
            .create_bitmap_skin(width, height, rgba.to_vec(), res, center)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_bitmap_skin(
        &mut self,
        skin_id: i32,
        rgba: &[u8],
        width: u32,
        height: u32,
        resolution: u32,
        has_center: bool,
        center_x: f64,
        center_y: f64,
    ) {
        let center = has_center.then_some([center_x, center_y]);
        let res = (resolution > 0).then_some(resolution);
        self.inner
            .update_bitmap_skin(skin_id, width, height, rgba.to_vec(), res, center);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_svg_skin_from_rasterized(
        &mut self,
        natural_w: f64,
        natural_h: f64,
        vb_x: f64,
        vb_y: f64,
        has_center: bool,
        center_x: f64,
        center_y: f64,
        rgba: &[u8],
        width: u32,
        height: u32,
        premultiplied: bool,
        mip_scale: f64,
    ) -> i32 {
        let center = has_center.then_some([center_x, center_y]);
        let image = RasterizedImage {
            width,
            height,
            rgba8: rgba.to_vec(),
            premultiplied,
        };
        self.inner.create_svg_skin_from_rasterized(
            [natural_w, natural_h],
            [vb_x, vb_y],
            center,
            image,
            mip_scale,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_svg_skin_from_rasterized(
        &mut self,
        skin_id: i32,
        natural_w: f64,
        natural_h: f64,
        vb_x: f64,
        vb_y: f64,
        has_center: bool,
        center_x: f64,
        center_y: f64,
        rgba: &[u8],
        width: u32,
        height: u32,
        premultiplied: bool,
        mip_scale: f64,
    ) {
        let center = has_center.then_some([center_x, center_y]);
        let image = RasterizedImage {
            width,
            height,
            rgba8: rgba.to_vec(),
            premultiplied,
        };
        self.inner.update_svg_skin_from_rasterized(
            skin_id,
            [natural_w, natural_h],
            [vb_x, vb_y],
            center,
            image,
            mip_scale,
        );
    }

    pub fn create_pen_skin(&mut self) -> i32 {
        self.inner.create_pen_skin()
    }

    pub fn destroy_skin(&mut self, skin_id: i32) {
        self.inner.destroy_skin(skin_id);
    }

    pub fn mark_skin_as_private(&mut self, skin_id: i32) {
        self.inner.mark_skin_as_private(skin_id);
    }

    pub fn get_skin_size(&self, skin_id: i32) -> Box<[f64]> {
        let [w, h] = self.inner.get_skin_size(skin_id).unwrap_or([0.0, 0.0]);
        Box::new([w, h])
    }

    pub fn get_current_skin_size(&self, drawable_id: i32) -> Box<[f64]> {
        let [w, h] = self
            .inner
            .get_current_skin_size(drawable_id)
            .unwrap_or([0.0, 0.0]);
        Box::new([w, h])
    }

    pub fn get_skin_rotation_center(&self, skin_id: i32) -> Box<[f64]> {
        let [cx, cy] = self
            .inner
            .get_skin_rotation_center(skin_id)
            .unwrap_or([0.0, 0.0]);
        Box::new([cx, cy])
    }

    /// Apply a flat `Float32Array` command batch in one wasm boundary crossing.
    pub fn apply_flat_commands(&mut self, cmds: &[f32]) -> usize {
        self.inner.apply_flat_commands(cmds)
    }

    pub fn get_bounds(&mut self, drawable_id: i32) -> Box<[f64]> {
        match self.inner.get_bounds(drawable_id) {
            Some(r) => Box::new([r.left, r.right, r.bottom, r.top]),
            None => Box::new([0.0, 0.0, 0.0, 0.0]),
        }
    }

    pub fn get_bounds_for_bubble(&mut self, drawable_id: i32) -> Box<[f64]> {
        match self.inner.get_bounds_for_bubble(drawable_id) {
            Some(r) => Box::new([r.left, r.right, r.bottom, r.top]),
            None => Box::new([0.0, 0.0, 0.0, 0.0]),
        }
    }

    pub fn get_fenced_position(&mut self, drawable_id: i32, x: f64, y: f64) -> Box<[f64]> {
        let [fx, fy] = self
            .inner
            .get_fenced_position_of_drawable(drawable_id, [x, y]);
        Box::new([fx, fy])
    }

    pub fn is_touching_drawables(
        &mut self,
        drawable_id: i32,
        candidates: &[i32],
        use_candidates: bool,
    ) -> bool {
        let opt = use_candidates.then_some(candidates);
        self.inner.is_touching_drawables(drawable_id, opt)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn is_touching_color(
        &mut self,
        drawable_id: i32,
        r: u8,
        g: u8,
        b: u8,
        has_mask: bool,
        mr: u8,
        mg: u8,
        mb: u8,
    ) -> bool {
        let mask = has_mask.then_some([mr, mg, mb]);
        self.inner.is_touching_color(drawable_id, [r, g, b], mask)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn drawable_touching(
        &mut self,
        drawable_id: i32,
        client_w: f64,
        client_h: f64,
        center_x: f64,
        center_y: f64,
        touch_w: f64,
        touch_h: f64,
    ) -> bool {
        self.inner.drawable_touching(
            drawable_id,
            client_w,
            client_h,
            center_x,
            center_y,
            touch_w,
            touch_h,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pick(
        &mut self,
        client_w: f64,
        client_h: f64,
        center_x: f64,
        center_y: f64,
        touch_w: f64,
        touch_h: f64,
        candidates: &[i32],
        use_candidates: bool,
    ) -> i32 {
        let opt = use_candidates.then_some(candidates);
        self.inner.pick(
            client_w,
            client_h,
            center_x,
            center_y,
            touch_w,
            touch_h,
            opt,
        )
    }

    pub fn sample_stage_color(&mut self, scratch_x: f64, scratch_y: f64) -> Box<[u8]> {
        let c = self.inner.sample_stage_color(scratch_x, scratch_y);
        Box::new(c)
    }

    pub fn render_to_rgba8(&mut self, width: u32, height: u32) -> Vec<u8> {
        self.inner.render_to_rgba8(width, height)
    }

    pub fn is_dirty(&self) -> bool {
        self.inner.dirty
    }
}
