// Skin types: Silhouette, BitmapSkin, PenSkin, SvgSkin.
// Dual-target: native uses `resvg` + `tiny-skia` via `platform::NativeSvgRasterizer`,
// while `wasm32-unknown-unknown` accepts RGBA8 / premultiplied buffers or custom
// `platform::SvgRasterizer` implementations with zero native-only dependencies.
//
// Reference:
// - scratch-render src/Skin.js:1-246
// - scratch-render src/Silhouette.js:1-280
// - scratch-render src/BitmapSkin.js:1-116
// - scratch-render src/PenSkin.js:1-565
// - scratch-render src/SVGSkin.js:1-246
// - scratch-render src/shaders/sprite.vert:30-75
// - scratch-render src/shaders/sprite.frag:226-244
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::effects::effect_mask;
use crate::math::clamp_u8_round;
#[cfg(not(target_arch = "wasm32"))]
use crate::platform::NativeSvgRasterizer;
use crate::platform::{RasterizedImage, SvgRasterizer, TextBubbleKind, TextRasterizer};

/// Unique identifier for a skin (`scratch-render src/Skin.js:18`).
pub type SkinId = i32;

/// Sentinel ID for "none" / disposed (`scratch-render src/RenderConstants.js:12`).
pub const ID_NONE: i32 = -1;

/// Default pen attributes (`scratch-render src/PenSkin.js:22-25`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenAttributes {
    /// Pen color as straight `[r, g, b, a]` in `0.0..=1.0` (`PenSkin.js:23`).
    pub color4f: [f32; 4],
    /// Pen diameter in Scratch stage pixels (`PenSkin.js:24`).
    pub diameter: f32,
}

impl Default for PenAttributes {
    fn default() -> Self {
        // scratch-render src/PenSkin.js:22-25
        Self {
            color4f: [0.0, 0.0, 1.0, 1.0],
            diameter: 1.0,
        }
    }
}

/// A queued pen line segment for GPU instanced rendering (`scratch-render src/PenSkin.js:378-403`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PenLineInstance {
    /// Premultiplied RGBA color (`PenSkin.js:380-386`).
    pub line_color: [f32; 4],
    /// `[line_thickness, line_length]` (`PenSkin.js:389-393`).
    pub thickness_and_length: [f32; 2],
    /// `[x0, y0, dx, dy]` in pen-buffer coordinates (`+y` = up in wgpu render target).
    pub pen_points: [f32; 4],
}

/// CPU silhouette representation of a skin's pixels for touching and color queries.
/// Exact port of `scratch-render src/Silhouette.js:1-280`.
#[derive(Clone, Debug, Default)]
pub struct Silhouette {
    width: u32,
    height: u32,
    /// Top-down RGBA8 pixel buffer (row 0 = top, UV `v = 0`).
    color_data: Vec<u8>,
    /// Whether `color_data` is already premultiplied by alpha (`Silhouette.js:129, 155`).
    is_premultiplied: bool,
}

impl Silhouette {
    /// Create an empty silhouette.
    pub fn new() -> Self {
        Self::default()
    }

    /// Update silhouette pixel buffer (`scratch-render src/Silhouette.js:132-165`).
    pub fn update(&mut self, width: u32, height: u32, data: Vec<u8>, is_premultiplied: bool) {
        if width == 0 || height == 0 {
            return;
        }
        debug_assert_eq!(data.len(), (width as usize) * (height as usize) * 4);
        self.width = width;
        self.height = height;
        self.color_data = data;
        self.is_premultiplied = is_premultiplied;
    }

    /// Reset to a 1x1 fully transparent pixel (`scratch-render src/Skin.js:193, 214`).
    pub fn set_empty(&mut self) {
        self.width = 1;
        self.height = 1;
        self.color_data = vec![0, 0, 0, 0];
        self.is_premultiplied = false;
    }

    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub fn data(&self) -> &[u8] {
        &self.color_data
    }

    #[inline]
    pub fn is_premultiplied(&self) -> bool {
        self.is_premultiplied
    }

