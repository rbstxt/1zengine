use egui::{Align2, Color32, Context, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_bridge::Runtime;
use rw_i18n::{addon_msg, addon_msg_args};
use rw_theme::{
    Mode, TextInput, Theme,
    text::{self, Overflow, TextStyle, Weight},
};

use super::frame::{self, ModalSpec, Palette, modal};

/// `.mediaRecorderPopup { width: 700px }`.
// scratch-gui addons/addons/mediarecorder/style.css:3
const MODAL_WIDTH: f32 = 700.0;
/// `.mediaRecorderPopup { max-width: 85% }`.
// scratch-gui addons/addons/mediarecorder/style.css:5
const MODAL_MAX_WIDTH_RATIO: f32 = 0.85;
/// `.mediaRecorderPopup { max-height: min(800px, 80vh) }`.
// scratch-gui addons/addons/mediarecorder/style.css:4
const MODAL_MAX_HEIGHT: f32 = 800.0;
const MODAL_MAX_HEIGHT_RATIO: f32 = 0.8;
/// `.mediaRecorderPopup { margin-top: 12vh }`.
// scratch-gui addons/addons/mediarecorder/style.css:6
const MODAL_TOP_RATIO: f32 = 0.12;
/// `.mediaRecorderPopupContent { padding: 1.5rem 2.25rem }`.
// scratch-gui addons/addons/mediarecorder/style.css:13
const BODY_PAD_Y: f32 = 24.0;
const BODY_PAD_X: f32 = 36.0;
/// `.mediaRecorderPopup p { margin: 0.5rem auto }`: adjacent paragraph margins collapse to 8px,
/// and the first paragraph's 8px top margin does not collapse out of the padded parent.
// scratch-gui addons/addons/mediarecorder/style.css:18
const PARAGRAPH_MARGIN: f32 = 8.0;
/// `.mediaRecorderPopup p :last-child { margin-left: 1rem }` sets the gap between a `<label>` and
/// its input.
// scratch-gui addons/addons/mediarecorder/style.css:21-28
const LABEL_GAP: f32 = 16.0;
/// `#recordOptionSecondsInput, #recordOptionDelayInput { width: 6rem }`.
// scratch-gui addons/addons/mediarecorder/style.css:41
const INPUT_WIDTH: f32 = 96.0;
/// `.variable-name-text-input { height: 3rem; padding: 0 1rem; border-radius: 5px; ... }`.
// scratch-gui components/prompt/prompt.css:27-37
const INPUT_HEIGHT: f32 = 48.0;
/// `.variable-name-text-input { margin-bottom: 1.5rem }`: the input is an inline-block, so its
/// margin stays inside its paragraph instead of collapsing through it.
// scratch-gui components/prompt/prompt.css:28
const INPUT_MARGIN_BOTTOM: f32 = 24.0;
const INPUT_PAD_X: f32 = 16.0;
const INPUT_RADIUS: u8 = 5;
const INPUT_FONT_SIZE: f32 = 14.0;
/// `p { font-size: 1rem; line-height: 1.5em }`.
// scratch-gui css/typography.css:10-13
const BODY_FONT_SIZE: f32 = 16.0;
const BODY_LINE_HEIGHT: f32 = 24.0;
/// `.mediaRecorderPopupOption { display: flex; align-items: center; height: 1.5rem }`: each
/// option paragraph is exactly one 24px line box.
// scratch-gui addons/addons/mediarecorder/style.css:30-37
const OPTION_ROW_HEIGHT: f32 = BODY_LINE_HEIGHT;
/// `.mediaRecorderPopupButtons { margin-top: 1.5rem }`.
// scratch-gui addons/addons/mediarecorder/style.css:44-46
const BUTTON_ROW_MARGIN_TOP: f32 = 24.0;
/// `.button-row button { padding: 0.75rem 1rem; border-radius: 0.25rem; font-weight: 600;
/// font-size: 0.85rem; background: white; border: 1px solid $ui-black-transparent }` and
/// `.ok-button { background: $looks-secondary; border: $looks-secondary; color: white }`.
// scratch-gui components/prompt/prompt.css:58-72
const BUTTON_FONT_SIZE: f32 = 13.6;
const BUTTON_PAD_Y: f32 = 12.0;
const BUTTON_PAD_X: f32 = 16.0;
const BUTTON_RADIUS: u8 = 4;
const BUTTON_BORDER: f32 = 1.0;
/// `font-size: 0.85rem` with `line-height: normal` gives a 20.5px line box in Blink at dpr 2, so
/// the bordered Cancel button is 46.5px tall (reference capture rec1.png: its white box spans
/// y1239..1332 device px = 46.5 CSS px) and the borderless OK button is 44.5px, one pixel lower
/// on the shared baseline.
// scratch-gui components/prompt/prompt.css:58-80
const BUTTON_LINE_HEIGHT: f32 = 20.5;
/// `[dir="ltr"] .button-row button + button { margin-left: 0.5rem }`.
// scratch-gui components/prompt/prompt.css:74-80
const BUTTON_GAP: f32 = 8.0;
/// Native Blink `input[type=checkbox]`: a 13x13 face with a 1px ring and a 2px radius. normalize
/// removes its UA margin (`lib/normalize.css:2` `button,input{...margin:0}`), so the face starts
/// at the flex line's inline start. `height: 1.5rem` stretches the element to the paragraph height
/// and `align-items: center` centres the painted face. Reference rec1.png: face x1202..1227 of a
/// body content edge at x1202 (13 CSS px), rows y962..987 inside paragraphs y957..1005.
// scratch-gui addons/addons/mediarecorder/style.css:30-37
const CHECKBOX_FACE: f32 = 13.0;
const CHECKBOX_RADIUS: u8 = 2;
/// `:root { color-scheme: var(--color-scheme) }` (scratch-gui lib/themes/global-styles.css:7,
/// lib/themes/gui/light.js:2, dark.js:2) selects Blink's UA form-control palette.
///
/// Light: accent `#0075FF`, ring `#767676` (`rgb(118,118,118)`, read from the reference capture
/// of the prompt's radio and checkbox). Dark: accent `rgb(153,200,255)`, check `rgb(59,59,59)`,
/// and the unchecked control is an `rgb(133,133,133)` ring around a `rgb(59,59,59)` face — all
/// read from rec1.png's 26x26 device-pixel checkboxes.
const LIGHT_ACCENT: Color32 = Color32::from_rgb(0, 117, 255);
const LIGHT_BORDER: Color32 = Color32::from_rgb(118, 118, 118);
const DARK_ACCENT: Color32 = Color32::from_rgb(153, 200, 255);
const DARK_BORDER: Color32 = Color32::from_rgb(133, 133, 133);
const DARK_FACE: Color32 = Color32::from_rgb(59, 59, 59);

#[derive(Clone)]
struct Options {
    extension: String,
    duration: String,
    delay: String,
    audio: bool,
    microphone: bool,
    after_flag: bool,
    until_stop: bool,
}

/// Vertical extent of the popup body, measured from the header's bottom edge.
struct Layout {
    description_height: f32,
    /// Height of one number paragraph: the 48px inline-block input plus its 24px bottom margin.
    number_row_height: f32,
    /// Distance from the body's top edge to the button row's top edge: the padding, every field
    /// row and the 24px gap that the last paragraph's 8px margin collapses into.
    fields_height: f32,
    button_row_height: f32,
    body_height: f32,
}

impl Layout {
    fn measure(ui: &Ui, content_width: f32, description: &str) -> Self {
        let description_height = text::layout(
            ui.ctx(),
            description,
            TextStyle::gui(BODY_FONT_SIZE).line_height(BODY_LINE_HEIGHT),
            Overflow::Wrap(content_width),
        )
        .size
        .y
        .max(BODY_LINE_HEIGHT);
        let number_row_height = INPUT_HEIGHT + INPUT_MARGIN_BOTTOM;
        // `.mediaRecorderPopupContent` padding, then Blink's collapsed margins between the six
        // paragraphs: 8px after the top padding, 8px between the others (each `margin: 0.5rem`
        // top and bottom collapses with its neighbour) and the last paragraph's 8px bottom margin
        // collapsing with `.mediaRecorderPopupButtons`'s 24px `margin-top`.
        // scratch-gui addons/addons/mediarecorder/style.css:12-18,44-46
        let fields_height = BODY_PAD_Y
            + PARAGRAPH_MARGIN
            + description_height
            + PARAGRAPH_MARGIN
            + number_row_height
            + PARAGRAPH_MARGIN
            + number_row_height
            + PARAGRAPH_MARGIN
            + OPTION_ROW_HEIGHT
            + PARAGRAPH_MARGIN
            + OPTION_ROW_HEIGHT
            + PARAGRAPH_MARGIN
            + OPTION_ROW_HEIGHT
            + PARAGRAPH_MARGIN
            + OPTION_ROW_HEIGHT
            + BUTTON_ROW_MARGIN_TOP;
        // `.button-row` is a block whose tallest child is the bordered Cancel button; the
        // `.ok-button` resets `border` to a colour, which drops the border width to 0.
        let button_row_height = BUTTON_LINE_HEIGHT + BUTTON_PAD_Y * 2.0 + BUTTON_BORDER * 2.0;
        Self {
            description_height,
            number_row_height,
            fields_height,
            button_row_height,
            body_height: fields_height + button_row_height + BODY_PAD_Y,
        }
    }
}

fn id() -> Id {
    Id::unique("stage-recording-options")
}

pub(crate) fn open(ctx: &Context, extension: &str) {
    // scratch-gui addons/mediarecorder/userscript.js:47-158.
    ctx.data_mut(|data| {
        data.insert_temp(
            id(),
            Options {
                extension: format!(".{extension}"),
                duration: "30".into(),
                delay: "0".into(),
                audio: true,
                microphone: false,
                after_flag: true,
                until_stop: true,
            },
        )
    });
}

pub fn show(ctx: &Context, rt: &mut dyn Runtime, theme: &Theme, editor: bool) -> bool {
    let Some(mut options) = ctx.data(|data| data.get_temp::<Options>(id())) else {
        return false;
    };
    if !editor {
        ctx.data_mut(|data| data.remove::<Options>(id()));
        return false;
    }
    let viewport = ctx.content_rect();
    // `.mediaRecorderPopup` is `box-sizing: border-box` (style.css:2), so `width: 700px` already
    // includes the modal's 4px border on both sides. `frame::modal` grows the painted box by
    // `BORDER * 4` (2 inside `set_width`, 2 from the frame's own stroke), hence `BORDER * 4`.
    // scratch-gui addons/addons/mediarecorder/style.css:1-10, components/modal/modal.css:20-30.
    let outer = MODAL_WIDTH.min(viewport.width() * MODAL_MAX_WIDTH_RATIO);
    let spec = ModalSpec::new(addon_msg("mediarecorder/option-title"))
        .width(outer - frame::BORDER * 4.0)
        .top(viewport.height() * MODAL_TOP_RATIO)
        .fixed_top();
    let response = modal(ctx, theme, "stage-recording", &spec, |ui, _| {
        let pal = super::frame::palette(theme);
        let content_width = (ui.available_width() - BODY_PAD_X * 2.0).max(0.0);
        let description = addon_msg_args(
            "mediarecorder/record-description",
            &[("extension", &options.extension)],
        );
        let layout = Layout::measure(ui, content_width, &description);
        // `max-height: min(800px, 80vh)` clips the popup below its header and border.
        let max_body = (viewport.height() * MODAL_MAX_HEIGHT_RATIO).min(MODAL_MAX_HEIGHT)
            - super::frame::HEADER_HEIGHT
            - frame::BORDER * 2.0;
        if layout.body_height <= max_body {
            // `layout.fields_height` already ends with the 24px gap that the last paragraph's 8px
            // bottom margin collapses into.
            let origin = ui.cursor().min;
            fields(ui, theme, &pal, &layout, &description, &mut options);
            let row = Rect::from_min_size(
                pos2(origin.x + BODY_PAD_X, origin.y + layout.fields_height),
                vec2(content_width, layout.button_row_height),
            );
            let (cancel, start) = buttons(ui, &pal, row);
            // The content box ends with the popup's 24px bottom padding.
            ui.allocate_rect(
                Rect::from_min_size(
                    pos2(
                        origin.x,
                        origin.y + layout.body_height - BODY_PAD_Y,
                    ),
                    vec2(ui.available_width(), BODY_PAD_Y),
                ),
                Sense::hover(),
            );
            return (cancel, start);
        }
        // `overflow-y: auto` with `max-height: min(800px, 80vh)`. Upstream scrolls the footer with
        // the fields; the bug report was that the buttons ended up unreachable, so the row is
        // pinned to the bottom of the popup while only the fields scroll. The popup keeps the
        // upstream width, padding and row rhythm, so the normal-size rendering is identical.
        // scratch-gui addons/addons/mediarecorder/style.css:1-10.
        let scroll_height =
            (max_body - BUTTON_ROW_MARGIN_TOP - layout.button_row_height - BODY_PAD_Y).max(0.0);
        ui.spacing_mut().scroll.fade.strength = 0.0;
        let origin = ui.cursor().min;
        egui::ScrollArea::vertical()
            .id_salt("stage-recording-fields")
            .max_height(scroll_height)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                fields(ui, theme, &pal, &layout, &description, &mut options);
            });
        // Paint the button row at the popup's bottom edge so it is always reachable.
        let row = Rect::from_min_size(
            pos2(
                origin.x + BODY_PAD_X,
                origin.y + scroll_height + BUTTON_ROW_MARGIN_TOP,
            ),
            vec2(content_width, layout.button_row_height),
        );
        let (cancel, start) = buttons(ui, &pal, row);
        ui.allocate_rect(
            Rect::from_min_size(
                pos2(
                    origin.x,
                    origin.y + scroll_height + BUTTON_ROW_MARGIN_TOP + layout.button_row_height,
                ),
                vec2(ui.available_width(), BODY_PAD_Y),
            ),
            Sense::hover(),
        );
        (cancel, start)
    });
    let (cancel, start) = response.inner.unwrap_or_default();
    let start = start && !response.close;
    if start {
        super::super::menu_bar::raw(
            rt,
            "stageRecording.start",
            &serde_json::json!([{
                "duration": duration_value(&options.duration, 1),
                "delay": duration_value(&options.delay, 0),
                "audio": options.audio,
                "microphone": options.microphone,
                "afterFlag": options.after_flag,
                "untilStop": options.after_flag && options.until_stop,
            }])
            .to_string(),
        );
    }
    if response.close || cancel || start {
        ctx.data_mut(|data| data.remove::<Options>(id()));
    } else {
        ctx.data_mut(|data| data.insert_temp(id(), options));
    }
    true
}

