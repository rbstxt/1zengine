//! ターゲットペインとアセット一覧で共有する描画ヘルパー。
//!
//! 数値はすべて TurboWarp の CSS（`reference/scratch-gui/src/components/...`）から取っている。
//! scratch-gui は `1rem = 16px`、`box-sizing: border-box`。

use std::borrow::Cow;

use egui::emath::GuiRounding;
use egui::load::Bytes;
use egui::{
    Align2, Color32, CornerRadius, ImageSource, Key, Margin, Painter, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2,
};
use rw_bridge::Runtime;
use rw_core::Command;
use rw_theme::{
    Accent, REM, TextInput, Theme,
    text::{self, Overflow, TextStyle},
};

// ---------------------------------------------------------------------------
// CSS の数値
// ---------------------------------------------------------------------------

pub const MAIN_BUTTON: f32 = 2.75 * REM; // 44px
pub const MORE_BUTTON: f32 = 2.25 * REM; // 36px

/// `.input-small` の幅 (3rem)。
pub const INPUT_SMALL_WIDTH: f32 = 3.0 * REM;
/// `.sprite-input` の幅 (8rem)。
pub const SPRITE_NAME_WIDTH: f32 = 8.0 * REM;
/// `.larger-input input` の幅 (4rem)。
pub const LARGER_INPUT_WIDTH: f32 = 4.0 * REM;
/// `.toggle-buttons .button` の一辺。
pub const TOGGLE_SIZE: f32 = 34.0;

// ---------------------------------------------------------------------------
// 色
// ---------------------------------------------------------------------------

/// `hsla(0, 42%, 51%, 1)` など、アクセントごとの `looks-secondary-dark`。
pub fn looks_secondary_dark(theme: &Theme) -> Color32 {
    match theme.accent {
        Accent::Red | Accent::Rainbow => Color32::from_rgb(0xB7, 0x4E, 0x4E),
        Accent::Purple => Color32::from_rgb(0x71, 0x4E, 0xB6),
        Accent::Blue => Color32::from_rgb(0x33, 0x73, 0xCC),
    }
}

/// アクションのホバー色。red/rainbow アクセントだけ `hsla(10, 85%, 65%, 1)`。
pub fn extensions_primary(theme: &Theme) -> Color32 {
    match theme.accent {
        Accent::Red | Accent::Rainbow => Color32::from_rgb(0xF2, 0x73, 0x5A),
        _ => Color32::from_rgb(0x0F, 0xBD, 0x8C),
    }
}

// `$input-background` と `$assets-background` はライトテーマでは白。

/// CSS の `filter: grayscale(100%)`（Rec.601）。
#[allow(dead_code)]
pub fn grayscale(color: Color32) -> Color32 {
    let l = 0.299 * color.r() as f32 + 0.587 * color.g() as f32 + 0.114 * color.b() as f32;
    let l = l.round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l, l, l)
}

/// `$ui-black-transparent`（15% の黒）。
pub fn black_transparent(theme: &Theme) -> Color32 {
    theme.ui_black_transparent
}

/// `$looks-transparent`（アクセント 35%）。テーマ側の値を使う。
pub fn looks_transparent(theme: &Theme) -> Color32 {
    theme.looks_transparent
}

pub fn looks_light_transparent(theme: &Theme) -> Color32 {
    theme.looks_light_transparent
}

// ---------------------------------------------------------------------------
// テキスト
// ---------------------------------------------------------------------------

pub fn draw_text(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    value: &str,
    size: f32,
    color: Color32,
    bold: bool,
) {
    let style = TextStyle::gui(size);
    text::paint_aligned(
        painter,
        pos,
        align,
        value,
        if bold { style.bold() } else { style },
        color,
    );
}

pub fn draw_text_truncated(
    painter: &Painter,
    rect: Rect,
    value: &str,
    size: f32,
    color: Color32,
    bold: bool,
) {
    draw_text_truncated_on(painter, rect, value, size, color, bold, None);
}

/// `draw_text_truncated` for a label that sits on a known opaque fill.
///
/// The reference draws these labels as HTML on an opaque panel (`.sprite-info`, `label.css`,
/// `input.css`), so Blink paints them with LCD (subpixel) coverage. Passing the panel colour
/// routes the run through `text::paint_opaque` and reproduces the coloured glyph fringes; it
/// falls back to the grayscale painter when the tile cannot be built (native, zoomed-in workspace
/// where the reference also drops LCD).
pub fn draw_text_truncated_on(
    painter: &Painter,
    rect: Rect,
    value: &str,
    size: f32,
    color: Color32,
    bold: bool,
    background: Option<Color32>,
) {
    let style = TextStyle::gui(size);
    let layout = text::cached_gui_layout(
        painter.ctx(),
        value,
        if bold { style.bold() } else { style },
        Overflow::Ellipsis(rect.width()),
    );
    let position = Pos2::new(
        (rect.center().x - layout.size.x / 2.0).max(rect.left()),
        rect.center().y - layout.size.y / 2.0,
    );
    #[cfg(target_arch = "wasm32")]
    if let Some(background) = background
        && text::paint_opaque(
            painter.ctx(),
            painter,
            Rect::from_min_size(position, layout.size),
            &layout,
            color,
            background,
        )
        .is_some()
    {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = background;
    layout.paint(painter, position, color);
}

// ---------------------------------------------------------------------------
// アイコン
// ---------------------------------------------------------------------------

/// `tw-recolor` と同じく `#855CD6`（旧 looks-secondary）をアクセント色に置き換える。
/// 白いアイコン（action-menu / asset-panel）は `gui_asset!` をそのまま使う。
pub fn recolored_svg(bytes: &'static [u8], name: &str, color: Color32) -> ImageSource<'static> {
    recolored_svg_from(bytes, name, "#855CD6", color)
}

/// Replace all occurrences (case-insensitive) of `from_hex` (e.g. `"#575E75"`) in an inline SVG
/// with `color`, used to emulate CSS `$filter-icon-gray` / `tw-recolor` without raster tint artifacts.
pub fn recolored_svg_from(
    bytes: &'static [u8],
    name: &str,
    from_hex: &str,
    color: Color32,
) -> ImageSource<'static> {
    // URI に `#` を入れるとフラグメント扱いになるので、色は # 抜きで入れる。
    let hex = format!("{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
    let source = std::str::from_utf8(bytes).unwrap_or_default();
    let recolored = source
        .replace(&from_hex.to_ascii_uppercase(), &format!("#{hex}"))
        .replace(&from_hex.to_ascii_lowercase(), &format!("#{hex}"));
    ImageSource::Bytes {
        uri: Cow::Owned(format!("bytes://recolor/{name}-{hex}.svg")),
        bytes: Bytes::Shared(recolored.into_bytes().into()),
    }
}

/// 元の縦横比を保ったまま `rect` に収める。
#[allow(dead_code)]
pub fn paint_image_contained(ui: &Ui, rect: Rect, source: ImageSource<'static>) {
    paint_image_contained_in(ui.painter(), rect, source);
}

/// 指定 `painter` のクリップ領域内で縦横比を保ったまま `rect` に収める。
pub fn paint_image_contained_in(painter: &Painter, rect: Rect, source: ImageSource<'static>) {
    paint_image_contained_with_shadow(painter, rect, source, false);
}

/// 選択・ホバー時の 0 0 2px rgba(0,0,0,0.15) シルエットドロップシャドウ付き描画。
pub fn paint_image_contained_with_shadow(
    painter: &Painter,
    rect: Rect,
    source: ImageSource<'static>,
    shadow: bool,
) {
    // Costume thumbnails arrive as raw RGBA, so they go through `thumbnails::load`, which
    // understands `bytes://costume-thumb/…`; every other source is handled there too.
    match super::thumbnails::load(painter.ctx(), source, rect) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            if texture.size.x <= 0.0 || texture.size.y <= 0.0 {
                return;
            }
            let scale = (rect.width() / texture.size.x)
                .min(rect.height() / texture.size.y)
                .min(1.0);
            let dst = Rect::from_center_size(rect.center(), texture.size * scale);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            if shadow {
                painter.image(
                    texture.id,
                    dst.expand(1.0),
                    uv,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 38),
                );
            }
            painter.image(texture.id, dst, uv, Color32::WHITE);
        }
        // The image loaders wake egui when asynchronous decoding finishes.
        Ok(egui::load::TexturePoll::Pending { .. }) | Err(_) => {}
    }
}

