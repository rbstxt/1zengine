use std::sync::Arc;

use egui::{
    Color32, ColorImage, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2,
    pos2, vec2,
};

use crate::{geometry, layout, render::View};

// editor-stepping/highlighter.js:58–90 uses the same filter for a single path.
const SIGMA: f32 = 4.0; // scratch-blocks core/colours.js:112, core/inject.js:142–147
/// `Blockly.BlockDragSurfaceSvg.SHADOW_STD_DEVIATION = 6` (core/block_drag_surface.js:105).
const DRAG_SIGMA: f32 = 6.0;
/// Device-pixel budget for the cached drag-shadow texture (4 MiB at 4 bytes per pixel).
///
/// A dragged stack is normally desk-sized, so its local-space shadow fits well inside this and can
/// be cached and translated (bug #1208); only a stack larger than a couple of screens falls back to
/// the viewport-limited per-frame raster.
const DRAG_SHADOW_MAX_PIXELS: f32 = 1024.0 * 1024.0;
const FLOOD_OPACITY: f32 = 1.0; // scratch-blocks core/colours.js:113, core/inject.js:157–163
const TRANSFER_SCALE: f32 = 16.0; // scratch-blocks core/inject.js:148–155 (0 followed by 16 ones)
const FILTER_MARGIN: Vec2 = vec2(0.40, 0.30); // scratch-blocks core/inject.js:133–141
const PATH_STROKE: f32 = 1.0; // scratch-blocks core/css.js:384–386

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StackFilter {
    Glow,
    PathGlow,
    DragShadow,
}

impl StackFilter {
    /// `stdDeviation` of the SVG filter, in **workspace units**.
    ///
    /// Both filters are attached to `<g>` elements *inside* the `scale(zoom)`-transformed block
    /// canvas (`core/block_svg.js:234-242`, `core/block_drag_surface.js:123-128`), and SVG
    /// resolves `feGaussianBlur.stdDeviation` in the referencing element's user space
    /// (`primitiveUnits="userSpaceOnUse"`), so one `stdDeviation` unit is one workspace unit:
    /// the blur grows linearly with the zoom, exactly like the blocks it surrounds.
    ///
    /// `Blockly.WorkspaceSvg.updateStackGlowScale_` would rewrite the glow's deviation to
    /// `stackGlowSize / this.scale` (`core/workspace_svg.js:1949-1956`) for a constant screen
    /// size, but nothing in the pinned scratch-blocks or scratch-gui ever calls it, so the glow
    /// really does scale. Pinning it to 4 CSS px made it a fat blob at the minimum zoom (bug
    /// #1208); the earlier "constant screen size" reading is what this replaces.
    fn sigma(self) -> f32 {
        match self {
            Self::Glow | Self::PathGlow => SIGMA, // core/colours.js:112 (stackGlowSize)
            Self::DragShadow => DRAG_SIGMA,       // core/block_drag_surface.js:105
        }
    }

    fn margin(self) -> Vec2 {
        match self {
            Self::Glow | Self::PathGlow => FILTER_MARGIN,
            Self::DragShadow => Vec2::splat(0.20), // core/block_drag_surface.js:143–146
        }
    }
}

/// Skip the stack walk and clipping on repaints of an unchanged layout and view.
#[derive(Default)]
pub(crate) struct SceneGlow {
    key: Option<SceneGlowKey>,
    pub(crate) glow: Option<StackGlow>,
}

struct SceneGlowKey {
    source: std::sync::Weak<layout::SolidBatch>,
    revision: u64,
    root: String,
    skipped: Vec<usize>,
    view: View,
    clip: Rect,
    pixels_per_point: f32,
    color: Color32,
}

