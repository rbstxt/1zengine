//! 確認と入力の窓。枠は rw-gui のモーダル、中身の寸法は scratch-gui の
//! `components/prompt/prompt.css` に合わせる。eguiの標準部品はWebで別のフォントになるので使わない。

use egui::{Align2, Color32, CursorIcon, Key, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_gui::modals::frame::{self, ModalSpec, Palette};
use rw_theme::{
    TextInput, Theme,
    text::{self, Overflow, TextStyle, Weight},
};

const WIDTH: f32 = 360.0;
const PADDING_X: f32 = 36.0;
const PADDING_Y: f32 = 24.0;
const SECTION_GAP: f32 = 24.0;
const LABEL_GAP: f32 = 12.0;
const INPUT_HEIGHT: f32 = 48.0;
const INPUT_PADDING_X: f32 = 16.0;
const INPUT_RADIUS: f32 = 5.0;
const BUTTON_HEIGHT: f32 = 39.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_RADIUS: f32 = 4.0;
const OPTION_HEIGHT: f32 = 20.0;
/// ブラウザーの入力部品の既定色。scratch-gui は色を指定していない。
const NATIVE_BORDER: Color32 = Color32::from_rgb(118, 118, 118);
const NATIVE_ACCENT: Color32 = Color32::from_rgb(0, 117, 255);
const NATIVE_FOCUS: Color32 = Color32::from_rgb(16, 16, 16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Confirm,
    Cancel,
}

pub struct Dialog<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub confirm: &'a str,
    /// `Cancel` を出すか。お知らせだけの窓では出さない。
    pub cancel: bool,
}

pub struct Body<'a> {
    ui: &'a mut Ui,
    theme: &'a Theme,
    palette: &'a Palette,
    left: f32,
    width: f32,
    y: f32,
    opened: bool,
    submitted: bool,
}

impl Body<'_> {
    pub fn text(&mut self, value: &str) {
        self.paragraph(value, self.palette.text_primary);
    }

    pub fn error(&mut self, value: &str) {
        self.paragraph(value, self.palette.error_primary);
    }

    fn paragraph(&mut self, value: &str, color: Color32) {
        let layout = text::layout(
            self.ui.ctx(),
            value,
            TextStyle::gui(14.0),
            Overflow::Wrap(self.width),
        );
        layout.paint(self.ui.painter(), pos2(self.left, self.y), color);
        self.y += layout.size.y + LABEL_GAP;
    }

    /// 見出しつきの入力欄。窓を開いたときは `focus` の欄を全選択で始める。
    pub fn input(&mut self, label: &str, value: &mut String, focus: bool) {
        let layout = text::layout(
            self.ui.ctx(),
            label,
            TextStyle::gui(16.0).weight(Weight::Medium),
            Overflow::Ellipsis(self.width),
        );
        layout.paint(
            self.ui.painter(),
            pos2(self.left, self.y),
            self.palette.text_primary,
        );
        self.y += layout.size.y + LABEL_GAP;

        let rect = Rect::from_min_size(pos2(self.left, self.y), vec2(self.width, INPUT_HEIGHT));
        let id = self.ui.scope_id().with(("dialog-input", label));
        let focused = self.ui.memory(|memory| memory.has_focus(id));
        self.ui.painter().rect(
            rect,
            INPUT_RADIUS,
            self.theme.input_background,
            if focused {
                Stroke::new(2.0, NATIVE_FOCUS)
            } else {
                Stroke::new(1.0, self.palette.ui_black_transparent)
            },
            StrokeKind::Inside,
        );
        let response = self.ui.add(
            TextInput::unframed(
                value,
                rect.shrink2(vec2(INPUT_PADDING_X, 0.0)),
                TextStyle::gui(14.0),
                self.theme.text_primary_transparent,
            )
            .id(id)
            .background(self.theme.input_background),
        );
        if self.opened && focus {
            response.request_focus();
            let mut state = egui::TextEdit::load_state(self.ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::select_all_str(value)));
            egui::TextEdit::store_state(self.ui.ctx(), id, state);
        }
        if response.lost_focus() && self.ui.input(|input| input.key_pressed(Key::Enter)) {
            self.submitted = true;
        }
        self.y += INPUT_HEIGHT + SECTION_GAP;
    }

    pub fn radio(&mut self, label: &str, selected: bool) -> bool {
        let (rect, clicked) = self.option(label, 19.0);
        let center = pos2(rect.left() + 9.5, rect.center().y);
        self.ui.painter().circle(
            center,
            5.5,
            self.palette.input_background,
            Stroke::new(
                1.0,
                if selected {
                    NATIVE_ACCENT
                } else {
                    NATIVE_BORDER
                },
            ),
        );
        if selected {
            self.ui.painter().circle_filled(center, 3.9, NATIVE_ACCENT);
        }
        clicked
    }

    pub fn checkbox(&mut self, label: &str, checked: &mut bool) {
        let (rect, label_clicked) = self.option(label, 26.0);
        let side = 18.0;
        let box_rect = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - side * 0.5),
            vec2(side, side),
        );
        let box_clicked = frame::checkbox(self.ui, box_rect, *checked, self.palette, label);
        if label_clicked || box_clicked {
            *checked = !*checked;
        }
    }

    fn option(&mut self, label: &str, inset: f32) -> (Rect, bool) {
        let layout = text::layout(
            self.ui.ctx(),
            label,
            TextStyle::gui(16.0),
            Overflow::Ellipsis(self.width - inset),
        );
        let rect = Rect::from_min_size(
            pos2(self.left, self.y),
            vec2(inset + layout.size.x, OPTION_HEIGHT),
        );
        let response = self.ui.interact(
            rect,
            self.ui.scope_id().with(("dialog-option", label)),
            Sense::click(),
        );
        layout.paint(
            self.ui.painter(),
            pos2(
                rect.left() + inset,
                (rect.center().y - layout.size.y * 0.5).round(),
            ),
            self.palette.text_primary,
        );
        self.y += OPTION_HEIGHT + LABEL_GAP;
        (rect, response.clicked())
    }
}

