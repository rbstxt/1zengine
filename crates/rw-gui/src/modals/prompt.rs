//! `components/prompt/` の再現。変数名・リスト名・任意のテキスト入力に使う。
//!
//! 結果は [`rw_core::Modals::take_prompt_result`] / `take_prompt_result_matching` で受け取る。

use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_bridge::Runtime;
use rw_core::{AppState, PromptKind, PromptOutcome, VariableScope};
use rw_theme::{
    TextInput, Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame::{self, Palette};

pub const WIDTH: f32 = 360.0; // scratch-gui components/prompt/prompt.css:5 (width: 360px)
const PADDING_X: f32 = 36.0; // scratch-gui components/prompt/prompt.css:10 (padding: 1.5rem 2.25rem -> 2.25rem = 36px)
const PADDING_Y: f32 = 24.0; // scratch-gui components/prompt/prompt.css:10 (1.5rem = 24px)
const LABEL_MARGIN_BOTTOM: f32 = 12.0; // scratch-gui components/prompt/prompt.css:20 (margin: 0 0 0.75rem = 12px)
const INPUT_HEIGHT: f32 = 48.0; // scratch-gui components/prompt/prompt.css:33 (height: 3rem = 48px)
const INPUT_MARGIN_BOTTOM: f32 = 24.0; // scratch-gui components/prompt/prompt.css:28 (margin-bottom: 1.5rem = 24px)
const INPUT_PAD_X: f32 = 16.0; // scratch-gui components/prompt/prompt.css:32 (padding: 0 1rem = 16px)
const INPUT_RADIUS: u8 = 5; // scratch-gui components/prompt/prompt.css:31 (border-radius: 5px)
const INPUT_FONT_SIZE: f32 = 14.0; // scratch-gui components/prompt/prompt.css:36 (font-size: .875rem = 14px)
const INFO_FONT_SIZE: f32 = 14.0; // scratch-gui components/prompt/prompt.css:41 (font-size: .875rem = 14px)
const SECTION_MARGIN_BOTTOM: f32 = 24.0; // scratch-gui components/prompt/prompt.css:42,50 (margin-bottom: 1.5rem = 24px)
const BUTTON_FONT_SIZE: f32 = 13.6; // scratch-gui components/prompt/prompt.css:65 (font-size: 0.85rem = 13.6px)
const BUTTON_RADIUS: u8 = 4; // scratch-gui components/prompt/prompt.css:60 (border-radius: 0.25rem = 4px)
const BUTTON_GAP: f32 = 8.0; // scratch-gui components/prompt/prompt.css:75,79 (margin-left/right: 0.5rem = 8px)
/// `.button-row button { padding: 0.75rem 1rem }` → 12px vertical padding; the line box of
/// `font-size: 0.85rem` with `line-height: normal` is 15px, so a button is 39px tall without a
/// border and 41px with one (scratch-gui components/prompt/prompt.css:58-72). The reference
/// capture modal-list shows Cancel at y324..364 and OK at y325..363.
const BUTTON_HEIGHT: f32 = 39.0;
const BUTTON_HEIGHT_BORDERED: f32 = 41.0;
/// `<input type="radio">` is 13px wide with `margin: 3px` on each side (scratch-gui
/// components/prompt/prompt.css:15-17). Blink places the following text box after the 13px
/// control and its right margin, so the text starts 19px into the label (reference capture
/// modal-list: radio box x499..511, text ink at x516).
const SCOPE_TEXT_INSET: f32 = 19.0;
/// The two labels form a 20px line box: the 13px control plus its 3px vertical margins, and the
/// text sits 2px below the line box top (reference capture: radio box y283..295, text ink
/// y284..298 for a row starting at y280).
const SCOPE_ROW_HEIGHT: f32 = 20.0;
const SCOPE_TEXT_OFFSET_Y: f32 = 2.0;
/// Native form controls are not styled by scratch-gui beyond `margin: 3px`
/// (components/prompt/prompt.css:15-17), so Blink paints them with its UA colours: a 13x13 box
/// with a 1px `#767676` border and the `#0075FF` accent (reference capture modal-list:
/// unchecked radio border rgb(118,118,118), selected ring and dot rgb(0,117,255); modal-variable:
/// check box border RGB 118).
const NATIVE_CONTROL_BORDER: Color32 = Color32::from_rgb(118, 118, 118);
const NATIVE_ACCENT: Color32 = Color32::from_rgb(0, 117, 255);
const NATIVE_CONTROL_SIZE: f32 = 13.0;
const NATIVE_CONTROL_RADIUS: u8 = 2;
/// Blink's `:focus-visible` ring on an auto-focused text input is 2px `rgb(16,16,16)` drawn
/// inside the border box (reference capture: input border rows y208..209 are rgb(16,16,16) on
/// all four sides). scratch-gui adds no `:focus` rule of its own (prompt.css:27-37).
const INPUT_FOCUS_RING: Color32 = Color32::from_rgb(16, 16, 16);
/// `.label` is 16px text with `line-height: normal`; Blink's line box is 18px, which puts the
/// input's top edge at y208 for a body starting at y178 (reference capture modal-list:
/// label ink y180..191, input border y208..255).
const LABEL_LINE_HEIGHT: f32 = 18.0;

/// `.options-row { display: flex; justify-content: space-between; margin-bottom: 1.5rem }`
/// (scratch-gui components/prompt/prompt.css:44-49) with two `<label>` children that each hold a
/// radio input and its text (scratch-gui components/prompt/prompt.jsx:88-107).
///
/// Returns the two label columns (height 0; the caller sets the row height) and the width each
/// label's text may occupy. Flex items keep their content width and the row's free space lands
/// between them; only when the two labels cannot fit side by side do they shrink and wrap.
fn scope_option_columns(
    ctx: &egui::Context,
    content: Rect,
    global_label: &str,
    local_label: &str,
    style: TextStyle,
    rtl: bool,
) -> (Rect, Rect, f32) {
    let global_text = text::measure_width(ctx, global_label, style);
    let local_text = text::measure_width(ctx, local_label, style);
    let global_w = SCOPE_TEXT_INSET + global_text;
    let local_w = SCOPE_TEXT_INSET + local_text;
    if global_w + local_w <= content.width() + 0.5 {
        let (gx, lx) = if rtl {
            (content.right() - global_w, content.left())
        } else {
            (content.left(), content.right() - local_w)
        };
        (
            Rect::from_min_size(pos2(gx, content.top()), vec2(global_w, 0.0)),
            Rect::from_min_size(pos2(lx, content.top()), vec2(local_w, 0.0)),
            global_text.max(local_text) + 0.5,
        )
    } else {
        // Column split used when a translation is too long for one line.
        let col_gap = 12.0;
        let half_w = ((content.width() - col_gap) / 2.0).max(40.0);
        let (gx, lx) = if rtl {
            (content.right() - half_w, content.left())
        } else {
            (content.left(), content.left() + half_w + col_gap)
        };
        (
            Rect::from_min_size(pos2(gx, content.top()), vec2(half_w, 0.0)),
            Rect::from_min_size(pos2(lx, content.top()), vec2(half_w, 0.0)),
            (half_w - 22.0).max(30.0),
        )
    }
}

/// プロンプトを 1 フレーム描く。
pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let pal = frame::palette(theme);
    let Some(request) = state.modals.prompt.clone() else {
        state.modals.close();
        return;
    };
    let spec = frame::ModalSpec::new(request.title.clone()).prompt(WIDTH);
    // `props.showCloudOption` (scratch-gui containers/blocks.jsx:602) is the ported
    // `PromptKind::Variable::show_cloud_option`; `canUseCloud` is false when the user disabled
    // cloud variables (lib/cloud-manager-hoc.jsx:78-87), which RustWarp tracks as
    // `cloud_variables_enabled`. The `tw-disable-cloud-variables` addon clears that flag in
    // `Addons::before_frame_settings`, so it hides the option too. A missing cloud *server* only
    // stops syncing: TurboWarp still lets you create the variable (tw.cantUseCloud message).
    let cloud_hidden = !state.cloud_variables_enabled;

    let mut ok = false;
    let mut cancel = false;

    {
        let request = state.modals.prompt.as_mut().expect("prompt");
        let frame = frame::modal(ctx, theme, "prompt-modal", &spec, |ui, body| {
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let content = Rect::from_min_size(
                pos2(body.left() + PADDING_X, body.top() + PADDING_Y),
                vec2(body.width() - PADDING_X * 2.0, body.height() - PADDING_Y),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                ui.set_width(content.width());

                // scratch-gui components/prompt/prompt.css:18-21 (.label)
                let label_style = TextStyle::gui(16.0).weight(text::Weight::Medium);
                let label_galley = text::layout(
                    ui.ctx(),
                    &request.label,
                    label_style,
                    Overflow::Visible,
                );
                // `.label` is plain text in the opaque `.body`, so Blink rasterizes it with LCD
                // (subpixel) coverage; the reference capture has colour fringes up to chroma 112
                // that the grayscale painter would drop.
                paint_opaque_text(ui, content.min, &label_galley, pal.text_primary, pal.modal_background);
                let mut y = content.top() + LABEL_LINE_HEIGHT + LABEL_MARGIN_BOTTOM;

                // scratch-gui components/prompt/prompt.css:27-37 (.variable-name-text-input)
                let input_rect = Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), INPUT_HEIGHT));
                let input_id = ui.scope_id().with(("prompt-input", request.id));
                let first_frame = !ui.ctx().data_mut(|data| {
                    data.get_temp::<bool>(input_id).unwrap_or(false)
                });
                let focused = first_frame || ui.memory(|memory| memory.has_focus(input_id));
                ui.painter().rect(
                    input_rect,
                    CornerRadius::same(INPUT_RADIUS),
                    theme.input_background,
                    if focused {
                        // prompt.css adds no focus style; this is Blink's own focus-visible ring.
                        Stroke::new(2.0, INPUT_FOCUS_RING)
                    } else {
                        Stroke::new(1.0, pal.ui_black_transparent)
                    },
                    StrokeKind::Inside,
                );
                let response = ui.add(TextInput::unframed(
                    &mut request.value,
                    input_rect.shrink2(vec2(INPUT_PAD_X, 0.0)),
                    TextStyle::gui(INPUT_FONT_SIZE),
                    theme.text_primary_transparent, // prompt.css:34
                ).id(input_id)
                    .right_aligned(rw_i18n::is_rtl()) // modal.jsx:26-29
                    // prompt.css `.variable-name-text-input` inherits the opaque
                    // `$input-background` fill painted just above (components/forms/input.css:12).
                    .background(theme.input_background));
                // prompt.jsx:67-74 autofocuses the input; containers/prompt.jsx:33-35
                // selects its value each time focus enters the field.
                if first_frame {
                    ui.ctx().data_mut(|data| data.insert_temp(input_id, true));
                    response.request_focus();
                }
                if (first_frame || response.gained_focus())
                    && let Some(mut edit) = egui::TextEdit::load_state(ui.ctx(), input_id)
                {
                    edit.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(&request.value)));
                    egui::TextEdit::store_state(ui.ctx(), input_id, edit);
                }
                // containers/prompt.jsx:30-32 submits Enter from the input only.
                if focused && response.lost_focus() && enter {
                    ok = true;
                }
                y += INPUT_HEIGHT + INPUT_MARGIN_BOTTOM;

                let rtl = rw_i18n::is_rtl();
                let focus_ring = Stroke::new(2.0, pal.looks_secondary);
                match &mut request.kind {
                    PromptKind::Text => {}
                    PromptKind::Variable {
                        show_variable_options,
                        is_stage,
                        show_list_message,
                        show_cloud_option,
                        can_add_cloud_variable,
                        is_adding_cloud_variable_scratch_safe,
                    } => {
                        // prompt.jsx:77-136 nests the cloud checkbox inside variable options.
                        let show_cloud = *show_variable_options && *show_cloud_option && !cloud_hidden;
                        if !show_cloud || !*can_add_cloud_variable {
                            request.cloud_selected = false;
                        }
                        if *show_variable_options {
                            if *is_stage {
                                let message = if *show_list_message {
                                    rw_i18n::t(
                                        "gui.gui.listPromptAllSpritesMessage",
                                        "This list will be available to all sprites.",
                                    )
                                } else {
                                    rw_i18n::t(
                                        "gui.gui.variablePromptAllSpritesMessage",
                                        "This variable will be available to all sprites.",
                                    )
                                };
                                y += info_message(ui, content, y, &message, &pal);
                            } else {
                                let global_label = rw_i18n::t(
                                    "gui.gui.variableScopeOptionAllSprites",
                                    "For all sprites",
                                );
                                let local_label = rw_i18n::t(
                                    "gui.gui.variableScopeOptionSpriteOnly",
                                    "For this sprite only",
                                );
                                let scope_style = TextStyle::gui(16.0);
                                let (global_col, local_col, text_w) = scope_option_columns(
                                    ui.ctx(),
                                    Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), 0.0)),
                                    &global_label,
                                    &local_label,
                                    scope_style,
                                    rtl,
                                );
                                let global_galley = text::layout(
                                    ui.ctx(),
                                    &global_label,
                                    scope_style,
                                    Overflow::Wrap(text_w),
                                );
                                let local_galley = text::layout(
                                    ui.ctx(),
                                    &local_label,
                                    scope_style,
                                    Overflow::Wrap(text_w),
                                );
                                let row_h = global_galley
                                    .size
                                    .y
                                    .max(local_galley.size.y)
                                    .max(SCOPE_ROW_HEIGHT);
                                let global_col = Rect::from_min_size(global_col.min, vec2(global_col.width(), row_h));
                                let local_col = Rect::from_min_size(local_col.min, vec2(local_col.width(), row_h));

                                // Native same-name radios form a single Tab stop and let
                                // arrow keys move the selection (prompt.jsx:92-114).
                                let global_resp = ui
                                    .interact(
                                        global_col.expand2(vec2(0.0, 4.0)),
                                        ui.scope_id().with("prompt-global-hit"),
                                        if request.global_selected { Sense::click() } else { Sense::CLICK },
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let mut local_resp = ui.interact(
                                    local_col.expand2(vec2(0.0, 4.0)),
                                    ui.scope_id().with("prompt-local-hit"),
                                    if request.cloud_selected {
                                        Sense::hover()
                                    } else if request.global_selected {
                                        Sense::CLICK
                                    } else {
                                        Sense::click()
                                    },
                                );
                                if !request.cloud_selected {
                                    local_resp =
                                        local_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                }
                                let focused_radio = if global_resp.has_focus() {
                                    Some(&global_resp)
                                } else if local_resp.has_focus() {
                                    Some(&local_resp)
                                } else {
                                    None
                                };
                                let mut switch_scope = false;
                                if let Some(response) = focused_radio {
                                    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter {
                                        horizontal_arrows: true,
                                        vertical_arrows: true,
                                        ..Default::default()
                                    }));
                                    switch_scope = ui.input(|i| {
                                        [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown]
                                            .into_iter()
                                            .any(|arrow| i.key_pressed(arrow))
                                    });
                                }
                                if (global_resp.clicked() && !enter) || (switch_scope && !request.global_selected) {
                                    request.global_selected = true;
                                    global_resp.request_focus();
                                } else if !request.cloud_selected && ((local_resp.clicked() && !enter) || switch_scope) {
                                    request.global_selected = false;
                                    local_resp.request_focus();
                                }

                                let global_radio_center = if rtl {
                                    pos2(global_col.right() - 9.5, global_col.top() + 9.5)
                                } else {
                                    pos2(global_col.left() + 9.5, global_col.top() + 9.5)
                                };
                                radio(ui, global_radio_center, request.global_selected, true, &pal);
                                if global_resp.has_focus() {
                                    ui.painter().circle_stroke(global_radio_center, 9.0, focus_ring);
                                }
                                let global_text_x = if rtl {
                                    global_col.right() - SCOPE_TEXT_INSET - global_galley.size.x
                                } else {
                                    global_col.left() + SCOPE_TEXT_INSET
                                };
                                global_galley.paint(ui.painter(), pos2(global_text_x, global_col.top() + SCOPE_TEXT_OFFSET_Y), pal.text_primary);

                                let local_radio_center = if rtl {
                                    pos2(local_col.right() - 9.5, local_col.top() + 9.5)
                                } else {
                                    pos2(local_col.left() + 9.5, local_col.top() + 9.5)
                                };
                                radio(
                                    ui,
                                    local_radio_center,
                                    !request.global_selected,
                                    !request.cloud_selected,
                                    &pal,
                                );
                                if local_resp.has_focus() {
                                    ui.painter().circle_stroke(local_radio_center, 9.0, focus_ring);
                                }
                                let local_text_x = if rtl {
                                    local_col.right() - SCOPE_TEXT_INSET - local_galley.size.x
                                } else {
                                    local_col.left() + SCOPE_TEXT_INSET
                                };
                                local_galley.paint(
                                    ui.painter(),
                                    pos2(local_text_x, local_col.top() + SCOPE_TEXT_OFFSET_Y),
                                    pal.text_primary.gamma_multiply(if request.cloud_selected { 0.5 } else { 1.0 }),
                                );

                                y += row_h + 24.0;
                            }
                        }

                        if show_cloud {
                            // `.cloud-option { border-top: 1px dashed }` (prompt.css:82-89): the
                            // dashed top border is the first pixel row of the section.
                            for dash in egui::Shape::dashed_line(
                                &[pos2(content.left(), y + 0.5), pos2(content.right(), y + 0.5)],
                                Stroke::new(1.0, pal.ui_black_transparent),
                                3.0,
                                2.0,
                            ) {
                                ui.painter().add(dash);
                            }
                            let can = *can_add_cloud_variable;
                            let label = rw_i18n::t(
                                "gui.gui.cloudVariableOption",
                                "Cloud variable (stored on server)",
                            );
                            let label_style = TextStyle::gui(16.0);
                            let width = SCOPE_TEXT_INSET + text::measure(ui.ctx(), &label, label_style).x;
                            // `padding: 1rem 0` puts the control 16px below the border; the 13px
                            // control keeps its 3px margin (reference capture modal-variable:
                            // box x499..511, y344..356) and the text ink starts at y345.
                            let (check_rect, label_pos, label_align, target) = if rtl {
                                let chk = Rect::from_min_size(
                                    pos2(content.right() - 3.0 - NATIVE_CONTROL_SIZE, y + 20.0),
                                    vec2(NATIVE_CONTROL_SIZE, NATIVE_CONTROL_SIZE),
                                );
                                let tgt = Rect::from_min_size(pos2(content.right() - width.min(content.width()), y + 17.0), vec2(width.min(content.width()), 20.0));
                                (chk, pos2(content.right() - SCOPE_TEXT_INSET, y + 19.0), Align2::RIGHT_TOP, tgt)
                            } else {
                                let chk = Rect::from_min_size(
                                    pos2(content.left() + 3.0, y + 20.0),
                                    vec2(NATIVE_CONTROL_SIZE, NATIVE_CONTROL_SIZE),
                                );
                                let tgt = Rect::from_min_size(pos2(content.left(), y + 17.0), vec2(width.min(content.width()), 20.0));
                                (chk, pos2(content.left() + SCOPE_TEXT_INSET, y + 19.0), Align2::LEFT_TOP, tgt)
                            };
                            let mut cloud_resp =
                                ui.interact(
                                    target,
                                    ui.scope_id().with("prompt-cloud"),
                                    if can { Sense::click() } else { Sense::hover() },
                                );
                            if can {
                                cloud_resp =
                                    cloud_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            }
                            if can && cloud_resp.clicked() && !enter {
                                request.cloud_selected = !request.cloud_selected;
                                if request.cloud_selected {
                                    request.global_selected = true;
                                }
                            }
                            if cloud_resp.has_focus() {
                                ui.painter().rect_stroke(check_rect.expand(2.0), CornerRadius::same(3), focus_ring, StrokeKind::Outside);
                            }
                            // Native Blink checkbox: 13x13, 1px #767676, radius 2, accent fill when
                            // checked. `.disabled-label { opacity: .5 }` (prompt.css:23-25) dims the
                            // whole label when canAddCloudVariable is false.
                            let dim = if can { 1.0 } else { 0.5 };
                            ui.painter().rect(
                                check_rect,
                                CornerRadius::same(NATIVE_CONTROL_RADIUS),
                                if request.cloud_selected { NATIVE_ACCENT } else { pal.input_background },
                                Stroke::new(
                                    1.0,
                                    (if request.cloud_selected { NATIVE_ACCENT } else { NATIVE_CONTROL_BORDER })
                                        .gamma_multiply(dim),
                                ),
                                StrokeKind::Inside,
                            );
                            if request.cloud_selected {
                                let p = |x: f32, y: f32| {
                                    pos2(
                                        check_rect.left() + x * NATIVE_CONTROL_SIZE / 24.0,
                                        check_rect.top() + y * NATIVE_CONTROL_SIZE / 24.0,
                                    )
                                };
                                ui.painter().add(egui::Shape::line(
                                    vec![p(4.0, 12.0), p(10.0, 18.0), p(20.0, 6.0)],
                                    Stroke::new(2.0 * NATIVE_CONTROL_SIZE / 24.0, Color32::WHITE),
                                ));
                            }
                            text::paint_aligned(ui.painter(), label_pos, label_align, &label, label_style,
                                pal.text_primary.gamma_multiply(dim));
                            // `border-top 1px + padding 1rem + 20px line box + padding 1rem` = 53px.
                            y += 53.0;

                            if request.cloud_selected && !*is_adding_cloud_variable_scratch_safe {
                                y += info_message(
                                    ui,
                                    content,
                                    y,
                                    &rw_i18n::t_args(
                                        "tw.scratchUnsafeCloud",
                                        "If you make this cloud variable, the project will exceed Scratch's limit of {number} variables, and some variables will not function if you upload the project to Scratch.",
                                        &[("number", "10")],
                                    ),
                                    &pal,
                                );
                            }
                            // prompt.jsx:138-178 renders the limit warning and sync notice independently.
                            if request.cloud_selected && can {
                                y += info_message(
                                    ui,
                                    content,
                                    y,
                                    &rw_i18n::t_args(
                                        "tw.cantUseCloud",
                                        "Although you can create cloud variables, they won't work unless this project is uploaded to Scratch or converted using a tool like the {packager}.",
                                        &[("packager", "TurboWarp Packager")],
                                    ),
                                    &pal,
                                );
                            }
                        }
                    }
                }

                // ボタン（Tab順: Cancel -> OK）
                // scratch-gui components/prompt/prompt.css:58-80 (padding: 0.75rem 1rem, border-radius: 0.25rem, font-weight: 600, font-size: 0.85rem, gap: 0.5rem)
                let ok_label = rw_i18n::t("gui.prompt.ok", "OK");
                let cancel_label = rw_i18n::t("gui.prompt.cancel", "Cancel");
                let button_style = TextStyle::gui(BUTTON_FONT_SIZE).weight(text::Weight::SemiBold);
                let ok_width = text::measure(ui.ctx(), &ok_label, button_style).x + 32.0;
                let cancel_width = text::measure(ui.ctx(), &cancel_label, button_style).x + 34.0;
                let button_y = content.top().max(y) + 1.0;
                // `.button-row button { padding: 0.75rem 1rem }` gives 41px with the 1px border of
                // the cancel button; `.ok-button { border: $looks-secondary }` resets
                // border-style to none, so the OK button is 2px shorter and baseline alignment
                // leaves it 1px lower (prompt.css:58-72). Reference capture modal-list:
                // Cancel y324..364, OK y325..363.
                let (cancel_rect, ok_rect) = if rtl {
                    let ok_r = Rect::from_min_size(pos2(content.left(), button_y), vec2(ok_width, BUTTON_HEIGHT));
                    let cancel_r = Rect::from_min_size(pos2(ok_r.right() + BUTTON_GAP, button_y - 1.0), vec2(cancel_width, BUTTON_HEIGHT_BORDERED));
                    (cancel_r, ok_r)
                } else {
                    let ok_r = Rect::from_min_size(pos2(content.right() - ok_width, button_y), vec2(ok_width, BUTTON_HEIGHT));
                    let cancel_r = Rect::from_min_size(pos2(ok_r.left() - BUTTON_GAP - cancel_width, button_y - 1.0), vec2(cancel_width, BUTTON_HEIGHT_BORDERED));
                    (cancel_r, ok_r)
                };

                let cancel_resp = ui
                    .interact(cancel_rect, ui.scope_id().with("prompt-cancel"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect(
                    cancel_rect,
                    CornerRadius::same(BUTTON_RADIUS),
                    Color32::WHITE, // prompt.css:61 (background: white)
                    Stroke::new(1.0, pal.ui_black_transparent),
                    StrokeKind::Inside,
                );
                if cancel_resp.has_focus() {
                    ui.painter().rect_stroke(cancel_rect, CornerRadius::same(BUTTON_RADIUS), focus_ring, StrokeKind::Outside);
                }
                text::paint_aligned(ui.painter(),
                    cancel_rect.center(),
                    Align2::CENTER_CENTER,
                    &cancel_label,
                    button_style,
                    Color32::BLACK, // prompt.css:62 (color: black)
                );

                let ok_resp = ui
                    .interact(ok_rect, ui.scope_id().with("prompt-ok"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(ok_rect, CornerRadius::same(BUTTON_RADIUS), pal.looks_secondary);
                if ok_resp.has_focus() {
                    ui.painter().rect_stroke(ok_rect, CornerRadius::same(BUTTON_RADIUS), focus_ring, StrokeKind::Outside);
                }
                text::paint_aligned(ui.painter(),
                    ok_rect.center(),
                    Align2::CENTER_CENTER,
                    &ok_label,
                    button_style,
                    Color32::WHITE,
                );

                ok |= ok_resp.clicked();
                cancel |= cancel_resp.clicked();
                let used_height = (cancel_rect.bottom() + 24.0 - content.top()).max(0.0);
                ui.allocate_rect(
                    Rect::from_min_size(content.min, vec2(content.width(), used_height)),
                    Sense::hover(),
                );
            });
        });
        if frame.close {
            cancel = true;
        }
    }

    if ok && !cancel {
        if let Some(request) = state.modals.prompt.take() {
            let (scope, is_cloud) = match &request.kind {
                PromptKind::Text => (VariableScope::Global, false),
                PromptKind::Variable { .. } => (
                    if request.cloud_selected || request.global_selected {
                        VariableScope::Global
                    } else {
                        VariableScope::Local
                    },
                    request.cloud_selected,
                ),
            };
            state.modals.push_prompt_result(PromptOutcome {
                id: request.id,
                value: request.value,
                scope,
                is_cloud,
            });
        }
        state.modals.close();
        return;
    }
    if cancel {
        state.modals.close();
    }
    let _ = rt;
}

