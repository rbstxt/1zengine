// LED matrix and piano layouts derived from Scratch Blocks.
// Copyright 2016 Massachusetts Institute of Technology. Apache License, Version 2.0.

use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};

// THUMBNAIL_SIZE(26) + ARROW_SIZE(12) + DROPDOWN_ARROW_PADDING(8) * 1.5 = 50 (scratch-blocks/core/field_matrix.js:211-212)
pub(crate) const MATRIX_WIDTH: f32 = 50.0;
const GRID_X: usize = 5; // scratch-blocks/core/field_matrix.js:225
const CELL_COUNT: usize = GRID_X * GRID_X;
const MATRIX_NODE_SIZE: f32 = 18.0; // scratch-blocks/core/field_matrix.js:167
const MATRIX_NODE_RADIUS: f32 = 4.0; // scratch-blocks/core/field_matrix.js:174
const MATRIX_NODE_PAD: f32 = 5.0; // scratch-blocks/core/field_matrix.js:181
const MATRIX_STAGE_SIZE: f32 = 5.0 * (MATRIX_NODE_SIZE + MATRIX_NODE_PAD) + MATRIX_NODE_PAD; // 120px
const ANGLE_HALF: f32 = 60.0; // scratch-blocks/core/field_angle.js:80 (120 / 2)
const ANGLE_HANDLE_RADIUS: f32 = 10.0; // scratch-blocks/core/field_angle.js:114
const ANGLE_HANDLE_GLOW_WIDTH: f32 = 3.0; // scratch-blocks/core/field_angle.js:125
const ANGLE_RADIUS: f32 = ANGLE_HALF - ANGLE_HANDLE_RADIUS - ANGLE_HANDLE_GLOW_WIDTH; // 47px (scratch-blocks/core/field_angle.js:131-132)
const ANGLE_CENTER_RADIUS: f32 = 2.0; // scratch-blocks/core/field_angle.js:137
const ANGLE_ROUND_STEP: f32 = 15.0; // scratch-blocks/core/field_angle.js:75
const NOTE_TOP_MENU_HEIGHT: f32 = 27.0; // 32 - INSET(5) (scratch-blocks/core/field_note.js:172,179)
const NOTE_WHITE_KEY_HEIGHT: f32 = 72.0; // scratch-blocks/core/field_note.js:249
const NOTE_BLACK_KEY_COLOR: Color32 = Color32::from_rgb(0x32, 0x31, 0x33); // scratch-blocks/core/field_note.js:221 (#323133)
const NOTE_BLACK_KEY_STROKE: Color32 = Color32::from_rgb(0x55, 0x55, 0x55); // scratch-blocks/core/field_note.js:228 (#555555)
const NOTE_KEY_SELECTED_COLOR: Color32 = Color32::from_rgb(0xB0, 0xD6, 0xFF); // scratch-blocks/core/field_note.js:235 (#b0d6ff)
const NUMPAD_DROPDOWN_WIDTH: f32 = 168.0; // scratch-blocks/core/field_number.js:82
const NUMPAD_BUTTON_SIZE: f32 = 48.0; // scratch-blocks/core/css.js:306-307
const NUMPAD_BUTTON_MARGIN: f32 = 4.0; // scratch-blocks/core/css.js:308
const NUMPAD_BUTTON_RADIUS: f32 = 4.0; // scratch-blocks/core/css.js:309

pub(crate) fn matrix(value: &str) -> [bool; CELL_COUNT] {
    let mut cells = [false; CELL_COUNT];
    for (cell, bit) in cells.iter_mut().zip(value.bytes()) {
        *cell = bit == b'1';
    }
    cells
}

fn cell_origin(index: usize, size: f32, gap: f32) -> Vec2 {
    Vec2::splat(gap) + vec2((index % GRID_X) as f32, (index / GRID_X) as f32) * (size + gap)
}

