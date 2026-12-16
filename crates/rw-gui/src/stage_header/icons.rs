//! scratch-gui の SVG アイコンを読み込み、TurboWarp の `tw-recolor` と CSS の
//! `filter: grayscale(100%)` に相当する色変換をして描く。
//!
//! アセットは `assets/gui/` のマスター（scratch-gui の `#855cd6` = looks-secondary）を
//! そのまま埋め込み、アクセント色やグレーは描画時に SVG の色コードを書き換えて作る。

use egui::{Color32, Rect, Ui};

/// 使用するアイコン。パスは `assets/gui/` からの相対パス。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Code,
    Costumes,
    Sounds,
    SmallStage,
    LargeStage,
    FullStage,
    HideStage,
    Fullscreen,
    Unfullscreen,
    Settings,
    GreenFlag,
    StopAll,
    Turbo,
    Extensions,
}

impl Icon {
    fn name(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Costumes => "costumes",
            Self::Sounds => "sounds",
            Self::SmallStage => "small-stage",
            Self::LargeStage => "large-stage",
            Self::FullStage => "full-stage",
            Self::HideStage => "hide-stage",
            Self::Fullscreen => "fullscreen",
            Self::Unfullscreen => "unfullscreen",
            Self::Settings => "settings",
            Self::GreenFlag => "green-flag",
            Self::StopAll => "stop-all",
            Self::Turbo => "turbo",
            Self::Extensions => "extensions",
        }
    }

    fn bytes(self) -> &'static [u8] {
        macro_rules! asset {
            ($path:literal) => {
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/gui/",
                    $path
                ))
            };
        }
        match self {
            Self::Code => asset!("components/gui/icon--code.svg"),
            Self::Costumes => asset!("components/gui/icon--costumes.svg"),
            Self::Sounds => asset!("components/gui/icon--sounds.svg"),
            Self::SmallStage => asset!("components/stage-header/icon--small-stage.svg"),
            Self::LargeStage => asset!("components/stage-header/icon--large-stage.svg"),
            Self::FullStage => asset!("components/stage-header/icon--full-stage.svg"),
            Self::HideStage => include_bytes!("../../../rw-addons/assets/stage/hide-stage.svg"),
            Self::Fullscreen => asset!("components/stage-header/icon--fullscreen.svg"),
            Self::Unfullscreen => asset!("components/stage-header/icon--unfullscreen.svg"),
            Self::Settings => asset!("components/stage-header/icon--settings.svg"),
            Self::GreenFlag => asset!("components/green-flag/icon--green-flag.svg"),
            Self::StopAll => asset!("components/stop-all/icon--stop-all.svg"),
            Self::Turbo => asset!("components/turbo-mode/icon--turbo.svg"),
            Self::Extensions => asset!("components/gui/icon--extensions.svg"),
        }
    }
}

/// アイコンに適用する CSS フィルタ相当の処理。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// 元の色のまま（`filter: none`）
    None,
    /// scratch-gui の looks-secondary（`#855cd6`）だけをアクセント色に置き換える（tw-recolor）
    Accent,
    /// `tw-recolor` 後に Rec.709 `grayscale(100%)` を適用する（非選択タブ用 `gui.css:139`）。
    Gray,
    /// `tw-recolor` 後に `$filter-icon-gray`（Light: `grayscale(100%)` / Dark: `grayscale(100%) brightness(1.7)`）を適用する。
    IconGray { dark: bool },
}

