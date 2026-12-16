//! モーダルの共通フレーム。`components/modal/modal.css` の 1:1 再現。
//!
//! - オーバーレイ: `$ui-modal-overlay` = `var(--motion-primary-transparent)`
//! - 枠: 白 25% の 4px ボーダー、半径 8px、上から 100px
//! - ヘッダー: 高さ 50px、`$ui-modal-header-background`（= looks-secondary）、白文字 16px
//! - 左右のヘッダー項目は 20rem (320px) で、タイトルは画面中央

use egui::{
    Align2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    emath::GuiRounding, pos2, vec2,
};
use rw_theme::{
    Theme,
    text::{self, Overflow, TextStyle},
};

/// `$library-header-height` = 3.125rem = 50px.
// scratch-gui css/units.css:12, components/modal/modal.css:66
pub const HEADER_HEIGHT: f32 = 50.0;
/// `$space` = 0.5rem = 8px.
// scratch-gui css/units.css:4, components/modal/modal.css:25
pub const SPACE: f32 = 8.0;
/// `.modal-content { border: 4px solid $ui-white-transparent }`.
// scratch-gui components/modal/modal.css:23
pub const BORDER: f32 = 4.0;
/// `.modal-content { margin: 100px auto }`.
// scratch-gui components/modal/modal.css:21
pub const TOP_MARGIN: f32 = 100.0;
/// `@media (max-height: 600px) { .modal-content { margin: 50px auto } }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:18-21
const COMPACT_TOP_MARGIN: f32 = 50.0;
/// `.header-item { padding: 1rem }` = 16px.
// scratch-gui components/modal/modal.css:81
const HEADER_ITEM_PAD: f32 = 16.0;
/// `.close-button.large { width: 1.75rem; height: 1.75rem; }` = 28px.
// scratch-gui components/close-button/close-button.css:36-37
const CLOSE_LARGE_SIZE: f32 = 28.0;
/// `.close-button.large:hover { transform: scale(1.1, 1.1); }`.
// scratch-gui components/close-button/close-button.css:19
const CLOSE_HOVER_SCALE: f32 = 1.1;
/// `.close-button.large { box-shadow: 0 0 0 2px }` / `:hover { box-shadow: 0 0 0 4px }`.
// scratch-gui components/close-button/close-button.css:20,38
const CLOSE_RING_DEFAULT: f32 = 2.0;
const CLOSE_RING_HOVER: f32 = 4.0;
/// `.large .close-icon { width: 0.75rem; height: 0.75rem; }` = 12px.
// scratch-gui components/close-button/close-button.css:64-65
const CLOSE_ICON_HALF: f32 = 6.0;
/// `icon--close.svg` の `stroke-width: 2px` を 12px ボックスへ写像した太さ
/// （viewBox 7.48 単位 -> 12px）。参考画像の X は x 981..988 の 8px 幅。
// scratch-gui components/close-button/icon--close.svg:1
const CLOSE_ICON_STROKE: f32 = 2.0 * 12.0 / 7.48;
/// `.checkbox:focus, .checkbox:active { box-shadow: 0 0 0 3px $looks-transparent }`.
// scratch-gui components/tw-fancy-checkbox/checkbox.css:7,12,19
const CHECKBOX_RADIUS: u8 = 4;
const CHECKBOX_FOCUS_SPREAD: f32 = 3.0;
/// scratch-gui の CSS 変数のうち `rw_theme::Theme` にまだ無いもの。
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub overlay: Color32,
    pub modal_background: Color32,
    pub modal_foreground: Color32,
    pub header_background: Color32,
    pub header_foreground: Color32,
    pub ui_secondary: Color32,
    pub ui_tertiary: Color32,
    pub ui_white: Color32,
    pub input_background: Color32,
    pub ui_white_transparent: Color32,
    pub ui_black_transparent: Color32,
    pub looks_secondary: Color32,
    pub looks_transparent: Color32,
    pub looks_light_transparent: Color32,
    pub text_primary: Color32,
    pub data_primary: Color32,
    pub badge_background: Color32,
    pub badge_border: Color32,
    pub extensions_light: Color32,
    pub extensions_primary: Color32,
    pub extensions_tertiary: Color32,
    pub extensions_transparent: Color32,
    pub error_primary: Color32,
    pub link_color: Color32,
}