/// 枠にぴったり（アスペクト比は無視）。
pub fn paint_icon(ui: &Ui, rect: Rect, source: ImageSource<'static>) {
    paint_icon_in(ui.painter(), rect, source);
}

/// ブラウザが `<img>` を置くのと同じく、アイコンの描画矩形をデバイスピクセル境界へ丸める。
///
/// Chromium は画像の描画矩形の min/max をそれぞれ丸めるため、中央揃えで
/// 半ピクセルに落ちたアイコン（34px ボタン内の 16px、`calc(2rem + 2px)` 枠内の
/// 18px）でもラスタライズ結果は等倍で描かれる。
fn icon_pixel_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    rect.round_to_pixels(pixels_per_point)
}

/// 指定 `painter` のクリップ領域内で枠にぴったり描く。
pub fn paint_icon_in(painter: &Painter, rect: Rect, source: ImageSource<'static>) {
    // ブラウザは `<img>` の描画矩形をデバイスピクセル境界へ丸める。Chromium は
    // 矩形の min/max をそれぞれ `round()` するので、参照実装のアイコンは常に
    // ラスタライズ結果が等倍で置かれる（例: 34px のトグルボタン内で 16x16 の
    // `icon--show.svg` は内容ボックス 837..870 の中央 845.5 に置かれ、描画は
    // 846 に丸められた等倍 16px。`light_en` 参照の目玉アイコンは x847 が
    // 被覆 0.745、848..849 が 1.0 の等倍パターンになる）。
    // 小数座標のまま描くと、rasterize 済み SVG がバイリニア再サンプリングされて
    // 輪郭が 1px にじむ（同アイコンが x846.5..849.5 に広がる）ので、同じ丸めを
    // `egui::Image::paint_at` と同様に適用する。
    let rect = icon_pixel_rect(rect, painter.pixels_per_point());
    let image = egui::Image::new(source);
    match image.load_for_size(painter.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            painter.image(
                texture.id,
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        // The image loaders wake egui when asynchronous decoding finishes.
        Ok(egui::load::TexturePoll::Pending { .. }) | Err(_) => {}
    }
}

// ---------------------------------------------------------------------------
// BufferedInput
// ---------------------------------------------------------------------------

/// `components/forms/input.css` の見た目。
#[derive(Clone, Copy)]
pub struct InputStyle {
    pub width: f32,
    pub centered: bool,
}

impl InputStyle {
    pub const NORMAL: Self = Self {
        width: SPRITE_NAME_WIDTH,
        centered: false,
    };
    pub const SMALL: Self = Self {
        width: INPUT_SMALL_WIDTH,
        centered: true,
    };
    pub const LARGER: Self = Self {
        width: LARGER_INPUT_WIDTH,
        ..Self::SMALL
    };
}

pub struct InputEvents {
    /// Enter かフォーカス喪失で確定した文字列。
    pub submitted: Option<String>,
    pub entered: bool,
    pub escaped: bool,
    pub focus_gained: bool,
    pub clicked: bool,
}

#[derive(Clone, Default)]
struct BufferedState {
    value: String,
    dirty: bool,
    was_focused: bool,
    last_display: String,
}

/// フォーカスが外れるか Enter で `submitted` を返す入力欄。
///
/// `display` は編集していないときに表示する値（数値欄は丸めた文字列を渡す）。
/// 編集中の文字列は egui の一時データに保持する。
#[allow(clippy::too_many_arguments)]
pub fn buffered_input(
    ui: &mut Ui,
    id: egui::Id,
    rect: Rect,
    display: &str,
    placeholder: &str,
    style: InputStyle,
    disabled: bool,
    theme: &Theme,
) -> InputEvents {
    let currently_focused = ui.memory(|m| m.has_focus(id));
    let had_focus_last = ui.memory(|m| m.had_focus_last_frame(id));
    let expected_display = if disabled { "" } else { display };
    let mut state = ui
        .data_mut(|d| d.get_temp::<BufferedState>(id))
        .unwrap_or_else(|| BufferedState {
            value: expected_display.to_owned(),
            dirty: false,
            was_focused: false,
            last_display: expected_display.to_owned(),
        });
    let preserve_buffer = currently_focused || had_focus_last || state.was_focused;
    if !preserve_buffer {
        if state.last_display != expected_display
            && let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), id)
        {
            edit_state.clear_undoer();
            egui::TextEdit::store_state(ui.ctx(), id, edit_state);
        }
        state.value = expected_display.to_owned();
        state.last_display = expected_display.to_owned();
        state.dirty = false;
    }

    // Escape はバッファを元に戻し、フォーカスを維持する（Reference TurboWarp 準拠）。
    // TextEdit が Escape を受けてフォーカスを外す前にキーを消費する。
    let escaped = !disabled
        && currently_focused
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    if escaped {
        state.value = expected_display.to_owned();
        state.dirty = false;
        if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), id) {
            edit_state.clear_undoer();
            let len = state.value.chars().count();
            edit_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(len),
                )));
            egui::TextEdit::store_state(ui.ctx(), id, edit_state);
        }
        ui.ctx().request_repaint();
    }

    let mut stepped = false;
    if !disabled
        && currently_focused
        && !escaped
        && let Some(settings) = rw_addons::Addons::settings_for(ui.ctx())
        && settings.step_number(ui, &mut state.value)
    {
        stepped = true;
        state.dirty = true;
        if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), id) {
            let len = state.value.chars().count();
            edit_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(len),
                )));
            egui::TextEdit::store_state(ui.ctx(), id, edit_state);
        }
        ui.ctx().request_repaint();
    }

    let clicked_outside = !disabled
        && currently_focused
        && ui.input(|i| i.pointer.primary_pressed())
        && !ui.rect_contains_pointer(rect);
    // scratch-gui components/forms/buffered-input-hoc.jsx:23-35,46-48.
    // Enter submits and blurs. Tab and Shift+Tab submit the field giving up focus.
    let (entered, tab_blur) = if !disabled && currently_focused {
        ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Tab)))
    } else {
        (false, false)
    };

    let mut input = TextInput::singleline(&mut state.value, theme);
    if style.centered {
        input = input.small();
    } else if rw_i18n::is_rtl() {
        input = input.right_aligned(true);
    }
    input = if disabled {
        // forms/input.css:4-12,44-49; sprite-info.jsx:96-100,122-126,150-154.
        // The stage's empty name and coordinate fields display browser placeholders.
        input
            .hint_text_styled(placeholder, TextStyle::gui(10.0).bold())
            // Chromium html.css:573-575 (input placeholder color).
            .hint_color(Color32::from_gray(117))
            .hint_alpha(1.0)
    } else {
        input.hint_text(placeholder)
    };
    let response = ui.put(
        rect,
        input.id(id).width(rect.width()).interactive(!disabled),
    );

    if response.changed() {
        if state.value.contains(['\r', '\n']) {
            state.value.retain(|c| c != '\r' && c != '\n');
        }
        state.dirty = true;
    }

    // 入力欄の余白（丸い端）をクリックしてもフォーカスする。
    if !disabled
        && ui.rect_contains_pointer(rect)
        && ui.input(|i| i.pointer.primary_clicked())
        && !response.has_focus()
    {
        response.request_focus();
    }

    if (entered || clicked_outside) && response.has_focus() {
        response.surrender_focus();
    }
    let blurred = response.lost_focus()
        || clicked_outside
        || tab_blur
        || (state.was_focused && !response.has_focus());
    let mut submitted = None;
    if !disabled && !escaped && (entered || blurred || stepped) && state.dirty {
        submitted = Some(state.value.clone());
        state.dirty = false;
        if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), id) {
            edit_state.clear_undoer();
            egui::TextEdit::store_state(ui.ctx(), id, edit_state);
        }
    }
    if submitted.is_some() && !stepped {
        state.value = expected_display.to_owned();
        state.last_display = state.value.clone();
    }
    state.was_focused = response.has_focus();
    ui.data_mut(|d| d.insert_temp(id, state));

    InputEvents {
        focus_gained: response.gained_focus(),
        clicked: response.clicked(),
        submitted,
        entered,
        escaped,
    }
}