    /// Return premultiplied RGBA8 texture bytes suitable for GPU upload (`UNPACK_PREMULTIPLY_ALPHA_WEBGL`).
    pub fn to_premultiplied_rgba8(&self) -> Vec<u8> {
        if self.is_premultiplied {
            return self.color_data.clone();
        }
        let mut out = vec![0u8; self.color_data.len()];
        for (src, dst) in self
            .color_data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = src[3] as f64 / 255.0;
            dst[0] = clamp_u8_round(src[0] as f64 * a);
            dst[1] = clamp_u8_round(src[1] as f64 * a);
            dst[2] = clamp_u8_round(src[2] as f64 * a);
            dst[3] = src[3];
        }
        out
    }

    /// Alpha at integer texel `(x, y)`, or `0` if outside bounds (`Silhouette.js:27-33`).
    #[inline]
    fn get_alpha(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return 0;
        }
        let idx = (((y as usize) * (self.width as usize)) + (x as usize)) * 4 + 3;
        self.color_data.get(idx).copied().unwrap_or(0)
    }

    /// Premultiplied RGBA8 at clamped integer texel `(x, y)` (`Silhouette.js:54-94`).
    #[inline]
    fn get_color_4b(&self, x: i32, y: i32) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return [0, 0, 0, 0];
        }
        // Clamp to edge, matching GL_CLAMP_TO_EDGE (Silhouette.js:57-58, 85-86)
        let cx = x.clamp(0, (self.width as i32) - 1) as usize;
        let cy = y.clamp(0, (self.height as i32) - 1) as usize;
        let offset = (cy * (self.width as usize) + cx) * 4;
        if self.is_premultiplied {
            [
                self.color_data[offset],
                self.color_data[offset + 1],
                self.color_data[offset + 2],
                self.color_data[offset + 3],
            ]
        } else {
            let alpha = self.color_data[offset + 3] as f64 / 255.0;
            [
                clamp_u8_round(self.color_data[offset] as f64 * alpha),
                clamp_u8_round(self.color_data[offset + 1] as f64 * alpha),
                clamp_u8_round(self.color_data[offset + 2] as f64 * alpha),
                self.color_data[offset + 3],
            ]
        }
    }

    /// Nearest-neighbor premultiplied RGBA8 color sample at normalized UV `[u, v]` using the
    /// silhouette's own sampling convention (`scratch-render src/Silhouette.js:196-203`).
    ///
    /// This is the *query* convention (touching / color-picking). For rendering use
    /// [`Silhouette::texel_nearest`] / [`Silhouette::texel_linear`], which follow the GL/wgpu
    /// sampler convention the shaders actually see.
    pub fn color_at_nearest(&self, uv: [f64; 2]) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return [0, 0, 0, 0];
        }
        let x = (uv[0] * (self.width.saturating_sub(1) as f64)).floor() as i32;
        let y = (uv[1] * (self.height.saturating_sub(1) as f64)).floor() as i32;
        self.get_color_4b(x, y)
    }

    /// Bilinear premultiplied RGBA8 color sample at normalized UV `[u, v]`
    /// (`scratch-render src/Silhouette.js:212-235`).
    pub fn color_at_linear(&self, uv: [f64; 2]) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return [0, 0, 0, 0];
        }
        let x = uv[0] * (self.width.saturating_sub(1) as f64);
        let y = uv[1] * (self.height.saturating_sub(1) as f64);

        let x_floor = x.floor();
        let y_floor = y.floor();
        let x1_d = x - x_floor;
        let y1_d = y - y_floor;
        let x0_d = 1.0 - x1_d;
        let y0_d = 1.0 - y1_d;

        let xi = x_floor as i32;
        let yi = y_floor as i32;

        let x0y0 = self.get_color_4b(xi, yi);
        let x1y0 = self.get_color_4b(xi + 1, yi);
        let x0y1 = self.get_color_4b(xi, yi + 1);
        let x1y1 = self.get_color_4b(xi + 1, yi + 1);

        let mut dst = [0u8; 4];
        for c in 0..4 {
            let v = (x0y0[c] as f64 * x0_d * y0_d)
                + (x0y1[c] as f64 * x0_d * y1_d)
                + (x1y0[c] as f64 * x1_d * y0_d)
                + (x1y1[c] as f64 * x1_d * y1_d);
            dst[c] = clamp_u8_round(v);
        }
        dst
    }

    /// Premultiplied RGBA8 sample for `gl.NEAREST` / `wgpu` nearest filtering at normalized UV
    /// `[u, v]`: texel `floor(u * width)`, clamped to the edge.
    ///
    /// The shaders sample `u_skin` with these filters (`scratch-render src/RenderWebGL.js:2184`
    /// chooses `gl.NEAREST` vs `gl.LINEAR`), and a normalized coordinate `u` covers texel
    /// `floor(u * width)` — not `floor(u * (width - 1))`, which is the `Silhouette` query
    /// convention and shifts geometry by up to a whole texel.
    pub fn texel_nearest(&self, uv: [f64; 2]) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return [0, 0, 0, 0];
        }
        let x = (uv[0] * self.width as f64).floor() as i32;
        let y = (uv[1] * self.height as f64).floor() as i32;
        self.get_color_4b(x, y)
    }

    /// Premultiplied RGBA8 sample for `gl.LINEAR` / `wgpu` linear filtering at normalized UV
    /// `[u, v]`: texel space position `u * width - 0.5`, bilinear between the two nearest
    /// texels, clamped to the edge.
    pub fn texel_linear(&self, uv: [f64; 2]) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return [0, 0, 0, 0];
        }
        let x = uv[0] * self.width as f64 - 0.5;
        let y = uv[1] * self.height as f64 - 0.5;

        let x_floor = x.floor();
        let y_floor = y.floor();
        let x1_d = x - x_floor;
        let y1_d = y - y_floor;
        let x0_d = 1.0 - x1_d;
        let y0_d = 1.0 - y1_d;

        let xi = x_floor as i32;
        let yi = y_floor as i32;

        let x0y0 = self.get_color_4b(xi, yi);
        let x1y0 = self.get_color_4b(xi + 1, yi);
        let x0y1 = self.get_color_4b(xi, yi + 1);
        let x1y1 = self.get_color_4b(xi + 1, yi + 1);

        let mut dst = [0u8; 4];
        for c in 0..4 {
            let v = (x0y0[c] as f64 * x0_d * y0_d)
                + (x0y1[c] as f64 * x0_d * y1_d)
                + (x1y0[c] as f64 * x1_d * y0_d)
                + (x1y1[c] as f64 * x1_d * y1_d);
            dst[c] = clamp_u8_round(v);
        }
        dst
    }

    /// Test if nearest pixel has non-zero alpha (`scratch-render src/Silhouette.js:242-249`).
    pub fn is_touching_nearest(&self, uv: [f64; 2]) -> bool {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return false;
        }
        let x = (uv[0] * (self.width.saturating_sub(1) as f64)).floor() as i32;
        let y = (uv[1] * (self.height.saturating_sub(1) as f64)).floor() as i32;
        self.get_alpha(x, y) > 0
    }

    /// Test if any of the 4 bilinear neighbor pixels has non-zero alpha
    /// (`scratch-render src/Silhouette.js:257-265`).
    pub fn is_touching_linear(&self, uv: [f64; 2]) -> bool {
        if self.width == 0 || self.height == 0 || self.color_data.is_empty() {
            return false;
        }
        let x = (uv[0] * (self.width.saturating_sub(1) as f64)).floor() as i32;
        let y = (uv[1] * (self.height.saturating_sub(1) as f64)).floor() as i32;
        self.get_alpha(x, y) > 0
            || self.get_alpha(x + 1, y) > 0
            || self.get_alpha(x, y + 1) > 0
            || self.get_alpha(x + 1, y + 1) > 0
    }
}

/// Bitmap costume skin with 1x/2x costume resolution support.
/// Exact port of `scratch-render src/BitmapSkin.js:5-116`.
#[derive(Clone, Debug)]
pub struct BitmapSkin {
    id: SkinId,
    /// Costume resolution divider (`1` or `2`; default `2` when 0 passed, `BitmapSkin.js:86`).
    costume_resolution: f64,
    texture_size: [u32; 2],
    rotation_center: [f64; 2],
    silhouette: Silhouette,
    /// Exact logical size in Scratch units when it is not `texture_size / costume_resolution`.
    ///
    /// Text bubbles keep their float `_size` (`TextBubbleSkin.js:159-167`) while their texture
    /// resolution follows the drawn scale, so the pixel count must not quantise the geometry.
    logical_size: Option<[f64; 2]>,
    /// Text bubble rasterization state, when this skin is a say/think bubble.
    text_bubble: Option<TextBubbleRedraw>,
    /// Incremented on every pixel update so GPU texture caches know to re-upload.
    revision: u64,
    pub private: bool,
}

/// `TextBubbleSkin.getTexture` re-rasterizes the bubble whenever the drawn scale changes
/// (`scratch-render src/TextBubbleSkin.js:265-292`), so the texture has roughly one texel per
/// screen pixel instead of a fixed density. The bubble's text is kept here for that redraw.
#[derive(Clone)]
pub struct TextBubbleRedraw {
    kind: TextBubbleKind,
    text: String,
    points_left: bool,
    /// Platform rasterizer that produced (and can reproduce) the bubble pixels.
    rasterizer: Arc<dyn TextRasterizer + Send + Sync>,
    /// Scale the current texture was rasterized at (`TextBubbleSkin._renderedScale`).
    rendered_scale: f64,
}

impl std::fmt::Debug for TextBubbleRedraw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextBubbleRedraw")
            .field("kind", &self.kind)
            .field("text", &self.text)
            .field("points_left", &self.points_left)
            .field("rendered_scale", &self.rendered_scale)
            .finish_non_exhaustive()
    }
}

