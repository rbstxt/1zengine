use super::*;
use crate::definitions::Shape;
use crate::geometry::{NOTCH_HEIGHT, Outline, STACK_HEIGHT};
use rw_theme::text::{self, Overflow};

/// `.workspace` uses Scratch Blocks' `startScale: 0.9`.
// scratch-gui containers/custom-procedures.jsx:155-160
const PREVIEW_SCALE: f32 = 0.9;
/// `.large .close-icon { width: 0.75rem; height: 0.75rem; }` = 12px.
// scratch-gui components/close-button/close-button.css:63-65
const CLOSE_ICON_BOX: f32 = 12.0;
/// `icon--close.svg`: `viewBox="0 0 7.48 7.48"`, white 2px round stroke, arms end at 1 / 6.48.
// scratch-gui components/close-button/icon--close.svg
const CLOSE_ICON_VIEWBOX: f32 = 7.48;
const CLOSE_ICON_STROKE: f32 = 2.0;
const CLOSE_ICON_INSET: f32 = 1.0;
/// `getBorderRadius() + 0.5` for text inputs (`TEXT_FIELD_CORNER_RADIUS = 4wu`) and
/// number inputs (`NUMBER_FIELD_CORNER_RADIUS = 16wu`).
// scratch-blocks core/field_textinput.js:509-519, core/block_render_svg_vertical.js:383-389,555-568
const TEXT_FIELD_RADIUS: f32 = 4.5;
const NUMBER_FIELD_RADIUS: f32 = 16.5;
/// `.blocklyWidgetDiv.fieldTextInput { box-shadow: 0 0 0 4px $colour_fieldShadow }`.
// scratch-blocks core/field_textinput.js:295, core/css.js:280-283
const FIELD_SHADOW_SPREAD: f32 = 4.0;

// custom-procedures.css: body block padding, row margins and card padding/border.
const BODY_PADDING: f32 = 24.0;
const ROW_GAP: f32 = 16.0;
const CARD_INSET: f32 = 18.0;
// Inline icon line: 48px image + 8px margin + 3px below baseline.
// tools/pixeldiff/reference/modal-make-a-block/layout.json: title y405, card y328.
const CARD_TEXT_TOP: f32 = CARD_INSET + 48.0 + 8.0 + 3.0;

