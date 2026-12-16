//! 座標、色、ベジェ。描画命令の引数は `ez_core::draw` のコメントに合わせる。

use crate::value::{num, scratch_atan_deg, scratch_clamp, scratch_cos, scratch_sin};

pub(crate) fn rotate(x: f64, y: f64, angle: f64, scale: f64) -> (f64, f64) {
    let (x, y, angle, scale) = (num(x), num(y), num(angle), num(scale));
    let c = scratch_cos(angle);
    let s = scratch_sin(angle);
    rotate_trig(x, y, c, s, scale)
}

pub(crate) fn rotate_trig(x: f64, y: f64, c: f64, s: f64, scale: f64) -> (f64, f64) {
    (scale * (x * c + y * s), scale * (y * c - x * s))
}

pub(crate) fn distance(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let (dx, dy) = (num(x2) - num(x1), num(y2) - num(y1));
    (dx * dx + dy * dy).sqrt()
}

pub(crate) fn direction(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let (x1, y1, x2, y2) = (num(x1), num(y1), num(x2), num(y2));
    let mut angle = scratch_atan_deg((x2 - x1) / (y2 - y1));
    if y1 > y2 {
        angle += 180.0;
    }
    angle
}

pub(crate) fn clamp_value(value: f64, min: f64, max: f64) -> f64 {
    scratch_clamp(value, min, max)
}

pub(crate) fn shape_kind(name: &str) -> Option<u32> {
    Some(match name {
        "Rect" => 0,
        "Hex" => 1,
        "StarA" => 2,
        "StarB" => 3,
        "Arrow" => 4,
        _ => return None,
    })
}

/// H は度、S と V は 0..1。
pub(crate) fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [f64; 3] {
    let s = num(s).clamp(0.0, 1.0);
    let v = num(v).clamp(0.0, 1.0);
    let h = num(h).rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

#[derive(Clone, Debug)]
pub(crate) struct Cubic {
    pub p0: [f64; 2],
    pub c1: [f64; 2],
    pub c2: [f64; 2],
    pub p1: [f64; 2],
}

pub(crate) fn parse_points(text: &str) -> Vec<Cubic> {
    let mut nums = Vec::new();
    for part in text.split([',', ' ', '\n', '\t']) {
        if part.is_empty() {
            continue;
        }
        let Ok(value) = part.parse::<f64>() else {
            return Vec::new();
        };
        if value.is_nan() {
            nums.push(0.0);
        } else {
            nums.push(value);
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 7 < nums.len() {
        out.push(Cubic {
            p0: [nums[i], nums[i + 1]],
            c1: [nums[i + 2], nums[i + 3]],
            c2: [nums[i + 4], nums[i + 5]],
            p1: [nums[i + 6], nums[i + 7]],
        });
        i += 8;
    }
    out
}

pub(crate) fn bezier_at(segments: &[Cubic], t: f64) -> (f64, f64) {
    if segments.is_empty() {
        return (0.0, 0.0);
    }
    let t = num(t);
    if t <= 0.0 {
        let p = segments[0].p0;
        return (p[0], p[1]);
    }
    if t >= 1.0 {
        let p = segments[segments.len() - 1].p1;
        return (p[0], p[1]);
    }
    let scaled = t * segments.len() as f64;
    let index = scaled.floor() as usize;
    let index = index.min(segments.len() - 1);
    let local = scaled - index as f64;
    let seg = &segments[index];
    let u = 1.0 - local;
    let uu = u * u;
    let tt = local * local;
    let w0 = uu * u;
    let w1 = 3.0 * uu * local;
    let w2 = 3.0 * u * tt;
    let w3 = tt * local;
    let x = w0 * seg.p0[0] + w1 * seg.c1[0] + w2 * seg.c2[0] + w3 * seg.p1[0];
    let y = w0 * seg.p0[1] + w1 * seg.c1[1] + w2 * seg.c2[1] + w3 * seg.p1[1];
    (x, y)
}

pub(crate) fn f32_finite(value: f64) -> Option<f32> {
    if !value.is_finite() {
        return None;
    }
    let value = value as f32;
    if value.is_finite() { Some(value) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_and_color() {
        let (x, y) = rotate(1.0, 0.0, 90.0, 2.0);
        assert_eq!(x, 0.0);
        assert_eq!(y, -2.0);
        assert_eq!(distance(0.0, 0.0, 3.0, 4.0), 5.0);
        assert_eq!(direction(0.0, 0.0, 1.0, 0.0), 90.0);
        assert_eq!(direction(0.0, 0.0, 0.0, 1.0), 0.0);
        assert_eq!(direction(0.0, 0.0, 0.0, -1.0), 180.0);
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(hsv_to_rgb(0.0, 0.0, 1.0), [1.0, 1.0, 1.0]);
        let (x, y) = bezier_at(&parse_points("0,0,0,0,10,0,10,0"), 0.5);
        assert_eq!(x, 5.0);
        assert_eq!(y, 0.0);
    }
}
