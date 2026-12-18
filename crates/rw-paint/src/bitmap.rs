use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use egui::Color32;
use image::{Rgba, RgbaImage};
use kurbo::{Affine, Point, Rect};
use resvg::tiny_skia;

use crate::{
    ARTBOARD,
    vector::{Gradient, Paint},
};

pub(crate) fn decode_data_url(url: &str) -> Result<Vec<u8>, String> {
    let (prefix, data) = url.split_once(',').ok_or("Invalid costume data URL")?;
    if !prefix.starts_with("data:") || !prefix.ends_with(";base64") {
        return Err("Costume data must be base64".into());
    }
    STANDARD.decode(data).map_err(|error| error.to_string())
}

fn encode_png(image: &RgbaImage) -> Result<String, String> {
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png_bytes(image)?)
    ))
}

pub(crate) fn png_bytes(image: &RgbaImage) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    Ok(out)
}

#[derive(Clone, Debug)]
pub(crate) struct Bitmap {
    pixels: Arc<RgbaImage>,
}

impl PartialEq for Bitmap {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pixels, &other.pixels) || self.pixels.as_ref() == other.pixels.as_ref()
    }
}

impl Default for Bitmap {
    fn default() -> Self {
        Self::new(ARTBOARD)
    }
}

impl Bitmap {
    pub fn new(board: Rect) -> Self {
        Self {
            pixels: Arc::new(RgbaImage::new(board.width() as u32, board.height() as u32)),
        }
    }

    pub fn board(&self) -> Rect {
        Rect::new(
            0.0,
            0.0,
            self.pixels.width().into(),
            self.pixels.height().into(),
        )
    }

    pub fn import(
        bytes: &[u8],
        center: Point,
        resolution: f64,
        board: Rect,
    ) -> Result<Self, String> {
        let image = image::load_from_memory(bytes)
            .map_err(|error| error.to_string())?
            .into_rgba8();
        let scale = if resolution.is_finite() && resolution > 0.0 {
            2.0 / resolution
        } else {
            1.0
        };
        let mut bitmap = Self::new(board);
        let transform = Affine::translate(board.center().to_vec2() - center.to_vec2() * scale)
            * Affine::scale(scale);
        bitmap.place(&image, transform);
        Ok(bitmap)
    }

    /// Wrap an already decoded RGBA image (used by the property tests in `tear/rust` and by
    /// `from_pixmap`).
    pub(crate) fn from_image(pixels: RgbaImage) -> Self {
        Self {
            pixels: Arc::new(pixels),
        }
    }

    pub fn from_pixmap(pixmap: tiny_skia::Pixmap) -> Self {
        let mut image = RgbaImage::new(pixmap.width(), pixmap.height());
        for (out, pixel) in image.pixels_mut().zip(pixmap.pixels()) {
            let color = pixel.demultiply();
            *out = Rgba([color.red(), color.green(), color.blue(), color.alpha()]);
        }
        Self {
            pixels: Arc::new(image),
        }
    }

    pub fn pixels(&self) -> &RgbaImage {
        &self.pixels
    }

    pub fn pixel(&self, point: Point) -> Option<Color32> {
        let x = point.x.floor() as i32;
        let y = point.y.floor() as i32;
        in_board(&self.pixels, x, y).then(|| {
            let [r, g, b, a] = self.pixels.get_pixel(x as u32, y as u32).0;
            Color32::from_rgba_unmultiplied(r, g, b, a)
        })
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.bounds_in(self.board())
    }

    pub fn bounds_in(&self, area: Rect) -> Option<Rect> {
        let area = pixel_rect(area, self.board());
        let width = self.pixels.width();
        let height = self.pixels.height();
        let x0 = area.x0 as u32;
        let y0 = area.y0 as u32;
        let x1 = (area.x1 as u32).min(width);
        let y1 = (area.y1 as u32).min(height);
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let raw = self.pixels.as_raw();
        let stride = width as usize * 4;
        // Top-down: first row with any opaque pixel.
        let mut min_y = y0;
        while min_y < y1 && !row_has_opaque(raw, stride, x0, x1, min_y) {
            min_y += 1;
        }
        if min_y == y1 {
            return None;
        }
        // Bottom-up: last row with any opaque pixel.
        let mut max_y = y1 - 1;
        while max_y > min_y && !row_has_opaque(raw, stride, x0, x1, max_y) {
            max_y -= 1;
        }
        // Tight columns within `min_y..=max_y`: leftmost (scanning from the left) and rightmost
        // (scanning from the right) opaque pixel, stopping as soon as each column is pinned.
        let mut min_x = x1;
        let mut max_x = x0;
        for y in min_y..=max_y {
            let alpha = row_alpha(raw, stride, x0, x1, y);
            if min_x > x0
                && let Some(offset) = alpha.chunks_exact(4).position(|pixel| pixel[3] > 0)
            {
                min_x = min_x.min(x0 + offset as u32);
            }
            if max_x + 1 < x1
                && let Some(offset) = alpha.chunks_exact(4).rposition(|pixel| pixel[3] > 0)
            {
                max_x = max_x.max(x0 + offset as u32);
            }
        }
        Some(Rect::new(
            f64::from(min_x),
            f64::from(min_y),
            f64::from(max_x + 1),
            f64::from(max_y + 1),
        ))
    }

