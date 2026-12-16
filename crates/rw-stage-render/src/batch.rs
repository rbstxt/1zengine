// Flat typed-array batch command encoding/decoding for zero-overhead JS<->Rust dispatch.
// Shared identically between Web (`web/rust-stage-bridge.js` -> `wasm.rs`) and Native V8
// (`crates/rw-native-runtime/js/shims.js` -> `isolate.rs`).
//
// License: GPL-3.0-only (RustWarp).

use crate::drawable::DrawableId;
use crate::effects::GraphicEffect;
use crate::renderer::{DEFAULT_LAYER_GROUPS, DrawableCommand};
use crate::skin::{PenAttributes, SkinId};

/// Flat `f32` command stream opcodes (`Float32Array` on JS side, `&[f32]` on Rust side).
///
/// Each command starts with its opcode as an integer-valued `f32`, followed by a fixed
/// number of `f32` payload fields:
/// - `UPDATE_POSITION`: `[1, drawable_id, x, y]` (4 floats)
/// - `UPDATE_DIRECTION`: `[2, drawable_id, direction]` (3 floats)
/// - `UPDATE_SCALE`: `[3, drawable_id, sx, sy]` (4 floats)
/// - `UPDATE_DIRECTION_SCALE`: `[4, drawable_id, direction, sx, sy]` (5 floats)
/// - `UPDATE_EFFECT`: `[5, drawable_id, effect_index, value]` (4 floats)
/// - `CLEAR_EFFECTS`: `[6, drawable_id]` (2 floats)
/// - `UPDATE_VISIBLE`: `[7, drawable_id, visible_0_or_1]` (3 floats)
/// - `UPDATE_SKIN_ID`: `[8, drawable_id, skin_id]` (3 floats)
/// - `SET_DRAWABLE_ORDER`: `[9, drawable_id, order, group_index, is_relative_0_or_1, min_in_group_or_neg1]` (6 floats)
/// - `PEN_CLEAR`: `[10, pen_skin_id]` (2 floats)
/// - `PEN_POINT`: `[11, pen_skin_id, r, g, b, a, diameter, x, y]` (9 floats)
/// - `PEN_LINE`: `[12, pen_skin_id, r, g, b, a, diameter, x0, y0, x1, y1]` (11 floats)
/// - `PEN_STAMP`: `[13, pen_skin_id, stamp_drawable_id]` (3 floats)
pub mod flat_op {
    pub const UPDATE_POSITION: u32 = 1;
    pub const UPDATE_DIRECTION: u32 = 2;
    pub const UPDATE_SCALE: u32 = 3;
    pub const UPDATE_DIRECTION_SCALE: u32 = 4;
    pub const UPDATE_EFFECT: u32 = 5;
    pub const CLEAR_EFFECTS: u32 = 6;
    pub const UPDATE_VISIBLE: u32 = 7;
    pub const UPDATE_SKIN_ID: u32 = 8;
    pub const SET_DRAWABLE_ORDER: u32 = 9;
    pub const PEN_CLEAR: u32 = 10;
    pub const PEN_POINT: u32 = 11;
    pub const PEN_LINE: u32 = 12;
    pub const PEN_STAMP: u32 = 13;
}

/// Convert a Scratch `order` float (which may be `Infinity` / `-Infinity` from
/// `goToFront()` / `goToBack()` in `scratch-vm`) into a safe `i64` for `set_drawable_order`.
#[inline]
pub fn order_float_to_i64(order: f64) -> i64 {
    if order.is_nan() {
        0
    } else if order.is_infinite() {
        if order.is_sign_positive() {
            i32::MAX as i64
        } else {
            i32::MIN as i64
        }
    } else {
        order.clamp(i32::MIN as f64, i32::MAX as f64).round() as i64
    }
}

/// Map a layer-group index (`0..4`) to the canonical Scratch layer group name.
#[inline]
pub fn group_name_from_index(idx: u32) -> &'static str {
    DEFAULT_LAYER_GROUPS
        .get(idx as usize)
        .copied()
        .unwrap_or("sprite")
}

/// Map a canonical Scratch layer group name to its compact index (`0..4`).
#[inline]
pub fn group_index_from_name(name: &str) -> u32 {
    DEFAULT_LAYER_GROUPS
        .iter()
        .position(|&g| g == name)
        .unwrap_or(3) as u32
}

