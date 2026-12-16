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
pub(super) enum Shader {
    General,
    Image,
    Fish,
    Solid,
    Bright,
}

pub(super) struct Batch {
    pub shader: Shader,
    pub instances: Range<u32>,
}

pub(super) struct Coverage {
    solid: Option<[u8; 4]>,
    opaque: bool,
    strips: Vec<[f32; 4]>,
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
            opaque,
            strips,
            outer: 2.,
            core: None,
        }
    }
}

fn simple(c: &DrawCommand) -> bool {
    c.kind == DrawKind::Costume as u32 && c.b == [0.; 4] && c.c[..2] == [0.; 2]
}

fn covers(atlas: &Atlas, c: &DrawCommand) -> bool {
    if !simple(c) || c.c[2] > 0. || c.a[3] != 90. || !atlas.coverage(c.costume).opaque {
        return false;
    }
    let item = atlas.items()[c.costume as usize];
    let [cx, cy, w, h] = item.center_size;
    let [l, t, r, b] = item.crop;
    let [x, y, size, _] = c.a;
    let s = size / 100.;
    let axis = |p: f32, q: f32, extent: f32| p.min(q) < -extent - 0.01 && p.max(q) > extent + 0.01;
    axis(x + (l * w - cx) * s, x + (r * w - cx) * s, 240.)
        && axis(y + (cy - t * h) * s, y + (cy - b * h) * s, 180.)
}

fn fish(c: &DrawCommand) -> bool {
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
            hole = hole.max(core_radius(radius, f.b[1]) * scale);
        }
    }
    (hole.min(1.) - 0.002).max(0.)
}

fn fish_bands(inner: f32, outer: f32, bands: &mut Vec<[f32; 4]>) {
    bands.clear();
    for i in 0..12 {
        let top = i as f32 / 12.;
        let bottom = (i + 1) as f32 / 12.;
        let near = (2. * top - 1.).max(1. - 2. * bottom).max(0.);
        let far = (1. - 2. * top).max(2. * bottom - 1.);
        let end = (outer * outer - near * near).sqrt().min(1.) * 0.5;
        if far >= inner {
            bands.push([0.5 - end, top, 0.5 + end, bottom]);
        } else {
            let start = (inner * inner - far * far).sqrt() * 0.5;
            bands.push([0.5 - end, top, 0.5 - start, bottom]);
            bands.push([0.5 + start, top, 0.5 + end, bottom]);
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
    let skip = if mode == FillMode::Full {
        input.iter().rposition(|c| covers(atlas, c)).unwrap_or(0)
    } else {
        0
    };
    let start = batches.len();
    let mut bands = Vec::new();
    for (i, mut c) in input[skip..].iter().copied().enumerate() {
        let mut shader = Shader::General;
        let mut strips = &[][..];
        if mode != FillMode::Original && simple(&c) {
            shader = Shader::Image;
            let coverage = atlas.coverage(c.costume);
            c.b = atlas.items()[c.costume as usize].crop;
            if mode == FillMode::Full {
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
            }
        } else if mode == FillMode::Full && fish(&c) {
            shader = Shader::Fish;
            let coverage = atlas.coverage(c.costume);
            let mut hole = 0.;
            if (0.0..=10000.).contains(&c.b[1])
                && let Some((radius, color)) = coverage.core
            {
                c.b[0] = core_radius(radius, c.b[1]).powi(2);
                c.block = u32::from_le_bytes(color);
                hole = hidden_radius(atlas, &c, &input[skip + i + 1..]);
            }
            c.c[..2].copy_from_slice(&[1., 1.]);
            if hole > 0.25 && *extra >= 23 {
                fish_bands(hole, coverage.outer.max(1.), &mut bands);
                strips = &bands;
                *extra -= strips.len() - 1;
            }
        } else if mode == FillMode::Full
            && c.kind == DrawKind::Costume as u32
            && c.b == [0.; 4]
            && c.c[0] == 0.
        {
            shader = Shader::Bright;
        }
        let index = output.len() as u32;
        if strips.is_empty() {
            output.push(c);
        } else {
            for &b in strips {
                if shader == Shader::Fish {
                    c.b[2..].copy_from_slice(&b[..2]);
                    c.c[..2].copy_from_slice(&b[2..]);
                    output.push(c);
                } else {
                    output.push(DrawCommand { b, ..c });
                }
            }
        }
        if batches.len() == start || batches.last().unwrap().shader != shader {
            batches.push(Batch {
                shader,
                instances: index..index,
            });
        }
        batches.last_mut().unwrap().instances.end = output.len() as u32;
    }
    skip
}