/// `TextBubbleSkin.getTexture`: `Math.min(MAX_SCALE, Math.max(|scale[0]|, |scale[1]|) / 100)`
/// (`scratch-render src/TextBubbleSkin.js:26, 265-268`).
fn text_bubble_scale(scale: [f64; 2]) -> f64 {
    /// `MAX_SCALE` (`TextBubbleSkin.js:26`).
    const MAX_SCALE: f64 = 10.0;
    let scale_max = scale[0].abs().max(scale[1].abs());
    (scale_max / 100.0).clamp(1e-3, MAX_SCALE)
}

impl BitmapSkin {
    pub fn new(id: SkinId) -> Self {
        let mut silhouette = Silhouette::new();
        silhouette.set_empty();
        Self {
            id,
            costume_resolution: 1.0,
            texture_size: [0, 0],
            rotation_center: [0.0, 0.0],
            silhouette,
            logical_size: None,
            text_bubble: None,
            revision: 0,
            private: false,
        }
    }

    /// Update bitmap RGBA8 pixels (`scratch-render src/BitmapSkin.js:57-94`).
    ///
    /// - `rgba8` is straight-alpha RGBA8 of length `width * height * 4`.
    /// - `costume_resolution`: `None` or `Some(0)` defaults to `2` matching `BitmapSkin.js:86`
    ///   (`costumeResolution || 2`).
    /// - `rotation_center`: optional `[cx, cy]` in native costume units; defaults to `[w/2, h/2]`.
    pub fn set_bitmap(
        &mut self,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        costume_resolution: Option<u32>,
        rotation_center: Option<[f64; 2]>,
    ) {
        self.set_bitmap_with_alpha_mode(
            width,
            height,
            rgba8,
            false,
            costume_resolution,
            rotation_center,
        );
    }

    /// Update bitmap pixels with explicit straight or premultiplied alpha flag
    /// (convenient for browser `ImageBitmap` / `RasterizedImage` uploads on `wasm32`).
    pub fn set_bitmap_with_alpha_mode(
        &mut self,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        is_premultiplied: bool,
        costume_resolution: Option<u32>,
        rotation_center: Option<[f64; 2]>,
    ) {
        if width == 0 || height == 0 || rgba8.len() < (width as usize * height as usize * 4) {
            self.texture_size = [0, 0];
            self.rotation_center = [0.0, 0.0];
            self.silhouette.set_empty();
            self.revision = self.revision.wrapping_add(1);
            return;
        }

        // BitmapSkin.js:86: this._costumeResolution = costumeResolution || 2;
        let res = match costume_resolution {
            Some(r) if r > 0 => r as f64,
            _ => 2.0,
        };
        self.costume_resolution = res;
        self.texture_size = [width, height];
        self.silhouette
            .update(width, height, rgba8, is_premultiplied);

        let rc = rotation_center.unwrap_or_else(|| self.calculate_rotation_center());
        self.rotation_center = rc;
        self.revision = self.revision.wrapping_add(1);
    }

    #[inline]
    pub fn id(&self) -> SkinId {
        self.id
    }

    /// Native size in Scratch units (`BitmapSkin.js:36-38`).
    #[inline]
    pub fn size(&self) -> [f64; 2] {
        if let Some(size) = self.logical_size {
            return size;
        }
        [
            self.texture_size[0] as f64 / self.costume_resolution,
            self.texture_size[1] as f64 / self.costume_resolution,
        ]
    }

    /// Turn this bitmap skin into a say/think bubble that re-rasterizes at the drawn scale.
    ///
    /// `size` is `TextBubbleSkin.get size()` in Scratch units and stays exact: the texture is
    /// `ceil(size * scale)` pixels (`TextBubbleSkin.js:179-180`) while the drawable keeps the
    /// float geometry. `rendered_scale` is the density of the pixels passed to `set_bitmap`.
    pub fn set_text_bubble(
        &mut self,
        kind: TextBubbleKind,
        text: String,
        points_left: bool,
        size: [f64; 2],
        rendered_scale: f64,
        rasterizer: Arc<dyn TextRasterizer + Send + Sync>,
    ) {
        self.logical_size = Some(size);
        self.text_bubble = Some(TextBubbleRedraw {
            kind,
            text,
            points_left,
            rasterizer,
            rendered_scale,
        });
    }

    /// Re-rasterize the bubble when the drawn scale changed (`TextBubbleSkin.getTexture`).
    ///
    /// Called from the draw paths with the framebuffer-space drawable scale, which is the same
    /// value `RenderWebGL` passes to `skin.getTexture` (`RenderWebGL.js:2137-2150`).
    pub fn ensure_text_scale(&mut self, scale: [f64; 2]) {
        let Some(bubble) = self.text_bubble.as_ref() else {
            return;
        };
        let requested_scale = text_bubble_scale(scale);
        if (requested_scale - bubble.rendered_scale).abs() < 1e-9 {
            return;
        }
        let (kind, points_left, text, rasterizer) = (
            bubble.kind,
            bubble.points_left,
            bubble.text.clone(),
            Arc::clone(&bubble.rasterizer),
        );
        let Ok(image) =
            rasterizer.rasterize_text_bubble(kind, &text, points_left, requested_scale as f32)
        else {
            return;
        };
        if let Some(bubble) = self.text_bubble.as_mut() {
            bubble.rendered_scale = requested_scale;
        }
        self.apply_texture(image.width, image.height, image.rgba8, image.premultiplied);
    }

    /// Replace the texture pixels, keeping the logical size and rotation center.
    fn apply_texture(&mut self, width: u32, height: u32, rgba8: Vec<u8>, is_premultiplied: bool) {
        if width == 0 || height == 0 || rgba8.len() < (width as usize * height as usize * 4) {
            return;
        }
        self.texture_size = [width, height];
        self.silhouette
            .update(width, height, rgba8, is_premultiplied);
        self.revision = self.revision.wrapping_add(1);
    }

    #[inline]
    pub fn texture_size(&self) -> [u32; 2] {
        self.texture_size
    }

    #[inline]
    pub fn costume_resolution(&self) -> f64 {
        self.costume_resolution
    }

    #[inline]
    pub fn rotation_center(&self) -> [f64; 2] {
        self.rotation_center
    }

    #[inline]
    pub fn calculate_rotation_center(&self) -> [f64; 2] {
        let s = self.size();
        [s[0] / 2.0, s[1] / 2.0]
    }

    #[inline]
    pub fn silhouette(&self) -> &Silhouette {
        &self.silhouette
    }

    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// `BitmapSkin` inherits `Skin.useNearest` -> always `true` (`Skin.js:100-102`).
    #[inline]
    pub fn use_nearest(&self) -> bool {
        true
    }
}

/// Offscreen Scratch pen layer skin (`scratch-render src/PenSkin.js:31-565`).
///
/// Maintains a premultiplied RGBA8 backing buffer (always exact CPU parity for touching queries
/// and headless tests) and tracks pending line instances & revisions for GPU sync.
#[derive(Clone, Debug)]
pub struct PenSkin {
    id: SkinId,
    /// Native stage size `[width, height]` in Scratch units (`PenSkin.js:76, 174`).
    native_size: [u32; 2],
    /// Actual backing buffer size `[width, height]` = `native_size * render_quality`.
    buffer_size: [u32; 2],
    /// High-quality pen multiplier (`1.0` default, `PenSkin.js:73`).
    render_quality: f32,
    rotation_center: [f64; 2],
    /// Premultiplied RGBA8 pixels (top-down: row 0 = top of stage `+yTop`).
    pixels: Vec<u8>,
    silhouette: Silhouette,
    silhouette_dirty: bool,
    /// Queued line instances for GPU pass (if driving GPU pen directly).
    pending_gpu_lines: Vec<PenLineInstance>,
    revision: u64,
    pub private: bool,
}

