//! メニューバーのアイコンをブラウザ自身の SVG ラスタライザで描く。
//!
//! リファレンスの TurboWarp はメニューバーのアイコンをすべて `<img>` の SVG で描く
//! （scratch-gui components/menu-bar/menu-bar.jsx:501-512,570-575,725-730,738-743,
//! 893-897,913-917, settings-menu.jsx:38-39,51-52）。つまり Chromium がデバイス解像度で
//! Skia を使ってベクタをラスタライズしている。
//!
//! RustWarp の `egui::Image` 経路は同じ SVG バイト列を `resvg` + `tiny-skia` で
//! ラスタライズする（egui_extras-0.37.0/src/loaders/svg_loader.rs,
//! egui_extras-0.37.0/src/image.rs `load_svg_bytes_with_size`）。輪郭の
//! アンチエイリアス被覆が Skia と一致しないため、メニューバー全体で各アイコンの輪郭に
//! `>16/255` の差が残る（1280×720 のリファレンス撮影で Settings 24px, File 38px,
//! Edit 51px, Addons 20px, Advanced 42px, Community 29px, caret 4..8px。位置と
//! インク重心は一致している）。
//!
//! そこで `<img>` を Canvas2D に `drawImage` して Chromium にラスタライズさせ、
//! そのピクセルをテクスチャとして貼る。リファレンスの `<img>` と同じ Skia 経路に
//! なるので輪郭の被覆が一致する（同じ撮影で Settings 2px, Addons 3px, caret 0px まで
//! 低減することを確認済み）。
//!
//! ブラウザ経路が使えないとき（ネイティブ、画像の読み込み待ち、失敗）は `false` を
//! 返し、呼び出し側が従来の `egui::Image` にフォールバックする。

use egui::{Color32, Rect};

#[cfg(target_arch = "wasm32")]
use std::{cell::RefCell, collections::HashMap};

#[cfg(target_arch = "wasm32")]
use egui::emath::GuiRounding;
#[cfg(target_arch = "wasm32")]
use egui::{ColorImage, Context, TextureHandle, TextureOptions, cache::FramePublisher};
#[cfg(target_arch = "wasm32")]
use js_sys::{
    Array, Function, Reflect, Uint8ClampedArray,
    wasm_bindgen::{JsCast, JsValue},
};

/// 読み込み済みの `<img>`。`JsValue` は `Send + Sync` ではないので
/// `egui::Context::data` には置けない（`IdTypeMap` は `Send + Sync` を要求する）。
#[cfg(target_arch = "wasm32")]
thread_local! {
    static IMAGES: RefCell<HashMap<&'static str, JsValue>> = RefCell::new(HashMap::new());
}

/// ラスタライズ済みアイコンのテクスチャ。キーはアセットのパスと
/// デバイスピクセルサイズ（`egui_extras` と同じくサイズごとにキャッシュする）。
#[cfg(target_arch = "wasm32")]
type IconTiles = FramePublisher<egui::Id, TextureHandle>;

