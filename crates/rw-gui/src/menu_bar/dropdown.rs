//! メニューバーのドロップダウン。`reference/scratch-gui/src/components/menu/menu.css` と
//! `components/menu-bar/menu-bar.css` の数値をそのまま使う。
//!
//! すべて自前の矩形で描画する（egui のメニューウィジェットは使わない）。

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::assets::{self, Icon};
use super::label_text;
use super::{Action, SubMenuId};
use crate::target_pane::widgets::erf;
use rw_theme::{
    Theme,
    text::{self, TextStyle},
};

/// `.menu { min-width: 186px }`.
// scratch-gui components/menu/menu.css:10,52
const MIN_WIDTH: f32 = 186.0;
/// `.menu-item { line-height: 34px }`.
// scratch-gui components/menu/menu.css:25
const ITEM_HEIGHT: f32 = 34.0;
/// `.menu-item { padding: 0 10px }`.
// scratch-gui components/menu/menu.css:27
const ITEM_PAD_X: f32 = 10.0;
/// `.menu { border: 1px solid $ui-black-transparent }`.
// scratch-gui components/menu/menu.css:5,45
pub(crate) const BORDER: f32 = 1.0;
/// `.menu { border-radius: 0 0 8px 8px }`, `.submenu > .menu { border-radius: 8px }`.
// scratch-gui components/menu/menu.css:6,55,71
const RADIUS: u8 = 8;
/// `.menu { box-shadow: 0 8px 8px 0 $shadow }`.
// scratch-gui components/menu/menu.css:12
const SHADOW_OFFSET: Vec2 = Vec2::new(0.0, 8.0);
const SHADOW_BLUR: f32 = 8.0;
/// `.menu-item { font-size: .75rem; font-weight: bold }`.
// scratch-gui components/menu/menu.css:28,30
const MENU_FONT_SIZE: f32 = 0.75 * rw_theme::REM;
/// `.icon { width: 1.5rem }` = 24px.
// scratch-gui components/menu-bar/settings-menu.css:4
const SETTINGS_ICON_SIZE: f32 = 1.5 * rw_theme::REM;
/// `.option { gap: .5rem }` = 8px.
// scratch-gui components/menu-bar/settings-menu.css:14
const OPTION_GAP: f32 = 0.5 * rw_theme::REM;
/// `.check { margin: 0 .25rem 0 0 }` = 4px.
// scratch-gui components/menu-bar/settings-menu.css:18,23
const CHECK_MARGIN: f32 = 0.25 * rw_theme::REM;
/// `.language-menu-item { padding-right/left: 1rem }` = 16px.
// scratch-gui components/menu-bar/settings-menu.css:53,57
const LANGUAGE_EXTRA_PAD: f32 = rw_theme::REM;
/// `.disabled { opacity: 0.5 }` -> round(0.5 * 255) = 128.
// scratch-gui components/menu-bar/settings-menu.css:82, components/menu-bar/menu-bar.css:190
const DISABLED_ALPHA: u8 = 128;
/// `.submenu > .menu::-webkit-scrollbar { width: 12px }` and thumb `border: 3px`.
// scratch-gui components/menu/menu.css:85,95
const SCROLLBAR_WIDTH: f32 = 12.0;
const SCROLLBAR_THUMB_INSET: f32 = 3.0;