/// Decode a flat `&[f32]` command buffer into typed [`DrawableCommand`] items.
///
/// Truncated trailing commands or unknown opcodes terminate decoding cleanly without panicking.
pub fn decode_flat_commands(data: &[f32]) -> Vec<DrawableCommand> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let len = data.len();

    while i < len {
        let op_f = data[i];
        if !op_f.is_finite() || op_f < 0.0 {
            break;
        }
        let op = op_f as u32;
        match op {
            flat_op::UPDATE_POSITION => {
                if i + 4 > len {
                    break;
                }
                out.push(DrawableCommand::UpdatePosition {
                    drawable_id: data[i + 1] as DrawableId,
                    position: [data[i + 2] as f64, data[i + 3] as f64],
                });
                i += 4;
            }
            flat_op::UPDATE_DIRECTION => {
                if i + 3 > len {
                    break;
                }
                out.push(DrawableCommand::UpdateDirection {
                    drawable_id: data[i + 1] as DrawableId,
                    direction: data[i + 2] as f64,
                });
                i += 3;
            }
            flat_op::UPDATE_SCALE => {
                if i + 4 > len {
                    break;
                }
                out.push(DrawableCommand::UpdateScale {
                    drawable_id: data[i + 1] as DrawableId,
                    scale: [data[i + 2] as f64, data[i + 3] as f64],
                });
                i += 4;
            }
            flat_op::UPDATE_DIRECTION_SCALE => {
                if i + 5 > len {
                    break;
                }
                out.push(DrawableCommand::UpdateDirectionScale {
                    drawable_id: data[i + 1] as DrawableId,
                    direction: data[i + 2] as f64,
                    scale: [data[i + 3] as f64, data[i + 4] as f64],
                });
                i += 5;
            }
            flat_op::UPDATE_EFFECT => {
                if i + 4 > len {
                    break;
                }
                let eff_idx = data[i + 2];
                if eff_idx.is_finite()
                    && eff_idx >= 0.0
                    && let Some(effect) = GraphicEffect::from_index(eff_idx as u32)
                {
                    out.push(DrawableCommand::UpdateEffect {
                        drawable_id: data[i + 1] as DrawableId,
                        effect,
                        value: data[i + 3] as f64,
                    });
                }
                i += 4;
            }
            flat_op::CLEAR_EFFECTS => {
                if i + 2 > len {
                    break;
                }
                out.push(DrawableCommand::ClearEffects {
                    drawable_id: data[i + 1] as DrawableId,
                });
                i += 2;
            }
            flat_op::UPDATE_VISIBLE => {
                if i + 3 > len {
                    break;
                }
                out.push(DrawableCommand::UpdateVisible {
                    drawable_id: data[i + 1] as DrawableId,
                    visible: data[i + 2] != 0.0,
                });
                i += 3;
            }
            flat_op::UPDATE_SKIN_ID => {
                if i + 3 > len {
                    break;
                }
                out.push(DrawableCommand::UpdateSkinId {
                    drawable_id: data[i + 1] as DrawableId,
                    skin_id: data[i + 2] as SkinId,
                });
                i += 3;
            }
            flat_op::SET_DRAWABLE_ORDER => {
                if i + 6 > len {
                    break;
                }
                let group_idx = if data[i + 3].is_finite() && data[i + 3] >= 0.0 {
                    data[i + 3] as u32
                } else {
                    3
                };
                let min_raw = data[i + 5];
                let min_in_group = if min_raw.is_finite() && min_raw >= 0.0 {
                    Some(min_raw as usize)
                } else {
                    None
                };
                out.push(DrawableCommand::SetDrawableOrder {
                    drawable_id: data[i + 1] as DrawableId,
                    order: order_float_to_i64(data[i + 2] as f64),
                    group: group_name_from_index(group_idx).to_string(),
                    is_relative: data[i + 4] != 0.0,
                    min_in_group,
                });
                i += 6;
            }
            flat_op::PEN_CLEAR => {
                if i + 2 > len {
                    break;
                }
                out.push(DrawableCommand::PenClear {
                    pen_skin_id: data[i + 1] as SkinId,
                });
                i += 2;
            }
            flat_op::PEN_POINT => {
                if i + 9 > len {
                    break;
                }
                out.push(DrawableCommand::PenPoint {
                    pen_skin_id: data[i + 1] as SkinId,
                    attrs: PenAttributes {
                        color4f: [data[i + 2], data[i + 3], data[i + 4], data[i + 5]],
                        diameter: data[i + 6],
                    },
                    x: data[i + 7] as f64,
                    y: data[i + 8] as f64,
                });
                i += 9;
            }
            flat_op::PEN_LINE => {
                if i + 11 > len {
                    break;
                }
                out.push(DrawableCommand::PenLine {
                    pen_skin_id: data[i + 1] as SkinId,
                    attrs: PenAttributes {
                        color4f: [data[i + 2], data[i + 3], data[i + 4], data[i + 5]],
                        diameter: data[i + 6],
                    },
                    x0: data[i + 7] as f64,
                    y0: data[i + 8] as f64,
                    x1: data[i + 9] as f64,
                    y1: data[i + 10] as f64,
                });
                i += 11;
            }
            flat_op::PEN_STAMP => {
                if i + 3 > len {
                    break;
                }
                out.push(DrawableCommand::PenStamp {
                    pen_skin_id: data[i + 1] as SkinId,
                    stamp_drawable_id: data[i + 2] as DrawableId,
                });
                i += 3;
            }
            _ => break,
        }
    }

    out
}