/// `rect` に `key` の SVG アイコンを描く。描けたら `true`。
///
/// `key` はアセットのパス（`assets/gui/` からの相対パス）で、キャッシュのキーに使う。
#[cfg(target_arch = "wasm32")]
pub(super) fn paint(
    ui: &egui::Ui,
    key: &'static str,
    svg: &'static [u8],
    rect: Rect,
    tint: Option<Color32>,
) -> bool {
    let ppp = ui.pixels_per_point();
    // リファレンスの `<img>` はレイアウト位置にそのまま描かれる。`egui::Image` の
    // 既存経路（egui-0.37.0/src/widgets/image.rs `paint_at`）と同じくデバイス
    // ピクセル境界に揃えてから、同じサイズでラスタライズする。
    let rect = rect.round_to_pixels(ppp);
    let size = [
        (rect.width() * ppp).round().max(1.0) as u32,
        (rect.height() * ppp).round().max(1.0) as u32,
    ];
    let Some(texture) = texture(ui.ctx(), key, svg, size) else {
        return false;
    };
    ui.painter().image(
        texture.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        tint.unwrap_or(Color32::WHITE),
    );
    true
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn paint(
    _ui: &egui::Ui,
    _key: &'static str,
    _svg: &'static [u8],
    _rect: Rect,
    _tint: Option<Color32>,
) -> bool {
    false
}

/// `rect` の SVG を `quarter_turns` × 90° 回転して描く（CSS `transform: rotate()` と同じ向き）。
///
/// リファレンスのサブメニュー矢印は `<img src=dropdown-caret.svg>` を CSS で回転させた
/// ものなので（scratch-gui components/menu-bar/settings-menu.css:42-48）、回転後の
/// ラスタライズも Chromium に任せる。`rect` は回転前の CSS レイアウトボックスで、
/// 描画は同じ中心の回転後バウンディングボックスに置かれる。
#[cfg(target_arch = "wasm32")]
pub(super) fn paint_rotated(
    ui: &egui::Ui,
    key: &'static str,
    svg: &'static [u8],
    rect: Rect,
    quarter_turns: i32,
    tint: Option<Color32>,
) -> bool {
    let ppp = ui.pixels_per_point();
    let size = [
        (rect.width() * ppp).round().max(1.0) as u32,
        (rect.height() * ppp).round().max(1.0) as u32,
    ];
    let Some(texture) = rotated_texture(ui.ctx(), key, svg, size, quarter_turns) else {
        return false;
    };
    let [width, height] = texture.size();
    let rotated = egui::vec2(width as f32 / ppp, height as f32 / ppp);
    // 合成レイヤーの位置はデバイス画素にスナップされる（回転後の視覚ボックスは
    // 中心 `rect.center()` のまま、左上だけが整数画素に丸まる）。
    let min = egui::pos2(
        ((rect.center().x - rotated.x * 0.5) * ppp).round() / ppp,
        ((rect.center().y - rotated.y * 0.5) * ppp).round() / ppp,
    );
    ui.painter().image(
        texture.id(),
        Rect::from_min_size(min, rotated),
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        tint.unwrap_or(Color32::WHITE),
    );
    true
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn paint_rotated(
    _ui: &egui::Ui,
    _key: &'static str,
    _svg: &'static [u8],
    _rect: Rect,
    _quarter_turns: i32,
    _tint: Option<Color32>,
) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn rotated_texture(
    ctx: &Context,
    key: &'static str,
    svg: &'static [u8],
    size: [u32; 2],
    quarter_turns: i32,
) -> Option<TextureHandle> {
    let turns = quarter_turns.rem_euclid(4) as u32;
    let id = egui::Id::new(("rw_menu_bar_icon_rot", key, size, turns));
    if let Some(handle) = ctx.memory_mut(|mem| mem.caches.cache::<IconTiles>().get(&id).cloned()) {
        return Some(handle);
    }
    let image = rasterize_rotated(ready_image(ctx, key, svg)?, svg, size, turns)?;
    let handle = ctx.load_texture("menu bar icon", image, TextureOptions::NEAREST);
    ctx.memory_mut(|mem| mem.caches.cache::<IconTiles>().set(id, handle.clone()));
    Some(handle)
}

#[cfg(target_arch = "wasm32")]
fn texture(
    ctx: &Context,
    key: &'static str,
    svg: &'static [u8],
    size: [u32; 2],
) -> Option<TextureHandle> {
    let id = egui::Id::new(("rw_menu_bar_icon", key, size));
    if let Some(handle) = ctx.memory_mut(|mem| mem.caches.cache::<IconTiles>().get(&id).cloned()) {
        return Some(handle);
    }
    let image = rasterize(ready_image(ctx, key, svg)?, svg, size)?;
    let handle = ctx.load_texture("menu bar icon", image, TextureOptions::NEAREST);
    ctx.memory_mut(|mem| mem.caches.cache::<IconTiles>().set(id, handle.clone()));
    Some(handle)
}

/// 読み込みが終わっていれば `<img>` を返す。初回は読み込みを開始するだけ。
#[cfg(target_arch = "wasm32")]
fn ready_image(ctx: &Context, key: &'static str, svg: &'static [u8]) -> Option<JsValue> {
    let img = IMAGES.with(|images| {
        let mut images = images.borrow_mut();
        images
            .entry(key)
            .or_insert_with(|| start_load(ctx, svg))
            .clone()
    });
    let complete = get(&img, "complete")?.as_bool().unwrap_or(false);
    let natural_width = get(&img, "naturalWidth")?.as_f64().unwrap_or(0.0);
    if complete && natural_width > 0.0 {
        return Some(img);
    }
    None
}

/// SVG を data URL にして `<img>` の読み込みを開始する。
#[cfg(target_arch = "wasm32")]
fn start_load(ctx: &Context, svg: &'static [u8]) -> JsValue {
    let Some(text) = std::str::from_utf8(svg).ok() else {
        return JsValue::UNDEFINED;
    };
    let encoded = String::from(js_sys::encode_uri_component(text));
    let Some(document) = get(&js_sys::global(), "document") else {
        return JsValue::UNDEFINED;
    };
    let Some(img) = call(&document, "createElement", [JsValue::from_str("img")]) else {
        return JsValue::UNDEFINED;
    };
    let url = format!("data:image/svg+xml;charset=utf-8,{encoded}");
    let _ = set(&img, "src", JsValue::from_str(&url));
    if let Some(decoded) =
        call(&img, "decode", []).and_then(|value| value.dyn_into::<js_sys::Promise>().ok())
    {
        let ctx = ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if wasm_bindgen_futures::JsFuture::from(decoded).await.is_ok() {
                ctx.request_repaint();
            }
        });
    }
    img
}

