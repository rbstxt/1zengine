// Thin platform trait boundary for pixel-producing operations (SVG, Text, Image).
//
// - Web (`wasm32-unknown-unknown`): delegates SVG (`<img>` + `createImageBitmap`),
//   Text (Canvas2D), and Image decoding (`createImageBitmap`) to the browser and passes
//   RGBA8 / `wgpu::Texture` buffers into `rw-stage-render`.
// - Native: implements these traits with `resvg` + `tiny-skia`, `rustybuzz` + `tiny-skia`
//   (Stage 3), and `image` / `libjpeg-turbo`.
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

/// Decoded or rasterized RGBA8 pixel buffer returned across the platform boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RasterizedImage {
    pub width: u32,
    pub height: u32,
    /// Top-down RGBA8 bytes (`width * height * 4`).
    pub rgba8: Vec<u8>,
    /// `true` if RGB channels are already premultiplied by alpha.
    pub premultiplied: bool,
}

/// Natural dimensions and `viewBox` origin extracted from an SVG document
/// (`scratch-render src/SVGSkin.js:205, 233-234`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgMetadata {
    /// Natural `[width, height]` in Scratch units (`SVGSkin.js:211-212`).
    pub size: [f64; 2],
    /// `viewBox` origin `[x, y]` subtracted from `rotationCenter` (`SVGSkin.js:233-234`).
    pub viewbox_origin: [f64; 2],
}

/// Speech bubble variant (`scratch-render src/TextBubbleSkin.js`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum TextBubbleKind {
    Say,
    Think,
}

/// Platform trait for SVG parsing and scale-aware rasterization.
///
/// - Native: `NativeSvgRasterizer` (`resvg` + `tiny-skia`).
/// - Web: browser `<img>` / `OffscreenCanvas` / `createImageBitmap`.
pub trait SvgRasterizer {
    /// Inspect an SVG document for natural size and `viewBox` offset.
    fn parse_metadata(&self, svg_bytes: &[u8]) -> Result<SvgMetadata, String>;

    /// Rasterize the SVG document at `scale` (clamped so dimensions stay within
    /// `max_texture_dimension`), returning premultiplied RGBA8 pixels.
    fn rasterize(
        &self,
        svg_bytes: &[u8],
        scale: f32,
        max_texture_dimension: u32,
    ) -> Result<RasterizedImage, String>;
}

/// Platform trait for speech/think bubble and text rasterization.
///
/// - Native: `rustybuzz` + `tiny-skia` (Stage 3).
/// - Web: Canvas2D text measurement & rendering.
pub trait TextRasterizer {
    /// Rasterize a Scratch `say` or `think` bubble at `scale`.
    ///
    /// The returned image must be `ceil(size * scale)` pixels on each axis, where `size` is
    /// [`TextRasterizer::text_bubble_size`] (`scratch-render src/TextBubbleSkin.js:179-180`).
    fn rasterize_text_bubble(
        &self,
        kind: TextBubbleKind,
        text: &str,
        points_left: bool,
        scale: f32,
    ) -> Result<RasterizedImage, String>;

    /// Logical size of the bubble in Scratch units after wrapping (`TextBubbleSkin._size`,
    /// `scratch-render src/TextBubbleSkin.js:144-168`).
    ///
    /// The skin keeps this exact float size for its geometry; the texture resolution follows the
    /// drawn scale instead (`TextBubbleSkin.getTexture`), so the size must not be derived from a
    /// rasterized pixel count.
    fn text_bubble_size(&self, text: &str) -> Result<[f64; 2], String>;
}

/// Platform trait for encoded bitmap image decoding (PNG, JPEG, WebP, etc.).
///
/// - Native: `image` / `libjpeg-turbo`.
/// - Web: `createImageBitmap` / `HTMLImageElement`.
pub trait ImageDecoder {
    /// Decode compressed image bytes into an RGBA8 `RasterizedImage`.
    fn decode(&self, encoded_bytes: &[u8]) -> Result<RasterizedImage, String>;
}

/// Extract `viewBox="x y w h"` values `(x, y, w, h)` from SVG markup.
/// Used on both native and `wasm32` to match `SVGSkin.js:205, 233-234`.
pub fn parse_svg_viewbox(svg_bytes: &[u8]) -> Option<[f64; 4]> {
    let text = std::str::from_utf8(svg_bytes).ok()?;
    let idx = text.find("viewBox")?;
    let after = &text[idx + "viewBox".len()..];
    let eq = after.find('=')?;
    let rest = after[eq + 1..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let end = rest[1..].find(quote)?;
    let vals: Vec<f64> = rest[1..1 + end]
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f64>().ok())
        .collect();
    if vals.len() >= 4 {
        Some([vals[0], vals[1], vals[2], vals[3]])
    } else {
        None
    }
}

/// Native `SvgRasterizer` implementation backed by `resvg` + `tiny-skia`.
/// Compiled only on non-`wasm32` targets so `wasm32-unknown-unknown` stays zero-native-dep.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeSvgRasterizer;

#[cfg(not(target_arch = "wasm32"))]
impl SvgRasterizer for NativeSvgRasterizer {
    fn parse_metadata(&self, svg_bytes: &[u8]) -> Result<SvgMetadata, String> {
        let usvg_opts = crate::svg::svg_options();
        let tree = resvg::usvg::Tree::from_data(svg_bytes, &usvg_opts)
            .map_err(|e| format!("failed to parse SVG: {e}"))?;
        let s = tree.size();
        let vb = parse_svg_viewbox(svg_bytes);
        let origin = vb.map(|v| [v[0], v[1]]).unwrap_or([0.0, 0.0]);
        Ok(SvgMetadata {
            size: [s.width() as f64, s.height() as f64],
            viewbox_origin: origin,
        })
    }

    fn rasterize(
        &self,
        svg_bytes: &[u8],
        scale: f32,
        max_texture_dimension: u32,
    ) -> Result<RasterizedImage, String> {
        let usvg_opts = crate::svg::svg_options();
        let tree = resvg::usvg::Tree::from_data(svg_bytes, &usvg_opts)
            .map_err(|e| format!("failed to parse SVG: {e}"))?;
        let natural = tree.size();
        let nw = natural.width();
        let nh = natural.height();
        if nw <= 0.0 || nh <= 0.0 {
            return Ok(RasterizedImage {
                width: 1,
                height: 1,
                rgba8: vec![0, 0, 0, 0],
                premultiplied: true,
            });
        }
        let max_dim = max_texture_dimension.max(1) as f32;
        let clamped_scale = scale.max(1e-3).min(max_dim / nw.max(nh));
        let w = (nw * clamped_scale).round().max(1.0) as u32;
        let h = (nh * clamped_scale).round().max(1.0) as u32;
        let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
            .ok_or_else(|| format!("failed to allocate {w}x{h} tiny-skia Pixmap"))?;
        let sx = w as f32 / nw;
        let sy = h as f32 / nh;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(sx, sy),
            &mut pixmap.as_mut(),
        );
        Ok(RasterizedImage {
            width: w,
            height: h,
            rgba8: pixmap.take(),
            premultiplied: true,
        })
    }
}
