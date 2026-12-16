//! PNG、JPEG、SVG を乗算済み RGBA にする。

use std::sync::Arc;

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

pub fn open(source: &CostumeSource, fonts: &Arc<usvg::fontdb::Database>) -> Image {
    match source.format {
        CostumeFormat::Svg => {
            let options = usvg::Options {
                fontdb: Arc::clone(fonts),
                // 素材の中の相対パスを、ファイルとして開かない。
                resources_dir: None,
                image_href_resolver: usvg::ImageHrefResolver {
                    resolve_string: Box::new(|_, _| None),
                    ..Default::default()
                },
                ..Default::default()
            };
            usvg::Tree::from_data(&source.bytes, &options)
                .map_or(Image::Broken, |tree| Image::Svg(Box::new(tree)))
        }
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
) -> Option<Decoded> {
    let premul = match image {
        Image::Svg(tree) => {
            let size = tree.size();
            let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
            let scale = tiny_skia::Transform::from_scale(
                width as f32 / size.width(),
                height as f32 / size.height(),
            );
            resvg::render(tree, scale, &mut pixmap.as_mut());
            pixmap.take()
        }
        Image::Bitmap(w, h) => {
            let mut pixels = image::load_from_memory(&source.bytes).ok()?.into_rgba8();
            // 乗算してから縮める。先に縮めると、透明な画素の色が縁ににじむ。
            for px in pixels.chunks_exact_mut(4) {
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