impl Editor {
    pub(super) fn show_procedure_dialog(
        &mut self,
        ui: &egui::Ui,
        theme: &Theme,
        procedure: &mut Procedure,
    ) -> (bool, bool) {
        let id = WidgetId::unique((&self.instance_key, "procedure-dialog"));
        let screen = ui.ctx().content_rect();
        let width = 700.0_f32.min(screen.width() - 8.0).max(1.0);
        let area = egui::Modal::default_area(id)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 50.0))
            .fade_in(false);
        let frame = Frame::NONE
            .stroke(Stroke::new(4.0, theme.ui_white_transparent))
            .corner_radius(8);
        let response = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(theme.ui_modal_overlay)
            .show(ui.ctx(), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // custom-procedures.css: body padding, two 1rem card gaps, and
                // each card's 2px border plus 1rem padding on both sides.
                let inset = 36.0_f32.min(width * 0.1);
                let card_width = ((width - 2.0 * inset - 2.0 * ROW_GAP) / 3.0).max(1.0);
                let wrap = Overflow::WrapWord(card_width - 2.0 * CARD_INSET);
                let layout =
                    |value: &str, style, overflow| text::layout(ui.ctx(), value, style, overflow);
                let title_style = TextStyle::gui(16.0).bold();
                let detail_style = TextStyle::gui(16.0);
                // The canonical capture uses 19px bold and 18px regular CSS line boxes.
                // Keep those primary-font metrics across hosts and add fallback-font
                // differences per line, including the extra lines introduced by wrapping.
                let title_adjust = 19.0
                    - layout("Add an input", title_style, Overflow::Visible)
                        .size
                        .y;
                let detail_adjust = 18.0
                    - layout("number or text", detail_style, Overflow::Visible)
                        .size
                        .y;
                let card_layout = |value: &str, style, overflow, adjustment: f32| {
                    let mut text = layout(value, style, overflow);
                    for line in &mut text.lines {
                        line.height += adjustment;
                        line.baseline += adjustment / 2.0;
                        text.size.y += adjustment;
                    }
                    text
                };
                let cards = [
                    (
                        "gui.customProcedures.addAnInputNumberText",
                        "Add an input",
                        "gui.customProcedures.numberTextType",
                        "number or text",
                        rw_theme::gui_asset!("components/custom-procedures/icon--text-input.svg"),
                    ),
                    (
                        "gui.customProcedures.addAnInputBoolean",
                        "Add an input",
                        "gui.customProcedures.booleanType",
                        "boolean",
                        rw_theme::gui_asset!(
                            "components/custom-procedures/icon--boolean-input.svg"
                        ),
                    ),
                    (
                        "gui.customProcedures.addALabel",
                        "Add a label",
                        "",
                        "",
                        rw_theme::gui_asset!("components/custom-procedures/icon--label.svg"),
                    ),
                ]
                .map(|(label_id, label, detail_id, detail, icon)| {
                    let title = card_layout(
                        &rw_i18n::t(label_id, label),
                        title_style,
                        wrap,
                        title_adjust,
                    );
                    let detail = (!detail_id.is_empty()).then(|| {
                        card_layout(
                            &rw_i18n::t(detail_id, detail),
                            detail_style,
                            wrap,
                            detail_adjust,
                        )
                    });
                    (title, detail, icon)
                });
                // A flex row stretches every card to the tallest card's content height.
                let card_height = CARD_TEXT_TOP
                    + cards
                        .iter()
                        .map(|(title, detail, _)| {
                            title.size.y + detail.as_ref().map_or(0.0, |detail| detail.size.y)
                        })
                        .fold(0.0, f32::max)
                    + CARD_INSET;
                let label = rw_i18n::t(
                    "gui.customProcedures.runWithoutScreenRefresh",
                    "Run without screen refresh",
                );
                let label_style = TextStyle::gui(16.0);
                let label_text = layout(&label, label_style, Overflow::Visible);
                let checkbox_growth = (label_text.size.y + detail_adjust - 18.0).max(0.0);
                // 1z では画面更新なしの実行は意味がないため、出力名を編集するときは欄を出さない。
                let checkbox_height = if procedure.outputs_enabled {
                    0.0
                } else {
                    19.0 + checkbox_growth
                };

                let ok = rw_i18n::t("gui.customProcedures.ok", "OK");
                let cancel = rw_i18n::t("gui.customProcedures.cancel", "Cancel");
                let style = TextStyle::gui(13.6).bold();
                let ok_text = layout(&ok, style, Overflow::Visible);
                let cancel_text = layout(&cancel, style, Overflow::Visible);
                let ok_width = ok_text.size.x + 32.0;
                let cancel_width = cancel_text.size.x + 34.0;
                let button_ascent = cancel_text.baseline.max(ok_text.baseline - 1.0);
                let button_descent = (cancel_text.size.y - cancel_text.baseline)
                    .max(ok_text.size.y - ok_text.baseline - 1.0);
                // The modal reserves the 42px reference button row (modal-make-a-block/layout.json).
                // Let localized line boxes grow the row without shrinking the modal when
                // the host font has a shorter strut. The individual buttons use CSS box heights.
                let default_button = layout("Cancel", style, Overflow::Visible);
                let button_height = 42.0 + button_ascent + button_descent - default_button.size.y;
                let outputs_row_height = if procedure.outputs_enabled {
                    2.0 * (28.0 + ROW_GAP)
                } else {
                    0.0
                };
                let height = 50.0
                    + 200.0
                    + 2.0 * BODY_PADDING
                    + card_height
                    + ROW_GAP
                    + checkbox_height
                    + outputs_row_height
                    + ROW_GAP
                    + button_height;
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let header = Rect::from_min_size(rect.min, vec2(width, 50.0));
                ui.painter().rect_filled(
                    header,
                    egui::CornerRadius {
                        nw: 4,
                        ne: 4,
                        ..Default::default()
                    },
                    theme.ui_modal_header_background,
                );
                let title = rw_i18n::t("gui.customProcedures.myblockModalTitle", "Make a Block");
                // `.header-item-title { letter-spacing: 0.4px }`.
                // scratch-gui components/modal/modal.css:100-107
                dialog_text(
                    ui,
                    header.center(),
                    &title,
                    TextStyle::gui(16.0).letter_spacing(0.4),
                    theme.ui_modal_header_foreground,
                );
                let close_center = header.right_center() - vec2(30.0, 0.0);
                let close_rect = Rect::from_center_size(close_center, Vec2::splat(28.0));
                let close = ui
                    .interact(close_rect, id.with("close"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let shadow = if close.hovered() { 4.0 } else { 2.0 };
                let radius = if close.hovered() { 15.4 } else { 14.0 };
                // `background-color` and `box-shadow: 0 0 0 2px` (4px on hover) use the same
                // `$ui-black-transparent`, so they are one circle of radius `14 + ring`; two
                // shapes would leave a seam between the fill's and the ring's AA edges.
                // scratch-gui components/close-button/close-button.css:18-20,36-38
                ui.painter().circle_filled(
                    close_center,
                    radius + shadow,
                    theme.ui_black_transparent,
                );
                // The icon is a `+` rotated 45deg by `.close-icon { transform: rotate(45deg) }`;
                // draw the resulting X at the icon's arm endpoints.
                // scratch-gui components/close-button/close-button.css:50-54
                let icon_scale = CLOSE_ICON_BOX / CLOSE_ICON_VIEWBOX;
                let arm = (CLOSE_ICON_VIEWBOX / 2.0 - CLOSE_ICON_INSET) * icon_scale;
                let half = arm * std::f32::consts::FRAC_1_SQRT_2;
                let cross = Stroke::new(
                    CLOSE_ICON_STROKE * icon_scale,
                    theme.ui_modal_header_foreground,
                );
                let offset = vec2(half, half);
                ui.painter()
                    .line_segment([close_center - offset, close_center + offset], cross);
                ui.painter().line_segment(
                    [
                        close_center + vec2(-half, half),
                        close_center + vec2(half, -half),
                    ],
                    cross,
                );

                let preview = Rect::from_min_size(header.left_bottom(), vec2(width, 200.0));
                ui.painter().rect_filled(preview, 0.0, theme.ui_primary);
                // The workspace SVG's `.blocklyMainBackground` rect is filled with
                // `$ui-primary` (custom-procedures.css:34-36) and stroked with a 1px
                // `#c6c6c6` inside the viewport; the stroke straddles the SVG edge, so only
                // half of it lands on screen: 50% #c6c6c6 over #e6f0ff = #d6dbe3.
                // scratch-blocks core/css.js:737-740
                ui.painter().rect_stroke(
                    preview,
                    0.0,
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xC6, 0xC6, 0xC6, 128)),
                    StrokeKind::Inside,
                );
                let enter = self.draw_procedure_preview(ui, preview, procedure, theme);

                let body = Rect::from_min_max(preview.left_bottom(), rect.max);
                ui.painter().rect_filled(
                    body,
                    egui::CornerRadius {
                        sw: 4,
                        se: 4,
                        ..Default::default()
                    },
                    theme.ui_modal_background,
                );
                let content = body.shrink2(vec2(inset, BODY_PADDING));
                for (i, (title, detail, icon)) in cards.into_iter().enumerate() {
                    let card = Rect::from_min_size(
                        content.min + vec2(i as f32 * (card_width + 16.0), 0.0),
                        vec2(card_width, 132.0),
                    );
                    let response = ui
                        .interact(card, id.with(("add", i)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.hovered() {
                        ui.painter()
                            .rect_filled(card.expand(4.0), 12.0, theme.looks_transparent);
                    }
                    ui.painter().rect(
                        card,
                        8.0,
                        theme.ui_white,
                        Stroke::new(
                            2.0,
                            if response.hovered() {
                                theme.looks_secondary
                            } else {
                                theme.ui_black_transparent
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    image(
                        ui.painter(),
                        icon,
                        Rect::from_center_size(
                            card.center_top() + vec2(0.0, 42.0),
                            vec2(48.0 * 50.0 / 43.0, 48.0),
                        ),
                        false,
                    );
                    #[cfg(target_arch = "wasm32")]
                    if i == 2 {
                        // The SVG loader lacks the browser's Helvetica Neue.
                        dialog_text(
                            ui,
                            card.center_top() + vec2(0.0, 41.0),
                            "text",
                            TextStyle::gui(12.0 * 48.0 / 49.0).bold(),
                            Color32::WHITE,
                        );
                    }
                    let title_top = card.top() + CARD_TEXT_TOP;
                    paint_card_text(ui, card.center().x, title_top, &title, theme);
                    if let Some(detail) = detail {
                        paint_card_text(
                            ui,
                            card.center().x,
                            title_top + title.size.y,
                            &detail,
                            theme,
                        );
                    }
                    if response.clicked() {
                        // scratch-blocks blocks_vertical/procedures.js:664-693 uses English
                        // defaults. Procedure serialization supplies the separating space.
                        let new_part = match i {
                            0 | 1 => Part::Input {
                                kind: if i == 0 { 's' } else { 'b' },
                                name: if i == 0 { "number or text" } else { "boolean" }.into(),
                                id: self.new_id(),
                            },
                            _ => Part::Label("label text".into()),
                        };
                        let insert_after = self
                            .addon_settings
                            .as_deref()
                            .is_some_and(rw_addons::SettingsStore::insert_custom_inputs_after);
                        let insert_at = if insert_after {
                            procedure
                                .selected_part
                                .map_or(procedure.parts.len(), |sel| {
                                    (sel + 1).min(procedure.parts.len())
                                })
                        } else {
                            procedure.parts.len()
                        };
                        procedure.parts.insert(insert_at, new_part);
                        procedure.focus_part = Some(insert_at);
                        procedure.selected_part = Some(insert_at);
                    }
                }

                if !procedure.outputs_enabled {
                    let checkbox = Rect::from_min_size(
                        content.min + vec2(3.0, card_height + ROW_GAP + 3.0),
                        Vec2::splat(13.0),
                    );
                    let label_width = rw_theme::text::measure(ui.ctx(), &label, label_style).x;
                    let mut checkbox_target = checkbox.expand(3.0);
                    checkbox_target.extend_with_x(checkbox.right() + 3.0 + label_width);
                    let warp_response = ui
                        .interact(checkbox_target, id.with("warp"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if warp_response.clicked() {
                        procedure.warp = !procedure.warp;
                    }
                    // custom-procedures.jsx:107-112 and custom-procedures.css:14-17 use a
                    // native input. Chromium native_theme_base.cc (0397ac4), GetControlColor
                    // and GetDarkModeControlColor supply its light and dark state colors.
                    let hovered = warp_response.hovered() && ui.rect_contains_pointer(checkbox);
                    let pressed = warp_response.is_pointer_button_down_on();
                    let dark = theme.mode == rw_theme::Mode::Dark;
                    let state = if pressed { 2 } else { usize::from(hovered) };
                    let (background, accents, borders) = if dark {
                        (
                            0x3B3B3B,
                            [0x99C8FF, 0xD1E6FF, 0x61A9FF],
                            [0x858585, 0xACACAC, 0x6E6E6E],
                        )
                    } else {
                        (
                            0xFFFFFF,
                            [0x0075FF, 0x005CC8, 0x3793FF],
                            [0x767676, 0x4F4F4F, 0x8D8D8D],
                        )
                    };
                    let rgb = |value: u32| {
                        Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
                    };
                    if procedure.warp {
                        ui.painter().rect_filled(checkbox, 2, rgb(accents[state]));
                        // Chromium native_theme_base.cc:605-613, PaintCheckbox.
                        let point = |x, y| checkbox.min + checkbox.size() * vec2(x, y);
                        ui.painter().add(egui::Shape::line(
                            vec![point(0.2, 0.5), point(0.4, 0.7), point(0.8, 0.2)],
                            Stroke::new(checkbox.height() * 0.16, rgb(background)),
                        ));
                    } else {
                        ui.painter().rect(
                            checkbox,
                            2,
                            rgb(background),
                            Stroke::new(1.0, rgb(borders[state])),
                            StrokeKind::Inside,
                        );
                    }
                    render::paint_text(
                        ui.painter(),
                        // The `<label>`'s inline line box puts the 16px text one pixel below the
                        // 13px control's centre: in the reference capture the control spans
                        // y 479..491 and the text ink y 480..491.
                        // scratch-gui components/custom-procedures/custom-procedures.css:20-23
                        checkbox.right_center() + vec2(3.0, 1.0 + checkbox_growth / 2.0),
                        Align2::LEFT_CENTER,
                        &label,
                        label_style,
                        theme.ui_modal_foreground,
                    );
                }

                // The borderless OK button sits 1px inside the Cancel box on their
                // shared baseline (custom-procedures.css and modal-make-a-block/layout.json).
                // Use the CSS box heights so the border adds one pixel on either side.
                let mut button_top =
                    content.top() + card_height + ROW_GAP + checkbox_height + ROW_GAP;
                if procedure.outputs_enabled {
                    for (row_index, (label, text)) in [
                        ("Outputs (comma-separated)", &mut procedure.output_text),
                        ("Locals", &mut procedure.locals_text),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let row = Rect::from_min_size(
                            pos2(
                                content.left(),
                                button_top + row_index as f32 * (28.0 + ROW_GAP),
                            ),
                            vec2(content.width(), 28.0),
                        );
                        render::paint_text(
                            ui.painter(),
                            row.left_center(),
                            Align2::LEFT_CENTER,
                            label,
                            label_style,
                            theme.ui_modal_foreground,
                        );
                        let label_width = rw_theme::text::measure(ui.ctx(), label, label_style).x;
                        let edit_rect = Rect::from_min_size(
                            pos2(row.left() + label_width + 12.0, row.top() + 2.0),
                            vec2((row.width() - label_width - 12.0).max(80.0), 24.0),
                        );
                        ui.scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
                            ui.add(
                                egui::TextEdit::singleline(text)
                                    .desired_width(edit_rect.width() - 8.0)
                                    .margin(Margin::symmetric(4, 2)),
                            );
                        });
                    }
                    button_top += outputs_row_height;
                }
                let baseline = button_top + 14.0 + button_ascent;
                let ok_rect = Rect::from_min_size(
                    pos2(
                        content.right() - ok_width,
                        baseline - ok_text.baseline - 12.0,
                    ),
                    vec2(ok_width, 24.0 + ok_text.size.y),
                );
                let cancel_rect = Rect::from_min_size(
                    pos2(
                        ok_rect.left() - 8.0 - cancel_width,
                        baseline - cancel_text.baseline - 13.0,
                    ),
                    vec2(cancel_width, 26.0 + cancel_text.size.y),
                );
                ui.painter()
                    .rect_filled(ok_rect, 4.0, theme.looks_secondary);
                ui.painter().rect(
                    cancel_rect,
                    4.0,
                    Color32::WHITE,
                    Stroke::new(1.0, theme.ui_black_transparent),
                    StrokeKind::Inside,
                );
                dialog_text(ui, ok_rect.center(), &ok, style, Color32::WHITE);
                dialog_text(ui, cancel_rect.center(), &cancel, style, Color32::BLACK);
                // Tab order: Cancel before OK (matching scratch-gui custom-procedures.jsx).
                let cancel_clicked = ui
                    .interact(cancel_rect, id.with("cancel"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                let ok_clicked = ui
                    .interact(ok_rect, id.with("ok"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                (enter || ok_clicked, close.clicked() || cancel_clicked)
            });
        (
            response.inner.0,
            response.inner.1 || response.should_close(),
        )
    }

    fn draw_procedure_preview(
        &self,
        ui: &mut egui::Ui,
        preview: Rect,
        procedure: &mut Procedure,
        theme: &Theme,
    ) -> bool {
        let id = WidgetId::unique((&self.instance_key, "procedure-dialog"));
        let palette = Palette::new(
            theme,
            self.options.dark_blocks || theme.blocks == BlockTheme::Dark,
            self.options.high_contrast_blocks || theme.blocks == BlockTheme::HighContrast,
        );
        let colors = palette.category("more");
        // Argument editors are shadow blocks with `colour = Blockly.Colours.textField`
        // for primary/secondary/tertiary/quaternary.
        // scratch-blocks blocks_vertical/procedures.js:1001-1005,1022-1026
        let text_field_bg = palette.get("textField");
        let text_field_fg = palette.get("textFieldText");
        let field_shadow = match palette.get("fieldShadow") {
            Color32::TRANSPARENT => Color32::from_rgba_unmultiplied(255, 255, 255, 77),
            color => color,
        };
        let scale = PREVIEW_SCALE;
        let style = TextStyle::new(Font::Blocks, 16.0 * scale).weight(Weight::Medium);
        let fields: Vec<f32> = procedure
            .parts
            .iter()
            .map(|part| {
                let (name, padding) = match part {
                    Part::Label(name) => (name, 22.0),
                    Part::Input {
                        name, kind: 'b', ..
                    } => (name, 46.0),
                    Part::Input { name, .. } => (name, 30.0),
                };
                let text = rw_theme::text::measure(ui.ctx(), name, style).x / scale;
                (text + padding).max(40.0)
            })
            .collect();
        // Statement row: `INPUT_AND_FIELD_MIN_X = 48` bumps the first editable label field,
        // a leading value input starts at `SEP_SPACE_X = 8`, fields are separated by 8, and
        // `MIN_BLOCK_X` = 64 is the minimum width.
        // scratch-blocks core/block_render_svg_vertical.js:57,45,409,713-718,1294-1318
        let lead = if matches!(procedure.parts.first(), Some(Part::Label(_))) {
            48.0
        } else {
            8.0
        };
        let width = (lead + fields.iter().sum::<f32>() + fields.len() as f32 * 8.0).max(64.0);
        let height = STACK_HEIGHT + NOTCH_HEIGHT;
        let scaled_size = vec2(width, height) * scale;
        let painter = ui.painter().with_clip_rect(preview);
        // The declaration editor uses Scratch Blocks' 0.9 workspace scale.
        let mut start = preview.min + (preview.size() * scale - scaled_size) / 2.0;
        if scaled_size.x > preview.width() {
            // `dx = metrics.viewWidth - mutationRoot.width - x` mixes workspace units
            // (`mutationRoot.width`) with CSS pixels (`metrics.viewWidth`), so the
            // right-hand side settles at `viewWidth * scale`.
            // scratch-gui containers/custom-procedures.jsx:102-110
            start.x = preview.left() + preview.width() * scale - scaled_size.x;
        }
        let content = Rect::from_min_size((start - preview.min).to_pos2(), scaled_size);
        procedure.pan = preview_scrollbars(ui, id, preview, content, procedure.pan, palette);
        let origin = start + procedure.pan;
        let view = View {
            origin,
            zoom: scale,
        };
        let outline = Outline {
            size: vec2(width, STACK_HEIGHT),
            shape: Shape::Stack,
            mouths: Vec::new(),
            define_hat: false,
            rtl: rw_i18n::is_rtl(),
            scale: rw_addons::theme::ShapeScale::DEFAULT,
            cat_ears: None,
            // The preview is drawn in screen pixels (`view.zoom = scale`), so curves need the
            // dialog's own on-screen radius rather than the workspace zoom (bug #1208 was the
            // workspace renderer, but the preview must not regress either).
            flatten: crate::geometry::Flatten::new(1.0, ui.pixels_per_point()),
        };
        let path: Vec<_> = outline
            .points()
            .into_iter()
            .map(|point| view.point(point))
            .collect();
        let mut mesh = egui::Mesh::default();
        layout::tessellate(
            &mut mesh,
            &path,
            Vec2::ZERO,
            colors[0],
            Stroke::new(scale, colors[2]),
        );
        painter.add(egui::Shape::mesh(mesh));

        let reorder_enabled = self
            .addon_settings
            .as_deref()
            .is_some_and(rw_addons::SettingsStore::reorder_custom_inputs);
        let mut left = lead;
        let mut remove = None;
        let mut shift: Option<(usize, usize)> = None;
        let part_count = procedure.parts.len();
        let focus_part = procedure.focus_part.take();
        if procedure.selected_part.is_some_and(|sel| sel >= part_count) {
            procedure.selected_part = part_count.checked_sub(1);
        }
        for (index, (part, width)) in procedure.parts.iter_mut().zip(fields).enumerate() {
            let field = view.rect(Rect::from_min_size(pos2(left, 8.0), vec2(width, 32.0)));
            left += width + 8.0;
            let part_id = id.with(("part", index));
            let has_edit_focus =
                focus_part == Some(index) || ui.memory(|memory| memory.has_focus(part_id));
            if has_edit_focus {
                procedure.selected_part = Some(index);
            }
            let focused = has_edit_focus;
            let is_label = matches!(part, Part::Label(_));
            let (name, shape) = match part {
                Part::Label(name) => (name, None),
                Part::Input {
                    name, kind: 'b', ..
                } => (name, Some(Shape::Boolean)),
                Part::Input { name, .. } => (name, Some(Shape::Round)),
            };
            let field_bg = if is_label { colors[2] } else { text_field_bg };
            let field_fg = if is_label && !focused {
                // `.blocklyEditableText>.blocklyEditableLabel { fill: #fff }`
                // scratch-blocks core/css.js:479-489
                Color32::WHITE
            } else {
                text_field_fg
            };
            // In edit mode the HTML input overlays the field: `resizeEditor_` makes the
            // widget div 1px (unscaled) wider/taller, adds `getBorderRadius() + 0.5`, and
            // `showEditor_` adds a 4px `$colour_fieldShadow` box-shadow.
            // scratch-blocks core/field_textinput.js:295,509-530
            // Shadow inputs start at the full reporter width. The label starts at
            // the width of its editable field (field_textinput.js:479-485).
            let widget = field.expand(0.5 * scale);
            let widget_radius = if shape == Some(Shape::Round) {
                NUMBER_FIELD_RADIUS * scale
            } else {
                TEXT_FIELD_RADIUS * scale
            };
            if focused {
                painter.rect_filled(
                    widget.expand(FIELD_SHADOW_SPREAD * scale),
                    widget_radius + FIELD_SHADOW_SPREAD * scale,
                    field_shadow,
                );
            }
            if focused {
                // The CSS input and its border have the same color for shadow
                // reporters (procedures.js:1001-1005,1022-1026). One fill avoids a seam
                // between two separately antialiased edges.
                // scratch-blocks core/css.js:167-178,721-735
                if is_label {
                    painter.rect(
                        widget,
                        widget_radius,
                        text_field_bg,
                        Stroke::new(scale, colors[2]),
                        StrokeKind::Inside,
                    );
                } else if shape == Some(Shape::Round) {
                    paint_reporter(&painter, widget, Shape::Round, text_field_bg);
                } else {
                    painter.rect_filled(widget, widget_radius, text_field_bg);
                }
            } else if let Some(shape) = shape {
                // The SVG reporter has a 1wu stroke centered on the outline.
                // scratch-blocks core/css.js:384-386
                paint_reporter(&painter, field.expand(0.5 * scale), shape, field_bg);
            } else {
                painter.rect_filled(field, 0, field_bg);
            }
            if field.intersects(preview) {
                // The dialog opens with the last editor focused and its whole value selected
                // (`focusLastEditor_`; `htmlInput.select()` in `showEditor_`), and a native
                // input paints the selected glyphs white over its selection colour.
                // containers/custom-procedures.jsx:109-112, core/field_textinput.js:273-277
                let stored_all_selected = egui::TextEdit::load_state(ui.ctx(), part_id)
                    .and_then(|state| state.cursor.char_range())
                    .is_some_and(|range| {
                        let [start, end] = range.sorted_cursors();
                        start.index.0 == 0 && end.index.0 >= name.chars().count()
                    });
                let value_color = if focused && (focus_part == Some(index) || stored_all_selected) {
                    Color32::WHITE
                } else {
                    field_fg
                };
                let edit = rw_theme::TextInput::unframed(
                    name,
                    if focused {
                        widget.shrink(scale)
                    } else {
                        field.shrink2(vec2(4.0, 0.0))
                    },
                    style,
                    value_color,
                )
                .id(part_id)
                .centered(true);
                // The editor is a native `<input>`: Chrome paints the select-all highlight in
                // its native selection colour with white glyphs. Measured on the reference
                // capture: background #3367D1, text #FFFFFF.
                // scratch-blocks core/css.js:721-735
                let selection_bg = Color32::from_rgb(0x33, 0x67, 0xD1);
                let response = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(preview), |ui| {
                        ui.set_clip_rect(preview);
                        ui.visuals_mut().selection.bg_fill = selection_bg;
                        ui.visuals_mut().selection.stroke = Stroke::new(0.0, Color32::WHITE);
                        ui.add(edit)
                    })
                    .inner;
                if focus_part == Some(index) {
                    response.request_focus();
                    if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), response.id)
                    {
                        edit_state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(name.chars().count()),
                            )));
                        egui::TextEdit::store_state(ui.ctx(), response.id, edit_state);
                    }
                }
                if response.has_focus() || response.gained_focus() {
                    procedure.selected_part = Some(index);
                }
                // Enter closes the inline editor (Scratch's `onHtmlInputKeyDown_`) but keeps
                // the dialog open; only OK applies the mutation.
                // scratch-blocks core/field_textinput.js:373-382
                if response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                    ui.memory_mut(|memory| memory.surrender_focus(part_id));
                }
            }
            // Both controls are absolute children of the WidgetDiv padding box.
            // Its 1px border and children share the transform in
            // scratch-blocks core/css.js:166-192 and core/field_textinput.js:506-509.
            let padding_top_center = widget.center_top() + vec2(0.0, scale);
            if focused {
                let delete = Rect::from_min_size(
                    padding_top_center + vec2(-12.0, -40.0) * scale,
                    Vec2::splat(24.0 * scale),
                );
                render::paint_media(&painter, "icons/remove.svg", delete);
                let button = ui
                    .interact(
                        delete.intersect(preview),
                        id.with(("remove", index)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                // Upstream removes on mousedown, before the editor loses focus.
                // scratch-blocks core/field_textinput_removable.js:69-70,
                // blocks_vertical/procedures.js:730-734
                if button.is_pointer_button_down_on() && part_count > 1 {
                    remove = Some(index);
                }
            }
            if reorder_enabled && focused {
                // scratch-gui addons/reorder-custom-inputs/arrows.css:1-6,
                // userscript.js:4-17,176-180.
                for (side, offset, target, path) in [
                    ("shift-left", -20.0, index.checked_sub(1), [17.0, 9.0, 17.0]),
                    (
                        "shift-right",
                        20.0,
                        (index + 1 < part_count).then_some(index + 1),
                        [9.0, 17.0, 9.0],
                    ),
                ] {
                    let origin = padding_top_center + vec2(offset - 12.5, -50.0) * scale;
                    let rect = Rect::from_min_size(origin, vec2(20.0, 40.0) * scale);
                    painter.add(egui::Shape::line(
                        vec![
                            origin + vec2(path[0], 13.0) * scale,
                            origin + vec2(path[1], 21.0) * scale,
                            origin + vec2(path[2], 30.0) * scale,
                        ],
                        Stroke::new(2.0 * scale, Color32::from_rgb(0xFF, 0x66, 0x1A)),
                    ));
                    let button = ui
                        .interact(
                            rect.intersect(preview),
                            id.with((side, index)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if button.clicked()
                        && let Some(target) = target
                    {
                        shift = Some((index, target));
                    }
                }
            }
        }
        if let Some(index) = remove {
            procedure.parts.remove(index);
            procedure.selected_part = None;
            procedure.focus_part = None;
        } else if let Some((from, to)) = shift
            && let Some(settings) = self.addon_settings.as_deref()
            && settings.update_procedure_order(&mut procedure.parts, from, to)
        {
            procedure.focus_part = Some(to);
            procedure.selected_part = Some(to);
            ui.ctx().request_repaint();
        }
        // Pressing Enter only closes the inline field editor; OK still applies the dialog.
        false
    }
}

fn paint_reporter(painter: &egui::Painter, rect: Rect, shape: Shape, fill: Color32) {
    let outline = Outline {
        size: rect.size(),
        shape,
        mouths: Vec::new(),
        define_hat: false,
        rtl: false,
        scale: rw_addons::theme::ShapeScale::DEFAULT,
        cat_ears: None,
        flatten: crate::geometry::Flatten::new(1.0, painter.pixels_per_point()),
    };
    let path = outline
        .points()
        .into_iter()
        .map(|point| rect.min + point.to_vec2())
        .collect();
    // Let egui feather the path edges at the current device pixel ratio.
    painter.add(egui::Shape::convex_polygon(path, fill, Stroke::NONE));
}

fn preview_scrollbars(
    ui: &egui::Ui,
    id: WidgetId,
    preview: Rect,
    content: Rect,
    mut pan: Vec2,
    palette: Palette,
) -> Vec2 {
    if preview.width() <= 12.0 {
        return pan;
    }
    let (min, max) = input::scroll_limits(content, preview.size());
    pan = pan.clamp(min, max);
    for horizontal in [true, false] {
        let axis = usize::from(!horizontal);
        let track = if horizontal {
            Rect::from_min_max(
                preview.left_bottom() + vec2(0.5, -11.5),
                preview.right_bottom() - vec2(11.5, 0.5),
            )
        } else {
            Rect::from_min_max(
                preview.right_top() + vec2(-11.5, 0.5),
                preview.right_bottom() - vec2(0.5, 11.5),
            )
        };
        let limit = max[axis] - min[axis];
        let bar = input::Scrollbar::for_track(
            track,
            horizontal,
            false,
            preview.size()[axis] + limit,
            preview.size()[axis],
            max[axis] - pan[axis],
        );
        let handle = ui.interact(bar.handle, id.with(("scroll-handle", axis)), Sense::drag());
        // scratch-blocks core/scrollbar.js:753-785 computes the handle position
        // from the original grab, even when the pointer goes beyond the track.
        let drag_id = handle.id.with("start-pan");
        if handle.drag_started() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(drag_id, pan[axis]));
        }
        if handle.dragged()
            && let Some(start_pan) = ui.ctx().data(|data| data.get_temp::<f32>(drag_id))
        {
            let travel = bar.track.size()[axis] - bar.handle.size()[axis];
            if travel > 0.0 {
                // egui's drag_delta is per frame. total_drag_delta is measured from the press.
                pan[axis] = (start_pan
                    - handle.total_drag_delta().unwrap_or_default()[axis] * limit / travel)
                    .clamp(min[axis], max[axis]);
            }
        }
        let color = palette.get(if handle.hovered() || handle.dragged() {
            "scrollbarHover"
        } else {
            "scrollbar"
        });
        let updated = input::Scrollbar::for_track(
            track,
            horizontal,
            false,
            preview.size()[axis] + limit,
            preview.size()[axis],
            max[axis] - pan[axis],
        );
        ui.painter().rect_filled(updated.handle, 3.0, color);
    }
    pan
}

fn dialog_text(ui: &egui::Ui, center: Pos2, value: &str, style: TextStyle, color: Color32) {
    render::paint_text(
        ui.painter(),
        center,
        Align2::CENTER_CENTER,
        value,
        style,
        color,
    );
}

fn paint_card_text(
    ui: &egui::Ui,
    center_x: f32,
    mut top: f32,
    text: &rw_theme::text::TextLayout,
    theme: &Theme,
) {
    for line in &text.lines {
        dialog_text(
            ui,
            pos2(center_x, top + line.height * 0.5),
            &line.text,
            text.style,
            theme.ui_modal_foreground,
        );
        top += line.height;
    }
}