impl SceneGlow {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shape(
        &mut self,
        layout: Option<&layout::Layout>,
        root: &str,
        skipped: &[usize],
        painter: &Painter,
        view: View,
        color: Color32,
        draw: impl FnOnce(&mut Option<StackGlow>) -> Option<Shape>,
    ) -> Option<Shape> {
        let clip = painter.clip_rect();
        let pixels_per_point = painter.pixels_per_point();
        let source = layout.map(|layout| Arc::downgrade(&layout.solid));
        if let Some(previous) = &self.key
            && let Some(source) = &source
            && previous.source.ptr_eq(source)
            && layout.is_some_and(|layout| previous.revision == layout.solid.revision)
            && previous.root == root
            && previous.skipped == skipped
            && previous.view.origin == view.origin
            && previous.view.zoom == view.zoom
            && previous.clip == clip
            && previous.pixels_per_point == pixels_per_point
            && previous.color == color
        {
            return self.glow.as_ref().map(StackGlow::as_shape);
        }
        let shape = draw(&mut self.glow);
        self.key = layout.zip(source).map(|(layout, source)| SceneGlowKey {
            source,
            revision: layout.solid.revision,
            root: root.to_owned(),
            skipped: skipped.to_vec(),
            view,
            clip,
            pixels_per_point,
            color,
        });
        shape
    }
}

/// Cached per script. Both the Gaussian and the block outlines are sampled at zoom × DPR.
pub(crate) struct StackGlow {
    blocks: Vec<(Pos2, Arc<layout::Measure>)>,
    occluders: Vec<(Pos2, Arc<layout::Measure>)>,
    clip: Rect,
    color: Color32,
    filter: StackFilter,
    origin: Pos2,
    zoom: f32,
    pixels_per_point: f32,
    texture: TextureHandle,
    image: Arc<ColorImage>,
    rect: Rect,
    uv: Rect,
    translation: Vec2,
    whole_drag_surface: bool,
}