impl PenSkin {
    pub fn new(id: SkinId, native_width: u32, native_height: u32) -> Self {
        let w = native_width.max(1);
        let h = native_height.max(1);
        let pixels = vec![0u8; (w as usize) * (h as usize) * 4];
        let mut silhouette = Silhouette::new();
        silhouette.update(w, h, pixels.clone(), true);
        Self {
            id,
            native_size: [w, h],
            buffer_size: [w, h],
            render_quality: 1.0,
            rotation_center: [w as f64 / 2.0, h as f64 / 2.0],
            pixels,
            silhouette,
            silhouette_dirty: false,
            pending_gpu_lines: Vec::new(),
            revision: 1,
            private: false,
        }
    }

    #[inline]
    pub fn id(&self) -> SkinId {
        self.id
    }

    /// Native size in Scratch units (`PenSkin.js:172-175`).
    #[inline]
    pub fn size(&self) -> [f64; 2] {
        [self.native_size[0] as f64, self.native_size[1] as f64]
    }

    #[inline]
    pub fn buffer_size(&self) -> [u32; 2] {
        self.buffer_size
    }

    #[inline]
    pub fn render_quality(&self) -> f32 {
        self.render_quality
    }

    #[inline]
    pub fn rotation_center(&self) -> [f64; 2] {
        self.rotation_center
    }

    #[inline]
    pub fn calculate_rotation_center(&self) -> [f64; 2] {
        [
            self.native_size[0] as f64 / 2.0,
            self.native_size[1] as f64 / 2.0,
        ]
    }

