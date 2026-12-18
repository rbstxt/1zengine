//! `components/stage-selector/stage-selector.jsx`。
//!
//! ステージ（背景）のタイル。背景サムネイル、背景数、「背景を選ぶ」ボタン。

use egui::{
    Align2, Color32, CornerRadius, DragAndDrop, PointerButton, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use rw_bridge::Runtime;
use rw_core::{AppState, Command};
use rw_theme::Theme;

use super::action_menu::{self, ActionMenuSpec, MoreButton};
use super::thumbnails;
use super::widgets::{self, MAIN_BUTTON, TooltipPlace, draw_text, raw};

pub fn show(
    ui: &mut Ui,
    rect: Rect,
    stage_index: Option<usize>,
    selected: bool,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
) {
    let id = ui.make_persistent_id("stage_selector");
    let response = ui.interact(rect, id, Sense::click());
    let hovered = response.hovered() || ui.rect_contains_pointer(rect);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let dragging_asset = DragAndDrop::payload::<crate::backpack::AssetSource>(ui.ctx());
    let dragging_backpack = widgets::is_dragging_backpack_item(ui.ctx());
    let asset_drop_hover = (dragging_asset.is_some() || dragging_backpack)
        && ui
            .ctx()
            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()))
            .is_some_and(|p| rect.contains(p));

    let stage = stage_index.and_then(|idx| state.targets.get(idx));
    let stage_id = stage.map(|s| s.id.clone());
    let visible_rect = rect.intersect(ui.clip_rect());
    // reference/scratch-gui/src/containers/stage-selector.jsx:127–132 and
    // reference/scratch-gui/src/containers/target-pane.jsx:163–166.
    let raised_hovered = state.dragging_block
        && stage_id.is_some()
        && !selected
        && widgets::target_hovered(ui.ctx().pointer_hover_pos(), visible_rect);
    let scale_progress = ui.ctx().animate_bool_with_time_and_easing(
        id.with("raised-hover-scale"),
        raised_hovered,
        0.25, // reference/scratch-gui/src/components/stage-selector/stage-selector.css:102–109
        rw_theme::css_ease,
    );
    let paint_start = (scale_progress > 0.0).then(|| widgets::target_paint_start(ui.painter()));
    let radius: f32 = if selected { 10.0 } else { 8.0 };
    let top_corners = CornerRadius {
        nw: radius as u8,
        ne: radius as u8,
        sw: 0,
        se: 0,
    };

    // WP-3B: `.receivedBlocks` 250ms `0 0 10px #7fff1e` glow
    // (scratch-gui components/stage-selector/stage-selector.css:111-119).
    if let Some(sid) = stage_id.as_deref()
        && let Some(alpha) = widgets::received_blocks_glow_alpha(ui.ctx(), sid)
    {
        widgets::paint_received_blocks_glow(ui.painter(), rect, top_corners, alpha);
    }

    // 選択リング（box-shadow 0 0 0 4px）
    if selected {
        ui.painter().rect_filled(
            rect.expand(4.0),
            CornerRadius {
                nw: 14,
                ne: 14,
                sw: 0,
                se: 0,
            },
            theme.looks_transparent,
        );
    }

    // scratch-gui components/stage-selector/stage-selector.css:18-35.
    let border_progress = ui.ctx().animate_bool_with_time_and_easing(
        id.with("border"),
        selected || hovered || asset_drop_hover || raised_hovered,
        0.25,
        rw_theme::css_ease,
    );
    let border = theme
        .ui_black_transparent
        .lerp_to_gamma(theme.looks_secondary, border_progress);
    // scratch-gui components/stage-selector/stage-selector.jsx:65 raises on
    // drag-over. stage-selector.css:102-105 transitions the card and header.
    let raised_alpha = ui.ctx().animate_bool_with_time_and_easing(
        id.with("raised"),
        raised_hovered || asset_drop_hover,
        0.25,
        super::action_menu::css_ease,
    );
    let card_bg = theme
        .ui_white
        .lerp_to_gamma(theme.drop_highlight, raised_alpha);
    let card_bg = crate::drop_zones::DropZones::background(
        ui.ctx(),
        crate::drop_zones::DropZone::StageSelector,
        !state.modals.any_modal_open()
            && crate::drop_zones::DropZones::file_drag_hovering(ui.ctx(), rect),
        card_bg,
    );
    let painter = ui.painter().with_clip_rect(rect);
    // scratch-gui components/stage-selector/stage-selector.css:19-21 (border-width: 1px; border-bottom: 0)
    let border_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.bottom() + 1.0));
    painter.rect(
        border_rect,
        top_corners,
        card_bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    // ヘッダー（$stage-menu-height - 2px = 42px、外枠 1px ボーダーの内側）
    // scratch-gui components/stage-selector/stage-selector.css:4,42,47
    let header_h = 42.0;
    let header = Rect::from_min_size(
        Pos2::new(rect.left() + 1.0, rect.top() + 1.0),
        Vec2::new((rect.width() - 2.0).max(0.0), header_h),
    );
    let header_bg = if selected {
        theme.looks_secondary
    } else {
        card_bg
    };
    let inner_radius = (radius - 1.0).max(0.0) as u8;
    painter.rect_filled(
        header,
        CornerRadius {
            nw: inner_radius,
            ne: inner_radius,
            sw: 0,
            se: 0,
        },
        header_bg,
    );
    painter.line_segment(
        [
            Pos2::new(header.left(), header.bottom() - 0.5),
            Pos2::new(header.right(), header.bottom() - 0.5),
        ],
        Stroke::new(1.0, theme.ui_black_transparent),
    );
    // Center title inside the 41px content box above the 1px `border-bottom` (`stage-selector.css:42,47`).
    let header_content = Rect::from_min_max(
        Pos2::new(header.left() + 2.0, header.top()),
        Pos2::new(header.right() - 2.0, header.bottom() - 1.0),
    );
    let title_color = if selected {
        // `.stage-selector.is-selected .header-title { color: #ffffff }` (`stage-selector.css:65-67`).
        Color32::WHITE
    } else {
        theme.text_primary
    };
    paint_label(
        &painter,
        header_content,
        &rw_i18n::t("gui.stageSelector.stage", "Stage"),
        LabelStyle {
            size: 10.0,
            color: title_color,
            background: header_bg,
            bold: true,
        },
    );

    // 背景サムネイル（最大 64x48、上に 4px のマージン）
    // scratch-gui components/stage-selector/stage-selector.css:85-95
    let mut y = header.bottom() + 4.0;
    let thumb_box =
        Rect::from_min_size(Pos2::new(rect.center().x - 32.0, y), Vec2::new(64.0, 48.0));
    let thumb_inner = thumb_box.shrink(1.0);
    let count = stage.map(|s| s.costumes.len()).unwrap_or(0);
    // `.costume-canvas` is an `<img>` with `width: 100%; max-width: 64px; max-height: 48px` and
    // `box-sizing: border-box` (`stage-selector.css:85-95`), so the 64x48 box keeps a 1px border and
    // the browser fits the costume into the 62x46 content box *preserving its aspect ratio*. A 4:3
    // stage backdrop therefore paints 61.33x46 with a 0.33px margin on each side, not a stretched
    // 62x46 (the reference's `.costume-canvas` is exactly 64x48 at 1204,509).
    //
    // The thumbnail texture is rasterized at the content-box size, so `SizedTexture::size` cannot
    // describe the costume; scratch-vm's `costume.size` is optional, so fall back to the dimensions
    // encoded in the thumbnail PNG itself (scratch-vm scales it by `96 / max(w, h)`, so the PNG
    // keeps the source ratio).
    let thumb_key = stage.map(|s| (s.id.clone(), s.current_costume));
    let aspect = stage
        .and_then(|s| s.costumes.get(s.current_costume))
        .and_then(|c| c.size)
        .filter(|[w, h]| *w > 0.0 && *h > 0.0)
        .map(|[w, h]| (w / h) as f32)
        .or_else(|| {
            let key = thumb_key.clone()?;
            thumbnail_aspect_ratio(state.costume_thumbnails.get(&key)?.image.as_deref()?)
        });
    let source = stage.and_then(|s| thumbnails::source(state, &s.id, s.current_costume));
    if source.is_none() {
        painter.rect_filled(thumb_inner, CornerRadius::same(3), theme.ui_tertiary);
    }
    // `box-shadow: inset 0 0 4px $shadow` (`stage-selector.css:92`, `$shadow` = `rgba(0,0,0,0.15)`).
    // The shadow sits behind the replaced image content (stage-selector.jsx:83-88).
    // Gaussian blur (blur=4px -> sigma=2px) integrates to alpha ~15, 9, 4 at 1, 2, 3px inset.
    for (inset, alpha) in [(1.0_f32, 15_u8), (2.0, 9), (3.0, 4)] {
        painter.rect_stroke(
            thumb_box.shrink(inset),
            (4.0 - inset).max(1.0),
            Stroke::new(1.0, Color32::from_black_alpha(alpha)),
            StrokeKind::Inside,
        );
    }
    if let Some(source) = source {
        // Fit the costume inside the 62x46 content box, as Chromium does for the `<img>`.
        // `thumbnails::load` is the only path that understands the raw-RGBA costume thumbnails
        // (`bytes://costume-thumb/…`); egui's own loaders would try to decode them as an image.
        match thumbnails::load(ui.ctx(), source, thumb_inner) {
            Ok(egui::load::TexturePoll::Ready { texture }) => {
                let fitted = fitted_thumbnail_rect(thumb_inner, texture.size, aspect);
                painter.image(
                    texture.id,
                    fitted,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                // A textured mesh is rasterized without feathering (egui only antialiases path
                // shapes), so the fitted rect's sub-pixel margin would snap outward and paint a
                // fully opaque edge column. Blend the panel behind the thumbnail over the partial
                // columns/rows to reproduce the browser's edge coverage: at the canonical 4:3
                // backdrop that is the 0.33px margin the reference paints at 1205/1206 and
                // 1265/1266.
                blend_fractional_margins(&painter, fitted, card_bg);
            }
            Ok(egui::load::TexturePoll::Pending { .. }) => {
                ui.ctx().request_repaint();
            }
            Err(_) => {}
        }
    }
    painter.rect(
        thumb_box,
        4.0,
        Color32::TRANSPARENT,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    // scratch-gui components/stage-selector/stage-selector.css:77-83 (margin: 0.75rem 0 0.25rem; font-size: 0.6rem = 9.6px)
    y = thumb_box.bottom() + 12.0;
    let backdrops_label = rw_i18n::t("gui.stageSelector.backdrops", "Backdrops");
    // The plain text node in scratch-gui components/stage-selector/stage-selector.jsx:90-96
    // uses normal HTML whitespace (stage-selector.css:77-83). Haitian Creole's "Fon "
    // must be measured without its trailing space before centering the label.
    let backdrops_label = backdrops_label
        .split(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    // `.label` sets only `text-align: center` (stage-selector.css:77-83), so the HTML label keeps
    // the default `white-space: normal`: a long translation such as Odia
    // `ପୃଷ୍ଠପଟ(ବେକଡ୍ରପ) ଗୁଡିକ` wraps onto a second line instead of being ellipsized.
    let label_width = (rect.width() - 4.0).max(1.0);
    let backdrops_layout = rw_theme::text::layout(
        ui.ctx(),
        &backdrops_label,
        rw_theme::text::TextStyle::gui(9.6),
        rw_theme::text::Overflow::WrapWord(label_width),
    );
    let backdrops_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 2.0, y),
        Vec2::new(label_width, backdrops_layout.size.y),
    );
    paint_label_layout(
        &painter,
        backdrops_rect,
        &backdrops_layout,
        LabelStyle {
            size: 9.6,
            color: theme.text_primary,
            background: card_bg,
            bold: false,
        },
        &backdrops_label,
    );
    // scratch-gui components/stage-selector/stage-selector.css:70-74,78 (label margin-bottom: 4px; count padding-top: 0.3rem = 4.8px; font-size: 0.625rem = 10px)
    let count_top = backdrops_rect.bottom() + 4.0 + 0.3 * 16.0;
    let count_text = count.to_string();
    let count_layout = rw_theme::text::layout(
        ui.ctx(),
        &count_text,
        rw_theme::text::TextStyle::gui(10.0),
        rw_theme::text::Overflow::Visible,
    );
    let count_rect = Rect::from_min_size(
        Pos2::new(rect.center().x - count_layout.size.x / 2.0, count_top),
        count_layout.size,
    );
    if !paint_label_tile(
        &painter,
        count_rect,
        &count_layout,
        theme.text_primary,
        card_bg,
    ) {
        draw_text(
            &painter,
            Pos2::new(rect.center().x, count_top),
            Align2::CENTER_TOP,
            &count_text,
            10.0,
            theme.text_primary,
            false,
        );
    }

    // 右下の「背景を選ぶ」ボタン（stage selector は align-items:center なので中央）
    let main_btn = rw_addons::Addons::settings_for(ui.ctx())
        .map_or(MAIN_BUTTON, |s| s.compact().action_menu_button_size);
    let main_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.bottom() - 12.0 - main_btn / 2.0),
        Vec2::splat(main_btn),
    );
    let mut spec = ActionMenuSpec {
        title: rw_i18n::t(
            "gui.spriteSelector.addBackdropFromLibrary",
            "Choose a Backdrop",
        ),
        main_icon: rw_theme::gui_asset!("components/action-menu/icon--backdrop.svg"),
        main_action: rw_core::Command::OpenLibrary {
            kind: rw_core::LibraryKind::Backdrop,
        },
        more: vec![
            MoreButton {
                title: rw_i18n::t("gui.stageSelector.addBackdropFromFile", "Upload Backdrop"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
                action: raw("uploadBackdrop", "{}".to_string()),
            },
            MoreButton {
                title: rw_i18n::t("gui.stageSelector.addBackdropFromSurprise", "Surprise"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--surprise.svg"),
                action: raw("surpriseBackdrop", "{}".to_string()),
            },
            MoreButton {
                title: rw_i18n::t("gui.stageSelector.addBackdropFromPaint", "Paint"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--paint.svg"),
                action: raw("paintNewBackdrop", "{}".to_string()),
            },
            MoreButton {
                title: rw_i18n::t(
                    "gui.spriteSelector.addBackdropFromLibrary",
                    "Choose a Backdrop",
                ),
                icon: rw_theme::gui_asset!("components/action-menu/icon--search.svg"),
                action: rw_core::Command::OpenLibrary {
                    kind: rw_core::LibraryKind::Backdrop,
                },
            },
        ],
        tooltip_place: if rw_i18n::is_rtl() {
            TooltipPlace::Right
        } else {
            TooltipPlace::Left
        },
    };
    super::action_menu::apply_hd_upload(ui.ctx(), "backdrop", &mut spec);
    super::action_menu::apply_default(ui.ctx(), "backdrop", &mut spec);
    action_menu::show(ui, id.with("add"), main_rect, &spec, state, rt, theme);

    if let Some(id) = stage_id.as_ref().filter(|_| visible_rect.is_positive()) {
        state.block_drop_targets.push((
            id.clone(),
            [
                visible_rect.min.x,
                visible_rect.min.y,
                visible_rect.max.x,
                visible_rect.max.y,
            ],
        ));
    }
    if let Some(start) = paint_start {
        widgets::transform_target_paint(
            ui.painter(),
            start,
            rect.center(),
            egui::lerp(1.0..=widgets::RAISED_HOVER_SCALE, scale_progress),
            0.0,
            // No ancestor of the stage selector sets `overflow`, so the scaled card shows its
            // rounded top over the stage (stage-selector.css:107-109).
            ui.ctx().content_rect(),
        );
    }

    if asset_drop_hover {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius {
                nw: (radius + 1.0) as u8,
                ne: (radius + 1.0) as u8,
                sw: 0,
                se: 0,
            },
            Stroke::new(2.0, theme.looks_secondary),
            StrokeKind::Outside,
        );
        if ui
            .ctx()
            .input(|i| i.pointer.button_released(PointerButton::Primary))
            && let Some(asset) = dragging_asset
            && let Some(stage_id) = stage_id.as_deref()
        {
            let method = match asset.kind {
                crate::backpack::Kind::Costume => Some("shareCostumeToTarget"),
                crate::backpack::Kind::Sound => Some("shareSoundToTarget"),
                _ => None,
            };
            if let Some(method) = method {
                rt.send(raw(
                    method,
                    serde_json::json!([asset.index, stage_id]).to_string(),
                ));
                widgets::trigger_received_blocks_glow(ui.ctx(), stage_id);
                DragAndDrop::clear_payload(ui.ctx());
                widgets::clear_drag_preview(ui.ctx());
                ui.ctx().request_repaint();
            }
        }
    }

    if response.clicked()
        && let Some(id) = stage_id
    {
        rt.send(Command::SetEditingTarget { id });
    }
}

/// How to paint one of the stage selector's text labels.
struct LabelStyle {
    size: f32,
    color: Color32,
    /// The opaque surface behind the glyphs. Chromium only uses LCD (subpixel) coverage over an
    /// opaque background, which is what the reference HTML labels get (`stage-selector.css:42,47`
    /// `.header` / `.label` / `.count` all sit on `$ui-white` or `$looks-secondary`).
    background: Color32,
    bold: bool,
}

/// Centre `text` in `rect`, preferring Chromium's LCD rasterizer over `background`.
///
/// Falls back to the grayscale `widgets::draw_text_truncated` painter for native builds and when no
/// tile can be allocated.
fn paint_label(painter: &egui::Painter, rect: Rect, text: &str, label: LabelStyle) {
    let style = rw_theme::text::TextStyle::gui(label.size);
    let style = if label.bold { style.bold() } else { style };
    let layout = rw_theme::text::layout(
        painter.ctx(),
        text,
        style,
        rw_theme::text::Overflow::Ellipsis(rect.width()),
    );
    let position = Pos2::new(
        (rect.center().x - layout.size.x / 2.0).max(rect.left()),
        rect.center().y - layout.size.y / 2.0,
    );
    let line_box = Rect::from_min_size(position, layout.size);
    if paint_label_tile(painter, line_box, &layout, label.color, label.background) {
        return;
    }
    widgets::draw_text_truncated(painter, rect, text, label.size, label.color, label.bold);
}

/// Centre an already-laid-out (possibly multi-line) label in `rect`.
///
/// Same LCD-on-opaque fallback chain as [`paint_label`], but the caller owns the layout so it can
/// pick the wrapping mode (`Overflow::WrapWord`) and size the rect to the resulting line count.
/// `.label { text-align: center }` (`stage-selector.css:77-83`) centres each wrapped line on its
/// own width, so every line gets its own tile rather than one left-aligned tile for the block.
fn paint_label_layout(
    painter: &egui::Painter,
    rect: Rect,
    layout: &rw_theme::text::TextLayout,
    label: LabelStyle,
    text: &str,
) {
    if layout.lines.len() <= 1 {
        let position = Pos2::new(
            (rect.center().x - layout.size.x / 2.0).max(rect.left()),
            rect.center().y - layout.size.y / 2.0,
        );
        let line_box = Rect::from_min_size(position, layout.size);
        if paint_label_tile(painter, line_box, layout, label.color, label.background) {
            return;
        }
        widgets::draw_text_truncated(painter, rect, text, label.size, label.color, label.bold);
        return;
    }
    let top = rect.center().y - layout.size.y / 2.0;
    let mut line_top = top;
    for line in &layout.lines {
        let line_box = Rect::from_min_size(
            Pos2::new(rect.center().x - line.width / 2.0, line_top),
            Vec2::new(line.width, line.height),
        );
        let single = rw_theme::text::TextLayout {
            lines: vec![line.clone()],
            size: Vec2::new(line.width, line.height),
            line_height: line.height,
            baseline: line.baseline,
            elided: false,
            style: layout.style,
        };
        if !paint_label_tile(painter, line_box, &single, label.color, label.background) {
            widgets::draw_text_truncated(
                painter,
                line_box,
                &line.text,
                label.size,
                label.color,
                label.bold,
            );
        }
        line_top += line.height;
    }
}

/// Rasterize one label line box with the antialiasing mode the reference HTML label gets at this
/// workspace zoom.
///
/// Chromium paints `stage-selector.css` labels on the opaque `.header` / `.label` / `.count`
/// surfaces with LCD (subpixel) coverage, and drops to grayscale coverage as soon as a zoomed-in
/// workspace switches the page out of LCD text mode (`rw_theme::text::lcd_text_enabled`). The
/// grayscale tile below keeps the label's exact sub-pixel origin; `rw_theme::text::paint`'s shared
/// grayscale painter snaps every run to a quarter-pixel phase grid, which biases glyph edges by up
/// to 0.125px and is measurable in the `stage_selector` region at workspace zoom >= 2.0.
///
/// Returns `false` when no tile can be built and the caller must use the painter fallback.
#[cfg(target_arch = "wasm32")]
fn paint_label_tile(
    painter: &egui::Painter,
    rect: Rect,
    layout: &rw_theme::text::TextLayout,
    color: Color32,
    background: Color32,
) -> bool {
    if rw_theme::text::paint_opaque(painter.ctx(), painter, rect, layout, color, background)
        .is_some()
    {
        return true;
    }
    grayscale_label::paint(painter, rect, layout, color, background).is_some()
}

/// Native builds have no browser text rasterizer; `widgets::draw_text_truncated` paints instead.
#[cfg(not(target_arch = "wasm32"))]
fn paint_label_tile(
    _painter: &egui::Painter,
    _rect: Rect,
    _layout: &rw_theme::text::TextLayout,
    _color: Color32,
    _background: Color32,
) -> bool {
    false
}

/// Grayscale label tile drawn at the label's exact sub-pixel origin.
///
/// Mirrors `rw_theme::text::opaque` (the LCD tile) with one difference: the 2D context keeps its
/// default non-opaque surface, which is what makes Chromium rasterize the glyphs with grayscale
/// coverage instead of LCD fringes. The tile is pre-filled with the opaque panel colour, so the
/// uploaded texture stays fully opaque and reproduces `glyph * coverage + panel * (1 - coverage)`.
#[cfg(target_arch = "wasm32")]
mod grayscale_label {
    use egui::{
        Color32, Pos2, Rect, TextureHandle, TextureOptions, Vec2, cache::FramePublisher, pos2,
    };
    use wasm_bindgen::JsCast as _;
    use web_sys::{CanvasRenderingContext2d, ContextAttributes2d, HtmlCanvasElement};

    type TileCache = FramePublisher<LabelKey, TextureHandle>;

    /// A distinct key type keeps this tile cache out of `rw_theme`'s LCD tile bucket.
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct LabelKey(egui::Id);

    pub(super) fn paint(
        painter: &egui::Painter,
        rect: Rect,
        layout: &rw_theme::text::TextLayout,
        foreground: Color32,
        background: Color32,
    ) -> Option<()> {
        if background.a() != u8::MAX || rect.is_negative() || !rect.is_finite() {
            return None;
        }
        let ppp = painter.pixels_per_point();
        let min = rect.min.to_vec2() * ppp;
        let max = rect.max.to_vec2() * ppp;
        let tile = Rect::from_min_max(
            pos2(min.x.floor(), min.y.floor()),
            pos2(max.x.ceil(), max.y.ceil()),
        );
        let size = [tile.width() as usize, tile.height() as usize];
        if size.contains(&0)
            || size.into_iter().max()? > painter.ctx().input(|i| i.max_texture_side)
        {
            return None;
        }
        // `layout` is laid out from its line-box top-left, so the offset only carries the sub-pixel
        // phase of `rect` inside the integer-aligned tile -- exactly what the reference HTML label
        // keeps and what a quarter-pixel phase grid cannot.
        let offset = rect.min.to_vec2() * ppp - tile.min.to_vec2();
        let font = layout.style.canvas_font();
        let rtl = rw_i18n::is_rtl();
        let mut id = egui::Id::new((
            "rw-stage-selector-grayscale-label",
            font.clone(),
            rtl,
            foreground,
            background,
            size,
            ppp.to_bits(),
            offset.x.to_bits(),
            offset.y.to_bits(),
        ));
        for line in &layout.lines {
            id = id.with((&line.text, line.baseline.to_bits(), line.height.to_bits()));
        }
        let ctx = painter.ctx();
        let key = LabelKey(id);
        let cached = ctx.memory_mut(|mem| mem.caches.cache::<TileCache>().get(&key).cloned());
        let texture = match cached {
            Some(texture) => texture,
            None => {
                let [width, height] = size.map(|edge| edge as u32);
                let image = rasterize(
                    width, height, ppp, offset, &font, rtl, layout, foreground, background,
                )?;
                ctx.load_texture("stage selector text", image, TextureOptions::NEAREST)
            }
        };
        ctx.memory_mut(|mem| mem.caches.cache::<TileCache>().set(key, texture.clone()));
        let to_points = |point: Pos2| (point.to_vec2() / ppp).to_pos2();
        painter.image(
            texture.id(),
            Rect::from_min_max(to_points(tile.min), to_points(tile.max)),
            Rect::from_min_max(Pos2::ZERO, Vec2::splat(1.0).to_pos2()),
            Color32::WHITE,
        );
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn rasterize(
        width: u32,
        height: u32,
        ppp: f32,
        offset: Vec2,
        font: &str,
        rtl: bool,
        layout: &rw_theme::text::TextLayout,
        foreground: Color32,
        background: Color32,
    ) -> Option<egui::ColorImage> {
        let document = web_sys::window()?.document()?;
        let canvas = document
            .create_element("canvas")
            .ok()?
            .dyn_into::<HtmlCanvasElement>()
            .ok()?;
        canvas.set_width(width);
        canvas.set_height(height);
        let attributes = ContextAttributes2d::new();
        // A non-opaque surface keeps Chromium on grayscale coverage; `alpha: false` (the LCD tile)
        // is what turns subpixel fringes on.
        attributes.set_alpha(true);
        // An explicit `willReadFrequently` keeps the same rasterizer across repeated readbacks.
        attributes.set_will_read_frequently(true);
        let ctx = canvas
            .get_context_with_context_options("2d", &attributes)
            .ok()??
            .dyn_into::<CanvasRenderingContext2d>()
            .ok()?;
        let css_color = |color: Color32| {
            let [r, g, b, a] = color.to_srgba_unmultiplied();
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        };
        ctx.set_fill_style_str(&css_color(background));
        ctx.fill_rect(0.0, 0.0, f64::from(width), f64::from(height));
        let ppp = f64::from(ppp);
        ctx.set_transform(ppp, 0.0, 0.0, ppp, f64::from(offset.x), f64::from(offset.y))
            .ok()?;
        ctx.set_font(font);
        set_direction(&ctx, rtl);
        ctx.set_text_align("left");
        ctx.set_text_baseline("alphabetic");
        ctx.set_fill_style_str(&css_color(foreground));
        let mut line_top = 0.0;
        for line in &layout.lines {
            ctx.fill_text(&line.text, 0.0, line_top + f64::from(line.baseline))
                .ok()?;
            line_top += f64::from(line.height);
        }
        let data = ctx
            .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
            .ok()?;
        Some(egui::ColorImage::from_rgba_unmultiplied(
            [width as usize, height as usize],
            &data.data().0,
        ))
    }

    fn set_direction(ctx: &CanvasRenderingContext2d, rtl: bool) {
        use wasm_bindgen::prelude::wasm_bindgen;
        #[wasm_bindgen]
        extern "C" {
            type CanvasDirectionExt;
            #[wasm_bindgen(method, setter = direction)]
            fn set_direction(this: &CanvasDirectionExt, value: &str);
        }
        ctx.unchecked_ref::<CanvasDirectionExt>()
            .set_direction(if rtl { "rtl" } else { "ltr" });
    }
}

/// Blend `background` over the partial pixel columns/rows of a painted image.
///
/// egui rasterizes `painter.image` as a four-vertex mesh, which has no edge feathering, so a
/// fractional image edge is drawn as a fully opaque pixel. Chromium instead blends the image with
/// whatever is behind it by the exact sub-pixel coverage, which is what the reference `<img>`
/// does at `.costume-canvas` (`stage-selector.css:85-95`). Overlaying `background` at the missing
/// coverage reproduces `image * coverage + background * (1 - coverage)`.
fn blend_fractional_margins(painter: &egui::Painter, fitted: Rect, background: Color32) {
    let mut blend = |rect: Rect, coverage: f32| {
        if coverage <= 0.0005 {
            return;
        }
        let alpha = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
        let [r, g, b, _] = background.to_srgba_unmultiplied();
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(r, g, b, alpha),
        );
    };
    let left = fitted.left().floor();
    if fitted.left() > left {
        blend(
            Rect::from_min_max(
                Pos2::new(left, fitted.top().floor()),
                Pos2::new(left + 1.0, fitted.bottom().ceil()),
            ),
            fitted.left() - left,
        );
    }
    let right = fitted.right().floor();
    if fitted.right() > right {
        blend(
            Rect::from_min_max(
                Pos2::new(right, fitted.top().floor()),
                Pos2::new(right + 1.0, fitted.bottom().ceil()),
            ),
            1.0 - (fitted.right() - right),
        );
    }
    let top = fitted.top().floor();
    if fitted.top() > top {
        blend(
            Rect::from_min_max(
                Pos2::new(fitted.left().ceil(), top),
                Pos2::new(fitted.right().floor(), top + 1.0),
            ),
            fitted.top() - top,
        );
    }
    let bottom = fitted.bottom().floor();
    if fitted.bottom() > bottom {
        blend(
            Rect::from_min_max(
                Pos2::new(fitted.left().ceil(), bottom),
                Pos2::new(fitted.right().floor(), bottom + 1.0),
            ),
            1.0 - (fitted.bottom() - bottom),
        );
    }
}

/// Width / height ratio from a PNG's `IHDR` chunk, if it is a well-formed PNG.
///
/// The host rasterizes costume thumbnails with `scale = size / max(width, height)`
/// (`web/assets.js` `thumbnailRaster`), so the raster keeps the costume's aspect ratio even when
/// `costume.size` is unavailable. The RGBA image carries its own pixel size, so the ratio is just
/// `width / height`.
fn thumbnail_aspect_ratio(image: &rw_core::ThumbnailImage) -> Option<f32> {
    if image.width == 0 || image.height == 0 {
        return None;
    }
    Some(image.width as f32 / image.height as f32)
}

/// Fit a backdrop thumbnail inside `box_rect` preserving its aspect ratio.
///
/// TurboWarp renders the backdrop as `<img class="costume-canvas">` with
/// `width: 100%; max-width: 64px; max-height: 48px` (`stage-selector.css:85-95`), so the browser
/// scales the costume to fit the 62x46 content box and keeps the leftover margin. A 4:3 stage
/// backdrop therefore lands at 61.33x46 instead of being stretched to 62x46.
///
/// The thumbnail texture itself is rasterized at the content-box size (`Image::load_for_size`), so
/// `natural` cannot describe the costume ratio; `aspect` (from scratch-vm's `costume.size`) does.
/// When no costume ratio is known the texture ratio is used, falling back to the full content box.
fn fitted_thumbnail_rect(box_rect: Rect, natural: Vec2, aspect: Option<f32>) -> Rect {
    let ratio = aspect
        .filter(|ratio| ratio.is_finite() && *ratio > 0.0)
        .or_else(|| (natural.x > 0.0 && natural.y > 0.0).then(|| natural.x / natural.y));
    let Some(ratio) = ratio else {
        return box_rect;
    };
    let size = if box_rect.width() / ratio <= box_rect.height() {
        // Width-limited: the costume is wide relative to the box.
        Vec2::new(box_rect.width(), box_rect.width() / ratio)
    } else {
        // Height-limited: the costume is tall relative to the box.
        Vec2::new(box_rect.height() * ratio, box_rect.height())
    };
    Rect::from_center_size(box_rect.center(), size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_core::{Costume, Target};

    #[test]
    fn stage_selector_places_header_thumbnail_and_backdrops_labels() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState {
            targets: vec![Target {
                id: "stage".into(),
                name: "Stage".into(),
                is_stage: true,
                costumes: vec![Costume {
                    name: "backdrop1".into(),
                    ..Costume::default()
                }],
                ..Target::default()
            }],
            ..Default::default()
        };
        let mut rt = rw_bridge::NullRuntime::default();
        let rect = Rect::from_min_size(Pos2::new(1200.0, 462.0), Vec2::new(72.0, 258.0));
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            show(ui, rect, Some(0), false, &mut state, &mut rt, &theme);
        });
        let texts: Vec<(String, Rect)> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::epaint::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect();
        let saw_thumb_border = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                egui::epaint::Shape::Rect(r)
                    if r.rect == Rect::from_min_size(Pos2::new(1204.0, 509.0), Vec2::new(64.0, 48.0))
                        && r.stroke == Stroke::new(1.0, theme.ui_black_transparent)
            )
        });
        out.drop_without_applying_deltas();

        assert!(
            saw_thumb_border,
            "Expected 64x48 backdrop thumbnail border at (1204, 509)"
        );
        assert!(texts.iter().any(|(t, _)| t == "Stage"));
        let (_, backdrops_rect) = texts
            .iter()
            .find(|(t, _)| t == "Backdrops")
            .expect("Expected 'Backdrops' label");
        let (_, count_rect) = texts
            .iter()
            .find(|(t, _)| t == "1")
            .expect("Expected backdrop count '1'");
        assert!(
            backdrops_rect.top() >= 568.0 && backdrops_rect.top() <= 571.0,
            "Expected 'Backdrops' near y=569, got {backdrops_rect:?}"
        );
        assert!(
            count_rect.top() > backdrops_rect.bottom(),
            "Expected backdrop count below 'Backdrops', got {count_rect:?} vs {backdrops_rect:?}"
        );
    }

    #[test]
    fn thumbnail_aspect_ratio_reads_the_raster_size() {
        // The host rasterizes thumbnails at `size / max(w, h)`, so a 480x360 backdrop becomes a
        // 96x72 raster and the ratio survives.
        let raster = |width: u32, height: u32| rw_core::ThumbnailImage {
            width,
            height,
            rgba: std::sync::Arc::from(Vec::<u8>::new()),
        };

        assert_eq!(thumbnail_aspect_ratio(&raster(96, 72)), Some(4.0 / 3.0));
        assert_eq!(thumbnail_aspect_ratio(&raster(96, 96)), Some(1.0));
        assert_eq!(thumbnail_aspect_ratio(&raster(48, 96)), Some(0.5));

        // A zero-sized raster must not claim a ratio (and must not divide by zero).
        assert_eq!(thumbnail_aspect_ratio(&raster(0, 72)), None);
        assert_eq!(thumbnail_aspect_ratio(&raster(96, 0)), None);
    }

    #[test]
    fn backdrop_thumbnail_preserves_aspect_ratio_inside_content_box() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // 62x46 content box = the 64x48 `.costume-canvas` box minus its 1px border
        // (scratch-gui components/stage-selector/stage-selector.css:85-95).
        let content = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(62.0, 46.0));
        // The thumbnail texture is rasterized at the content-box size, so its own ratio is useless.
        let stretched = Vec2::new(62.0, 46.0);

        // A 4:3 stage backdrop must keep its ratio and centre inside the box, like the `<img>`.
        let fitted = fitted_thumbnail_rect(content, stretched, Some(480.0 / 360.0));
        assert!(
            (fitted.height() - 46.0).abs() < 1e-3,
            "4:3 backdrop should be height-limited, got {fitted:?}"
        );
        assert!(
            (fitted.width() - 46.0 * 4.0 / 3.0).abs() < 1e-3,
            "4:3 backdrop should stay 61.33px wide, got {fitted:?}"
        );
        assert!(
            (fitted.center() - content.center()).length() < 1e-3,
            "backdrop should be centred in the content box, got {fitted:?}"
        );

        // A tall costume is height-limited too: 46/400 < 62/100.
        let tall = fitted_thumbnail_rect(content, stretched, Some(100.0 / 400.0));
        assert!(
            (tall.height() - 46.0).abs() < 1e-3,
            "tall costume should be height-limited, got {tall:?}"
        );
        assert!(
            (tall.width() - 46.0 * 100.0 / 400.0).abs() < 1e-3,
            "tall costume should keep its ratio (11.5px wide), got {tall:?}"
        );

        // A very wide costume is width-limited instead (62/800 < 46/100).
        let wide = fitted_thumbnail_rect(content, stretched, Some(800.0 / 100.0));
        assert!(
            (wide.width() - 62.0).abs() < 1e-3,
            "wide costume should be width-limited, got {wide:?}"
        );
        assert!(
            (wide.height() - 62.0 * 100.0 / 800.0).abs() < 1e-3,
            "wide costume should keep its ratio (7.75px tall), got {wide:?}"
        );

        // Square backdrops are height-limited (46 < 62).
        let square = fitted_thumbnail_rect(content, stretched, Some(1.0));
        assert!(
            (square.height() - 46.0).abs() < 1e-3,
            "square should be height-limited, got {square:?}"
        );
        assert!(
            (square.width() - 46.0).abs() < 1e-3,
            "square should stay square, got {square:?}"
        );

        // Without a costume ratio the texture ratio is used: a 62x46 texture already fills the box.
        let from_texture = fitted_thumbnail_rect(content, Vec2::new(62.0, 46.0), None);
        assert!(
            (from_texture.width() - 62.0).abs() < 1e-3
                && (from_texture.height() - 46.0).abs() < 1e-3,
            "texture ratio fallback should fill the 62x46 box, got {from_texture:?}"
        );
        // A taller texture fallback is height-limited, like the costume ratio path.
        let tall_texture = fitted_thumbnail_rect(content, Vec2::new(31.0, 46.0), None);
        assert!(
            (tall_texture.height() - 46.0).abs() < 1e-3
                && (tall_texture.width() - 31.0).abs() < 1e-3,
            "31x46 texture fallback should keep its ratio, got {tall_texture:?}"
        );
        let fallback = fitted_thumbnail_rect(content, Vec2::ZERO, None);
        assert_eq!(
            fallback, content,
            "degenerate size should return the content box"
        );
        // Signed, zero and negative ratios must also fall back instead of panicking.
        assert_eq!(
            fitted_thumbnail_rect(content, Vec2::ZERO, Some(0.0)),
            content,
            "zero ratio should return the content box"
        );
    }
}
