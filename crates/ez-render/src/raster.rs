//! PNG、JPEG、SVG を乗算済み RGBA にする。

use resvg::{tiny_skia, usvg};

use crate::{CostumeFormat, CostumeSource};

pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub premul: Vec<u8>,
}

/// 読み込んだコスチューム。SVG は解析の結果を残し、大きさの段が変わったときに使い回す。
pub enum Image {
    Svg(Box<usvg::Tree>),
    /// 幅、高さ。画素は使うときに復号する。
    Bitmap(u32, u32),
    Broken,
}

pub fn open(source: &CostumeSource, options: &usvg::Options) -> Image {
    match source.format {
        CostumeFormat::Svg => usvg::Tree::from_data(&source.bytes, options)
            .map_or(Image::Broken, |tree| Image::Svg(Box::new(tree))),
        CostumeFormat::Png | CostumeFormat::Jpeg => {
            image::ImageReader::new(std::io::Cursor::new(&source.bytes[..]))
                .with_guessed_format()
                .ok()
                .and_then(|reader| reader.into_dimensions().ok())
                .map_or(Image::Broken, |(w, h)| Image::Bitmap(w, h))
        }
    }
}

/// `width` × `height` の画素にする。
pub fn rasterize(
    source: &CostumeSource,
    image: &Image,
    width: u32,
    height: u32,
    rect: [f32; 4],
) -> Option<Decoded> {
    let premul = match image {
        Image::Svg(tree) => {
            let size = tree.size();
            let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
            let [x, y, w, h] = rect;
            let sx = width as f32 / w;
            let sy = height as f32 / h;
            let scale = tiny_skia::Transform::from_row(
                sx * source.size[0] / size.width(),
                0.,
                0.,
                sy * source.size[1] / size.height(),
                -x * sx,
                -y * sy,
            );
            resvg::render(tree, scale, &mut pixmap.as_mut());
            pixmap.take()
        }
        Image::Bitmap(w, h) => {
            let mut pixels = image::load_from_memory(&source.bytes).ok()?.into_rgba8();
            // 乗算してから縮める。先に縮めると、透明な画素の色が縁ににじむ。
            for px in pixels.as_chunks_mut::<4>().0 {
                let a = u32::from(px[3]);
                for channel in &mut px[..3] {
                    *channel = ((u32::from(*channel) * a + 127) / 255) as u8;
                }
            }
            if (width, height) != (*w, *h) {
                pixels = image::imageops::resize(
                    &pixels,
                    width,
                    height,
                    image::imageops::FilterType::Triangle,
                );
            }
            pixels.into_raw()
        }
        Image::Broken => return None,
    };
    Some(Decoded {
        width,
        height,
        premul,
    })
}

impl Image {
    pub fn bounds(&self, [w, h]: [f32; 2]) -> [f32; 4] {
        let Self::Svg(tree) = self else {
            return [0., 0., w, h];
        };
        let b = tree.root().abs_stroke_bounding_box();
        let sx = w / tree.size().width();
        let sy = h / tree.size().height();
        let x = (b.left() * sx).clamp(-65536., 0.);
        let y = (b.top() * sy).clamp(-65536., 0.);
        let right = (b.right() * sx - w).clamp(0., 65536.) + w;
        let bottom = (b.bottom() * sy - h).clamp(0., 65536.) + h;
        [x, y, right - x, bottom - y]
    }
}

impl Decoded {
    pub fn crop(&self) -> [f32; 4] {
        let (w, h) = (self.width as usize, self.height as usize);
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        for (y, row) in self.premul.chunks_exact(w * 4).enumerate() {
            let opaque = |p: &[u8; 4]| p[3] != 0;
            if let Some(x) = row.as_chunks::<4>().0.iter().position(opaque) {
                left = left.min(x);
                right = right.max(row.as_chunks::<4>().0.iter().rposition(opaque).unwrap() + 1);
                top = top.min(y);
                bottom = y + 1;
            }
        }
        if bottom == 0 {
            return [0.; 4];
        }
        [
            left.saturating_sub(1) as f32 / w as f32,
            top.saturating_sub(1) as f32 / h as f32,
            (right + 1).min(w) as f32 / w as f32,
            (bottom + 1).min(h) as f32 / h as f32,
        ]
    }
}