/// メニュー項目のフォントサイズ `.75rem` = 12px, bold.
// scratch-gui components/menu/menu.css:28,30
pub(crate) fn menu_font() -> TextStyle {
    TextStyle::gui(MENU_FONT_SIZE).bold()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MenuStyle {
    /// テキストだけのメニュー（File / Edit）。
    Plain,
    /// 設定メニュー（アイコン + ラベル + サブメニュー矢印）。
    Settings,
    /// 言語一覧（チェック + 言語名）。右パディングが 16px。
    Language,
    /// テーマ一覧（チェック + アイコン + ラベル）。
    Themed,
}

/// メニュー 1 行分。
pub(crate) struct Entry {
    pub label: String,
    pub action: Option<Action>,
    pub icon: Icon,
    pub checked: bool,
    pub disabled: bool,
    /// MenuSection の先頭なら上に 1px の区切り線を引く。
    pub section: bool,
    pub submenu: Option<Vec<Entry>>,
    pub sub_id: Option<SubMenuId>,
    /// "Customize in Addon Settings" の外部リンクアイコン。
    pub open_link: bool,
}

impl Entry {
    pub fn item(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: None,
            icon: Icon::None,
            checked: false,
            disabled: false,
            section: false,
            submenu: None,
            sub_id: None,
            open_link: false,
        }
    }

    pub fn action(label: impl Into<String>, action: Action) -> Self {
        Self {
            action: Some(action),
            ..Self::item(label)
        }
    }

    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    pub fn section(mut self) -> Self {
        self.section = true;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn submenu(mut self, id: SubMenuId, entries: Vec<Entry>) -> Self {
        self.sub_id = Some(id);
        self.submenu = Some(entries);
        self
    }
}

pub(crate) struct MenuLayout {
    pub rect: Rect,
    pub inner: Rect,
    /// 各区切り線を含めた行の矩形（スクロール前）。
    pub item_rects: Vec<Rect>,
    pub scrollable: bool,
    pub max_scroll: f32,
}

fn text_width(ctx: &egui::Context, text: &str) -> f32 {
    text::measure(ctx, text, menu_font()).x
}

fn content_width(ctx: &egui::Context, entry: &Entry, style: MenuStyle) -> f32 {
    let text = text_width(ctx, &entry.label);
    match style {
        MenuStyle::Plain => ITEM_PAD_X * 2.0 + text,
        MenuStyle::Settings => {
            ITEM_PAD_X * 2.0
                + SETTINGS_ICON_SIZE
                + OPTION_GAP
                + text
                + if entry.submenu.is_some() {
                    OPTION_GAP + 8.0
                } else {
                    0.0
                }
        }
        MenuStyle::Language => ITEM_PAD_X + 15.0 + CHECK_MARGIN + text + LANGUAGE_EXTRA_PAD,
        MenuStyle::Themed => {
            ITEM_PAD_X * 2.0
                + 15.0
                + CHECK_MARGIN
                + OPTION_GAP
                + SETTINGS_ICON_SIZE
                + OPTION_GAP
                + text
                + if entry.open_link {
                    OPTION_GAP + OPTION_GAP + 20.0
                } else {
                    0.0
                }
        }
    }
}

/// メニューの寸法を決める。`max_height` は枠の内側の高さ上限（言語メニューのみ）。
/// `align_right` が true のときは `pos.x` をメニュー右端として配置する（RTL 用）。
pub(crate) fn layout_aligned(
    ctx: &egui::Context,
    pos: Pos2,
    entries: &[Entry],
    style: MenuStyle,
    max_height: Option<f32>,
    align_right: bool,
) -> MenuLayout {
    let mut width = MIN_WIDTH;
    let mut height = 0.0;
    for entry in entries {
        width = width.max(content_width(ctx, entry, style));
        height += ITEM_HEIGHT + if entry.section { 1.0 } else { 0.0 };
    }
    let width = width + BORDER * 2.0;
    let inner_height = max_height.map_or(height, |max| height.min(max));
    let origin = if align_right {
        Pos2::new(pos.x - width, pos.y)
    } else {
        pos
    };
    let rect = Rect::from_min_size(origin, Vec2::new(width, inner_height + BORDER * 2.0));
    let inner = rect.shrink(BORDER);

    let mut item_rects = Vec::with_capacity(entries.len());
    let mut y = inner.top();
    for entry in entries {
        if entry.section {
            y += 1.0;
        }
        item_rects.push(Rect::from_min_size(
            Pos2::new(inner.left(), y),
            Vec2::new(inner.width(), ITEM_HEIGHT),
        ));
        y += ITEM_HEIGHT;
    }

    let scrollable = inner_height < height;
    MenuLayout {
        rect,
        inner,
        item_rects,
        scrollable,
        max_scroll: (height - inner_height).max(0.0),
    }
}

pub(crate) struct MenuInteraction {
    pub clicked_item: Option<usize>,
    pub clicked_sub: Option<usize>,
}

/// Paint `box-shadow: 0 8px 8px 0 $shadow` (menu.css:12) the way Chromium composites it.
///
/// The element's own opaque `$menu-bar-background` (menu.css:8) covers the blur, so only the part
/// outside the border box is visible. CSS Gaussian blurring uses a standard deviation of half the
/// blur radius (CSS Backgrounds 3 §7.1: the radius is "twice the standard deviation"), so a pixel
/// at signed distance `t` from the shadow's own rect (the border box shifted by the offset,
/// inflated by the spread, which is 0 here) has composite alpha `A * Phi(-t / sigma)`.
///
/// Same model as `target_pane::widgets::paint_box_shadow_outside`, extended to an offset: rings are
/// drawn both outside the shadow rect (`t = +(k - 0.5)`, the visible feather) and inside it
/// (`t = -(k - 0.5)`, visible only in the 8px band the offset leaves below the menu, where the
/// reference paints 218 over white = `0.15 * Phi(7.5 / 4)`). Rings go outermost first so nearer
/// rings composite over the farther ones' feathering.
fn paint_shadow(painter: &egui::Painter, border_box: Rect, corner: CornerRadius, color: Color32) {
    let shape = border_box.translate(SHADOW_OFFSET);
    let sigma = SHADOW_BLUR / 2.0;
    let alpha = f32::from(color.a()) / 255.0;
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    // Three sigma is where the falloff rounds to zero; the offset only moves the shape.
    let bands = (SHADOW_BLUR * 1.5).ceil() as usize + 1;
    let radius = |delta: f32| {
        let scaled = |value: u8| (f32::from(value) + delta).round().clamp(0.0, 255.0) as u8;
        CornerRadius {
            nw: scaled(corner.nw),
            ne: scaled(corner.ne),
            sw: scaled(corner.sw),
            se: scaled(corner.se),
        }
    };
    let alpha_at = |distance: f32| {
        (alpha * 0.5 * (1.0 - erf(distance / (sigma * std::f32::consts::SQRT_2))) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    for k in (1..=bands).rev() {
        let centre = k as f32 - 0.5;
        // Outside the shadow rect: `Phi(-t / sigma)` with `t = centre`.
        let out = alpha_at(centre);
        if out > 0 {
            painter.rect_stroke(
                shape.expand(k as f32),
                radius(k as f32),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(r, g, b, out)),
                StrokeKind::Inside,
            );
        }
        // Inside the shadow rect: the same curve mirrored around the edge.
        //
        // `StrokeKind::Inside` already places the 1px stroke immediately inside the rect it
        // is given, so `shrink(k - 1)` covers the band `k - 1 .. k` from the shadow's border
        // box. Shrinking by `k` would push every band one pixel outward: the innermost row
        // (distance 0..1) stayed unpainted and the rest were one step too dark, which showed
        // up as the bright 1px line `menu bottom + 8` in the reference diff
        // (`tools/pixeldiff/reference/menu-settings/reference.png` y=193 is rgb(234) while the
        // unpainted row was rgb(255)).
        let inside = alpha_at(-centre);
        let inner = k as f32 - 1.0;
        if inside > 0 && shape.width() > 2.0 * inner && shape.height() > 2.0 * inner {
            painter.rect_stroke(
                shape.shrink(inner),
                radius(-inner),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(r, g, b, inside)),
                StrokeKind::Inside,
            );
        }
    }
}

/// メニューを描画して入力を返す。`scroll` はスクロール可能なメニューの現在位置。
/// `submenu` は `.submenu > .menu`（角丸 8px 四方、`overflow: hidden` で影が切られる）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ctx: &egui::Context,
    id: egui::Id,
    layout: &MenuLayout,
    entries: &[Entry],
    style: MenuStyle,
    theme: &Theme,
    scroll: &mut f32,
    expanded: Option<usize>,
    submenu: bool,
) -> MenuInteraction {
    let bg = theme.menu_bar_background;
    let fg = theme.menu_bar_foreground;
    let hover_bg = theme.ui_black_transparent;
    let border_color = theme.ui_black_transparent;

    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(layout.rect.min)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(layout.rect.size(), Sense::click());
            let painter = ui.painter();
            let corner = if submenu {
                CornerRadius::same(RADIUS)
            } else {
                CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: RADIUS,
                    se: RADIUS,
                }
            };

            // scratch-gui components/menu/menu.css:12 (box-shadow: 0 8px 8px 0 $shadow)
            // `.submenu { overflow: hidden }` (menu.css:64-66) clips the shadow of the menu it
            // wraps, so a submenu casts none (`tools/pixeldiff/reference/menu-settings-language/`
            // paints the workspace untouched 1px right of the ul's border).
            if !submenu {
                paint_shadow(painter, rect, corner, theme.shadow);
            }
            painter.rect_filled(rect, corner, bg);
            painter.rect_stroke(
                rect,
                corner,
                Stroke::new(BORDER, border_color),
                StrokeKind::Inside,
            );

            let inner = layout.inner;
            let rtl = rw_i18n::is_rtl();
            // scratch-gui components/menu/menu.css:84-96 (::-webkit-scrollbar { width: 12px })
            let scrollbar_track = if layout.scrollable {
                let track = if rtl {
                    Rect::from_min_max(
                        inner.min,
                        Pos2::new(inner.left() + SCROLLBAR_WIDTH, inner.bottom()),
                    )
                } else {
                    Rect::from_min_max(
                        Pos2::new(inner.right() - SCROLLBAR_WIDTH, inner.top()),
                        inner.max,
                    )
                };
                Some(track)
            } else {
                None
            };

            let painter = painter.with_clip_rect(inner);

            let pointer = ctx.input(|i| i.pointer.hover_pos());
            let pointer_inside = pointer.is_some_and(|p| inner.contains(p));
            let pointer_on_scrollbar =
                scrollbar_track.is_some_and(|track| pointer.is_some_and(|p| track.contains(p)));
            if layout.scrollable {
                if pointer_inside {
                    let delta = ctx.input(|i| i.smooth_scroll_delta.y);
                    if delta != 0.0 {
                        *scroll = (*scroll - delta).clamp(0.0, layout.max_scroll);
                    }
                }
                *scroll = scroll.clamp(0.0, layout.max_scroll);
            }
            let offset = if layout.scrollable { -*scroll } else { 0.0 };

            let mut hovered_item = None;
            let mut clicked_item = None;

            for (index, entry) in entries.iter().enumerate() {
                let item = layout.item_rects[index].translate(Vec2::new(0.0, offset));
                if entry.section {
                    // `.menu-section { border-top: 1px solid $ui-black-transparent }`
                    // (menu.css:43-45). CSS paints that border as one whole device row on top of
                    // the item's box, so fill the 1px band above `item.top()` instead of stroking
                    // a line centred on it (a centred 1px stroke anti-aliases across two rows,
                    // which is the "different height" the report saw).
                    let band = Rect::from_min_max(
                        Pos2::new(inner.left(), item.top() - 1.0),
                        Pos2::new(inner.right(), item.top()),
                    );
                    let band = band.intersect(inner);
                    if band.is_positive() {
                        painter.rect_filled(band, 0.0, border_color);
                    }
                }
                if !item.intersects(inner) {
                    continue;
                }
                let hovered = pointer_inside
                    && !pointer_on_scrollbar
                    && pointer.is_some_and(|p| item.contains(p));
                if hovered {
                    hovered_item = Some(index);
                    if !entry.disabled {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                }
                if hovered || expanded == Some(index) {
                    painter.rect_filled(item.intersect(inner), 0.0, hover_bg);
                }

                let color = if entry.disabled {
                    Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), DISABLED_ALPHA)
                } else {
                    fg
                };
                let tint = entry
                    .disabled
                    .then(|| Color32::from_white_alpha(DISABLED_ALPHA));
                let center_y = item.center().y;
                // 行の不透明な下地。ホバー中は `.menu-item:hover { background-color:
                // $ui-black-transparent }`（menu.css:37-40）がメニュー色の上に重なる。
                let row_bg = if hovered || expanded == Some(index) {
                    label_text::over(bg, hover_bg)
                } else {
                    bg
                };
                let surface = (style == MenuStyle::Language)
                    .then(|| label_text::Surface::new(color, row_bg, inner));
                paint_entry(
                    ui, &painter, item, entry, style, color, tint, center_y, surface,
                );
            }

            let mut scrollbar_interacted = false;
            if let Some(track) = scrollbar_track {
                let sb_resp = ui.interact(track, id.with("scrollbar"), Sense::click_and_drag());
                let total_h = inner.height() + layout.max_scroll;
                let thumb_h = (inner.height() * (inner.height() / total_h.max(1.0)))
                    .clamp(24.0, inner.height());
                let travel = (inner.height() - thumb_h).max(1.0);
                if sb_resp.dragged() || sb_resp.clicked() {
                    scrollbar_interacted = true;
                    if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                        let ratio =
                            ((pos.y - inner.top() - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
                        *scroll = ratio * layout.max_scroll;
                    }
                }
                let ratio = (*scroll / layout.max_scroll.max(1.0)).clamp(0.0, 1.0);
                let thumb_y = inner.top() + ratio * travel;
                // scratch-gui components/menu/menu.css:92-96 (border-radius: 12px; border: 3px solid $menu-bar-background)
                let thumb_w = SCROLLBAR_WIDTH - SCROLLBAR_THUMB_INSET * 2.0;
                let thumb = Rect::from_min_size(
                    Pos2::new(track.left() + SCROLLBAR_THUMB_INSET, thumb_y),
                    Vec2::new(thumb_w, thumb_h),
                );
                let thumb_alpha = if sb_resp.dragged() || sb_resp.hovered() {
                    180
                } else {
                    120
                };
                // Chromium のオーバーレイスクロールバーは、ポインタがスクロール領域に
                // 載っているかドラッグ中のときだけ描かれる。menu.css:73 の
                // `scrollbar-color` は Firefox 用で、リファレンスのスクロールバー列は
                // ul の背景色のまま（`tools/pixeldiff/reference/menu-settings-language/
                // reference.png` の x 366..379, y 130 は rgb(255,76,76)）。
                if pointer_inside || sb_resp.dragged() {
                    painter.rect_filled(
                        thumb,
                        CornerRadius::same((thumb_w * 0.5) as u8),
                        Color32::from_white_alpha(thumb_alpha),
                    );
                }
            }

            if response.clicked()
                && !scrollbar_interacted
                && ctx.input(|i| {
                    i.pointer.interact_pos().is_some_and(|p| {
                        inner.contains(p) && !scrollbar_track.is_some_and(|t| t.contains(p))
                    })
                })
            {
                clicked_item = hovered_item.filter(|&i| !entries[i].disabled);
            }
            let clicked_sub = clicked_item.and_then(|i| entries[i].submenu.as_ref().map(|_| i));

            MenuInteraction {
                clicked_item,
                clicked_sub,
            }
        })
        .inner
}

