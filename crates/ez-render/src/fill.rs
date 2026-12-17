//! 連続する同じ描き方の命令だけをまとめる。

use super::{Atlas, DrawCommand, DrawKind, raster::Decoded};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FillMode {
    Original,
    #[default]
    Full,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(super) enum Shader {
    General,
    Image,
    Fish,
    Solid,
    Bright,
    Band,
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(super) struct Batch {
    pub shader: Shader,
    pub instances: Range<u32>,
}

pub(super) struct Coverage {
    pub(super) solid: Option<[u8; 4]>,
    pub(super) opaque: Option<[f32; 4]>,
    pub(super) strips: Vec<[f32; 4]>,
    outer: f32,
    core: Option<(f32, [u8; 4])>,
}

impl Coverage {
    // 魚眼で引き伸ばされる中心の単色部分。半径は切り抜く前の UV で測る。
    pub fn find_core(&mut self, image: &Decoded, [x, y, sx, sy]: [f32; 4]) {
        let w = image.width as usize;
        let h = image.height as usize;
        let cx = (x + 0.5 * sx) * w as f32;
        let cy = (y + 0.5 * sy) * h as f32;
        if !(0.0..w as f32).contains(&cx) || !(0.0..h as f32).contains(&cy) {
            return;
        }
        let pixels = image.premul.as_chunks::<4>().0;
        let color = pixels[cy as usize * w + cx as usize];
        let dx = 2. / (sx * w as f32);
        let dy = 2. / (sy * h as f32);
        let mut radius2 = 1.0_f32;
        // 異なる色の画素の中心から、補間の範囲と丸めの余裕を引く。
        for (j, row) in pixels.chunks_exact(w).enumerate() {
            let v = ((j as f32 + 0.5 - cy).abs() - 1.5).max(0.) * dy;
            if v * v >= radius2 {
                continue;
            }
            for (i, pixel) in row.iter().enumerate() {
                if *pixel != color {
                    let u = ((i as f32 + 0.5 - cx).abs() - 1.5).max(0.) * dx;
                    radius2 = radius2.min(u * u + v * v);
                    if radius2 <= 0.0001 {
                        return;
                    }
                }
            }
        }
        self.core = Some((radius2.sqrt(), color));
        // 端の画素は切り抜く前の絵の端まで引き伸ばされる。
        let far = |i: usize, n: usize, center: f32, step: f32| {
            if i == 0 || i + 1 == n {
                1.
            } else {
                ((i as f32 + 0.5 - center).abs() + 1.5) * step
            }
        };
        let mut outer2 = 0.0_f32;
        for (j, row) in pixels.chunks_exact(w).enumerate() {
            if let Some(l) = row.iter().position(|p| p[3] != 0) {
                let r = row.iter().rposition(|p| p[3] != 0).unwrap();
                let u = far(l, w, cx, dx).max(far(r, w, cx, dx));
                let v = far(j, h, cy, dy);
                outer2 = outer2.max(u * u + v * v);
            }
        }
        self.outer = outer2.sqrt();
    }

    pub fn new(image: &Decoded, crop: [f32; 4]) -> Self {
        let pixels = image.premul.as_chunks::<4>().0;
        let first = pixels[0];
        let solid = pixels.iter().all(|p| *p == first).then_some(first);
        let opaque = pixels.iter().all(|p| p[3] == 255);
        let mut strips = Vec::new();
        let (w, h) = (image.width as usize, image.height as usize);
        if !opaque && w * h >= 65536 && crop[2] > crop[0] {
            let mut area = 0.;
            let step = h.div_ceil(16);
            for y in (0..h).step_by(step) {
                let end = (y + step).min(h);
                let mut l = w;
                let mut r = 0;
                // 線形補間で隣の行と列も読む。
                for row in pixels[y.saturating_sub(1) * w..(end + 1).min(h) * w].chunks_exact(w) {
                    if let Some(x) = row.iter().position(|p| p[3] != 0) {
                        l = l.min(x.saturating_sub(1));
                        r = r.max(row.iter().rposition(|p| p[3] != 0).unwrap() + 2);
                    }
                }
                let a = crop[0].max(l as f32 / w as f32);
                let b = crop[1].max(y as f32 / h as f32);
                let c = crop[2].min(r as f32 / w as f32);
                let d = crop[3].min(end as f32 / h as f32);
                if a < c && b < d {
                    strips.push([a, b, c, d]);
                    area += (c - a) * (d - b);
                }
            }
            if area > 0.6 * (crop[2] - crop[0]) * (crop[3] - crop[1]) {
                strips.clear();
            }
        }
        Self {
            solid,
            opaque: if opaque {
                Some(crop)
            } else {
                opaque_rect(pixels, w, h, crop)
            },
            strips,
            outer: 2.,
            core: None,
        }
    }
}

// 中央の行から上下へ広げ、全行で共通する不透明な幅を残す。
fn opaque_rect(pixels: &[[u8; 4]], w: usize, h: usize, crop: [f32; 4]) -> Option<[f32; 4]> {
    let (mut left, mut right) = (0, w);
    let (mut best, mut area) = (None, 0);
    let mid = w / 2;
    for n in 0..h.div_ceil(2) {
        let top = (h - 1) / 2 - n;
        let bottom = h - top;
        for y in [top, bottom - 1] {
            let row = &pixels[y * w..(y + 1) * w];
            if row[mid][3] != 255 {
                return best;
            }
            if let Some(x) = row[left..mid].iter().rposition(|p| p[3] != 255) {
                left += x + 1;
            }
            if let Some(x) = row[mid..right].iter().position(|p| p[3] != 255) {
                right = mid + x;
            }
        }
        // 線形補間が半透明な隣の画素に届かないようにする。
        if right - left > 2 && bottom - top > 2 && (right - left - 2) * (bottom - top - 2) > area {
            area = (right - left - 2) * (bottom - top - 2);
            best = Some([
                crop[0].max((left + 1) as f32 / w as f32),
                crop[1].max((top + 1) as f32 / h as f32),
                crop[2].min((right - 1) as f32 / w as f32),
                crop[3].min((bottom - 1) as f32 / h as f32),
            ]);
        }
    }
    best
}

#[inline]
pub(super) fn image(c: &DrawCommand) -> bool {
    c.kind == DrawKind::Costume as u32 && c.b == [0.; 4] && c.c[0] == 0.
}

#[inline]
pub(super) fn covers_opaque(c: &DrawCommand, center_size: [f32; 4], opaque: [f32; 4]) -> bool {
    if c.c[2] > 0. || c.a[3].abs() > 3600. {
        return false;
    }
    let [cx, cy, w, h] = center_size;
    let [l, t, r, b] = opaque;
    let [mut x, mut y, size, angle] = c.a;
    let s_abs = size.abs() * 0.01;
    if !((r - l) * w * s_abs > 360. && (b - t) * h * s_abs > 360.) {
        return false;
    }
    let (dx, dy) = if angle == 90. {
        (240., 180.)
    } else {
        let (sn, cs) = (angle - 90.).to_radians().sin_cos();
        (x, y) = (cs * x - sn * y, sn * x + cs * y);
        (
            240. * cs.abs() + 180. * sn.abs(),
            240. * sn.abs() + 180. * cs.abs(),
        )
    };
    let s = size / 100.;
    let axis = |p: f32, q: f32, extent: f32| p.min(q) < -extent - 0.01 && p.max(q) > extent + 0.01;
    axis(x + (l * w - cx) * s, x + (r * w - cx) * s, dx)
        && axis(y + (cy - t * h) * s, y + (cy - b * h) * s, dy)
}

#[inline]
fn covers(atlas: &Atlas, c: &DrawCommand) -> bool {
    if !image(c) {
        return false;
    }
    let Some(opaque) = atlas.coverage(c.costume).opaque else {
        return false;
    };
    covers_opaque(c, atlas.items()[c.costume as usize].center_size, opaque)
}

#[inline]
pub(super) fn fish(c: &DrawCommand) -> bool {
    c.kind == DrawKind::Costume as u32
        && c.costume < 0x8000_0000
        && c.b[0] == 0.
        && c.b[1] != 0.
        && c.b[2..] == [0.; 2]
        && c.c[..2] == [0.; 2]
}

fn core_radius(radius: f32, effect: f32) -> f32 {
    (radius.powf(100. / (effect + 100.)) - 0.001).max(0.)
}

// 同心で向きが同じなら、手前の単色の楕円に内接する範囲を省ける。
fn hidden_radius(atlas: &Atlas, c: &DrawCommand, front: &[DrawCommand]) -> f32 {
    let [cx, cy, w, h] = atlas.items()[c.costume as usize].center_size;
    let centered = |x: f32, y: f32, w: f32, h: f32| {
        (x / w - 0.5).abs() < 0.00001 && (y / h - 0.5).abs() < 0.00001
    };
    if !centered(cx, cy, w, h) {
        return 0.;
    }
    let mut hole = 0.0_f32;
    for f in front.iter().take(16) {
        if !fish(f)
            || f.a[..2] != c.a[..2]
            || f.a[3] != c.a[3]
            || f.c[2] > 0.
            || !(0.0..=10000.).contains(&f.b[1])
        {
            continue;
        }
        let Some((radius, [_, _, _, 255])) = atlas.coverage(f.costume).core else {
            continue;
        };
        let [x, y, fw, fh] = atlas.items()[f.costume as usize].center_size;
        if centered(x, y, fw, fh) {
            let scale = (f.a[2] / c.a[2]).abs() * (fw / w).min(fh / h);
            hole = hole.max((core_radius(radius, f.b[1]) - 0.001) * scale);
        }
    }
    (hole.min(1.) - 0.002).max(0.)
}

// 隣り合う台形が同じ頂点を使うように、外周の点を順に渡す。
// (1, 0.5) と (0.8, 0.8) を結ぶ辺は原点から 1.10 以上離れている。
fn fish_ring(mut c: DrawCommand, inner: f32, outer: f32, output: &mut Vec<DrawCommand>) {
    let d = if outer <= 1.08 { 0.8 } else { 1. };
    let mut a = [1., 0.];
    c.c[3] = inner;
    for _ in 0..4 {
        let [x, y] = a;
        for b in [
            [x - y * 0.5, y + x * 0.5],
            [(x - y) * d, (y + x) * d],
            [x * 0.5 - y, y * 0.5 + x],
            [-y, x],
        ] {
            c.b[2..].copy_from_slice(&a);
            c.c[..2].copy_from_slice(&b);
            output.push(c);
            a = b;
        }
    }
}

pub(super) fn compile(
    mode: FillMode,
    atlas: &Atlas,
    input: &[DrawCommand],
    output: &mut Vec<DrawCommand>,
    batches: &mut Vec<Batch>,
    extra: &mut usize,
) -> usize {
    if mode == FillMode::Original {
        let index = output.len() as u32;
        output.extend_from_slice(input);
        let end = output.len() as u32;
        if end > index {
            batches.push(Batch {
                shader: Shader::General,
                instances: index..end,
            });
        }
        return 0;
    }
    let skip = input.iter().rposition(|c| covers(atlas, c)).unwrap_or(0);
    let tail = &input[skip..];
    output.reserve(tail.len());
    let items = atlas.items();
    let bordered = atlas.bordered;
    let mut cur_shader: Option<Shader> = None;
    let mut cur_start = output.len() as u32;

    const COSTUME: u32 = DrawKind::Costume as u32;
    const SHAPE: u32 = DrawKind::Shape as u32;
    const ARC: u32 = DrawKind::Arc as u32;

    for (i, mut c) in tail.iter().copied().enumerate() {
        let mut shader = Shader::General;
        let mut strips = &[][..];
        let index = output.len() as u32;
        match c.kind {
            COSTUME => {
                if c.b == [0.; 4] && c.c[0] == 0. {
                    if c.c[1] == 0. {
                        shader = Shader::Image;
                        let coverage = atlas.coverage(c.costume);
                        c.b = items[c.costume as usize].crop;
                        if let Some(color) = coverage.solid {
                            shader = Shader::Solid;
                            let alpha = 1. - (c.c[2] * 0.01).clamp(0., 1.);
                            c.c = color.map(|v| f32::from(v) / 255. * alpha);
                        } else if c.a[3] == 90.
                            && coverage.strips.len() > 1
                            && coverage.strips.len() - 1 <= *extra
                        {
                            strips = &coverage.strips;
                            *extra -= strips.len() - 1;
                        }
                        if bordered
                            && shader == Shader::Image
                            && tail
                                .get(i + 1)
                                .is_some_and(|next| image(next) && next.c[1] != 0.)
                        {
                            shader = Shader::Bright;
                        }
                    } else {
                        shader = Shader::Bright;
                        c.b = items[c.costume as usize].crop;
                    }
                } else if fish(&c) {
                    shader = Shader::Fish;
                    let coverage = atlas.coverage(c.costume);
                    let mut hole = 0.;
                    c.reserved = 4.0_f32.to_bits();
                    if (0.0..=10000.).contains(&c.b[1])
                        && let Some((radius, color)) = coverage.core
                    {
                        c.b[0] = core_radius(radius, c.b[1]).powi(2);
                        c.block = u32::from_le_bytes(color);
                        // 魚眼の外周は半径1より外では動かない。補間誤差の分だけ広げる。
                        let outer = if coverage.outer < 1. {
                            coverage.outer.powf(100. / (c.b[1] + 100.))
                        } else {
                            coverage.outer
                        };
                        c.reserved = (outer + 0.001).powi(2).to_bits();
                        hole = hidden_radius(atlas, &c, &tail[i + 1..]);
                    }
                    c.c[3] = 0.;
                    if hole > 0.25 && *extra >= 15 {
                        fish_ring(c, hole, coverage.outer, output);
                        *extra -= 15;
                    }
                }
            }
            // 部分円弧は開始角で濃さが不連続なので、元の四角形の座標補間を保つ。
            SHAPE => shader = Shader::Band,
            ARC if (c.b[1] - c.b[0]).abs() >= 360. => {
                shader = Shader::Band;
            }
            _ => {}
        }
        if !strips.is_empty() {
            for &b in strips {
                output.push(DrawCommand { b, ..c });
            }
        } else if output.len() as u32 == index {
            output.push(c);
        }
        if let Some(prev) = cur_shader {
            if prev != shader {
                batches.push(Batch {
                    shader: prev,
                    instances: cur_start..index,
                });
                cur_shader = Some(shader);
                cur_start = index;
            }
        } else {
            cur_shader = Some(shader);
            cur_start = index;
        }
    }
    if let Some(shader) = cur_shader {
        batches.push(Batch {
            shader,
            instances: cur_start..output.len() as u32,
        });
    }
    skip
}