/// 外周までになだらかに透明になる単独の放射グラデーション。
pub fn soft_gradient(image: &Image) -> bool {
    let Image::Svg(tree) = image else {
        return false;
    };
    let mut group = tree.root();
    let path = loop {
        if !group.filters().is_empty() || group.clip_path().is_some() || group.mask().is_some() {
            return false;
        }
        match group.children() {
            [usvg::Node::Group(inner)] => group = inner,
            [usvg::Node::Path(path)] => break path,
            _ => return false,
        }
    };
    let Some(usvg::Paint::RadialGradient(g)) = path.fill().map(|fill| fill.paint()) else {
        return false;
    };
    let [a, b] = g.stops() else { return false };
    if path.stroke().is_some()
        || !g.transform().is_identity()
        || g.cx() != g.fx()
        || g.cy() != g.fy()
        || b.opacity().get() != 0.
        || b.offset().get() - a.offset().get() < 0.25
        || path.data().verbs().len() > 8
    {
        return false;
    }
    let r = g.r().get();
    let bounds = path.bounding_box();
    let near = |v: f32| (v - r).abs() < r * 0.001;
    near(g.cx() - bounds.left())
        && near(bounds.right() - g.cx())
        && near(g.cy() - bounds.top())
        && near(bounds.bottom() - g.cy())
}

/// 見た目（乗算済み RGBA の全チャンネル差が 1 以下）を保てる範囲で縦・横を別々に半分ずつ縮める。
pub fn shrink_smooth(image: Decoded) -> Decoded {
    let (ow, oh) = (image.width, image.height);
    if ow <= 1 && oh <= 1 {
        return image;
    }
    if image.premul.len() < (ow as usize * oh as usize * 4) {
        return image;
    }

    // 単色画像は即座に 1x1 へ縮める。
    let first: [u8; 4] = image.premul[..4].try_into().unwrap();
    if image.premul.as_chunks::<4>().0.iter().all(|p| *p == first) {
        return Decoded {
            width: 1,
            height: 1,
            premul: first.to_vec(),
        };
    }

    let mut cur_w = ow;
    let mut cur_h = oh;
    let mut cur: Option<Vec<u8>> = None;

    loop {
        let mut shrunk = false;
        if cur_w > 1 {
            let next_w = cur_w.div_ceil(2);
            let src = cur.as_deref().unwrap_or(&image.premul);
            if can_shrink_to(&image, src, cur_w, cur_h, next_w, cur_h, true) {
                let next = halve_x(src, cur_w, cur_h, next_w);
                cur = Some(next);
                cur_w = next_w;
                shrunk = true;
            }
        }
        if cur_h > 1 {
            let next_h = cur_h.div_ceil(2);
            let src = cur.as_deref().unwrap_or(&image.premul);
            if can_shrink_to(&image, src, cur_w, cur_h, cur_w, next_h, false) {
                let next = halve_y(src, cur_w, cur_h, next_h);
                cur = Some(next);
                cur_h = next_h;
                shrunk = true;
            }
        }
        if !shrunk {
            break;
        }
    }

    match cur {
        Some(premul) => Decoded {
            width: cur_w,
            height: cur_h,
            premul,
        },
        None => image,
    }
}

#[inline]
fn halve_pixel_x(src: &[u8], src_w: usize, sy: usize, i: usize) -> [u32; 4] {
    let base = (sy * src_w + i * 2) * 4;
    if i * 2 + 1 < src_w {
        [
            (u32::from(src[base]) + u32::from(src[base + 4]) + 1) >> 1,
            (u32::from(src[base + 1]) + u32::from(src[base + 5]) + 1) >> 1,
            (u32::from(src[base + 2]) + u32::from(src[base + 6]) + 1) >> 1,
            (u32::from(src[base + 3]) + u32::from(src[base + 7]) + 1) >> 1,
        ]
    } else {
        [
            u32::from(src[base]),
            u32::from(src[base + 1]),
            u32::from(src[base + 2]),
            u32::from(src[base + 3]),
        ]
    }
}