/// Encode [`DrawableCommand`] items into the flat `Vec<f32>` wire format.
pub fn encode_flat_commands(cmds: &[DrawableCommand]) -> Vec<f32> {
    let mut out = Vec::with_capacity(cmds.len() * 5);
    for cmd in cmds {
        match cmd {
            DrawableCommand::UpdatePosition {
                drawable_id,
                position,
            } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_POSITION as f32,
                    *drawable_id as f32,
                    position[0] as f32,
                    position[1] as f32,
                ]);
            }
            DrawableCommand::UpdateDirection {
                drawable_id,
                direction,
            } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_DIRECTION as f32,
                    *drawable_id as f32,
                    *direction as f32,
                ]);
            }
            DrawableCommand::UpdateScale { drawable_id, scale } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_SCALE as f32,
                    *drawable_id as f32,
                    scale[0] as f32,
                    scale[1] as f32,
                ]);
            }
            DrawableCommand::UpdateDirectionScale {
                drawable_id,
                direction,
                scale,
            } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_DIRECTION_SCALE as f32,
                    *drawable_id as f32,
                    *direction as f32,
                    scale[0] as f32,
                    scale[1] as f32,
                ]);
            }
            DrawableCommand::UpdateEffect {
                drawable_id,
                effect,
                value,
            } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_EFFECT as f32,
                    *drawable_id as f32,
                    effect.index() as f32,
                    *value as f32,
                ]);
            }
            DrawableCommand::ClearEffects { drawable_id } => {
                out.extend_from_slice(&[flat_op::CLEAR_EFFECTS as f32, *drawable_id as f32]);
            }
            DrawableCommand::UpdateVisible {
                drawable_id,
                visible,
            } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_VISIBLE as f32,
                    *drawable_id as f32,
                    if *visible { 1.0 } else { 0.0 },
                ]);
            }
            DrawableCommand::UpdateSkinId {
                drawable_id,
                skin_id,
            } => {
                out.extend_from_slice(&[
                    flat_op::UPDATE_SKIN_ID as f32,
                    *drawable_id as f32,
                    *skin_id as f32,
                ]);
            }
            DrawableCommand::SetDrawableOrder {
                drawable_id,
                order,
                group,
                is_relative,
                min_in_group,
            } => {
                let order_f = if *order >= i32::MAX as i64 {
                    f32::INFINITY
                } else if *order <= i32::MIN as i64 {
                    f32::NEG_INFINITY
                } else {
                    *order as f32
                };
                out.extend_from_slice(&[
                    flat_op::SET_DRAWABLE_ORDER as f32,
                    *drawable_id as f32,
                    order_f,
                    group_index_from_name(group) as f32,
                    if *is_relative { 1.0 } else { 0.0 },
                    min_in_group.map_or(-1.0, |m| m as f32),
                ]);
            }
            DrawableCommand::PenClear { pen_skin_id } => {
                out.extend_from_slice(&[flat_op::PEN_CLEAR as f32, *pen_skin_id as f32]);
            }
            DrawableCommand::PenPoint {
                pen_skin_id,
                attrs,
                x,
                y,
            } => {
                out.extend_from_slice(&[
                    flat_op::PEN_POINT as f32,
                    *pen_skin_id as f32,
                    attrs.color4f[0],
                    attrs.color4f[1],
                    attrs.color4f[2],
                    attrs.color4f[3],
                    attrs.diameter,
                    *x as f32,
                    *y as f32,
                ]);
            }
            DrawableCommand::PenLine {
                pen_skin_id,
                attrs,
                x0,
                y0,
                x1,
                y1,
            } => {
                out.extend_from_slice(&[
                    flat_op::PEN_LINE as f32,
                    *pen_skin_id as f32,
                    attrs.color4f[0],
                    attrs.color4f[1],
                    attrs.color4f[2],
                    attrs.color4f[3],
                    attrs.diameter,
                    *x0 as f32,
                    *y0 as f32,
                    *x1 as f32,
                    *y1 as f32,
                ]);
            }
            DrawableCommand::PenStamp {
                pen_skin_id,
                stamp_drawable_id,
            } => {
                out.extend_from_slice(&[
                    flat_op::PEN_STAMP as f32,
                    *pen_skin_id as f32,
                    *stamp_drawable_id as f32,
                ]);
            }
        }
    }
    out
}
