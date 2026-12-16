// Scratch collision detection, color-touching, point hit-testing, and picking.
// Reference:
// - scratch-render src/RenderWebGL.js:42-85, 1082-1148, 1274-1461, 1656-1742, 2339-2369
//
// License: GPL-3.0-only (ported from LLK/TurboWarp scratch-render).

use std::collections::HashMap;

use crate::bounds::Rectangle;
use crate::drawable::{Drawable, DrawableId};
use crate::effects::effect_mask;
use crate::math::clamp_u8_round;
use crate::skin::{ID_NONE, Skin, SkinId};

/// Maximum touch size for a picking / `drawableTouching` check
/// (`scratch-render src/RenderWebGL.js:42`).
pub const MAX_TOUCH_SIZE: [f64; 2] = [3.0, 3.0];

/// Color mask tolerance uniform value (`2 / 255`, `scratch-render src/RenderWebGL.js:47, 1194`).
pub const MASK_TOUCHING_COLOR_TOLERANCE: f32 = 2.0 / 255.0;

/// Mask color matching: tests `a[3] > 0` and the top 6 bits of R, G, B (`0b11111100` = `0xFC`).
/// Exact port of `maskMatches` (`scratch-render src/RenderWebGL.js:62-68`).
#[inline]
pub const fn mask_matches(a: [u8; 4], b: [u8; 3]) -> bool {
    a[3] > 0
        && (a[0] & 0b1111_1100) == (b[0] & 0b1111_1100)
        && (a[1] & 0b1111_1100) == (b[1] & 0b1111_1100)
        && (a[2] & 0b1111_1100) == (b[2] & 0b1111_1100)
}

/// Target color matching: tests the top 5 bits of R (`0xF8`), top 5 bits of G (`0xF8`),
/// and top 4 bits of B (`0xF0`).
/// Exact port of `colorMatches` (`scratch-render src/RenderWebGL.js:80-84`).
#[inline]
pub const fn color_matches(a: [u8; 3], b: [u8; 3]) -> bool {
    (a[0] & 0xF8) == (b[0] & 0xF8)
        && (a[1] & 0xF8) == (b[1] & 0xF8)
        && (a[2] & 0xF0) == (b[2] & 0xF0)
}

/// Stage metrics needed by touching / hit-test queries.
#[derive(Clone, Copy, Debug)]
pub struct StageQueryContext {
    pub x_left: f64,
    pub x_right: f64,
    pub y_bottom: f64,
    pub y_top: f64,
    pub native_size: [f64; 2],
    pub background_color4f: [f32; 4],
    pub background_color3b: [u8; 3],
    pub offscreen_touching: bool,
    pub allow_private_skin_access: bool,
}

/// Convert a client-space coordinate `(center_x, center_y)` on a canvas of size
/// `(client_width, client_height)` into a Scratch world-space integer `Rectangle`.
///
/// Exact port of `RenderWebGL.clientSpaceToScratchBounds`
/// (`scratch-render src/RenderWebGL.js:1327-1350`).
pub fn client_space_to_scratch_bounds(
    ctx: &StageQueryContext,
    client_width: f64,
    client_height: f64,
    center_x: f64,
    center_y: f64,
    touch_width: f64,
    touch_height: f64,
) -> Rectangle {
    if client_width <= 0.0 || client_height <= 0.0 {
        return Rectangle::default();
    }
    let client_to_scratch_x = ctx.native_size[0] / client_width;
    let client_to_scratch_y = ctx.native_size[1] / client_height;

    let mut width = touch_width * client_to_scratch_x;
    let mut height = touch_height * client_to_scratch_y;

    // RenderWebGL.js:1336-1337
    width = (width + 0.5).floor().clamp(1.0, MAX_TOUCH_SIZE[0]);
    height = (height + 0.5).floor().clamp(1.0, MAX_TOUCH_SIZE[1]);

    // RenderWebGL.js:1338-1345
    let x = (center_x * client_to_scratch_x) - ((width - 1.0) / 2.0);
    let y = (center_y * client_to_scratch_y) + ((height - 1.0) / 2.0);

    let x_ofs = if (width as i64) % 2 != 0 { 0.0 } else { -0.5 };
    let y_ofs = if (height as i64) % 2 != 0 { 0.0 } else { -0.5 };

    // RenderWebGL.js:1347-1348
    Rectangle::from_bounds(
        (ctx.x_left + x + x_ofs).floor(),
        (ctx.x_left + x + x_ofs + width - 1.0).floor(),
        (ctx.y_top - y + y_ofs).ceil(),
        (ctx.y_top - y + y_ofs + height - 1.0).ceil(),
    )
}