pub(crate) fn edit_matrix(
    ui: &mut egui::Ui,
    value: &mut String,
    painting: &mut Option<bool>,
    off: Color32,
) {
    let mut cells = matrix(value);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(MATRIX_STAGE_SIZE), Sense::click_and_drag());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let pressed = ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Primary));
    let down = ui.input(|input| input.pointer.primary_down());
    if !down {
        *painting = None;
    }
    let pitch = MATRIX_NODE_SIZE + MATRIX_NODE_PAD;
    if let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|point| rect.shrink(MATRIX_NODE_PAD * 0.5).contains(*point))
    {
        let at = pointer - rect.min - Vec2::splat(MATRIX_NODE_PAD * 0.5);
        let col = ((at.x / pitch) as usize).min(GRID_X - 1);
        let row = ((at.y / pitch) as usize).min(GRID_X - 1);
        let index = row * GRID_X + col;
        if pressed || response.drag_started() && painting.is_none() {
            *painting = Some(!cells[index]);
        }
        if let Some(lit) = painting {
            cells[index] = *lit;
        }
    }
    for (index, lit) in cells.iter().enumerate() {
        let cell = Rect::from_min_size(
            rect.min + cell_origin(index, MATRIX_NODE_SIZE, MATRIX_NODE_PAD),
            Vec2::splat(MATRIX_NODE_SIZE),
        );
        ui.painter().rect_filled(
            cell,
            MATRIX_NODE_RADIUS,
            if *lit { Color32::WHITE } else { off },
        );
    }
    ui.horizontal(|ui| {
        if ui
            .button("Clear")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            cells.fill(false);
        }
        if ui
            .button("Fill")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            cells.fill(true);
        }
    });
    *value = cells
        .iter()
        .map(|lit| if *lit { '1' } else { '0' })
        .collect();
}

pub(crate) fn edit_angle(ui: &mut egui::Ui, value: &mut String, colors: [Color32; 3]) -> bool {
    let mut changed = false;
    let angle_deg = value.trim().parse::<f32>().unwrap_or(90.0);
    let (rect, dial) = ui.allocate_exact_size(
        Vec2::splat(ANGLE_HALF * 2.0), // 120x120 (scratch-blocks/core/field_angle.js:197-198)
        Sense::click_and_drag(),
    );
    if dial.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if dial.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let center = rect.center();
    let radius = ANGLE_RADIUS;
    let painter = ui.painter();

    // Base dial circle in colourSecondary with 1px colourTertiary border (field_angle.js:200-206).
    painter.circle(center, radius, colors[1], Stroke::new(1.0, colors[2]));

    // Swept wedge gauge from 0 deg (12 o'clock, clockwise positive) to current angle.
    // .blocklyAngleGauge { fill: #fff; fill-opacity: 0.20; } (scratch-blocks/core/css.js:827-830)
    let norm = ((angle_deg + 180.0).rem_euclid(360.0)) - 180.0;
    let sweep_deg = if (norm + 180.0).abs() < 1e-4 {
        180.0
    } else {
        norm
    };
    if sweep_deg.abs() > 0.5 {
        let steps = ((sweep_deg.abs() / 6.0).ceil() as usize).max(4);
        let mut wedge = Vec::with_capacity(steps + 2);
        wedge.push(center);
        for i in 0..=steps {
            let a = (sweep_deg * i as f32 / steps as f32).to_radians();
            wedge.push(center + vec2(a.sin(), -a.cos()) * radius);
        }
        painter.add(egui::Shape::convex_polygon(
            wedge,
            Color32::from_white_alpha(51),
            Stroke::NONE,
        ));
    }

    // 24 tick marks around circumference every 15 deg, x1=HALF+RADIUS-13..x2=HALF+RADIUS-7
    // (scratch-blocks/core/field_angle.js:225-235; .blocklyAngleMarks stroke-opacity: 0.5, css.js:821-825).
    for i in 0..24 {
        let deg = i as f32 * ANGLE_ROUND_STEP;
        let rad = deg.to_radians();
        let dir = vec2(rad.sin(), -rad.cos());
        painter.line_segment(
            [
                center + dir * (radius - 13.0),
                center + dir * (radius - 7.0),
            ],
            Stroke::new(1.0, Color32::from_white_alpha(128)),
        );
    }

    // Fixed 0 deg vertical reference line from center to top (field_angle.js:216-223).
    for step in (0..((radius - 4.0) as i32)).step_by(6) {
        let y0 = center.y - step as f32;
        let y1 = (y0 - 3.0).max(center.y - radius);
        painter.line_segment(
            [pos2(center.x, y0), pos2(center.x, y1)],
            Stroke::new(1.0, Color32::from_white_alpha(150)),
        );
    }

    // Solid moving radius line and center dot (field_angle.js:210-214,237-241).
    let rad = sweep_deg.to_radians();
    let dir = vec2(rad.sin(), -rad.cos());
    let handle_pos = center + dir * radius;
    painter.line_segment([center, handle_pos], Stroke::new(1.5, Color32::WHITE));
    painter.circle_filled(center, ANGLE_CENTER_RADIUS, Color32::WHITE);

    // Draggable white handle (HANDLE_RADIUS=10, HANDLE_GLOW_WIDTH=3; field_angle.js:114,125).
    painter.circle_filled(
        handle_pos,
        ANGLE_HANDLE_RADIUS + ANGLE_HANDLE_GLOW_WIDTH,
        Color32::from_black_alpha(38),
    );
    painter.circle(
        handle_pos,
        ANGLE_HANDLE_RADIUS,
        Color32::WHITE,
        Stroke::new(1.0, colors[2]),
    );
    let perp = vec2(-dir.y, dir.x);
    let arrow = vec![
        handle_pos + dir * 5.0,
        handle_pos - dir * 3.0 + perp * 4.0,
        handle_pos - dir * 3.0 - perp * 4.0,
    ];
    painter.add(egui::Shape::convex_polygon(arrow, colors[0], Stroke::NONE));

    if let Some(at) = dial
        .interact_pointer_pos()
        .filter(|_| dial.dragged() || dial.clicked())
    {
        let delta = at - center;
        let raw_deg = delta.x.atan2(-delta.y).to_degrees();
        let mut snapped = (raw_deg / ANGLE_ROUND_STEP).round() * ANGLE_ROUND_STEP;
        if snapped <= -180.0 {
            snapped = 180.0;
        } else if snapped == 0.0 {
            snapped = 0.0;
        }
        let next = format!("{}", snapped as i32);
        if *value != next {
            *value = next;
            changed = true;
        }
    }
    changed
}