impl StackGlow {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shape<'a>(
        cached: &mut Option<Self>,
        painter: &Painter,
        view: View,
        color: Color32,
        filter: StackFilter,
        blocks: impl Iterator<Item = &'a layout::PlacedBlock>,
        occluders: &[&layout::PlacedBlock],
    ) -> Option<Shape> {
        #[cfg(test)]
        crate::GLOW_WALKS.with(|count| count.set(count.get() + 1));
        let screen_clip = painter.clip_rect();
        let pixels_per_point = painter.pixels_per_point();
        // Device-pixel sigma: the filter's world-unit `stdDeviation` scaled by the same
        // `zoom × devicePixelRatio` the block canvas uses (`core/workspace_svg.js:878-880`), so the
        // glow is `4 × zoom` CSS px wide at every zoom level like the reference (bug #1208).
        let sigma = filter.sigma() * view.zoom * pixels_per_point;
        // Bound the kernel for very small zooms: below ~0.4 device px a blurred 8-bit mask cannot
        // resolve, and rasterizing a sub-pixel kernel would only add cost.
        let sigma = sigma.max(0.15);
        let radius = kernel_radius(sigma);
        let kernel_margin = radius as f32 / pixels_per_point;
        // The drag group's filter is translated along with the SVG
        // (reference/scratch-blocks/core/block_drag_surface.js:123–128, 143–169).
        let local = filter == StackFilter::DragShadow;
        let origin = if local { Pos2::ZERO } else { view.origin };
        let local_view = View { origin, ..view };
        // The filter's `objectBoundingBox` region is derived from the whole stack, not only the
        // part that is scrolled into view (`x=-40% y=-30% width=180% height=160%`,
        // scratch-blocks core/inject.js:133-141), so measure every block before culling.
        let mut placed: Vec<_> = blocks
            .map(|block| {
                let rect = local_view.rect(
                    block
                        .measure
                        .outline
                        .bounds()
                        .translate(block.at.to_vec2())
                        .expand(PATH_STROKE),
                );
                (rect, block)
            })
            .collect();
        let Some(mut bounds) = placed
            .iter()
            .map(|(rect, _)| *rect)
            .reduce(|a, b| a.union(b))
        else {
            *cached = None;
            return None;
        };
        let mut clip = screen_clip;
        let mut translation = Vec2::ZERO;
        let mut whole_drag_surface = false;
        let mut raster_factor = 1.0f32;
        let mut view = view;
        if local {
            let raster_size = bounds.expand(kernel_margin).size() * pixels_per_point;
            let texture_limit = painter.ctx().input(|i| i.max_texture_side) as f32;
            // The drag surface's block layout never changes during a drag, so the shadow is
            // rasterized once in *local* drag space (origin 0), cached, and then only translated
            // with the pointer (bug #1208: the blur used to be recomputed every frame).
            //
            // Memory stays bounded by the GPU's texture limit and a pixel budget; a stack too
            // large to fit keeps the previous viewport-limited raster and re-blurs per frame
            // (rare: the block would already be bigger than the screen).
            if raster_size.x.ceil() + 1.0 <= texture_limit
                && raster_size.y.ceil() + 1.0 <= texture_limit
                && raster_size.x * raster_size.y <= DRAG_SHADOW_MAX_PIXELS
            {
                whole_drag_surface = true;
                translation = view.origin.to_vec2();
                view = local_view;
                clip = Rect::EVERYTHING;
                // 広い塊の影は解像度を落として作る。ぼかしの輪郭なので見た目はほぼ変わらない。
                let area = raster_size.x * raster_size.y;
                if area > 262_144.0 {
                    raster_factor = (262_144.0 / area).sqrt().clamp(0.25, 1.0);
                }
            } else {
                bounds = bounds.translate(view.origin.to_vec2());
                for (rect, _) in &mut placed {
                    *rect = rect.translate(view.origin.to_vec2());
                }
            }
        }
        // Retain input just outside the viewport so clipping can't cut off the blur early.
        let input_clip = clip.expand(kernel_margin);
        let visible: Vec<_> = placed
            .into_iter()
            .filter(|(rect, _)| rect.intersects(input_clip))
            .map(|(_, block)| block)
            .collect();
        if visible.is_empty() {
            *cached = None;
            return None;
        }
        let visible_bounds = bounds.expand2(bounds.size() * filter.margin()).intersect(clip);
        if !visible_bounds.is_positive() {
            *cached = None;
            return None;
        }
        let occluders: Vec<_> = occluders
            .iter()
            .copied()
            .filter(|block| {
                let outline = block.measure.outline.bounds().translate(block.at.to_vec2());
                view.rect(outline.expand(PATH_STROKE))
                    .intersects(visible_bounds)
            })
            .collect();
        let previous = cached.as_mut().filter(|prev| {
            prev.clip == visible_bounds
                && prev.whole_drag_surface == whole_drag_surface
                && prev.color == color
                && prev.filter == filter
                && prev.origin == view.origin
                && prev.zoom == view.zoom
                && prev.pixels_per_point == pixels_per_point
                && prev.occluders.len() == occluders.len()
                && prev
                    .occluders
                    .iter()
                    .zip(&occluders)
                    .all(|((at, measure), block)| {
                        *at == block.at && Arc::ptr_eq(measure, &block.measure)
                    })
                && prev.blocks.len() == visible.len()
                && prev.blocks.iter().zip(&visible).all(|((at, measure), block)| {
                    *at == block.at && Arc::ptr_eq(measure, &block.measure)
                })
        });
        if let Some(prev) = previous {
            prev.translation = translation;
            return Some(prev.as_shape());
        }

        let raster_rect = bounds.expand(kernel_margin).intersect(input_clip);
        let (rect, uv, image) = if raster_factor < 1.0 {
            let scaled_sigma = sigma * raster_factor;
            let scaled_view = View {
                origin: view.origin,
                zoom: view.zoom * raster_factor,
            };
            let scale_rect = |rect: Rect| {
                Rect::from_min_max(
                    (rect.min.to_vec2() * raster_factor).to_pos2(),
                    (rect.max.to_vec2() * raster_factor).to_pos2(),
                )
            };
            let Some((rect, uv, image)) = rasterize(
                &visible,
                &occluders,
                scaled_view,
                pixels_per_point * raster_factor,
                scale_rect(raster_rect),
                scale_rect(visible_bounds),
                &gaussian_kernel(scaled_sigma, kernel_radius(scaled_sigma)),
                scaled_sigma,
                color,
                filter,
            ) else {
                *cached = None;
                return None;
            };
            let rect = Rect::from_min_max(
                (rect.min.to_vec2() / raster_factor).to_pos2(),
                (rect.max.to_vec2() / raster_factor).to_pos2(),
            );
            (rect, uv, image)
        } else {
            let Some(result) = rasterize(
                &visible,
                &occluders,
                view,
                pixels_per_point,
                raster_rect,
                visible_bounds,
                &gaussian_kernel(sigma, radius),
                sigma,
                color,
                filter,
            ) else {
                *cached = None;
                return None;
            };
            result
        };
            *cached = None;
            return None;
        };
        let image = Arc::new(image);
        let texture = painter.ctx().load_texture(
            "block stack filter",
            egui::ImageData::Color(Arc::clone(&image)),
            TextureOptions::LINEAR,
        );
        let glow = Self {
            blocks: visible
                .into_iter()
                .map(|block| (block.at, Arc::clone(&block.measure)))
                .collect(),
            occluders: occluders
                .iter()
                .map(|block| (block.at, Arc::clone(&block.measure)))
                .collect(),
            clip: visible_bounds,
            color,
            filter,
            origin: view.origin,
            zoom: view.zoom,
            pixels_per_point,
            texture,
            image,
            rect,
            uv,
            translation,
            whole_drag_surface,
        };
        let shape = glow.as_shape();
        *cached = Some(glow);
        Some(shape)
    }

    pub(crate) fn is_whole_drag_surface(&self) -> bool {
        self.whole_drag_surface
    }

    /// The drag layout is immutable until the drop. A complete local shadow follows the
    /// pointer by translation and can skip the block walk and raster cache lookup.
    pub(crate) fn translated_drag_shape(
        &mut self,
        painter: &Painter,
        view: View,
        color: Color32,
    ) -> Option<Shape> {
        if !self.whole_drag_surface
            || self.color != color
            || self.zoom != view.zoom
            || self.pixels_per_point != painter.pixels_per_point()
        {
            return None;
        }
        self.translation = view.origin.to_vec2();
        Some(self.as_shape())
    }

    pub(crate) fn group_image(&self) -> crate::render::group_opacity::Image {
        crate::render::group_opacity::Image {
            pixels: Arc::clone(&self.image),
            rect: self.rect.translate(self.translation),
            uv: self.uv,
        }
    }

    fn as_shape(&self) -> Shape {
        Shape::image(
            self.texture.id(),
            self.rect.translate(self.translation),
            self.uv,
            Color32::WHITE,
        )
    }
}