    pub fn export(&self) -> Result<(String, Point, Rect), String> {
        let Some(bounds) = self.bounds() else {
            let empty = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 0]));
            let url = encode_png(&empty)?;
            return Ok((
                url,
                Point::ORIGIN,
                Rect::from_origin_size(self.board().center(), (1.0, 1.0)),
            ));
        };
        let image = self.copy(bounds);
        Ok((
            encode_png(&image)?,
            (self.board().center() - bounds.origin()).to_point(),
            bounds,
        ))
    }

    pub fn copy(&self, rect: Rect) -> RgbaImage {
        let rect = pixel_rect(rect, self.board());
        image::imageops::crop_imm(
            &*self.pixels,
            rect.x0 as u32,
            rect.y0 as u32,
            rect.width() as u32,
            rect.height() as u32,
        )
        .to_image()
    }

    pub fn clear(&mut self, rect: Rect) {
        let rect = pixel_rect(rect, self.board());
        let image = Arc::make_mut(&mut self.pixels);
        for y in rect.y0 as u32..rect.y1 as u32 {
            for x in rect.x0 as u32..rect.x1 as u32 {
                image.put_pixel(x, y, Rgba([0; 4]));
            }
        }
    }

    pub fn restore_rect(&mut self, base: &Self, rect: Rect) {
        let rect = pixel_rect(rect, self.board());
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let image = Arc::make_mut(&mut self.pixels);
        let stride = image.width() as usize * 4;
        let start = rect.x0 as usize * 4;
        let end = rect.x1 as usize * 4;
        for y in rect.y0 as usize..rect.y1 as usize {
            let range = y * stride + start..y * stride + end;
            image.as_mut()[range.clone()].copy_from_slice(&base.pixels.as_raw()[range]);
        }
    }

    /// Flip the entire artboard bitmap in-place across its center (matches `flipBitmapHorizontal` /
    /// `flipBitmapVertical` in `reference/scratch-paint/src/helper/bitmap.js`).
    pub fn flip_canvas(&mut self, horizontal: bool) {
        let image = Arc::make_mut(&mut self.pixels);
        if horizontal {
            image::imageops::flip_horizontal_in_place(image);
        } else {
            image::imageops::flip_vertical_in_place(image);
        }
    }

    pub fn place(&mut self, source: &RgbaImage, transform: Affine) {
        if transform.determinant().abs() < 1e-9 {
            return;
        }
        // Pure integer translation: skip `inverse()` and the per-pixel float sampling entirely.
        let [a, b, c, d, e, f] = transform.as_coeffs();
        if a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0 && e.fract() == 0.0 && f.fract() == 0.0 {
            self.blit_translated(source, e as i64, f as i64);
            return;
        }
        let source_rect = Rect::new(0.0, 0.0, source.width().into(), source.height().into());
        let dest = pixel_rect(transform.transform_rect_bbox(source_rect), self.board());
        let inverse = transform.inverse();
        let image = Arc::make_mut(&mut self.pixels);
        for y in dest.y0 as u32..dest.y1 as u32 {
            for x in dest.x0 as u32..dest.x1 as u32 {
                let sample = inverse * Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                if source_rect.contains(sample) {
                    let color = source.get_pixel(sample.x as u32, sample.y as u32);
                    blend(image.get_pixel_mut(x, y), *color);
                }
            }
        }
    }

    /// Row-by-row integer blit with exact RGBA alpha-over, used when `place` receives a pure
    /// integer translation `(tx, ty)`. Sampling `inverse * (x + 0.5, y + 0.5)` then becomes
    /// `(x - tx, y - ty)`, so each destination pixel reads exactly one source pixel.
    fn blit_translated(&mut self, source: &RgbaImage, tx: i64, ty: i64) {
        let board = self.board();
        let (bw, bh) = (board.width() as i64, board.height() as i64);
        let (sw, sh) = (i64::from(source.width()), i64::from(source.height()));
        let x0 = tx.max(0);
        let y0 = ty.max(0);
        let x1 = tx.saturating_add(sw).min(bw);
        let y1 = ty.saturating_add(sh).min(bh);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let src_stride = sw as usize * 4;
        let src_raw = source.as_raw();
        let image = Arc::make_mut(&mut self.pixels);
        let dst_stride = image.width() as usize * 4;
        let dst: &mut [u8] = image.as_mut();
        let count = (x1 - x0) as usize;
        for y in y0..y1 {
            let src_row = (y - ty) as usize * src_stride;
            let dst_row = y as usize * dst_stride;
            let src_start = src_row + (x0 - tx) as usize * 4;
            let dst_start = dst_row + x0 as usize * 4;
            let src_row_px = &src_raw[src_start..src_start + count * 4];
            let dst_row_px = &mut dst[dst_start..dst_start + count * 4];
            for (src_px, dst_px) in src_row_px
                .chunks_exact(4)
                .zip(dst_row_px.chunks_exact_mut(4))
            {
                let alpha = src_px[3];
                if alpha == 0 {
                    continue;
                }
                if alpha == 255 {
                    dst_px.copy_from_slice(src_px);
                    continue;
                }
                let mut out = Rgba([dst_px[0], dst_px[1], dst_px[2], dst_px[3]]);
                blend(&mut out, Rgba([src_px[0], src_px[1], src_px[2], alpha]));
                dst_px.copy_from_slice(&out.0);
            }
        }
    }

    /// Paint a brush or eraser stroke using a 1-bit coverage mask for semi-transparent colors
    /// so overlapping stamps never double-blend alpha.
    pub fn brush(&mut self, points: &[Point], width: f64, color: Option<Color32>, erase: bool) {
        let _ = self.brush_dirty(points, width, color, erase);
    }

    /// Same draw as [`Bitmap::brush`], returning the painted dirty rect for a partial GPU upload.
    pub(crate) fn brush_dirty(
        &mut self,
        points: &[Point],
        width: f64,
        color: Option<Color32>,
        erase: bool,
    ) -> Option<Rect> {
        let &first = points.first()?;
        let color = rgba(color);
        let w = self.pixels.width();
        let h = self.pixels.height();
        let size = width.round().max(1.0) as u32;

        // Semi-transparent brush uses a coverage mask so overlapping stamps apply alpha once.
        if !erase && color[3] > 0 && color[3] < 255 {
            let mut mask = vec![0u8; (w as usize) * (h as usize)];
            let mut dirty = stamp_mask(&mut mask, w, h, first, size);
            for pair in points.windows(2) {
                if let Some(seg) = stamp_segment_mask(&mut mask, w, h, pair[0], pair[1], size) {
                    dirty = Some(dirty.map_or(seg, |d| d.union(seg)));
                }
            }
            if let Some(dirty) = dirty {
                let pixels = Arc::make_mut(&mut self.pixels);
                for y in dirty.y0 as u32..dirty.y1 as u32 {
                    for x in dirty.x0 as u32..dirty.x1 as u32 {
                        if mask[(y * w + x) as usize] != 0 {
                            blend(pixels.get_pixel_mut(x, y), color);
                        }
                    }
                }
            }
            return dirty;
        }

        let pixels = Arc::make_mut(&mut self.pixels);
        let mut dirty = stamp_direct(
            pixels,
            first.x.floor() as i32,
            first.y.floor() as i32,
            size,
            color,
            erase,
        );
        for pair in points.windows(2) {
            for_each_line_point(pair[0], pair[1], |x, y| {
                if let Some(rect) = stamp_direct(pixels, x, y, size, color, erase) {
                    dirty = Some(dirty.map_or(rect, |d| d.union(rect)));
                }
            });
        }
        dirty
    }

    /// Incrementally stamp one segment `[from, to]` in O(segment_length), returning the dirty rect
    /// for GPU `set_partial` upload. For semi-transparent brush, composites once over `base`.
    #[allow(clippy::too_many_arguments)]
    pub fn brush_segment(
        &mut self,
        base: &Bitmap,
        mask: &mut Vec<u8>,
        from: Point,
        to: Point,
        width: f64,
        color: Option<Color32>,
        erase: bool,
    ) -> Option<Rect> {
        let color = rgba(color);
        let w = self.pixels.width();
        let h = self.pixels.height();
        let size = width.round().max(1.0) as u32;

        if !erase && color[3] > 0 && color[3] < 255 {
            // Only semi-transparent brush strokes need the coverage mask; opaque colors and the
            // eraser take the direct path below and never touch (or resize) `mask`.
            let needed = (w as usize) * (h as usize);
            if mask.len() != needed {
                mask.resize(needed, 0);
            }
            let dirty = stamp_segment_mask(mask, w, h, from, to, size)?;
            let pixels = Arc::make_mut(&mut self.pixels);
            let base_pixels = base.pixels();
            for y in dirty.y0 as u32..dirty.y1 as u32 {
                for x in dirty.x0 as u32..dirty.x1 as u32 {
                    if mask[(y * w + x) as usize] != 0 {
                        let mut px = *base_pixels.get_pixel(x, y);
                        blend(&mut px, color);
                        pixels.put_pixel(x, y, px);
                    }
                }
            }
            return Some(dirty);
        }

        let pixels = Arc::make_mut(&mut self.pixels);
        let mut dirty: Option<Rect> = None;
        for_each_line_point(from, to, |x, y| {
            if let Some(r) = stamp_direct(pixels, x, y, size, color, erase) {
                dirty = Some(dirty.map_or(r, |d| d.union(r)));
            }
        });
        dirty
    }

    pub fn shape(
        &mut self,
        rect: Rect,
        oval: bool,
        filled: bool,
        width: f64,
        paint: Paint,
    ) -> Option<Rect> {
        let (rendered, origin) = render_shape_image(rect, oval, filled, width, paint)?;
        let bounds = Rect::from_origin_size(
            origin,
            (f64::from(rendered.width()), f64::from(rendered.height())),
        );
        self.place(&rendered, Affine::translate(origin.to_vec2()));
        Some(pixel_rect(bounds, self.board()))
    }

    pub fn fill(&mut self, point: Point, paint: Paint, global: bool) -> Option<Rect> {
        let x = point.x.floor() as i32;
        let y = point.y.floor() as i32;
        if !in_board(&self.pixels, x, y) {
            return None;
        }
        let image = Arc::make_mut(&mut self.pixels);
        let (width, height) = (image.width(), image.height());
        let old = *image.get_pixel(x as u32, y as u32);
        let solid = (paint.gradient == Gradient::Solid).then_some(rgba(paint.colors[0]));
        if solid == Some(old) {
            return None;
        }
        let target = old.0;
        // Collected fill region as horizontal spans `(y, x0, x1)` with `x1` exclusive: far smaller
        // than per-pixel pairs, and gradients only need the final bounds plus the pixel coordinates.
        let spans: Vec<(u32, u32, u32)> = {
            let raw = image.as_raw();
            if global {
                let mut spans: Vec<(u32, u32, u32)> = Vec::new();
                for sy in 0..height {
                    let mut start = 0u32;
                    let mut in_run = false;
                    for sx in 0..width {
                        let hit = pixel_is(raw, width, sx, sy, target);
                        if hit && !in_run {
                            start = sx;
                        } else if !hit && in_run {
                            spans.push((sy, start, sx));
                        }
                        in_run = hit;
                    }
                    if in_run {
                        spans.push((sy, start, width));
                    }
                }
                spans
            } else {
                // Scanline flood fill: one 1-bit-per-pixel visited map (no `Vec<bool>` of w*h bytes
                // and no per-pixel 4-neighbour stack pushes), matching 4-connected `*pixel == old`.
                let mut scan = SpanFill::new(raw, width, height, target, (x as u32, y as u32));
                scan.run();
                scan.spans
            }
        };
        let (min_x, min_y, max_x, max_y) = span_bounds(&spans)?;
        let bounds = Rect::new(
            f64::from(min_x),
            f64::from(min_y),
            f64::from(max_x + 1),
            f64::from(max_y + 1),
        );
        if let Some(color) = solid {
            // Solid fill: write the RGBA bytes straight into the buffer, no `paint_at` per pixel.
            let bytes: &mut [u8] = image.as_mut();
            let stride = width as usize * 4;
            for &(sy, sx0, sx1) in &spans {
                let start = sy as usize * stride + sx0 as usize * 4;
                let end = sy as usize * stride + sx1 as usize * 4;
                for pixel in bytes[start..end].chunks_exact_mut(4) {
                    pixel.copy_from_slice(&color.0);
                }
            }
        } else {
            let radial_center = Some(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
            for &(sy, sx0, sx1) in &spans {
                for sx in sx0..sx1 {
                    image.put_pixel(
                        sx,
                        sy,
                        paint_at(
                            paint,
                            bounds,
                            radial_center,
                            (f64::from(sx) + 0.5, f64::from(sy) + 0.5).into(),
                        ),
                    );
                }
            }
        }
        Some(bounds)
    }
}

