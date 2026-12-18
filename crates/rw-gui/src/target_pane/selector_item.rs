//! `components/sprite-selector-item` の共通部分。
//!
//! スプライトのタイルと、コスチューム / サウンドのアセットタイルは同じ見た目
//! （番号、サムネイル、名前、詳細行、選択ハイライト、削除ボタン）を使う。

use egui::emath::GuiRounding;
use egui::{
    Align2, Color32, CornerRadius, ImageSource, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, vec2,
};
use rw_theme::Theme;
use rw_theme::text::{self, Overflow, TextStyle};

use super::widgets::{
    self, black_transparent, draw_text, draw_text_truncated_on, looks_transparent,
};

pub struct ItemOptions<'a> {
    pub name: &'a str,
    pub details: Option<&'a str>,
    pub number: Option<usize>,
    pub selected: bool,
    pub show_delete: bool,
    pub thumbnail: Option<ImageSource<'static>>,
    /// サムネイルが無いときの代わり。`None` なら灰色の四角。
    pub placeholder: Option<ImageSource<'static>>,
    /// Reserve the preview row even before the thumbnail exists.
    ///
    /// Upstream renders `.sprite-image-outer` whenever `props.costumeURL` is truthy
    /// (`components/sprite-selector-item/sprite-selector-item.jsx:33-46`), and a sprite's costume
    /// URL is available synchronously from the asset it already holds (`lib/get-costume-url.js`).
    /// The layout therefore never moves. RustWarp receives the pixels asynchronously, so the
    /// preview area must be reserved from the moment the sprite *has* a costume; keying it on the
    /// raster (`thumbnail.is_some()`) put the label at the top of the tile until the image landed
    /// and then jumped it to the bottom (bug: `thumb.png`).
    pub has_preview: bool,
    /// Folder / member tile background tint (`hsla(hue, 100%, 85%, 0.5)`).
    pub background_tint: Option<Color32>,
    /// Optional 2x2 collage thumbnails for collapsed folder tiles (up to 4 items).
    pub collage: Option<[Option<ImageSource<'static>>; 4]>,
    /// Backdrop behind the thumbnail only (`.sprite-image-inner`).
    ///
    /// `expanded-backpack/backpack.css:26-38` sets `--expandedBackpack-bgcolor` on that box:
    /// `var(--ui-white)` when `upscale` is on and `transparent` otherwise
    /// (`expanded-backpack/_manifest_entry.js` `customCssVariables`).
    pub thumbnail_backdrop: Option<Color32>,
    /// 透過ピクセルの下に小さい市松模様を表示する。
    pub thumbnail_checkerboard: bool,
    /// Optional hover fill override (e.g., Backpack keeps `$ui-primary` on hover).
    pub hover_fill: Option<Color32>,
    /// Opaque colour behind an idle (unselected, un-hovered) tile, i.e. the pane the card is
    /// transparent over: `$ui-secondary` for the sprite list
    /// (`reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:10`).
    /// `None` keeps the label on the grayscale text painter.
    pub pane_background: Option<Color32>,
}

pub struct ItemResponse {
    pub response: Response,
    pub delete_clicked: bool,
}