pub fn palette(theme: &Theme) -> Palette {
    Palette {
        overlay: theme.ui_modal_overlay,
        modal_background: theme.ui_modal_background,
        modal_foreground: theme.ui_modal_foreground,
        header_background: theme.ui_modal_header_background,
        header_foreground: theme.ui_modal_header_foreground,
        ui_secondary: theme.ui_secondary,
        ui_tertiary: theme.ui_tertiary,
        ui_white: theme.ui_white,
        input_background: theme.input_background,
        ui_white_transparent: theme.ui_white_transparent,
        ui_black_transparent: theme.ui_black_transparent,
        looks_secondary: theme.looks_secondary,
        looks_transparent: theme.looks_transparent,
        looks_light_transparent: theme.looks_light_transparent,
        text_primary: theme.text_primary,
        data_primary: theme.data_primary,
        badge_background: theme.badge_background,
        badge_border: theme.badge_border,
        extensions_light: theme.extensions_light,
        extensions_primary: theme.extensions_primary,
        extensions_tertiary: theme.extensions_tertiary,
        extensions_transparent: theme.extensions_transparent,
        error_primary: theme.error_primary,
        link_color: theme.link_color,
    }
}

/// モーダルの見た目の指定。
pub struct ModalSpec {
    pub title: String,
    /// CSS の `max-width`。ボーダー 4px×2 は外側に足される。
    pub width: Option<f32>,
    /// `.modal-content.full-screen`
    pub fullscreen: bool,
    /// ヘッダー左の「Help」ボタンを出すか（`onHelp`）。
    pub help: bool,
    /// 背景（フルスクリーン時は `$ui-secondary`、通常は白）。
    pub body_fill: Option<Color32>,
    /// 上端の余白。既定は `.modal-content` の `margin-top: 100px`。
    pub top: f32,
    /// `top` をそのまま使う（`@media (max-height: 600px)` の 50px クランプを掛けない）。
    /// 録画ポップアップの `margin-top: 12vh` は `.modal-content` ではなく
    /// `.mediaRecorderPopup` が持つので、tw-settings-modal のクランプは適用されない。
    // scratch-gui addons/addons/mediarecorder/style.css:6
    pub fixed_top: bool,
    /// Whether pressing Escape closes this modal.
    pub close_on_escape: bool,
    // Prompt's CSS uses a content-box width and fixed top margin (prompt.css:4-6, modal.css:20-25).
    prompt_width: Option<f32>,
}

impl ModalSpec {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            width: None,
            fullscreen: false,
            help: false,
            body_fill: None,
            top: TOP_MARGIN,
            fixed_top: false,
            close_on_escape: true,
            prompt_width: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub(super) fn prompt(mut self, content_width: f32) -> Self {
        self.prompt_width = Some(content_width);
        self
    }

    pub fn fullscreen(mut self) -> Self {
        self.fullscreen = true;
        self
    }

    pub fn top(mut self, top: f32) -> Self {
        self.top = top;
        self
    }

    /// `top` をそのまま使う（小窓でも 50px にクランプしない）。
    pub fn fixed_top(mut self) -> Self {
        self.fixed_top = true;
        self
    }

    pub fn close_on_escape(mut self, allow: bool) -> Self {
        self.close_on_escape = allow;
        self
    }
}

/// モーダルの描画結果。
#[allow(dead_code)]
pub struct ModalFrame<R> {
    pub inner: Option<R>,
    /// × / ← / Escape / 背景クリックで閉じる要求があった。
    pub close: bool,
    pub help_clicked: bool,
    /// ヘッダーを除いた本文の領域。
    pub body_rect: Rect,
}