/// Compute the clamped integer touching bounds for a drawable
/// (`scratch-render src/RenderWebGL.js:1656-1678`).
fn touching_bounds(
    ctx: &StageQueryContext,
    drawable_id: DrawableId,
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &HashMap<SkinId, Skin>,
) -> Option<Rectangle> {
    let drawable = drawables.get_mut(&drawable_id)?;
    let skin_id = drawable.skin_id()?;
    let skin = skins.get(&skin_id)?;
    let size = skin.size();
    if size[0] <= 0.0 || size[1] <= 0.0 {
        return None;
    }

    let mut bounds = drawable.get_fast_bounds(Some(skin));
    if !ctx.offscreen_touching {
        bounds.clamp(ctx.x_left, ctx.x_right, ctx.y_bottom, ctx.y_top);
    }
    bounds.snap_to_int();
    if bounds.width() == 0.0 || bounds.height() == 0.0 {
        return None;
    }
    Some(bounds)
}

/// Candidate drawable that intersects the query drawable's bounds (ordered top-most first).
struct TouchCandidate {
    id: DrawableId,
    intersection: Rectangle,
}

/// Filter candidate drawables to those intersecting `drawable_id`'s touching bounds,
/// ordered topmost-first (`scratch-render src/RenderWebGL.js:1687-1726`).
fn candidates_touching(
    ctx: &StageQueryContext,
    drawable_id: DrawableId,
    candidate_ids: &[DrawableId],
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> Vec<TouchCandidate> {
    let Some(bounds) = touching_bounds(ctx, drawable_id, drawables, skins) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    // Iterate backwards so topmost drawable is checked first (RenderWebGL.js:1694)
    for &id in candidate_ids.iter().rev() {
        if id == drawable_id {
            continue;
        }
        let Some(drawable) = drawables.get_mut(&id) else {
            continue;
        };
        if !drawable.visible() {
            continue;
        }
        let Some(skin_id) = drawable.skin_id() else {
            continue;
        };
        let Some(skin) = skins.get_mut(&skin_id) else {
            continue;
        };
        if !ctx.allow_private_skin_access && skin.is_private() {
            continue;
        }
        skin.update_silhouette(drawable.scale());
        drawable.update_matrix(Some(skin));
        let mut cand_bounds = drawable.get_fast_bounds(Some(skin));
        cand_bounds.snap_to_int();
        if bounds.intersects(&cand_bounds) {
            result.push(TouchCandidate {
                id,
                intersection: Rectangle::intersect(&bounds, &cand_bounds),
            });
        }
    }
    result
}

/// Union of all candidate intersections (`scratch-render src/RenderWebGL.js:1734-1742`).
fn candidates_union_bounds(candidates: &[TouchCandidate]) -> Option<Rectangle> {
    let mut iter = candidates.iter();
    let first = iter.next()?.intersection;
    Some(iter.fold(first, |acc, c| Rectangle::union(&acc, &c.intersection)))
}

/// Blend top-most-first `candidate_ids` over the stage background at Scratch world point `[x, y]`.
/// Exact port of `RenderWebGL.sampleColor4b` (`scratch-render src/RenderWebGL.js:2339-2369`).
pub fn sample_color_4b(
    ctx: &StageQueryContext,
    world_pos: [f64; 2],
    candidate_ids_top_first: &[DrawableId],
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> [u8; 4] {
    let mut dst_r = 0.0_f64;
    let mut dst_g = 0.0_f64;
    let mut dst_b = 0.0_f64;
    let mut blend_alpha = 1.0_f64;

    for &id in candidate_ids_top_first {
        if blend_alpha == 0.0 {
            break;
        }
        let Some(drawable) = drawables.get_mut(&id) else {
            continue;
        };
        let Some(skin_id) = drawable.skin_id() else {
            continue;
        };
        let Some(skin) = skins.get_mut(&skin_id) else {
            continue;
        };
        let sample = drawable.sample_color_4b(skin, world_pos, effect_mask::ALL);
        // Equivalent to gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA) (RenderWebGL.js:2355-2359)
        dst_r += sample[0] as f64 * blend_alpha;
        dst_g += sample[1] as f64 * blend_alpha;
        dst_b += sample[2] as f64 * blend_alpha;
        blend_alpha *= 1.0 - (sample[3] as f64 / 255.0);
    }

    // Fallback to background color (RenderWebGL.js:2363-2367)
    dst_r += 255.0 * ctx.background_color4f[0] as f64 * blend_alpha;
    dst_g += 255.0 * ctx.background_color4f[1] as f64 * blend_alpha;
    dst_b += 255.0 * ctx.background_color4f[2] as f64 * blend_alpha;
    blend_alpha *= 1.0 - ctx.background_color4f[3] as f64;
    let dst_a = 255.0 * (1.0 - blend_alpha);

    [
        clamp_u8_round(dst_r),
        clamp_u8_round(dst_g),
        clamp_u8_round(dst_b),
        clamp_u8_round(dst_a),
    ]
}

/// Check if `drawable_id` is touching any visible drawable in `candidate_ids`.
/// Exact port of `RenderWebGL.isTouchingDrawables` (`scratch-render src/RenderWebGL.js:1274-1313`).
pub fn is_touching_drawables(
    ctx: &StageQueryContext,
    drawable_id: DrawableId,
    candidate_ids: &[DrawableId],
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> bool {
    // Invisible tester touches nothing (RenderWebGL.js:1276-1278)
    let Some(tester) = drawables.get(&drawable_id) else {
        return false;
    };
    if !tester.visible() {
        return false;
    }

    let visible_candidates: Vec<DrawableId> = candidate_ids
        .iter()
        .copied()
        .filter(|id| drawables.get(id).is_some_and(|d| d.visible()))
        .collect();

    let candidates = candidates_touching(ctx, drawable_id, &visible_candidates, drawables, skins);
    if candidates.is_empty() {
        return false;
    }

    let Some(bounds) = candidates_union_bounds(&candidates) else {
        return false;
    };

    let cand_ids: Vec<DrawableId> = candidates.iter().map(|c| c.id).collect();
    let x_start = bounds.left as i32;
    let x_end = bounds.right as i32;
    let y_start = bounds.bottom as i32;
    let y_end = bounds.top as i32;

    // RenderWebGL.js:1297-1310
    for x in x_start..=x_end {
        for y in y_start..=y_end {
            let pt = [x as f64, y as f64];
            let tester_hit = {
                let d = drawables.get_mut(&drawable_id).unwrap();
                match d.skin_id().and_then(|sid| skins.get_mut(&sid)) {
                    Some(skin) => d.is_touching_point(skin, pt),
                    None => false,
                }
            };
            if tester_hit {
                for &cid in &cand_ids {
                    let cand_hit = {
                        let d = drawables.get_mut(&cid).unwrap();
                        match d.skin_id().and_then(|sid| skins.get_mut(&sid)) {
                            Some(skin) => d.is_touching_point(skin, pt),
                            None => false,
                        }
                    };
                    if cand_hit {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Check if `drawable_id` (optionally masked to pixels matching `mask3b`) is touching
/// any pixel on the stage whose composited color matches `color3b` under Scratch's
/// 5-bit R / 5-bit G / 4-bit B tolerance (`0xF8 / 0xF8 / 0xF0`).
///
/// Unlike `is_touching_drawables`, an invisible tester IS still tested (`RenderWebGL.js:1076`).
/// Exact port of `RenderWebGL.isTouchingColor` (`scratch-render src/RenderWebGL.js:1082-1148`).
pub fn is_touching_color(
    ctx: &StageQueryContext,
    drawable_id: DrawableId,
    draw_list: &[DrawableId],
    color3b: [u8; 3],
    mask3b: Option<[u8; 3]>,
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> bool {
    if !drawables.contains_key(&drawable_id) {
        return false;
    }
    let visible_list: Vec<DrawableId> = draw_list
        .iter()
        .copied()
        .filter(|id| drawables.get(id).is_some_and(|d| d.visible()))
        .collect();

    let candidates = candidates_touching(ctx, drawable_id, &visible_list, drawables, skins);

    // RenderWebGL.js:1085-1098
    let bounds = if color_matches(color3b, ctx.background_color3b) {
        match touching_bounds(ctx, drawable_id, drawables, skins) {
            Some(b) => b,
            None => return false,
        }
    } else if candidates.is_empty() {
        return false;
    } else {
        match candidates_union_bounds(&candidates) {
            Some(b) => b,
            None => return false,
        }
    };

    let cand_ids: Vec<DrawableId> = candidates.iter().map(|c| c.id).collect();
    // Masked drawable ignores ghost effect (RenderWebGL.js:1120-1121)
    let mask_effect_filter = !effect_mask::GHOST;

    let x_start = bounds.left as i32;
    let x_end = bounds.right as i32;
    let y_start = bounds.bottom as i32;
    let y_end = bounds.top as i32;

    // RenderWebGL.js:1124-1146
    for y in y_start..=y_end {
        for x in x_start..=x_end {
            let pt = [x as f64, y as f64];
            let tester_matches = {
                let d = drawables.get_mut(&drawable_id).unwrap();
                match d.skin_id().and_then(|sid| skins.get_mut(&sid)) {
                    Some(skin) => match mask3b {
                        Some(m3b) => {
                            let sampled = d.sample_color_4b(skin, pt, mask_effect_filter);
                            mask_matches(sampled, m3b)
                        }
                        None => d.is_touching_point(skin, pt),
                    },
                    None => false,
                }
            };
            if tester_matches {
                let blended = sample_color_4b(ctx, pt, &cand_ids, drawables, skins);
                if color_matches([blended[0], blended[1], blended[2]], color3b) {
                    return true;
                }
            }
        }
    }
    false
}

/// Determine if a drawable is touching a Scratch world-space point `[x, y]`
/// (or a client-space box via `drawable_touching_client`). Ignores visibility.
/// Exact port of `RenderWebGL.drawableTouching` (`scratch-render src/RenderWebGL.js:1363-1387`).
#[allow(clippy::too_many_arguments)]
pub fn drawable_touching_client(
    ctx: &StageQueryContext,
    drawable_id: DrawableId,
    client_width: f64,
    client_height: f64,
    center_x: f64,
    center_y: f64,
    touch_width: f64,
    touch_height: f64,
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> bool {
    let Some(drawable) = drawables.get_mut(&drawable_id) else {
        return false;
    };
    let Some(skin_id) = drawable.skin_id() else {
        return false;
    };
    let Some(skin) = skins.get_mut(&skin_id) else {
        return false;
    };

    let bounds = client_space_to_scratch_bounds(
        ctx,
        client_width,
        client_height,
        center_x,
        center_y,
        touch_width,
        touch_height,
    );
    let mut drawable_bounds = drawable.get_fast_bounds(Some(skin));
    drawable_bounds.snap_to_int();
    if !drawable_bounds.intersects(&bounds) {
        return false;
    }

    for y in (bounds.bottom as i32)..=(bounds.top as i32) {
        for x in (bounds.left as i32)..=(bounds.right as i32) {
            if drawable.is_touching_point(skin, [x as f64, y as f64]) {
                return true;
            }
        }
    }
    false
}

/// Direct Scratch world-coordinate point hit-test (helper for mouse-pointer / click tests).
pub fn drawable_touching_point(
    drawable_id: DrawableId,
    scratch_x: f64,
    scratch_y: f64,
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> bool {
    let Some(drawable) = drawables.get_mut(&drawable_id) else {
        return false;
    };
    let Some(skin_id) = drawable.skin_id() else {
        return false;
    };
    let Some(skin) = skins.get_mut(&skin_id) else {
        return false;
    };
    let mut drawable_bounds = drawable.get_fast_bounds(Some(skin));
    drawable_bounds.snap_to_int();
    let pt_rect = Rectangle::from_bounds(scratch_x, scratch_x, scratch_y, scratch_y);
    if !drawable_bounds.intersects(&pt_rect) {
        return false;
    }
    drawable.is_touching_point(skin, [scratch_x, scratch_y])
}

/// Pick the topmost visible, non-100%-ghosted drawable at client coordinates `(center_x, center_y)`.
/// Exact port of `RenderWebGL.pick` (`scratch-render src/RenderWebGL.js:1403-1461`).
#[allow(clippy::too_many_arguments)]
pub fn pick(
    ctx: &StageQueryContext,
    client_width: f64,
    client_height: f64,
    center_x: f64,
    center_y: f64,
    touch_width: f64,
    touch_height: f64,
    candidate_ids: Option<&[DrawableId]>,
    draw_list: &[DrawableId],
    drawables: &mut HashMap<DrawableId, Drawable>,
    skins: &mut HashMap<SkinId, Skin>,
) -> DrawableId {
    let bounds = client_space_to_scratch_bounds(
        ctx,
        client_width,
        client_height,
        center_x,
        center_y,
        touch_width,
        touch_height,
    );
    if !bounds.left.is_finite() || !bounds.bottom.is_finite() {
        return ID_NONE;
    }

    let explicit = candidate_ids.is_some();
    let list = candidate_ids.unwrap_or(draw_list);
    let mut filtered = Vec::new();
    for &id in list {
        let Some(drawable) = drawables.get_mut(&id) else {
            continue;
        };
        if !explicit && !drawable.interactive {
            continue;
        }
        // RenderWebGL.js:1415: visible and u_ghost !== 0
        if drawable.visible() && drawable.effect_uniforms().u_ghost != 0.0 {
            let Some(skin_id) = drawable.skin_id() else {
                continue;
            };
            let Some(skin) = skins.get_mut(&skin_id) else {
                continue;
            };
            let dbounds = drawable.get_fast_bounds(Some(skin));
            if bounds.intersects(&dbounds) {
                skin.update_silhouette(drawable.scale());
                drawable.update_matrix(Some(skin));
                filtered.push(id);
            }
        }
    }
    if filtered.is_empty() {
        return ID_NONE;
    }

    // Count hits per drawable across the touch rectangle (RenderWebGL.js:1429-1460)
    let mut hits: HashMap<DrawableId, u32> = HashMap::new();
    for y in (bounds.bottom as i32)..=(bounds.top as i32) {
        for x in (bounds.left as i32)..=(bounds.right as i32) {
            let pt = [x as f64, y as f64];
            for &id in filtered.iter().rev() {
                let d = drawables.get_mut(&id).unwrap();
                let skin = skins.get_mut(&d.skin_id().unwrap()).unwrap();
                if d.is_touching_point(skin, pt) {
                    *hits.entry(id).or_insert(0) += 1;
                    break;
                }
            }
        }
    }

    let mut best_id = ID_NONE;
    let mut best_hits = 0u32;
    for &id in filtered.iter().rev() {
        let count = hits.get(&id).copied().unwrap_or(0);
        if count > best_hits {
            best_hits = count;
            best_id = id;
        }
    }
    best_id
}