    /// Premultiplied RGBA8 backing buffer (top-down).
    #[inline]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Mutable access to premultiplied RGBA8 backing buffer (used by CPU `pen_stamp`).
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        self.silhouette_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        &mut self.pixels
    }

    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Pending GPU line instances since last drain.
    pub fn drain_gpu_lines(&mut self) -> Vec<PenLineInstance> {
        std::mem::take(&mut self.pending_gpu_lines)
    }

    /// Nearest-neighbor when scaling up (`max(sx, sy) >= 100`), linear when scaling down
    /// (`scratch-render src/PenSkin.js:177-181`).
    #[inline]
    pub fn use_nearest(&self, scale: [f64; 2]) -> bool {
        scale[0].max(scale[1]) >= 100.0
    }

    /// Clear the pen layer to transparent black (`scratch-render src/PenSkin.js:195-204`).
    pub fn clear(&mut self) {
        self.pixels.fill(0);
        self.pending_gpu_lines.clear();
        self.silhouette_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Draw a single rounded pen dot (`scratch-render src/PenSkin.js:212-214`).
    pub fn draw_point(&mut self, attrs: PenAttributes, x: f64, y: f64) {
        self.draw_line(attrs, x, y, x, y);
    }

    /// Draw an antialiased line segment with rounded caps in Scratch stage coordinates
    /// (`+y` = up, `(0, 0)` = center of stage).
    ///
    /// Exact port of `PenSkin.drawLine` / `_drawLineOnBuffer` (`PenSkin.js:224-237, 347-404`)
    /// and `DRAW_MODE_line` shader (`sprite.vert:30-75`, `sprite.frag:226-244`).
    pub fn draw_line(&mut self, attrs: PenAttributes, x0: f64, y0: f64, x1: f64, y1: f64) {
        // Scratch 2.0 pixel-alignment offset for diameters 1 and 3 (PenSkin.js:227-228)
        let diameter = if attrs.diameter > 0.0 {
            attrs.diameter as f64
        } else {
            1.0
        };
        let offset = if diameter == 1.0 || diameter == 3.0 {
            0.5
        } else {
            0.0
        };

        let q = self.render_quality as f64;
        // PenSkin.js:232-233, 361-364
        let sx0 = (x0 + offset) * q;
        let sy0 = (y0 + offset) * q;
        let sx1 = (x1 + offset) * q;
        let sy1 = (y1 + offset) * q;

        // PenSkin.js:371-376
        let dx = sx1 - sx0;
        let dy = sy1 - sy0;
        let line_length = (dx * dx + dy * dy).sqrt();
        let line_thickness = diameter * q;

        // Premultiplied pen color (PenSkin.js:380-386)
        let alpha = attrs.color4f[3].clamp(0.0, 1.0);
        let premul = [
            attrs.color4f[0].clamp(0.0, 1.0) * alpha,
            attrs.color4f[1].clamp(0.0, 1.0) * alpha,
            attrs.color4f[2].clamp(0.0, 1.0) * alpha,
            alpha,
        ];

        // Queue GPU instance (+y is up in wgpu render target)
        self.pending_gpu_lines.push(PenLineInstance {
            line_color: premul,
            thickness_and_length: [line_thickness as f32, line_length as f32],
            pen_points: [sx0 as f32, sy0 as f32, dx as f32, dy as f32],
        });

        // Software rasterization matching sprite.vert:38 & sprite.frag:232-243
        let w = self.buffer_size[0] as i32;
        let h = self.buffer_size[1] as i32;
        let half_w = w as f64 * 0.5;
        let half_h = h as f64 * 0.5;

        // Expanded radius (sprite.vert:38)
        let expanded_radius = (line_thickness * 0.5) + std::f64::consts::SQRT_2;

        // Compute pixel bounding box in top-down buffer coordinates (py = 0 is +half_h)
        let min_sx = sx0.min(sx1) - expanded_radius;
        let max_sx = sx0.max(sx1) + expanded_radius;
        let min_sy = sy0.min(sy1) - expanded_radius;
        let max_sy = sy0.max(sy1) + expanded_radius;

        let px_min = ((min_sx + half_w).floor() as i32).clamp(0, w - 1);
        let px_max = ((max_sx + half_w).ceil() as i32).clamp(0, w - 1);
        let py_min = ((half_h - max_sy).floor() as i32).clamp(0, h - 1);
        let py_max = ((half_h - min_sy).ceil() as i32).clamp(0, h - 1);

        // Direction unit vector (sprite.vert:57-62)
        const EPSILON: f64 = 1e-3;
        let (dir_x, dir_y) = if dx.abs() < EPSILON && dy.abs() < EPSILON {
            (1.0, 0.0)
        } else {
            let denom = line_length.max(EPSILON);
            (dx / denom, dy / denom)
        };

        let half_thickness_minus_one = (line_thickness - 1.0) * 0.5;

        for py in py_min..=py_max {
            let sy = half_h - (py as f64 + 0.5);
            let rel_y = sy - sy0;
            for px in px_min..=px_max {
                let sx = (px as f64 + 0.5) - half_w;
                let rel_x = sx - sx0;

                // Local coordinates along & perpendicular to line (sprite.vert:42-44)
                let along = rel_x * dir_x + rel_y * dir_y;
                let perp = -rel_x * dir_y + rel_y * dir_x;

                // Exact SDF from sprite.frag:232-243
                let clamped_along = along.clamp(0.0, line_length);
                let d_along = along - clamped_along;
                let dist = (d_along * d_along + perp * perp).sqrt();
                let line = dist - half_thickness_minus_one;
                let cov = (1.0 - line).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }

                // Premultiplied source-over blend: GL_ONE, GL_ONE_MINUS_SRC_ALPHA
                // (RenderWebGL.js:285, sprite.frag:243)
                let sr = premul[0] as f64 * cov;
                let sg = premul[1] as f64 * cov;
                let sb = premul[2] as f64 * cov;
                let sa = premul[3] as f64 * cov;
                let inv_sa = 1.0 - sa;

                let idx = ((py as usize) * (w as usize) + (px as usize)) * 4;
                let dr = self.pixels[idx] as f64 / 255.0;
                let dg = self.pixels[idx + 1] as f64 / 255.0;
                let db = self.pixels[idx + 2] as f64 / 255.0;
                let da = self.pixels[idx + 3] as f64 / 255.0;

                self.pixels[idx] = clamp_u8_round((sr + dr * inv_sa) * 255.0);
                self.pixels[idx + 1] = clamp_u8_round((sg + dg * inv_sa) * 255.0);
                self.pixels[idx + 2] = clamp_u8_round((sb + db * inv_sa) * 255.0);
                self.pixels[idx + 3] = clamp_u8_round((sa + da * inv_sa) * 255.0);
            }
        }

        self.silhouette_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Resize pen layer when stage native size changes, preserving existing content via nearest sampling
    /// (`scratch-render src/PenSkin.js:460-531`).
    pub fn on_native_size_changed(&mut self, new_width: u32, new_height: u32) {
        self.native_size = [new_width.max(1), new_height.max(1)];
        self.rotation_center = [
            self.native_size[0] as f64 / 2.0,
            self.native_size[1] as f64 / 2.0,
        ];
        let bw = ((self.native_size[0] as f32) * self.render_quality)
            .round()
            .max(1.0) as u32;
        let bh = ((self.native_size[1] as f32) * self.render_quality)
            .round()
            .max(1.0) as u32;
        self.resize_buffer(bw, bh);
    }

    /// Set high-quality pen multiplier (`scratch-render src/PenSkin.js:534-540`).
    pub fn set_render_quality(&mut self, quality: f32) {
        let q = quality.max(0.25);
        if (self.render_quality - q).abs() < f32::EPSILON {
            return;
        }
        self.render_quality = q;
        let bw = ((self.native_size[0] as f32) * q).round().max(1.0) as u32;
        let bh = ((self.native_size[1] as f32) * q).round().max(1.0) as u32;
        self.resize_buffer(bw, bh);
    }

    fn resize_buffer(&mut self, new_w: u32, new_h: u32) {
        if self.buffer_size == [new_w, new_h] {
            return;
        }
        let [old_w, old_h] = self.buffer_size;
        let mut next = vec![0u8; (new_w as usize) * (new_h as usize) * 4];
        // Nearest-neighbor copy matching PenSkin._drawPenTexture (PenSkin.js:329-332)
        for y in 0..new_h {
            let src_y = ((y as u64 * old_h as u64) / new_h as u64).min((old_h - 1) as u64) as usize;
            for x in 0..new_w {
                let src_x =
                    ((x as u64 * old_w as u64) / new_w as u64).min((old_w - 1) as u64) as usize;
                let si = (src_y * old_w as usize + src_x) * 4;
                let di = (y as usize * new_w as usize + x as usize) * 4;
                next[di..di + 4].copy_from_slice(&self.pixels[si..si + 4]);
            }
        }
        self.buffer_size = [new_w, new_h];
        self.pixels = next;
        self.pending_gpu_lines.clear();
        self.silhouette_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Sync the backing pixels into the silhouette if dirty (`PenSkin.js:546-562`).
    pub fn update_silhouette(&mut self) {
        if self.silhouette_dirty {
            self.silhouette.update(
                self.buffer_size[0],
                self.buffer_size[1],
                self.pixels.clone(),
                true,
            );
            self.silhouette_dirty = false;
        }
    }

    #[inline]
    pub fn silhouette(&self) -> &Silhouette {
        &self.silhouette
    }
}

/// Configuration hook for SVG rasterization (shared across Web & Native).
#[derive(Clone, Debug)]
pub struct SvgRasterizeOptions {
    /// Maximum rasterized texture dimension in pixels (`RenderWebGL.js:301`).
    pub max_texture_dimension: u32,
}

impl Default for SvgRasterizeOptions {
    fn default() -> Self {
        Self {
            // scratch-render src/RenderWebGL.js:301
            max_texture_dimension: 2048,
        }
    }
}

/// Rasterized SVG MIP entry (premultiplied RGBA8).
#[derive(Clone, Debug)]
pub struct SvgMip {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA8 bytes.
    pub rgba8_premul: Vec<u8>,
}

/// `SVGSkin` MIP index offset: scale `1.0` lives at index `8`, `1/256` at index `0`
/// (`scratch-render src/SVGSkin.js:13`).
pub const SVG_MIP_INDEX_OFFSET: i32 = 8;

/// SVG costume skin with power-of-two MIP caching.
///
/// - On native, rasterizes on demand using `resvg` + `tiny-skia` (or any custom `SvgRasterizer`).
/// - On `wasm32`, accepts browser-rasterized RGBA8 / `ImageBitmap` buffers via
///   [`SvgSkin::set_rasterized`] / [`SvgSkin::insert_mip_image`] or a custom [`SvgRasterizer`].
///
/// Exact behavioral port of `scratch-render src/SVGSkin.js:13-246`.
#[derive(Debug)]
pub struct SvgSkin {
    id: SkinId,
    /// Natural size in Scratch units (`SVGSkin.js:66-68, 211-212`).
    size: [f64; 2],
    rotation_center: [f64; 2],
    /// Raw SVG bytes kept for on-demand MIP rasterization.
    svg_bytes: Option<Vec<u8>>,
    /// Cached parsed `usvg::Tree` on native targets for fast multi-MIP rasterization.
    #[cfg(not(target_arch = "wasm32"))]
    tree: Option<resvg::usvg::Tree>,
    /// Power-of-two scaled MIP cache keyed by `mip_level` (`INDEX_OFFSET = 8`, `SVGSkin.js:13`).
    scaled_mips: BTreeMap<usize, SvgMip>,
    largest_mip_scale: f64,
    max_texture_scale: f64,
    max_texture_dimension: u32,
    silhouette: Silhouette,
    revision: u64,
    pub private: bool,
}

impl SvgSkin {
    pub fn new(id: SkinId) -> Self {
        let mut silhouette = Silhouette::new();
        silhouette.set_empty();
        Self {
            id,
            size: [0.0, 0.0],
            rotation_center: [0.0, 0.0],
            svg_bytes: None,
            #[cfg(not(target_arch = "wasm32"))]
            tree: None,
            scaled_mips: BTreeMap::new(),
            largest_mip_scale: 0.0,
            max_texture_scale: 1.0,
            max_texture_dimension: SvgRasterizeOptions::default().max_texture_dimension,
            silhouette,
            revision: 0,
            private: false,
        }
    }

    /// Parse & prime an SVG skin using the native `resvg` + `tiny-skia` rasterizer.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_svg(
        &mut self,
        svg_bytes: &[u8],
        rotation_center: Option<[f64; 2]>,
        options: &SvgRasterizeOptions,
    ) -> Result<(), String> {
        self.set_svg_with_rasterizer(svg_bytes, rotation_center, options, &NativeSvgRasterizer)
    }

    /// Parse & prime an SVG skin using any platform [`SvgRasterizer`] (works on both native & `wasm32`).
    /// Exact port of `SVGSkin.setSVG` (`scratch-render src/SVGSkin.js:200-242`).
    pub fn set_svg_with_rasterizer(
        &mut self,
        svg_bytes: &[u8],
        rotation_center: Option<[f64; 2]>,
        options: &SvgRasterizeOptions,
        rasterizer: &dyn SvgRasterizer,
    ) -> Result<(), String> {
        let meta = rasterizer.parse_metadata(svg_bytes)?;
        let [width, height] = meta.size;
        let [vb_x, vb_y] = meta.viewbox_origin;

        self.size = [width, height];
        self.scaled_mips.clear();
        self.largest_mip_scale = 0.0;
        self.max_texture_dimension = options.max_texture_dimension;

        // `SVGSkin.createMIP` (`scratch-render src/SVGSkin.js:115-152`) rasterizes the SVG again at
        // every power-of-two MIP scale, so a costume drawn at 220 % comes from a 4x texture and is
        // minified on the fly. [`SvgSkin::ensure_mip`] does that from a parsed `usvg::Tree`, so one
        // has to exist even when the caller supplied its own [`SvgRasterizer`]: the embedded VM
        // creates every SVG costume through `createSVGSkin` ->
        // `create_svg_skin_with_rasterizer`, and without this the skin only ever had the primed 1x
        // image and drew every vector costume blurrier than TurboWarp at any size above 100 %.
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tree = resvg::usvg::Tree::from_data(svg_bytes, &crate::svg::svg_options()).ok();
        }

        if width <= 0.0 || height <= 0.0 {
            self.svg_bytes = None;
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.tree = None;
            }
            self.rotation_center = [0.0, 0.0];
            self.silhouette.set_empty();
            self.revision = self.revision.wrapping_add(1);
            return Ok(());
        }

        // SVGSkin.js:221-226
        let max_dim = width.max(height).ceil();
        let renderer_max = options.max_texture_dimension as f64;
        let mut max_scale = 1.0_f64;
        let mut test_scale = 2.0_f64;
        while max_dim * test_scale <= renderer_max {
            max_scale = test_scale;
            test_scale *= 2.0;
        }
        self.max_texture_scale = max_scale;

        // Compensate for viewBox offset (SVGSkin.js:230-234)
        let rc = rotation_center.unwrap_or_else(|| self.calculate_rotation_center());
        self.rotation_center = [rc[0] - vb_x, rc[1] - vb_y];
        self.svg_bytes = Some(svg_bytes.to_vec());

        // Prime 1x MIP + silhouette
        let img = rasterizer.rasterize(svg_bytes, 1.0, options.max_texture_dimension)?;
        self.insert_mip_image(SVG_MIP_INDEX_OFFSET as usize, 1.0, img);
        Ok(())
    }

    /// Populate this SVG skin directly from browser-rasterized pixels (Web `<img>` / `createImageBitmap`)
    /// without invoking any Rust SVG parser. Works identically on `wasm32` and native!
    pub fn set_rasterized(
        &mut self,
        natural_size: [f64; 2],
        viewbox_origin: [f64; 2],
        rotation_center: Option<[f64; 2]>,
        image: RasterizedImage,
        mip_scale: f64,
    ) {
        self.size = natural_size;
        self.scaled_mips.clear();
        self.largest_mip_scale = 0.0;
        self.svg_bytes = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tree = None;
        }

        if natural_size[0] <= 0.0 || natural_size[1] <= 0.0 {
            self.rotation_center = [0.0, 0.0];
            self.silhouette.set_empty();
            self.revision = self.revision.wrapping_add(1);
            return;
        }

        let rc = rotation_center.unwrap_or_else(|| self.calculate_rotation_center());
        self.rotation_center = [rc[0] - viewbox_origin[0], rc[1] - viewbox_origin[1]];

        let level =
            (mip_scale.max(1e-3).log2().ceil() as i32 + SVG_MIP_INDEX_OFFSET).max(0) as usize;
        self.insert_mip_image(level, mip_scale, image);
    }

    /// Insert a pre-rasterized MIP (e.g. pushed from browser `createImageBitmap` at a higher zoom scale).
    pub fn insert_mip_image(&mut self, mip_level: usize, mip_scale: f64, image: RasterizedImage) {
        let premul = if image.premultiplied {
            image.rgba8
        } else {
            let mut sil = Silhouette::new();
            sil.update(image.width, image.height, image.rgba8, false);
            sil.to_premultiplied_rgba8()
        };
        if mip_scale >= self.largest_mip_scale {
            // SVGSkin.js:146-149: silhouette tracks largest rasterized MIP
            self.silhouette
                .update(image.width, image.height, premul.clone(), true);
            self.largest_mip_scale = mip_scale;
        }
        self.scaled_mips.insert(
            mip_level,
            SvgMip {
                width: image.width,
                height: image.height,
                rgba8_premul: premul,
            },
        );
        self.revision = self.revision.wrapping_add(1);
    }

    #[inline]
    pub fn id(&self) -> SkinId {
        self.id
    }

    #[inline]
    pub fn size(&self) -> [f64; 2] {
        self.size
    }

    #[inline]
    pub fn rotation_center(&self) -> [f64; 2] {
        self.rotation_center
    }

    #[inline]
    pub fn calculate_rotation_center(&self) -> [f64; 2] {
        [self.size[0] / 2.0, self.size[1] / 2.0]
    }

    #[inline]
    pub fn silhouette(&self) -> &Silhouette {
        &self.silhouette
    }

    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Exact `SVGSkin.useNearest` rule (`scratch-render src/SVGSkin.js:70-97`).
    pub fn use_nearest(&self, scale: [f64; 2], direction: f64, enabled_effects: u32) -> bool {
        if (enabled_effects & effect_mask::SHAPE_CHANGING) != 0 {
            return false;
        }
        if direction % 90.0 != 0.0 {
            return false;
        }
        scale[0].abs() > 99.0
            && scale[0].abs() < 101.0
            && scale[1].abs() > 99.0
            && scale[1].abs() < 101.0
    }

    /// Compute the power-of-two MIP level & scale factor (`scratch-render src/SVGSkin.js:164-175`).
    pub fn mip_level_for_scale(&self, scale: [f64; 2]) -> (usize, f64) {
        let scale_max = scale[0].abs().max(scale[1].abs()).max(1e-3);
        let requested_scale = (scale_max / 100.0).min(self.max_texture_scale);
        let mip_level = (requested_scale.log2().ceil() as i32 + SVG_MIP_INDEX_OFFSET).max(0);
        let mip_scale = 2.0_f64.powi(mip_level - SVG_MIP_INDEX_OFFSET);
        (mip_level as usize, mip_scale)
    }

    /// Return (or on native, lazily rasterize) the best MIP for `scale`.
    /// On `wasm32` where MIPs are pushed asynchronously from the browser, falls back to the
    /// closest cached MIP if the exact requested level has not been uploaded yet.
    pub fn ensure_mip(&mut self, scale: [f64; 2]) -> Option<&SvgMip> {
        let (mip_level, _mip_scale) = self.mip_level_for_scale(scale);
        if !self.scaled_mips.contains_key(&mip_level) {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(tree) = self.tree.as_ref() {
                let mip_scale = _mip_scale;
                let w = (self.size[0] * mip_scale).round().max(1.0) as u32;
                let h = (self.size[1] * mip_scale).round().max(1.0) as u32;
                if let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(w, h) {
                    let sx = w as f32 / self.size[0].max(1e-6) as f32;
                    let sy = h as f32 / self.size[1].max(1e-6) as f32;
                    resvg::render(
                        tree,
                        resvg::tiny_skia::Transform::from_scale(sx, sy),
                        &mut pixmap.as_mut(),
                    );
                    let img = RasterizedImage {
                        width: w,
                        height: h,
                        rgba8: pixmap.take(),
                        premultiplied: true,
                    };
                    self.insert_mip_image(mip_level, mip_scale, img);
                }
            }
        }
        if self.scaled_mips.contains_key(&mip_level) {
            self.scaled_mips.get(&mip_level)
        } else {
            // Return nearest available MIP (preferring higher resolution, else highest cached)
            self.scaled_mips
                .range(mip_level..)
                .next()
                .or_else(|| self.scaled_mips.iter().next_back())
                .map(|(_, mip)| mip)
        }
    }

    /// Ensure MIP at `scale` using an explicit [`SvgRasterizer`] (cross-platform).
    pub fn ensure_mip_with_rasterizer(
        &mut self,
        scale: [f64; 2],
        rasterizer: &dyn SvgRasterizer,
    ) -> Option<&SvgMip> {
        let (mip_level, mip_scale) = self.mip_level_for_scale(scale);
        if !self.scaled_mips.contains_key(&mip_level)
            && let Some(bytes) = self.svg_bytes.as_deref()
            && let Ok(img) =
                rasterizer.rasterize(bytes, mip_scale as f32, self.max_texture_dimension)
        {
            self.insert_mip_image(mip_level, mip_scale, img);
        }
        self.scaled_mips.get(&mip_level)
    }

    /// Rasterize the SVG directly at an arbitrary pixel scale (native helper).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn rasterize_at_scale(&self, scale: f32) -> Option<SvgMip> {
        let tree = self.tree.as_ref()?;
        let s = scale.max(1e-3);
        let w = ((self.size[0] as f32) * s).round().max(1.0) as u32;
        let h = ((self.size[1] as f32) * s).round().max(1.0) as u32;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
        let sx = w as f32 / self.size[0].max(1e-6) as f32;
        let sy = h as f32 / self.size[1].max(1e-6) as f32;
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::from_scale(sx, sy),
            &mut pixmap.as_mut(),
        );
        Some(SvgMip {
            width: w,
            height: h,
            rgba8_premul: pixmap.take(),
        })
    }
}