#[inline]
fn halve_pixel_y(src: &[u8], src_w: usize, src_h: usize, j: usize, sx: usize) -> [u32; 4] {
    let base = (j * 2 * src_w + sx) * 4;
    if j * 2 + 1 < src_h {
        let base2 = base + src_w * 4;
        [
            (u32::from(src[base]) + u32::from(src[base2]) + 1) >> 1,
            (u32::from(src[base + 1]) + u32::from(src[base2 + 1]) + 1) >> 1,
            (u32::from(src[base + 2]) + u32::from(src[base2 + 2]) + 1) >> 1,
            (u32::from(src[base + 3]) + u32::from(src[base2 + 3]) + 1) >> 1,
        ]
    } else {
        [
            u32::from(src[base]),
            u32::from(src[base + 1]),
            u32::from(src[base + 2]),
            u32::from(src[base + 3]),
        ]
    }
}

#[inline]
fn halve_pixel(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    nx: usize,
    ny: usize,
    along_x: bool,
) -> [u32; 4] {
    if along_x {
        halve_pixel_x(src, src_w, ny, nx)
    } else {
        halve_pixel_y(src, src_w, src_h, ny, nx)
    }
}

#[inline]
fn within_tol(orig: &[u8], v: [u32; 4]) -> bool {
    orig[0].abs_diff(v[0] as u8) <= 1
        && orig[1].abs_diff(v[1] as u8) <= 1
        && orig[2].abs_diff(v[2] as u8) <= 1
        && orig[3].abs_diff(v[3] as u8) <= 1
}

#[inline]
fn sample_bilinear(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    x0: usize,
    x1: usize,
    fx: u32,
    y0: usize,
    y1: usize,
    fy: u32,
    along_x: bool,
) -> [u32; 4] {
    let p00 = halve_pixel(src, src_w, src_h, x0, y0, along_x);
    let p10 = if x1 != x0 {
        halve_pixel(src, src_w, src_h, x1, y0, along_x)
    } else {
        p00
    };
    let p01 = if y1 != y0 {
        halve_pixel(src, src_w, src_h, x0, y1, along_x)
    } else {
        p00
    };
    let p11 = if x1 != x0 && y1 != y0 {
        halve_pixel(src, src_w, src_h, x1, y1, along_x)
    } else if y1 != y0 {
        p01
    } else {
        p10
    };
    let ix = 256 - fx;
    let iy = 256 - fy;
    let mut out = [0u32; 4];
    for c in 0..4 {
        let top = p00[c] * ix + p10[c] * fx;
        let bot = p01[c] * ix + p11[c] * fx;
        out[c] = (top * iy + bot * fy + 32768) >> 16;
    }
    out
}

#[inline]
fn linear_coord(pos: usize, orig_len: usize, next_len: usize) -> (usize, usize, u32) {
    let t = ((pos as f32 + 0.5) * (next_len as f32 / orig_len as f32) - 0.5)
        .clamp(0.0, (next_len - 1) as f32);
    let i0 = t.floor() as usize;
    let i1 = (i0 + 1).min(next_len - 1);
    let frac = ((t - i0 as f32) * 256.0).round() as u32;
    (i0, i1, frac)
}