/// `<img>` を natural サイズでラスタライズし、`quarter_turns` × 90° 回転したビットマップを返す。
///
/// CSS の 90° 単位の回転は合成時にラスタを画素単位で並べ替えるだけ（再ラスタライズも
/// バイリニア補間もしない）なので、canvas の `rotate()` ではなく画素の置換で再現する。
/// 例: `dropdown-caret.svg` の平らな底辺（元画像の上端）が 5×8 の左端の列になる。
#[cfg(target_arch = "wasm32")]
fn rasterize_rotated(
    img: JsValue,
    svg: &[u8],
    size: [u32; 2],
    quarter_turns: u32,
) -> Option<ColorImage> {
    let image = rasterize(img, svg, size)?;
    let turns = quarter_turns % 4;
    if turns == 0 {
        return Some(image);
    }
    let [w, h] = image.size;
    let (width, height) = if turns % 2 == 0 { (w, h) } else { (h, w) };
    let mut pixels = vec![Color32::TRANSPARENT; width * height];
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = match turns {
                // +90deg（CSS `rotate(90deg)`）: 元の上端が右端の列になる。
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                // -90deg（CSS `rotate(-90deg)`）: 元の上端が左端の列になる。
                _ => (y, w - 1 - x),
            };
            pixels[dy * width + dx] = image.pixels[y * w + x];
        }
    }
    Some(ColorImage::new([width, height], pixels))
}