pub(crate) fn edit_note(
    ui: &mut egui::Ui,
    value: &mut String,
    displayed_octave: &mut Option<i32>,
    last_glissando: &mut Option<i32>,
) -> Option<i32> {
    const MAX: f64 = 130.0;
    const MAX_I: i32 = 130;
    const PITCH: [&str; 12] = [
        "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "G♯", "A", "B♭", "B",
    ];
    let parsed = value.trim().parse::<f64>().unwrap_or(60.0).clamp(0.0, MAX);
    let pitch_floor = parsed.floor() as i32;
    let octave = *displayed_octave.get_or_insert((pitch_floor / 12).clamp(0, 10));
    let mut next_octave = octave.clamp(0, 10);
    let mut played = None;
    let width = ui.ctx().content_rect().width().clamp(160.0, 320.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(next_octave > 0, egui::Button::new("‹"))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            next_octave = (next_octave - 1).max(0);
            let shifted = (parsed - 12.0).clamp(0.0, MAX);
            *value = if shifted.fract() == 0.0 {
                format!("{}", shifted as i32)
            } else {
                shifted.to_string()
            };
            played = Some(shifted.floor() as i32);
        }
        let cur_pitch = value
            .trim()
            .parse::<f64>()
            .unwrap_or(parsed)
            .clamp(0.0, MAX)
            .floor() as i32;
        ui.add_sized(
            [width - 68.0, NOTE_TOP_MENU_HEIGHT],
            egui::Label::new(format!("{} ({cur_pitch})", PITCH[cur_pitch as usize % 12])),
        );
        if ui
            .add_enabled(next_octave < 10, egui::Button::new("›"))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            next_octave = (next_octave + 1).min(10);
            let shifted = (parsed + 12.0).clamp(0.0, MAX);
            *value = if shifted.fract() == 0.0 {
                format!("{}", shifted as i32)
            } else {
                shifted.to_string()
            };
            played = Some(shifted.floor() as i32);
        }
    });
    *displayed_octave = Some(next_octave);
    let base = next_octave * 12;
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, NOTE_WHITE_KEY_HEIGHT), Sense::click_and_drag());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let key_width = width / 8.0;
    let whites = [0, 2, 4, 5, 7, 9, 11, 12];
    let white_keys: Vec<_> = whites
        .into_iter()
        .enumerate()
        .map(|(index, pitch)| {
            (
                Rect::from_min_size(
                    rect.min + vec2(index as f32 * key_width, 0.0),
                    vec2(key_width, NOTE_WHITE_KEY_HEIGHT),
                ),
                base + pitch,
            )
        })
        .collect();
    let black_keys: Vec<_> = [(1, 1), (2, 3), (4, 6), (5, 8), (6, 10)]
        .into_iter()
        .map(|(index, pitch)| {
            (
                Rect::from_min_size(
                    rect.min + vec2((index as f32 - 0.4) * key_width, 0.0),
                    vec2(0.8 * key_width, 40.0),
                ),
                base + pitch,
            )
        })
        .collect();
    let down = ui.input(|i| i.pointer.primary_down());
    if !down {
        *last_glissando = None;
    }
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| {
        response.clicked() || response.dragged() || response.is_pointer_button_down_on()
    }) && let Some((_, pitch)) = black_keys
        .iter()
        .chain(&white_keys)
        .find(|(key, pitch)| *pitch <= MAX_I && key.contains(pointer))
        && *last_glissando != Some(*pitch)
    {
        *last_glissando = Some(*pitch);
        *value = pitch.to_string();
        played = Some(*pitch);
    }
    let active_pitch = value
        .trim()
        .parse::<f64>()
        .unwrap_or(parsed)
        .clamp(0.0, MAX)
        .floor() as i32;
    for (index, (key, pitch)) in white_keys.iter().chain(&black_keys).enumerate() {
        let is_white = index < whites.len();
        let color = if *pitch > MAX_I {
            Color32::GRAY
        } else if active_pitch == *pitch {
            NOTE_KEY_SELECTED_COLOR
        } else if is_white {
            Color32::WHITE
        } else {
            NOTE_BLACK_KEY_COLOR
        };
        let stroke_color = if is_white {
            Color32::BLACK
        } else {
            NOTE_BLACK_KEY_STROKE
        };
        ui.painter().rect(
            *key,
            6.0,
            color,
            Stroke::new(1.0, stroke_color),
            StrokeKind::Inside,
        );
        if (index == 0 || index == 7) && *pitch <= MAX_I {
            ui.painter().text(
                key.center_bottom() - vec2(0.0, 8.0),
                Align2::CENTER_BOTTOM,
                format!("C({pitch})"),
                FontId::proportional(11.0),
                Color32::BLACK,
            );
        }
    }
    played
}