/// 窓を1フレーム描く。`content` は決定ボタンを押せるかどうかを返す。
pub fn show(
    ctx: &egui::Context,
    theme: &Theme,
    dialog: &Dialog,
    content: impl FnOnce(&mut Body) -> bool,
) -> Option<Answer> {
    let palette = frame::palette(theme);
    let spec = ModalSpec::new(dialog.title).prompt(WIDTH);
    let opened = just_opened(ctx, egui::Id::unique(("ez-dialog", dialog.id)));
    let mut answer = None;
    let modal = frame::modal(ctx, theme, dialog.id, &spec, |ui, rect| {
        let left = rect.left() + PADDING_X;
        let width = rect.width() - PADDING_X * 2.0;
        let mut body = Body {
            ui,
            theme,
            palette: &palette,
            left,
            width,
            y: rect.top() + PADDING_Y,
            opened,
            submitted: false,
        };
        let enabled = content(&mut body);
        let submitted = body.submitted;
        let y = body.y + LABEL_GAP;
        let right = left + width;

        let (confirm_rect, confirmed) = button(ui, dialog.confirm, right, y, enabled, &palette);
        if enabled && (confirmed || submitted) {
            answer = Some(Answer::Confirm);
        }
        if dialog.cancel {
            let edge = confirm_rect.left() - BUTTON_GAP;
            if cancel_button(ui, edge, y, &palette) {
                answer = Some(Answer::Cancel);
            }
        }
        ui.allocate_rect(
            Rect::from_min_max(
                rect.min,
                pos2(rect.right(), confirm_rect.bottom() + PADDING_Y),
            ),
            Sense::hover(),
        );
    });
    answer.or(modal.close.then_some(Answer::Cancel))
}

/// 前のフレームに出ていなかった窓なら真。
fn just_opened(ctx: &egui::Context, id: egui::Id) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|data| data.get_temp::<u64>(id));
    ctx.data_mut(|data| data.insert_temp(id, pass));
    last.is_none_or(|last| last + 1 < pass)
}

fn button_style() -> TextStyle {
    TextStyle::gui(13.6).weight(Weight::SemiBold)
}

fn button(
    ui: &mut Ui,
    label: &str,
    right: f32,
    y: f32,
    enabled: bool,
    palette: &Palette,
) -> (Rect, bool) {
    let width = text::measure_width(ui.ctx(), label, button_style()) + 32.0;
    let rect = Rect::from_min_size(pos2(right - width, y), vec2(width, BUTTON_HEIGHT));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(rect, ui.scope_id().with("dialog-confirm"), sense);
    let opacity = if enabled { 1.0 } else { 0.5 };
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    ui.painter().rect_filled(
        rect,
        BUTTON_RADIUS,
        palette.looks_secondary.gamma_multiply(opacity),
    );
    text::paint_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        button_style(),
        Color32::WHITE,
    );
    (rect, response.clicked())
}

fn cancel_button(ui: &mut Ui, right: f32, y: f32, palette: &Palette) -> bool {
    let width = text::measure_width(ui.ctx(), "Cancel", button_style()) + 34.0;
    let rect = Rect::from_min_size(
        pos2(right - width, y - 1.0),
        vec2(width, BUTTON_HEIGHT + 2.0),
    );
    let response = ui
        .interact(rect, ui.scope_id().with("dialog-cancel"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    // prompt.css は明暗どちらのテーマでも白地に黒文字。
    ui.painter().rect(
        rect,
        BUTTON_RADIUS,
        Color32::WHITE,
        Stroke::new(1.0, palette.ui_black_transparent),
        StrokeKind::Inside,
    );
    text::paint_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        "Cancel",
        button_style(),
        Color32::BLACK,
    );
    response.clicked()
}