/// Render a crisp bitmap Rect or Oval into a tight `RgbaImage` and its top-left artboard origin.
/// Used both by `Bitmap::shape` and by floating post-draw Bitmap Rect/Oval editability.
pub(crate) fn render_shape_image(
    rect: Rect,
    oval: bool,
    filled: bool,
    width: f64,
    paint: Paint,
) -> Option<(RgbaImage, Point)> {
    let rect = rect.abs();
    if rect.width() < 0.5 || rect.height() < 0.5 {
        return None;
    }
    let thickness = width.round().max(1.0) as u32;
    let radius = if filled {
        0.0
    } else {
        f64::from(thickness) / 2.0
    };
    let outer = rect.inflate(radius, radius);
    let x0 = outer.x0.floor();
    let y0 = outer.y0.floor();
    let x1 = outer.x1.ceil();
    let y1 = outer.y1.ceil();
    let w = (x1 - x0).max(1.0) as u32;
    let h = (y1 - y0).max(1.0) as u32;
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut img = RgbaImage::new(w, h);
    let origin = Point::new(x0, y0);
    let local_outer = Rect::new(outer.x0 - x0, outer.y0 - y0, outer.x1 - x0, outer.y1 - y0);

    if !oval && !filled {
        // Outlined Rect: brush-stamp the 4 edges into a 1-bit mask so outer corners are rounded
        // for thickness > 5 and semi-transparent/gradient strokes never double-blend at corners.
        let mut mask = vec![0u8; (w as usize) * (h as usize)];
        let tl = Point::new(rect.x0 - x0, rect.y0 - y0);
        let tr = Point::new(rect.x1 - x0, rect.y0 - y0);
        let br = Point::new(rect.x1 - x0, rect.y1 - y0);
        let bl = Point::new(rect.x0 - x0, rect.y1 - y0);
        stamp_segment_mask(&mut mask, w, h, tl, tr, thickness);
        stamp_segment_mask(&mut mask, w, h, tr, br, thickness);
        stamp_segment_mask(&mut mask, w, h, br, bl, thickness);
        stamp_segment_mask(&mut mask, w, h, bl, tl, thickness);
        for y in 0..h {
            for x in 0..w {
                if mask[(y * w + x) as usize] != 0 {
                    let pt = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                    img.put_pixel(x, y, paint_at(paint, local_outer, None, pt));
                }
            }
        }
        return Some((img, origin));
    }

    let local_inner = Rect::new(
        rect.x0 + radius - x0,
        rect.y0 + radius - y0,
        rect.x1 - radius - x0,
        rect.y1 - radius - y0,
    );
    for y in 0..h {
        for x in 0..w {
            let point = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            if contains(local_outer, point, oval) && (filled || !contains(local_inner, point, oval))
            {
                img.put_pixel(x, y, paint_at(paint, local_outer, None, point));
            }
        }
    }
    Some((img, origin))
}