/// Polymorphic skin container owned by `StageRenderer`.
#[derive(Debug)]
pub enum Skin {
    Bitmap(BitmapSkin),
    Pen(PenSkin),
    Svg(Box<SvgSkin>),
}

impl Skin {
    pub fn id(&self) -> SkinId {
        match self {
            Self::Bitmap(s) => s.id(),
            Self::Pen(s) => s.id(),
            Self::Svg(s) => s.id(),
        }
    }

    pub fn size(&self) -> [f64; 2] {
        match self {
            Self::Bitmap(s) => s.size(),
            Self::Pen(s) => s.size(),
            Self::Svg(s) => s.size(),
        }
    }

    pub fn rotation_center(&self) -> [f64; 2] {
        match self {
            Self::Bitmap(s) => s.rotation_center(),
            Self::Pen(s) => s.rotation_center(),
            Self::Svg(s) => s.rotation_center(),
        }
    }

    pub fn calculate_rotation_center(&self) -> [f64; 2] {
        match self {
            Self::Bitmap(s) => s.calculate_rotation_center(),
            Self::Pen(s) => s.calculate_rotation_center(),
            Self::Svg(s) => s.calculate_rotation_center(),
        }
    }

    pub fn is_private(&self) -> bool {
        match self {
            Self::Bitmap(s) => s.private,
            Self::Pen(s) => s.private,
            Self::Svg(s) => s.private,
        }
    }

