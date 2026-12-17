//! 画面外と極小の命令を捨てるための範囲。
//!
//! fisheye、whirl、pixelate、mosaic はフラグメントシェーダーが四角形の内側で
//! UV を曲げるだけなので、コスチュームの広がりは元の四角形まで。向きを計算しなくて済むよう、
//! 回転の中心から一番遠い角までの円で調べる。

use ez_core::draw::{DrawCommand, DrawKind, ShapeKind};

pub const STAGE_W: f32 = 480.0;
pub const STAGE_H: f32 = 360.0;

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

    #[inline]
    fn is_tiny(self, min_w: f32, min_h: f32) -> bool {
        (self.max[0] - self.min[0]) < min_w && (self.max[1] - self.min[1]) < min_h
    }
}

pub fn pixel_stage(viewport: [u32; 2]) -> [f32; 2] {
    let w = viewport[0].max(1) as f32;
    let h = viewport[1].max(1) as f32;
    [STAGE_W / w, STAGE_H / h]
}

/// 回転の中心から、一番遠い角までの長さ。
pub fn costume_radius(center: [f32; 2], size: [f32; 2]) -> f32 {
    let x = center[0].abs().max((size[0] - center[0]).abs());
    let y = center[1].abs().max((size[1] - center[1]).abs());
    x.hypot(y)
}

/// 描かない命令なら `true`。`radius` は、コスチュームを使う命令なら [`costume_radius`]。
#[inline]
pub fn discard(cmd: &DrawCommand, radius: f32, pixel: [f32; 2]) -> bool {
    if cmd.is_transparent() || !finite(cmd) {
        return true;
    }
    let px = pixel[0].max(pixel[1]);
    let min_w = 0.1 * pixel[0];
    let min_h = 0.1 * pixel[1];
    let kind = cmd.kind;
    if kind == DrawKind::Costume as u32 || kind == DrawKind::Tint as u32 {
        let reach = cmd.a[2].abs() / 100.0 * radius;
        if reach <= 0.0 || reach.is_nan() {
            return true;
        }
        let x = cmd.a[0];
        let y = cmd.a[1];
        let min_x = x - reach;
        if !min_x.is_finite() {
            return true;
        }
        let max_x = x + reach;
        let min_y = y - reach;
        let max_y = y + reach;
        if (max_x - min_x) < min_w && (max_y - min_y) < min_h {
            return true;
        }
        let m = reach + px;
        return !(x + m >= -STAGE_W * 0.5
            && x - m <= STAGE_W * 0.5
            && y + m >= -STAGE_H * 0.5
            && y - m <= STAGE_H * 0.5);
    }
    if kind == DrawKind::Shape as u32 {
        let (inner, outer) = ordered_radii(cmd.a[2], cmd.a[3]);
        if outer <= 0.0 || (outer - inner) <= 1e-4 {
            return true;
        }
        let Some(sk) = shape_kind(cmd.b[1]) else {
            return true;
        };
        let x = cmd.a[0];
        let y = cmd.a[1];
        // 全ての ShapeKind は原点を含み、回転角によらず直径 >= 2.0 * outer、最大半径 <= 2.0 * outer。
        if x.abs() <= STAGE_W * 0.5
            && y.abs() <= STAGE_H * 0.5
            && outer < 1e30
            && outer * 1.4 >= 0.1 * px
        {
            return false;
        }
        let bound = outer * 2.0 + px;
        if x + bound < -STAGE_W * 0.5
            || x - bound > STAGE_W * 0.5
            || y + bound < -STAGE_H * 0.5
            || y - bound > STAGE_H * 0.5
        {
            return true;
        }
        let points = sk.points();
        let (sn, cs) = (cmd.b[0] - 90.0).to_radians().sin_cos();
        let first = points[0];
        let ox = first[0] * outer;
        let oy = -first[1] * outer;
        let mut core = Aabb::point([x + (ox * cs + oy * sn), y + (oy * cs - ox * sn)]);
        for p in &points[1..] {
            let ox = p[0] * outer;
            let oy = -p[1] * outer;
            core.add([x + (ox * cs + oy * sn), y + (oy * cs - ox * sn)]);
        }
        if !core.min[0].is_finite() || core.is_tiny(min_w, min_h) {
            return true;
        }
        return !core.inflate(px).overlaps_stage();
    }
    let Some(core) = core_bounds(cmd, radius) else {
        return true;
    };
    if !core.min[0].is_finite() || core.is_tiny(min_w, min_h) {
        return true;
    }
    !core.inflate(px).overlaps_stage()
}