/// 数値欄の表示文字列（scratch-gui と同じく四捨五入）。
pub fn rounded(value: f64) -> String {
    format!("{}", value.round() as i64)
}

/// `Label`（`forms/label.css`）。入力欄の左に置く 10px のラベル。
pub fn draw_label(
    painter: &Painter,
    right_x: f32,
    center_y: f32,
    text: &str,
    theme: &Theme,
    secondary: bool,
) {
    // scratch-gui components/forms/label.css:20-38 & components/sprite-info/sprite-info.css:9
    // `.input-label` and `.input-label-secondary` both render in opaque `$text-primary`.
    let style = TextStyle::gui(10.0);
    let style = if secondary { style } else { style.bold() };
    // The label sits on the opaque `.sprite-info` panel, so paint it through Chromium's LCD
    // rasterizer like the reference HTML label does (`sprite-info.css:6` `$ui-white`).
    #[cfg(target_arch = "wasm32")]
    {
        let layout = text::layout(painter.ctx(), text, style, text::Overflow::Visible);
        let position = Pos2::new(right_x - layout.size.x, center_y - layout.size.y / 2.0);
        if text::paint_opaque(
            painter.ctx(),
            painter,
            Rect::from_min_size(position, layout.size),
            &layout,
            theme.text_primary,
            theme.ui_white,
        )
        .is_some()
        {
            return;
        }
    }
    draw_text(
        painter,
        Pos2::new(right_x, center_y),
        Align2::RIGHT_CENTER,
        text,
        10.0,
        theme.text_primary,
        !secondary,
    );
}

/// ラベルの幅（右マージン 8px を除く）。
pub fn label_width(ui: &Ui, text: &str, secondary: bool) -> f32 {
    let style = TextStyle::gui(10.0);
    text::measure(ui.ctx(), text, if secondary { style } else { style.bold() }).x
}

// ---------------------------------------------------------------------------
// ToggleButtons
// ---------------------------------------------------------------------------

pub struct ToggleButton {
    /// ブラウザの `title` 属性相当（スクリーンリーダー / ツールチップ用）。
    pub title: String,
    pub icon: ImageSource<'static>,
    pub selected: bool,
}

/// `components/toggle-buttons`。34x34 のボタンを横に並べ、外側の角だけ丸める。
/// `buttons` is in visual left-to-right order. The returned index uses that same order.
#[allow(clippy::too_many_arguments)]
pub fn toggle_buttons(
    ui: &mut Ui,
    rect: Rect,
    buttons: &[ToggleButton],
    icon_size: f32,
    disabled: bool,
    theme: &Theme,
    focus: Option<usize>,
    rtl: bool,
) -> Option<usize> {
    let mut clicked = None;
    let mut focused = None;
    let painter = ui.painter().with_clip_rect(rect);
    // scratch-gui components/toggle-buttons/toggle-buttons.css:41-50 (`:focus::before`
    // is inset by -1px, so the outline may paint one pixel outside the row).
    let focus_painter = ui.painter().with_clip_rect(rect.expand(1.0));
    let stroke = Stroke::new(1.0, black_transparent(theme));
    for (i, button) in buttons.iter().enumerate() {
        let b = Rect::from_min_size(
            Pos2::new(rect.left() + i as f32 * TOGGLE_SIZE, rect.top()),
            Vec2::new(TOGGLE_SIZE, TOGGLE_SIZE),
        );
        let id = ui.make_persistent_id(("toggle", rect.left() as i32, rect.top() as i32, i));
        if focus == Some(i) && !disabled {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let response = ui.interact(
            b,
            id,
            if disabled {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        // scratch-gui components/toggle-buttons/toggle-buttons.jsx:19-26 (title).
        let response = if disabled {
            response
        } else {
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&button.title)
        };
        // A real click focuses the button like a DOM `<button>` does
        // (scratch-gui components/toggle-buttons/toggle-buttons.css:41-50).
        if !disabled && response.clicked() {
            response.request_focus();
        }
        let last = i + 1 == buttons.len();
        let corner_radius = CornerRadius {
            nw: if i == 0 { 4 } else { 0 },
            sw: if i == 0 { 4 } else { 0 },
            ne: if last { 4 } else { 0 },
            se: if last { 4 } else { 0 },
        };
        // scratch-gui components/toggle-buttons/toggle-buttons.css:13,32-39,69-81
        // A button keeps `border: 1px solid` on every side; `.button:not(:last-child)` drops the
        // inline-end border, which the `[dir="rtl"]` rule flips. `buttons` is in visual
        // left-to-right order, so the DOM-last button (the one that keeps both borders) is the
        // visual *left* button in RTL.
        let left_border = !rtl || i == 0;
        let right_border = rtl || last;
        let inner_b = Rect::from_min_max(
            Pos2::new(
                b.left() + if left_border { 1.0 } else { 0.0 },
                b.top() + 1.0,
            ),
            Pos2::new(
                b.right() - if right_border { 1.0 } else { 0.0 },
                b.bottom() - 1.0,
            ),
        );
        // CSS paints the pressed background under the translucent border
        // (scratch-gui components/toggle-buttons/toggle-buttons.css:13,69-81).
        if !disabled && response.is_pointer_button_down_on() {
            painter.rect_filled(b, corner_radius, looks_transparent(theme));
        } else if button.selected {
            painter.rect_filled(b, corner_radius, looks_light_transparent(theme));
        }
        if !disabled && ui.memory(|memory| memory.has_focus(id)) {
            focused = Some(i);
        }
        let icon_rect = Rect::from_center_size(inner_b.center(), Vec2::splat(icon_size));
        paint_icon(ui, icon_rect, button.icon.clone());
        let key_activated = response.has_focus()
            && ui.input(|input| input.key_pressed(Key::Space) || input.key_pressed(Key::Enter));
        if (response.clicked() || key_activated) && !disabled {
            clicked = Some(i);
        }
    }
    // 外枠は全体で 1 つの角丸矩形（最初と最後の外側の角だけ丸い）。
    // scratch-gui components/toggle-buttons/toggle-buttons.css:13,32-39,53-65
    painter.rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);
    // scratch-gui components/toggle-buttons/toggle-buttons.css:41-65:
    // `:focus::before` is absolutely positioned against the padding box with
    // `-1px` offsets, so it covers the button's border box and extends one
    // pixel past the missing inline-end border of each non-last DOM button.
    if let Some(i) = focused {
        let last = i + 1 == buttons.len();
        let b = Rect::from_min_size(
            Pos2::new(rect.left() + i as f32 * TOGGLE_SIZE, rect.top()),
            Vec2::new(TOGGLE_SIZE, TOGGLE_SIZE),
        );
        focus_painter.rect_stroke(
            Rect::from_min_max(
                b.min - Vec2::new(if rtl && i != 0 { 1.0 } else { 0.0 }, 0.0),
                Pos2::new(
                    b.right() + if !rtl && !last { 1.0 } else { 0.0 },
                    b.bottom(),
                ),
            ),
            CornerRadius {
                nw: if i == 0 { 4 } else { 0 },
                sw: if i == 0 { 4 } else { 0 },
                ne: if last { 4 } else { 0 },
                se: if last { 4 } else { 0 },
            },
            Stroke::new(1.0, theme.looks_secondary),
            StrokeKind::Inside,
        );
    }
    for i in 1..buttons.len() {
        // Paint the 1px border over its owner's background. The boundary between visual button
        // `i-1` and `i` is always at `left + i*TOGGLE_SIZE`, so the divider occupies the same
        // device column in both directions; the old RTL `-0.5` shifted it a pixel left, which is
        // what the report saw as "the left/right halves differ slightly" (bug #7). `+0.5` centres
        // the 1px band on that whole column (LTR was already correct).
        let x = rect.left() + i as f32 * TOGGLE_SIZE + 0.5;
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + 1.0),
                Pos2::new(x, rect.bottom() - 1.0),
            ],
            stroke,
        );
    }
    clicked
}

