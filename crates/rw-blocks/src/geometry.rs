// Vertical outline geometry derived from Scratch Blocks, core/block_render_svg_vertical.js.
// Copyright 2012 Google Inc. Licensed under the Apache License, Version 2.0.

use bytemuck::{Pod, Zeroable};
use egui::{Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use rw_addons::theme::ShapeScale;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::definitions::Shape;

pub(crate) const GRID_UNIT: f32 = 4.0; // scratch-blocks/core/block_render_svg_vertical.js:39
pub(crate) const PADDING: f32 = 2.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:45 (SEP_SPACE_X)
pub(crate) const STACK_WIDTH: f32 = 16.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:57 (MIN_BLOCK_X)
pub(crate) const REPORTER_WIDTH: f32 = 12.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:63 (MIN_BLOCK_X_OUTPUT)
pub(crate) const SHADOW_WIDTH: f32 = 10.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:69 (MIN_BLOCK_X_SHADOW_OUTPUT)
pub(crate) const STACK_HEIGHT: f32 = 12.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:75 (MIN_BLOCK_Y)
pub(crate) const MOUTH_FOOT: f32 = 8.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:81 (EXTRA_STATEMENT_ROW_Y)
pub(crate) const MOUTH_WIDTH: f32 = 40.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:87 (MIN_BLOCK_X_WITH_STATEMENT)
pub(crate) const SHADOW_HEIGHT: f32 = 8.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:94 (MIN_BLOCK_Y_SINGLE_FIELD_OUTPUT)
pub(crate) const REPORTER_HEIGHT: f32 = 10.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:100 (MIN_BLOCK_Y_REPORTER)
pub(crate) const MOUTH_HEIGHT: f32 = 6.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:106 (MIN_STATEMENT_INPUT_HEIGHT)
pub(crate) const NOTCH: f32 = 8.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:112 (NOTCH_WIDTH)
pub(crate) const NOTCH_HEIGHT: f32 = 2.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:118
pub(crate) const CORNER: f32 = 1.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:124 (CORNER_RADIUS)
pub(crate) const MOUTH_EDGE: f32 = 4.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:130 (STATEMENT_INPUT_EDGE_WIDTH)
pub(crate) const STATEMENT_INPUT_INNER_SPACE: f32 = 2.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:136
pub(crate) const HAT_HEIGHT: f32 = 16.0; // scratch-blocks/core/block_render_svg_vertical.js:142 (START_HAT_HEIGHT)
pub(crate) const ICON_SEPARATOR_HEIGHT: f32 = 10.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:149
pub(crate) const START_HAT_WIDTH: f32 = 96.0; // scratch-blocks/core/block_render_svg_vertical.js:155 (START_HAT_PATH)
// Peak y of cubic START_HAT_PATH `c 25,-22 71,-22 96,0` at t=0.5: 0.75 * 22 = 16.5 (block_render_svg_vertical.js:155)
pub(crate) const HAT_PEAK: f32 = 16.5;
pub(crate) const START_HAT_MIN_WIDTH: f32 = 100.0; // scratch-blocks/core/block_render_svg_vertical.js:1141
pub(crate) const NOTCH_START_PADDING: f32 = 3.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:189
pub(crate) const NOTCH_PATH_SPAN: f32 = 9.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:161-169 (4+4+4+12+4+4+4 = 36)
pub(crate) const CAT_HAT_HEIGHT: f32 = 31.0; // scratch-gui/src/addons/addons/cat-blocks/userscript.js:13
/// Min/max of each pink ear pad in `ears.svg` view-box units.
///
/// The two `path` elements of `ears.svg` are the authored `ear`/`ear2` outlines from
/// `cat-blocks/userscript.js:88-107`. Each spans `y -24.10..-8.11` and is roughly 11 units wide,
/// so the pads occupy only the top third of the 96x31 hat box. Hover has to be tested against
/// the pads, not the whole hat: `svgFace_` (the eyes, `y -6.7..0.1`) sits below them, and in the
/// reference only `ear.addEventListener('mouseenter')` / `ear2.addEventListener('mouseenter')`
/// (`userscript.js:139,167`) flick an ear. Treating the hat box as the hit region made hovering an
/// eye flick its ear, which is bug #33.
pub(crate) const CAT_EAR_LEFT_X: [f32; 2] = [11.60, 22.80];
pub(crate) const CAT_EAR_RIGHT_X: [f32; 2] = [72.77, 83.90];
pub(crate) const CAT_EAR_Y: [f32; 2] = [-24.10, -8.11];
// Minimum y of the ear cubics, rounded outward to 0.001 px.
// scratch-gui/src/addons/addons/cat-blocks/userscript.js:15-19 (START_HAT_PATH)
const CAT_HAT_TOP: f32 = -31.151;
// scratch-gui/src/addons/addons/cat-blocks/userscript.js:21-24 (TOP_LEFT_CORNER_DEFINE_HAT)
const CAT_DEFINE_HAT_TOP: f32 = -31.253;
pub(crate) const INPUT_SHAPE_HEXAGONAL_WIDTH: f32 = 12.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:276
pub(crate) const INPUT_SHAPE_SQUARE_WIDTH: f32 = 10.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:297
pub(crate) const INPUT_SHAPE_ROUND_WIDTH: f32 = 12.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:318
pub(crate) const SOCKET_HEIGHT: f32 = 8.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:324 (INPUT_SHAPE_HEIGHT)
pub(crate) const FIELD_HEIGHT: f32 = 8.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:330
pub(crate) const FIELD_WIDTH: f32 = 6.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:336
pub(crate) const EDITABLE_FIELD_PADDING: f32 = 6.0; // scratch-blocks/core/block_render_svg_vertical.js:342
pub(crate) const BOX_FIELD_PADDING: f32 = 2.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:348
pub(crate) const DROPDOWN_ARROW_PADDING: f32 = 2.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:354
pub(crate) const FIELD_WIDTH_MIN_EDIT: f32 = 8.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:360
pub(crate) const FIELD_HEIGHT_MAX_EDIT: f32 = FIELD_HEIGHT; // scratch-blocks/core/block_render_svg_vertical.js:372
pub(crate) const FIELD_TOP_PADDING: f32 = 0.5 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:378
pub(crate) const TEXT_FIELD_CORNER_RADIUS: f32 = 1.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:390
pub(crate) const INPUT_AND_FIELD_MIN_X: f32 = 12.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:409
pub(crate) const INLINE_PADDING_Y: f32 = 1.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:415
// 12pt CSS font-size = 16px at 96dpi (scratch-blocks/core/css.js:471,724; block_render_svg_vertical.js:421,427)
pub(crate) const FIELD_TEXT_FONT_SIZE: f32 = 16.0;
pub(crate) const FIELD_DROPDOWN_ARROW_SIZE: f32 = 12.0; // scratch-blocks/core/field_dropdown.js:125
pub(crate) const FIELD_DROPDOWN_ARROW_Y: f32 = 11.0; // scratch-blocks/core/field_dropdown.js:129
pub(crate) const DEFINE_HAT_CORNER_RADIUS: f32 = 5.0 * GRID_UNIT; // scratch-blocks/core/block_render_svg_vertical.js:473

/// `SolidVertex.extrude.x` discriminator for the WebGPU analytic edge-coverage roles
/// (`blocks.wgsl` `vs_main`). Stroke-ring vertices carry the stroke width in world units, with the
/// sign selecting the ring side, so the fill roles need sentinels that can never collide with a
/// (sign-flipped) stroke width: the statement/hat renders never exceed a few world units.
pub(crate) const AA_FILL_INSET: f32 = -100.0;
pub(crate) const AA_FILL_FRINGE: f32 = -200.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockMetrics {
    pub scale: ShapeScale,
    pub padding: f32,
    pub stack_width: f32,
    pub stack_height: f32,
    pub reporter_width: f32,
    pub reporter_height: f32,
    pub shadow_width: f32,
    pub shadow_height: f32,
    pub mouth_width: f32,
    pub mouth_height: f32,
    pub mouth_foot: f32,
    pub mouth_edge: f32,
    pub notch: f32,
    pub notch_height: f32,
    pub socket_height: f32,
    pub row_padding: f32,
    /// `FIELD_WIDTH` after `applyChanges` (`custom-block-shape/userscript.js:149`):
    /// `6×GRID_UNIT×min(multiplier,1) + 10×GRID_UNIT×max(multiplier-1,0)`.
    pub field_width: f32,
    pub field_height: f32,
    pub editable_field_padding: f32,
    pub box_field_padding: f32,
    pub dropdown_arrow_padding: f32,
    pub field_width_min_edit: f32,
    pub input_and_field_min_x: f32,
}

impl From<ShapeScale> for BlockMetrics {
    fn from(scale: ShapeScale) -> Self {
        let p = scale.padding;
        let n = scale.notch;
        Self {
            scale,
            padding: PADDING * p,
            stack_width: STACK_WIDTH * p,
            stack_height: STACK_HEIGHT * p,
            reporter_width: REPORTER_WIDTH * p,
            reporter_height: REPORTER_HEIGHT * p,
            shadow_width: SHADOW_WIDTH * p,
            shadow_height: SHADOW_HEIGHT * p,
            mouth_width: MOUTH_WIDTH * p,
            mouth_height: MOUTH_HEIGHT * p,
            mouth_foot: MOUTH_FOOT * p,
            mouth_edge: MOUTH_EDGE * p,
            notch: NOTCH * p,
            // custom-block-shape/userscript.js:32 (`2 * GRID_UNIT * multiplier * notchSize`)
            notch_height: NOTCH_HEIGHT * p * n,
            socket_height: SOCKET_HEIGHT * p,
            row_padding: 2.0 * INLINE_PADDING_Y * p, // scratch-blocks/core/block_render_svg_vertical.js:849
            // custom-block-shape/userscript.js:148-155,149
            field_width: 6.0 * GRID_UNIT * p.min(1.0) + 10.0 * GRID_UNIT * (p - 1.0).max(0.0),
            field_height: FIELD_HEIGHT * p,
            editable_field_padding: EDITABLE_FIELD_PADDING * p,
            box_field_padding: BOX_FIELD_PADDING * p,
            dropdown_arrow_padding: DROPDOWN_ARROW_PADDING * p,
            field_width_min_edit: FIELD_WIDTH_MIN_EDIT * p,
            input_and_field_min_x: INPUT_AND_FIELD_MIN_X * p,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct SolidVertex {
    pub pos: [f32; 2],
    pub normal: [f32; 2],
    pub extrude: [f32; 2],
    pub color: [u8; 4],
}

impl SolidVertex {
    #[inline]
    pub fn solid(pos: [f32; 2], color: [u8; 4]) -> Self {
        Self {
            pos,
            normal: [0.0, 0.0],
            extrude: [0.0, 0.0],
            color,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Mouth {
    pub top: f32,
    pub height: f32,
    pub edge: f32,
    pub bottom_notch: bool,
}

/// Largest chord error allowed when flattening an authored curve, in **device pixels**.
///
/// scratch-blocks renders the authored SVG path through the browser's own rasterizer, so a corner
/// or input cap is a true circular arc at every zoom. RustWarp bakes the path into triangles once,
/// so the subdivision has to follow the on-screen radius: [`Flatten::arc_segments`] keeps the
/// sagitta of every chord below this many device pixels, which is well inside a pixel's coverage
/// (Skia resolves a 1px band over ±0.5 px, so 0.05 px of chord error is invisible while the ~1 px
/// sagitta of the old fixed 5-6 segments per quarter circle was the polygon bug #1208 reported).
pub(crate) const FLATTEN_TOLERANCE_PX: f32 = 0.05;

/// On-screen pixels per workspace unit, used to subdivide authored curves.
///
/// The workspace scales like scratch-blocks' SVG `scale(zoom)` (`core/workspace_svg.js:878-880`)
/// and the page rasterizes at `devicePixelRatio`, so one world unit covers `zoom * ppp` device
/// pixels. Values are quantized to a 1.25× ladder by [`Flatten::quantize`] so a continuous zoom
/// only rebuilds the baked geometry a handful of times instead of on every wheel event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Flatten {
    pub px_per_wu: f32,
}

impl Flatten {
    /// The default workspace zoom (`scratch-gui/src/lib/layout-constants.js:39`) at DPR 1.
    pub const CANONICAL: Self = Self { px_per_wu: 0.675 };
    /// Ratio between two subdivision buckets. Chord error grows with the square of the segment
    /// length, so a 1.25× step keeps a rebaked path within `1.25² = 1.5625 ×`
    /// [`FLATTEN_TOLERANCE_PX`] (0.078 device px) of the true arc.
    const BUCKET_RATIO: f32 = 1.25;

    pub fn new(zoom: f32, pixels_per_point: f32) -> Self {
        let px_per_wu = (zoom * pixels_per_point).max(0.01);
        Self {
            px_per_wu: Self::quantize(px_per_wu),
        }
    }

    /// Round `px_per_wu` up to the next bucket so cached geometry is never coarser than needed.
    fn quantize(px_per_wu: f32) -> f32 {
        let l = px_per_wu.max(1e-3).ln();
        let step = Self::BUCKET_RATIO.ln();
        (step * (l / step).ceil()).exp()
    }

    /// Number of chords covering `sweep` radians of a circle with world `radius`.
    ///
    /// The chord sagitta is `r·(1 − cos(θ/2n))`, so `n = θ / (2·asin(sqrt(tol/(2r))))` keeps it at
    /// or below `tol`.
    pub(crate) fn arc_segments(self, radius: f32, sweep: f32) -> usize {
        let r = (radius * self.px_per_wu).abs();
        if !r.is_finite() || r <= FLATTEN_TOLERANCE_PX {
            return 2;
        }
        let step = 2.0 * (FLATTEN_TOLERANCE_PX / (2.0 * r)).sqrt().min(1.0).asin();
        if step <= 1e-5 {
            return 256;
        }
        // The cap only guards against a degenerate radius; at max zoom (3 × ppp 3) a 16wu
        // reporter cap needs ~120 chords for the 0.05px tolerance, so 64 would facet it.
        ((sweep.abs() / step).ceil() as usize).clamp(2, 256)
    }

    /// Number of chords for a cubic Bézier, from its second-difference control polygon.
    ///
    /// A cubic's maximum deviation from its chord chain over `n` uniform segments is bounded by
    /// `(3/4)·D/n²`, where `D` is the larger second difference of the control points (Wang's
    /// formula, `n = sqrt(0.75·D/tol)`).
    pub(crate) fn cubic_segments(self, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2) -> usize {
        let dd =
            |a: Pos2, b: Pos2, c: Pos2| (a.to_vec2() - b.to_vec2() * 2.0 + c.to_vec2()).length();
        let d = dd(p0, p1, p2).max(dd(p1, p2, p3)) * self.px_per_wu;
        if !d.is_finite() || d <= 1e-6 {
            return 1;
        }
        ((0.75 * d / FLATTEN_TOLERANCE_PX).sqrt().ceil() as usize).clamp(1, 256)
    }
}

/// Which cat-block hat variant an outline draws.
///
/// `cat-blocks/userscript.js:98-108,118-182` builds the hat body from an up/down pair per ear and
/// flips one ear at a time for 50 ms on that ear's `mouseenter`. `Up` is the resting shape; the
/// other variants are the per-ear flick frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CatEars {
    Up,
    LeftDown,
    RightDown,
}

impl CatEars {
    pub fn is_cat(self) -> bool {
        true
    }

    pub fn left_down(self) -> bool {
        matches!(self, Self::LeftDown)
    }

    pub fn right_down(self) -> bool {
        matches!(self, Self::RightDown)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Outline {
    pub size: Vec2,
    pub shape: Shape,
    pub mouths: Vec<Mouth>,
    pub define_hat: bool,
    pub rtl: bool,
    pub scale: ShapeScale,
    /// `Some` for a cat-block hat (`cat-blocks` addon); `None` otherwise.
    pub cat_ears: Option<CatEars>,
    /// On-screen scale the outline's curves are flattened for (see [`Flatten`]).
    pub flatten: Flatten,
}

impl Default for Outline {
    fn default() -> Self {
        Self {
            size: Vec2::ZERO,
            shape: Shape::Stack,
            mouths: Vec::new(),
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        }
    }
}

impl Outline {
    pub fn bounds(&self) -> Rect {
        let top = if self.define_hat {
            if self.cat_ears.is_some() {
                CAT_DEFINE_HAT_TOP
            } else {
                -DEFINE_HAT_CORNER_RADIUS
            }
        } else if self.shape == Shape::Hat {
            if self.cat_ears.is_some() {
                CAT_HAT_TOP
            } else {
                -HAT_PEAK
            }
        } else {
            0.0
        };
        let bottom = self.size.y
            + if self.shape.next() {
                NOTCH_HEIGHT * self.scale.notch
            } else {
                0.0
            };
        Rect::from_min_max(pos2(0.0, top), pos2(self.size.x, bottom))
    }

    /// Fast O(1) analytic point-in-outline test without allocating polygon vertices.
    pub fn hit(&self, point: Pos2) -> bool {
        if !self.bounds().contains(point) {
            return false;
        }
        if self.cat_ears.is_some() && point.y < 0.0 {
            return hit(&self.points(), point);
        }
        let point = if self.rtl {
            pos2(self.size.x - point.x, point.y)
        } else {
            point
        };
        let Vec2 { x: w, y: h } = self.size;
        let r = h * 0.5;
        match self.shape {
            Shape::Round => {
                if point.y < 0.0 || point.y > h {
                    return false;
                }
                if point.x >= r && point.x <= w - r {
                    return true;
                }
                let cx = if point.x < r { r } else { w - r };
                let dx = point.x - cx;
                let dy = point.y - r;
                dx * dx + dy * dy <= r * r
            }
            Shape::Boolean => {
                if point.y < 0.0 || point.y > h {
                    return false;
                }
                let inset = (point.y - r).abs();
                point.x >= inset && point.x <= w - inset
            }
            Shape::Square => point.x >= 0.0 && point.x <= w && point.y >= 0.0 && point.y <= h,
            _ => {
                if point.x < 0.0 || point.x > w {
                    return false;
                }
                // Check mouth cutouts: anything to the right of `mouth.edge` inside `(mouth.top, mouth.top + mouth.height)` is outside.
                for mouth in &self.mouths {
                    if point.y > mouth.top
                        && point.y < mouth.top + mouth.height
                        && point.x > mouth.edge
                    {
                        return false;
                    }
                }
                if point.y < 0.0 {
                    if self.define_hat {
                        return point.y >= -DEFINE_HAT_CORNER_RADIUS;
                    }
                    if self.shape == Shape::Hat {
                        return point.x <= START_HAT_WIDTH;
                    }
                    return false;
                }
                if point.y > h {
                    let p = self.scale.padding;
                    // `custom-block-shape/userscript.js:33` keeps NOTCH_START_PADDING at
                    // `3*GRID_UNIT` while the notch path's own x-extent scales by `multiplier`.
                    return self.shape.next()
                        && point.x >= NOTCH_START_PADDING
                        && point.x <= NOTCH_START_PADDING + NOTCH_PATH_SPAN * p;
                }
                true
            }
        }
    }

    pub fn points(&self) -> Vec<Pos2> {
        let mut path = Vec::with_capacity(64);
        self.write_points(&mut path);
        path
    }

    pub fn write_points(&self, path: &mut Vec<Pos2>) {
        path.clear();
        let Vec2 { x: w, y: h } = self.size;
        let radius = h / 2.0;
        match self.shape {
            Shape::Round => {
                path.push(pos2(radius, 0.0));
                arc(
                    path,
                    pos2(w - radius, radius),
                    radius,
                    -FRAC_PI_2,
                    FRAC_PI_2,
                    self.flatten,
                );
                arc(
                    path,
                    pos2(radius, radius),
                    radius,
                    FRAC_PI_2,
                    PI + FRAC_PI_2,
                    self.flatten,
                );
                return;
            }
            Shape::Boolean => {
                path.extend_from_slice(&[
                    pos2(radius, 0.0),
                    pos2(w - radius, 0.0),
                    pos2(w, radius),
                    pos2(w - radius, h),
                    pos2(radius, h),
                    pos2(0.0, radius),
                ]);
                return;
            }
            _ => {}
        }
        let p = self.scale.padding;
        let n = self.scale.notch;
        let corner = (CORNER * self.scale.corner).min(w * 0.5).min(h * 0.5);
        if self.define_hat {
            if let Some(ears) = self.cat_ears {
                define_cat_hat_path(path, ears, self.flatten);
                // scratch-blocks/core/block_render_svg_vertical.js:1632-1633
                let end_x = path[path.len() - 1].x;
                let radius = DEFINE_HAT_CORNER_RADIUS.min((w - end_x).max(0.0));
                if radius > 0.0 {
                    arc(
                        path,
                        pos2(w - radius, radius - DEFINE_HAT_CORNER_RADIUS),
                        radius,
                        -FRAC_PI_2,
                        0.0,
                        self.flatten,
                    );
                } else {
                    path.push(pos2(w, -DEFINE_HAT_CORNER_RADIUS));
                }
            } else {
                arc(
                    path,
                    pos2(DEFINE_HAT_CORNER_RADIUS, 0.0),
                    DEFINE_HAT_CORNER_RADIUS,
                    PI,
                    PI + FRAC_PI_2,
                    self.flatten,
                );
                arc(
                    path,
                    pos2(w - DEFINE_HAT_CORNER_RADIUS, 0.0),
                    DEFINE_HAT_CORNER_RADIUS,
                    -FRAC_PI_2,
                    0.0,
                    self.flatten,
                );
            }
        } else {
            if self.shape == Shape::Hat {
                if let Some(ears) = self.cat_ears {
                    cat_hat_path(path, ears, self.flatten);
                } else {
                    path.push(Pos2::ZERO);
                    // START_HAT_PATH = 'c 25,-22 71,-22 96,0' (scratch-blocks/core/block_render_svg_vertical.js:155)
                    cubic(
                        path,
                        pos2(25.0, -22.0),
                        pos2(71.0, -22.0),
                        pos2(START_HAT_WIDTH, 0.0),
                        self.flatten,
                    );
                }
            } else if corner > 0.01 {
                arc(
                    path,
                    pos2(corner, corner),
                    corner,
                    PI,
                    PI + FRAC_PI_2,
                    self.flatten,
                );
            } else {
                path.push(Pos2::ZERO);
            }
            if self.shape.previous() {
                notch_scaled(
                    path,
                    pos2(NOTCH_START_PADDING, 0.0),
                    1.0,
                    p,
                    n,
                    self.flatten,
                );
            }
            if corner > 0.01 {
                arc(
                    path,
                    pos2(w - corner, corner),
                    corner,
                    -FRAC_PI_2,
                    0.0,
                    self.flatten,
                );
            } else {
                path.push(pos2(w, 0.0));
            }
        }
        // Statement notch X = edge + CORNER + STATEMENT_INPUT_INNER_SPACE + NOTCH_PATH_SPAN
        // (scratch-blocks/core/block_render_svg_vertical.js:1555-1579)
        let mouth_notch_start = if self.scale.custom {
            // scratch-gui addons/addons/custom-block-shape/userscript.js:237
            corner + GRID_UNIT * (2.8 - 0.9 * self.scale.corner)
        } else {
            CORNER + STATEMENT_INPUT_INNER_SPACE
        };
        let mouth_notch_end = mouth_notch_start + NOTCH_PATH_SPAN * p;
        for mouth in &self.mouths {
            let y = mouth.top;
            let end = y + mouth.height;
            let edge = mouth.edge;
            let mc = corner.min(mouth.height * 0.5);
            if mc > 0.01 {
                arc(path, pos2(w - mc, y - mc), mc, 0.0, FRAC_PI_2, self.flatten);
            } else {
                path.push(pos2(w, y));
            }
            notch_scaled(
                path,
                pos2(edge + mouth_notch_end, y),
                -1.0,
                p,
                n,
                self.flatten,
            );
            if mc > 0.01 {
                arc(
                    path,
                    pos2(edge + mc, y + mc),
                    mc,
                    -FRAC_PI_2,
                    -PI,
                    self.flatten,
                );
                arc(
                    path,
                    pos2(edge + mc, end - mc),
                    mc,
                    PI,
                    FRAC_PI_2,
                    self.flatten,
                );
            } else {
                path.push(pos2(edge, y));
                path.push(pos2(edge, end));
            }
            if mouth.bottom_notch {
                notch_scaled(
                    path,
                    pos2(edge + mouth_notch_start, end),
                    1.0,
                    p,
                    n,
                    self.flatten,
                );
            }
            if mc > 0.01 {
                arc(
                    path,
                    pos2(w - mc, end + mc),
                    mc,
                    -FRAC_PI_2,
                    0.0,
                    self.flatten,
                );
            } else {
                path.push(pos2(w, end));
            }
        }
        if corner > 0.01 {
            arc(
                path,
                pos2(w - corner, h - corner),
                corner,
                0.0,
                FRAC_PI_2,
                self.flatten,
            );
        } else {
            path.push(pos2(w, h));
        }
        if self.shape.next() {
            notch_scaled(
                path,
                pos2((NOTCH_START_PADDING + NOTCH_PATH_SPAN) * p, h),
                -1.0,
                p,
                n,
                self.flatten,
            );
        }
        if corner > 0.01 {
            arc(
                path,
                pos2(corner, h - corner),
                corner,
                FRAC_PI_2,
                PI,
                self.flatten,
            );
        } else {
            path.push(pos2(0.0, h));
        }
        if self.rtl {
            for pt in path.iter_mut() {
                pt.x = w - pt.x;
            }
            path.reverse();
        }
    }
}

/// Reusable scratch buffers to achieve zero heap allocations during block triangulation.
#[derive(Default)]
pub(crate) struct TriangulateScratch {
    pub path: Vec<Pos2>,
    pub top: Vec<Pos2>,
    pub bot: Vec<Pos2>,
    pub clean: Vec<Pos2>,
    pub normals: Vec<Vec2>,
    pub top_normals: Vec<Vec2>,
    pub bot_normals: Vec<Vec2>,
}

/// Outward miter normal for the tessellated stroke ring, capped at 2.5 times the half-width.
/// Scratch Blocks inherits SVG's miter join with a limit of 4 and bevel fallback
/// (scratch-blocks/core/css.js:384-386; SVG 2 §13.5.5).
fn miter_normal(n0: Vec2, n1: Vec2) -> Vec2 {
    let bisector = n0 + n1;
    let blen = bisector.length();
    if blen < 1e-4 {
        return n1;
    }
    let b = bisector / blen;
    let denom = b.dot(n1).max(0.25);
    b * (1.0 / denom).min(2.5)
}

/// Outward miter normal at every point of a closed clockwise polygon (Y-down).
fn closed_normals(path: &[Pos2], out: &mut Vec<Vec2>) {
    out.clear();
    let n = path.len();
    if n < 2 {
        out.resize(n, vec2(0.0, -1.0));
        return;
    }
    for i in 0..n {
        let prev = path[(i + n - 1) % n];
        let curr = path[i];
        let next = path[(i + 1) % n];
        let e0 = (curr - prev).normalized();
        let e1 = (next - curr).normalized();
        out.push(miter_normal(vec2(e0.y, -e0.x), vec2(e1.y, -e1.x)));
    }
}

/// Outward normal at every point of an x-increasing chain of one block bar.
///
/// `triangulate_block_fill` builds the bar boundaries as left-to-right chains, so the top chain's
/// outward normal is `(t.y, -t.x)` for the chain direction `t` and the bottom chain's is
/// `(-t.y, t.x)` (scratch-blocks core/block_render_svg_vertical.js:1600-1700 path order).
fn chain_normals(chain: &[Pos2], top: bool, out: &mut Vec<Vec2>) {
    out.clear();
    let n = chain.len();
    if n < 2 {
        out.resize(n, if top { vec2(0.0, -1.0) } else { vec2(0.0, 1.0) });
        return;
    }
    // Direction of the segment starting at `i`, skipping degenerate duplicates.
    let dir_at = |i: usize| -> Vec2 {
        for k in i..n - 1 {
            let d = chain[k + 1] - chain[k];
            if d.length_sq() > 1e-8 {
                return d.normalized();
            }
        }
        for k in (0..i.min(n - 1)).rev() {
            let d = chain[k + 1] - chain[k];
            if d.length_sq() > 1e-8 {
                return d.normalized();
            }
        }
        vec2(1.0, 0.0)
    };
    let normal = |t: Vec2| {
        if top {
            vec2(t.y, -t.x)
        } else {
            vec2(-t.y, t.x)
        }
    };
    for i in 0..n {
        let incoming = normal(dir_at(if i == 0 { 0 } else { i - 1 }));
        let outgoing = normal(dir_at(i.min(n - 2)));
        out.push(miter_normal(incoming, outgoing));
    }
}

/// Directly triangulate a Scratch block outline (fill + optional stroke) into `SolidVertex` / `u32`
/// buffers with zero `lyon_tessellation` overhead and zero per-block heap allocations.
#[allow(clippy::too_many_arguments)]
pub(crate) fn triangulate_outline(
    outline: &Outline,
    offset: Vec2,
    fill: Color32,
    stroke: Stroke,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    scratch: &mut TriangulateScratch,
) {
    #[cfg(test)]
    crate::OUTLINE_BUILDS.with(|count| count.set(count.get() + 1));
    let has_fill = fill != Color32::TRANSPARENT;
    let has_stroke = !stroke.is_empty();
    if !has_fill && !has_stroke {
        return;
    }

    match outline.shape {
        Shape::Round | Shape::Boolean | Shape::Square => {
            outline.write_points(&mut scratch.path);
            if has_fill {
                let shortest = outline.size.x.min(outline.size.y);
                let inset_px = fill_inset_px(shortest, outline.flatten);
                triangulate_convex_fan_inset(
                    &scratch.path,
                    offset,
                    fill,
                    vertices,
                    indices,
                    &mut scratch.clean,
                    &mut scratch.normals,
                    inset_px,
                );
                triangulate_fill_fringe(
                    &scratch.path,
                    offset,
                    fill,
                    inset_px,
                    vertices,
                    indices,
                    &mut scratch.clean,
                    &mut scratch.normals,
                );
            }
            if has_stroke {
                triangulate_stroke_ring(
                    &scratch.path,
                    offset,
                    stroke.width,
                    stroke.color,
                    vertices,
                    indices,
                    &mut scratch.clean,
                );
            }
        }
        _ => {
            // The band decomposition knows the boundary normals, so it gets the analytic fill
            // fringe. Cat-ear and reshaped (addon) outlines fall back to the hard ear-clipped fill.
            let analytic_fill = outline.cat_ears.is_none() && outline.scale == ShapeScale::DEFAULT;
            if has_fill {
                if analytic_fill {
                    triangulate_block_fill(outline, offset, fill, vertices, indices, scratch);
                    outline.write_points(&mut scratch.path);
                    triangulate_fill_fringe(
                        &scratch.path,
                        offset,
                        fill,
                        fill_inset_px(outline.size.x.min(outline.size.y), outline.flatten),
                        vertices,
                        indices,
                        &mut scratch.clean,
                        &mut scratch.normals,
                    );
                } else {
                    outline.write_points(&mut scratch.path);
                    triangulate_earclip(
                        &scratch.path,
                        offset,
                        fill,
                        vertices,
                        indices,
                        &mut scratch.clean,
                    );
                }
            }
            if has_stroke {
                outline.write_points(&mut scratch.path);
                triangulate_stroke_ring(
                    &scratch.path,
                    offset,
                    stroke.width,
                    stroke.color,
                    vertices,
                    indices,
                    &mut scratch.clean,
                );
            }
        }
    }
}

/// General polygon triangulation (ear-clipping fill + analytic stroke ring) used for
/// non-outline custom polygons such as the Make a Block procedure preview.
pub(crate) fn triangulate_polygon_to_egui(
    mesh: &mut egui::Mesh,
    path: &[Pos2],
    offset: Vec2,
    fill: Color32,
    stroke: Stroke,
) {
    let mut verts = Vec::with_capacity(path.len() * 3);
    let mut idxs = Vec::with_capacity(path.len() * 6);
    let mut clean = Vec::with_capacity(path.len());
    if fill != Color32::TRANSPARENT {
        triangulate_earclip(path, offset, fill, &mut verts, &mut idxs, &mut clean);
    }
    if !stroke.is_empty() {
        triangulate_stroke_ring(
            path,
            offset,
            stroke.width,
            stroke.color,
            &mut verts,
            &mut idxs,
            &mut clean,
        );
    }
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend(verts.into_iter().map(|v| {
        // The fill roles carry their own device-pixel reach (`extrude.y`): `AA_FILL_INSET` is the
        // hard interior's inset, `AA_FILL_FRINGE` the analytic edge band; egui has no analytic
        // coverage, so both collapse onto the path and only the opaque interior survives.
        let role = v.extrude[0];
        let (px, py, fringe) = if role <= AA_FILL_FRINGE + 0.5 {
            // Analytic fill fringe: egui cannot evaluate it, so it drops out entirely.
            (v.pos[0], v.pos[1], true)
        } else if role <= AA_FILL_INSET + 0.5 {
            // Hard interior, pulled `extrude.y` device pixels inside; the half-offset copies the
            // single device pixel the GPU path insets by, so the CPU fallback still meets the
            // (now invisible) fringe at the same place.
            (
                v.pos[0] - v.normal[0] * v.extrude[1] * 0.5,
                v.pos[1] - v.normal[1] * v.extrude[1] * 0.5,
                false,
            )
        } else {
            let reach = v.extrude[0] * 0.5 + v.extrude[1] * 0.5;
            (
                v.pos[0] + v.normal[0] * reach,
                v.pos[1] + v.normal[1] * reach,
                v.extrude[1].abs() > 0.5,
            )
        };
        let color = if fringe {
            Color32::TRANSPARENT
        } else {
            Color32::from_rgba_premultiplied(v.color[0], v.color[1], v.color[2], v.color[3])
        };
        egui::epaint::Vertex {
            pos: pos2(px, py),
            uv: egui::epaint::WHITE_UV,
            color,
        }
    }));
    mesh.indices.extend(idxs.into_iter().map(|i| base + i));
}

/// Bake a solid axis-aligned rectangle into the solid geometry batch.
pub(crate) fn push_rect(
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    rect: Rect,
    color: Color32,
) {
    if color == Color32::TRANSPARENT || !rect.is_positive() {
        return;
    }
    let c = color.to_array();
    let base = vertices.len() as u32;
    vertices.extend_from_slice(&[
        SolidVertex::solid([rect.min.x, rect.min.y], c),
        SolidVertex::solid([rect.max.x, rect.min.y], c),
        SolidVertex::solid([rect.max.x, rect.max.y], c),
        SolidVertex::solid([rect.min.x, rect.max.y], c),
    ]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Bake a rounded rectangle (fill + middle stroke) into the solid geometry batch.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_rounded_rect(
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    rect: Rect,
    radius: f32,
    fill: Color32,
    stroke: Stroke,
    scratch: &mut TriangulateScratch,
    flatten: Flatten,
) {
    if !rect.is_positive() {
        return;
    }
    let r = radius
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5)
        .max(0.0);
    scratch.path.clear();
    if r <= 0.01 {
        scratch.path.extend_from_slice(&[
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]);
    } else {
        arc(
            &mut scratch.path,
            pos2(rect.min.x + r, rect.min.y + r),
            r,
            PI,
            PI + FRAC_PI_2,
            flatten,
        );
        arc(
            &mut scratch.path,
            pos2(rect.max.x - r, rect.min.y + r),
            r,
            -FRAC_PI_2,
            0.0,
            flatten,
        );
        arc(
            &mut scratch.path,
            pos2(rect.max.x - r, rect.max.y - r),
            r,
            0.0,
            FRAC_PI_2,
            flatten,
        );
        arc(
            &mut scratch.path,
            pos2(rect.min.x + r, rect.max.y - r),
            r,
            FRAC_PI_2,
            PI,
            flatten,
        );
    }
    if fill != Color32::TRANSPARENT {
        triangulate_convex_fan(&scratch.path, Vec2::ZERO, fill, vertices, indices);
    }
    if !stroke.is_empty() {
        triangulate_stroke_ring(
            &scratch.path,
            Vec2::ZERO,
            stroke.width,
            stroke.color,
            vertices,
            indices,
            &mut scratch.clean,
        );
    }
}

/// Bake the `dropdown-arrow.svg` chevron directly into the solid geometry batch so thousands of
/// dropdown fields require zero image draw calls.
/// Sources: `scratch-blocks/media/dropdown-arrow.svg` (`#fff`),
/// `scratch-blocks/media/dropdown-arrow-dark.svg` (`#575E75`), and
/// `scratch-gui/src/lib/themes/blocks/high-contrast-media/blocks-media/dropdown-arrow.svg` (`#000`).
pub(crate) fn push_dropdown_arrow(
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    rect: Rect,
    opacity: f32,
    arrow_color: Color32,
    flatten: Flatten,
) {
    // `dropdown-arrow.svg` is `width="12.71" height="8.79"`, fitted with aspect-preserving
    // contain inside the field's 12x12 arrow box (scratch-blocks core/field_dropdown.js:125-134).
    // Outer shadow: `<g opacity="0.1" fill="#231f20">`; inner path tinted to match block text
    // color (white by default, #000 under High Contrast, #575E75 on light textField).
    let shadow_col =
        Color32::from_rgba_unmultiplied(0x23, 0x1f, 0x20, (25.5 * opacity).round() as u8);
    triangulate_chevron(
        &dropdown_arrow_path(rect, true, flatten),
        shadow_col,
        vertices,
        indices,
        flatten,
    );
    triangulate_chevron(
        &dropdown_arrow_path(rect, false, flatten),
        arrow_color.gamma_multiply(opacity),
        vertices,
        indices,
        flatten,
    );
}

/// Screen-space outline of `dropdown-arrow.svg`'s shadow or fill path.
pub(crate) fn dropdown_arrow_path(rect: Rect, shadow: bool, flatten: Flatten) -> Vec<Pos2> {
    // `dropdown-arrow.svg` is `width="12.71" height="8.79"`, fitted with aspect-preserving
    // contain inside the field's 12x12 arrow box (scratch-blocks core/field_dropdown.js:125-134).
    let view_box = vec2(12.71, 8.79);
    let scale = (rect.width() / view_box.x).min(rect.height() / view_box.y);
    let ox = rect.center().x - view_box.x * scale * 0.5;
    let oy = rect.center().y - view_box.y * scale * 0.5;
    // Segment count per authored arc/curve, scaled with the chevron's on-screen size: the glyph's
    // largest arc radius is 2.48 view-box units, so the chord count follows `zoom × ppp` like
    // every other authored curve (`Flatten::arc_segments`). The old fixed ten-point polygon
    // collapsed the shallow top curve into a single chord (bug #31) and the 45-degree corners
    // faceted at high zoom (bug #1208).
    let steps = flatten.arc_segments(2.48 * scale, std::f32::consts::FRAC_PI_2);
    let mut path = Vec::with_capacity(2 * 3 * steps + 8);
    dropdown_arrow_outline(&mut path, steps, shadow);
    for point in &mut path {
        *point = pos2(ox + point.x * scale, oy + point.y * scale);
    }
    path
}

/// Fill a convex chevron polygon with the same analytic edge coverage the block outlines get.
///
/// `triangulate_convex_fan` writes untextured vertices (`extrude = 0`), which `fs_main` treats as
/// fully covered, so a chevron baked that way is rasterized on the GPU's triangle grid and its
/// shallow top curve comes out as a staircase — bug #31. The block body instead pairs a
/// one-device-pixel-inset interior with a `AA_FILL_FRINGE` ring that evaluates Skia's area
/// coverage per fragment (geometry.rs `triangulate_fill_fringe`, blocks.wgsl `edge_coverage`).
fn triangulate_chevron(
    poly: &[Pos2],
    color: Color32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    flatten: Flatten,
) {
    let mut clean = Vec::with_capacity(poly.len());
    let mut normals = Vec::with_capacity(poly.len());
    triangulate_convex_fan_inset(
        poly,
        Vec2::ZERO,
        color,
        vertices,
        indices,
        &mut clean,
        &mut normals,
        fill_inset_px(poly_shortest_side(poly), flatten),
    );
    triangulate_fill_fringe(
        poly,
        Vec2::ZERO,
        color,
        fill_inset_px(poly_shortest_side(poly), flatten),
        vertices,
        indices,
        &mut clean,
        &mut normals,
    );
}

/// The authored `dropdown-arrow.svg` outlines in view-box coordinates.
///
/// Both `d` attributes are transcribed verbatim, including the smooth-cubic shorthand: the
/// shadow path's `S11.75,0.46 12,.71` mirrors the previous second control point `(6.36,0)` about
/// the current point `(6.36,0)`, so its first control point is `(11.29,0)` (SVG 2 §9.6).
fn dropdown_arrow_outline(path: &mut Vec<Pos2>, steps: usize, shadow: bool) {
    path.clear();
    if shadow {
        // M12.71,2.44 A2.41,2.41 0 0 1 12,4.16 L8.08,8.08 a2.45,2.45 0 0 1 -3.45,0
        // L0.72,4.16 A2.42,2.42 0 0 1 0,2.44 A2.48,2.48 0 0 1 0.71,.71
        // C1,0.47 1.43,0 6.36,0 S11.75,0.46 12,.71 A2.44,2.44 0 0 1 12.71,2.44 Z
        path.push(pos2(12.71, 2.44));
        svg_arc(path, 2.41, 2.41, false, true, pos2(12.0, 4.16), steps);
        path.push(pos2(8.08, 8.08));
        svg_arc(path, 2.45, 2.45, false, true, pos2(4.63, 8.08), steps);
        path.push(pos2(0.72, 4.16));
        svg_arc(path, 2.42, 2.42, false, true, pos2(0.0, 2.44), steps);
        svg_arc(path, 2.48, 2.48, false, true, pos2(0.71, 0.71), steps);
        // The `C…S…` pair is the glyph's shallow top curve; sample it at the arcs' chord count.
        cubic_steps(
            path,
            pos2(1.0, 0.47),
            pos2(1.43, 0.0),
            pos2(6.36, 0.0),
            steps,
        );
        cubic_steps(
            path,
            pos2(11.29, 0.0),
            pos2(11.75, 0.46),
            pos2(12.0, 0.71),
            steps,
        );
        svg_arc(path, 2.44, 2.44, false, true, pos2(12.71, 2.44), steps);
    } else {
        // M6.36,7.79 a1.43,1.43 0 0 1 -1,-0.42 L1.42,3.45 a1.44,1.44 0 0 1 0,-2
        // c0.56,-0.56 9.31,-0.56 9.87,0 a1.44,1.44 0 0 1 0,2 L7.37,7.37
        // A1.43,1.43 0 0 1 6.36,7.79 Z
        path.push(pos2(6.36, 7.79));
        svg_arc(path, 1.43, 1.43, false, true, pos2(5.36, 7.37), steps);
        path.push(pos2(1.42, 3.45));
        svg_arc(path, 1.44, 1.44, false, true, pos2(1.42, 1.45), steps);
        cubic_steps(
            path,
            pos2(1.98, 0.89),
            pos2(10.73, 0.89),
            pos2(11.29, 1.45),
            steps,
        );
        svg_arc(path, 1.44, 1.44, false, true, pos2(11.29, 3.45), steps);
        path.push(pos2(7.37, 7.37));
        svg_arc(path, 1.43, 1.43, false, true, pos2(6.36, 7.79), steps);
    }
    // The closing `Z` returns to the first point; drop the sampled duplicate so the convex fan
    // gets a strictly convex ring (a repeated endpoint contributes a zero-length edge).
    if path.len() >= 2 && (path[path.len() - 1] - path[0]).length_sq() < 1e-8 {
        path.pop();
    }
}

/// Sample an SVG elliptical arc without x-axis rotation — the `A rx,ry 0 large-arc,sweep x,y`
/// form that `dropdown-arrow.svg` uses — starting at `path.last()`.
///
/// Center parameterisation follows SVG 2 §9.5.1 (implementation notes F.6.5/F.6.6), including
/// the out-of-range radius correction.
fn svg_arc(
    path: &mut Vec<Pos2>,
    rx: f32,
    ry: f32,
    large_arc: bool,
    sweep: bool,
    to: Pos2,
    steps: usize,
) {
    let from = *path.last().expect("arc starts at a point");
    let half = (from.to_vec2() - to.to_vec2()) * 0.5;
    // F.6.6.2: grow the radii when they cannot span the endpoints.
    let lambda = half.x * half.x / (rx * rx) + half.y * half.y / (ry * ry);
    let (rx, ry) = if lambda > 1.0 {
        let grow = lambda.sqrt();
        (rx * grow, ry * grow)
    } else {
        (rx, ry)
    };
    let numerator =
        (rx * rx * ry * ry - rx * rx * half.y * half.y - ry * ry * half.x * half.x).max(0.0);
    let denominator = rx * rx * half.y * half.y + ry * ry * half.x * half.x;
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let factor = sign * (numerator / denominator).sqrt();
    let center_offset = vec2(factor * rx * half.y / ry, -factor * ry * half.x / rx);
    let center = (from.to_vec2() + to.to_vec2()) * 0.5 + center_offset;
    let u = vec2(
        (half.x - center_offset.x) / rx,
        (half.y - center_offset.y) / ry,
    );
    let v = vec2(
        (-half.x - center_offset.x) / rx,
        (-half.y - center_offset.y) / ry,
    );
    let start = u.y.atan2(u.x);
    let mut sweep_angle = (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y);
    if !sweep && sweep_angle > 0.0 {
        sweep_angle -= TAU;
    }
    if sweep && sweep_angle < 0.0 {
        sweep_angle += TAU;
    }
    for step in 1..=steps {
        let angle = start + sweep_angle * step as f32 / steps as f32;
        let (sin, cos) = angle.sin_cos();
        path.push(pos2(center.x + rx * cos, center.y + ry * sin));
    }
}

/// Bake the 5x5 LED matrix field thumbnail directly into the solid geometry batch.
pub(crate) fn push_matrix(
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    origin: Pos2,
    cells: &[bool; 25],
    off: Color32,
    opacity: f32,
) {
    let lit_col = Color32::WHITE.gamma_multiply(opacity);
    let off_col = off.gamma_multiply(opacity);
    for (index, &lit) in cells.iter().enumerate() {
        let col = (index % 5) as f32;
        let row = (index / 5) as f32;
        let cell_min = origin + vec2(1.0 + col * 5.0, 1.0 + row * 5.0);
        push_rect(
            vertices,
            indices,
            Rect::from_min_size(cell_min, Vec2::splat(4.0)),
            if lit { lit_col } else { off_col },
        );
    }
}

fn triangulate_convex_fan(
    path: &[Pos2],
    offset: Vec2,
    color: Color32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
) {
    if path.len() < 3 {
        return;
    }
    let c = color.to_array();
    let base = vertices.len() as u32;
    let mut count = 0u32;
    let mut prev: Option<Pos2> = None;
    for &p in path {
        if prev.is_some_and(|q| (p - q).length_sq() < 1e-6) {
            continue;
        }
        prev = Some(p);
        let wp = p + offset;
        vertices.push(SolidVertex::solid([wp.x, wp.y], c));
        count += 1;
    }
    if count >= 3
        && (pos2(
            vertices[base as usize].pos[0],
            vertices[base as usize].pos[1],
        ) - pos2(
            vertices[(base + count - 1) as usize].pos[0],
            vertices[(base + count - 1) as usize].pos[1],
        ))
        .length_sq()
            < 1e-6
    {
        vertices.pop();
        count -= 1;
    }
    if count < 3 {
        vertices.truncate(base as usize);
        return;
    }
    indices.reserve(((count - 2) * 3) as usize);
    for i in 1..(count - 1) {
        indices.push(base);
        indices.push(base + i);
        indices.push(base + i + 1);
    }
}

/// Filled silhouette with anti-aliased edges: the interior fan is pulled one device pixel inside
/// (`extrude = [AA_FILL_INSET, 0]`, see `vs_main`) and `triangulate_fill_fringe` owns the boundary.
///
/// `inset_px` is the device-pixel inset. It must stay below half the shape's on-screen thickness
/// along each edge normal, otherwise a shape thinner than two device pixels (a field pill at the
/// minimum workspace zoom, bug #1208) has its interior pulled past itself and only the two
/// separately-composited one-pixel fringes remain, which paints it *harder* than its true area
/// coverage. [`fill_inset_px`] computes the bounded value.
fn triangulate_convex_fan_inset(
    path: &[Pos2],
    offset: Vec2,
    color: Color32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    clean: &mut Vec<Pos2>,
    normals: &mut Vec<Vec2>,
    inset_px: f32,
) {
    clean.clear();
    for &p in path {
        if clean.last().is_none_or(|&q| (p - q).length_sq() > 1e-6) {
            clean.push(p);
        }
    }
    if clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_sq() <= 1e-6 {
        clean.pop();
    }
    let n = clean.len();
    if n < 3 {
        return;
    }
    closed_normals(clean.as_slice(), normals);
    let c = color.to_array();
    let base = vertices.len() as u32;
    for i in 0..n {
        let wp = clean[i] + offset;
        let nv = normals[i];
        vertices.push(SolidVertex {
            pos: [wp.x, wp.y],
            normal: [nv.x, nv.y],
            // `extrude.y` is the device-pixel inset for `vs_main`, which also controls how far the
            // inner fringe of `triangulate_fill_fringe` reaches (see `blocks.wgsl` `vs_main`).
            extrude: [AA_FILL_INSET, inset_px],
            color: c,
        });
    }
    indices.reserve((n - 2) * 3);
    for i in 1..(n - 1) {
        indices.extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
    }
}

/// Device-pixel inset for a filled silhouette drawn at `flatten.px_per_wu`.
///
/// The interior is pulled one device pixel inside the path so the neighbouring analytic fringe
/// can own the boundary pixel. A thin shape (a field pill under about two device pixels, which is
/// what the minimum workspace zoom produces) would be pulled past itself, and its two
/// separately-composited fringes would then paint *more* opaque than the true coverage — the
/// "white inputs dominate everything" bug #1208. Cap the inset at a third of the shape's shorter
/// on-screen side so the interior fan always exists; the fringe still resolves the edge.
pub(crate) fn fill_inset_px(shortest_side_wu: f32, flatten: Flatten) -> f32 {
    let on_screen = shortest_side_wu * flatten.px_per_wu;
    (on_screen / 3.0).clamp(0.0, 1.0)
}

/// Shorter axis-aligned side of a polygon's bounding box, in the polygon's own units.
fn poly_shortest_side(poly: &[Pos2]) -> f32 {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for p in poly {
        min = min.min(p.to_vec2());
        max = max.max(p.to_vec2());
    }
    (max - min).x.min((max - min).y)
}

/// One-device-pixel analytic anti-aliasing ring around a block outline: three vertices per path
/// point at +1 px, 0 px and -1 px along the outward normal. `blocks.wgsl` turns the interpolated
/// signed distance into Skia-equivalent area coverage, so a filled edge matches Chromium's SVG
/// `fill` rasterization instead of snapping to the pixel grid.
fn triangulate_fill_fringe(
    path: &[Pos2],
    offset: Vec2,
    color: Color32,
    inset_px: f32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    clean: &mut Vec<Pos2>,
    normals: &mut Vec<Vec2>,
) {
    clean.clear();
    for &p in path {
        if clean.last().is_none_or(|&q| (p - q).length_sq() > 1e-5) {
            clean.push(p);
        }
    }
    while clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_sq() <= 1e-5 {
        clean.pop();
    }
    let n = clean.len();
    if n < 3 {
        return;
    }
    closed_normals(clean.as_slice(), normals);
    let c = color.to_array();
    let base = vertices.len() as u32;
    vertices.reserve(n * 3);
    indices.reserve(n * 12);
    for i in 0..n {
        let p = clean[i] + offset;
        let nv = normals[i];
        // Outer fringe (+1px, coverage 0), the path itself (coverage 0.5) and the inner edge.
        // A normal block reaches 2px inside so it always overlaps the one-pixel-inset hard
        // interior even where a corner's miter normal differs from the chain normal (repainting
        // the same opaque fill twice never shows a seam). A sub-pixel shape instead ends at its
        // own small interior: two half-covered fringes composited over each other anywhere they
        // overlap would paint `a + 0.5(1-a)` — brighter than the shape's true area coverage,
        // which is why thin white fields dominated the minimum-zoom workspace (bug #1208).
        let inner = if inset_px >= 1.0 {
            -2.0
        } else {
            -(inset_px.max(0.0) + 0.5)
        };
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: [nv.x, nv.y],
            extrude: [AA_FILL_FRINGE, 1.0],
            color: c,
        });
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: [nv.x, nv.y],
            extrude: [AA_FILL_FRINGE, 0.0],
            color: c,
        });
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: [nv.x, nv.y],
            extrude: [AA_FILL_FRINGE, inner],
            color: c,
        });
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let a = base + (i * 3) as u32;
        let b = base + (j * 3) as u32;
        for strip in 0..2u32 {
            let sa = a + strip;
            let sb = b + strip;
            indices.extend_from_slice(&[sa, sb, sb + 1, sa, sb + 1, sa + 1]);
        }
    }
}
/// Exact O(V) X-monotone trapezoid slab decomposition for Stack / Hat / Cap / DefineHat / C / E blocks.
fn triangulate_block_fill(
    outline: &Outline,
    offset: Vec2,
    fill: Color32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    scratch: &mut TriangulateScratch,
) {
    let Vec2 { x: w, y: h } = outline.size;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let c = fill.to_array();
    let v_start = vertices.len();
    let i_start = indices.len();

    let flatten = outline.flatten;
    // Per-band inset: a thin block bar must still have an interior (bug #1208, see
    // `fill_inset_px`). The shortest side bounds every band's thickness.
    let inset_px = fill_inset_px(w.min(h), flatten);
    // Build top chain of the first bar (x: 0 -> w)
    scratch.top.clear();
    if outline.define_hat {
        arc(
            &mut scratch.top,
            pos2(DEFINE_HAT_CORNER_RADIUS, 0.0),
            DEFINE_HAT_CORNER_RADIUS,
            PI,
            PI + FRAC_PI_2,
            flatten,
        );
        arc(
            &mut scratch.top,
            pos2(w - DEFINE_HAT_CORNER_RADIUS, 0.0),
            DEFINE_HAT_CORNER_RADIUS,
            -FRAC_PI_2,
            0.0,
            flatten,
        );
    } else {
        if outline.shape == Shape::Hat {
            scratch.top.push(Pos2::ZERO);
            // START_HAT_PATH = 'c 25,-22 71,-22 96,0' (scratch-blocks/core/block_render_svg_vertical.js:155)
            cubic(
                &mut scratch.top,
                pos2(25.0, -22.0),
                pos2(71.0, -22.0),
                pos2(START_HAT_WIDTH, 0.0),
                flatten,
            );
        } else {
            arc(
                &mut scratch.top,
                pos2(CORNER, CORNER),
                CORNER,
                PI,
                PI + FRAC_PI_2,
                flatten,
            );
        }
        if outline.shape.previous() {
            notch(
                &mut scratch.top,
                pos2(NOTCH_START_PADDING, 0.0),
                1.0,
                flatten,
            );
        }
        arc(
            &mut scratch.top,
            pos2(w - CORNER, CORNER),
            CORNER,
            -FRAC_PI_2,
            0.0,
            flatten,
        );
    }
    chain_normals(&scratch.top, true, &mut scratch.top_normals);

    let mouth_notch_start = CORNER + STATEMENT_INPUT_INNER_SPACE; // 12wu (block_render_svg_vertical.js:1555)
    for mouth in &outline.mouths {
        let y = mouth.top;
        let end = y + mouth.height;
        let edge = mouth.edge;

        // Bottom chain of bar above this mouth (x: 0 -> w)
        scratch.bot.clear();
        scratch.bot.push(pos2(0.0, y + CORNER));
        arc(
            &mut scratch.bot,
            pos2(edge + CORNER, y + CORNER),
            CORNER,
            -PI,
            -FRAC_PI_2,
            flatten,
        );
        notch(
            &mut scratch.bot,
            pos2(edge + mouth_notch_start, y),
            1.0,
            flatten,
        );
        arc(
            &mut scratch.bot,
            pos2(w - CORNER, y - CORNER),
            CORNER,
            FRAC_PI_2,
            0.0,
            flatten,
        );
        chain_normals(&scratch.bot, false, &mut scratch.bot_normals);

        emit_monotone_band(
            &scratch.top,
            &scratch.top_normals,
            &scratch.bot,
            &scratch.bot_normals,
            offset,
            c,
            inset_px,
            vertices,
            indices,
        );

        // Left spine quad connecting top bar and bottom bar. Its left and right edges are block
        // outline (the block's left side and the statement mouth's inner wall); the top and bottom
        // edges are interior seams, so the quad overlaps the neighbouring bars by four world units
        // (more than the one-device-pixel fill inset, which is 1/0.3 = 3.33wu at the minimum zoom
        // 0.3, scratch-gui containers/blocks.jsx:790) instead of opening a gap there.
        let spine_top = y + CORNER;
        let spine_bot = end - CORNER;
        if spine_bot > spine_top {
            push_spine_rect(
                vertices,
                indices,
                Rect::from_min_max(
                    pos2(0.0, (spine_top - 4.0).max(0.0)) + offset,
                    pos2(edge, (spine_bot + 4.0).min(h)) + offset,
                ),
                fill,
                inset_px,
            );
        }

        // Top chain of the bar below this mouth (x: 0 -> w)
        scratch.top.clear();
        scratch.top.push(pos2(0.0, end - CORNER));
        arc(
            &mut scratch.top,
            pos2(edge + CORNER, end - CORNER),
            CORNER,
            PI,
            FRAC_PI_2,
            flatten,
        );
        if mouth.bottom_notch {
            notch(
                &mut scratch.top,
                pos2(edge + mouth_notch_start, end),
                1.0,
                flatten,
            );
        }
        arc(
            &mut scratch.top,
            pos2(w - CORNER, end + CORNER),
            CORNER,
            -FRAC_PI_2,
            0.0,
            flatten,
        );
        chain_normals(&scratch.top, true, &mut scratch.top_normals);
    }

    // Bottom chain of the final bar (x: 0 -> w)
    scratch.bot.clear();
    arc(
        &mut scratch.bot,
        pos2(CORNER, h - CORNER),
        CORNER,
        PI,
        FRAC_PI_2,
        flatten,
    );
    if outline.shape.next() {
        notch(&mut scratch.bot, pos2(NOTCH_START_PADDING, h), 1.0, flatten);
    }
    arc(
        &mut scratch.bot,
        pos2(w - CORNER, h - CORNER),
        CORNER,
        FRAC_PI_2,
        0.0,
        flatten,
    );
    chain_normals(&scratch.bot, false, &mut scratch.bot_normals);

    emit_monotone_band(
        &scratch.top,
        &scratch.top_normals,
        &scratch.bot,
        &scratch.bot_normals,
        offset,
        c,
        inset_px,
        vertices,
        indices,
    );
    if outline.rtl {
        let mirror_x = 2.0 * offset.x + w;
        for v in &mut vertices[v_start..] {
            v.pos[0] = mirror_x - v.pos[0];
            v.normal[0] = -v.normal[0];
        }
        for tri in indices[i_start..].as_chunks_mut::<3>().0 {
            tri.swap(1, 2);
        }
    }
}

/// Solid axis-aligned rectangle whose left and right edges lie on the block outline: both pairs
/// are pulled half a device pixel inside (`extrude = [-1, 0]`, resolved in `vs_main`).
fn push_spine_rect(
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    rect: Rect,
    color: Color32,
    inset_px: f32,
) {
    if color == Color32::TRANSPARENT || !rect.is_positive() {
        return;
    }
    let c = color.to_array();
    let base = vertices.len() as u32;
    let left = [-1.0, 0.0];
    let right = [1.0, 0.0];
    let inset = [AA_FILL_INSET, inset_px];
    vertices.extend_from_slice(&[
        SolidVertex {
            pos: [rect.min.x, rect.min.y],
            normal: left,
            extrude: inset,
            color: c,
        },
        SolidVertex {
            pos: [rect.max.x, rect.min.y],
            normal: right,
            extrude: inset,
            color: c,
        },
        SolidVertex {
            pos: [rect.max.x, rect.max.y],
            normal: right,
            extrude: inset,
            color: c,
        },
        SolidVertex {
            pos: [rect.min.x, rect.max.y],
            normal: left,
            extrude: inset,
            color: c,
        },
    ]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Emit exact vertical trapezoid slabs between monotonically non-decreasing-X `top` and `bot` chains.
#[allow(clippy::too_many_arguments)]
fn emit_monotone_band(
    top: &[Pos2],
    top_normals: &[Vec2],
    bot: &[Pos2],
    bot_normals: &[Vec2],
    offset: Vec2,
    color: [u8; 4],
    inset_px: f32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
) {
    if top.len() < 2
        || bot.len() < 2
        || top_normals.len() != top.len()
        || bot_normals.len() != bot.len()
    {
        return;
    }
    let mut ti = 0usize;
    let mut bi = 0usize;
    let x_min = top[0].x.max(bot[0].x);
    let x_max = top[top.len() - 1].x.min(bot[bot.len() - 1].x);
    if x_max <= x_min {
        return;
    }
    while ti + 1 < top.len() && top[ti + 1].x <= x_min {
        ti += 1;
    }
    while bi + 1 < bot.len() && bot[bi + 1].x <= x_min {
        bi += 1;
    }

    let sample = |chain: &[Pos2], idx: usize, x: f32| -> f32 {
        let a = chain[idx];
        let b = chain[(idx + 1).min(chain.len() - 1)];
        let dx = b.x - a.x;
        if dx.abs() < 1e-6 {
            a.y
        } else {
            let t = ((x - a.x) / dx).clamp(0.0, 1.0);
            a.y + (b.y - a.y) * t
        }
    };

    let mut x = x_min;
    let mut yt = sample(top, ti, x);
    let mut yb = sample(bot, bi, x);
    let base = vertices.len() as u32;
    vertices.push(SolidVertex {
        pos: [x + offset.x, yt + offset.y],
        normal: [top_normals[ti].x, top_normals[ti].y],
        extrude: [AA_FILL_INSET, inset_px],
        color,
    });
    vertices.push(SolidVertex {
        pos: [x + offset.x, yb + offset.y],
        normal: [bot_normals[bi].x, bot_normals[bi].y],
        extrude: [AA_FILL_INSET, inset_px],
        color,
    });
    let mut prev_top = base;
    let mut prev_bot = base + 1;

    while x < x_max - 1e-5 {
        let next_t = if ti + 1 < top.len() {
            top[ti + 1].x
        } else {
            x_max
        };
        let next_b = if bi + 1 < bot.len() {
            bot[bi + 1].x
        } else {
            x_max
        };
        let next_x = next_t.min(next_b).min(x_max);

        // Advance indices whose x <= next_x
        if ti + 1 < top.len() && top[ti + 1].x <= next_x + 1e-5 {
            ti += 1;
            while ti + 1 < top.len() && top[ti + 1].x <= next_x + 1e-5 {
                ti += 1;
            }
            yt = top[ti].y;
        } else {
            yt = sample(top, ti, next_x);
        }
        if bi + 1 < bot.len() && bot[bi + 1].x <= next_x + 1e-5 {
            bi += 1;
            while bi + 1 < bot.len() && bot[bi + 1].x <= next_x + 1e-5 {
                bi += 1;
            }
            yb = bot[bi].y;
        } else {
            yb = sample(bot, bi, next_x);
        }

        if next_x > x + 1e-5 {
            let cur_top = vertices.len() as u32;
            vertices.push(SolidVertex {
                pos: [next_x + offset.x, yt + offset.y],
                normal: [top_normals[ti].x, top_normals[ti].y],
                extrude: [AA_FILL_INSET, inset_px],
                color,
            });
            vertices.push(SolidVertex {
                pos: [next_x + offset.x, yb + offset.y],
                normal: [bot_normals[bi].x, bot_normals[bi].y],
                extrude: [AA_FILL_INSET, inset_px],
                color,
            });
            let cur_bot = cur_top + 1;
            indices.extend_from_slice(&[prev_top, cur_top, cur_bot, prev_top, cur_bot, prev_bot]);
            prev_top = cur_top;
            prev_bot = cur_bot;
            x = next_x;
        } else {
            // Vertical step at same x: update current top/bot without zero-width quad
            vertices[prev_top as usize].pos[1] = yt + offset.y;
            vertices[prev_bot as usize].pos[1] = yb + offset.y;
            if ti + 1 >= top.len() && bi + 1 >= bot.len() {
                break;
            }
        }
    }
}

/// Exact O(V) closed-loop mitered stroke ring around any simple polygon.
fn triangulate_stroke_ring(
    path: &[Pos2],
    offset: Vec2,
    width: f32,
    color: Color32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    clean: &mut Vec<Pos2>,
) {
    clean.clear();
    for &p in path {
        if clean.last().is_none_or(|&q| (p - q).length_sq() > 1e-5) {
            clean.push(p);
        }
    }
    while clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_sq() <= 1e-5 {
        clean.pop();
    }
    let n = clean.len();
    if n < 3 {
        return;
    }

    let c = color.to_array();
    let base = vertices.len() as u32;
    vertices.reserve(n * 4);
    indices.reserve(n * 18);

    for i in 0..n {
        let prev = clean[(i + n - 1) % n];
        let curr = clean[i];
        let next = clean[(i + 1) % n];

        let e0 = (curr - prev).normalized();
        let e1 = (next - curr).normalized();
        // Left/outward normal in Y-down clockwise polygon: (e.y, -e.x)
        let n0 = vec2(e0.y, -e0.x);
        let n1 = vec2(e1.y, -e1.x);
        let dir = miter_normal(n0, n1);
        let p = curr + offset;
        let nvec = [dir.x, dir.y];
        let w = width.max(0.0);
        // Four vertices per point bound the two ramps and the core. Keep the stroke color at
        // each vertex so the fragment shader can resolve coverage from the edge distance.
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: nvec,
            extrude: [w, 1.0],
            color: c,
        });
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: nvec,
            extrude: [w, 0.0],
            color: c,
        });
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: nvec,
            extrude: [-w, 0.0],
            color: c,
        });
        vertices.push(SolidVertex {
            pos: [p.x, p.y],
            normal: nvec,
            extrude: [-w, -1.0],
            color: c,
        });
    }

    for i in 0..n {
        let j = (i + 1) % n;
        let a = base + (i * 4) as u32;
        let b = base + (j * 4) as u32;
        for strip in 0..3u32 {
            let sa = a + strip;
            let sb = b + strip;
            indices.extend_from_slice(&[sa, sb, sb + 1, sa, sb + 1, sa + 1]);
        }
    }
}