/// Paints every `.mediaRecorderPopupContent` field row (paragraphs, options); the button row is
/// painted by the caller so it can be pinned when the body scrolls.
fn fields(
    ui: &mut Ui,
    theme: &Theme,
    pal: &Palette,
    layout: &Layout,
    description: &str,
    options: &mut Options,
) {
    // Reserve the whole field block up front: the rows paint at explicit rects, so this is what
    // gives the scroll area its content height.
    let origin = ui.cursor().min;
    ui.allocate_rect(
        Rect::from_min_size(origin, vec2(ui.available_width(), layout.fields_height)),
        Sense::hover(),
    );
    let content = Rect::from_min_size(
        pos2(origin.x + BODY_PAD_X, origin.y),
        vec2(ui.available_width() - BODY_PAD_X * 2.0, layout.fields_height),
    );
    let mut y = content.top() + BODY_PAD_Y + PARAGRAPH_MARGIN;

    let galley = text::layout(
        ui.ctx(),
        description,
        TextStyle::gui(BODY_FONT_SIZE).line_height(BODY_LINE_HEIGHT),
        Overflow::Wrap(content.width()),
    );
    // The opaque `$ui-modal-background` lets Blink rasterize the paragraph with LCD coverage.
    paint_opaque_text(
        ui,
        pos2(content.left(), y),
        &galley,
        pal.text_primary,
        pal.modal_background,
    );
    y += layout.description_height + PARAGRAPH_MARGIN;

    number_row(
        ui,
        theme,
        pal,
        "mediarecorder/record-duration",
        Rect::from_min_size(
            pos2(content.left(), y),
            vec2(content.width(), layout.number_row_height),
        ),
        &mut options.duration,
    );
    y += layout.number_row_height + PARAGRAPH_MARGIN;
    number_row(
        ui,
        theme,
        pal,
        "mediarecorder/start-delay",
        Rect::from_min_size(
            pos2(content.left(), y),
            vec2(content.width(), layout.number_row_height),
        ),
        &mut options.delay,
    );
    y += layout.number_row_height + PARAGRAPH_MARGIN;

    let row = vec2(content.width(), OPTION_ROW_HEIGHT);
    option_row(
        ui,
        theme,
        pal,
        "mediarecorder/record-audio",
        Rect::from_min_size(pos2(content.left(), y), row),
        &mut options.audio,
        true,
    )
    .on_hover_text(addon_msg("mediarecorder/record-audio-description"));
    y += OPTION_ROW_HEIGHT + PARAGRAPH_MARGIN;
    option_row(
        ui,
        theme,
        pal,
        "mediarecorder/record-mic",
        Rect::from_min_size(pos2(content.left(), y), row),
        &mut options.microphone,
        true,
    );
    y += OPTION_ROW_HEIGHT + PARAGRAPH_MARGIN;
    option_row(
        ui,
        theme,
        pal,
        "mediarecorder/record-after-flag",
        Rect::from_min_size(pos2(content.left(), y), row),
        &mut options.after_flag,
        true,
    );
    y += OPTION_ROW_HEIGHT + PARAGRAPH_MARGIN;
    let stop = option_row(
        ui,
        theme,
        pal,
        "mediarecorder/record-until-stop",
        Rect::from_min_size(pos2(content.left(), y), row),
        &mut options.until_stop,
        options.after_flag,
    );
    if !options.after_flag {
        stop.on_hover_text(addon_msg_args(
            "mediarecorder/record-until-stop-disabled",
            &[(
                "afterFlagOption",
                addon_msg("mediarecorder/record-after-flag"),
            )],
        ));
    }
}