fn kernel_radius(sigma: f32) -> usize {
    // Drop the Gaussian tail where even a fully covered half-plane would round to zero
    // after the SVG alpha transfer and conversion to eight-bit alpha.
    let threshold = 0.5 / (f32::from(u8::MAX) * TRANSFER_SCALE);
    (sigma * (-2.0 * threshold.ln()).sqrt()).ceil() as usize
}

fn gaussian_kernel(sigma: f32, radius: usize) -> Vec<f32> {
    let radius = radius as isize;
    let mut kernel: Vec<_> = (-radius..=radius)
        .map(|x| (-0.5 * (x as f32 / sigma).powi(2)).exp())
        .collect();
    let total: f32 = kernel.iter().sum();
    for sample in &mut kernel {
        *sample /= total;
    }
    kernel
}

fn blur_axis(input: &[f32], output: &mut [f32], width: usize, kernel: &[f32], horizontal: bool) {
    let radius = kernel.len() / 2;
    let (stride, axis_len) = if horizontal {
        (1, width)
    } else {
        (width, input.len() / width)
    };
    for (i, output) in output.iter_mut().enumerate() {
        let axis_pos = if horizontal { i % width } else { i / width };
        let start = radius.saturating_sub(axis_pos);
        let end = kernel.len().min(radius + axis_len - axis_pos);
        let input_start = i - (radius - start) * stride;
        *output = kernel[start..end]
            .iter()
            .zip(input[input_start..].iter().step_by(stride))
            .map(|(weight, sample)| weight * sample)
            .sum();
    }
}

