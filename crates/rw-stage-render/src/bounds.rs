// Axis-aligned bounding rectangles, convex hull construction, and Scratch sprite fencing.
// Reference:
// - scratch-render src/Rectangle.js:1-196
// - scratch-render src/RenderWebGL.js:86-91, 1858-1887, 2202-2328
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

use crate::math::Mat4;

/// Sprite Fencing — the number of pixels a sprite is required to leave remaining
/// onscreen around the edge of the stage (`scratch-render src/RenderWebGL.js:91`).
pub const FENCE_WIDTH: f64 = 15.0;

/// Axis-aligned rectangle in Scratch stage coordinates (`+y` is UP).
/// Exact port of `scratch-render src/Rectangle.js:1-196`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rectangle {
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
    pub top: f64,
}

impl Default for Rectangle {
    fn default() -> Self {
        // scratch-render src/Rectangle.js:8-13
        Self {
            left: f64::NEG_INFINITY,
            right: f64::INFINITY,
            bottom: f64::NEG_INFINITY,
            top: f64::INFINITY,
        }
    }
}

impl Rectangle {
    /// Initialize from Scratch-coordinate bounds (`scratch-render src/Rectangle.js:22-27`).
    #[inline]
    pub const fn from_bounds(left: f64, right: f64, bottom: f64, top: f64) -> Self {
        Self {
            left,
            right,
            bottom,
            top,
        }
    }

    /// Initialize to the minimum AABB around a set of `[x, y]` points
    /// (`scratch-render src/Rectangle.js:33-55`).
    pub fn from_points_aabb(points: &[[f64; 2]]) -> Self {
        let mut rect = Self {
            left: f64::INFINITY,
            right: f64::NEG_INFINITY,
            top: f64::NEG_INFINITY,
            bottom: f64::INFINITY,
        };
        for &[x, y] in points {
            if x < rect.left {
                rect.left = x;
            }
            if x > rect.right {
                rect.right = x;
            }
            if y > rect.top {
                rect.top = y;
            }
            if y < rect.bottom {
                rect.bottom = y;
            }
        }
        rect
    }

    /// Initialize to a 1x1 unit square centered at `(0, 0)` transformed by a model matrix
    /// (`scratch-render src/Rectangle.js:63-80`).
    pub fn from_model_matrix(m: &Mat4) -> Self {
        let m = &m.0;
        // scratch-render src/Rectangle.js:67-68
        let m30 = m[12] as f64;
        let m31 = m[13] as f64;

        // scratch-render src/Rectangle.js:72-73
        let x = (0.5 * m[0] as f64).abs() + (0.5 * m[4] as f64).abs();
        let y = (0.5 * m[1] as f64).abs() + (0.5 * m[5] as f64).abs();

        // scratch-render src/Rectangle.js:76-79
        Self {
            left: -x + m30,
            right: x + m30,
            top: y + m31,
            bottom: -y + m31,
        }
    }

    /// Determine if this rectangle intersects `other` (`scratch-render src/Rectangle.js:89-96`).
    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        self.left <= other.right
            && other.left <= self.right
            && self.top >= other.bottom
            && other.top >= self.bottom
    }

    /// Determine if this rectangle strictly contains `other` (`scratch-render src/Rectangle.js:105-112`).
    #[inline]
    pub fn contains(&self, other: &Self) -> bool {
        other.left > self.left
            && other.right < self.right
            && other.top < self.top
            && other.bottom > self.bottom
    }

    /// Clamp a rectangle to bounds (`scratch-render src/Rectangle.js:121-131`).
    pub fn clamp(&mut self, left: f64, right: f64, bottom: f64, top: f64) {
        self.left = self.left.max(left);
        self.right = self.right.min(right);
        self.bottom = self.bottom.max(bottom);
        self.top = self.top.min(top);

        self.left = self.left.min(right);
        self.right = self.right.max(left);
        self.bottom = self.bottom.min(top);
        self.top = self.top.max(bottom);
    }

    /// Push out the rectangle to integer bounds (`scratch-render src/Rectangle.js:136-141`).
    pub fn snap_to_int(&mut self) {
        self.left = self.left.floor();
        self.right = self.right.ceil();
        self.bottom = self.bottom.floor();
        self.top = self.top.ceil();
    }

    /// Intersection of two bounding rectangles (`scratch-render src/Rectangle.js:152-159`).
    #[inline]
    pub fn intersect(a: &Self, b: &Self) -> Self {
        Self {
            left: a.left.max(b.left),
            right: a.right.min(b.right),
            top: a.top.min(b.top),
            bottom: a.bottom.max(b.bottom),
        }
    }

    /// Union of two bounding rectangles (`scratch-render src/Rectangle.js:169-176`).
    #[inline]
    pub fn union(a: &Self, b: &Self) -> Self {
        Self {
            left: a.left.min(b.left),
            right: a.right.max(b.right),
            top: a.top.max(b.top),
            bottom: a.bottom.min(b.bottom),
        }
    }

    /// Width of the rectangle (`scratch-render src/Rectangle.js:182-184`).
    #[inline]
    pub fn width(&self) -> f64 {
        (self.left - self.right).abs()
    }

    /// Height of the rectangle (`scratch-render src/Rectangle.js:189-191`).
    #[inline]
    pub fn height(&self) -> f64 {
        (self.top - self.bottom).abs()
    }
}