/// メニュー項目のラベル。`surface` があれば不透明タイルに描いてブラウザの LCD
/// ラスタライザを使う（`rw_theme::text` は透明タイルなのでグレースケールになる）。
///
/// 言語一覧だけがリファレンスで LCD 被覆になる（`tools/pixeldiff/reference/
/// menu-settings-language/reference.png` の文字は |G-B| が最大 56、File/Edit/Settings と
/// スクロールしないテーマ一覧は |G-B| = 0）。言語の `ul` だけが実際にスクロールする
/// （`.submenu > .menu { overflow-y: auto }` menu.css:71 と
/// `components/menu-bar/language-menu.jsx:60-63` の max-height）ため、Chromium は不透明な
/// スクロールレイヤに描く。
fn paint_label(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    label: &str,
    color: Color32,
    surface: Option<label_text::Surface>,
) {
    if let Some(surface) = surface
        && label_text::paint_opaque_aligned(painter, pos, align, label, menu_font(), surface)
            .is_some()
    {
        return;
    }
    text::paint_aligned(painter, pos, align, label, menu_font(), color);
}

/// 1 行を描画する。
#[allow(clippy::too_many_arguments)]
fn paint_entry(
    ui: &egui::Ui,
    painter: &egui::Painter,
    item: Rect,
    entry: &Entry,
    style: MenuStyle,
    color: Color32,
    tint: Option<Color32>,
    center_y: f32,
    surface: Option<label_text::Surface>,
) {
    let icon_size = |icon: Icon| -> Vec2 {
        match icon {
            Icon::Blocks(theme) => match theme {
                super::BlockTheme::HighContrast => Vec2::new(24.0, 24.0),
                _ => Vec2::new(24.0, 24.0 * 26.0 / 27.0),
            },
            _ => Vec2::new(24.0, 24.0),
        }
    };

    let rtl = rw_i18n::is_rtl();
    match style {
        MenuStyle::Plain => {
            let (pos, align) = if rtl {
                (
                    Pos2::new(item.right() - 10.0, center_y),
                    Align2::RIGHT_CENTER,
                )
            } else {
                (Pos2::new(item.left() + 10.0, center_y), Align2::LEFT_CENTER)
            };
            paint_label(painter, pos, align, &entry.label, color, surface);
        }
        MenuStyle::Settings => {
            let size = icon_size(entry.icon);
            if rtl {
                let icon_rect =
                    Rect::from_center_size(Pos2::new(item.right() - 10.0 - 12.0, center_y), size);
                entry.icon.paint(ui, icon_rect, tint);
                let label_x = item.right() - 10.0 - 24.0 - 8.0;
                paint_label(
                    painter,
                    Pos2::new(label_x, center_y),
                    Align2::RIGHT_CENTER,
                    &entry.label,
                    color,
                    surface,
                );
                if entry.submenu.is_some() {
                    assets::paint_submenu_caret(
                        ui,
                        Pos2::new(item.left() + 14.0, center_y),
                        color,
                        true,
                    );
                }
            } else {
                let icon_rect =
                    Rect::from_center_size(Pos2::new(item.left() + 10.0 + 12.0, center_y), size);
                entry.icon.paint(ui, icon_rect, tint);
                let label_x = item.left() + 10.0 + 24.0 + 8.0;
                paint_label(
                    painter,
                    Pos2::new(label_x, center_y),
                    Align2::LEFT_CENTER,
                    &entry.label,
                    color,
                    surface,
                );
                if entry.submenu.is_some() {
                    assets::paint_submenu_caret(
                        ui,
                        Pos2::new(item.right() - 14.0, center_y),
                        color,
                        false,
                    );
                }
            }
        }
        MenuStyle::Language => {
            // `.language-menu-item` の `<img src=check.svg>` は 15×12 のインライン置換要素で、
            // `vertical-align` の既定値 baseline により画像の下端が行のベースラインに載る
            // （scratch-gui components/menu/menu.css:25 `line-height: 34px`、
            // components/menu-bar/check.svg の width=15 height=12）。行のベースラインは
            // ラベルの行ボックス（`li` の 34px 行の中に中央寄せ）から求める。
            let line = text::layout(ui.ctx(), &entry.label, menu_font(), text::Overflow::Visible);
            let text_top = (center_y - line.size.y * 0.5).round();
            let baseline = text_top + line.baseline;
            let check_top = baseline - 12.0;
            if rtl {
                let check_rect = Rect::from_min_size(
                    Pos2::new(item.right() - 10.0 - 15.0, check_top),
                    Vec2::new(15.0, 12.0),
                );
                if entry.checked {
                    Icon::Check.paint(ui, check_rect, tint);
                }
                let label_x = item.right() - 10.0 - 15.0 - 4.0;
                paint_label(
                    painter,
                    Pos2::new(label_x, center_y),
                    Align2::RIGHT_CENTER,
                    &entry.label,
                    color,
                    surface,
                );
            } else {
                let check_rect = Rect::from_min_size(
                    Pos2::new(item.left() + 10.0, check_top),
                    Vec2::new(15.0, 12.0),
                );
                if entry.checked {
                    Icon::Check.paint(ui, check_rect, tint);
                }
                let label_x = item.left() + 10.0 + 15.0 + 4.0;
                paint_label(
                    painter,
                    Pos2::new(label_x, center_y),
                    Align2::LEFT_CENTER,
                    &entry.label,
                    color,
                    surface,
                );
            }
        }
        MenuStyle::Themed => {
            let size = icon_size(entry.icon);
            if rtl {
                let check_rect = Rect::from_center_size(
                    Pos2::new(item.right() - 10.0 - 7.5, center_y),
                    Vec2::new(15.0, 12.0),
                );
                if entry.checked {
                    Icon::Check.paint(ui, check_rect, tint);
                }
                let icon_right = item.right() - 10.0 - 15.0 - 4.0 - 8.0;
                let icon_rect = Rect::from_min_size(
                    Pos2::new(icon_right - size.x, center_y - size.y / 2.0),
                    size,
                );
                entry.icon.paint(ui, icon_rect, tint);
                let label_x = icon_right - 24.0 - 8.0;
                paint_label(
                    painter,
                    Pos2::new(label_x, center_y),
                    Align2::RIGHT_CENTER,
                    &entry.label,
                    color,
                    surface,
                );
                if entry.open_link {
                    let open_rect = Rect::from_center_size(
                        Pos2::new(item.left() + 10.0 + 10.0, center_y),
                        Vec2::new(20.0, 20.0),
                    );
                    Icon::OpenLink.paint(ui, open_rect, tint);
                }
            } else {
                let check_rect = Rect::from_center_size(
                    Pos2::new(item.left() + 10.0 + 7.5, center_y),
                    Vec2::new(15.0, 12.0),
                );
                if entry.checked {
                    Icon::Check.paint(ui, check_rect, tint);
                }
                let icon_left = item.left() + 10.0 + 15.0 + 4.0 + 8.0;
                let icon_rect =
                    Rect::from_min_size(Pos2::new(icon_left, center_y - size.y / 2.0), size);
                entry.icon.paint(ui, icon_rect, tint);
                let label_x = icon_left + 24.0 + 8.0;
                paint_label(
                    painter,
                    Pos2::new(label_x, center_y),
                    Align2::LEFT_CENTER,
                    &entry.label,
                    color,
                    surface,
                );
                if entry.open_link {
                    let open_rect = Rect::from_center_size(
                        Pos2::new(item.right() - 10.0 - 10.0, center_y),
                        Vec2::new(20.0, 20.0),
                    );
                    Icon::OpenLink.paint(ui, open_rect, tint);
                }
            }
        }
    }
}