// 帯は全面積と画面に入る外接矩形の小さい方で近似する。
#[cfg(feature = "measure-fill")]
pub(super) fn primitive_fill(cmd: &DrawCommand, pixel: f32, band: bool) -> f64 {
    let area = if cmd.kind == DrawKind::Line as u32 || cmd.kind == DrawKind::SoftLine as u32 {
        let [x, y, u, v] = cmd.a;
        let len = (u - x).hypot(v - y);
        let width = cmd.b[0].abs();
        let (pad, reach) = if cmd.kind == DrawKind::Line as u32 {
            (pixel * 0.55, width.max(pixel) * 0.5 + pixel * 0.55)
        } else {
            let radius = if cmd.b[1] != 0. {
                cmd.b[1].abs()
            } else {
                width * 0.5
            };
            let reach = radius.max(pixel) + pixel * 0.05;
            (reach, reach)
        };
        let (cs, sn) = if len > 1e-6 {
            ((u - x) / len, (v - y) / len)
        } else {
            (1., 0.)
        };
        let along = x * cs + y * sn;
        let across = y * cs - x * sn;
        let dx = 240. * cs.abs() + 180. * sn.abs();
        let dy = 240. * sn.abs() + 180. * cs.abs();
        ((along + len + pad).min(dx) - (along - pad).max(-dx)).max(0.)
            * ((across + reach).min(dy) - (across - reach).max(-dy)).max(0.)
    } else if let Some(bounds) = core_bounds(cmd, 0.) {
        let b = bounds.inflate(pixel);
        let limit = if band {
            band_area(cmd, pixel)
        } else {
            f32::INFINITY
        };
        limit.min(
            (b.max[0].min(240.) - b.min[0].max(-240.)).max(0.)
                * (b.max[1].min(180.) - b.min[1].max(-180.)).max(0.),
        )
    } else {
        0.
    };
    f64::from((area / (STAGE_W * STAGE_H)).min(1.))
}

#[cfg(feature = "measure-fill")]
fn band_area(cmd: &DrawCommand, pixel: f32) -> f32 {
    let (inner, outer) = ordered_radii(cmd.a[2], cmd.a[3]);
    if cmd.kind == DrawKind::Arc as u32 {
        let half = std::f32::consts::PI / 16.;
        let r = (outer + pixel) / half.cos();
        return 8. * (2. * half).sin() * (r * r - (inner - pixel).max(0.).powi(2));
    }
    let Some(kind) = shape_kind(cmd.b[1]) else {
        return 0.;
    };
    let points = kind.points();
    let mut area = 0.;
    let mut a = points[points.len() - 1];
    for &b in points {
        area += a[0] * b[1] - a[1] * b[0];
        a = b;
    }
    let pad = if kind == ShapeKind::Arrow { 3. } else { 2. } * pixel;
    let hole = if cmd.b[3] == 0. {
        (inner - pad).max(0.)
    } else {
        0.
    };
    area.abs() * 0.5 * ((outer + pad).powi(2) - hole * hole)
}