/// Simple ear-clipping triangulator for arbitrary non-outline polygons (e.g., procedure preview).
fn triangulate_earclip(
    path: &[Pos2],
    offset: Vec2,
    color: Color32,
    vertices: &mut Vec<SolidVertex>,
    indices: &mut Vec<u32>,
    clean: &mut Vec<Pos2>,
) {
    clean.clear();
    for &p in path {
        if clean.last().is_none_or(|&q| (p - q).length_sq() > 1e-5) {
            clean.push(p);
        }
    }
    while clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_sq() <= 1e-5 {
        clean.pop();
    }
    let n = clean.len();
    if n < 3 {
        return;
    }
    let mut area2 = 0.0_f32;
    for i in 0..n {
        let a = clean[i];
        let b = clean[(i + 1) % n];
        area2 += a.x * b.y - b.x * a.y;
    }
    let sign = if area2 >= 0.0 { 1.0 } else { -1.0 };

    let c = color.to_array();
    let base = vertices.len() as u32;
    for &p in clean.iter() {
        let wp = p + offset;
        vertices.push(SolidVertex::solid([wp.x, wp.y], c));
    }
    let mut poly: Vec<usize> = (0..n).collect();
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let point_in_tri = |p: Pos2, a: Pos2, b: Pos2, c: Pos2| -> bool {
        let c1 = cross(a, b, p) * sign;
        let c2 = cross(b, c, p) * sign;
        let c3 = cross(c, a, p) * sign;
        c1 >= -1e-5 && c2 >= -1e-5 && c3 >= -1e-5
    };
    let mut guard = n * n;
    while poly.len() > 3 && guard > 0 {
        guard -= 1;
        let m = poly.len();
        let mut clipped = false;
        for i in 0..m {
            let ia = poly[(i + m - 1) % m];
            let ib = poly[i];
            let ic = poly[(i + 1) % m];
            let (a, b, c_pt) = (clean[ia], clean[ib], clean[ic]);
            if cross(a, b, c_pt) * sign <= 1e-6 {
                continue;
            }
            let has_inside = poly.iter().any(|&idx| {
                idx != ia && idx != ib && idx != ic && point_in_tri(clean[idx], a, b, c_pt)
            });
            if !has_inside {
                indices.extend_from_slice(&[base + ia as u32, base + ib as u32, base + ic as u32]);
                poly.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if poly.len() == 3 {
        indices.extend_from_slice(&[
            base + poly[0] as u32,
            base + poly[1] as u32,
            base + poly[2] as u32,
        ]);
    }
}

fn arc(path: &mut Vec<Pos2>, center: Pos2, radius: f32, start: f32, end: f32, flatten: Flatten) {
    let segments = flatten.arc_segments(radius, end - start);
    for segment in 0..=segments {
        let angle = start + (end - start) * segment as f32 / segments as f32;
        let (sin, cos) = (angle % TAU).sin_cos();
        path.push(center + vec2(cos, sin) * radius);
    }
}

fn cubic(path: &mut Vec<Pos2>, p1: Pos2, p2: Pos2, p3: Pos2, flatten: Flatten) {
    let p0 = *path.last().expect("cubic starts at a point");
    let steps = flatten.cubic_segments(p0, p1, p2, p3);
    cubic_steps(path, p1, p2, p3, steps);
}

/// Sample a cubic with an explicit chord count (used where the authored shape fixes it).
fn cubic_steps(path: &mut Vec<Pos2>, p1: Pos2, p2: Pos2, p3: Pos2, steps: usize) {
    let p0 = path.last().expect("cubic starts at a point").to_vec2();
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let point = p0 * u.powi(3)
            + p1.to_vec2() * (3.0 * u * u * t)
            + p2.to_vec2() * (3.0 * u * t * t)
            + p3.to_vec2() * t.powi(3);
        path.push(point.to_pos2());
    }
}

// scratch-gui/src/addons/addons/cat-blocks/userscript.js:15-19 (START_HAT_PATH)
//
// The resting hat is the authored `START_HAT_PATH`. The two flick frames come from the string
// replacements at `:146-149` and `:168-171`:
//   left ear down:  RIGHT_EAR_UP  -> RIGHT_EAR_DOWN  (only when the left ear flicks)
//                   LEFT_EAR_DOWN -> LEFT_EAR_UP
//   right ear down: LEFT_EAR_UP   -> LEFT_EAR_DOWN   (only when the right ear flicks)
//                   RIGHT_EAR_DOWN-> RIGHT_EAR_UP
// Starting from the resting path (`LEFT_EAR_UP` + `RIGHT_EAR_UP`) the left replacement is a
// no-op on `LEFT_EAR_DOWN -> LEFT_EAR_UP`, so only `RIGHT_EAR_UP -> RIGHT_EAR_DOWN` applies, and
// vice versa. Each variant is therefore the resting curve list with one ear's three curves
// swapped for the *_EAR_DOWN cubics.
fn cat_hat_path(path: &mut Vec<Pos2>, ears: CatEars, flatten: Flatten) {
    path.push(Pos2::ZERO);
    // userscript.js:99-102
    let left = if ears.left_down() {
        // LEFT_EAR_DOWN: c-5.8,-4.8 -8,-18 -4.9,-19.5 c3.7,-1.8 24.5,11.1 31.7,10.1
        [
            [(-5.8, -4.8), (-8.0, -18.0), (-4.9, -19.5)],
            [(3.7, -1.8), (24.5, 11.1), (31.7, 10.1)],
        ]
    } else {
        // LEFT_EAR_UP: c-1,-12.5 5.3,-23.3 8.4,-24.8 c3.7,-1.8 16.5,13.1 18.4,15.4
        [
            [(-1.0, -12.5), (5.3, -23.3), (8.4, -24.8)],
            [(3.7, -1.8), (16.5, 13.1), (18.4, 15.4)],
        ]
    };
    let right = if ears.right_down() {
        // RIGHT_EAR_DOWN: c7.2,1 28,-11.9 31.7,-10.1 c3.1,1.5 0.9,14.7 -4.9,19.5
        [
            [(7.2, 1.0), (28.0, -11.9), (31.7, -10.1)],
            [(3.1, 1.5), (0.9, 14.7), (-4.9, 19.5)],
        ]
    } else {
        // RIGHT_EAR_UP: c1.9,-2.3 14.7,-17.2 18.4,-15.4 c3.1,1.5 9.4,12.3 8.4,24.8
        [
            [(1.9, -2.3), (14.7, -17.2), (18.4, -15.4)],
            [(3.1, 1.5), (9.4, 12.3), (8.4, 24.8)],
        ]
    };
    // START_HAT_PATH keeps the leading 8.5,-6.2 nose curve, the 25.4,0 bridge and the trailing
    // 8.5,6.1 chin curve; the ear replacement only swaps the middle curve band.
    let mut curves: Vec<[(f32, f32); 3]> = vec![[(2.6, -2.3), (5.5, -4.3), (8.5, -6.2)]];
    curves.extend(left);
    curves.push([(8.4, -1.3), (17.0, -1.3), (25.4, 0.0)]);
    curves.extend(right);
    curves.push([(3.0, 1.8), (5.9, 3.9), (8.5, 6.1)]);
    cat_hat_curves(path, &curves, flatten);
}

// scratch-gui/src/addons/addons/cat-blocks/userscript.js:21-24 (TOP_LEFT_CORNER_DEFINE_HAT)
fn define_cat_hat_path(path: &mut Vec<Pos2>, ears: CatEars, flatten: Flatten) {
    path.push(Pos2::ZERO);
    // userscript.js:104-108. The define hat's left ear is a single cubic pair followed by a
    // horizontal run; its right ear mirrors the `h33` bridge and three cubics.
    if ears.left_down() {
        // DEFINE_HAT_LEFT_EAR_DOWN
        cat_hat_curves(
            path,
            &[
                [(0.0, -4.6), (1.6, -8.9), (4.3, -12.3)],
                [(-2.4, -5.6), (-2.9, -12.4), (-0.7, -13.4)],
                [(2.1, -1.0), (9.6, 2.6), (17.0, 5.8)],
            ],
            flatten,
        );
        let top = path[path.len() - 1];
        path.push(top + vec2(2.6 + 6.2 + 10.9, 0.0));
    } else {
        // DEFINE_HAT_LEFT_EAR_UP
        cat_hat_curves(
            path,
            &[
                [(0.0, -7.1), (3.7, -13.3), (9.3, -16.9)],
                [(1.7, -7.5), (5.4, -13.2), (7.6, -14.2)],
                [(2.6, -1.3), (10.0, 6.0), (14.6, 11.1)],
            ],
            flatten,
        );
        let top = path[path.len() - 1];
        path.push(top + vec2(33.0, 0.0));
    }
    if ears.right_down() {
        // DEFINE_HAT_RIGHT_EAR_DOWN
        let top = path[path.len() - 1];
        path.push(top + vec2(25.6, 0.0));
        path.push(top + vec2(25.6 + 44.0, 0.0));
        cat_hat_curves(
            path,
            &[
                [(7.4, -3.2), (14.8, -6.8), (16.9, -5.8)],
                [(1.2, 0.6), (1.6, 2.9), (1.3, 5.8)],
            ],
            flatten,
        );
    } else {
        // DEFINE_HAT_RIGHT_EAR_UP
        cat_hat_curves(
            path,
            &[
                [(4.6, -5.1), (11.9, -12.4), (14.6, -11.1)],
                [(1.9, 0.9), (4.9, 5.2), (6.8, 11.1)],
                [(2.6, 0.0), (5.2, 0.0), (7.8, 0.0)],
            ],
            flatten,
        );
    }
}

fn cat_hat_curves(path: &mut Vec<Pos2>, curves: &[[(f32, f32); 3]], flatten: Flatten) {
    for &[(x1, y1), (x2, y2), (x, y)] in curves {
        let from = path[path.len() - 1];
        cubic(
            path,
            from + vec2(x1, y1),
            from + vec2(x2, y2),
            from + vec2(x, y),
            flatten,
        );
    }
}

fn notch(path: &mut Vec<Pos2>, at: Pos2, direction: f32, flatten: Flatten) {
    notch_scaled(path, at, direction, 1.0, 1.0, flatten);
}

fn notch_scaled(path: &mut Vec<Pos2>, at: Pos2, direction: f32, p: f32, n: f32, flatten: Flatten) {
    path.push(at);
    if n.abs() < 1e-4 {
        path.push(at + vec2(NOTCH_PATH_SPAN * p * direction, 0.0));
        return;
    }
    let point = |x: f32, y: f32| at + vec2(x * p * direction, y * n);
    // NOTCH_PATH_LEFT (scratch-blocks/core/block_render_svg_vertical.js:161-169)
    cubic(
        path,
        point(2.0, 0.0),
        point(3.0, 1.0),
        point(4.0, 2.0),
        flatten,
    );
    path.push(point(8.0, 6.0));
    cubic(
        path,
        point(9.0, 7.0),
        point(10.0, 8.0),
        point(12.0, 8.0),
        flatten,
    );
    path.push(point(24.0, 8.0));
    cubic(
        path,
        point(26.0, 8.0),
        point(27.0, 7.0),
        point(28.0, 6.0),
        flatten,
    );
    path.push(point(32.0, 2.0));
    // The upstream path advances NOTCH_PATH_SPAN (36wu) visually, while connections use NOTCH_WIDTH (32wu).
    cubic(
        path,
        point(33.0, 1.0),
        point(34.0, 0.0),
        point(NOTCH_PATH_SPAN, 0.0),
        flatten,
    );
}

pub(crate) fn hit(path: &[Pos2], point: Pos2) -> bool {
    let mut inside = false;
    for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_and_mouth_corners_and_notches_follow_svg_endpoints() {
        // scratch-blocks/core/block_render_svg_vertical.js:75,106-136,161-189,1538-1579.
        let outline = Outline {
            size: vec2(160.0, 104.0),
            shape: Shape::Stack,
            mouths: vec![Mouth {
                top: 48.0,
                height: 24.0,
                edge: 16.0,
                bottom_notch: true,
            }],
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        };
        assert_eq!(
            (GRID_UNIT, CORNER, NOTCH, NOTCH_HEIGHT, NOTCH_PATH_SPAN),
            (4.0, 4.0, 32.0, 8.0, 36.0)
        );
        let points = outline.points();
        for (x, y) in [
            (0.0, 4.0),
            (4.0, 0.0),
            (156.0, 0.0),
            (160.0, 4.0),
            (12.0, 0.0),
            (24.0, 8.0),
            (36.0, 8.0),
            (48.0, 0.0),
            (16.0, 52.0),
            (16.0, 68.0),
            (20.0, 48.0),
            (20.0, 72.0),
            (28.0, 48.0),
            (64.0, 48.0),
            (28.0, 72.0),
            (64.0, 72.0),
            (24.0, 112.0),
            (36.0, 112.0),
        ] {
            assert!(
                points.iter().any(|p| p.distance(pos2(x, y)) < 0.0001),
                "missing ({x}, {y})"
            );
        }
    }

    #[test]
    fn hat_notch_and_reporter_paths_follow_vertical_constants() {
        let hat = Outline {
            size: vec2(100.0, STACK_HEIGHT),
            shape: Shape::Hat,
            mouths: vec![],
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        };
        let points = hat.points();
        // START_HAT_PATH's cubic ends at (96, 0) and peaks at 0.75 × 22 (blocks
        // block_render_svg_vertical.js:155). The number of sampled points before the endpoint now
        // depends on the flatten scale (bug #1208), so assert the geometry, not a vertex index.
        assert!(points.contains(&pos2(96.0, 0.0)));
        assert!((points.iter().map(|p| p.y).reduce(f32::min).unwrap() + 16.5).abs() < 1e-3);
        assert_eq!(points.iter().map(|p| p.y).reduce(f32::max), Some(56.0));
        assert!(points.contains(&pos2(24.0, 56.0)));
        let reporter = Outline {
            size: vec2(REPORTER_WIDTH, REPORTER_HEIGHT),
            shape: Shape::Boolean,
            ..hat
        };
        assert_eq!(reporter.points()[2], pos2(48.0, 20.0));
        assert_eq!(reporter.points()[5], pos2(0.0, 20.0));
    }

    #[test]
    fn c_shape_cutout_can_be_hit_only_on_the_spine() {
        let outline = Outline {
            size: vec2(160.0, 104.0),
            shape: Shape::Stack,
            mouths: vec![Mouth {
                top: 48.0,
                height: 24.0,
                edge: 16.0,
                bottom_notch: true,
            }],
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        };
        let points = outline.points();
        assert!(hit(&points, pos2(10.0, 62.0)));
        assert!(!hit(&points, pos2(80.0, 62.0)));
        assert!(hit(&points, pos2(80.0, 90.0)));
        assert!(outline.hit(pos2(10.0, 62.0)));
        assert!(!outline.hit(pos2(80.0, 62.0)));
        assert!(outline.hit(pos2(80.0, 90.0)));
    }

    #[test]
    fn band_fill_insets_outward_and_emits_a_fringe() {
        let outline = Outline {
            size: vec2(160.0, 104.0),
            shape: Shape::Stack,
            mouths: vec![],
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        };
        let mut scratch = TriangulateScratch::default();
        let mut verts = Vec::new();
        let mut idxs = Vec::new();
        triangulate_outline(
            &outline,
            Vec2::ZERO,
            Color32::from_rgb(76, 151, 255),
            Stroke::new(1.0, Color32::from_rgb(51, 115, 204)),
            &mut verts,
            &mut idxs,
            &mut scratch,
        );
        assert_eq!(idxs.len() % 3, 0);
        let inset = verts
            .iter()
            .filter(|v| v.extrude[0] == AA_FILL_INSET)
            .count();
        let fringe = verts
            .iter()
            .filter(|v| v.extrude[0] == AA_FILL_FRINGE)
            .count();
        let stroke = verts
            .iter()
            .filter(|v| v.extrude[0].abs() < 50.0 && v.extrude[0] != 0.0)
            .count();
        assert!(inset >= 4, "band fill must emit inset vertices: {inset}");
        assert!(fringe >= 6, "band fill must emit a fill fringe: {fringe}");
        assert_eq!(stroke % 4, 0, "stroke ring emits four vertices per point");

        // The block's left edge must inset its hard fill to the right and push the fringe out to
        // the left, i.e. an outward (-x) normal in this Y-down clockwise polygon.
        for v in verts.iter().filter(|v| v.pos[0].abs() < 1e-3) {
            assert!(
                v.normal[0] < -0.9,
                "left edge normal {:?} at y={} must point left",
                v.normal,
                v.pos[1]
            );
        }
        // The right edge mirrors it.
        for v in verts.iter().filter(|v| (v.pos[0] - 160.0).abs() < 1e-3) {
            assert!(v.normal[0] > 0.9, "right edge normal {:?}", v.normal);
        }
        // Fringe vertices sit on the path and span one pixel outwards, meeting the inset interior
        // 0.5px short of its own edge (bug #1208: two half-covered source-over fringes used to
        // overlap and brighten thin fills).
        assert!(
            verts
                .iter()
                .filter(|v| v.extrude[0] == AA_FILL_FRINGE)
                .any(|v| v.extrude[1] == 1.0)
        );
        assert!(
            verts
                .iter()
                .filter(|v| v.extrude[0] == AA_FILL_FRINGE)
                .any(|v| v.extrude[1] == -2.0),
            "a normal block's fringe reaches 2px inside to overlap the 1px-inset interior"
        );
        // The same inset cap keeps a thin fill's interior nonzero (bug #1208).
        assert!(
            fill_inset_px(1.0, Flatten::new(0.3, 1.0)) < 0.2,
            "a 1wu shape at the minimum zoom must get a sub-pixel inset"
        );
        assert_eq!(fill_inset_px(48.0, Flatten::CANONICAL), 1.0);
        // The stroke ring must stay in the stroke role on both sides (`extrude.x` is +-width), so
        // the fill sentinels must stay clear of any stroke width the shader could see.
        assert!(
            verts
                .iter()
                .any(|v| v.extrude[0] < -0.5 && v.extrude[0] > -50.0)
        );
        assert!(AA_FILL_INSET < -50.0 && AA_FILL_FRINGE < -150.0);
    }

    #[test]
    fn stroke_ring_carries_color_through_both_ramps() {
        let outline = Outline {
            size: vec2(160.0, 104.0),
            shape: Shape::Round,
            mouths: vec![],
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        };
        let mut scratch = TriangulateScratch::default();
        let mut verts = Vec::new();
        let mut idxs = Vec::new();
        let stroke = Color32::from_rgb(51, 115, 204);
        triangulate_outline(
            &outline,
            Vec2::ZERO,
            Color32::from_rgb(76, 151, 255),
            Stroke::new(1.0, stroke),
            &mut verts,
            &mut idxs,
            &mut scratch,
        );

        // Four ring vertices per path point: outer alpha ramp, outer core, inner core, inner ramp.
        let ring: Vec<_> = verts
            .iter()
            .filter(|v| v.extrude[0] != 0.0 && v.extrude[0].abs() < 50.0)
            .collect();
        assert!(
            !ring.is_empty() && ring.len() % 4 == 0,
            "ring verts {}",
            ring.len()
        );
        let stroke_rgba = stroke.to_array();
        for quad in ring.chunks(4) {
            assert_eq!(quad[0].extrude, [1.0, 1.0]);
            assert_eq!(quad[1].extrude, [1.0, 0.0]);
            assert_eq!(quad[2].extrude, [-1.0, 0.0]);
            assert_eq!(quad[3].extrude, [-1.0, -1.0]);
            assert!(quad.iter().all(|vertex| vertex.color == stroke_rgba));
        }
    }

    #[test]
    fn c_block_spine_insets_both_outline_edges() {
        let outline = Outline {
            size: vec2(160.0, 104.0),
            shape: Shape::Stack,
            mouths: vec![Mouth {
                top: 48.0,
                height: 24.0,
                edge: 16.0,
                bottom_notch: true,
            }],
            define_hat: false,
            rtl: false,
            scale: ShapeScale::DEFAULT,
            cat_ears: None,
            flatten: Flatten::CANONICAL,
        };
        let mut scratch = TriangulateScratch::default();
        let mut verts = Vec::new();
        let mut idxs = Vec::new();
        triangulate_outline(
            &outline,
            Vec2::ZERO,
            Color32::from_rgb(255, 191, 0),
            Stroke::NONE,
            &mut verts,
            &mut idxs,
            &mut scratch,
        );
        // The statement spine carries the block's left outline edge and the mouth's inner wall.
        assert!(
            verts.iter().any(|v| v.extrude[0] == AA_FILL_INSET
                && v.normal == [-1.0, 0.0]
                && v.pos[0].abs() < 1e-3),
            "spine left edge must inset inwards"
        );
        assert!(
            verts.iter().any(|v| v.extrude[0] == AA_FILL_INSET
                && v.normal == [1.0, 0.0]
                && (v.pos[0] - 16.0).abs() < 1e-3),
            "spine right edge must inset inwards from the mouth wall"
        );
    }

    /// The rendered polygon must sit within [`FLATTEN_TOLERANCE_PX`] of the authored arc at every
    /// zoom level, and the bound must be reached by the *baked* vertices, not by the formula.
    ///
    /// Bug #1208: the old fixed `sqrt(sweep·r)·1.6` segments flattened a 4wu corner into ~5 chords
    /// per quarter at every zoom, which at 2-3× zoom is a visible pentagon around every round input.
    #[test]
    fn arc_flattening_error_shrinks_with_zoom() {
        // Device-pixel sagitta of the *rendered* corner arc at every canonical zoom.
        for &(zoom, ppp) in &[
            (0.3_f32, 1.0_f32),
            (0.675, 1.0),
            (1.0, 1.0),
            (2.0, 1.0),
            (3.0, 1.0),
            (3.0, 2.0),
        ] {
            let flatten = Flatten::new(zoom, ppp);
            let outline = Outline {
                size: vec2(96.0, 32.0),
                shape: Shape::Stack,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten,
            };
            let points = outline.points();
            // Corner arcs are centred at (CORNER, CORNER) with radius CORNER. Only the points of the
            // top-left quarter are checked; every corner uses the same chord count.
            let center = pos2(CORNER, CORNER);
            let mut corner: Vec<_> = points
                .iter()
                .copied()
                .filter(|p| p.x <= CORNER + 0.01 && p.y <= CORNER + 0.01)
                .collect();
            corner.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
            assert!(corner.len() >= 3, "zoom {zoom}: corner must be sampled");
            // The maximum distance from the arc's chord to the circle is the sagitta of one chord,
            // measured against the true circle at the chord's midpoint.
            let mut worst = 0.0_f32;
            for chord in corner.windows(2) {
                let mid = (chord[0].to_vec2() + chord[1].to_vec2()) * 0.5;
                let sagitta = (CORNER - (mid - center.to_vec2()).length()).abs() * zoom * ppp;
                worst = worst.max(sagitta);
            }
            assert!(
                worst
                    <= FLATTEN_TOLERANCE_PX * Flatten::BUCKET_RATIO * Flatten::BUCKET_RATIO + 1e-3,
                "zoom {zoom} ppp {ppp}: chord error {worst:.3} device px exceeds the tolerance"
            );
            // More zoom must never coarsen the arc: the chord count is monotonic in px_per_wu.
        }
        let counts: Vec<_> = [0.3_f32, 0.675, 1.0, 2.0, 3.0]
            .iter()
            .map(|&zoom| Flatten::new(zoom, 1.0).arc_segments(CORNER, FRAC_PI_2))
            .collect();
        assert!(
            counts.windows(2).all(|w| w[0] <= w[1]),
            "corner chord count must grow with zoom, got {counts:?}"
        );
        assert!(
            counts[0] >= 4 && counts[4] >= 12,
            "a quarter corner must be smooth at max zoom, got {counts:?}"
        );
    }

    /// A round input's cap is a half circle with the socket's full height; its chord count follows
    /// the same rule, and the round cap must never be a low-poly hexagon at high zoom.
    #[test]
    fn round_input_caps_stay_smooth_at_high_zoom() {
        let (w, h) = (48.0_f32, 32.0_f32);
        let r = h / 2.0;
        let cap = |zoom: f32| {
            let flatten = Flatten::new(zoom, 1.0);
            let outline = Outline {
                size: vec2(w, h),
                shape: Shape::Round,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten,
            };
            outline.points()
        };
        let at_min = cap(0.675).len();
        let at_max = cap(3.0).len();
        assert!(
            at_max > at_min + 20,
            "the round cap needs materially more chords at 3x zoom, got {at_min} -> {at_max}"
        );
        // Every sampled cap point sits on one of the two end circles (left centre `(r, r)`, right
        // centre `(w - r, r)`), each with the socket's 16wu radius.
        let points = cap(3.0);
        for p in &points {
            let left = (p.to_vec2() - vec2(r, r)).length();
            let right = (p.to_vec2() - vec2(w - r, r)).length();
            assert!(
                (left - r).abs() < 1e-3 || (right - r).abs() < 1e-3,
                "cap point {p:?} is {left}/{right} from the end circles, expected {r}"
            );
        }
    }

    #[test]
    fn analytic_triangulation_covers_all_block_shapes_with_valid_triangles() {
        let shapes = [
            Outline {
                size: vec2(120.0, 48.0),
                shape: Shape::Stack,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(120.0, 48.0),
                shape: Shape::Hat,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(120.0, 48.0),
                shape: Shape::Hat,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: Some(CatEars::Up),
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(120.0, 48.0),
                shape: Shape::Cap,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(140.0, 56.0),
                shape: Shape::Hat,
                mouths: vec![],
                define_hat: true,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(140.0, 56.0),
                shape: Shape::Hat,
                mouths: vec![],
                define_hat: true,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: Some(CatEars::Up),
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(80.0, 40.0),
                shape: Shape::Round,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(80.0, 40.0),
                shape: Shape::Boolean,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(80.0, 32.0),
                shape: Shape::Square,
                mouths: vec![],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
            Outline {
                size: vec2(160.0, 160.0),
                shape: Shape::Stack,
                mouths: vec![
                    Mouth {
                        top: 48.0,
                        height: 24.0,
                        edge: 16.0,
                        bottom_notch: true,
                    },
                    Mouth {
                        top: 104.0,
                        height: 24.0,
                        edge: 16.0,
                        bottom_notch: true,
                    },
                ],
                define_hat: false,
                rtl: false,
                scale: ShapeScale::DEFAULT,
                cat_ears: None,
                flatten: Flatten::CANONICAL,
            },
        ];
        let mut scratch = TriangulateScratch::default();
        for outline in &shapes {
            let bounds = outline.bounds();
            let min_pt_y = outline
                .points()
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
            assert!(
                bounds.min.y <= min_pt_y + 1e-3,
                "bounds.min.y ({}) must cover min vertex y ({min_pt_y}) for {:?}",
                bounds.min.y,
                outline.shape
            );
            let mut verts = Vec::new();
            let mut idxs = Vec::new();
            triangulate_outline(
                outline,
                Vec2::ZERO,
                Color32::from_rgb(76, 151, 255),
                Stroke::new(1.0, Color32::from_rgb(51, 115, 204)),
                &mut verts,
                &mut idxs,
                &mut scratch,
            );
            assert!(!verts.is_empty());
            assert_eq!(idxs.len() % 3, 0);
            assert!(idxs.len() >= 12);
            for &i in &idxs {
                assert!((i as usize) < verts.len());
            }
        }
    }
}