fn hex_color(color: Color32) -> String {
    format!("{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

/// SVG 中の `#rrggbb` を `map` で置き換える。
fn map_hex_colors(svg: &str, mut map: impl FnMut(u8, u8, u8) -> Option<(u8, u8, u8)>) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(pos) = rest.find('#') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let hex = tail.get(1..7);
        let replaced = hex.and_then(|h| {
            if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let v = u32::from_str_radix(h, 16).ok()?;
            let (r, g, b) = ((v >> 16) as u8, (v >> 8) as u8, v as u8);
            let (nr, ng, nb) = map(r, g, b)?;
            Some(format!("#{nr:02x}{ng:02x}{nb:02x}"))
        });
        match replaced {
            Some(color) => {
                out.push_str(&color);
                rest = &tail[7..];
            }
            None => {
                out.push('#');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Default looks-secondary hex color replaced by `tw-recolor` (`#855cd6`).
// scratch-gui lib/themes/gui/light.js:28 (looks-secondary: hsla(260, 60%, 60%, 1) = #855CD6)
const RECOLOR_SOURCE_RGB: (u8, u8, u8) = (0x85, 0x5c, 0xd6);
/// Dark-mode brightness boost for `$filter-icon-gray` (`grayscale(100%) brightness(1.7)`).
// scratch-gui lib/themes/gui/dark.js:43
const DARK_ICON_GRAY_BRIGHTNESS: f32 = 1.7;

fn recolor_accent(r: u8, g: u8, b: u8, accent: Color32) -> Color32 {
    // scratch-gui lib/tw-recolor replaces looks-secondary (#855cd6) with the active accent.
    if (r, g, b) == RECOLOR_SOURCE_RGB {
        accent
    } else {
        Color32::from_rgb(r, g, b)
    }
}

fn transform(icon: Icon, filter: Filter, accent: Color32) -> String {
    let svg = core::str::from_utf8(icon.bytes()).unwrap_or_default();
    match filter {
        Filter::None => svg.to_owned(),
        Filter::Accent => map_hex_colors(svg, |r, g, b| {
            if (r, g, b) == RECOLOR_SOURCE_RGB {
                Some((accent.r(), accent.g(), accent.b()))
            } else {
                None
            }
        }),
        Filter::Gray => map_hex_colors(svg, |r, g, b| {
            let base = recolor_accent(r, g, b, accent);
            // scratch-gui components/gui/gui.css:139 (filter: grayscale(100%))
            let gray = rw_theme::Theme::css_grayscale(base);
            Some((gray.r(), gray.g(), gray.b()))
        }),
        Filter::IconGray { dark } => map_hex_colors(svg, |r, g, b| {
            let base = recolor_accent(r, g, b, accent);
            let gray = if dark {
                // scratch-gui lib/themes/gui/dark.js:43 (grayscale(100%) brightness(1.7))
                let [br, bg, bb, _] = base.to_srgba_unmultiplied();
                let l = (0.2126 * f32::from(br) + 0.7152 * f32::from(bg) + 0.0722 * f32::from(bb))
                    * DARK_ICON_GRAY_BRIGHTNESS;
                let v = l.round().clamp(0.0, 255.0) as u8;
                Color32::from_rgb(v, v, v)
            } else {
                // scratch-gui lib/themes/gui/light.js:85 (grayscale(100%))
                rw_theme::Theme::css_grayscale(base)
            };
            Some((gray.r(), gray.g(), gray.b()))
        }),
    }
}

/// アイコンをラスタライズする条件。SVG の `viewBox` に焼き込む。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Raster {
    /// テクスチャのデバイスピクセル数。
    w: u32,
    h: u32,
}

/// `rect` をデバイスピクセルの整数矩形へ丸め、そのサイズを返す。
///
/// 参照 TurboWarp は SVG を `<img>` として置き、SVG の `preserveAspectRatio`（既定の
/// `xMidYMid meet`）で viewBox を内容ボックスへ収める。egui の `Image::paint_at` は
/// 逆に「矩形いっぱいに引き伸ばす」(`maintain_aspect_ratio: false`) ので、収め方を
/// SVG 側の viewBox に焼き込んで等倍で描く。矩形は Chromium と同じくデバイス
/// ピクセル境界へ丸める（参照の `<img>` も 1px 単位にスナップして描かれる）。
// scratch-gui components/stage-header/stage-header.css:80-83 (.stage-button-icon は
// `width: 100%; height: 100%` の `<img>`)、components/toggle-buttons/toggle-buttons.css:26-30
// （`.button > img` も同様）。SVG 画像の内容ボックスへの配置は
// https://www.w3.org/TR/SVG/coords.html#PreserveAspectRatioAttribute
fn raster_target(ui: &Ui, rect: Rect) -> (Rect, Raster) {
    let ppp = ui.pixels_per_point();
    let x0 = (rect.min.x * ppp).round();
    let y0 = (rect.min.y * ppp).round();
    let w = ((rect.max.x * ppp).round() - x0).max(1.0);
    let h = ((rect.max.y * ppp).round() - y0).max(1.0);
    let target = Rect::from_min_size(
        egui::pos2(x0 / ppp, y0 / ppp),
        egui::vec2(w / ppp, h / ppp),
    );
    (
        target,
        Raster {
            w: w as u32,
            h: h as u32,
        },
    )
}

/// ルート要素の属性値を取り出す（`width="20px"` など）。
fn attr_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(index) = tag[from..].find(name) {
        let start = from + index;
        let boundary = tag[..start]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace());
        let rest = tag[start + name.len()..].trim_start();
        if boundary
            && let Some(rest) = rest.strip_prefix('=')
        {
            let rest = rest.trim_start();
            let quote = rest.chars().next()?;
            return if quote == '"' || quote == '\'' {
                let body = &rest[1..];
                Some(&body[..body.find(quote)?])
            } else {
                Some(rest.split_whitespace().next()?)
            };
        }
        from = start + name.len();
    }
    None
}

/// `viewBox` を `(min_x, min_y, width, height)` として読む。
fn view_box(tag: &str) -> Option<(f32, f32, f32, f32)> {
    let value = attr_value(tag, "viewBox")?;
    let mut parts = value.split(|c: char| c.is_whitespace() || c == ',');
    let min_x = parts.next()?.parse().ok()?;
    let min_y = parts.next()?.parse().ok()?;
    let width: f32 = parts.next()?.parse().ok()?;
    let height: f32 = parts.next()?.parse().ok()?;
    (width > 0.0 && height > 0.0).then_some((min_x, min_y, width, height))
}

/// `width="20px"` / `height="16"` のような長さ属性を px として読む。
fn length_attr(tag: &str, name: &str) -> Option<f32> {
    let value = attr_value(tag, name)?.trim_end_matches("px");
    let value: f32 = value.parse().ok()?;
    (value > 0.0).then_some(value)
}

/// ルート `<svg>` から `width` / `height` / `viewBox` / `preserveAspectRatio` を取り除く。
fn strip_layout_attrs(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    let bytes = tag.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            out.push_str(&tag[start..]);
            break;
        }
        if bytes[i] == b'/' {
            out.push_str(&tag[start..=i]);
            i += 1;
            continue;
        }
        let name_start = i;
        while i < bytes.len()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && !(bytes[i] as char).is_whitespace()
        {
            i += 1;
        }
        let name = tag[name_start..i].trim_end();
        if i >= bytes.len() || bytes[i] != b'=' {
            out.push_str(&tag[start..i]);
            continue;
        }
        i += 1;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            i = (i + 1).min(bytes.len());
        } else {
            while i < bytes.len() && !(bytes[i] as char).is_whitespace() {
                i += 1;
            }
        }
        let dropped = matches!(
            name,
            "width" | "height" | "viewBox" | "preserveAspectRatio"
        );
        if !dropped {
            out.push_str(&tag[start..i]);
        }
    }
    out
}

