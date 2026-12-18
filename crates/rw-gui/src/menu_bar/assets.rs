//! メニューバーとドロップダウンで使うアイコン。
//! 画像は `assets/gui/` のスクラッチ GUI 由来の SVG をそのまま使う。

use egui::{Color32, Rect, Ui};

use rw_theme::Accent;

use super::BlockTheme;

/// メニューの行に置くアイコン。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Icon {
    None,
    /// メニューバー左上の各メニュー（設定・ファイル・編集など）。
    Settings,
    Compiler,
    File,
    Edit,
    Addons,
    Advanced,
    DropdownCaret,
    Community,
    /// 設定メニューの言語（地球儀）。
    Language,
    Sun,
    Moon,
    /// ブロックの配色（丸いアイコン）。
    Blocks(BlockTheme),
    /// 「Addon Settings でカスタマイズ」の鉛筆アイコン。
    BlocksCustom,
    /// アクセントカラー（白いリング付きの丸）。
    Accent(Accent),
    Check,
    OpenLink,
}

/// `assets/gui/` のアセットを `($path, bytes)` で返す。
///
/// `rw_theme::gui_asset!`（rw-theme/src/lib.rs:88-99）と同じファイルを読む。
macro_rules! icon_svg {
    ($path:literal) => {{
        let bytes: &'static [u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/gui/",
            $path
        ));
        ($path, bytes)
    }};
}

impl Icon {
    /// `rect` いっぱいにアイコンを描く。`tint` は無効状態の半透明表示に使う。
    pub(crate) fn paint(self, ui: &Ui, rect: Rect, tint: Option<Color32>) {
        match self {
            Icon::None => {}
            Icon::Accent(accent) => paint_accent(ui, rect, accent, tint),
            _ => {
                // メニューバーのアイコンはリファレンスでは `<img>` の SVG
                // （scratch-gui components/menu-bar/menu-bar.jsx:501-512,570-575,
                // 725-730,738-743,893-897,913-917）。ブラウザにラスタライズさせると
                // Skia の被覆がそのまま出るので、まずそちらを試す。
                if let Some((key, svg)) = self.svg()
                    && super::browser_icon::paint(ui, key, svg, rect, tint)
                {
                    return;
                }
                if let Some(mut image) = self.image() {
                    if let Some(tint) = tint {
                        image = image.tint(tint);
                    }
                    image.paint_at(ui, rect);
                }
            }
        }
    }

    /// ブラウザ側でラスタライズするアイコンの SVG バイト列（パスと中身）。
    ///
    /// リファレンスはドロップダウンのアイコンも `<img>` の SVG で描く
    /// （scratch-gui components/menu-bar/language-menu.jsx:71-75,102-109,
    /// tw-theme-gui.jsx:25-30, tw-theme-blocks.jsx:51-57,66-82,
    /// tw-theme-accent.jsx:66-78）。`resvg` の被覆は Skia と一致しないため、
    /// メニューバーと同じブラウザ経路を通す。
    fn svg(self) -> Option<(&'static str, &'static [u8])> {
        Some(match self {
            Icon::Compiler => icon_svg!("components/menu-bar/tw-error.svg"),
            Icon::Settings => icon_svg!("components/menu-bar/icon--settings.svg"),
            Icon::File => icon_svg!("components/menu-bar/icon--file.svg"),
            Icon::Edit => icon_svg!("components/menu-bar/icon--edit.svg"),
            Icon::Addons => icon_svg!("components/menu-bar/addons.svg"),
            Icon::Advanced => icon_svg!("components/menu-bar/tw-advanced.svg"),
            Icon::DropdownCaret => icon_svg!("components/menu-bar/dropdown-caret.svg"),
            Icon::Community => icon_svg!("components/menu-bar/icon--see-community.svg"),
            Icon::Language => icon_svg!("components/language-selector/language-icon.svg"),
            Icon::Sun => icon_svg!("components/menu-bar/tw-sun.svg"),
            Icon::Moon => icon_svg!("components/menu-bar/tw-moon.svg"),
            Icon::Blocks(BlockTheme::Three | BlockTheme::Custom) => {
                icon_svg!("components/menu-bar/tw-blocks-three.svg")
            }
            Icon::Blocks(BlockTheme::HighContrast) => {
                icon_svg!("components/menu-bar/tw-blocks-high-contrast.svg")
            }
            Icon::Blocks(BlockTheme::Dark) => icon_svg!("components/menu-bar/tw-blocks-dark.svg"),
            Icon::BlocksCustom => icon_svg!("components/menu-bar/tw-blocks-custom.svg"),
            Icon::Check => icon_svg!("components/menu-bar/check.svg"),
            Icon::OpenLink => icon_svg!("components/menu-bar/tw-open-link.svg"),
            Icon::None | Icon::Accent(_) => return None,
        })
    }