/// ガウスぼかしを箱ぼかしの3回重ねで近似するときの1回の半径。分散を合わせる。
fn box_radius_for_sigma(sigma: f32) -> usize {
    let width = (4.0 * sigma * sigma + 1.0).sqrt().round() as usize;
    width.saturating_sub(1) / 2
}

fn blur_axis_box(input: &[f32], output: &mut [f32], width: usize, radius: usize, horizontal: bool) {
    if width == 0 || input.is_empty() {
        return;
    }
    let window = (2 * radius + 1) as f32;
    if horizontal {
        // 行ごとに滑らかな窓で走査する。
        for (y, row) in input.chunks(width).enumerate() {
            let mut sum: f32 = row[..(radius + 1).min(row.len())].iter().sum();
            for x in 0..row.len() {
                output[y * width + x] = sum / window;
                let leave = x as isize - radius as isize;
                if leave >= 0 {
                    sum -= row[leave as usize];
                }
                let enter = x + radius + 1;
                if enter < row.len() {
                    sum += row[enter];
                }
            }
        }
    } else {
        let axis_len = input.len() / width;
        let mut col_sum = vec![0.0; width];
        for y in 0..(radius + 1).min(axis_len) {
            for x in 0..width {
                col_sum[x] += input[y * width + x];
            }
        }
        for y in 0..axis_len {
            for x in 0..width {
                output[y * width + x] = col_sum[x] / window;
            }
            let leave = y as isize - radius as isize;
            if leave >= 0 {
                for x in 0..width {
                    col_sum[x] -= input[leave as usize * width + x];
                }
            }
            let enter = y + radius + 1;
            if enter < axis_len {
                for x in 0..width {
                    col_sum[x] += input[enter * width + x];
                }
            }
        }
    }
}

fn blur_gaussian_box3(mask: &mut [f32], width: usize, radius: usize) {
    if radius == 0 || mask.is_empty() || width == 0 {
        return;
    }
    let mut tmp = vec![0.0; mask.len()];
    blur_axis_box(mask, &mut tmp, width, radius, true);
    blur_axis_box(&tmp, mask, width, radius, true);
    blur_axis_box(mask, &mut tmp, width, radius, true);
    mask.copy_from_slice(&tmp);
    blur_axis_box(mask, &mut tmp, width, radius, false);
    blur_axis_box(&tmp, mask, width, radius, false);
    blur_axis_box(mask, &mut tmp, width, radius, false);
    mask.copy_from_slice(&tmp);
}

fn transfer_alpha(alpha: f32) -> f32 {
    // Linear interpolation between entries in feFuncA's table, then the feFlood opacity.
    (alpha * TRANSFER_SCALE).min(1.0) * FLOOD_OPACITY
}