// ---------------------------------------------------------------------------
// コンテキストメニュー
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct ContextMenuItem {
    pub label: String,
    pub dangerous: bool,
    pub bordered: bool,
    pub command: Command,
    /// When `Some`, clicking returns `MenuResult::Local(tag)` without dispatching `command`.
    pub local_action: Option<String>,
}

impl ContextMenuItem {
    pub fn local(label: impl Into<String>, bordered: bool, action: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            dangerous: false,
            bordered,
            command: Command::Raw {
                method: String::new(),
                args_json: String::new(),
            },
            local_action: Some(action.into()),
        }
    }

    pub fn local_dangerous(
        label: impl Into<String>,
        bordered: bool,
        action: impl Into<String>,
    ) -> Self {
        Self {
            dangerous: true,
            ..Self::local(label, bordered, action)
        }
    }
}

#[derive(Clone)]
pub enum MenuResult {
    Command(Command),
    Local(String),
}

#[derive(Clone)]
struct OpenContextMenu {
    pos: Pos2,
    pass: u64,
    items: Vec<ContextMenuItem>,
}

pub fn open_context_menu(ui: &Ui, id: egui::Id, pos: Pos2, items: Vec<ContextMenuItem>) {
    // `data_mut` の中から Context を触るとデッドロックするので先に取る。
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| {
        d.insert_temp(
            id,
            OpenContextMenu {
                pos: pos + Vec2::new(0.0, 2.0),
                pass,
                items,
            },
        )
    });
}

/// 開いていればメニューを描く。クリックされたコマンドはここで送る。
#[allow(dead_code)]
pub fn show_context_menu(
    ui: &Ui,
    id: egui::Id,
    theme: &Theme,
    rt: &mut dyn Runtime,
) -> Option<Command> {
    match show_context_menu_ext(ui, id, theme, rt) {
        Some(MenuResult::Command(cmd)) => Some(cmd),
        _ => None,
    }
}

/// ローカルアクション専用のコンテキストメニューを描く（Backpack など Runtime を持たない呼び出し側向け）。
pub fn show_context_menu_local(ui: &Ui, id: egui::Id, theme: &Theme) -> Option<String> {
    match show_context_menu_inner(ui, id, theme, None) {
        Some(MenuResult::Local(action)) => Some(action),
        _ => None,
    }
}

/// 開いていればメニューを描く。通常コマンドは送信し、ローカルアクションはそのまま返す。
pub fn show_context_menu_ext(
    ui: &Ui,
    id: egui::Id,
    theme: &Theme,
    rt: &mut dyn Runtime,
) -> Option<MenuResult> {
    show_context_menu_inner(ui, id, theme, Some(rt))
}

/// Error function used by the Gaussian CSS shadow falloff.
///
/// Abramowitz & Stegun 7.1.26: `erf(x) ≈ 1 - 1 / (1 + a1|x| + ... + a6|x|^6)^16`, with
/// |error| < 1.5e-7, far below one 8-bit alpha step. `core` has no `erf`, and this only feeds
/// shadow bands. Shared with the menu bar dropdowns (`menu_bar/dropdown.rs`), which reproduce
/// `components/menu/menu.css:12`'s shadow with the same model.
pub(crate) fn erf(x: f32) -> f32 {
    const A: [f32; 6] = [
        0.070_523_076,   // Abramowitz & Stegun 7.1.26 a1 = 0.0705230784
        0.042_282_01,    // a2 = 0.0422820123
        0.009_270_527,   // a3 = 0.0092705272
        0.000_152_014_3, // a4 = 0.0001520143
        0.000_276_567_2, // a5 = 0.0002765672
        0.000_043_063_8, // a6 = 0.0000430638
    ];
    let ax = x.abs();
    let poly =
        1.0 + ax * (A[0] + ax * (A[1] + ax * (A[2] + ax * (A[3] + ax * (A[4] + ax * A[5])))));
    let value = 1.0 - 1.0 / poly.powi(16);
    if x < 0.0 { -value } else { value }
}