/// Chromium の `<img>` が SVG を内容ボックスへ収める矩形（`xMidYMid meet`）を返す。
///
/// CSS の `replace` 要素は `preserveAspectRatio` の既定 `xMidYMid meet` で内容を収める。
/// SVG の縦横比は `viewBox` が決めるので（無ければ `width` / `height` 属性）、それと
/// 内容ボックスの比から等倍率 `min(枠/内容)` と中央寄せの余白を求める。縦横比が枠と
/// 違うアイコン（`icon--edit.svg` は viewBox 21×20 を 20×20 のボックスへ、
/// `tw-open-link.svg` は 32×33 を 20×20 へ）だけが片側に余白を持ち、正方形の
/// アイコンは従来どおり内容ボックス全体へ描かれる。
///
/// `naturalWidth` は SVG に `width` / `height` が無いとブラウザ既定の箱を返すため
/// 使わない（`tw-advanced.svg` は `viewBox` だけを持つ）。
#[cfg(any(target_arch = "wasm32", test))]
fn fit_meet(svg: &[u8], width: f64, height: f64) -> (f64, f64, f64, f64) {
    let Some((content_w, content_h)) = intrinsic_size(svg) else {
        return (0.0, 0.0, width, height);
    };
    let (content_w, content_h) = (f64::from(content_w), f64::from(content_h));
    let scale = (width / content_w).min(height / content_h);
    let drawn_width = content_w * scale;
    let drawn_height = content_h * scale;
    (
        (width - drawn_width) / 2.0,
        (height - drawn_height) / 2.0,
        drawn_width,
        drawn_height,
    )
}

/// SVG ルート要素の縦横比の元になる寸法（`viewBox`、無ければ `width` / `height`）。
#[cfg(any(target_arch = "wasm32", test))]
fn intrinsic_size(svg: &[u8]) -> Option<(f32, f32)> {
    let text = std::str::from_utf8(svg).ok()?;
    let open = text.find("<svg")?;
    let end = open + text[open..].find('>')?;
    let tag = &text[open..end];
    if let Some(view_box) = attr_value(tag, "viewBox") {
        let mut parts = view_box
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|part| !part.is_empty());
        parts.next()?;
        parts.next()?;
        let w: f32 = parts.next()?.parse().ok()?;
        let h: f32 = parts.next()?.parse().ok()?;
        if w > 0.0 && h > 0.0 {
            return Some((w, h));
        }
    }
    let w = attr_value(tag, "width").and_then(px)?;
    let h = attr_value(tag, "height").and_then(px)?;
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// `"20"` / `"20px"` を px として読む（`%` や `em` は対象外）。
#[cfg(any(target_arch = "wasm32", test))]
fn px(value: &str) -> Option<f32> {
    value.trim().trim_end_matches("px").parse().ok()
}

/// `<svg ...>` 開始タグから属性値を取り出す。
#[cfg(any(target_arch = "wasm32", test))]
fn attr_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(index) = tag[from..].find(name) {
        let start = from + index;
        let boundary = tag[..start]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace());
        let rest = tag[start + name.len()..].trim_start();
        if boundary && let Some(rest) = rest.strip_prefix('=') {
            let rest = rest.trim_start();
            let quote = rest.chars().next()?;
            if quote == '"' || quote == '\'' {
                let body = &rest[1..];
                return Some(&body[..body.find(quote)?]);
            }
        }
        from = start + name.len();
    }
    None
}

#[cfg(target_arch = "wasm32")]
fn rasterize(img: JsValue, svg: &[u8], size: [u32; 2]) -> Option<ColorImage> {
    let width = f64::from(size[0]);
    let height = f64::from(size[1]);
    let document = get(&js_sys::global(), "document")?;
    let canvas = call(&document, "createElement", [JsValue::from_str("canvas")])?;
    set(&canvas, "width", JsValue::from_f64(width))?;
    set(&canvas, "height", JsValue::from_f64(height))?;
    let options = js_sys::Object::new();
    set(&options, "willReadFrequently", JsValue::TRUE)?;
    let context = call(
        &canvas,
        "getContext",
        [JsValue::from_str("2d"), options.into()],
    )?;
    // Chromium の `<img>` は SVG を `preserveAspectRatio`（既定の `xMidYMid meet`）で
    // 内容ボックスへ収める。`drawImage` に内容ボックス全体を渡すと縦横独立に
    // 引き伸ばされ、`icon--edit.svg`（viewBox 21×20 を 20×20 のボックスへ）だけが
    // 横に潰れる。等倍で収まる矩形を求めて、その中へ描く。
    let (dx, dy, dw, dh) = fit_meet(svg, width, height);
    call(
        &context,
        "drawImage",
        [
            img,
            JsValue::from_f64(dx),
            JsValue::from_f64(dy),
            JsValue::from_f64(dw),
            JsValue::from_f64(dh),
        ],
    )?;
    let data = call(
        &context,
        "getImageData",
        [
            JsValue::from_f64(0.0),
            JsValue::from_f64(0.0),
            JsValue::from_f64(width),
            JsValue::from_f64(height),
        ],
    )?;
    let pixels = get(&data, "data")?.dyn_into::<Uint8ClampedArray>().ok()?;
    let pixels = pixels.to_vec();
    if pixels.len() != size[0] as usize * size[1] as usize * 4 {
        return None;
    }
    Some(ColorImage::from_rgba_unmultiplied(
        [size[0] as usize, size[1] as usize],
        &pixels,
    ))
}