#[allow(clippy::too_many_arguments)]
fn rasterize(
    blocks: &[&layout::PlacedBlock],
    occluders: &[&layout::PlacedBlock],
    view: View,
    pixels_per_point: f32,
    raster_rect: Rect,
    visible: Rect,
    kernel: &[f32],
    sigma: f32,
    color: Color32,
    filter: StackFilter,
) -> Option<(Rect, Rect, ColorImage)> {
    let min = (raster_rect.min.to_vec2() * pixels_per_point).floor();
    let max = (raster_rect.max.to_vec2() * pixels_per_point).ceil();
    let width = (max.x - min.x) as usize;
    let height = (max.y - min.y) as usize;
    let full_rect = Rect::from_min_max(
        (min / pixels_per_point).to_pos2(),
        (max / pixels_per_point).to_pos2(),
    );
    let rect = visible.intersect(full_rect);
    if !rect.is_positive() {
        return None;
    }
    let uv = Rect::from_min_max(
        ((rect.min - full_rect.min) / full_rect.size()).to_pos2(),
        ((rect.max - full_rect.min) / full_rect.size()).to_pos2(),
    );
    let mut mask = vec![0.0; width * height];
    rasterize_paths(
        &mut mask,
        width,
        blocks.iter().copied(),
        view,
        pixels_per_point,
        min,
        filter != StackFilter::Glow,
    );
    // editor-stepping/highlighter.js:86–90 composites SourceGraphic over the glow.
    // Paths later in SVG paint order likewise cover the filtered path.
    let coverage = if filter == StackFilter::PathGlow {
        let mut coverage = mask.clone();
        rasterize_paths(
            &mut coverage,
            width,
            occluders.iter().copied(),
            view,
            pixels_per_point,
            min,
            true,
        );
        coverage
    } else {
        Vec::new()
    };

    if filter == StackFilter::DragShadow {
        // ドラッグの影は柔らかい輪郭だけなので、箱ぼかしを3回重ねた近似で足りる。
        // 画素ごとの畳み込みより桁違いに速い。
        blur_gaussian_box3(&mut mask, width, box_radius_for_sigma(sigma));
    } else {
        let mut horizontal = vec![0.0; mask.len()];
        blur_axis(&mask, &mut horizontal, width, kernel, true);
        blur_axis(&horizontal, &mut mask, width, kernel, false);
    }
    let pixels = mask
        .into_iter()
        .enumerate()
        .map(|(index, alpha)| {
            let alpha = match filter {
                StackFilter::Glow => transfer_alpha(alpha),
                StackFilter::PathGlow => transfer_alpha(alpha) * (1.0 - coverage[index]),
                // SourceAlpha, followed by a linear feFuncA (core/block_drag_surface.js:149–164).
                StackFilter::DragShadow => alpha,
            };
            Color32::from_rgba_unmultiplied(
                color.r(),
                color.g(),
                color.b(),
                (alpha * f32::from(color.a())).round() as u8,
            )
        })
        .collect();
    Some((rect, uv, ColorImage::new([width, height], pixels)))
}

fn rasterize_paths<'a>(
    mask: &mut [f32],
    width: usize,
    blocks: impl Iterator<Item = &'a layout::PlacedBlock>,
    view: View,
    pixels_per_point: f32,
    min: Vec2,
    include_stroke: bool,
) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut scratch = geometry::TriangulateScratch::default();
    for block in blocks {
        vertices.clear();
        indices.clear();
        geometry::triangulate_outline(
            &block.measure.outline,
            block.at.to_vec2(),
            Color32::WHITE,
            Stroke::new(PATH_STROKE, Color32::WHITE),
            &mut vertices,
            &mut indices,
            &mut scratch,
        );
        let (triangles, _) = indices.as_chunks::<3>();
        for &triangle in triangles {
            let vertices = triangle.map(|i| vertices[i as usize]);
            let is_fringe = |vertex: &geometry::SolidVertex| {
                let [role, aa] = vertex.extrude;
                let fill = role == 0.0 || role == geometry::AA_FILL_INSET;
                let stroke_core = role.abs() == PATH_STROKE && aa == 0.0;
                !(fill || (include_stroke && stroke_core))
            };
            if vertices.iter().any(is_fringe) {
                continue;
            }
            let points = vertices.map(|vertex| {
                // Keep exact fill bounds and the centered SVG stroke for filters that consume the full path.
                let half_stroke = if vertex.extrude[0].abs() == PATH_STROKE {
                    vertex.extrude[0] * 0.5
                } else {
                    0.0
                };
                let at = view.point(pos2(
                    vertex.pos[0] + vertex.normal[0] * half_stroke,
                    vertex.pos[1] + vertex.normal[1] * half_stroke,
                ));
                (at.to_vec2() * pixels_per_point - min).to_pos2()
            });
            rasterize_triangle(mask, width, points);
        }
    }

}