/// The layer Chromium composites beneath `.context-menu` (context-menu.css:5-14): the CSS
/// `box-shadow` and the `$ui-white` background, both of which the frame's own shape paints wrong.
///
/// CSS Gaussian blurring uses a standard deviation of half the blur radius (CSS Backgrounds 3 §7.1:
/// the blur radius is "twice the standard deviation"), so the composite alpha at a distance `t`
/// beyond the spread-inflated border box is `A * Phi(-t / sigma)`. `epaint::Shadow` cannot express
/// that: it paints the blur beneath the whole widget rect, darkening the interior and the border.
///
/// The background must also be painted here, over the *whole* border box: `background-clip`
/// defaults to `border-box`, so CSS puts the translucent `$ui-black-transparent` border on top of
/// the menu's own white. egui insets a rect's fill behind an `Inside` stroke instead
/// (epaint `tessellator.rs`: `stroke_and_fill_path` shifts the path in by half the stroke width
/// before both filling and stroking), leaving the 1px ring over whatever is behind the menu — the
/// asset tiles, which made the border `rgb(197,197,197)`/`rgb(185,185,185)` instead of 217.
///
/// The shadow bands come first so the opaque background covers any inward antialiasing they shed.
fn context_menu_underlay(border_box: Rect, corner: f32, theme: &Theme) -> Shape {
    // scratch-gui components/context-menu/context-menu.css:14 (box-shadow: 0px 0px 5px 1px $shadow)
    const BLUR: f32 = 5.0;
    const SPREAD: f32 = 1.0;
    let sigma = BLUR / 2.0;
    let alpha = f32::from(theme.shadow.a()) / 255.0;
    // At 15% alpha the falloff rounds to nothing five px past the spread edge.
    let bands = 5;
    let mut shapes = Vec::with_capacity(bands + 1);
    for k in (1..=bands).rev() {
        // Pixel `k` beyond the border box spans `[edge + k - 1, edge + k]`, so its centre sits
        // `k - 0.5` px out and `k - 0.5 - SPREAD` px beyond the spread-inflated shadow edge.
        let d = k as f32 - 0.5 - SPREAD;
        // `Phi(-d / sigma) = 0.5 * (1 + erf(-d / (sigma * sqrt 2)))`.
        let a = (alpha * 0.5 * (1.0 - erf(d / (sigma * std::f32::consts::SQRT_2))) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        if a == 0 {
            continue;
        }
        // An `Inside` 1px stroke on `expand(k)` occupies exactly pixel band `k`.
        shapes.push(Shape::rect_stroke(
            border_box.expand(k as f32),
            CornerRadius::same((corner + k as f32).round() as u8),
            Stroke::new(1.0, Color32::from_black_alpha(a)),
            StrokeKind::Inside,
        ));
    }
    // `background-color: $ui-white` (context-menu.css:12) over the whole border box.
    shapes.push(Shape::rect_filled(
        border_box,
        CornerRadius::same(corner.round() as u8),
        theme.ui_white,
    ));
    Shape::Vec(shapes)
}

fn show_context_menu_inner(
    ui: &Ui,
    id: egui::Id,
    theme: &Theme,
    rt: Option<&mut dyn Runtime>,
) -> Option<MenuResult> {
    let menu = ui.data(|d| d.get_temp::<OpenContextMenu>(id))?;
    let ctx = ui.ctx().clone();
    let mut selected: Option<MenuResult> = None;
    let rtl = rw_i18n::is_rtl();
    // scratch-gui components/context-menu/context-menu.css:5-14,20-22,32-37.
    let style = TextStyle::gui(13.6);
    let item_padding = Vec2::new(12.0, 8.0);
    let border = 1.0;
    let menu_padding = 5.0;
    let items: Vec<_> = menu
        .items
        .iter()
        .map(|item| {
            let layout = text::layout(&ctx, &item.label, style, Overflow::Ellipsis(250.0 - 24.0));
            let height = layout.size.y + item_padding.y * 2.0 + f32::from(u8::from(item.bordered));
            (item, layout, height)
        })
        .collect();
    let text_width = items
        .iter()
        .map(|(_, layout, _)| layout.size.x)
        .fold(0.0_f32, f32::max);
    let width = (text_width + item_padding.x * 2.0).max(130.0 - border * 2.0);
    let height =
        items.iter().map(|(_, _, height)| height).sum::<f32>() + 2.0 * (menu_padding + border);
    let screen = ctx.content_rect();
    let clamped_x = menu
        .pos
        .x
        .min((screen.right() - width - 4.0).max(screen.left() + 4.0))
        .max(screen.left() + 4.0);
    let clamped_y = if menu.pos.y + height > screen.bottom() {
        (menu.pos.y - height).max(screen.top())
    } else {
        menu.pos.y.max(screen.top())
    };
    // `.context-menu` (context-menu.css:5-14) is `min-width: 130px; padding: 5px 0;
    // border: 1px solid $ui-black-transparent; border-radius: 4px; box-shadow: 0 0 5px 1px $shadow`.
    // The `Frame` below draws its 1px `Inside` stroke around the content box, so its widget rect is
    // the reference's border box (`[76,143,130,109]`, with the first item at `[77,149,128,32]`).
    let area = egui::Area::new(id.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(clamped_x.round(), clamped_y.round()))
        .show(&ctx, |ui| {
            ui.set_min_width(width);
            // Reserve the slot *before* the frame so the shadow and the background land beneath
            // the frame's border and beneath the items.
            let underlay = ui.painter().add(Shape::Noop);
            let menu = egui::Frame::NONE
                .fill(theme.ui_white)
                .stroke(Stroke::new(1.0, black_transparent(theme)))
                .corner_radius(4.0)
                .inner_margin(Margin {
                    left: 0,
                    right: 0,
                    top: 5,
                    bottom: 5,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (item, layout, height) in &items {
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::new(width, *height), Sense::click());
                        if response.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            let bg = if item.dangerous {
                                theme.error_primary
                            } else {
                                theme.looks_secondary
                            };
                            ui.painter().rect_filled(rect, 0.0, bg);
                        }
                        if item.bordered {
                            let y = rect.top() + border / 2.0;
                            ui.painter().line_segment(
                                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                                Stroke::new(border, black_transparent(theme)),
                            );
                        }
                        let color = if response.hovered() {
                            Color32::WHITE
                        } else {
                            theme.text_primary
                        };
                        let y =
                            rect.top() + item_padding.y + if item.bordered { border } else { 0.0 };
                        let pos = if rtl {
                            Pos2::new(rect.right() - item_padding.x - layout.size.x, y)
                        } else {
                            Pos2::new(rect.left() + item_padding.x, y)
                        };
                        layout.paint(ui.painter(), pos, color);
                        if response.clicked() {
                            selected = Some(match &item.local_action {
                                Some(action) => MenuResult::Local(action.clone()),
                                None => MenuResult::Command(item.command.clone()),
                            });
                        }
                    }
                });
            // `response.rect` is the frame's widget rect, i.e. the outside of the 1px stroke.
            ui.painter().set(
                underlay,
                context_menu_underlay(menu.response.rect, 4.0, theme),
            );
        });
    let menu_rect = area.response.rect;
    let pass = ctx.cumulative_pass_nr();
    if let Some(result) = selected {
        if let (MenuResult::Command(command), Some(rt)) = (&result, rt) {
            rt.send(command.clone());
        }
        ui.data_mut(|d| d.remove::<OpenContextMenu>(id));
        return Some(result);
    }
    // 開いたフレームのクリックでは閉じない。
    if pass > menu.pass {
        let pressed_outside = ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .interact_pos()
                    .map(|p| !menu_rect.expand(2.0).contains(p))
                    .unwrap_or(false)
        });
        if pressed_outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
            ui.data_mut(|d| d.remove::<OpenContextMenu>(id));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// ツールチップ（react-tooltip の solid テーマ）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TooltipPlace {
    Left,
    Right,
}