pub(crate) fn pixel_rect(rect: Rect, board: Rect) -> Rect {
    Rect::new(
        rect.x0.floor(),
        rect.y0.floor(),
        rect.x1.ceil(),
        rect.y1.ceil(),
    )
    .intersect(board)
}

fn contains(rect: Rect, point: Point, oval: bool) -> bool {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || !rect.contains(point) {
        return false;
    }
    if !oval {
        return true;
    }
    let p = point - rect.center();
    (p.x / rect.width()).powi(2) + (p.y / rect.height()).powi(2) <= 0.25
}

/// Alpha bytes of row `y` for the clipped column range `x0..x1` of an RGBA8 image with `stride`.
/// Callers guarantee `x0 < x1 <= width` and `y < height`, so the slice is always in bounds.
fn row_alpha(raw: &[u8], stride: usize, x0: u32, x1: u32, y: u32) -> &[u8] {
    let base = y as usize * stride + x0 as usize * 4;
    &raw[base..base + (x1 - x0) as usize * 4]
}

/// True when any pixel of row `y` in `x0..x1` has a non-zero alpha channel.
fn row_has_opaque(raw: &[u8], stride: usize, x0: u32, x1: u32, y: u32) -> bool {
    row_alpha(raw, stride, x0, x1, y)
        .chunks_exact(4)
        .any(|pixel| pixel[3] > 0)
}