fn duration_value(value: &str, min: u16) -> u16 {
    value
        .parse::<u32>()
        .unwrap_or(u32::from(min))
        .clamp(u32::from(min), 600) as u16
}

fn number_row(
    ui: &mut Ui,
    theme: &Theme,
    pal: &Palette,
    label: &str,
    row: Rect,
    value: &mut String,
) {
    // `<label>` then `<input class="variable-name-text-input">` (mediarecorder/userscript.js:47-81).
    // Both are inline boxes on one line: the label's 24px line box is centred on the 48px input,
    // and the input's 16px `margin-left` sets the gap.
    let label = addon_msg(label);
    let style = TextStyle::gui(BODY_FONT_SIZE).line_height(BODY_LINE_HEIGHT);
    let rtl = rw_i18n::is_rtl();
    let (label_x, label_align, input_x) = if rtl {
        let input_x = row.right() - INPUT_WIDTH;
        (input_x - LABEL_GAP, Align2::RIGHT_CENTER, input_x)
    } else {
        (
            row.left(),
            Align2::LEFT_CENTER,
            row.left() + text::measure_width(ui.ctx(), label, style) + LABEL_GAP,
        )
    };
    text::paint_aligned(
        ui.painter(),
        pos2(label_x, row.top() + INPUT_HEIGHT * 0.5),
        label_align,
        label,
        style,
        pal.text_primary,
    );
    let rect = Rect::from_min_size(pos2(input_x, row.top()), vec2(INPUT_WIDTH, INPUT_HEIGHT));
    let id = ui.scope_id().with(label);
    ui.painter().rect(
        rect,
        INPUT_RADIUS,
        theme.input_background,
        Stroke::new(1.0, pal.ui_black_transparent),
        StrokeKind::Inside,
    );
    let response = ui.add(
        TextInput::unframed(
            value,
            rect.shrink2(vec2(INPUT_PAD_X, 0.0)),
            TextStyle::gui(INPUT_FONT_SIZE),
            theme.text_primary_transparent,
        )
        .id(id)
        .right_aligned(rtl)
        .background(theme.input_background),
    );
    if response.changed() {
        value.retain(|c| c.is_ascii_digit());
    }
}

