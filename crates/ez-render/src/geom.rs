//! 画面外と極小の命令を捨てるための範囲。
//!
//! fisheye、whirl、pixelate、mosaic はフラグメントシェーダーが四角形の内側で
//! UV を曲げるだけなので、コスチュームの広がりは回転した四角形まで。

use ez_core::draw::{DrawCommand, DrawKind, ShapeKind};

pub const STAGE_W: f32 = 480.0;
pub const STAGE_H: f32 = 360.0;

#[derive(Clone, Copy, Debug)]
pub struct CostumeGeom {
    pub center: [f32; 2],
    pub size: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
struct Aabb {
    min: [f32; 2],
    max: [f32; 2],
}

impl Aabb {
    fn point(p: [f32; 2]) -> Self {
        Self { min: p, max: p }
    }

    fn add(&mut self, p: [f32; 2]) {
        self.min[0] = self.min[0].min(p[0]);
        self.min[1] = self.min[1].min(p[1]);
        self.max[0] = self.max[0].max(p[0]);
        self.max[1] = self.max[1].max(p[1]);
    }

    fn inflate(self, m: f32) -> Self {
        Self {
            min: [self.min[0] - m, self.min[1] - m],
            max: [self.max[0] + m, self.max[1] + m],
        }
    }

    fn overlaps_stage(self) -> bool {
        self.max[0] >= -STAGE_W * 0.5
            && self.min[0] <= STAGE_W * 0.5
            && self.max[1] >= -STAGE_H * 0.5
            && self.min[1] <= STAGE_H * 0.5
    }

    fn max_extent_px(self, pixel: [f32; 2]) -> f32 {
        let w = (self.max[0] - self.min[0]).max(0.0) / pixel[0];
        let h = (self.max[1] - self.min[1]).max(0.0) / pixel[1];
        w.max(h)
    }
}

pub fn pixel_stage(viewport: [u32; 2]) -> [f32; 2] {
    let w = viewport[0].max(1) as f32;
    let h = viewport[1].max(1) as f32;
    [STAGE_W / w, STAGE_H / h]
}

/// 描かない命令なら `true`。
pub fn discard(cmd: &DrawCommand, costume: Option<CostumeGeom>, viewport: [u32; 2]) -> bool {
    if !finite(cmd) || cmd.is_transparent() {
        return true;
    }
    let pixel = pixel_stage(viewport);
    let px = pixel[0].max(pixel[1]);
    let Some(core) = core_bounds(cmd, costume) else {
        return true;
    };
    if !core.min[0].is_finite() || core.max_extent_px(pixel) < 0.1 {
        return true;
    }
    !core.inflate(px).overlaps_stage()
}

fn finite(cmd: &DrawCommand) -> bool {
    cmd.a
        .iter()
        .chain(cmd.b.iter())
        .chain(cmd.c.iter())
        .all(|v| v.is_finite())
}

fn core_bounds(cmd: &DrawCommand, costume: Option<CostumeGeom>) -> Option<Aabb> {
    let kind = cmd.kind;
    if kind == DrawKind::Costume as u32 || kind == DrawKind::Tint as u32 {
        let costume = costume?;
        if cmd.a[2] == 0.0 || costume.size[0] == 0.0 || costume.size[1] == 0.0 {
            return None;
        }
        let mut aabb = None;
        for corner in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
            let p = costume_corner(corner, cmd.a, costume.center, costume.size);
            aabb = Some(match aabb {
                None => Aabb::point(p),
                Some(mut a) => {
                    a.add(p);
                    a
                }
            });
        }
        return aabb;
    }
    if kind == DrawKind::Line as u32 || kind == DrawKind::SoftLine as u32 {
        let p1 = [cmd.a[0], cmd.a[1]];
        let p2 = [cmd.a[2], cmd.a[3]];
        let len = dist(p1, p2);
        let width = cmd.b[0].abs();
        let radius = if kind == DrawKind::SoftLine as u32 {
            let r = cmd.b[1].abs();
            if r > 0.0 { r } else { width * 0.5 }
        } else {
            width * 0.5
        };
        if len < 1e-4 && radius < 1e-4 {
            return None;
        }
        let reach = radius.max(width * 0.5);
        return Some(segment_bounds(p1, p2, reach));
    }
    if kind == DrawKind::Arc as u32 {
        let (inner, outer) = ordered_radii(cmd.a[2], cmd.a[3]);
        if outer <= 0.0 || (outer - inner) <= 1e-4 {
            return None;
        }
        let c = [cmd.a[0], cmd.a[1]];
        return Some(Aabb {
            min: [c[0] - outer, c[1] - outer],
            max: [c[0] + outer, c[1] + outer],
        });
    }
    if kind == DrawKind::Shape as u32 {
        let (inner, outer) = ordered_radii(cmd.a[2], cmd.a[3]);
        if outer <= 0.0 || (outer - inner) <= 1e-4 {
            return None;
        }
        let kind = shape_kind(cmd.b[1])?;
        let mut aabb = None;
        for p in kind.points() {
            let w = shape_point_stage(*p, [cmd.a[0], cmd.a[1]], cmd.b[0], outer);
            aabb = Some(match aabb {
                None => Aabb::point(w),
                Some(mut a) => {
                    a.add(w);
                    a
                }
            });
        }
        return aabb;
    }
    None
}