/// Exact-match test used by flood fill (`*pixel == old`); compares all four RGBA bytes.
#[inline]
fn pixel_is(raw: &[u8], width: u32, x: u32, y: u32, color: [u8; 4]) -> bool {
    let index = (y as usize * width as usize + x as usize) * 4;
    raw[index] == color[0]
        && raw[index + 1] == color[1]
        && raw[index + 2] == color[2]
        && raw[index + 3] == color[3]
}

#[inline]
fn bit_get(bits: &[u64], index: usize) -> bool {
    bits[index / 64] & (1u64 << (index % 64)) != 0
}

#[inline]
fn bit_set(bits: &mut [u64], index: usize) {
    bits[index / 64] |= 1u64 << (index % 64);
}

/// 4-connected scanline flood fill over exact RGBA matches. One bit of visited state per pixel and
/// one seed run per contiguous row run, so neither the bitmap nor the stack grows per pixel.
struct SpanFill<'a> {
    raw: &'a [u8],
    width: u32,
    height: u32,
    target: [u8; 4],
    visited: Vec<u64>,
    pending: Vec<(u32, u32)>,
    spans: Vec<(u32, u32, u32)>,
}

impl<'a> SpanFill<'a> {
    fn new(raw: &'a [u8], width: u32, height: u32, target: [u8; 4], start: (u32, u32)) -> Self {
        let total = width as usize * height as usize;
        let pending = if width > 0 && height > 0 {
            vec![start]
        } else {
            Vec::new()
        };
        Self {
            raw,
            width,
            height,
            target,
            visited: vec![0u64; total.div_ceil(64)],
            pending,
            spans: Vec::new(),
        }
    }

    #[inline]
    fn matches(&self, x: u32, y: u32) -> bool {
        pixel_is(self.raw, self.width, x, y, self.target)
    }

    #[inline]
    fn was_visited(&self, x: u32, y: u32) -> bool {
        bit_get(&self.visited, y as usize * self.width as usize + x as usize)
    }

    #[inline]
    fn mark(&mut self, x: u32, y: u32) {
        let index = y as usize * self.width as usize + x as usize;
        bit_set(&mut self.visited, index);
    }

    fn run(&mut self) {
        while let Some((sx, sy)) = self.pending.pop() {
            if self.was_visited(sx, sy) || !self.matches(sx, sy) {
                continue;
            }
            let mut left = sx;
            while left > 0 && !self.was_visited(left - 1, sy) && self.matches(left - 1, sy) {
                left -= 1;
            }
            let mut right = sx;
            while right + 1 < self.width
                && !self.was_visited(right + 1, sy)
                && self.matches(right + 1, sy)
            {
                right += 1;
            }
            for x in left..=right {
                self.mark(x, sy);
            }
            self.spans.push((sy, left, right + 1));
            if sy > 0 {
                self.push_seeds(left, right, sy - 1);
            }
            if sy + 1 < self.height {
                self.push_seeds(left, right, sy + 1);
            }
        }
    }