/// `preserveAspectRatio="xMidYMid meet"` 相当の配置を viewBox に焼き込む。
///
/// `width` / `height` をラスタライズ先のピクセル数に合わせるので、egui の SVG
/// ローダーは等倍で描画する（`Image::paint_at` の引き伸ばしは起きない）。
fn fitted_svg(svg: &str, raster: Raster) -> String {
    let Some(open) = svg.find("<svg") else {
        return svg.to_owned();
    };
    let Some(rel_end) = svg[open..].find('>') else {
        return svg.to_owned();
    };
    let tag_end = open + rel_end;
    let tag = &svg[open + 4..tag_end];
    let (w, h) = (raster.w as f32, raster.h as f32);
    let (min_x, min_y, vb_w, vb_h) =
        view_box(tag).or_else(|| {
            Some((
                0.0,
                0.0,
                length_attr(tag, "width")?,
                length_attr(tag, "height")?,
            ))
        })
        .unwrap_or((0.0, 0.0, w, h));
    // preserveAspectRatio の既定値は xMidYMid meet。
    let scale = (w / vb_w).min(h / vb_h);
    let offset_x = (w - vb_w * scale) / 2.0;
    let offset_y = (h - vb_h * scale) / 2.0;
    let attrs = strip_layout_attrs(tag);
    let (attrs, self_closing) = match attrs.trim_end().strip_suffix('/') {
        Some(rest) => (rest, true),
        None => (attrs.as_str(), false),
    };
    let mut out = String::with_capacity(svg.len() + 96);
    out.push_str(&svg[..open]);
    out.push_str("<svg");
    out.push_str(attrs.trim_end());
    out.push_str(&format!(
        " width=\"{w}\" height=\"{h}\" viewBox=\"{:.4} {:.4} {:.4} {:.4}\"",
        min_x - offset_x / scale,
        min_y - offset_y / scale,
        w / scale,
        h / scale
    ));
    out.push_str(if self_closing { "/>" } else { ">" });
    out.push_str(&svg[tag_end + 1..]);
    out
}