/// ボタンの脇にツールチップを描く。`rect` は対象ボタン。
pub fn draw_tooltip(ui: &Ui, rect: Rect, text: &str, place: TooltipPlace, theme: &Theme) {
    if text.is_empty() {
        return;
    }
    let ctx = ui.ctx().clone();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique(("rw_tooltip", rect.left() as i32, rect.top() as i32)),
    ));
    let layout = text::layout(&ctx, text, TextStyle::gui(13.0), Overflow::Visible);
    let padding = Vec2::new(21.0, 8.0);
    let size = layout.size + padding * 2.0;
    let arrow = 8.0_f32;
    let gap = 10.0_f32;
    let mut body = match place {
        TooltipPlace::Left => Rect::from_min_size(
            Pos2::new(rect.left() - gap - size.x, rect.center().y - size.y / 2.0),
            size,
        ),
        TooltipPlace::Right => Rect::from_min_size(
            Pos2::new(rect.right() + gap, rect.center().y - size.y / 2.0),
            size,
        ),
    };
    let screen = ctx.content_rect().shrink(4.0);
    if body.left() < screen.left() {
        body = body.translate(Vec2::new(screen.left() - body.left(), 0.0));
    }
    if body.right() > screen.right() {
        body = body.translate(Vec2::new(screen.right() - body.right(), 0.0));
    }
    if body.top() < screen.top() {
        body = body.translate(Vec2::new(0.0, screen.top() - body.top()));
    }
    if body.bottom() > screen.bottom() {
        body = body.translate(Vec2::new(0.0, screen.bottom() - body.bottom()));
    }
    let bg = extensions_primary(theme);
    let border = Color32::from_black_alpha(26);
    let shadow = egui::epaint::Shadow {
        offset: [0, 0],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(64),
    };
    painter.add(shadow.as_shape(body, CornerRadius::same(4)));

    // 矢印（端の中央にアンカーした 8x8 の 45 度回転正方形）
    let arrow_y = rect.center().y.clamp(
        body.top() + 8.0,
        (body.bottom() - 8.0).max(body.top() + 8.0),
    );
    let center = match place {
        TooltipPlace::Left => Pos2::new(body.right(), arrow_y),
        TooltipPlace::Right => Pos2::new(body.left(), arrow_y),
    };
    let r = arrow * 0.5 * std::f32::consts::SQRT_2;
    let diamond = |radius: f32| {
        vec![
            Pos2::new(center.x - radius, center.y),
            Pos2::new(center.x, center.y - radius),
            Pos2::new(center.x + radius, center.y),
            Pos2::new(center.x, center.y + radius),
        ]
    };
    painter.add(egui::Shape::convex_polygon(
        diamond(r),
        bg,
        Stroke::new(1.0, border),
    ));
    painter.rect(body, 4.0, bg, Stroke::new(1.0, border), StrokeKind::Inside);
    // 境界線の継ぎ目を隠すため内側のひし形を塗り直す。
    painter.add(egui::Shape::convex_polygon(
        diamond((r - 1.0).max(1.0)),
        bg,
        Stroke::NONE,
    ));
    layout.paint(&painter, body.min + padding, Color32::WHITE);
}

// ---------------------------------------------------------------------------
// トップレベル DragLayer（`components/drag-layer/drag-layer.css`）
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct DragPreview {
    pub source: Option<ImageSource<'static>>,
    pub label: String,
    pub tint: Option<Color32>,
}

fn drag_preview_id() -> egui::Id {
    egui::Id::unique("rw-drag-layer-preview")
}

pub fn set_drag_preview(ctx: &egui::Context, preview: DragPreview) {
    ctx.data_mut(|d| d.insert_temp(drag_preview_id(), preview));
}

pub fn clear_drag_preview(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<DragPreview>(drag_preview_id()));
}

/// True while the user is actively dragging an item out of the Backpack.
pub fn is_dragging_backpack_item(ctx: &egui::Context) -> bool {
    if !ctx.input(|i| i.pointer.primary_down()) {
        return false;
    }
    ctx.data(|d| {
        d.get_temp::<DragPreview>(drag_preview_id())
            .and_then(|p| p.source)
            .is_some_and(|src| {
                src.uri()
                    .is_some_and(|u| u.starts_with("bytes://backpack/"))
            })
    })
}

/// パネルのクリップ外で最前面にドラッグ中のサムネイルを描く。
pub fn show_drag_layer(ctx: &egui::Context, theme: &Theme) {
    if !ctx.input(|i| i.pointer.primary_down()) {
        clear_drag_preview(ctx);
        return;
    }
    let Some(preview) = ctx.data(|d| d.get_temp::<DragPreview>(drag_preview_id())) else {
        return;
    };
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()))
    else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("rw-drag-layer"),
    ));
    let card = Rect::from_center_size(pos, Vec2::splat(64.0));
    let shadow = egui::epaint::Shadow {
        offset: [5, 5],
        blur: 5,
        spread: 0,
        color: Color32::from_black_alpha(38),
    };
    painter.add(shadow.as_shape(card, CornerRadius::same(8)));
    painter.rect_filled(card, CornerRadius::same(8), theme.ui_white);
    if let Some(tint) = preview.tint {
        painter.rect_filled(card, CornerRadius::same(8), tint);
    }
    if let Some(source) = preview.source {
        paint_image_contained_in(&painter, card.shrink(4.0), source);
    } else if !preview.label.is_empty() {
        draw_text_truncated(
            &painter,
            card.shrink(6.0),
            &preview.label,
            10.0,
            theme.text_primary,
            false,
        );
    }
    painter.rect_stroke(
        card,
        CornerRadius::same(8),
        Stroke::new(2.0, theme.looks_secondary),
        StrokeKind::Inside,
    );
}

// ---------------------------------------------------------------------------
// WP-3B: Block-drag target feedback (`raised` / `wiggle` / `#7fff1e` `receivedBlocks` glow)
// Reference:
// - scratch-gui components/sprite-selector/sprite-selector.css:58-60, 88-122
// - scratch-gui components/stage-selector/stage-selector.css:102-119
// ---------------------------------------------------------------------------

/// `#7fff1e` (`rgb(127, 255, 30)`) from `sprite-selector.css:119-120` & `stage-selector.css:116-117`.
pub const RECEIVED_BLOCKS_GLOW_COLOR: Color32 = Color32::from_rgb(0x7F, 0xFF, 0x1E);
/// `animation: glowing 250ms` (`sprite-selector.css:115`, `stage-selector.css:112`).
const RECEIVED_BLOCKS_GLOW_SECS: f64 = 0.25;
/// `animation-duration: 500ms` (`sprite-selector.css:100`).
const WIGGLE_DURATION_SECS: f64 = 0.50;

#[derive(Clone, Debug)]
struct ReceivedGlow {
    target_id: String,
    started_at: f64,
}

fn drop_feedback_id() -> egui::Id {
    egui::Id::unique("rw_target_drop_feedback")
}

/// Trigger the 250ms `#7fff1e` `receivedBlocks` glow on `target_id`.
pub fn trigger_received_blocks_glow(ctx: &egui::Context, target_id: &str) {
    let started_at = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        d.insert_temp(
            drop_feedback_id(),
            ReceivedGlow {
                target_id: target_id.to_owned(),
                started_at,
            },
        )
    });
    ctx.request_repaint();
}

/// reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:114–122 and
/// reference/scratch-gui/src/components/stage-selector/stage-selector.css:111–119.
pub fn received_blocks_glow_alpha(ctx: &egui::Context, target_id: &str) -> Option<f32> {
    let now = ctx.input(|i| i.time);
    let glow = ctx.data(|d| d.get_temp::<ReceivedGlow>(drop_feedback_id()))?;
    if glow.target_id != target_id {
        return None;
    }
    let progress = ((now - glow.started_at) / RECEIVED_BLOCKS_GLOW_SECS) as f32;
    if progress >= 1.0 {
        return None;
    }
    ctx.request_repaint();
    Some(if progress < 0.10 {
        rw_theme::css_ease(progress / 0.10)
    } else if progress <= 0.90 {
        1.0
    } else {
        1.0 - rw_theme::css_ease((progress - 0.90) / 0.10)
    })
}

/// Paints `box-shadow: 0 0 10px #7fff1e` (`sprite-selector.css:119-120`, `stage-selector.css:116-117`).
pub fn paint_received_blocks_glow(
    painter: &Painter,
    rect: Rect,
    corner_radius: CornerRadius,
    alpha: f32,
) {
    let color = RECEIVED_BLOCKS_GLOW_COLOR.gamma_multiply(alpha);
    let shadow = egui::epaint::Shadow {
        offset: [0, 0],
        blur: 10,
        spread: 0,
        color,
    };
    painter.add(shadow.as_shape(rect, corner_radius));
}

/// Hover is determined by the pointer over the visible tile. The drag SVG
/// itself ignores pointer events (reference/scratch-gui/src/components/blocks/blocks.css:78–85).
pub(super) fn target_hovered(pointer: Option<Pos2>, rect: Rect) -> bool {
    pointer.is_some_and(|p| {
        rect.left() <= p.x && p.x < rect.right() && rect.top() <= p.y && p.y < rect.bottom()
    })
}

/// reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:98–111.
pub(super) fn sprite_wiggle_angle(ctx: &egui::Context, id: egui::Id, hovered: bool) -> f32 {
    let key = id.with("raised-hover-start");
    if !hovered {
        ctx.data_mut(|d| d.remove_temp::<f64>(key));
        return 0.0;
    }
    let now = ctx.input(|i| i.time);
    let start = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    let progress = ((now - start) / WIGGLE_DURATION_SECS) as f32;
    if progress >= 1.0 {
        return 0.0;
    }
    ctx.request_repaint();
    let angles = [3.0_f32, -3.0, 5.0, -2.0, 0.0];
    let segment = progress * (angles.len() - 1) as f32;
    let index = (segment as usize).min(angles.len() - 2);
    // CSS ease-in-out (reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:102).
    let t = super::action_menu::cubic_bezier(0.42, 0.0, 0.58, 1.0, segment - index as f32);
    egui::lerp(angles[index]..=angles[index + 1], t).to_radians()
}

/// `transform: scale(1.05)` on hovered raised targets
/// (reference/scratch-gui/src/components/stage-selector/stage-selector.css:107–109
/// and reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:93–112).
pub(super) const RAISED_HOVER_SCALE: f32 = 1.05;

pub(super) fn target_paint_start(painter: &Painter) -> egui::layers::ShapeIdx {
    painter
        .ctx()
        .graphics_mut(|graphics| graphics.entry(painter.layer_id()).next_idx())
}

/// Transform the card and its contents together around the center of the CSS border box, cut to
/// `clip` (the nearest CSS ancestor with `overflow`).
pub(super) fn transform_target_paint(
    painter: &Painter,
    start: egui::layers::ShapeIdx,
    center: Pos2,
    scale: f32,
    angle: f32,
    clip: Rect,
) {
    painter.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(painter.layer_id());
        let end = list.next_idx();
        let rotation = egui::emath::Rot2::from_angle(angle);
        let transform = egui::emath::TSTransform::new(center.to_vec2() * (1.0 - scale), scale);
        for i in start.0..end.0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |entry| {
                if angle != 0.0 {
                    match &mut entry.shape {
                        egui::Shape::Rect(rect) => {
                            *rect = rect.clone().with_angle_and_pivot(angle, center)
                        }
                        egui::Shape::Mesh(mesh) => {
                            std::sync::Arc::make_mut(mesh).rotate(rotation, center)
                        }
                        egui::Shape::Text(text) => {
                            text.pos = center + rotation * (text.pos - center);
                            text.angle += angle;
                        }
                        _ => {}
                    }
                }
                entry.transform(transform);
                entry.clip_rect = entry.clip_rect.intersect(clip);
            });
        }
    });
}

// ---------------------------------------------------------------------------
// ユーティリティ
// ---------------------------------------------------------------------------