fn can_shrink_to(
    orig: &Decoded,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    next_w: u32,
    next_h: u32,
    along_x: bool,
) -> bool {
    let ow = orig.width as usize;
    let oh = orig.height as usize;
    let sw = src_w as usize;
    let sh = src_h as usize;
    let nw = next_w as usize;
    let nh = next_h as usize;

    // 粗い標本チェックで鋭い絵（文字・線・アイコン）を早く見切る。
    let step_x = (ow / 16).max(1);
    let step_y = (oh / 16).max(1);
    // まず中央の十字をチェックする。
    let mid_y = oh / 2;
    let (my0, my1, mfy) = linear_coord(mid_y, oh, nh);
    for ox in (0..ow).step_by(step_x) {
        let (x0, x1, fx) = linear_coord(ox, ow, nw);
        let val = sample_bilinear(src, sw, sh, x0, x1, fx, my0, my1, mfy, along_x);
        let idx = (mid_y * ow + ox) * 4;
        if !within_tol(&orig.premul[idx..idx + 4], val) {
            return false;
        }
    }
    let mid_x = ow / 2;
    let (mx0, mx1, mfx) = linear_coord(mid_x, ow, nw);
    for oy in (0..oh).step_by(step_y) {
        let (y0, y1, fy) = linear_coord(oy, oh, nh);
        let val = sample_bilinear(src, sw, sh, mx0, mx1, mfx, y0, y1, fy, along_x);
        let idx = (oy * ow + mid_x) * 4;
        if !within_tol(&orig.premul[idx..idx + 4], val) {
            return false;
        }
    }
    // 次に全体の格子標本をチェックする。
    if step_x > 1 || step_y > 1 {
        for oy in (0..oh).step_by(step_y) {
            let (y0, y1, fy) = linear_coord(oy, oh, nh);
            for ox in (0..ow).step_by(step_x) {
                let (x0, x1, fx) = linear_coord(ox, ow, nw);
                let val = sample_bilinear(src, sw, sh, x0, x1, fx, y0, y1, fy, along_x);
                let idx = (oy * ow + ox) * 4;
                if !within_tol(&orig.premul[idx..idx + 4], val) {
                    return false;
                }
            }
        }
    }

    // 粗いチェックを通った場合のみ全画素を厳密に比較する。
    let x_map: Vec<(usize, usize, u32)> = (0..ow).map(|ox| linear_coord(ox, ow, nw)).collect();
    for oy in 0..oh {
        let (y0, y1, fy) = linear_coord(oy, oh, nh);
        let row_off = oy * ow * 4;
        for (ox, &(x0, x1, fx)) in x_map.iter().enumerate() {
            let val = sample_bilinear(src, sw, sh, x0, x1, fx, y0, y1, fy, along_x);
            let idx = row_off + ox * 4;
            if !within_tol(&orig.premul[idx..idx + 4], val) {
                return false;
            }
        }
    }
    true
}

fn halve_x(src: &[u8], src_w: u32, src_h: u32, next_w: u32) -> Vec<u8> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let nw = next_w as usize;
    let mut out = Vec::with_capacity(nw * sh * 4);
    for sy in 0..sh {
        let row = &src[sy * sw * 4..(sy + 1) * sw * 4];
        let pairs = sw / 2;
        for i in 0..pairs {
            let b = i * 8;
            out.push(((u32::from(row[b]) + u32::from(row[b + 4]) + 1) >> 1) as u8);
            out.push(((u32::from(row[b + 1]) + u32::from(row[b + 5]) + 1) >> 1) as u8);
            out.push(((u32::from(row[b + 2]) + u32::from(row[b + 6]) + 1) >> 1) as u8);
            out.push(((u32::from(row[b + 3]) + u32::from(row[b + 7]) + 1) >> 1) as u8);
        }
        if sw % 2 == 1 {
            out.extend_from_slice(&row[pairs * 8..pairs * 8 + 4]);
        }
    }
    out
}

fn halve_y(src: &[u8], src_w: u32, src_h: u32, next_h: u32) -> Vec<u8> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let nh = next_h as usize;
    let stride = sw * 4;
    let mut out = Vec::with_capacity(nh * stride);
    let pairs = sh / 2;
    for j in 0..pairs {
        let r0 = &src[j * 2 * stride..(j * 2 + 1) * stride];
        let r1 = &src[(j * 2 + 1) * stride..(j * 2 + 2) * stride];
        for (&a, &b) in r0.iter().zip(r1.iter()) {
            out.push(((u32::from(a) + u32::from(b) + 1) >> 1) as u8);
        }
    }
    if sh % 2 == 1 {
        out.extend_from_slice(&src[pairs * 2 * stride..pairs * 2 * stride + stride]);
    }
    out
}