pub fn draw(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: egui::Id,
    options: &ItemOptions<'_>,
    theme: &Theme,
) -> ItemResponse {
    draw_with_thumbnail_limit(ui, painter, rect, id, options, theme, Some(32.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CardColors {
    fill: Color32,
    border: Color32,
    glow: Option<Color32>,
    info_bg: Option<Color32>,
    label_color: Color32,
    detail_color: Color32,
    number_color: Color32,
    thumbnail_shadow: Option<Color32>,
}

/// 4-pass 1px offset tint approximating CSS `drop-shadow(0px 0px 2px $ui-black-transparent)`.
/// Uses `theme.ui_black_transparent` (`rgba(0,0,0,0.15)` in Light, `#ffffff26` in Dark).
fn thumbnail_shadow_tint(theme: &Theme) -> Color32 {
    black_transparent(theme).gamma_multiply(0.5)
}

/// The rect of collage quadrant `index` (0 TL, 1 TR, 2 BL, 3 BR).
///
/// `folders/userscript.js:363-395` renders the collapsed preview as an 80px logical SVG whose
/// four `<image>` children are each `PREVIEW_SIZE / 2` = 40x40, anchored at the fixed top-left
/// starts `[0,0]`, `[40,0]`, `[0,40]`, `[40,40]`. Scaling that SVG into the tile keeps the four
/// quadrants flush at the image box's top-left corner.
fn collage_quadrant(image: Rect, index: usize) -> Rect {
    let half = vec2(image.width() * 0.5, image.height() * 0.5);
    let offset = vec2(half.x * (index % 2) as f32, half.y * (index / 2) as f32);
    Rect::from_min_size(image.min + offset, half)
}

/// Resolve TurboWarp CSS colors for `.sprite-selector-item` (`sprite-selector-item.css`).
///
/// - Unselected: transparent background (shows parent `$ui-secondary` / `$ui-tertiary`),
///   `2px solid $ui-black-transparent`, text `$text-primary`.
/// - Selected: `$ui-white` card fill (`#FFFFFF` light / `#111111` dark per `dark.js`),
///   `2px solid $looks-secondary`, outer 4px `$looks-transparent` ring, footer `$looks-secondary`,
///   footer text `#ffffff` (`Color32::WHITE`) in both Light and Dark themes.
/// - Hovered: `hover_fill.unwrap_or($ui-white)`, `2px solid $looks-secondary`.
/// - Selected/hovered image: `drop-shadow(0px 0px 2px $ui-black-transparent)`.
fn card_colors(
    selected: bool,
    hovered: bool,
    hover_fill: Option<Color32>,
    theme: &Theme,
) -> CardColors {
    let fill = if selected {
        theme.ui_white
    } else if hovered {
        hover_fill.unwrap_or(theme.ui_white)
    } else {
        Color32::TRANSPARENT
    };
    let border = if selected || hovered {
        theme.looks_secondary
    } else {
        black_transparent(theme)
    };
    let label_color = if selected {
        Color32::WHITE
    } else {
        theme.text_primary
    };
    CardColors {
        fill,
        border,
        glow: selected.then(|| looks_transparent(theme)),
        info_bg: selected.then_some(theme.looks_secondary),
        label_color,
        detail_color: label_color,
        number_color: theme.text_primary,
        thumbnail_shadow: (selected || hovered).then(|| thumbnail_shadow_tint(theme)),
    }
}

/// 透過部分の確認用の市松模様。dark mode でも黒い線画が読めるように、
/// 暗い升目を黒に近づけすぎない。
fn paint_checkerboard(painter: &egui::Painter, rect: Rect, theme: &Theme) {
    if !rect.is_positive() {
        return;
    }
    let (light, dark) = match theme.mode {
        rw_theme::Mode::Light => (Color32::WHITE, Color32::from_rgb(222, 230, 242)),
        rw_theme::Mode::Dark => (
            Color32::from_rgb(176, 180, 188),
            Color32::from_rgb(144, 148, 156),
        ),
    };
    const CELL: f32 = 4.0;
    painter.rect_filled(rect, 0.0, light);
    let cols = (rect.width() / CELL).ceil() as usize;
    let rows = (rect.height() / CELL).ceil() as usize;
    for row in 0..rows {
        let top = rect.top() + row as f32 * CELL;
        let bottom = (top + CELL).min(rect.bottom());
        for col in 0..cols {
            if (row + col) % 2 == 0 {
                continue;
            }
            let left = rect.left() + col as f32 * CELL;
            let right = (left + CELL).min(rect.right());
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)),
                0.0,
                dark,
            );
        }
    }
}