pub fn costume_corner(corner: [f32; 2], a: [f32; 4], center: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    let scale = a[2] / 100.0;
    let ox = corner[0] * size[0] * scale - center[0] * scale;
    let oy = center[1] * scale - corner[1] * size[1] * scale;
    let (rx, ry) = rotate_cw(ox, oy, a[3] - 90.0);
    [a[0] + rx, a[1] + ry]
}

fn shape_point_stage(p: [f32; 2], pos: [f32; 2], direction: f32, mul: f32) -> [f32; 2] {
    let ox = p[0] * mul;
    let oy = -p[1] * mul;
    let (rx, ry) = rotate_cw(ox, oy, direction - 90.0);
    [pos[0] + rx, pos[1] + ry]
}

fn rotate_cw(x: f32, y: f32, degrees: f32) -> (f32, f32) {
    let rad = degrees.to_radians();
    let (sn, cs) = rad.sin_cos();
    (x * cs + y * sn, y * cs - x * sn)
}

fn ordered_radii(a: f32, b: f32) -> (f32, f32) {
    let a = a.max(0.0);
    let b = b.max(0.0);
    if a <= b { (a, b) } else { (b, a) }
}

fn shape_kind(v: f32) -> Option<ShapeKind> {
    if !v.is_finite() {
        return None;
    }
    match v.round() as i32 {
        0 => Some(ShapeKind::Rect),
        1 => Some(ShapeKind::Hex),
        2 => Some(ShapeKind::StarA),
        3 => Some(ShapeKind::StarB),
        4 => Some(ShapeKind::Arrow),
        _ => None,
    }
}

fn segment_bounds(p1: [f32; 2], p2: [f32; 2], reach: f32) -> Aabb {
    Aabb {
        min: [p1[0].min(p2[0]) - reach, p1[1].min(p2[1]) - reach],
        max: [p1[0].max(p2[0]) + reach, p1[1].max(p2[1]) + reach],
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx.hypot(dy)
}

/// SVG を作り直す段。1 が等倍で、表示が 2 倍になるまでは同じ段を使う。
pub fn mip_bucket(draw_scale_percent: f32, viewport: [u32; 2]) -> i16 {
    let pixel = pixel_stage(viewport);
    let unit = pixel[0].min(pixel[1]);
    let screen = (draw_scale_percent.abs() / 100.0) / unit.max(1e-6);
    let s = screen.max(1.0 / 64.0);
    s.log2().ceil().clamp(-6.0, 4.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn costume_at(x: f32, y: f32) -> DrawCommand {
        DrawCommand::costume(0, x, y, 100.0, 90.0)
    }

    #[test]
    fn upright_costume_puts_the_top_left_up_and_left() {
        let p = costume_corner(
            [0.0, 0.0],
            [0.0, 0.0, 100.0, 90.0],
            [5.0, 5.0],
            [10.0, 10.0],
        );
        assert!((p[0] + 5.0).abs() < 1e-4, "{p:?}");
        assert!((p[1] - 5.0).abs() < 1e-4, "{p:?}");
    }

    #[test]
    fn mip_bucket_steps_by_powers_of_two() {
        assert_eq!(mip_bucket(100.0, [480, 360]), 0);
        assert_eq!(mip_bucket(200.0, [480, 360]), 1);
        assert_eq!(mip_bucket(100.0, [960, 720]), 1);
    }

    #[test]
    fn offscreen_and_tiny_and_transparent_are_discarded() {
        let geom = CostumeGeom {
            center: [5.0, 5.0],
            size: [10.0, 10.0],
        };
        let view = [480, 360];
        assert!(!discard(&costume_at(0.0, 0.0), Some(geom), view));
        assert!(discard(&costume_at(1000.0, 0.0), Some(geom), view));
        let mut ghost = costume_at(0.0, 0.0);
        ghost.c[2] = 100.0;
        assert!(discard(&ghost, Some(geom), view));
        let tiny = DrawCommand::costume(0, 0.0, 0.0, 0.01, 90.0);
        assert!(discard(&tiny, Some(geom), view));
    }
}