    /// Push one seed per unvisited run of matching pixels in row `y`, columns `left..=right`.
    fn push_seeds(&mut self, left: u32, right: u32, y: u32) {
        let mut x = left;
        while x <= right {
            if !self.was_visited(x, y) && self.matches(x, y) {
                self.pending.push((x, y));
                while x <= right {
                    x += 1;
                    if x > right || self.was_visited(x, y) || !self.matches(x, y) {
                        break;
                    }
                }
            } else {
                x += 1;
            }
        }
    }
}

/// Integer bounds `(min_x, min_y, max_x, max_y)` (inclusive) of `(y, x0, x1)` spans.
fn span_bounds(spans: &[(u32, u32, u32)]) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for &(y, x0, x1) in spans {
        if x1 <= x0 {
            continue;
        }
        min_x = min_x.min(x0);
        max_x = max_x.max(x1 - 1);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (min_x != u32::MAX).then_some((min_x, min_y, max_x, max_y))
}

fn rgba(color: Option<Color32>) -> Rgba<u8> {
    Rgba(color.map_or([0; 4], |color| color.to_srgba_unmultiplied()))
}

fn paint_at(paint: Paint, bounds: Rect, radial_center: Option<Point>, point: Point) -> Rgba<u8> {
    let first = rgba(paint.colors[0]);
    if paint.gradient == Gradient::Solid {
        return first;
    }
    let last = rgba(paint.colors[1]);
    let t = match paint.gradient {
        Gradient::Horizontal => (point.x - bounds.x0) / bounds.width().max(1e-6),
        Gradient::Vertical => (point.y - bounds.y0) / bounds.height().max(1e-6),
        Gradient::Radial => {
            let center = radial_center.unwrap_or_else(|| bounds.center());
            let radius = (bounds.width().max(bounds.height()) / 2.0).max(0.005);
            point.distance(center) / radius
        }
        Gradient::Solid => 0.0,
    }
    .clamp(0.0, 1.0);
    let mut color = [0; 4];
    for i in 0..4 {
        let a = if first[3] == 0 && i < 3 {
            last[i]
        } else {
            first[i]
        };
        let b = if last[3] == 0 && i < 3 {
            first[i]
        } else {
            last[i]
        };
        color[i] = (f64::from(a) * (1.0 - t) + f64::from(b) * t).round() as u8;
    }
    Rgba(color)
}

fn in_board(image: &RgbaImage, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && x < image.width() as i32 && y < image.height() as i32
}

fn for_each_line_point(a: Point, b: Point, mut cb: impl FnMut(i32, i32)) {
    let (mut x, mut y) = (a.x.floor() as i32, a.y.floor() as i32);
    let (end_x, end_y) = (b.x.floor() as i32, b.y.floor() as i32);
    let dx = (end_x - x).abs();
    let dy = -(end_y - y).abs();
    let sx = (end_x - x).signum();
    let sy = (end_y - y).signum();
    let mut error = dx + dy;
    cb(x, y);
    while x != end_x || y != end_y {
        let double = 2 * error;
        if double >= dy {
            error += dy;
            x += sx;
        }
        if double <= dx {
            error += dx;
            y += sy;
        }
        cb(x, y);
    }
}

/// Visits every `(px, py)` in the brush footprint for diameter `size` around `(cx, cy)`.
/// Sizes 1..=5 stamp solid `size x size` squares (matching Scratch Paint `getBrushMark`);
/// sizes > 5 stamp filled circles of diameter `size`.
fn for_each_stamp_pixel(
    cx: i32,
    cy: i32,
    size: u32,
    w: u32,
    h: u32,
    mut cb: impl FnMut(u32, u32),
) -> Option<Rect> {
    let size = size.max(1);
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any = false;
    let mut visit = |px: i32, py: i32| {
        if px >= 0 && py >= 0 && px < w as i32 && py < h as i32 {
            let ux = px as u32;
            let uy = py as u32;
            cb(ux, uy);
            min_x = min_x.min(ux);
            min_y = min_y.min(uy);
            max_x = max_x.max(ux);
            max_y = max_y.max(uy);
            any = true;
        }
    };
    if size <= 5 {
        let start = -(size as i32 / 2);
        let end = start + size as i32;
        for dy in start..end {
            for dx in start..end {
                visit(cx + dx, cy + dy);
            }
        }
    } else {
        let radius = f64::from(size) / 2.0;
        let half = radius.ceil() as i32;
        let center = if size.is_multiple_of(2) { 0.5 } else { 0.0 };
        for dy in -half..=half {
            for dx in -half..=half {
                if (f64::from(dx) + center).powi(2) + (f64::from(dy) + center).powi(2)
                    <= radius * radius
                {
                    visit(cx + dx, cy + dy);
                }
            }
        }
    }
    any.then(|| {
        Rect::new(
            f64::from(min_x),
            f64::from(min_y),
            f64::from(max_x + 1),
            f64::from(max_y + 1),
        )
    })
}

