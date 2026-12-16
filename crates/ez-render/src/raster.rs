//! PNG / JPEG / SVG を乗算済み RGBA にする。
//!
//! SVG の画素の段は呼び出し側が決める。ビットマップは元の解像度のまま使う。

use crate::CostumeFormat;
use crate::CostumeSource;

pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub premul: Vec<u8>,
}

pub fn decode(
    source: &CostumeSource,
    max_dim: u32,
    svg_w: u32,
    svg_h: u32,
) -> Result<Decoded, String> {
    match source.format {
        CostumeFormat::Png | CostumeFormat::Jpeg => decode_bitmap(&source.bytes, max_dim),
        CostumeFormat::Svg => decode_svg(&source.bytes, max_dim, svg_w, svg_h),
    }
}

fn decode_bitmap(bytes: &[u8], max_dim: u32) -> Result<Decoded, String> {
    let image = image::load_from_memory(bytes).map_err(|err| err.to_string())?;
    let rgba = image.to_rgba8();
    let (mut w, mut h) = rgba.dimensions();
    let mut pixels = rgba.into_raw();
    premul(&mut pixels);
    let limit = max_dim.max(1);
    if w > limit || h > limit {
        let scale = (limit as f32 / w.max(h) as f32).min(1.0);
        let nw = (w as f32 * scale).round().max(1.0) as u32;
        let nh = (h as f32 * scale).round().max(1.0) as u32;
        let src = image::RgbaImage::from_raw(w, h, pixels).ok_or("画像の寸法が合いません")?;
        let dst = image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle);
        w = nw;
        h = nh;
        pixels = dst.into_raw();
    }
    Ok(Decoded {
        width: w.max(1),
        height: h.max(1),
        premul: pixels,
    })
}

fn premul(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let a = u32::from(px[3]);
        px[0] = ((u32::from(px[0]) * a + 127) / 255) as u8;
        px[1] = ((u32::from(px[1]) * a + 127) / 255) as u8;
        px[2] = ((u32::from(px[2]) * a + 127) / 255) as u8;
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_svg(bytes: &[u8], max_dim: u32, svg_w: u32, svg_h: u32) -> Result<Decoded, String> {
    use resvg::tiny_skia;
    use resvg::usvg;

    let mut options = usvg::Options::default();
    // プロジェクト内の相対パスをファイルとして開かない。
    options.resources_dir = None;
    options.image_href_resolver = usvg::ImageHrefResolver {
        resolve_string: Box::new(|_, _| None),
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).map_err(|err| err.to_string())?;
    let natural = tree.size();
    let nw = natural.width();
    let nh = natural.height();
    if nw <= 0.0 || nh <= 0.0 {
        return Err("SVG の寸法が 0 です".to_string());
    }
    let limit = max_dim.max(1) as f32;
    let mut w = svg_w.max(1).min(max_dim.max(1));
    let mut h = svg_h.max(1).min(max_dim.max(1));
    if w as f32 > limit || h as f32 > limit {
        let scale = limit / (w.max(h) as f32);
        w = (w as f32 * scale).round().max(1.0) as u32;
        h = (h as f32 * scale).round().max(1.0) as u32;
    }
    let mut pixmap =
        tiny_skia::Pixmap::new(w, h).ok_or_else(|| format!("SVG 用の {w}x{h} を確保できません"))?;
    let sx = w as f32 / nw;
    let sy = h as f32 / nh;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    Ok(Decoded {
        width: w,
        height: h,
        premul: pixmap.take(),
    })
}

#[cfg(target_arch = "wasm32")]
fn decode_svg(_bytes: &[u8], _max_dim: u32, _svg_w: u32, _svg_h: u32) -> Result<Decoded, String> {
    Err("wasm では SVG をラスタライズしません".to_string())
}