fn option_row(
    ui: &mut Ui,
    theme: &Theme,
    pal: &Palette,
    label: &str,
    row: Rect,
    checked: &mut bool,
    enabled: bool,
) -> egui::Response {
    // `<p class="mediaRecorderPopupOption">` is `display: flex; align-items: center` around the
    // native checkbox and its `<label>` (mediarecorder/userscript.js:83-158, style.css:30-37).
    let response = ui.interact(
        row,
        ui.scope_id().with(label),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if response.clicked() {
        *checked = !*checked;
    }
    let rtl = rw_i18n::is_rtl();
    let face_x = if rtl {
        row.right() - CHECKBOX_FACE
    } else {
        row.left()
    };
    let check = Rect::from_center_size(
        pos2(face_x + CHECKBOX_FACE * 0.5, row.center().y),
        vec2(CHECKBOX_FACE, CHECKBOX_FACE),
    );
    paint_checkbox(ui, theme, check, *checked, enabled);
    let text_x = if rtl {
        check.left() - LABEL_GAP
    } else {
        check.right() + LABEL_GAP
    };
    text::paint_aligned(
        ui.painter(),
        pos2(text_x, row.center().y),
        if rtl {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        },
        addon_msg(label),
        TextStyle::gui(BODY_FONT_SIZE).line_height(BODY_LINE_HEIGHT),
        pal.text_primary,
    );
    response
}

fn paint_checkbox(ui: &Ui, theme: &Theme, rect: Rect, checked: bool, enabled: bool) {
    let dark = theme.color_scheme == Mode::Dark;
    let dim = if enabled { 1.0 } else { 0.5 };
    let accent = if dark { DARK_ACCENT } else { LIGHT_ACCENT }.gamma_multiply(dim);
    let border = if dark { DARK_BORDER } else { LIGHT_BORDER }.gamma_multiply(dim);
    let face = (if dark { DARK_FACE } else { Color32::WHITE }).gamma_multiply(dim);
    if checked {
        ui.painter().rect_filled(rect, CHECKBOX_RADIUS, accent);
        // rec1.png shows the glyph at rgb(59,59,59) inside rgb(153,200,255) in the dark palette;
        // the light palette's blue accent takes a white check.
        let ink = (if dark { DARK_FACE } else { Color32::WHITE }).gamma_multiply(dim);
        let s = rect.width();
        let p = |x: f32, y: f32| pos2(rect.left() + x * s, rect.top() + y * s);
        // Blink's checkbox tick, scaled to the 13px face.
        rounded_polyline(
            ui.painter(),
            &[p(0.18, 0.52), p(0.41, 0.74), p(0.82, 0.26)],
            Stroke::new(1.7, ink),
        );
    } else {
        ui.painter().rect(
            rect,
            CHECKBOX_RADIUS,
            face,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }
}

/// Stroke a polyline with round caps and joins, like an SVG's
/// `stroke-linecap="round"; stroke-linejoin="round"`. egui's `Shape::line` uses butt caps.
fn rounded_polyline(painter: &egui::Painter, points: &[egui::Pos2], stroke: Stroke) {
    if points.len() < 2 {
        return;
    }
    painter.add(egui::Shape::line(points.to_vec(), stroke));
    let radius = stroke.width * 0.5;
    for point in points {
        painter.circle_filled(*point, radius, stroke.color);
    }
}

fn buttons(ui: &mut Ui, pal: &Palette, row: Rect) -> (bool, bool) {
    // `.button-row { text-align: right }` lays the inline-block buttons on one baseline;
    // `[dir=ltr] .button-row button + button { margin-left: 0.5rem }`. The Cancel button's 1px
    // border makes it 2px taller, so its top is 2px above the OK button's.
    // scratch-gui components/prompt/prompt.css:53-80.
    let style = TextStyle::gui(BUTTON_FONT_SIZE)
        .weight(Weight::SemiBold)
        .line_height(BUTTON_LINE_HEIGHT);
    let cancel_label = addon_msg("mediarecorder/cancel");
    let start_label = addon_msg("mediarecorder/start");
    let cancel_width = text::measure_width(ui.ctx(), cancel_label, style)
        + BUTTON_PAD_X * 2.0
        + BUTTON_BORDER * 2.0;
    let start_width = text::measure_width(ui.ctx(), start_label, style) + BUTTON_PAD_X * 2.0;
    let cancel_height = BUTTON_LINE_HEIGHT + BUTTON_PAD_Y * 2.0 + BUTTON_BORDER * 2.0;
    let start_height = BUTTON_LINE_HEIGHT + BUTTON_PAD_Y * 2.0;
    let (cancel_rect, start_rect) = if rw_i18n::is_rtl() {
        let start = Rect::from_min_size(
            pos2(row.left(), row.top() + BUTTON_BORDER),
            vec2(start_width, start_height),
        );
        let cancel = Rect::from_min_size(
            pos2(start.right() + BUTTON_GAP, row.top()),
            vec2(cancel_width, cancel_height),
        );
        (cancel, start)
    } else {
        let start = Rect::from_min_size(
            pos2(row.right() - start_width, row.top() + BUTTON_BORDER),
            vec2(start_width, start_height),
        );
        let cancel = Rect::from_min_size(
            pos2(start.left() - BUTTON_GAP - cancel_width, row.top()),
            vec2(cancel_width, cancel_height),
        );
        (cancel, start)
    };
    let cancel_click = ui
        .interact(cancel_rect, ui.scope_id().with("cancel"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let start_click = ui
        .interact(start_rect, ui.scope_id().with("start"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect(
        cancel_rect,
        BUTTON_RADIUS,
        Color32::WHITE, // prompt.css:61 (background: white)
        Stroke::new(BUTTON_BORDER, pal.ui_black_transparent),
        StrokeKind::Inside,
    );
    ui.painter()
        .rect_filled(start_rect, BUTTON_RADIUS, pal.looks_secondary);
    text::paint_aligned(
        ui.painter(),
        cancel_rect.center(),
        Align2::CENTER_CENTER,
        cancel_label,
        style,
        Color32::BLACK, // prompt.css:62 (color: black)
    );
    text::paint_aligned(
        ui.painter(),
        start_rect.center(),
        Align2::CENTER_CENTER,
        start_label,
        style,
        Color32::WHITE, // prompt.css:71 (color: white)
    );
    (cancel_click.clicked(), start_click.clicked())
}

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

    /// The dialog's area id is the one `frame::modal` anchors (`Id::unique(id)`).
    fn modal_area(width: f32, height: f32) -> Rect {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut rt = rw_bridge::NullRuntime::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height));
        open(&ctx, "webm");
        for _ in 0..4 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    show(ui.ctx(), &mut rt, &theme, true);
                },
            );
            output.textures_delta.clear();
        }
        ctx.memory(|memory| memory.area_rect(egui::Id::unique("stage-recording")))
            .expect("the recording popup is shown")
    }

    /// Runs several real frames so text measurement has a font atlas and the anchored modal has
    /// finished its sizing pass, then returns the Cancel and Start button rects.
    fn buttons_at(width: f32, height: f32, locale: &str) -> (Option<Rect>, Option<Rect>) {
        let _locale = rw_i18n::test_util::locale_guard(locale);
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut rt = rw_bridge::NullRuntime::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height));
        open(&ctx, "webm");
        let mut cancel = None;
        let mut start = None;
        for _ in 0..4 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    show(ui.ctx(), &mut rt, &theme, true);
                },
            );
            cancel = None;
            start = None;
            // Both buttons are 44.5-46.5px tall. The number inputs are 48px tall and, in the light
            // theme, share the Cancel button's white fill, so keep the *lowest* candidate of each
            // colour: the button row is the last row in the popup.
            for clipped in &output.shapes {
                if let egui::Shape::Rect(shape) = &clipped.shape {
                    let rect = shape.rect;
                    if !(44.0..=47.0).contains(&rect.height()) || rect.width() > 200.0 {
                        continue;
                    }
                    let slot = if shape.fill == Color32::WHITE {
                        &mut cancel
                    } else if shape.fill == theme.looks_secondary {
                        &mut start
                    } else {
                        continue;
                    };
                    if slot.is_none_or(|previous: Rect| rect.top() > previous.top()) {
                        *slot = Some(rect);
                    }
                }
            }
            output.textures_delta.clear();
        }
        (cancel, start)
    }

    #[test]
    fn body_height_matches_the_measured_blink_layout() {
        // A faithful headless-Chromium copy of the reference CSS (normalize + modal.css +
        // prompt.css + addons/modal.css + mediarecorder/style.css) at 1710x1129 dpr 2 measures a
        // 462.5 CSS px body with this row rhythm: 24 padding, 8, 48 description, 8, 72, 8, 72,
        // 8, 24, 8, 24, 8, 24, 8, 24, then `.mediaRecorderPopupButtons { margin-top: 24px }`,
        // a 46.5px button row and 24 bottom padding. rec1.png has the same 1041-device-pixel
        // popup height (520.5 CSS px, header included).
        // scratch-gui addons/addons/mediarecorder/style.css:1-52, components/prompt/prompt.css:27-80
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut layout = None;
        ctx.run_ui(Default::default(), |ui| {
            layout = Some(Layout::measure(ui, 620.0, "x"));
        })
        .drop_without_applying_deltas();
        let layout = layout.expect("layout");
        // One line of 16px/24px text in the 620px content box.
        assert!((layout.description_height - 24.0).abs() <= 0.1);
        assert!((layout.number_row_height - 72.0).abs() <= 0.1);
        assert!((layout.button_row_height - 46.5).abs() <= 0.1);
        assert!(
            (layout.body_height - 438.5).abs() <= 0.1,
            "body must match Blink's one-line rhythm, got {}",
            layout.body_height
        );
    }

    #[test]
    fn popup_is_seven_hundred_pixels_wide() {
        // `.mediaRecorderPopup { width: 700px }` at the canonical 1280x720 viewport. The frame's
        // 4px stroke is inside that box because the popup is `box-sizing: border-box`.
        // scratch-gui addons/addons/mediarecorder/style.css:1-10
        let area = modal_area(1280.0, 720.0);
        assert!(
            (area.width() - MODAL_WIDTH).abs() <= 1.0,
            "popup must be 700px wide, got {area:?}"
        );
    }

    #[test]
    fn buttons_stay_inside_the_popup_on_a_short_window() {
        // rec2.png: the reporter's window cut the footer off, so the recording could never start.
        // `max-height: min(800px, 80vh)` keeps the popup in view; the field rows scroll and the
        // button row stays visible. scratch-gui addons/addons/mediarecorder/style.css:1-10.
        for (width, height) in [
            (1280.0, 720.0),
            (1280.0, 560.0),
            (900.0, 420.0),
            (640.0, 360.0),
        ] {
            let area = modal_area(width, height);
            let (cancel, start) = buttons_at(width, height, "ja");
            let cancel = cancel.unwrap_or_else(|| panic!("no Cancel button at {width}x{height}"));
            let start = start.unwrap_or_else(|| panic!("no Start button at {width}x{height}"));
            assert!(
                area.contains_rect(cancel) && area.contains_rect(start),
                "buttons must stay inside the popup at {width}x{height}: \
                 popup={area:?} cancel={cancel:?} start={start:?}"
            );
            assert!(
                cancel.left() < start.left(),
                "Cancel is left of Start at {width}x{height}"
            );
        }
    }

    #[test]
    fn cancel_is_taller_than_the_borderless_start_button() {
        // prompt.css: `.button-row button { border: 1px }` while `.ok-button { border: <color> }`
        // drops the border width, so Cancel is 2 CSS px taller than Start and both share one
        // baseline (rec1.png: 46.5 vs 44.5 CSS px).
        let (cancel, start) = buttons_at(1280.0, 720.0, "en");
        let cancel = cancel.expect("cancel");
        let start = start.expect("start");
        assert!(
            (cancel.height() - 46.5).abs() <= 0.6,
            "Cancel must be 46.5px tall, got {cancel:?}"
        );
        assert!(
            (start.height() - 44.5).abs() <= 0.6,
            "Start must be 44.5px tall, got {start:?}"
        );
        assert!(
            ((start.top() - cancel.top()) - 1.0).abs() <= 0.6,
            "the borderless Start button sits one pixel lower on the shared baseline"
        );
    }
}