// scratch-gui components/prompt/prompt.css:39-44 (.info-message: font-size: .875rem; margin-bottom: 1.5rem)
fn info_message(ui: &Ui, content: Rect, y: f32, text: &str, pal: &Palette) -> f32 {
    let galley = text::layout(
        ui.ctx(),
        text,
        TextStyle::gui(INFO_FONT_SIZE),
        Overflow::Wrap(content.width()),
    );
    let height = galley.size.y;
    galley.paint(
        ui.painter(),
        pos2(content.center().x - galley.size.x / 2.0, y),
        pal.text_primary,
    );
    height + SECTION_MARGIN_BOTTOM
}

/// Blink の native radio (`accent-color: auto`)。13px の輪 1px と、選択時の 7px の点。
/// scratch-gui は radio に色を与えない（prompt.css:15-17 は margin のみ）ので、
/// 参考画像の rgb(0,117,255) / rgb(118,118,118) がそのまま UA の色になる。
fn radio(ui: &Ui, center: egui::Pos2, selected: bool, enabled: bool, pal: &Palette) {
    let outline = if selected {
        NATIVE_ACCENT
    } else if enabled {
        NATIVE_CONTROL_BORDER
    } else {
        NATIVE_CONTROL_BORDER.gamma_multiply(0.5)
    };
    // egui draws a circle's stroke outside its radius, so a 5.5px radius with a 1px stroke covers
    // 5.5..6.5px from the centre: exactly the reference's 13px box with a 1px ring
    // (modal-list: ring x499..511, y283..295 for a centre at 505.5/289.5).
    ui.painter()
        .circle(center, 5.5, pal.input_background, Stroke::new(1.0, outline));
    if selected {
        // Blink's inner dot covers 7px plus the 40% columns on each side (reference rows
        // y285/293 and columns x501/509 are rgb(159,203,255)).
        ui.painter().circle_filled(center, 3.9, NATIVE_ACCENT);
    }
}