fn source(
    icon: Icon,
    filter: Filter,
    accent: Color32,
    raster: Raster,
) -> egui::ImageSource<'static> {
    let svg = fitted_svg(&transform(icon, filter, accent), raster);
    let mode = match filter {
        Filter::None => "none".to_owned(),
        Filter::Accent => hex_color(accent),
        Filter::Gray => format!("gray-{}", hex_color(accent)),
        Filter::IconGray { dark } => {
            format!(
                "icon-gray-{}-{}",
                hex_color(accent),
                if dark { "dark" } else { "light" }
            )
        }
    };
    egui::ImageSource::Bytes {
        uri: format!(
            "bytes://icon/{}-{mode}-{}x{}.svg",
            icon.name(),
            raster.w,
            raster.h
        )
        .into(),
        bytes: egui::load::Bytes::Shared(svg.into_bytes().into()),
    }
}

/// `rect` にアイコンを描く。
pub fn paint(ui: &Ui, icon: Icon, filter: Filter, accent: Color32, rect: Rect) {
    let (target, raster) = raster_target(ui, rect);
    egui::Image::new(source(icon, filter, accent, raster)).paint_at(ui, target);
}

/// `rect` にアイコンを左右反転して描く（`[dir="rtl"] ... { transform: scaleX(-1) }`）。
pub fn paint_flipped(ui: &Ui, icon: Icon, filter: Filter, accent: Color32, rect: Rect) {
    let (target, raster) = raster_target(ui, rect);
    paint_image_flipped(
        ui,
        egui::Image::new(source(icon, filter, accent, raster)),
        target,
        Color32::WHITE,
    );
}

/// 任意の `egui::Image` を左右反転して `rect` に描く。
pub fn paint_image_flipped(ui: &Ui, image: egui::Image<'_>, rect: Rect, tint: Color32) {
    if let Ok(egui::load::TexturePoll::Ready { texture }) = image.load_for_size(ui.ctx(), rect.size()) {
        let mut mesh = egui::epaint::Mesh::with_texture(texture.id);
        let tl = egui::epaint::Vertex {
            pos: rect.left_top(),
            uv: egui::pos2(1.0, 0.0),
            color: tint,
        };
        let tr = egui::epaint::Vertex {
            pos: rect.right_top(),
            uv: egui::pos2(0.0, 0.0),
            color: tint,
        };
        let br = egui::epaint::Vertex {
            pos: rect.right_bottom(),
            uv: egui::pos2(0.0, 1.0),
            color: tint,
        };
        let bl = egui::epaint::Vertex {
            pos: rect.left_bottom(),
            uv: egui::pos2(1.0, 1.0),
            color: tint,
        };
        mesh.vertices = vec![tl, tr, br, bl];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}

/// `rect` にアイコンを不透明度 `tint` で描く（CSS の `opacity` 相当）。
pub fn paint_tinted(
    ui: &Ui,
    icon: Icon,
    filter: Filter,
    accent: Color32,
    rect: Rect,
    tint: Color32,
) {
    let (target, raster) = raster_target(ui, rect);
    egui::Image::new(source(icon, filter, accent, raster))
        .tint(tint)
        .paint_at(ui, target);
}