/// Paint one tile's thumbnail.
///
/// A costume thumbnail is re-rasterized whenever the device pixel ratio outgrows its bucket
/// (browser zoom) or the costume changes. The fresh URI starts out `Pending`, and the deferred
/// loader keeps painting the texture the tile already had for that URI (`ready_by_uri`) until the
/// replacement is ready — a stale-texture *handle* it owns and stamps as used, unlike the old
/// bare-id map this function used to keep. Painting nothing for a `Pending` poll is therefore
/// only the very first load, which is the same as upstream before its `<img>` decodes.
fn paint_thumbnail(
    painter: &egui::Painter,
    rect: Rect,
    source: ImageSource<'static>,
    shadow_tint: Option<Color32>,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let texture = match super::thumbnails::load(painter.ctx(), source, rect) {
        Ok(egui::load::TexturePoll::Ready { texture }) => texture,
        Ok(egui::load::TexturePoll::Pending { .. }) | Err(_) => return,
    };
    if texture.size.x <= 0.0 || texture.size.y <= 0.0 {
        return;
    }
    let scale = (rect.width() / texture.size.x)
        .min(rect.height() / texture.size.y)
        .min(1.0);
    // `.sprite-image` is a replaced `<img>` laid out by the browser, so its box lands on
    // whole layout pixels and the 32px thumbnail is resampled from integer edges. Keeping
    // the fractional centre here instead produced an extra antialiased row/column and
    // shifted the ink by half a pixel against TurboWarp.
    // reference/scratch-gui/src/components/sprite-selector-item/sprite-selector-item.css:57-62
    let size = texture.size * scale;
    let dst =
        Rect::from_center_size(rect.center(), size).round_to_pixels(painter.pixels_per_point());
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let Some(tint) = shadow_tint {
        for offset in [
            Vec2::new(-1.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, -1.0),
            Vec2::new(0.0, 1.0),
        ] {
            painter.image(texture.id, dst.translate(offset), uv, tint);
        }
    }
    painter.image(texture.id, dst, uv, Color32::WHITE);
}