/// Compute the fenced position `[x, y]` for a drawable given its current position, AABB,
/// and the stage's right/top bounds (`x_right`, `y_top`).
///
/// Exact port of `RenderWebGL.getFencedPositionOfDrawable`
/// (`scratch-render src/RenderWebGL.js:1858-1887`).
pub fn fence_position(
    current_pos: [f64; 2],
    aabb: &Rectangle,
    target_pos: [f64; 2],
    x_right: f64,
    y_top: f64,
) -> [f64; 2] {
    let mut x = target_pos[0];
    let mut y = target_pos[1];

    // scratch-render src/RenderWebGL.js:1869-1872
    let dx = x - current_pos[0];
    let dy = y - current_pos[1];
    let inset = (aabb.width().min(aabb.height()) / 2.0).floor();

    // scratch-render src/RenderWebGL.js:1874-1879
    let sx = x_right - FENCE_WIDTH.min(inset);
    if aabb.right + dx < -sx {
        x = (current_pos[0] - (sx + aabb.right)).ceil();
    } else if aabb.left + dx > sx {
        x = (current_pos[0] + (sx - aabb.left)).floor();
    }

    // scratch-render src/RenderWebGL.js:1880-1885
    let sy = y_top - FENCE_WIDTH.min(inset);
    if aabb.top + dy < -sy {
        y = (current_pos[1] - (sy + aabb.top)).ceil();
    } else if aabb.bottom + dy > sy {
        y = (current_pos[1] + (sy - aabb.bottom)).floor();
    }

    [x, y]
}

/// 2D cross product / determinant of `AB` and `AC`
/// (`scratch-render src/RenderWebGL.js:2224-2229`).
#[inline]
pub(crate) fn determinant(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    ((b[0] - a[0]) * (c[1] - a[1])) - ((b[1] - a[1]) * (c[0] - a[0]))
}

/// Build the left+right row-scanned convex hull matching `RenderWebGL._getConvexHullPointsForDrawable`
/// (`scratch-render src/RenderWebGL.js:2237-2327`).
///
/// `row_bounds` yields `(left_x, right_x)` for each row `y` (top-down, `+y` = down)
/// that contains at least one opaque pixel.
pub fn build_convex_hull_from_rows<I>(rows: I) -> Vec<[f64; 2]>
where
    I: IntoIterator<Item = (f64, f64, f64)>,
{
    let mut left_hull: Vec<[f64; 2]> = Vec::new();
    let mut right_hull: Vec<[f64; 2]> = Vec::new();

    for (y, left_x, right_x) in rows {
        // Left side: pop while turn is not strictly counter-clockwise (RenderWebGL.js:2278-2292)
        let left_pt = [left_x, y];
        while left_hull.len() >= 2 {
            let n = left_hull.len();
            if determinant(left_hull[n - 1], left_hull[n - 2], left_pt) > 0.0 {
                break;
            }
            left_hull.pop();
        }
        left_hull.push(left_pt);

        // Right side: pop while turn is not strictly clockwise (RenderWebGL.js:2305-2313)
        let right_pt = [right_x, y];
        while right_hull.len() >= 2 {
            let n = right_hull.len();
            if determinant(right_hull[n - 1], right_hull[n - 2], right_pt) < 0.0 {
                break;
            }
            right_hull.pop();
        }
        right_hull.push(right_pt);
    }

    // Combine left hull and reversed right hull (RenderWebGL.js:2316-2323)
    for pt in right_hull.into_iter().rev() {
        if left_hull.last() != Some(&pt) {
            left_hull.push(pt);
        }
    }
    left_hull
}
