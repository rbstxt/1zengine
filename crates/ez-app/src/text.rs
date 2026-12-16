//! 文字の描画。Webでは日本語のフォントをブラウザーに任せるため、eguiの文字ではなく
//! `rw-theme` の文字描画を通す。

use egui::{Align2, Color32, Context, Painter, Pos2};
use rw_theme::{
    metrics::MENU_BAR_STANDARD_FONT_SIZE,
    text::{self, TextStyle},
};

pub const SMALL: f32 = 10.0;
pub const NORMAL: f32 = MENU_BAR_STANDARD_FONT_SIZE;

fn style(size: f32, bold: bool) -> TextStyle {
    let style = TextStyle::gui(size);
    if bold { style.bold() } else { style }
}

pub fn paint(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    value: &str,
    size: f32,
    bold: bool,
    color: Color32,
) {
    text::paint_aligned(painter, anchor, align, value, style(size, bold), color);
}

pub fn width(ctx: &Context, value: &str, size: f32, bold: bool) -> f32 {
    text::measure_width(ctx, value, style(size, bold))
}