/// Content-box size of Scratch Blocks' numeric keypad.
///
/// `.blocklyNumPadButton` is 48x48 with `margin: 4px` and `border: 1px`
/// (scratch-blocks core/css.js:298-311), and `addButtons_` appends the erase button after the
/// 13-entry `NUMPAD_BUTTONS` grid, so a negative-capable field is 5 rows tall
/// (core/field_number.js:92-94,239-277). The content div is then given an explicit
/// `DROPDOWN_WIDTH = 168px` (core/field_number.js:82,198), i.e. 3 * (48 + 2 * 4) = 168.
pub(crate) fn keypad_size(arg: &crate::definitions::Arg) -> egui::Vec2 {
    let negative = arg.min.is_none_or(|min| min < 0.0);
    let rows = if negative { 5.0 } else { 4.0 };
    let cell_pitch = NUMPAD_BUTTON_SIZE + NUMPAD_BUTTON_MARGIN * 2.0;
    egui::vec2(NUMPAD_DROPDOWN_WIDTH, rows * cell_pitch)
}

/// Scratch Blocks' numeric keypad edits the same selection as the inline input.
#[allow(clippy::too_many_arguments)]
pub(crate) fn edit_keypad(
    ui: &mut egui::Ui,
    value: &mut String,
    text_id: egui::Id,
    tracked_selection: &mut Option<(usize, usize)>,
    arg: &crate::definitions::Arg,
    colors: [Color32; 3],
    text_color: Color32,
) {
    let negative = arg.min.is_none_or(|min| min < 0.0);
    let decimal = arg.precision.is_none_or(|precision| precision < 1.0);
    let cell_pitch = NUMPAD_BUTTON_SIZE + NUMPAD_BUTTON_MARGIN * 2.0; // 48 + 2*4 = 56px (scratch-blocks/core/css.js:306-308)
    let (board, _) = ui.allocate_exact_size(keypad_size(arg), Sense::hover());
    for (index, label) in [
        "7", "8", "9", "4", "5", "6", "1", "2", "3", ".", "0", "-", "", "⌫",
    ]
    .into_iter()
    .enumerate()
    {
        if label.is_empty() || (label == "." && !decimal) || (label == "-" && !negative) {
            continue;
        }
        let slot = if label == "⌫" && !negative {
            11
        } else {
            index
        };
        let rect = Rect::from_min_size(
            board.min
                + vec2(
                    (slot % 3) as f32 * cell_pitch + NUMPAD_BUTTON_MARGIN,
                    (slot / 3) as f32 * cell_pitch + NUMPAD_BUTTON_MARGIN,
                ),
            Vec2::splat(NUMPAD_BUTTON_SIZE),
        );
        let response = ui
            .interact(rect, text_id.with(("key", label)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if response.is_pointer_button_down_on() {
            colors[1]
        } else {
            colors[0]
        };
        ui.painter().rect(
            rect,
            NUMPAD_BUTTON_RADIUS,
            fill,
            Stroke::new(1.0, colors[2]),
            StrokeKind::Inside,
        );
        if label == "⌫" {
            // scratch-blocks core/css.js:321-325 sizes the image to 80% of
            // the button's content box (48px minus the two 1px borders).
            let icon_size = (NUMPAD_BUTTON_SIZE - 2.0) * 0.8;
            egui::Image::new(egui::include_image!("../assets/numpad-delete.svg"))
                .tint(text_color)
                .paint_at(
                    ui,
                    Rect::from_center_size(rect.center(), Vec2::splat(icon_size)),
                );
        } else {
            crate::render::paint_text(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                rw_theme::text::TextStyle::gui(crate::geometry::FIELD_TEXT_FONT_SIZE)
                    .weight(rw_theme::text::Weight::SemiBold),
                text_color,
            );
        }
        if response.clicked() {
            use egui::text::{CCursor, CCursorRange};

            let length = value.chars().count();
            let mut state = egui::TextEdit::load_state(ui.ctx(), text_id).unwrap_or_default();
            let mut selection = if let Some((s, e)) = *tracked_selection {
                s.min(length)..e.min(length)
            } else {
                state.cursor.char_range().map_or(length..length, |range| {
                    let range = range.as_sorted_char_range();
                    range.start.0.min(length)..range.end.0.min(length)
                })
            };
            let replacement = if label == "⌫" {
                if selection.is_empty() {
                    selection.start = selection.start.saturating_sub(1);
                }
                ""
            } else {
                label
            };
            let start = value
                .char_indices()
                .nth(selection.start)
                .map_or(value.len(), |(byte, _)| byte);
            let end = value
                .char_indices()
                .nth(selection.end)
                .map_or(value.len(), |(byte, _)| byte);
            value.replace_range(start..end, replacement);
            crate::widgets::restrict_number_input(value, arg);
            let next_pos =
                (selection.start + replacement.chars().count()).min(value.chars().count());
            *tracked_selection = Some((next_pos, next_pos));
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(next_pos))));
            egui::TextEdit::store_state(ui.ctx(), text_id, state);
            ui.memory_mut(|memory| memory.request_focus(text_id));
            ui.ctx().request_repaint();
        }
    }
}