fn stamp_direct(
    image: &mut RgbaImage,
    x: i32,
    y: i32,
    size: u32,
    color: Rgba<u8>,
    erase: bool,
) -> Option<Rect> {
    let w = image.width();
    let h = image.height();
    for_each_stamp_pixel(x, y, size, w, h, |ux, uy| {
        let pixel = image.get_pixel_mut(ux, uy);
        if erase {
            *pixel = Rgba([0; 4]);
        } else {
            blend(pixel, color);
        }
    })
}

fn stamp_mask(mask: &mut [u8], w: u32, h: u32, center: Point, size: u32) -> Option<Rect> {
    for_each_stamp_pixel(
        center.x.floor() as i32,
        center.y.floor() as i32,
        size,
        w,
        h,
        |ux, uy| {
            mask[(uy * w + ux) as usize] = 1;
        },
    )
}

fn stamp_segment_mask(
    mask: &mut [u8],
    w: u32,
    h: u32,
    from: Point,
    to: Point,
    size: u32,
) -> Option<Rect> {
    let mut dirty: Option<Rect> = None;
    for_each_line_point(from, to, |x, y| {
        if let Some(r) = for_each_stamp_pixel(x, y, size, w, h, |ux, uy| {
            mask[(uy * w + ux) as usize] = 1;
        }) {
            dirty = Some(dirty.map_or(r, |d| d.union(r)));
        }
    });
    dirty
}