fn rasterize_triangle(mask: &mut [f32], width: usize, [a, b, c]: [Pos2; 3]) {
    let pixel = |pos: f32| (pos - 0.5).ceil() as usize;
    let first_y = pixel(a.y.min(b.y).min(c.y));
    let end_y = pixel(a.y.max(b.y).max(c.y)).min(mask.len() / width);
    for y in first_y..end_y {
        let sample_y = y as f32 + 0.5;
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        for (start, end) in [(a, b), (b, c), (c, a)] {
            if sample_y >= start.y.min(end.y) && sample_y < start.y.max(end.y) {
                let x = start.x + (end.x - start.x) * (sample_y - start.y) / (end.y - start.y);
                left = left.min(x);
                right = right.max(x);
            }
        }
        let x0 = pixel(left).min(width);
        let x1 = pixel(right).min(width).max(x0);
        mask[y * width + x0..y * width + x1].fill(1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_transfer_saturates_the_first_sixteenth() {
        assert_eq!(transfer_alpha(0.0), 0.0);
        assert_eq!(transfer_alpha(1.0 / (2.0 * TRANSFER_SCALE)), 0.5);
        assert_eq!(transfer_alpha(1.0 / TRANSFER_SCALE), 1.0);
        assert_eq!(transfer_alpha(1.0), FLOOD_OPACITY);
    }

    #[test]
    fn moving_drag_overlay_reuses_shadow_texture_across_viewport_edges() {
        let color = Color32::from_black_alpha(128);
        let outline = geometry::Outline {
            size: vec2(80.0, 40.0),
            shape: crate::definitions::Shape::Stack,
            mouths: Vec::new(),
            define_hat: false,
            rtl: false,
            scale: rw_addons::theme::ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: geometry::Flatten::CANONICAL,
        };
        let bounds = outline.bounds();
        let block = layout::PlacedBlock {
            id: "block".into(),
            at: Pos2::ZERO,
            bounds,
            ink: bounds,
            index_range: 0..0,
            path_vertices: 0..0,
            run_range: 0..0,
            image_range: 0..0,
            measure: Arc::new(layout::Measure {
                outline,
                cat_flick_outlines: None,
                colors: [color; 3],
                quaternary: color,
                arrow_color: color,
                empty_color: color,
                decorations: Vec::new(),
                fields: Vec::new(),
                ports: Vec::new(),
                children: Vec::new(),
                empty: Vec::new(),
                stack_height: 40.0,
                stack_width: 80.0,
                tail_has_next: true,
            }),
            fingerprint: 0,
            tertiary: color,
        };
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui
                .painter()
                .with_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
            let mut cache = None;
            let origin = pos2(720.0, 140.0);
            let view = View { origin, zoom: 1.0 };
            let shape = StackGlow::shape(
                &mut cache,
                &painter,
                view,
                color,
                StackFilter::DragShadow,
                std::iter::once(&block),
                &[],
            )
            .unwrap();
            let rect = shape.visual_bounding_rect();
            let cached = cache.as_mut().unwrap();
            let texture = cached.texture.id();
            for frame in 1..=100 {
                let delta = vec2(frame as f32, frame as f32);
                let moved = cached
                    .translated_drag_shape(
                        &painter,
                        View {
                            origin: origin + delta,
                            ..view
                        },
                        color,
                    )
                    .unwrap();
                assert_eq!(texture, cached.texture.id());
                assert_eq!(moved.visual_bounding_rect(), rect.translate(delta));
            }
            assert!(
                cached
                    .translated_drag_shape(&painter, View { zoom: 2.0, ..view }, color)
                    .is_none()
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn glow_scales_with_zoom_like_the_svg_filter() {
        // The `feGaussianBlur` sits inside the `scale(zoom)`-transformed canvas and
        // `updateStackGlowScale_` (core/workspace_svg.js:1949-1956) has no caller, so its
        // `stdDeviation: 4` (core/colours.js:112) is 4 *workspace* units: the glow is 4 × zoom CSS
        // px wide on screen. Pinning it to 4 screen px made it a fat blob at the minimum zoom
        // (bug #1208), which is what the previous version of this test asserted.
        assert_eq!(StackFilter::Glow.sigma(), SIGMA);
        assert_eq!(StackFilter::DragShadow.sigma(), DRAG_SIGMA);
        // Device-pixel sigma for the canonical zooms at DPR 1: the blur stays proportional to the
        // workspace scale, so min zoom gets a hairline and 3× gets a wide halo.
        let device = |zoom: f32, ppp: f32| StackFilter::Glow.sigma() * zoom * ppp;
        assert!((device(0.3, 1.0) - 1.2).abs() < 1e-4);
        assert!((device(0.675, 1.0) - 2.7).abs() < 1e-4);
        assert!((device(3.0, 1.0) - 12.0).abs() < 1e-4);
        assert!((device(3.0, 2.0) - 24.0).abs() < 1e-4);
        assert!(
            device(0.3, 1.0) < device(0.675, 1.0) && device(0.675, 1.0) < device(3.0, 1.0),
            "the glow must grow with the zoom, not stay a constant screen size"
        );

        let width = 128;
        let mut mask = vec![0.0; width * width];
        for y in [32.0, 64.0] {
            let a = pos2(32.0, y);
            let b = pos2(96.0, y);
            let c = pos2(96.0, y + 32.0);
            let d = pos2(32.0, y + 32.0);
            rasterize_triangle(&mut mask, width, [a, b, c]);
            rasterize_triangle(&mut mask, width, [a, c, d]);
        }
        let sigma = 4.0;
        let kernel = gaussian_kernel(sigma, kernel_radius(sigma));
        let mut intermediate = vec![0.0; mask.len()];
        let mut blurred = vec![0.0; mask.len()];
        blur_axis(&mask, &mut intermediate, width, &kernel, true);
        blur_axis(&intermediate, &mut blurred, width, &kernel, false);
        assert_eq!(transfer_alpha(blurred[64 * width + 64]), 1.0);
        for x in 20..32 {
            let seam = 64 * width + x;
            assert!((blurred[seam] - intermediate[seam]).abs() < 0.001);
        }
        // At sigma 4 the half-plane reaches half coverage ~4.5 px out and is opaque by ~6 px.
        assert!(transfer_alpha(blurred[64 * width + 27]) > 0.5);
        assert!(transfer_alpha(blurred[64 * width + 22]) < 0.5);
        assert!(transfer_alpha(blurred[64 * width + 20]) > 0.0);
    }

    #[test]
    fn drag_shadow_box_blur_keeps_a_step_edge_soft() {
        let width = 64;
        let mut mask = vec![0.0; width * width];
        for row in mask.chunks_mut(width) {
            row[32..].fill(1.0);
        }
        blur_gaussian_box3(&mut mask, width, box_radius_for_sigma(4.0));
        assert!(mask[32 * width + 50] > 0.99, "面の中は 1 のまま: {}", mask[32 * width + 50]);
        assert!(mask[32 * width + 14] < 0.01, "遠くは 0 のまま: {}", mask[32 * width + 14]);
        let edge = mask[32 * width + 32];
        assert!((0.3..0.7).contains(&edge), "境目は半分程度: {edge}");
    }
}