    fn image(self) -> Option<egui::Image<'static>> {
        use egui::Image;
        use rw_theme::gui_asset;
        Some(match self {
            Icon::None | Icon::Accent(_) => return None,
            Icon::Compiler => Image::new(gui_asset!("components/menu-bar/tw-error.svg")),
            Icon::Settings => Image::new(gui_asset!("components/menu-bar/icon--settings.svg")),
            Icon::File => Image::new(gui_asset!("components/menu-bar/icon--file.svg")),
            Icon::Edit => Image::new(gui_asset!("components/menu-bar/icon--edit.svg")),
            Icon::Addons => Image::new(gui_asset!("components/menu-bar/addons.svg")),
            Icon::Advanced => Image::new(gui_asset!("components/menu-bar/tw-advanced.svg")),
            Icon::DropdownCaret => Image::new(gui_asset!("components/menu-bar/dropdown-caret.svg")),
            Icon::Community => {
                Image::new(gui_asset!("components/menu-bar/icon--see-community.svg"))
            }
            Icon::Language => {
                Image::new(gui_asset!("components/language-selector/language-icon.svg"))
            }
            Icon::Sun => Image::new(gui_asset!("components/menu-bar/tw-sun.svg")),
            Icon::Moon => Image::new(gui_asset!("components/menu-bar/tw-moon.svg")),
            Icon::Blocks(BlockTheme::Three | BlockTheme::Custom) => {
                Image::new(gui_asset!("components/menu-bar/tw-blocks-three.svg"))
            }
            Icon::Blocks(BlockTheme::HighContrast) => Image::new(gui_asset!(
                "components/menu-bar/tw-blocks-high-contrast.svg"
            )),
            Icon::Blocks(BlockTheme::Dark) => {
                Image::new(gui_asset!("components/menu-bar/tw-blocks-dark.svg"))
            }
            Icon::BlocksCustom => {
                Image::new(gui_asset!("components/menu-bar/tw-blocks-custom.svg"))
            }
            Icon::Check => Image::new(gui_asset!("components/menu-bar/check.svg")),
            Icon::OpenLink => Image::new(gui_asset!("components/menu-bar/tw-open-link.svg")),
        })
    }
}

/// Paint the swatch from scratch-gui components/menu-bar/settings-menu.css:71-79.
fn paint_accent(ui: &Ui, rect: Rect, accent: Accent, tint: Option<Color32>) {
    // settings-menu.css:74,78: 3px border and scale(90%) around the center.
    let outer = Rect::from_center_size(rect.center(), rect.size() * 0.9);
    if accent == Accent::Rainbow {
        // tw-theme-accent.jsx:44-52 applies the round border to the rainbow image.
        // The derived SVG includes the border and clips the stripes to its inner edge.
        let (key, svg) = icon_svg!("components/menu-bar/tw-accent-rainbow-swatch.svg");
        if !super::browser_icon::paint(ui, key, svg, outer, tint) {
            egui::Image::new(rw_theme::gui_asset!("components/menu-bar/tw-accent-rainbow-swatch.svg"))
                .tint(tint.unwrap_or(Color32::WHITE))
                .paint_at(ui, outer);
        }
        return;
    }

    let radius = outer.width() / 2.0;
    let alpha = tint.map_or(255, |t| t.a());
    // scratch-gui lib/themes/gui/light.js:60 ($menu-bar-foreground).
    let white = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
    let color = accent_color(accent);
    let color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
    ui.painter().circle_filled(outer.center(), radius, white);
    ui.painter()
        .circle_filled(outer.center(), radius - 3.0 * 0.9, color);
}

/// `lib/themes/accent/*.js` の `looks-secondary`。
pub(crate) fn accent_color(accent: Accent) -> Color32 {
    match accent {
        Accent::Red => Color32::from_rgb(0xff, 0x4c, 0x4c),
        Accent::Purple => Color32::from_rgb(0x85, 0x5c, 0xd6),
        Accent::Blue => Color32::from_rgb(0x4d, 0x97, 0xff),
        Accent::Rainbow => Color32::from_rgb(0xff, 0x4c, 0x4c),
    }
}

/// サブメニューの矢印。LTR は右向き、RTL は左向き（`[dir="rtl"] .expand-caret { transform: rotate(90deg) }`）。
///
/// リファレンスは `dropdown-caret.svg`（natural 8×5, scratch-gui
/// components/menu-bar/settings-menu.css:42-48 の `.expand-caret`）を回転させた `<img>`
/// なので、同じ SVG を同じ角度でブラウザにラスタライズさせる。ブラウザ経路が使えない
/// ときだけ、同じ外形（幅 5・高さ 8・中心 `center`）の三角形で代替する。
pub(crate) fn paint_submenu_caret(
    ui: &egui::Ui,
    center: egui::Pos2,
    color: Color32,
    rtl: bool,
) {
    // `.expand-caret` の `<img>` は 8×5 のレイアウトボックスを持ち、回転しても
    // transform-origin は中心（既定値 `50% 50%`）なので視覚的な中心は変わらない。
    let rect = Rect::from_center_size(center, egui::vec2(8.0, 5.0));
    let (key, svg) = icon_svg!("components/menu-bar/dropdown-caret.svg");
    let turns = if rtl { 1 } else { -1 };
    if super::browser_icon::paint_rotated(ui, key, svg, rect, turns, Some(color)) {
        return;
    }
    let half_w = 2.5;
    let half_h = 4.0;
    let pts = if rtl {
        vec![
            egui::pos2(center.x + half_w, center.y - half_h),
            egui::pos2(center.x + half_w, center.y + half_h),
            egui::pos2(center.x - half_w, center.y),
        ]
    } else {
        vec![
            egui::pos2(center.x - half_w, center.y - half_h),
            egui::pos2(center.x - half_w, center.y + half_h),
            egui::pos2(center.x + half_w, center.y),
        ]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        pts,
        color,
        egui::Stroke::NONE,
    ));
}