fn blend(out: &mut Rgba<u8>, incoming: Rgba<u8>) {
    use image::Pixel;
    out.blend(&incoming);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_export_crops_to_painted_bounds_and_keeps_pivot() {
        let mut bitmap = Bitmap::default();
        bitmap.brush(&[Point::new(340.0, 270.0)], 3.0, Some(Color32::BLUE), false);
        let (url, center, bounds) = bitmap.export().unwrap();
        assert_eq!(bounds, Rect::new(339.0, 269.0, 342.0, 272.0));
        assert_eq!(center, Point::new(141.0, 91.0));
        let imported =
            Bitmap::import(&decode_data_url(&url).unwrap(), center, 2.0, ARTBOARD).unwrap();
        assert!(imported == bitmap, "reopened bitmap changed the pixels");
    }

    #[test]
    fn empty_bitmap_exports_1x1_and_origin_rotation_center() {
        let bitmap = Bitmap::default();
        let (url, center, _) = bitmap.export().unwrap();
        assert_eq!(center, Point::ORIGIN);
        let img = image::load_from_memory(&decode_data_url(&url).unwrap()).unwrap();
        assert_eq!((img.width(), img.height()), (1, 1));
    }

    #[test]
    fn brush_empty_points_does_not_panic() {
        let mut bitmap = Bitmap::default();
        bitmap.brush(&[], 4.0, Some(Color32::RED), false);
        assert!(bitmap.bounds().is_none());
    }

    #[test]
    fn brush_sizes_4_and_5_stamp_exact_squares_and_semi_transparent_is_uniform() {
        let mut b4 = Bitmap::default();
        b4.brush(&[Point::new(100.0, 100.0)], 4.0, Some(Color32::RED), false);
        let count4 = b4.pixels().pixels().filter(|p| p[3] > 0).count();
        assert_eq!(count4, 16);

        let mut b5 = Bitmap::default();
        b5.brush(&[Point::new(100.0, 100.0)], 5.0, Some(Color32::RED), false);
        let count5 = b5.pixels().pixels().filter(|p| p[3] > 0).count();
        assert_eq!(count5, 25);

        // Drag semi-transparent brush back and forth over itself -> uniform alpha 128!
        let mut semi = Bitmap::default();
        let c = Color32::from_rgba_unmultiplied(255, 0, 0, 128);
        semi.brush(
            &[
                Point::new(100.0, 100.0),
                Point::new(140.0, 100.0),
                Point::new(100.0, 100.0),
            ],
            8.0,
            Some(c),
            false,
        );
        let alphas: Vec<u8> = semi
            .pixels()
            .pixels()
            .filter(|p| p[3] > 0)
            .map(|p| p[3])
            .collect();
        assert!(!alphas.is_empty());
        assert!(alphas.iter().all(|&a| a == 128));
    }

    #[test]
    fn radial_flood_fill_uses_click_center_and_circular_radius() {
        let mut bitmap = Bitmap::default();
        let _ = bitmap.shape(
            Rect::new(100.0, 100.0, 300.0, 180.0),
            false,
            true,
            1.0,
            Paint::solid(Some(Color32::WHITE)),
        );
        let radial = Paint {
            colors: [Some(Color32::RED), Some(Color32::BLUE)],
            gradient: Gradient::Radial,
        };
        bitmap.fill(Point::new(140.0, 140.0), radial, false);
        assert_eq!(bitmap.pixel(Point::new(140.0, 140.0)), Some(Color32::RED));
        let p_horiz = bitmap.pixel(Point::new(175.0, 140.0)).unwrap();
        let p_vert = bitmap.pixel(Point::new(140.0, 175.0)).unwrap();
        assert_eq!(p_horiz, p_vert);
    }

    #[test]
    fn outlined_rect_has_rounded_outer_corners() {
        let mut bitmap = Bitmap::default();
        let _ = bitmap.shape(
            Rect::new(100.0, 100.0, 200.0, 200.0),
            false,
            false,
            10.0,
            Paint::solid(Some(Color32::RED)),
        );
        // Extreme outer corner (95, 95) must be transparent because thickness=10 uses a circle mark.
        assert_eq!(
            bitmap.pixel(Point::new(95.0, 95.0)),
            Some(Color32::TRANSPARENT)
        );
    }

    #[test]
    fn flip_canvas_mirrors_across_artboard_center() {
        let mut bitmap = Bitmap::default();
        let _ = bitmap.shape(
            Rect::new(100.0, 100.0, 200.0, 200.0),
            false,
            true,
            1.0,
            Paint::solid(Some(Color32::RED)),
        );
        bitmap.flip_canvas(true);
        assert_eq!(
            bitmap.pixel(Point::new(150.0, 150.0)),
            Some(Color32::TRANSPARENT)
        );
        assert_eq!(bitmap.pixel(Point::new(810.0, 150.0)), Some(Color32::RED));
        bitmap.flip_canvas(false);
        assert_eq!(
            bitmap.pixel(Point::new(810.0, 150.0)),
            Some(Color32::TRANSPARENT)
        );
        assert_eq!(bitmap.pixel(Point::new(810.0, 570.0)), Some(Color32::RED));
    }

    #[test]
    fn flood_fill_keeps_disconnected_regions_unchanged() {
        let mut bitmap = Bitmap::default();
        bitmap.brush(
            &[(4.0, 4.0).into(), (8.0, 4.0).into()],
            3.0,
            Some(Color32::BLUE),
            false,
        );
        bitmap.brush(&[(14.0, 4.0).into()], 3.0, Some(Color32::BLUE), false);
        bitmap.fill((6.0, 4.0).into(), Paint::solid(Some(Color32::RED)), false);
        assert_eq!(bitmap.pixel((4.0, 4.0).into()), Some(Color32::RED));
        assert_eq!(bitmap.pixel((14.0, 4.0).into()), Some(Color32::BLUE));
    }

    #[test]
    fn integer_translation_place_matches_pixel_identical_copy() {
        let mut source = RgbaImage::new(3, 2);
        for (x, y, pixel) in source.enumerate_pixels_mut() {
            *pixel = Rgba([x as u8 * 40, y as u8 * 60, 7, 255]);
        }
        let mut bitmap = Bitmap::default();
        bitmap.place(&source, Affine::translate((10.0, 20.0)));
        assert_eq!(
            bitmap.pixel(Point::new(10.0, 20.0)),
            Some(Color32::from_rgb(0, 0, 7))
        );
        assert_eq!(
            bitmap.pixel(Point::new(12.0, 21.0)),
            Some(Color32::from_rgb(80, 60, 7))
        );
        assert_eq!(bitmap.bounds(), Some(Rect::new(10.0, 20.0, 13.0, 22.0)));
        // Alpha-over of a half-transparent source over an opaque destination matches `blend()`.
        let mut overlay = RgbaImage::new(1, 1);
        overlay.put_pixel(0, 0, Rgba([255, 0, 0, 128]));
        bitmap.place(&overlay, Affine::translate((12.0, 21.0)));
        let mut expected = Rgba([80, 60, 7, 255]);
        blend(&mut expected, Rgba([255, 0, 0, 128]));
        let blended = bitmap.pixel(Point::new(12.0, 21.0)).unwrap();
        assert_eq!(blended.to_srgba_unmultiplied(), expected.0);
    }

    #[test]
    fn solid_fill_fills_contiguous_region_and_reports_board_bounds() {
        let mut bitmap = Bitmap::default();
        let dirty = bitmap.fill(
            Point::new(400.0, 300.0),
            Paint::solid(Some(Color32::GREEN)),
            false,
        );
        assert_eq!(dirty, Some(ARTBOARD));
        assert_eq!(bitmap.pixel(Point::new(400.0, 300.0)), Some(Color32::GREEN));
        // Global solid fill: whole board.
        let global = bitmap.fill(
            Point::new(5.0, 5.0),
            Paint::solid(Some(Color32::BLUE)),
            true,
        );
        assert_eq!(global, Some(ARTBOARD));
        // Same fill color is a no-op returning `None`.
        assert_eq!(
            bitmap.fill(
                Point::new(5.0, 5.0),
                Paint::solid(Some(Color32::BLUE)),
                true
            ),
            None
        );
    }

    #[test]
    fn bounds_in_scans_only_the_requested_region() {
        let mut bitmap = Bitmap::default();
        bitmap.brush(&[Point::new(100.0, 100.0)], 4.0, Some(Color32::RED), false);
        assert_eq!(
            bitmap.bounds_in(Rect::new(90.0, 90.0, 200.0, 200.0)),
            Some(Rect::new(98.0, 98.0, 102.0, 102.0))
        );
        assert_eq!(
            bitmap.bounds_in(Rect::new(200.0, 200.0, 300.0, 300.0)),
            None
        );
    }
}