/// 本文のテキストを Blink の LCD (subpixel) カバレッジで描く。プロンプトの `.body` は
/// 不透明な `$ui-modal-background` なので、Chromium はラベルの文字をサブピクセルで
/// ラスタライズする（参考画像 modal-list の `.label` は chroma 112 の色フリンジを持つ）。
fn paint_opaque_text(
    ui: &Ui,
    position: egui::Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    #[cfg(target_arch = "wasm32")]
    if text::paint_opaque(
        ui.ctx(),
        ui.painter(),
        Rect::from_min_size(position, layout.size),
        layout,
        color,
        background,
    )
    .is_some()
    {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = background;
    layout.paint(ui.painter(), position, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_bridge::NullRuntime;
    use rw_core::PromptRequest;

    fn make_variable_prompt(cloud_selected: bool) -> PromptRequest {
        PromptRequest {
            id: 1,
            title: "New Variable".into(),
            label: "New variable name:".into(),
            default_value: String::new(),
            value: String::new(),
            global_selected: true,
            cloud_selected,
            kind: PromptKind::Variable {
                show_variable_options: true,
                is_stage: false,
                show_list_message: false,
                show_cloud_option: true,
                can_add_cloud_variable: true,
                is_adding_cloud_variable_scratch_safe: true,
            },
        }
    }

    #[test]
    fn cloud_option_follows_the_cloud_setting_and_disables_the_checkbox() {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));

        fn count_dashes(shape: &egui::Shape) -> usize {
            match shape {
                egui::Shape::Path(_) | egui::Shape::LineSegment { .. } => 1,
                egui::Shape::Vec(v) => v.iter().map(count_dashes).sum(),
                _ => 0,
            }
        }
        let count_line_segments = |shapes: &[egui::epaint::ClippedShape]| -> usize {
            shapes.iter().map(|cs| count_dashes(&cs.shape)).sum()
        };

        let run_prompt =
            |enabled: bool, can_add: bool, cloud_selected: bool| -> (bool, usize, f32) {
                let ctx = egui::Context::default();
                let theme = Theme::default();
                theme.install(&ctx);
                let mut rt = NullRuntime::default();
                // A standalone editor has no cloud server (available=false) but still lets you create
                // cloud variables, like the reference playground (`playground/render-gui.jsx:10`).
                let mut state = AppState {
                    can_use_cloud_variables: false,
                    cloud_variables_enabled: enabled,
                    ..Default::default()
                };
                let mut prompt = make_variable_prompt(cloud_selected);
                if let PromptKind::Variable {
                    can_add_cloud_variable,
                    ..
                } = &mut prompt.kind
                {
                    *can_add_cloud_variable = can_add;
                }
                state.modals.prompt = Some(prompt);
                state.modals.open(rw_core::ModalKind::Prompt);
                let mut dashes = 0;
                // Run 2 frames so anchored egui::Modal completes its sizing pass and paints.
                for _ in 0..2 {
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ui| {
                            show(ui.ctx(), &mut state, &mut rt, &theme);
                        },
                    );
                    dashes = count_line_segments(&out.shapes);
                    out.textures_delta.clear();
                }
                let height = ctx
                    .memory(|m| m.area_rect(egui::Id::unique("prompt-modal")))
                    .map_or(0.0, |r| r.height());
                let cloud_selected = state.modals.prompt.as_ref().unwrap().cloud_selected;
                (cloud_selected, dashes, height)
            };

        // No cloud server: the checkbox still renders (prompt.jsx:116-133).
        let (_, on_dashes, on_height) = run_prompt(true, true, false);
        assert!(
            on_dashes > 10,
            "cloud section dashed divider must render (dashes={on_dashes})"
        );

        // `canAddCloudVariable == false` only disables the checkbox; the section stays.
        let (_, limited_dashes, limited_height) = run_prompt(true, false, false);
        assert!(
            limited_dashes > 10,
            "a disabled cloud checkbox still renders its section (dashes={limited_dashes})"
        );
        assert!(
            (limited_height - on_height).abs() < 1.0,
            "disabling the checkbox must not change the modal height \
             (on={on_height}, disabled={limited_height})"
        );

        // `cloud_variables_enabled == false` (Edit > Disable Cloud Variables or the
        // tw-disable-cloud-variables addon) hides the whole section, like `canUseCloud` false.
        let (disabled_selected, disabled_dashes, disabled_height) = run_prompt(false, true, true);
        assert!(
            !disabled_selected,
            "hidden cloud option must force cloud_selected = false"
        );
        assert!(
            on_dashes >= disabled_dashes + 30,
            "cloud section must be omitted when cloud variables are disabled \
             (on={on_dashes}, off={disabled_dashes})"
        );
        assert!(
            disabled_height + 40.0 < on_height,
            "modal must shrink when the cloud section is omitted \
             (on={on_height}, off={disabled_height})"
        );
    }

    /// Runs one egui frame (text measurement needs a live font atlas) and lets `f` inspect the
    /// rendered context.
    fn run_frame(ctx: &egui::Context, f: impl FnOnce(&egui::Context)) {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));
        let mut f = Some(f);
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                if let Some(f) = f.take() {
                    f(ui.ctx());
                }
            },
        )
        .drop_without_applying_deltas();
    }

    #[test]
    fn scope_options_keep_both_labels_on_one_line() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        // .body padding 1.5rem 2.25rem inside the 360px prompt (prompt.css:5,10) minus borders.
        let content = Rect::from_min_size(pos2(496.0, 300.0), vec2(WIDTH - 2.0 * 36.0, 0.0));
        let style = TextStyle::gui(16.0);
        let global = "For all sprites";
        let local = "For this sprite only";

        run_frame(&ctx, |ctx| {
            let (global_col, local_col, wrap) =
                scope_option_columns(ctx, content, global, local, style, false);
            assert_eq!(
                global_col.left(),
                content.left(),
                "first label starts at the row's left edge"
            );
            assert!(
                (local_col.right() - content.right()).abs() <= 0.5,
                "second label is right-aligned by justify-content: space-between, got {local_col:?}"
            );
            let lines = |value: &str, wrap: f32| {
                text::layout(ctx, value, style, Overflow::Wrap(wrap))
                    .lines
                    .len()
            };
            assert_eq!(
                lines(global, wrap),
                1,
                "For all sprites must stay on one line"
            );
            assert_eq!(
                lines(local, wrap),
                1,
                "For this sprite only must stay on one line (wrap width {wrap})"
            );
            // Sanity: the same text still wraps when the available width is small, so the
            // single-line result above is not an artifact of layout never wrapping.
            assert!(lines(local, 60.0) > 1);
        });
    }

    #[test]
    fn scope_options_fall_back_to_wrapped_half_columns_when_too_long() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let content = Rect::from_min_size(pos2(496.0, 300.0), vec2(WIDTH - 2.0 * 36.0, 0.0));
        let style = TextStyle::gui(16.0);
        run_frame(&ctx, |ctx| {
            let (global_col, local_col, wrap) = scope_option_columns(
                ctx,
                content,
                "For all sprites in this project",
                "For this sprite only in this project",
                style,
                false,
            );
            assert_eq!(global_col.left(), content.left());
            assert!(
                (global_col.right() - local_col.left()).abs() <= 12.5,
                "half columns keep the 12px gap"
            );
            assert!(
                wrap < content.width() / 2.0,
                "wrapped columns get half the row width"
            );
        });
    }
}