/// 共通フレームを描く。`content` はヘッダーの下に描画する。
pub fn modal<R>(
    ctx: &egui::Context,
    theme: &Theme,
    id: &str,
    spec: &ModalSpec,
    content: impl FnOnce(&mut Ui, Rect) -> R,
) -> ModalFrame<R> {
    let pal = palette(theme);
    let screen = ctx.content_rect();
    let fullscreen = spec.fullscreen;
    let width = if fullscreen {
        screen.width()
    } else if let Some(width) = spec.prompt_width {
        width
    } else {
        (spec.width.unwrap_or(750.0) + BORDER * 2.0).min((screen.width() - BORDER * 2.0).max(120.0))
    };
    let top = if fullscreen {
        0.0
    } else if spec.fixed_top {
        spec.top
    } else if spec.prompt_width.is_none() && screen.height() <= 600.0 {
        spec.top.min(COMPACT_TOP_MARGIN) // scratch-gui components/tw-settings-modal/settings-modal.css:18-21
    } else {
        spec.top
    };

    let area = if fullscreen {
        egui::Modal::default_area(Id::unique(id)).anchor(Align2::LEFT_TOP, Vec2::ZERO)
    } else {
        egui::Modal::default_area(Id::unique(id)).anchor(Align2::CENTER_TOP, vec2(0.0, top))
    };
    // The fixed overlay contains a normal-flow dialog (modal.css:5-29, modal.jsx:17-24).
    // Leave its top margin in place even when the dialog extends below the viewport.
    let area = area.constrain(spec.prompt_width.is_none());
    let frame = if fullscreen {
        egui::Frame::NONE.fill(spec.body_fill.unwrap_or(pal.ui_secondary))
    } else {
        egui::Frame::NONE
            .fill(spec.body_fill.unwrap_or(pal.modal_background))
            .stroke(Stroke::new(BORDER, pal.ui_white_transparent))
            .corner_radius(CornerRadius::same(SPACE as u8))
    };

    let mut close = false;
    let mut help_clicked = false;
    let mut body_rect = Rect::NOTHING;

    let response = egui::Modal::new(Id::unique(id))
        .area(area)
        .frame(frame)
        .backdrop_color(pal.overlay)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(width);
            if fullscreen {
                ui.set_min_height(screen.height());
            }

            let header = if fullscreen {
                // modal.css:32-48,61-71 puts the full-width header at the top of the overlay.
                let rect = Rect::from_min_size(screen.min, vec2(screen.width(), HEADER_HEIGHT));
                ui.advance_cursor_after_rect(rect);
                rect
            } else {
                ui.allocate_exact_size(vec2(ui.available_width(), HEADER_HEIGHT), Sense::hover())
                    .0
            };

            // 上端だけ角を丸める（外枠の半径 8 - border 4 = 4）
            let radius = if fullscreen {
                CornerRadius::ZERO
            } else {
                CornerRadius {
                    nw: 4,
                    ne: 4,
                    sw: 0,
                    se: 0,
                }
            };
            ui.painter()
                .rect_filled(header, radius, pal.header_background);

            let center = pos2(header.center().x, header.center().y.round());

            // タイトル（左右 320px を無視して画面中央に置く）
            // `components/modal/modal.css:100-107` (`.header-item-title { letter-spacing: 0.4px }`).
            let title_style = TextStyle::gui(16.0).letter_spacing(0.4);
            let title_layout = text::layout(
                ui.ctx(),
                &spec.title,
                title_style,
                Overflow::Visible,
            );
            let title_pos = pos2(
                center.x - title_layout.size.x / 2.0,
                // modal.css:78-82 centers the line box in the header. Blink pixel-snaps
                // the baseline when painting the centered inline text.
                if fullscreen {
                    let top = header.center().y - title_layout.size.y / 2.0;
                    let baseline = title_layout.lines.first().map_or(0.0, |line| line.baseline);
                    (top + baseline).round_to_pixels(ui.pixels_per_point()) - baseline
                } else {
                    (center.y - title_layout.size.y / 2.0).round()
                },
            );
            // `.header` has the opaque `$ui-modal-header-background` fill, so Blink paints the
            // title with LCD (subpixel) coverage; `paint_opaque` reproduces its fringes.
            #[cfg(target_arch = "wasm32")]
            if text::paint_opaque(
                ui.ctx(),
                ui.painter(),
                Rect::from_min_size(title_pos, title_layout.size),
                &title_layout,
                pal.header_foreground,
                pal.header_background,
            )
            .is_some()
            {
                // 描画済み
            } else {
                title_layout.paint(ui.painter(), title_pos, pal.header_foreground);
            }
            #[cfg(not(target_arch = "wasm32"))]
            title_layout.paint(ui.painter(), title_pos, pal.header_foreground);

            let rtl = rw_i18n::is_rtl();
            if fullscreen {
                // LTR: 左に「← Back」、RTL: 右に「Back →」（アイコン反転）
                let button = if rtl {
                    Rect::from_min_size(
                        pos2(header.right() - 16.0 - 140.0, header.top()),
                        vec2(140.0, HEADER_HEIGHT),
                    )
                } else {
                    Rect::from_min_size(
                        pos2(header.left() + 16.0, header.top()),
                        vec2(140.0, HEADER_HEIGHT),
                    )
                };
                let resp = ui
                    .interact(button, ui.scope_id().with("modal-back"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if rtl {
                    let icon_rect = Rect::from_center_size(
                        pos2(button.right() - 12.0, button.center().y),
                        vec2(24.0, 24.0),
                    );
                    crate::stage_header::icons::paint_image_flipped(
                        ui,
                        egui::Image::new(rw_theme::gui_asset!("lib/assets/icon--back.svg")),
                        icon_rect,
                        Color32::WHITE,
                    );
                    paint_header_label(
                        ui,
                        pos2(icon_rect.left() - 8.0, button.center().y),
                        Align2::RIGHT_CENTER,
                        &rw_i18n::t("gui.modal.back", "Back"),
                        TextStyle::gui(16.0),
                        pal.header_foreground,
                        pal.header_background,
                    );
                } else {
                    let icon_rect = Rect::from_center_size(
                        pos2(button.left() + 12.0, button.center().y),
                        vec2(24.0, 24.0),
                    );
                    egui::Image::new(rw_theme::gui_asset!("lib/assets/icon--back.svg"))
                        .paint_at(ui, icon_rect);
                    paint_header_label(
                        ui,
                        pos2(icon_rect.right() + 8.0, button.center().y),
                        Align2::LEFT_CENTER,
                        &rw_i18n::t("gui.modal.back", "Back"),
                        TextStyle::gui(16.0),
                        pal.header_foreground,
                        pal.header_background,
                    );
                }
                if resp.clicked() {
                    close = true;
                }
            } else {
                if spec.help {
                    let help_rect = if rtl {
                        Rect::from_min_size(
                            pos2(header.right() - 12.0 - 76.0, header.center().y - 12.0),
                            vec2(76.0, 24.0),
                        )
                    } else {
                        Rect::from_min_size(
                            pos2(header.left() + 12.0, header.center().y - 12.0),
                            vec2(76.0, 24.0),
                        )
                    };
                    let resp = ui
                        .interact(help_rect, ui.scope_id().with("modal-help"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if rtl {
                        egui::Image::new(rw_theme::gui_asset!("lib/assets/icon--help.svg"))
                            .paint_at(
                                ui,
                                Rect::from_center_size(
                                    pos2(help_rect.right() - 12.0, help_rect.center().y),
                                    vec2(24.0, 24.0),
                                ),
                            );
                        paint_header_label(
                            ui,
                            pos2(help_rect.right() - 24.0, help_rect.center().y),
                            Align2::RIGHT_CENTER,
                            &rw_i18n::t("gui.modal.help", "Help"),
                            TextStyle::gui(12.0),
                            pal.header_foreground,
                            pal.header_background,
                        );
                    } else {
                        egui::Image::new(rw_theme::gui_asset!("lib/assets/icon--help.svg"))
                            .paint_at(
                                ui,
                                Rect::from_center_size(
                                    pos2(help_rect.left() + 12.0, help_rect.center().y),
                                    vec2(24.0, 24.0),
                                ),
                            );
                        paint_header_label(
                            ui,
                            pos2(help_rect.left() + 24.0, help_rect.center().y),
                            Align2::LEFT_CENTER,
                            &rw_i18n::t("gui.modal.help", "Help"),
                            TextStyle::gui(12.0),
                            pal.header_foreground,
                            pal.header_background,
                        );
                    }
                    if resp.clicked() {
                        help_clicked = true;
                    }
                }
                close |= draw_close_button(
                    ui,
                    &pal,
                    header,
                    "modal-close",
                    spec.prompt_width.is_some(),
                );
            }

            // Area の前フレームの矩形に引きずられないよう、本文の領域は画面から計算する。
            let rect = Rect::from_min_max(
                pos2(header.left(), header.bottom()),
                pos2(header.right(), screen.bottom()),
            );
            body_rect = rect;
            content(ui, rect)
        });

    if response.should_close() {
        let escape_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if spec.close_on_escape || !escape_pressed {
            close = true;
        }
    }

    ModalFrame {
        inner: Some(response.inner),
        close,
        help_clicked,
        body_rect,
    }
}

/// Paint a header label on the opaque modal header with LCD (subpixel) coverage.
///
/// `components/modal/modal.css:70` fills `.header` with `$ui-modal-header-background`, an opaque
/// colour, so Blink rasterizes the "Back"/"Help" labels there with subpixel coverage while the
/// shared grayscale painter would only produce flat edges.
fn paint_header_label(
    ui: &Ui,
    anchor: egui::Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    color: Color32,
    background: Color32,
) {
    let layout = text::layout(ui.ctx(), value, style, Overflow::Visible);
    // Same rounding as `text::paint_aligned` (`aligned_position`).
    let mut position = align.anchor_size(anchor, layout.size).min;
    if align.y() == egui::Align::Center {
        position.y = position.y.round();
    }
    #[cfg(target_arch = "wasm32")]
    if background.a() == u8::MAX
        && text::paint_opaque(
            ui.ctx(),
            ui.painter(),
            Rect::from_min_size(position, layout.size),
            &layout,
            color,
            background,
        )
        .is_some()
    {
        return;
    }
    let _ = background;
    layout.paint(ui.painter(), position, color);
}

/// 右上（RTL では左上）の × ボタン。`components/close-button/close-button.css` の `large`。
pub fn close_button(ui: &mut Ui, pal: &Palette, header: Rect, id: &str) -> bool {
    draw_close_button(ui, pal, header, id, false)
}

/// Stroke a polyline with round caps and round joins, matching the SVG's
/// `stroke-linecap="round"; stroke-linejoin="round"`. egui's `Shape::line` uses butt caps, so an
/// SVG like `icon--close.svg` / `tw-fancy-checkbox/checkbox.svg` would end in square tips. Fill a
/// disc of the stroke radius at each vertex and at both ends so every tip is a semicircle (and the
/// elbow is rounded), then stroke the polyline itself.
fn rounded_polyline(painter: &egui::Painter, points: &[Pos2], stroke: Stroke) {
    if points.len() < 2 {
        return;
    }
    painter.add(egui::Shape::line(points.to_vec(), stroke));
    let radius = stroke.width * 0.5;
    for point in points {
        painter.circle_filled(*point, radius, stroke.color);
    }
}

fn draw_close_button(ui: &mut Ui, pal: &Palette, header: Rect, id: &str, animate: bool) -> bool {
    // scratch-gui components/modal/modal.css:81 (padding: 1rem = 16px)
    // + components/close-button/close-button.css:36 (width: 1.75rem = 28px -> radius 14px)
    let cx = if rw_i18n::is_rtl() {
        header.left() + HEADER_ITEM_PAD + CLOSE_LARGE_SIZE * 0.5
    } else {
        header.right() - HEADER_ITEM_PAD - CLOSE_LARGE_SIZE * 0.5
    };
    let hit_size = if animate { CLOSE_LARGE_SIZE } else { 36.0 };
    let button = Rect::from_center_size(pos2(cx, header.center().y), Vec2::splat(hit_size));
    let resp = ui
        .interact(button, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    // scratch-gui components/close-button/close-button.css:15,18-20,36-38
    let hover = if animate {
        ui.ctx().animate_bool_with_time_and_easing(
            resp.id.with("hover"),
            resp.hovered(),
            0.15,
            rw_theme::css_ease_out,
        )
    } else {
        f32::from(u8::from(resp.hovered()))
    };
    let scale = egui::lerp(1.0..=CLOSE_HOVER_SCALE, hover);
    let ring_width = egui::lerp(CLOSE_RING_DEFAULT..=CLOSE_RING_HOVER, hover);
    let radius = if animate {
        (CLOSE_LARGE_SIZE * 0.5 + ring_width) * scale
    } else {
        CLOSE_LARGE_SIZE * 0.5 * scale + ring_width
    };
    let center = pos2(cx, header.center().y.round());
    // `background-color: $looks-secondary` と `box-shadow: 0 0 0 2px $looks-secondary`
    // （hover で 4px）は同じ色なので、半径 `14 + ring` の 1 枚の円として描く。
    // 2 枚に分けるとリングの内側と塗りの外側の AA が重なって 1px の継ぎ目が残る。
    // scratch-gui components/close-button/close-button.css:18-20,36-38
    ui.painter()
        .circle_filled(center, radius, pal.ui_black_transparent);

    // `components/close-button/icon--close.svg`: viewBox 7.48、縦 `y1=6.48 -> y2=1`、
    // 横 `x1=1 -> x2=6.48`、`stroke-width: 2px`、`stroke-linecap: round`。CSS で 45° 回転し、
    // `.large .close-icon { width: 0.75rem; height: 0.75rem }` = 12px に収まる
    // （scratch-gui components/close-button/close-button.css:31,51,64-65）。
    // 回転前の腕は中心から ±0.75 単位ぶん内側で止まるので、回転後の対角線の半長は
    // (3.74 - 1) * 12 / 7.48 / √2 ≈ 3.11px、丸い線端（1.2px 半径）を足して約 4.3px。
    let icon_scale = if animate { scale } else { 1.0 };
    let half = (3.74 - 1.0) * 12.0 / 7.48 / std::f32::consts::SQRT_2 * icon_scale;
    let stroke = Stroke::new(CLOSE_ICON_STROKE * icon_scale, pal.header_foreground);
    // `icon--close.svg:1` draws with `stroke-linecap="round"; stroke-linejoin="round"`, so the X's
    // four tips are semicircles rather than square (bug #35). `rounded_polyline` fills the round
    // caps that egui's butt-capped line leaves off.
    rounded_polyline(
        ui.painter(),
        &[center + vec2(-half, -half), center + vec2(half, half)],
        stroke,
    );
    rounded_polyline(
        ui.painter(),
        &[center + vec2(half, -half), center + vec2(-half, half)],
        stroke,
    );
    resp.clicked()
}

/// 画像を rect にぴったり収める（縦横比は維持せず、CSS の `max-width/height: 100%` 相当）。
pub fn image_fit(ui: &Ui, rect: Rect, source: egui::ImageSource<'static>) {
    egui::Image::new(source).paint_at(ui, rect);
}

/// TurboWarp の丸いチェックボックス（`tw-fancy-checkbox/checkbox.css:3-24`）。
pub fn checkbox(ui: &mut Ui, rect: Rect, checked: bool, pal: &Palette, id: &str) -> bool {
    let resp = ui
        .interact(rect, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    // A DOM `<input type="checkbox">` receives focus on click; egui's `Sense::click()` widget does
    // not, so without this the `:focus`/`:active` halo below would never appear (bug #34's
    // "no semi-transparent square around the checkbox when selected"). Claim focus on the press so
    // the ring shows while the pointer is down and stays after release.
    if resp.clicked() || resp.is_pointer_button_down_on() {
        resp.request_focus();
    }
    // scratch-gui components/tw-fancy-checkbox/checkbox.css:12,15-17
    let highlight = checked || resp.hovered() || resp.has_focus() || resp.is_pointer_button_down_on();
    let stroke_color = if highlight {
        pal.looks_secondary
    } else {
        pal.ui_black_transparent
    };
    let fill = if checked {
        pal.looks_secondary // scratch-gui components/tw-fancy-checkbox/checkbox.css:22
    } else {
        pal.input_background
    };
    // `.checkbox:focus, .checkbox:active { box-shadow: 0 0 0 3px $looks-transparent }`
    // (checkbox.css:18-20). A CSS spread shadow grows the element's own 4px border radius by the
    // 3px spread, so the halo is an 8px-radius rounded square, not a 7px square grown only in
    // radius. Draw it behind the box when focused or pressed.
    if resp.has_focus() || resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(
            rect.expand(CHECKBOX_FOCUS_SPREAD),
            CornerRadius::same(CHECKBOX_RADIUS + CHECKBOX_FOCUS_SPREAD as u8),
            pal.looks_transparent,
        );
    }
    ui.painter().rect(
        rect,
        CornerRadius::same(CHECKBOX_RADIUS),
        fill,
        Stroke::new(1.0, stroke_color),
        StrokeKind::Inside,
    );
    if checked {
        // `checkbox.svg`（akaricons のチェック）は 24 単位の viewBox に
        // `M4 12l6 6L20 6` を `stroke-width: 2`, `linecap: round`, `linejoin: round` で描く。
        // `background-size: 100%` で 18px に収まる（scratch-gui
        // components/tw-fancy-checkbox/checkbox.css:5-7,22-23）。白インクは
        // 参考画像で y 385..392 / x 322..331（チェックボックス y 379..396, x 317..334 の内側）。
        let s = rect.width();
        let p = |x: f32, y: f32| pos2(rect.left() + x * s, rect.top() + y * s);
        // `checkbox.svg:1` uses `stroke-linecap="round"; stroke-linejoin="round"`, so both the two
        // ends and the elbow are rounded (bug #34). `rounded_polyline` adds those round caps.
        rounded_polyline(
            ui.painter(),
            &[
                p(4.0 / 24.0, 12.0 / 24.0),
                p(10.0 / 24.0, 18.0 / 24.0),
                p(20.0 / 24.0, 6.0 / 24.0),
            ],
            Stroke::new(2.0 * s / 24.0, Color32::WHITE),
        );
    }
    resp.clicked()
}

pub fn text_center(ui: &Ui, rect: Rect, value: &str, size: f32, color: Color32) {
    let layout = text::layout(
        ui.ctx(),
        value,
        TextStyle::gui(size),
        Overflow::Ellipsis(rect.width()),
    );
    layout.paint(ui.painter(), rect.center() - layout.size / 2.0, color);
}

pub fn text_wrapped(ui: &Ui, rect: Rect, value: &str, size: f32, color: Color32) -> f32 {
    let layout = text::layout(
        ui.ctx(),
        value,
        TextStyle::gui(size),
        Overflow::Wrap(rect.width()),
    );
    layout.paint(ui.painter(), rect.min, color);
    layout.size.y
}