/// JSON 文字列リテラル（引用符込み）。`Command::Raw` の引数を組み立てるのに使う。
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `Command::Raw` を作る。ホストは位置引数の JSON 配列を受け取る（docs/bridge.md）ので、
/// オブジェクト1つだけを渡されたら、それを唯一の引数として配列に包む。
pub fn raw(method: &str, args_json: String) -> Command {
    let args_json = if args_json.trim_start().starts_with('{') {
        format!("[{args_json}]")
    } else {
        args_json
    };
    Command::Raw {
        method: method.to_owned(),
        args_json,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_string_escapes() {
        assert_eq!(json_string("a\"b"), "\"a\\\"b\"");
        assert_eq!(json_string("a\\b"), "\"a\\\\b\"");
        assert_eq!(json_string("a\nb"), "\"a\\nb\"");
    }

    #[test]
    fn grayscale_uses_rec601_weights() {
        assert_eq!(grayscale(Color32::WHITE), Color32::from_rgb(255, 255, 255));
        assert_eq!(grayscale(Color32::BLACK), Color32::from_rgb(0, 0, 0));
    }

    #[test]
    fn rounded_matches_javascript() {
        assert_eq!(rounded(89.5), "90");
        assert_eq!(rounded(-89.5), "-90");
        assert_eq!(rounded(90.4), "90");
    }

    #[test]
    fn icon_rects_snap_to_whole_device_pixels() {
        // Chromium rounds an `<img>` dest rect, so a sprite-info show/hide icon centered
        // on 845.5 inside its 34px button is painted as the crisp 846..862 box
        // (components/toggle-buttons/toggle-buttons.css:13,26-30).
        let half = Rect::from_min_max(Pos2::new(845.5, 528.5), Pos2::new(861.5, 544.5));
        assert_eq!(
            icon_pixel_rect(half, 1.0),
            Rect::from_min_max(Pos2::new(846.0, 529.0), Pos2::new(862.0, 545.0))
        );
        // Whole-pixel rects (the unselected 879..895 icon) are untouched.
        let crisp = Rect::from_min_max(Pos2::new(879.0, 528.0), Pos2::new(895.0, 544.0));
        assert_eq!(icon_pixel_rect(crisp, 1.0), crisp);
        // At 2x device pixels the grid is half a CSS px.
        let hidpi = Rect::from_min_max(Pos2::new(10.2, 20.2), Pos2::new(26.2, 36.2));
        assert_eq!(
            icon_pixel_rect(hidpi, 2.0),
            Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(26.0, 36.0))
        );
    }

    #[test]
    fn context_menu_underlay_matches_css_box_shadow() {
        // `box-shadow: 0px 0px 5px 1px $shadow` (context-menu.css:14) over
        // `background-color: $ui-white` (context-menu.css:12), with
        // `$shadow = hsla(0, 0%, 0%, 0.15)` (lib/themes/gui/light.js:68). Outside the
        // spread-inflated border box the composite alpha is `0.15 * Phi(-(d - 1) / 2.5)`, which the
        // reference paints over white as 233, 239, 245, 249, 252 in the bands 1..=5 px out
        // (`tools/pixeldiff/reference/context-sound/reference.png`, y=170, x=206..210).
        let theme = Theme::default();
        // The reference's border box for `context-sound` is `[76,143,130,109]`
        // (tools/pixeldiff/reference/context-sound/layout.json, `.context-menu`).
        let border_box = Rect::from_min_size(Pos2::new(76.0, 143.0), Vec2::new(130.0, 109.0));
        let shapes = match context_menu_underlay(border_box, 4.0, &theme) {
            Shape::Vec(shapes) => shapes,
            _ => panic!("the underlay must be a shape list"),
        };
        assert_eq!(shapes.len(), 6, "five falloff bands and the background");

        // The background is opaque white over the *whole* border box, so the translucent 1px
        // border composites over it and lands on 217 like the reference. CSS gets there from the
        // default `background-clip: border-box`; egui alone would leave the border ring unfilled.
        let Shape::Rect(background) = shapes.last().expect("the background") else {
            panic!("the last shape must be the background");
        };
        assert_eq!(background.rect, border_box);
        assert_eq!(background.fill, theme.ui_white);
        assert_eq!(background.fill.a(), 255);
        assert!(background.stroke.is_empty());

        // The translucent border over that white is what the reference shows as 217.
        // Bands are emitted outermost first, each covering only the ring *outside* the border box.
        let sigma = 5.0 / 2.0;
        let alpha = 0.15_f32;
        let over_white = [233.0_f32, 239.0, 245.0, 249.0, 252.0];
        for (index, shape) in shapes[..5].iter().enumerate() {
            let k = 5 - index;
            let Shape::Rect(band) = shape else {
                panic!("band {k} must be a rect");
            };
            assert_eq!(
                band.rect,
                border_box.expand(k as f32),
                "band {k} must start at the border box edge and cover exactly one px"
            );
            assert_eq!(band.stroke.width, 1.0);
            assert_eq!(band.stroke_kind, StrokeKind::Inside);
            let d = k as f32 - 0.5 - 1.0;
            let a =
                (alpha * 0.5 * (1.0 - erf(d / (sigma * std::f32::consts::SQRT_2))) * 255.0).round();
            assert_eq!(band.stroke.color, Color32::from_black_alpha(a as u8));
            let want = over_white[k - 1];
            assert!(
                (255.0 - a - want).abs() <= 1.0,
                "band {k}px out: alpha {a} -> {}, reference {want}",
                255.0 - a
            );
        }

        // `erf` must be an odd function and saturate at the tails.
        assert_eq!(erf(0.0), 0.0);
        assert!((erf(0.5) + erf(-0.5)).abs() < 1e-6);
        assert!((erf(6.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn buffered_input_commits_on_click_outside_and_shift_tab() {
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let id = egui::Id::unique("test_buffered_x");
        let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(48.0, 32.0));

        let run = |id, input: egui::RawInput, display: &str| -> InputEvents {
            let mut ev = None;
            ctx.run_ui(input, |ui| {
                ev = Some(buffered_input(
                    ui,
                    id,
                    rect,
                    display,
                    "x",
                    InputStyle::SMALL,
                    false,
                    &theme,
                ));
            })
            .drop_without_applying_deltas();
            ev.unwrap()
        };

        // 1. Focus input and type "42".
        let mut focus_in = egui::RawInput::default();
        focus_in
            .events
            .push(egui::Event::PointerMoved(rect.center()));
        focus_in.events.push(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        run(id, focus_in, "0");
        let mut up_in = egui::RawInput::default();
        up_in.events.push(egui::Event::PointerMoved(rect.center()));
        up_in.events.push(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        run(id, up_in, "0");
        let mut type_42 = egui::RawInput::default();
        type_42.events.push(egui::Event::Key {
            key: Key::Backspace,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        type_42.events.push(egui::Event::Text("42".into()));
        run(id, type_42, "0");

        // Click outside at (450, 300) without pressing Enter -> must submit "42".
        let outside = Pos2::new(450.0, 300.0);
        let mut click_out = egui::RawInput::default();
        click_out.events.push(egui::Event::PointerMoved(outside));
        click_out.events.push(egui::Event::PointerButton {
            pos: outside,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let ev1 = run(id, click_out, "0");
        let ev2 = run(id, egui::RawInput::default(), "0");
        assert_eq!(
            ev1.submitted.or(ev2.submitted).as_deref(),
            Some("42"),
            "buffered_input must commit on click-outside blur"
        );

        // 2. Each keyboard submission flushes once. Tab's direction comes from the key event.
        for (index, (key, modifiers)) in [
            (Key::Tab, egui::Modifiers::SHIFT),
            (Key::Tab, egui::Modifiers::NONE),
            (Key::Enter, egui::Modifiers::NONE),
        ]
        .into_iter()
        .enumerate()
        {
            let field = id.with(index);
            ctx.memory_mut(|mem| mem.request_focus(field));
            run(
                field,
                egui::RawInput {
                    events: vec![egui::Event::Text("-33".into())],
                    ..Default::default()
                },
                "",
            );
            let submitted = run(
                field,
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    }],
                    ..Default::default()
                },
                "",
            );
            assert_eq!(
                submitted.submitted.as_deref(),
                Some("-33"),
                "{key:?} {modifiers:?}"
            );
            assert_eq!(run(field, egui::RawInput::default(), "-33").submitted, None);
        }
    }

    #[test]
    fn block_share_feedback_targets_only_the_recipient_for_the_css_duration() {
        let ctx = egui::Context::default();
        for (time, expected) in [
            (0.0, None),
            (1.0, Some(0.0)),
            (1.1, Some(1.0)),
            (1.25, None),
        ] {
            ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    if time == 1.0 {
                        trigger_received_blocks_glow(ui.ctx(), "sprite");
                    }
                    assert_eq!(received_blocks_glow_alpha(ui.ctx(), "stage"), None);
                    assert_eq!(received_blocks_glow_alpha(ui.ctx(), "sprite"), expected);
                },
            )
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn block_drop_hit_excludes_source_and_gaps_between_tiles() {
        let state = rw_core::AppState {
            editing_target: Some("source".into()),
            block_drop_targets: vec![
                ("source".into(), [0.0, 0.0, 60.0, 60.0]),
                ("sprite".into(), [68.0, 0.0, 128.0, 60.0]),
                ("stage".into(), [136.0, 0.0, 200.0, 140.0]),
            ],
            ..Default::default()
        };
        for (pointer, target) in [
            ([30.0, 30.0], None),
            ([70.0, 30.0], Some("sprite")),
            ([128.0, 30.0], None),
            ([160.0, 80.0], Some("stage")),
            ([200.0, 80.0], None),
        ] {
            assert_eq!(
                state.block_drop_target_at(pointer).map(String::as_str),
                target
            );
        }
        assert!(!target_hovered(None, Rect::EVERYTHING));
    }
}