    /// Whether this skin contains no visible pixel (fully transparent silhouette).
    ///
    /// A costume that rasterizes to nothing — a broken SVG, an `<image>` the rasterizer cannot
    /// decode, a text costume whose font is missing — is a real rendering bug that otherwise only
    /// shows up as an invisible sprite, so the verification harness asserts on this.
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Pen(_) => false,
            Self::Bitmap(s) => !s.silhouette().data().chunks_exact(4).any(|px| px[3] != 0),
            Self::Svg(s) => !s.silhouette().data().chunks_exact(4).any(|px| px[3] != 0),
        }
    }

    pub fn set_private(&mut self, private: bool) {
        match self {
            Self::Bitmap(s) => s.private = private,
            Self::Pen(s) => s.private = private,
            Self::Svg(s) => s.private = private,
        }
    }

    pub fn revision(&self) -> u64 {
        match self {
            Self::Bitmap(s) => s.revision(),
            Self::Pen(s) => s.revision(),
            Self::Svg(s) => s.revision(),
        }
    }

    pub fn use_nearest(&self, scale: [f64; 2], direction: f64, enabled_effects: u32) -> bool {
        match self {
            Self::Bitmap(s) => s.use_nearest(),
            Self::Pen(s) => s.use_nearest(scale),
            Self::Svg(s) => s.use_nearest(scale, direction, enabled_effects),
        }
    }

    pub fn update_silhouette(&mut self, scale: [f64; 2]) {
        match self {
            Self::Bitmap(_) => {}
            Self::Pen(s) => s.update_silhouette(),
            Self::Svg(s) => {
                s.ensure_mip(scale);
            }
        }
    }

    /// Let scale-aware skins (text bubbles) re-rasterize at the drawn scale.
    ///
    /// Only the draw paths call this, with framebuffer-space scales — the same value
    /// `RenderWebGL` hands to `skin.getTexture(drawableScale)` (`RenderWebGL.js:2137-2150`).
    /// Bounds and touching queries pass the drawable's own scale, which must not change a
    /// bubble's texture, so they go through [`Skin::update_silhouette`] instead.
    pub fn ensure_draw_scale(&mut self, scale: [f64; 2]) {
        if let Self::Bitmap(s) = self {
            s.ensure_text_scale(scale);
        }
    }

    pub fn silhouette(&self) -> &Silhouette {
        match self {
            Self::Bitmap(s) => s.silhouette(),
            Self::Pen(s) => s.silhouette(),
            Self::Svg(s) => s.silhouette(),
        }
    }

    /// Return `(width, height, premultiplied_rgba8)` for GPU texture upload at `scale`.
    pub fn premultiplied_texture_data(&mut self, scale: [f64; 2]) -> (u32, u32, Vec<u8>) {
        match self {
            Self::Bitmap(s) => {
                s.ensure_text_scale(scale);
                let sil = s.silhouette();
                (
                    sil.width().max(1),
                    sil.height().max(1),
                    sil.to_premultiplied_rgba8(),
                )
            }
            Self::Pen(s) => {
                let [w, h] = s.buffer_size();
                (w, h, s.pixels().to_vec())
            }
            Self::Svg(s) => {
                if let Some(mip) = s.ensure_mip(scale) {
                    (mip.width, mip.height, mip.rgba8_premul.clone())
                } else {
                    (1, 1, vec![0, 0, 0, 0])
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BitmapSkin, RasterizedImage, Silhouette, TextBubbleKind};

    /// Two transparent columns then two opaque columns, so edge clamping and texel choice are visible.
    fn half_opaque() -> Silhouette {
        let (w, h) = (4u32, 4u32);
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if x >= 2 {
                    let i = ((y * w + x) * 4) as usize;
                    data[i..i + 4].copy_from_slice(&[200, 40, 10, 255]);
                }
            }
        }
        let mut sil = Silhouette::new();
        sil.update(w, h, data, false);
        sil
    }

    #[test]
    fn texel_nearest_uses_the_sampler_convention_not_the_query_convention() {
        let sil = half_opaque();
        // Pale only a quarter in: still the transparent texel with the sampler convention.
        assert_eq!(sil.texel_nearest([0.24, 0.5])[3], 0);
        // Just past halfway: opaque. The query convention would land on texel 1 here.
        assert_eq!(sil.texel_nearest([0.5, 0.5])[3], 255);
        // The silhouette query convention deliberately differs (Silhouette.js:196-203).
        assert_eq!(sil.color_at_nearest([0.5, 0.5])[3], 0);
        assert_eq!(sil.color_at_nearest([0.75, 0.5])[3], 255);
    }

    #[test]
    fn texel_linear_interpolates_around_texel_centres_and_clamps_to_the_edge() {
        let sil = half_opaque();
        // Texel centres are at (n + 0.5) / 4, i.e. 0.125, 0.375, 0.625, 0.875. u = 0.5 lands
        // exactly between texel 1 (clear) and texel 2 (opaque), so the sample is half covered.
        let mid = sil.texel_linear([0.5, 0.5]);
        assert!((120..=136).contains(&mid[3]), "alpha was {}", mid[3]);
        // A texel centre is exact.
        assert_eq!(sil.texel_linear([0.625, 0.5]), [200, 40, 10, 255]);
        // Fully covered interior is exact.
        assert_eq!(sil.texel_linear([0.9, 0.5]), [200, 40, 10, 255]);
        // Outside [0, 1] clamps to the edge texel, matching GL_CLAMP_TO_EDGE.
        assert_eq!(sil.texel_linear([1.4, 0.5]), [200, 40, 10, 255]);
    }

    /// A rasterizer that records the scales it was asked for and returns `ceil(size * scale)`
    /// pixels, like `TextBubbleSkin._renderTextBubble`.
    #[derive(Clone)]
    struct RecordingTextRasterizer {
        size: [f64; 2],
        scales: std::sync::Arc<std::sync::Mutex<Vec<f32>>>,
    }

    impl crate::platform::TextRasterizer for RecordingTextRasterizer {
        fn rasterize_text_bubble(
            &self,
            _kind: TextBubbleKind,
            _text: &str,
            _points_left: bool,
            scale: f32,
        ) -> Result<RasterizedImage, String> {
            self.scales.lock().unwrap().push(scale);
            let width = ((self.size[0] as f32 * scale).ceil() as u32).max(1);
            let height = ((self.size[1] as f32 * scale).ceil() as u32).max(1);
            Ok(RasterizedImage {
                width,
                height,
                rgba8: vec![255; (width * height * 4) as usize],
                premultiplied: true,
            })
        }

        fn text_bubble_size(&self, _text: &str) -> Result<[f64; 2], String> {
            Ok(self.size)
        }
    }

    /// `TextBubbleSkin.getTexture` re-rasterizes only when the drawn scale changes, and the skin
    /// keeps the exact float size instead of deriving it from the pixel count.
    #[test]
    fn text_bubble_rerasterizes_at_the_drawn_scale_and_keeps_the_float_size() {
        let size = [20.4, 11.5];
        let recorder = std::sync::Arc::new(RecordingTextRasterizer {
            size,
            scales: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        });
        let handle: std::sync::Arc<dyn crate::platform::TextRasterizer + Send + Sync> =
            recorder.clone();
        let requested = || recorder.scales.lock().unwrap().clone();
        let mut skin = BitmapSkin::new(1);
        skin.set_bitmap(21, 12, vec![0; 21 * 12 * 4], Some(1), Some([0.0, 0.0]));
        skin.set_text_bubble(
            TextBubbleKind::Say,
            "hi".to_owned(),
            false,
            size,
            1.0,
            handle,
        );

        // Same scale as the initial texture: no redraw (`_renderedScale` unchanged).
        skin.ensure_text_scale([100.0, 100.0]);
        assert!(requested().is_empty());

        // A different drawn scale re-rasterizes once, at `scale / 100`.
        skin.ensure_text_scale([133.0, 133.0]);
        skin.ensure_text_scale([133.0, 133.0]);
        assert_eq!(requested(), vec![1.33]);
        assert_eq!(skin.texture_size(), [28, 16]);

        // `MAX_SCALE` caps the texture density (`TextBubbleSkin.js:26`).
        skin.ensure_text_scale([2000.0, 2000.0]);
        assert_eq!(requested(), vec![1.33, 10.0]);

        // The drawable geometry stays the wrapped bubble size, never the pixel count.
        assert_eq!(skin.size(), size);
    }

    /// A plain bitmap costume keeps `BitmapSkin.js:36-38`'s `textureSpace / resolution` size.
    #[test]
    fn bitmap_skin_size_still_comes_from_the_texture_and_resolution() {
        let mut skin = BitmapSkin::new(1);
        skin.set_bitmap(100, 50, vec![0; 100 * 50 * 4], Some(2), None);
        assert_eq!(skin.size(), [50.0, 25.0]);
        assert_eq!(skin.rotation_center(), [25.0, 12.5]);
    }
}