#[inline]
pub(crate) fn finite(cmd: &DrawCommand) -> bool {
    let s0 = cmd.a[0] + cmd.b[0] + cmd.c[0];
    let s1 = cmd.a[1] + cmd.b[1] + cmd.c[1];
    let s2 = cmd.a[2] + cmd.b[2] + cmd.c[2];
    let s3 = cmd.a[3] + cmd.b[3] + cmd.c[3];
    if ((s0 + s1) + (s2 + s3)).is_finite() {
        return true;
    }
    finite_exact(cmd)
}

#[cold]
fn finite_exact(cmd: &DrawCommand) -> bool {
    (cmd.a[0].is_finite() & cmd.a[1].is_finite() & cmd.a[2].is_finite() & cmd.a[3].is_finite())
        & (cmd.b[0].is_finite()
            & cmd.b[1].is_finite()
            & cmd.b[2].is_finite()
            & cmd.b[3].is_finite())
        & (cmd.c[0].is_finite()
            & cmd.c[1].is_finite()
            & cmd.c[2].is_finite()
            & cmd.c[3].is_finite())
}

fn core_bounds(cmd: &DrawCommand, radius: f32) -> Option<Aabb> {
    let kind = cmd.kind;
    if kind == DrawKind::Costume as u32 || kind == DrawKind::Tint as u32 {
        let reach = cmd.a[2].abs() / 100.0 * radius;
        return (reach > 0.0).then(|| Aabb::point([cmd.a[0], cmd.a[1]]).inflate(reach));
    }
    if kind == DrawKind::Line as u32 || kind == DrawKind::SoftLine as u32 {
        let p1 = [cmd.a[0], cmd.a[1]];
        let p2 = [cmd.a[2], cmd.a[3]];
        let width = cmd.b[0].abs();
        let radius = if kind == DrawKind::SoftLine as u32 {
            let r = cmd.b[1].abs();
            if r > 0.0 { r } else { width * 0.5 }
        } else {
            width * 0.5
        };
        if radius < 1e-4 && dist(p1, p2) < 1e-4 {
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
        let points = kind.points();
        let (sn, cs) = (cmd.b[0] - 90.0).to_radians().sin_cos();
        let px = cmd.a[0];
        let py = cmd.a[1];
        let first = points[0];
        let ox = first[0] * outer;
        let oy = -first[1] * outer;
        let mut aabb = Aabb::point([px + (ox * cs + oy * sn), py + (oy * cs - ox * sn)]);
        for p in &points[1..] {
            let ox = p[0] * outer;
            let oy = -p[1] * outer;
            aabb.add([px + (ox * cs + oy * sn), py + (oy * cs - ox * sn)]);
        }
        return Some(aabb);
    }
    None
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

/// 画面上の倍率から段を求める。IEEE 754 の指数部と仮数部から ceil(log2(s)) を直接計算する。
#[inline]
pub(crate) fn mip_bucket_scale(screen: f32) -> i16 {
    let s = screen.max(1.0 / 64.0);
    if !s.is_finite() {
        return 20;
    }
    let bits = s.to_bits();
    let exp = ((bits >> 23) as i32) - 127 + i32::from((bits & 0x7F_FFFF) != 0);
    exp.clamp(-6, 20) as i16
}

/// SVG を作り直す段。0 がステージ座標の 1 を 1 画素にする大きさで、1 増えるごとに 2 倍になる。
#[inline]
pub fn mip_bucket(draw_scale_percent: f32, pixel: [f32; 2]) -> i16 {
    let unit = pixel[0].min(pixel[1]);
    let screen = (draw_scale_percent.abs() / 100.0) / unit.max(1e-6);
    mip_bucket_scale(screen)
}

/// 画面を覆う範囲を効果の順に変換する。回転と魚眼では円で誤差を包む。
pub fn warped_bounds(
    cmd: &DrawCommand,
    [x, y, w, h]: [f32; 4],
    [mx, my, dx, dy]: [f32; 4],
    skin: [f32; 2],
) -> [f32; 4] {
    let repeats = ((cmd.c[0].abs() + 10.) / 10.).round().clamp(1., 512.);
    let axis = |mid: f32, extent: f32, origin: f32, len: f32, n: f32| {
        let mut a = ((mid - extent - origin) / len).clamp(0., 1.) * repeats;
        let mut b = ((mid + extent - origin) / len).clamp(0., 1.) * repeats;
        if cmd.c[0] != 0. {
            if a.floor() != b.floor() {
                a = 0.;
                b = 1.;
            } else {
                a = a.fract();
                b = b.fract();
            }
        }
        let block = cmd.b[3].abs() / 10.;
        if block > 1e-4 && skin[0] > 0. && skin[1] > 0. {
            let steps = n / block;
            a = ((a * steps).floor() + 0.5) / steps;
            b = ((b * steps).floor() + 0.5) / steps;
        }
        (a + b - 1., b - a)
    };
    let (u, du) = axis(mx, dx, x, w, skin[0]);
    let (v, dv) = axis(my, dy, y, h, skin[1]);
    let r = u.hypot(v);
    let mut error = du.hypot(dv);
    let angle = cmd.b[2].to_radians();
    let (sn, cs) = (angle * (1. - r).max(0.).powi(2)).sin_cos();
    let low = (r - error).max(0.);
    let high = r + error;
    error += r * (angle.abs() * 2. * (1. - low).max(0.) * error).min(2.);
    let power = (1. + cmd.b[1] / 100.).max(0.);
    let radial = |d: f32| if d >= 1. { d } else { d.powf(power) };
    let radius = radial(r);
    let gain = if r > 0. { radius / r } else { 0. };
    let delta = (radial(high) - radius).max(radius - radial(low));
    let pad = if low > 0. {
        delta + radius * (error / low).min(2.)
    } else {
        radial(high) + radius
    };
    let center = |p: f32, origin: f32, len: f32| {
        let mid = ((p * gain + 1.) * 0.5).clamp(0., 1.);
        origin + mid * len
    };
    [
        center(cs * u - sn * v, x, w),
        center(sn * u + cs * v, y, h),
        pad * w * 0.5 + 1e-5 * w,
        pad * h * 0.5 + 1e-5 * h,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn costume_at(x: f32, y: f32) -> DrawCommand {
        DrawCommand::costume(0, x, y, 100.0, 90.0)
    }

    #[test]
    fn mip_bucket_steps_by_powers_of_two() {
        assert_eq!(mip_bucket(100.0, pixel_stage([480, 360])), 0);
        assert_eq!(mip_bucket(200.0, pixel_stage([480, 360])), 1);
        assert_eq!(mip_bucket(100.0, pixel_stage([960, 720])), 1);
        for exp in -6..=15 {
            let p = 2.0_f32.powi(exp);
            assert_eq!(mip_bucket_scale(p), exp as i16);
            assert_eq!(mip_bucket_scale(p * 1.001), (exp + 1).min(20) as i16);
            assert_eq!(mip_bucket_scale(p * 0.999), exp.max(-6) as i16);
        }
        assert_eq!(mip_bucket_scale(0.0), -6);
        assert_eq!(mip_bucket_scale(f32::NAN), -6);
        assert_eq!(mip_bucket_scale(f32::INFINITY), 20);
        assert_eq!(mip_bucket_scale(1e20), 20);
    }

    #[test]
    fn offscreen_and_tiny_and_transparent_are_discarded() {
        let radius = costume_radius([5.0, 5.0], [10.0, 10.0]);
        let pixel = pixel_stage([480, 360]);
        assert!(!discard(&costume_at(0.0, 0.0), radius, pixel));
        assert!(discard(&costume_at(1000.0, 0.0), radius, pixel));
        let mut ghost = costume_at(0.0, 0.0);
        ghost.c[2] = 100.0;
        assert!(discard(&ghost, radius, pixel));
        let tiny = DrawCommand::costume(0, 0.0, 0.0, 0.01, 90.0);
        assert!(discard(&tiny, radius, pixel));
    }
}