#[cfg(target_arch = "wasm32")]
fn get(target: &JsValue, name: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(name)).ok()
}

#[cfg(target_arch = "wasm32")]
fn call(target: &JsValue, name: &str, args: impl IntoIterator<Item = JsValue>) -> Option<JsValue> {
    let method: Function = get(target, name)?.dyn_into().ok()?;
    method.apply(target, &Array::from_iter(args)).ok()
}

#[cfg(target_arch = "wasm32")]
fn set(target: &JsValue, name: &str, value: impl Into<JsValue>) -> Option<()> {
    Reflect::set(target, &JsValue::from_str(name), &value.into())
        .ok()?
        .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `icon--edit.svg` は viewBox `0 0 21 20`。20×20 の `<img>` は `xMidYMid meet` で
    /// 幅 20・高さ 19.05 に等倍され、上下へ 0.476px ずつ余白が付く。以前は `drawImage` が
    /// 内容ボックス全体へ引き伸ばし、鉛筆だけが縦に 20/19.05 = 21/20 伸びていた。
    #[test]
    fn edit_icon_is_letterboxed_instead_of_stretched() {
        let svg = include_bytes!("../../../../assets/gui/components/menu-bar/icon--edit.svg");
        let (dx, dy, dw, dh) = fit_meet(svg, 20.0, 20.0);
        assert!(dx.abs() < 1e-6, "dx = {dx}");
        assert!((dw - 20.0).abs() < 1e-6, "dw = {dw}");
        assert!((dh - 20.0 * 20.0 / 21.0).abs() < 1e-6, "dh = {dh}");
        assert!((dy - (20.0 - dh) / 2.0).abs() < 1e-6, "dy = {dy}");
    }

    /// 正方形のアイコンは余白も歪みも付かない。
    #[test]
    fn square_icons_fill_their_box() {
        let svg = include_bytes!("../../../../assets/gui/components/menu-bar/icon--file.svg");
        assert_eq!(fit_meet(svg, 20.0, 20.0), (0.0, 0.0, 20.0, 20.0));
    }

    /// `tw-advanced.svg` は `viewBox` だけで `width` / `height` を持たない。
    #[test]
    fn icons_with_only_a_view_box_are_square() {
        let svg = include_bytes!("../../../../assets/gui/components/menu-bar/tw-advanced.svg");
        assert_eq!(intrinsic_size(svg), Some((1024.0, 1024.0)));
    }

    /// 高さ優先で収まるアイコン（`tw-open-link.svg` は 32×33）は上下ではなく左右が詰まる。
    #[test]
    fn tall_icons_are_fitted_by_height() {
        let svg = br#"<svg width="32" height="33" viewBox="0 0 32 33"></svg>"#;
        let (dx, dy, dw, dh) = fit_meet(svg, 20.0, 20.0);
        assert!((dh - 20.0).abs() < 1e-6, "dh = {dh}");
        assert!((dw - 20.0 * 32.0 / 33.0).abs() < 1e-6, "dw = {dw}");
        assert!(dx > 0.0 && dy.abs() < 1e-6);
    }
}