pub(crate) fn draw_with_thumbnail_limit(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: egui::Id,
    options: &ItemOptions<'_>,
    theme: &Theme,
    thumbnail_limit: Option<f32>,
) -> ItemResponse {
    // `.sprite-selector-item` is a plain `div` in TurboWarp: not in the tab order, and neither
    // Space nor Enter activates it (`components/sprite-selector-item/sprite-selector-item.jsx:16-37`).
    // Leaving egui's FOCUSABLE flag off reproduces that (egui otherwise turns a focused clickable
    // widget's Space/Enter into a click, `egui context.rs:1756-1765`); only the delete badge, a real
    // `role="button" tabIndex={0}` element, can be reached with Tab.
    let response = ui.interact(rect, id, Sense::CLICK | Sense::DRAG);
    let hovered =
        response.hovered() || (options.hover_fill.is_some() && response.contains_pointer());
    let selected = options.selected;
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let colors = card_colors(selected, hovered, options.hover_fill, theme);

    // 選択時の外側 4px のリング
    if let Some(glow) = colors.glow {
        painter.rect_filled(rect.expand(4.0), CornerRadius::same(12), glow);
    }

    painter.rect_filled(rect, 8.0, colors.fill);
    if let Some(tint) = options.background_tint {
        painter.rect_filled(rect, 8.0, tint);
    }

    let inner = rect.shrink(2.0);
    // `.sprite-info` is the last flex child of the column, so `.sprite-image-outer`
    // (`height: 100%`, flex-shrink) gives up exactly the footer's height. That height is
    // `padding: 0.25rem` top+bottom (sprite-selector-item.css:65) plus the text rows' CSS line
    // boxes: `.sprite-name` at `font-size: 0.625rem` (css:69,74-83) and, for asset tiles,
    // `.sprite-details` after `margin-top: 0.125rem` (css:86) at `font-size: 0.5rem` (css:87).
    // Measure the unclipped text: CSS ellipsis clips the paint without changing the line box
    // or the height available to the thumbnail (sprite-selector-item.css:40-55,64-88).
    let pad = 4.0; // sprite-selector-item.css:65 `padding: 0.25rem`
    // `white-space: nowrap` (css:82) collapses a name made of spaces, leaving no line box.
    let name_line_h = if options
        .name
        .chars()
        .all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
    {
        0.0
    } else {
        text::cached_gui_layout(
            ui.ctx(),
            options.name,
            TextStyle::gui(10.0), // sprite-selector-item.css:69 `font-size: 0.625rem`
            Overflow::Visible,
        )
        .line_height
    };
    let detail_line_h = options.details.map(|details| {
        text::cached_gui_layout(
            ui.ctx(),
            details,
            TextStyle::gui(8.0), // sprite-selector-item.css:87 `font-size: 0.5rem`
            Overflow::Visible,
        )
        .line_height
    });
    let detail_gap = 2.0; // sprite-selector-item.css:86 `margin-top: 0.125rem`
    let info_h = pad * 2.0 + name_line_h + detail_line_h.map_or(0.0, |height| detail_gap + height);
    let detail_line_h = detail_line_h.unwrap_or(0.0);
    // Without a costume URL, there is no preview flex child (sprite-selector-item.jsx:33-46).
    // `has_preview` is set by the caller for every tile that owns a costume, so the label sits at
    // the bottom of the tile from the first frame instead of jumping there when the raster lands.
    let has_preview = options.has_preview
        || options.thumbnail.is_some()
        || options.placeholder.is_some()
        || options.collage.is_some();
    let info_top = if has_preview {
        (inner.bottom() - info_h).max(inner.top())
    } else {
        inner.top()
    };
    let image_area = Rect::from_min_max(inner.min, Pos2::new(inner.right(), info_top));
    let info_bottom = (info_top + info_h).min(inner.bottom());
    let info_area = Rect::from_min_max(
        Pos2::new(inner.left(), info_top),
        Pos2::new(inner.right(), info_bottom),
    );

    // サムネイル（最大 32x32、中央）または折りたたみフォルダの 2x2 コラージュ。
    //
    // `folders/userscript.js:363-395` builds the collapsed preview as an 80px logical SVG whose
    // four `<image>` children are each 40x40 at the fixed top-left starts [0,0], [40,0], [0,40],
    // [40,40] (`PREVIEW_SIZE / 2`). The SVG then scales uniformly to the tile, so the four quads
    // start at the image box's top-left corner rather than filling only a centred square.
    let image_size = thumbnail_limit.map_or(image_area.size() * 0.95, |limit| {
        image_area.size().min(Vec2::splat(limit))
    });
    let image_rect = Rect::from_center_size(image_area.center(), image_size);
    if let Some(backdrop) = options.thumbnail_backdrop {
        // `.sprite-image-inner` background (`expanded-backpack/backpack.css:26-38`).
        painter.rect_filled(image_area, 0.0, backdrop);
    }
    if options.thumbnail_checkerboard {
        paint_checkerboard(painter, image_rect, theme);
    }
    if let Some(collage) = &options.collage {
        if image_rect.width() > 1.0 && image_rect.height() > 1.0 {
            for (index, slot) in collage.iter().enumerate() {
                if let Some(source) = slot.clone() {
                    let quad = collage_quadrant(image_rect, index);
                    widgets::paint_image_contained_in(painter, quad, source);
                }
            }
        }
    } else if let Some(source) = options.thumbnail.clone() {
        paint_thumbnail(painter, image_rect, source, colors.thumbnail_shadow);
    } else if let Some(placeholder) = options.placeholder.clone() {
        paint_thumbnail(painter, image_rect, placeholder, colors.thumbnail_shadow);
    }

    // 情報行（下部の角丸と 2px 外枠の間に白の AA 隙間が出ないよう 1px 重ねて塗る）
    if let Some(info_bg) = colors.info_bg {
        let fill_bottom = if has_preview {
            info_bottom + 1.0
        } else {
            info_bottom
        };
        let info_fill = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, info_top),
            Pos2::new(rect.right() - 1.0, fill_bottom),
        );
        painter.rect_filled(
            info_fill,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 7,
                se: 7,
            },
            info_bg,
        );
    }
    painter.rect_stroke(
        rect,
        8.0,
        Stroke::new(2.0, colors.border),
        StrokeKind::Inside,
    );

    let name_rect = Rect::from_min_max(
        Pos2::new(info_area.left() + pad, info_area.top() + pad),
        Pos2::new(info_area.right() - pad, info_area.bottom() - pad),
    );
    // `.sprite-info` is HTML on an opaque fill in the reference, so Blink paints the label with LCD
    // coverage: `$looks-secondary` for the selected footer (`sprite-selector-item.css:90-93`), the
    // `$ui-white` card fill for hovered tiles (css:25-34) and the pane's `$ui-secondary` behind the
    // transparent idle card (sprite-selector.css:10). Folder tiles add a translucent hue tint, so
    // their blended fill is not one of these colours and stays on the grayscale painter.
    let label_background = if options.background_tint.is_some() {
        None
    } else {
        colors
            .info_bg
            .or_else(|| (colors.fill.a() == u8::MAX).then_some(colors.fill))
            .or(options.pane_background)
    };
    if let Some(details) = options.details {
        let name_line = Rect::from_min_max(
            name_rect.min,
            Pos2::new(name_rect.right(), name_rect.top() + name_line_h),
        );
        draw_text_truncated_on(
            painter,
            name_line,
            options.name,
            10.0,
            colors.label_color,
            false,
            label_background,
        );
        // `.sprite-details { margin-top: 0.125rem; font-size: 0.5rem }` (sprite-selector-item.css:85-88).
        let detail_top = name_line.bottom() + detail_gap;
        let detail_line = Rect::from_min_max(
            Pos2::new(name_rect.left(), detail_top),
            Pos2::new(name_rect.right(), detail_top + detail_line_h),
        );
        draw_text_truncated_on(
            painter,
            detail_line,
            details,
            8.0,
            colors.detail_color,
            false,
            label_background,
        );
    } else {
        draw_text_truncated_on(
            painter,
            name_rect,
            options.name,
            10.0,
            colors.label_color,
            false,
            label_background,
        );
    }

    let rtl = rw_i18n::is_rtl();
    // 番号（アセット一覧のみ）。`.number { position: absolute; top: 0.15rem; font-size: 0.625rem;
    // font-weight: bold }` (sprite-selector-item.css:109-115) の `top`/`left` は
    // `position: relative` な `.sprite-selector-item` の padding box 基準（2px の枠線の内側）
    // なので、枠線 2px + 0.15rem (2.4px) = 4.4px が行ボックスの左上。
    // LTR は左、RTL は右（sprite-selector-item.css:117-123 `left/right: 0.15rem`）。
    if let Some(number) = options.number {
        let (pos, align) = if rtl {
            (
                Pos2::new(rect.right() - 4.4, rect.top() + 4.4),
                Align2::RIGHT_TOP,
            )
        } else {
            (
                Pos2::new(rect.left() + 4.4, rect.top() + 4.4),
                Align2::LEFT_TOP,
            )
        };
        draw_text(
            painter,
            pos,
            align,
            &number.to_string(),
            10.0,
            colors.number_color,
            true,
        );
    }

    // 削除ボタン（選択中だけ。padding box 基準で `top: -0.625rem (-10px)`、
    // LTR は `right: -0.625rem`、RTL は `left: -0.625rem`、サイズ `1.75rem (28px)`、`editor-compact` は 16px）
    let mut delete_clicked = false;
    if selected && options.show_delete {
        let compact = rw_addons::Addons::settings_for(ui.ctx())
            .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
        let button_size = compact.delete_button_size;
        let offset = if compact.active { 6.0 } else { 10.0 };
        let radius = button_size * 0.5;
        let icon_size = if compact.active { 12.0 } else { 20.0 };
        // Preserve the padding-box anchor at fractional tile widths (sprite-selector-item.css:95-107).
        let del_x = if rtl {
            inner.left() - offset
        } else {
            inner.right() + offset - button_size
        };
        let del_y = inner.top() - offset;
        let visible = Rect::from_min_size(Pos2::new(del_x, del_y), Vec2::splat(button_size));
        let hit_rect = visible.intersect(painter.clip_rect());
        if hit_rect.is_positive() {
            let delete_id = id.with("delete");
            // `delete-button.jsx:10-24`: the badge is a `role="button" tabIndex={0}` element, so it
            // is in the tab order and Enter / Space activate it (egui maps a focused clickable
            // widget's Space/Enter to `clicked`). `delete-button.css` sets no `:hover` or focus
            // style beyond the cursor.
            let delete_response = ui.interact(hit_rect, delete_id, Sense::click());
            if delete_response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if delete_response.clicked() {
                delete_clicked = true;
            }
        }
        painter.circle_filled(visible.center(), radius + 2.0, looks_transparent(theme));
        painter.circle_filled(visible.center(), radius, theme.looks_secondary);
        if compact.active {
            // `editor-compact/userstyle.css:184-196`: the delete glyph is hidden and `close.svg`
            // (a white plus) is rotated 45deg into an ×.
            widgets::paint_icon_in(
                painter,
                Rect::from_center_size(visible.center(), Vec2::splat(icon_size)),
                rw_theme::gui_asset!("addons/editor-compact/delete-close.svg"),
            );
        } else {
            widgets::paint_icon_in(
                painter,
                Rect::from_center_size(visible.center(), Vec2::splat(icon_size)),
                rw_theme::gui_asset!("components/delete-button/icon--delete.svg"),
            );
        }
    }

    ItemResponse {
        response,
        delete_clicked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_theme::{Accent, Mode, Theme, blocks::BlockTheme};

    #[test]
    fn dark_and_light_selected_card_colors_match_turbowarp() {
        for mode in [Mode::Light, Mode::Dark] {
            for accent in [Accent::Red, Accent::Blue, Accent::Purple, Accent::Rainbow] {
                let theme = Theme::new(mode, accent, BlockTheme::Three);
                let sel = card_colors(true, false, None, &theme);

                // `.sprite-selector-item.is-selected { background: $ui-white; }`
                // Light: #FFFFFF, Dark: #111111 (`dark.js:14`).
                assert_eq!(sel.fill, theme.ui_white);
                let expected_bg = match mode {
                    Mode::Light => Color32::from_rgb(0xFF, 0xFF, 0xFF),
                    Mode::Dark => Color32::from_rgb(0x11, 0x11, 0x11),
                };
                assert_eq!(sel.fill, expected_bg);

                // `.is-selected .sprite-info { background: $looks-secondary; color: #ffffff; }`
                // Footer label & detail text MUST always be white, never `theme.ui_white` (#111111).
                assert_eq!(sel.info_bg, Some(theme.looks_secondary));
                assert_eq!(sel.label_color, Color32::WHITE);
                assert_eq!(sel.detail_color, Color32::WHITE);

                // Selected border + outer 4px glow ring.
                assert_eq!(sel.border, theme.looks_secondary);
                assert_eq!(sel.glow, Some(theme.looks_transparent));

                // `.is-selected .sprite-image { filter: drop-shadow(0 0 2px $ui-black-transparent); }`
                let shadow = sel.thumbnail_shadow.expect("selected card has drop-shadow");
                assert_eq!(shadow, theme.ui_black_transparent.gamma_multiply(0.5));
                match mode {
                    Mode::Light => {
                        assert_eq!(shadow, Color32::from_rgba_premultiplied(0, 0, 0, 19))
                    }
                    Mode::Dark => {
                        assert_eq!(shadow, Color32::from_rgba_premultiplied(19, 19, 19, 19))
                    }
                }
            }
        }
    }

    #[test]
    fn unselected_and_hovered_card_colors_match_turbowarp() {
        for mode in [Mode::Light, Mode::Dark] {
            let theme = Theme::new(mode, Accent::Red, BlockTheme::Three);

            // Unselected: transparent fill lets parent `$ui-secondary` / `$ui-tertiary` show through.
            let idle = card_colors(false, false, None, &theme);
            assert_eq!(idle.fill, Color32::TRANSPARENT);
            assert_eq!(idle.border, theme.ui_black_transparent);
            assert_eq!(idle.glow, None);
            assert_eq!(idle.info_bg, None);
            assert_eq!(idle.label_color, theme.text_primary);
            assert_eq!(idle.detail_color, theme.text_primary);
            assert_eq!(idle.thumbnail_shadow, None);

            // Hovered: `$ui-white` fill (or custom `hover_fill`), `$looks-secondary` border + shadow.
            let hov = card_colors(false, true, None, &theme);
            assert_eq!(hov.fill, theme.ui_white);
            assert_eq!(hov.border, theme.looks_secondary);
            assert_eq!(hov.glow, None);
            assert_eq!(hov.info_bg, None);
            assert_eq!(hov.label_color, theme.text_primary);
            assert!(hov.thumbnail_shadow.is_some());

            let custom_fill = theme.ui_primary;
            let hov_override = card_colors(false, true, Some(custom_fill), &theme);
            assert_eq!(hov_override.fill, custom_fill);
        }
    }

    #[test]
    fn draw_selected_dark_card_without_thumbnail_paints_footer_at_top() {
        let ctx = egui::Context::default();
        let theme = Theme::new(Mode::Dark, Accent::Red, BlockTheme::Three);
        let card_rect = Rect::from_min_size(Pos2::new(16.0, 16.0), Vec2::new(70.0, 64.0));

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter().clone();
            let options = ItemOptions {
                name: "Intro",
                details: None,
                number: None,
                selected: true,
                show_delete: true,
                thumbnail: None,
                placeholder: None,
                has_preview: false,
                background_tint: None,
                collage: None,
                thumbnail_backdrop: None,
                thumbnail_checkerboard: false,
                hover_fill: None,
                pane_background: None,
            };
            let _ = draw(
                ui,
                &painter,
                card_rect,
                egui::Id::unique("test_dark_sprite_card"),
                &options,
                &theme,
            );
        });
        output.textures_delta.clear();

        let mut saw_card_fill = false;
        let mut saw_footer_fill = false;
        let mut saw_white_label = false;
        for clipped in &output.shapes {
            if let egui::Shape::Rect(r) = &clipped.shape {
                if r.fill == Color32::from_rgb(0x11, 0x11, 0x11) && r.rect == card_rect {
                    saw_card_fill = true;
                }
                if r.fill == theme.looks_secondary && r.rect.top() == card_rect.top() + 2.0 {
                    saw_footer_fill = true;
                }
            } else if let egui::Shape::Text(t) = &clipped.shape
                && t.galley.text() == "Intro"
            {
                assert_eq!(
                    t.fallback_color,
                    Color32::WHITE,
                    "selected dark-mode sprite label must be white"
                );
                saw_white_label = true;
            }
        }
        assert!(saw_card_fill, "expected #111111 ($ui-white) dark card fill");
        assert!(
            saw_footer_fill,
            "expected $looks-secondary selected footer fill"
        );
        assert!(saw_white_label, "expected white \"Intro\" text shape");
    }

    /// `folders/userscript.js:363-395`: four 40x40 quadrants at fixed top-left starts inside the
    /// 80x80 preview, scaled with the tile.
    #[test]
    fn folder_collage_uses_four_flush_quadrants() {
        let image = Rect::from_min_size(Pos2::new(20.0, 30.0), Vec2::splat(80.0));
        let quads: Vec<Rect> = (0..4).map(|i| collage_quadrant(image, i)).collect();
        for (index, quad) in quads.iter().enumerate() {
            assert_eq!(quad.size(), Vec2::splat(40.0));
            assert_eq!(quad.min.x, 20.0 + 40.0 * (index % 2) as f32);
            assert_eq!(quad.min.y, 30.0 + 40.0 * (index / 2) as f32);
        }
        // Flush against the image box's top-left corner, not a centred sub-square.
        assert_eq!(quads[0].min, image.min);
        assert_eq!(quads[0].max, image.center());
        assert_eq!(quads[3].max, image.max);
    }
}
