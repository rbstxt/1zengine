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
    /// すでにある絵を縮める。SVG の再描画よりはるかに安い。
    pub fn downscale(&self, width: u32, height: u32) -> Decoded {
        if (width, height) == (self.width, self.height) {
            return Decoded {
                width: self.width,
                height: self.height,
                premul: self.premul.clone(),
            };
        }
        let source = image::RgbaImage::from_raw(self.width, self.height, self.premul.clone())
            .expect("premul size matches");
        let resized = image::imageops::resize(
            &source,
            width.max(1),
            height.max(1),
            image::imageops::FilterType::Triangle,
        );
        Decoded {
            width: resized.width(),
            height: resized.height(),
            premul: resized.into_raw(),
        }
    }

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
