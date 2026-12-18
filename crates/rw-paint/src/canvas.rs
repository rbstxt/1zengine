use egui::{
    Color32, ColorImage, CursorIcon, Pos2, Sense, Stroke, StrokeKind, TextureFilter, TextureHandle,
    TextureOptions, TextureWrapMode, Ui, Vec2 as ScreenVec, pos2, vec2,
};
use kurbo::{Point, Rect, Vec2};
use rw_addons::paint::{SnapGuide, StageColorPatch};
use rw_theme::Theme;

use crate::{
    editor::{
        Action, AnchorRef, DEFAULT_ZOOM, Document, DragLayer, DragScene, Editor, GestureKind,
        Handle, Mode, Selection, View,
    },
    geometry, text_raster, vector, workspace,
};

const MIN_ZOOM: f64 = 0.05;
const STANDARD_MIN_ZOOM: f64 = 0.333; // scratch-paint helper/view.js:21 (OUTERMOST_ZOOM_LEVEL = 0.333)
const ZOOM_INCREMENT: f64 = 0.5; // scratch-paint containers/paint-editor.jsx:76-78 (ZOOM_INCREMENT = 0.5)
const WHEEL_ZOOM_DIVISOR: f32 = 500.0; // scratch-paint containers/scrollable-canvas.jsx:147 (-deltaY / 500)
const DOUBLE_CLICK_SECONDS: f64 = 0.25; // scratch-paint helper/selection-tools/select-tool.js:23-25 (DOUBLE_CLICK_MILLIS = 250)
const GUIDE: Color32 = Color32::from_rgb(0, 157, 236); // scratch-paint helper/guides.js:5 (GUIDE_BLUE = '#009dec')
const GUIDE_GREY: Color32 = Color32::from_gray(170); // scratch-paint helper/guides.js:6 (GUIDE_GREY = '#aaaaaa')
const GUIDE_STROKE_WIDTH: f32 = 1.0; // scratch-paint helper/guides.js:9 (strokeWidth = 1 / paper.view.zoom)
const CHECKERBOARD_SIZE: f64 = 8.0; // scratch-paint helper/layer.js:7 (CHECKERBOARD_SIZE = 8)
const CHECKER_OPACITY: f64 = 0.55; // scratch-paint helper/layer.js:320,333 (opacity: 0.55)
const PAPER_CANVAS_BG_LIGHT: Color32 = Color32::from_rgb(0xD9, 0xE3, 0xF2); // scratch-paint containers/paper-canvas.css:8 (#D9E3F2)
const PAPER_CANVAS_BG_DARK: Color32 = Color32::from_rgb(0x22, 0x22, 0x22); // scratch-paint containers/paper-canvas.css:11 (#222)
const OUTLINE_OUTER_LIGHT_RGBA: [u8; 4] = [66, 128, 215, 64]; // scratch-paint helper/layer.js:286,298 (#4280D7 @ 0.25)
const OUTLINE_INNER_DARK: Color32 = Color32::from_gray(85); // scratch-paint helper/layer.js:287 (#555555)
const CROSSHAIR_IDLE_ALPHA: u8 = 41; // scratch-paint helper/layer.js:342 (_makeCrosshair(0.16, guideLayer))
const CROSSHAIR_FULL_ALPHA: u8 = 191; // scratch-paint helper/layer.js:9 (CROSSHAIR_FULL_OPACITY = 0.75)
const CROSSHAIR_FADE_DISTANCE: f64 = 10.0; // scratch-paint helper/selection-tools/move-tool.js:14 (FADE_DISTANCE = 10)
const SCROLLBAR_SIZE: f32 = 8.0; // scratch-paint components/scrollable-canvas/scrollable-canvas.css:1 ($scrollbar-size: 8px)
const SCROLLBAR_PADDING: f32 = 4.0; // scratch-paint components/scrollable-canvas/scrollable-canvas.css:2 ($scrollbar-padding: 4px)
const SCROLLBAR_COLOR_RGBA: [u8; 4] = [190, 190, 190, 204]; // scratch-paint components/scrollable-canvas/scrollable-canvas.css:5 (rgba(190, 190, 190, 0.8))
const CANVAS_BORDER_RADIUS: f32 = 4.0; // scratch-paint components/paint-editor/paint-editor.css:137 (border-radius: .25rem)
const LINE_SNAP_TOLERANCE: f64 = 6.0; // scratch-paint containers/line-mode.jsx:21-23 (SNAP_TOLERANCE = 6)
const RESHAPE_TOLERANCE: f32 = 6.25; // scratch-paint helper/selection-tools/reshape-tool.js:35-49 (HANDLE_RADIUS 5.25 + HANDLE_PADDING 1)
const WORKSPACE_BUFFER_HALF: f64 = 25.0; // scratch-paint helper/view.js:18,65,68 (BUFFER = 50 -> paper.js expand(50) = 25 per side)
const SELECTION_ANCHOR_SIZE: f32 = 12.0; // scratch-paint helper/selection-tools/bounding-box-tool.js:13 (SELECTION_ANCHOR_SIZE = 12)
const SCALE_HANDLE_RADIUS: f32 = 4.0; // scratch-paint helper/selection-tools/bounding-box-tool.js:261 (radius: 4 / zoom)
const SCALE_HANDLE_SHADOW_RADIUS: f32 = 5.5; // scratch-paint helper/selection-tools/bounding-box-tool.js:249 (radius: 5.5 / zoom)
const SCALE_HANDLE_SHADOW_ALPHA: u8 = 31; // scratch-paint helper/selection-tools/bounding-box-tool.js:251 (opacity: .12)
const ROTATE_HANDLE_OFFSET: f32 = 20.0; // scratch-paint helper/selection-tools/bounding-box-tool.js:277 (offset = Point(0, 20))
/// SVG path of the rotation arrow (scratch-paint helper/selection-tools/bounding-box-tool.js:17-31, ARROW_PATH).
const ROTATE_ARROW_D: &str = "M19.28,1.09C19.28.28,19,0,18.2,0c-1.67,0-3.34,0-5,0-.34,0-.88.24-1,.47a1.4,1.4,0,0,0,.36,1.08,15.27,15.27,0,0,0,1.46,1.36A6.4,6.4,0,0,1,6.52,4,5.85,5.85,0,0,1,5.24,3,15.27,15.27,0,0,0,6.7,1.61,1.4,1.4,0,0,0,7.06.54C7,.3,6.44.07,6.1.06c-1.67,0-3.34,0-5,0C.28,0,0,.31,0,1.12c0,1.67,0,3.34,0,5a1.23,1.23,0,0,0,.49,1,1.22,1.22,0,0,0,1-.31A14.38,14.38,0,0,0,2.84,5.26l.73.62a9.45,9.45,0,0,0,7.34,2,9.45,9.45,0,0,0,4.82-2.05l.73-.62a14.38,14.38,0,0,0,1.29,1.51,1.22,1.22,0,0,0,1,.31,1.23,1.23,0,0,0,.49-1C19.31,4.43,19.29,2.76,19.28,1.09Z";
/// ARROW_PATH ink extents, used as the icon's viewBox (bounding-box-tool.js:17-31).
/// Measured from the path data (flattened Beziers + arc endpoints): x 0..19.29, y 0..7.98.
const ROTATE_ARROW_SIZE: ScreenVec = ScreenVec { x: 19.29, y: 7.98 };
/// scratch-paint bounding-box-tool.js:280 (arrows.translate(point + offset + (-10.5, -5))).
const ROTATE_ARROW_SHIFT: ScreenVec = ScreenVec { x: -10.5, y: -5.0 };
/// scratch-paint helper/style-path.js:608 (`strokeColor = 'cornflowerblue'`).
const CORNFLOWER_BLUE: Color32 = Color32::from_rgb(0x64, 0x95, 0xED);
const LOUPE_RADIUS: usize = 20; // scratch-paint helper/tools/eye-dropper.js:4 (LOUPE_RADIUS = 20)
const LOUPE_ZOOM_SCALE: usize = 3; // scratch-paint helper/tools/eye-dropper.js:5 (ZOOM_SCALE = 3)
const LOUPE_BOX_SIZE: f32 = 5.0; // scratch-paint components/loupe/loupe.jsx:22 (boxSize = 5)
const LOUPE_RING_WIDTH: f32 = 15.0; // scratch-paint components/loupe/loupe.jsx:24 (colorRingWidth = 15; inner half = 7.5 visible)
const OVERSCAN_FRAC: f64 = 0.35;
/// Upper bound for the baked checkerboard texture. Beyond this the tiled path is used instead
/// (the bake would be rejected by the driver anyway); canonical 1x/2x captures stay far below.
const MAX_CHECKER_SIDE: usize = 4096;

#[derive(Clone, Copy)]
struct VectorCache {
    world_rect: Rect,
    // The area represented by the render, including transparent space omitted from the texture.
    coverage: Rect,
    zoom: f64,
    dpr: f32,
    #[cfg(target_arch = "wasm32")]
    font_state: (usize, usize),
}

pub(crate) struct CanvasTexture {
    handle: TextureHandle,
    generation: u64,
    is_bitmap: bool,
    pixel_size: [usize; 2],
    used_pixel_size: [usize; 2],
    vector_cache: Option<VectorCache>,
}

#[derive(Clone, Copy)]
struct Mapping {
    canvas: egui::Rect,
    view: View,
}

impl Mapping {
    fn to_screen(self, point: Point) -> Pos2 {
        let d = (point - self.view.center) * self.view.zoom;
        self.canvas.center() + vec2(d.x as f32, d.y as f32)
    }

    fn to_world(self, point: Pos2) -> Point {
        let d = point - self.canvas.center();
        self.view.center + Vec2::new(d.x.into(), d.y.into()) / self.view.zoom
    }

    fn rect(self, rect: Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            self.to_screen(rect.origin()),
            self.to_screen(Point::new(rect.x1, rect.y1)),
        )
    }

    fn visible(self) -> Rect {
        Rect::from_points(
            self.to_world(self.canvas.min),
            self.to_world(self.canvas.max),
        )
    }
}

pub(crate) fn zoom(editor: &mut Editor, step: i8) {
    if step == 0 {
        editor.view.zoom = DEFAULT_ZOOM;
        return;
    }
    // scratch-paint containers/paint-editor.jsx:234-237 (step from OUTERMOST_ZOOM_LEVEL lands on 0.5).
    // 大きいステージに合わせた倍率からは、逆方向へ飛ばないように少しずつ戻す。
    let next = if step == 1 && editor.view.zoom <= STANDARD_MIN_ZOOM {
        let finer = editor.view.zoom * 1.5;
        if editor.view.zoom == STANDARD_MIN_ZOOM || finer >= STANDARD_MIN_ZOOM {
            DEFAULT_ZOOM
        } else {
            finer
        }
    } else if step == -1 {
        if editor.view.zoom <= STANDARD_MIN_ZOOM {
            editor.view.zoom / 1.5
        } else {
            (editor.view.zoom - ZOOM_INCREMENT).max(STANDARD_MIN_ZOOM)
        }
    } else {
        editor.view.zoom + ZOOM_INCREMENT
    };
    let anchor = editor
        .selection_bounds()
        .map_or(editor.view.center, |rect| rect.center());
    zoom_at(&mut editor.view, next, anchor);
}

fn zoom_at(view: &mut View, next: f64, anchor: Point) {
    let next = next.max(MIN_ZOOM); // scratch-paint helper/view.js:124
    view.center = anchor - (anchor - view.center) * (view.zoom / next);
    view.zoom = next;
}

pub(crate) fn show(editor: &mut Editor, ui: &mut Ui, outer: egui::Rect, theme: &Theme) {
    // scratch-paint components/paint-editor/paint-editor.css:136 (1px border) + containers/paper-canvas.css:2-5 (1px inset)
    let rect = outer.shrink(2.0);
    if rect.width() <= 2.0 || rect.height() <= 2.0 {
        return;
    }
    let is_bitmap = editor.document.is_bitmap();
    let size_id = ui.scope_id().with("paint-canvas-size");
    let prior_size = ui
        .ctx()
        .data(|data| data.get_temp::<(ScreenVec, bool, f64, Point)>(size_id));
    if let Some((size, prior_bitmap, _, _)) = prior_size
        && prior_bitmap != is_bitmap
    {
        editor.view.center.y += f64::from(rect.height() - size.y) / (2.0 * editor.view.zoom);
    }
    let toolbar_zoomed = prior_size.is_some_and(|(_, _, zoom, _)| zoom != editor.view.zoom);
    editor.fit(rect);
    // Toolbar zoom runs before the canvas. Clip empty space when it changes the zoom.
    // scratch-paint helper/view.js:132-133,157-161.
    if toolbar_zoomed {
        let visible = Mapping {
            canvas: rect,
            view: editor.view,
        }
        .visible();
        let bounds = work_bounds(editor, visible, true);
        clamp_view(editor, visible, bounds);
    }
    let dark = editor.dark.unwrap_or(theme.mode == rw_theme::Mode::Dark);
    let response = ui.interact(
        rect,
        ui.scope_id().with("paint-canvas"),
        Sense::CLICK | Sense::DRAG,
    );
    let painter = ui.painter().with_clip_rect(rect);
    let mapping = Mapping {
        canvas: rect,
        view: editor.view,
    };
    let bounds = work_bounds(editor, mapping.visible(), false);
    let thumbs = if editor.eyedropper.is_none() {
        scrollbars(ui, editor, mapping, outer.shrink(1.0), bounds)
    } else {
        [None; 2]
    };

    let (
        position,
        pressed,
        released,
        down,
        middle_pressed,
        middle_down,
        space,
        modifiers,
        scroll,
        pinch,
        now,
    ) = ui.input(|input| {
        (
            input.pointer.interact_pos(),
            input.pointer.button_pressed(egui::PointerButton::Primary),
            input.pointer.button_released(egui::PointerButton::Primary),
            input.pointer.primary_down(),
            input.pointer.button_pressed(egui::PointerButton::Middle),
            input.pointer.middle_down(),
            input.key_down(egui::Key::Space),
            input.modifiers,
            input.smooth_scroll_delta(),
            input.zoom_delta(),
            input.time,
        )
    });
    let hovered = position.is_some_and(|point| {
        response.contains_pointer()
            && !thumbs
                .iter()
                .flatten()
                .any(|thumb| thumb.expand(4.0).contains(point))
    });
    let in_stage_pick = position.is_some_and(|point| {
        editor
            .stage_pick_rect()
            .is_some_and(|stage| stage.contains(point))
    });
    if editor.eyedropper.is_some() && pressed && !hovered && !in_stage_pick {
        editor.eyedropper = None;
        editor.stage_loupe = None;
    }
    if let Some(position) = position {
        let world = mapping.to_world(position);
        if hovered && editor.gesture.is_none() {
            if scroll != ScreenVec::ZERO || pinch != 1.0 {
                // scratch-paint containers/scrollable-canvas.jsx:145 (`event.metaKey || event.ctrlKey`)
                // zooms on either command modifier; everything else pans.
                if modifiers.command || modifiers.ctrl || pinch != 1.0 {
                    let next = if pinch != 1.0 {
                        editor.view.zoom * f64::from(pinch)
                    } else {
                        editor.view.zoom + f64::from(scroll.y / WHEEL_ZOOM_DIVISOR)
                    };
                    zoom_at(&mut editor.view, next, world);
                } else {
                    let (dx, dy) = if modifiers.shift && scroll.x == 0.0 {
                        (scroll.y, 0.0)
                    } else {
                        (scroll.x, scroll.y)
                    };
                    editor.view.center -=
                        Vec2::new(f64::from(dx), f64::from(dy)) / editor.view.zoom;
                }
            }
            if editor.eyedropper.is_some() && released {
                editor.sample(world);
            } else if editor.eyedropper.is_none() && editor.ready() && (pressed || middle_pressed) {
                let double_clicked = pressed
                    && editor.last_click.is_some_and(|(t, p)| {
                        now - t < DOUBLE_CLICK_SECONDS && p.distance(position) <= 4.0
                    });
                if pressed {
                    editor.last_click = Some((now, position));
                }
                ui.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
                if middle_pressed || space {
                    editor.begin(
                        world,
                        GestureKind::Pan {
                            center: editor.view.center,
                            screen: position,
                        },
                    );
                } else {
                    let action_bounds = editor.action_bounds(mapping.visible());
                    if action_bounds.contains(world) {
                        press(editor, mapping, world, position, modifiers, double_clicked);
                    }
                }
            }
        }
        if editor.gesture.is_some() {
            let limit = editor.action_bounds(mapping.visible());
            let world = Point::new(
                world.x.clamp(limit.x0, limit.x1),
                world.y.clamp(limit.y0, limit.y1),
            );
            editor.update_gesture(world, position, modifiers);
        }
        // scratch-paint helper/tools/fill-tool.js:162-164 recolours the hovered item on every mouse
        // move, and :117-127 restores it when the pointer leaves either the item or the canvas.
        // Do not preview on the frame that commits a fill: `fill_at` already applied the real edit.
        if editor.gesture.is_none() && editor.eyedropper.is_none() && !pressed {
            editor.preview_fill_hover(hovered.then_some(world));
        }
    } else {
        editor.clear_fill_preview();
    }

    if (down || middle_down) && editor.gesture.is_some() {
        ui.ctx()
            .set_cursor_icon(match editor.gesture.as_ref().map(|gesture| &gesture.kind) {
                // scratch-paint containers/scrollable-canvas.jsx:58-59,72,80.
                Some(GestureKind::Pan { .. }) => CursorIcon::Move,
                Some(GestureKind::Transform { handle, .. }) => handle_cursor(*handle, true),
                _ => canvas_cursor(editor.eyedropper.is_some()),
            });
    } else if editor.gesture.is_some() {
        editor.end_gesture();
    } else if in_stage_pick && editor.eyedropper.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::None);
    } else if hovered {
        ui.ctx().set_cursor_icon(if space {
            canvas_cursor(editor.eyedropper.is_some())
        } else {
            position.map_or_else(
                || canvas_cursor(editor.eyedropper.is_some()),
                |pointer| hover_cursor(editor, mapping, pointer, modifiers),
            )
        });
    }

    let visible = Mapping {
        canvas: rect,
        view: editor.view,
    }
    .visible();
    let clamp_bounds = if editor.view.zoom != mapping.view.zoom {
        work_bounds(editor, visible, true)
    } else {
        // scratch-paint helper/view.js:164-167 clamps pan against the existing workspace.
        bounds
    };
    clamp_view(editor, visible, clamp_bounds);
    let view_moving = prior_size.is_some_and(|(_, _, prior_zoom, prior_center)| {
        prior_zoom != editor.view.zoom || prior_center != editor.view.center
    });
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            size_id,
            (rect.size(), is_bitmap, editor.view.zoom, editor.view.center),
        );
    });
    let mapping = Mapping {
        canvas: rect,
        view: editor.view,
    };
    let checker = Checkerboard::new(editor.board, editor.document.is_bitmap(), dark);
    checker.show(ui, &painter, mapping, view_moving);
    let crosshair_tex = crosshair_texture(ui.ctx());
    if let Some(handle) = &crosshair_tex {
        paint_crosshair(
            &painter,
            handle,
            mapping.to_screen(editor.board.center()),
            CROSSHAIR_IDLE_ALPHA,
        );
    }
    editor.onions.paint(
        ui,
        &painter,
        true,
        editor.board,
        &editor.project_fonts,
        editor.view.zoom,
        f64::from(ui.ctx().pixels_per_point()),
        |bounds| mapping.rect(bounds),
    );
    image(editor, ui, &painter, mapping);
    editor.onions.paint(
        ui,
        &painter,
        false,
        editor.board,
        &editor.project_fonts,
        editor.view.zoom,
        f64::from(ui.ctx().pixels_per_point()),
        |bounds| mapping.rect(bounds),
    );
    if let Some(alpha) = drag_crosshair_alpha(editor)
        && let Some(handle) = &crosshair_tex
    {
        paint_crosshair(
            &painter,
            handle,
            mapping.to_screen(editor.board.center()),
            alpha,
        );
    }
    // scratch-paint helper/layer.js:285-299 (blueRect = ART_BOARD_BOUNDS.expand(5) @ strokeWidth 2, whiteRect = expand(1) @ strokeWidth 2)
    let artboard = mapping.rect(editor.board);
    let [or, og, ob, oa] = OUTLINE_OUTER_LIGHT_RGBA;
    painter.rect_stroke(
        artboard.expand((editor.view.zoom * 2.5) as f32),
        0.0,
        Stroke::new(
            editor.view.zoom as f32 * 2.0,
            Color32::from_rgba_unmultiplied(or, og, ob, oa),
        ),
        StrokeKind::Middle,
    );
    painter.rect_stroke(
        artboard.expand((editor.view.zoom * 0.5) as f32),
        0.0,
        Stroke::new(
            editor.view.zoom as f32 * 2.0,
            if dark {
                OUTLINE_INNER_DARK
            } else {
                Color32::WHITE
            },
        ),
        StrokeKind::Middle,
    );
    let guide_pointer = ui.input(|input| input.pointer.hover_pos());
    guides(
        editor,
        &painter,
        mapping,
        guide_pointer.filter(|_| hovered && !space && !middle_down),
    );
    let [sr, sg, sb, sa] = SCROLLBAR_COLOR_RGBA;
    let scrollbar_color = Color32::from_rgba_unmultiplied(sr, sg, sb, sa);
    for thumb in thumbs.into_iter().flatten() {
        painter.rect_filled(thumb, SCROLLBAR_SIZE / 2.0, scrollbar_color);
    }
    // scratch-paint components/paint-editor/paint-editor.css:136-137 (border: 1px solid $ui-pane-border; border-radius: .25rem)
    ui.painter().rect_stroke(
        outer,
        CANVAS_BORDER_RADIUS,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    text(editor, ui, mapping);
    editor.keys(ui, mapping.visible());
    if hovered
        && editor.eyedropper.is_some()
        && let Some(position) = position
    {
        loupe(editor, ui, mapping, checker, position);
    } else if editor.eyedropper.is_some()
        && let Some((pos, patch)) = &editor.stage_loupe
    {
        stage_loupe(ui, checker.dark, *pos, patch);
    }

    if let Some(error) = &editor.error {
        rw_theme::text::paint_aligned(
            &painter,
            rect.center(),
            egui::Align2::CENTER_CENTER,
            error,
            rw_theme::text::TextStyle::gui(12.0),
            theme.text_primary,
        );
    }
}

fn press(
    editor: &mut Editor,
    mapping: Mapping,
    world: Point,
    screen: Pos2,
    modifiers: egui::Modifiers,
    double_clicked: bool,
) {
    if editor.mode == Mode::Text {
        if editor.text.is_none()
            && editor.has_text_selection()
            && let Some(bounds) = editor.selection_bounds()
        {
            let rect = mapping.rect(bounds);
            if let Some(handle) = handle_hit(rect, screen) {
                editor.begin(
                    world,
                    GestureKind::Transform {
                        handle,
                        bounds,
                        last: world,
                    },
                );
                return;
            }
            if rect.contains(screen) && !modifiers.shift {
                if double_clicked {
                    let items = editor.selection.items();
                    if items.len() == 1 && editor.open_text_item(items[0]) {
                        return;
                    }
                }
                editor.begin(
                    world,
                    GestureKind::Transform {
                        handle: Handle::Move,
                        bounds,
                        last: world,
                    },
                );
                editor.clone_on_drag(modifiers.alt);
                return;
            }
        }
        editor.begin_text(world);
        return;
    }
    if editor.mode == Mode::Fill {
        if editor.document.is_bitmap() {
            editor.begin_bit_fill(world, modifiers.shift);
        } else {
            // scratch-paint helper/tools/fill-tool.js:156-160 (`handleMouseDown` ->
            // `updateFillPreview`) runs the same preview pass before committing; our hover pass
            // already did the work, and `fill_at` restores it before applying the real edit.
            editor.fill_at(world, modifiers.shift);
        }
        return;
    }
    if matches!(editor.mode, Mode::Rectangle | Mode::Oval)
        && let Some(bounds) = editor.selection_bounds()
    {
        let rect = mapping.rect(bounds);
        if let Some(handle) = handle_hit(rect, screen) {
            editor.begin(
                world,
                GestureKind::Transform {
                    handle,
                    bounds,
                    last: world,
                },
            );
            return;
        }
        if rect.contains(screen) && !modifiers.shift {
            editor.begin(
                world,
                GestureKind::Transform {
                    handle: Handle::Move,
                    bounds,
                    last: world,
                },
            );
            editor.clone_on_drag(modifiers.alt);
            return;
        }
    }
    if !matches!(editor.mode, Mode::Select | Mode::Reshape) {
        if editor.mode != Mode::Eraser || editor.document.is_bitmap() {
            editor.commit_floating();
            editor.clear_selection();
        }
        let line_start_hit = if editor.mode == Mode::Line
            && let Document::Vector(vector) = &editor.document
        {
            vector.snap_endpoint(world, LINE_SNAP_TOLERANCE / editor.view.zoom, None)
        } else {
            None
        };
        let start = line_start_hit.map_or(world, |hit| hit.point);
        editor.begin(
            start,
            GestureKind::Paint {
                points: vec![start],
                current: start,
                constrain: modifiers.shift,
                centered: modifiers.alt,
                line_start_hit,
                last_bitmap_point: start,
                stroke_mask: Vec::new(),
            },
        );
        return;
    }

    if modifiers.alt && center_anchor_hit(mapping.to_screen(editor.board.center()), screen) {
        let previous = if editor.document.is_bitmap() {
            Selection::None
        } else {
            editor.selection.clone()
        };
        editor.select_for_center();
        if let Some(bounds) = editor.selection_bounds() {
            editor.begin(
                world,
                GestureKind::Transform {
                    handle: Handle::Center,
                    bounds,
                    last: world,
                },
            );
            editor.set_gesture_selection_restore(previous);
        }
        return;
    }

    if editor.mode == Mode::Reshape {
        let mut insert_hit = None;
        let mut anchor_hit: Option<AnchorRef> = None;
        let mut control_hit: Option<(AnchorRef, geometry::Control)> = None;
        if let Document::Vector(vector) = &editor.document {
            // 1. Check control handles of all currently selected anchors.
            for anchor in &editor.anchors {
                if let Some((path, transform)) = vector.anchors_at(&anchor.path)
                    && let Some(control) = geometry::control_handles(&path, anchor.index)
                        .into_iter()
                        .flatten()
                        .find(|control| {
                            mapping
                                .to_screen(transform * control.point)
                                .distance(screen)
                                <= RESHAPE_TOLERANCE
                        })
                {
                    control_hit = Some((anchor.clone(), control));
                    break;
                }
            }
            if control_hit.is_none() {
                let mut candidate_paths = reshape_paths(editor, vector);
                candidate_paths.sort_unstable_by(|a, b| b.cmp(a));
                // 2. Check unique anchors of active reshape target / selected paths.
                'anchors: for path_id in &candidate_paths {
                    if let Some((path, transform)) = vector.anchors_at(path_id) {
                        for (idx, pt) in geometry::unique_anchors(&path) {
                            if mapping.to_screen(transform * pt).distance(screen)
                                <= RESHAPE_TOLERANCE
                            {
                                anchor_hit = Some(AnchorRef {
                                    path: path_id.clone(),
                                    index: idx,
                                });
                                break 'anchors;
                            }
                        }
                    }
                }
                // 3. Check curve segments for point insertion (guarded against double-click!).
                if anchor_hit.is_none() && !double_clicked {
                    for path_id in &candidate_paths {
                        if let Some((path, transform)) = vector.anchors_at(path_id)
                            && transform.determinant().abs() > 1e-9
                        {
                            let tol = f64::from(RESHAPE_TOLERANCE) / editor.view.zoom;
                            if let Some((next_path, inserted)) =
                                geometry::insert_point_on_curve(&path, transform, world, tol)
                            {
                                insert_hit = Some((path_id.clone(), next_path, inserted));
                                break;
                            }
                        }
                    }
                }
            }
        }
        if let Some((primary, control)) = control_hit {
            editor.begin(
                world,
                GestureKind::Anchor {
                    anchors: vec![primary.clone()],
                    primary,
                    control: Some(control),
                },
            );
            return;
        }
        if let Some(hit) = anchor_hit {
            if double_clicked {
                editor.anchors = vec![hit];
                editor.action(Action::Delete);
                return;
            }
            if modifiers.shift {
                if let Some(pos) = editor.anchors.iter().position(|a| a == &hit) {
                    editor.anchors.remove(pos);
                    return;
                }
                editor.anchors.push(hit.clone());
            } else if !editor.anchors.contains(&hit) {
                editor.anchors = vec![hit.clone()];
            }
            let anchors = editor.anchors.clone();
            editor.begin(
                world,
                GestureKind::Anchor {
                    primary: hit,
                    anchors,
                    control: None,
                },
            );
            return;
        }
        if let Some((path_id, next_path, inserted)) = insert_hit {
            editor.insert_anchor(path_id, &next_path, inserted, world);
            return;
        }
        // 4. Sub-select leaf path (even inside a `<g>`) without moving the whole group.
        if let Some(leaf) = editor.hit_leaf(world) {
            if double_clicked
                && let Some(top) = leaf.top()
                && editor.is_editable_text(top)
            {
                editor.set_mode(Mode::Text);
                editor.open_text_item(top);
                return;
            }
            editor.anchors.clear();
            editor.reshape_target = Some(leaf.clone());
            if let Some(top) = leaf.top() {
                editor.select_hit(top, modifiers.shift);
            }
            return;
        }
        // Check if double-clicking text item in Reshape mode
        if double_clicked
            && let Some(item) = editor.hit(world)
            && editor.is_editable_text(item)
        {
            editor.set_mode(Mode::Text);
            editor.open_text_item(item);
            return;
        }
        editor.anchors.clear();
        editor.reshape_target = None;
        if !modifiers.shift {
            editor.clear_selection();
        }
        editor.begin(
            world,
            GestureKind::Marquee {
                end: world,
                extend: modifiers.shift,
            },
        );
        return;
    }

    if let Some(bounds) = editor.selection_bounds() {
        let rect = mapping.rect(bounds);
        if let Some(handle) = handle_hit(rect, screen) {
            editor.begin(
                world,
                GestureKind::Transform {
                    handle,
                    bounds,
                    last: world,
                },
            );
            return;
        }
        if rect.contains(screen) && !modifiers.shift {
            if double_clicked
                && let Some(item) = editor.hit(world)
                && editor.is_editable_text(item)
            {
                editor.set_mode(Mode::Text);
                editor.open_text_item(item);
                return;
            }
            editor.begin(
                world,
                GestureKind::Transform {
                    handle: Handle::Move,
                    bounds,
                    last: world,
                },
            );
            editor.clone_on_drag(modifiers.alt);
            return;
        }
    }

    if let Some(item) = editor.hit(world) {
        if double_clicked && editor.is_editable_text(item) {
            editor.set_mode(Mode::Text);
            editor.open_text_item(item);
            return;
        }
        if editor.select_hit(item, modifiers.shift)
            && let Some(bounds) = editor.selection_bounds()
        {
            editor.begin(
                world,
                GestureKind::Transform {
                    handle: Handle::Move,
                    bounds,
                    last: world,
                },
            );
            editor.clone_on_drag(modifiers.alt);
        }
    } else {
        if !modifiers.shift {
            editor.commit_floating();
            editor.clear_selection();
        }
        editor.begin(
            world,
            GestureKind::Marquee {
                end: world,
                extend: modifiers.shift,
            },
        );
    }
}

fn reshape_paths(editor: &Editor, vector: &vector::Vector) -> Vec<vector::NodePath> {
    if let Some(target) = &editor.reshape_target {
        return vec![target.clone()];
    }
    let mut paths = Vec::new();
    let mut all_leaves: Option<Vec<vector::NodePath>> = None;
    for &item in editor.selection.items() {
        if let Some(p) = vector.single_leaf_path(item) {
            paths.push(p);
        } else {
            let leaves = all_leaves.get_or_insert_with(|| vector.all_leaf_paths());
            for p in leaves.iter() {
                if p.top() == Some(item) {
                    paths.push(p.clone());
                }
            }
        }
    }
    paths
}

/// The selection anchor is a 12x12 cross (bounding-box-tool.js:13,216-227) drawn at 1/zoom and hit
/// tested with the tool tolerance of 2/zoom (select-tool.js:110), so its half extent is 8 screen px.
fn center_anchor_hit(center: Pos2, pointer: Pos2) -> bool {
    let delta = pointer - center;
    delta.x.abs() <= 8.0 && delta.y.abs() <= 8.0
}

fn handle_hit(rect: egui::Rect, pos: Pos2) -> Option<Handle> {
    // scratch-paint bounding-box-tool.js:106-124: scale handles take priority over rotation.
    // A scale handle's hit area is its r=4 circle plus the 2/zoom hit tolerance
    // (bounding-box-tool.js:254-267, select-tool.js:110) -> 6 screen px.
    for (handle, point) in handles(rect) {
        if matches!(handle, Handle::Rotate) {
            continue;
        }
        if point.distance(pos) <= 6.0 {
            return Some(handle);
        }
    }
    rotate_handle_rect(rect)
        .expand(2.0)
        .contains(pos)
        .then_some(Handle::Rotate)
}

/// Screen rect covered by the rotation handle: the 1x20 stem plus the 19.31x6.13 arrow, both
/// scaled by 1/zoom around the bottom-center (scratch-paint bounding-box-tool.js:270-292).
fn rotate_handle_rect(bounds: egui::Rect) -> egui::Rect {
    let stem = egui::Rect::from_min_max(
        pos2(bounds.center().x - 1.0, bounds.bottom()),
        pos2(bounds.center().x, bounds.bottom() + ROTATE_HANDLE_OFFSET),
    );
    stem.union(rotate_arrow_rect(bounds))
}

fn rotate_arrow_rect(bounds: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        pos2(
            bounds.center().x + ROTATE_ARROW_SHIFT.x,
            bounds.bottom() + ROTATE_HANDLE_OFFSET + ROTATE_ARROW_SHIFT.y,
        ),
        ROTATE_ARROW_SIZE,
    )
}

// scratch-paint lib/cursors.js:1-9, helper/selection-tools/bounding-box-tool.js:99-104,115-138,172-175.
fn handle_cursor(handle: Handle, dragging: bool) -> CursorIcon {
    match handle {
        Handle::Scale { x: 0, .. } => CursorIcon::ResizeVertical,
        Handle::Scale { y: 0, .. } => CursorIcon::ResizeHorizontal,
        Handle::Scale { x, y } if x == y => CursorIcon::ResizeNwSe,
        Handle::Scale { .. } => CursorIcon::ResizeNeSw,
        Handle::Rotate | Handle::Move | Handle::Center if dragging => CursorIcon::Grabbing,
        Handle::Move => CursorIcon::Default,
        Handle::Rotate | Handle::Center => CursorIcon::Grab,
    }
}

fn hover_cursor(
    editor: &Editor,
    map: Mapping,
    pointer: Pos2,
    modifiers: egui::Modifiers,
) -> CursorIcon {
    if editor.eyedropper.is_some() {
        return CursorIcon::None;
    }
    if matches!(editor.mode, Mode::Select | Mode::Reshape)
        && modifiers.alt
        && center_anchor_hit(map.to_screen(editor.board.center()), pointer)
    {
        return CursorIcon::Grab;
    }
    let has_bbox = matches!(editor.mode, Mode::Select | Mode::Rectangle | Mode::Oval)
        || (editor.mode == Mode::Text && editor.text.is_none() && editor.has_text_selection());
    if has_bbox && let Some(bounds) = editor.selection_bounds() {
        let rect = map.rect(bounds);
        if let Some(handle) = handle_hit(rect, pointer) {
            if modifiers.command
                && matches!(
                    handle,
                    Handle::Scale { x: 0, .. } | Handle::Scale { y: 0, .. }
                )
                && editor
                    .addon_settings
                    .as_deref()
                    .is_some_and(|s| s.enabled("paint-skew"))
            {
                return match handle {
                    Handle::Scale { x: 0, .. } => CursorIcon::ResizeHorizontal,
                    _ => CursorIcon::ResizeVertical,
                };
            }
            return handle_cursor(handle, false);
        }
    }
    canvas_cursor(false)
}

fn canvas_cursor(eyedropper: bool) -> CursorIcon {
    // scratch-paint containers/paper-canvas.jsx:357,393 binds the cursor reducer directly
    // to the canvas. reducers/cursor.js:7,20-23 defaults to an arrow and hides the pointer
    // for the eyedropper. Text editing uses the separate textarea (helper/tools/text-tool.js:195-202).
    if eyedropper {
        CursorIcon::None
    } else {
        CursorIcon::Default
    }
}

fn work_bounds(editor: &Editor, visible: Rect, clip_empty: bool) -> Rect {
    workspace_bounds(
        editor.board,
        editor.vector_artwork_bounds(),
        visible,
        clip_empty,
    )
}

fn workspace_bounds(board: Rect, art: Option<Rect>, visible: Rect, clip_empty: bool) -> Rect {
    // scratch-paint helper/view.js:56-88
    let mut bounds = board;
    if !clip_empty {
        bounds = bounds.union(visible);
    }
    if let Some(art) = art {
        bounds = bounds.union(art.inflate(WORKSPACE_BUFFER_HALF, WORKSPACE_BUFFER_HALF));
    }
    bounds =
        bounds.intersect(workspace(board).inflate(WORKSPACE_BUFFER_HALF, WORKSPACE_BUFFER_HALF));
    bounds.inflate(
        (visible.width() - bounds.width()).max(0.0) / 2.0,
        (visible.height() - bounds.height()).max(0.0) / 2.0,
    )
}

fn clamp_view(editor: &mut Editor, visible: Rect, bounds: Rect) {
    editor.view.center += view_overflow(visible, bounds);
}

fn view_overflow(visible: Rect, bounds: Rect) -> Vec2 {
    // scratch-paint helper/view.js:91-105
    Vec2::new(
        (bounds.x0 - visible.x0).max(0.0) + (bounds.x1 - visible.x1).min(0.0),
        (bounds.y0 - visible.y0).max(0.0) + (bounds.y1 - visible.y1).min(0.0),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn view_crop_keeps_the_device_pixel_grid() {
        let origin = kurbo::Point::new(0.25, 0.125);
        let bounds = kurbo::Rect::new(10.0, 20.0, 30.0, 40.0);
        assert_eq!(
            super::artwork_crop(bounds, origin, 2.0, [128, 128]),
            Some(([45, 45], [17, 37]))
        );
        assert_eq!(super::artwork_crop(bounds, origin, 2.0, [32, 32]), None);
    }

    use super::*;

    #[test]
    fn low_fit_zoom_steps_out_without_jumping_in() {
        let mut editor = Editor::default();
        editor.view.zoom = 0.1;
        zoom(&mut editor, -1);
        assert!(editor.view.zoom < 0.1);
        for _ in 0..20 {
            zoom(&mut editor, -1);
        }
        assert_eq!(editor.view.zoom, MIN_ZOOM);
        zoom(&mut editor, 1);
        assert!(editor.view.zoom > MIN_ZOOM);

        editor.view.zoom = 0.4;
        zoom(&mut editor, -1);
        assert_eq!(editor.view.zoom, STANDARD_MIN_ZOOM);
    }

    #[test]
    fn checker_key_ignores_the_canvas_origin() {
        // A page scroll moves the editor viewport (and with it the canvas rectangle) without
        // changing `view`; the baked checkerboard depends only on canvas-relative geometry, so the
        // cache key must not change or every scrolled frame re-bakes a canvas-sized texture.
        let board = Rect::new(0.0, 0.0, 480.0, 360.0);
        let checker = Checkerboard::new(board, false, false);
        let view = View::default();
        let ppp = 10.0;
        let at = |min: Pos2| Mapping {
            canvas: egui::Rect::from_min_size(min, ScreenVec::new(465.0, 395.0)),
            view,
        };
        let key = checker.key(at(pos2(100.0, 200.0)), ppp);
        assert_eq!(key, checker.key(at(pos2(100.0, 240.0)), ppp));
        assert_eq!(key, checker.key(at(pos2(140.0, 260.0)), ppp));
        // A different canvas size is a different bake.
        let bigger = Mapping {
            canvas: egui::Rect::from_min_size(pos2(100.0, 200.0), ScreenVec::new(466.0, 395.0)),
            view,
        };
        assert_ne!(key, checker.key(bigger, ppp));
    }

    include!("canvas_bench.rs");

    #[test]
    fn costume_canvas_hover_and_drag_avoid_full_artwork_uploads() {
        measure_costume_frames(true);
    }
    #[test]
    fn vector_patch_matches_full_render_on_the_same_device_grid() {
        let board = Rect::new(0.0, 0.0, 160.0, 120.0);
        let import = |body: &str| {
            vector::Vector::import(
                &format!(
                    "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 80 60'>{body}</svg>"
                ),
                Point::new(40.0, 30.0),
                board,
            )
            .unwrap()
            .tree()
            .unwrap()
        };
        let base = import("<path d='M4 4h60v40H4z' fill='#f45'/>");
        let preview = import("<path d='M10 10h30v18H10z' fill='#237' fill-opacity='0.5'/>");
        let committed = import(concat!(
            "<path d='M4 4h60v40H4z' fill='#f45'/>",
            "<path d='M10 10h30v18H10z' fill='#237' fill-opacity='0.5'/>",
        ));
        let size = [256, 192];
        let scale = 2.25;
        let origin = Point::new(3.5, 5.25);
        let expected =
            render_vector_artwork(&committed, None, None, size, scale, origin, [0, 0]).unwrap();
        let patch = render_vector_artwork(
            &base,
            None,
            Some(&preview),
            [98, 64],
            scale,
            origin,
            [27, 30],
        )
        .unwrap();
        for y in 0..patch.height() {
            for x in 0..patch.width() {
                assert_eq!(patch.pixel(x, y), expected.pixel(x + 27, y + 30));
            }
        }
    }

    #[test]
    fn canvas_cursor_defaults_to_arrow_for_bitmap_and_vector_tools() {
        let mut editor = Editor::default();
        let pointer = pos2(40.0, 40.0);
        let mapping = Mapping {
            canvas: egui::Rect::from_center_size(pointer, ScreenVec::splat(80.0)),
            view: editor.view,
        };
        for document in [
            Document::default(),
            Document::Bitmap(crate::bitmap::Bitmap::default()),
        ] {
            editor.document = document;
            for mode in [
                Mode::Select,
                Mode::Reshape,
                Mode::Brush,
                Mode::Eraser,
                Mode::Fill,
                Mode::Text,
                Mode::Line,
                Mode::Oval,
                Mode::Rectangle,
            ] {
                editor.mode = mode;
                assert_eq!(
                    hover_cursor(&editor, mapping, pointer, egui::Modifiers::NONE),
                    CursorIcon::Default
                );
            }
        }
        assert_eq!(canvas_cursor(true), CursorIcon::None);
        assert_eq!(handle_cursor(Handle::Rotate, false), CursorIcon::Grab);
        assert_eq!(handle_cursor(Handle::Rotate, true), CursorIcon::Grabbing);
        assert_eq!(handle_cursor(Handle::Move, false), CursorIcon::Default);
        assert_eq!(handle_cursor(Handle::Move, true), CursorIcon::Grabbing);
        for (x, y, cursor) in [
            (0, -1, CursorIcon::ResizeVertical),
            (1, 0, CursorIcon::ResizeHorizontal),
            (1, -1, CursorIcon::ResizeNeSw),
            (1, 1, CursorIcon::ResizeNwSe),
        ] {
            assert_eq!(handle_cursor(Handle::Scale { x, y }, false), cursor);
        }
    }

    #[test]
    fn artwork_growth_keeps_the_view_in_place() {
        let board = Rect::new(0.0, 0.0, 480.0, 360.0);
        let visible = Rect::new(-40.0, -30.0, 520.0, 390.0);
        let stroke = Rect::new(465.0, 40.0, 505.0, 60.0);

        let before = workspace_bounds(board, None, visible, false);
        let after = workspace_bounds(board, Some(stroke), visible, false);
        assert!(after.x1 > before.x1);
        assert_eq!(view_overflow(visible, before), Vec2::ZERO);
        assert_eq!(view_overflow(visible, after), Vec2::ZERO);
    }

    #[test]
    fn clamp_scrolls_by_the_overflow() {
        let bounds = Rect::new(0.0, 0.0, 480.0, 360.0);
        let visible = Rect::new(-12.0, 100.0, 288.0, 380.0);
        assert_eq!(view_overflow(visible, bounds), Vec2::new(12.0, -20.0));
    }
}

fn scrollbars(
    ui: &mut Ui,
    editor: &mut Editor,
    map: Mapping,
    rect: egui::Rect,
    bounds: Rect,
) -> [Option<egui::Rect>; 2] {
    let visible = map.visible();
    let mut result = [None; 2];
    // scratch-paint components/scrollable-canvas/scrollable-canvas.css:1-40
    let track_inset = SCROLLBAR_SIZE + 2.0 * SCROLLBAR_PADDING;
    let thumb_offset = SCROLLBAR_SIZE + SCROLLBAR_PADDING;
    for (axis, size, length, offset, workspace_length) in [
        (
            0,
            rect.width() - track_inset,
            visible.width(),
            visible.x0 - bounds.x0,
            bounds.width(),
        ),
        (
            1,
            rect.height() - track_inset,
            visible.height(),
            visible.y0 - bounds.y0,
            bounds.height(),
        ),
    ] {
        if length >= workspace_length - 0.001 || size <= 0.0 {
            continue;
        }
        let start = (offset / workspace_length) as f32 * size + SCROLLBAR_PADDING;
        let extent = (length / workspace_length) as f32 * size;
        let thumb = if axis == 0 {
            egui::Rect::from_min_size(
                pos2(rect.left() + start, rect.bottom() - thumb_offset),
                vec2(extent, SCROLLBAR_SIZE),
            )
        } else {
            egui::Rect::from_min_size(
                pos2(rect.right() - thumb_offset, rect.top() + start),
                vec2(SCROLLBAR_SIZE, extent),
            )
        };
        let mut hitbox = thumb;
        hitbox.extend_with(if axis == 0 {
            thumb.right_bottom() + vec2(0.0, SCROLLBAR_PADDING)
        } else {
            thumb.right_bottom() + vec2(SCROLLBAR_PADDING, 0.0)
        });
        let response = ui
            .interact(
                hitbox,
                ui.scope_id().with(("paint-scroll", axis)),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if response.dragged() {
            let delta = response.drag_delta();
            if axis == 0 {
                editor.view.center.x += f64::from(delta.x) * workspace_length / f64::from(size);
            } else {
                editor.view.center.y += f64::from(delta.y) * workspace_length / f64::from(size);
            }
        }
        result[axis] = Some(thumb);
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CheckerTileKey {
    cell_px: u32,
    dark: bool,
    bitmap: bool,
}

#[derive(Clone)]
struct CheckerTiles {
    key: CheckerTileKey,
    board: TextureHandle,
    workspace: Option<TextureHandle>,
}

fn make_checker_tile(
    ctx: &egui::Context,
    name: &str,
    cell: usize,
    light: [u8; 3],
    tile: [u8; 3],
    bitmap: bool,
) -> TextureHandle {
    let dark_rgb: [u8; 3] = std::array::from_fn(|i| {
        let base = f64::from(light[i]);
        (base + (f64::from(tile[i]) - base) * CHECKER_OPACITY).round() as u8
    });
    let c_light = Color32::from_rgb(light[0], light[1], light[2]);
    let c_dark = Color32::from_rgb(dark_rgb[0], dark_rgb[1], dark_rgb[2]);
    let side = cell * 2;
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        let y_first = y < cell;
        for x in 0..side {
            let x_first = x < cell;
            let is_dark = if bitmap {
                x_first != y_first
            } else {
                x_first == y_first
            };
            pixels.push(if is_dark { c_dark } else { c_light });
        }
    }
    let options = TextureOptions {
        magnification: TextureFilter::Linear,
        minification: TextureFilter::Linear,
        wrap_mode: TextureWrapMode::Repeat,
        mipmap_mode: None,
    };
    ctx.load_texture(name, ColorImage::new([side, side], pixels), options)
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct CheckerKey {
    board: [f64; 4],
    workspace: [f64; 4],
    center: (f64, f64),
    zoom: f64,
    /// Canvas size in CSS px, not its screen position: the baked pattern only depends on the
    /// canvas-relative geometry (see `background_texture`), so moving the editor viewport — a page
    /// scroll that moves `map.canvas` but not `map.view` — reuses the texture instead of
    /// re-baking a canvas-sized surface every frame.
    canvas_size: [f32; 2],
    ppp: f32,
    size: [usize; 2],
    dark: bool,
    bitmap: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Checkerboard {
    board: Rect,
    workspace: Rect,
    dark: bool,
    bitmap: bool,
}

impl Checkerboard {
    fn new(board: Rect, bitmap: bool, dark: bool) -> Self {
        Self {
            board,
            workspace: if bitmap { board } else { workspace(board) },
            dark,
            bitmap,
        }
    }

    fn outside_color(self) -> Color32 {
        if self.dark {
            PAPER_CANVAS_BG_DARK
        } else {
            PAPER_CANVAS_BG_LIGHT
        }
    }

    /// Cache identity for the baked `background_texture`.
    ///
    /// Every sample in the bake is relative to the canvas: `world = view.center +
    /// ((pixel + 0.5)/ppp - canvas.width/2) / zoom`, so `canvas.min` never reaches the pixels.
    /// Keying on the canvas *size* (not its screen rect) is what makes a page scroll — which moves
    /// `map.canvas` while `map.view` stays put — reuse the texture instead of re-baking a
    /// canvas-sized surface every frame. At high browser zoom (devicePixelRatio 10) the old
    /// position-keyed cache burned a multi-megapixel CPU bake per frame (~12 fps while scrolling).
    fn key(self, map: Mapping, ppp: f32) -> CheckerKey {
        CheckerKey {
            board: [self.board.x0, self.board.y0, self.board.x1, self.board.y1],
            workspace: [
                self.workspace.x0,
                self.workspace.y0,
                self.workspace.x1,
                self.workspace.y1,
            ],
            center: (map.view.center.x, map.view.center.y),
            zoom: map.view.zoom,
            canvas_size: [map.canvas.width(), map.canvas.height()],
            ppp,
            size: device_size(map.canvas, ppp),
            dark: self.dark,
            bitmap: self.bitmap,
        }
    }

    fn color(self, point: Point, extent: f64) -> Color32 {
        if !self.workspace.contains(point) {
            return self.outside_color();
        }
        let on_board = self.board.contains(point);
        // scratch-paint helper/layer.js:183-186,304-305,320,333
        let light = if self.dark {
            if on_board { [17; 3] } else { [51; 3] }
        } else if on_board {
            [255; 3]
        } else {
            [236, 241, 249]
        };
        let tile = if self.dark { [34; 3] } else { [217, 227, 242] };
        let center = self.board.center();
        let x = stripe_coverage(point.x - center.x, extent);
        let y = stripe_coverage(point.y - center.y, extent);
        let coverage = if self.bitmap {
            x + y - 2.0 * x * y
        } else {
            1.0 - x - y + 2.0 * x * y
        };
        let [r, g, b] = std::array::from_fn(|i| {
            let b = f64::from(light[i]);
            (b + (f64::from(tile[i]) - b) * coverage * CHECKER_OPACITY).round() as u8
        });
        Color32::from_rgb(r, g, b)
    }

    /// Box-filtered checkerboard baked at device resolution.
    ///
    /// scratch-paint draws the tiles as a paper.js path (`helper/layer.js:190-232`) whose cells are
    /// `CHECKERBOARD_SIZE` project units (`layer.js:7,322,332`), anchored at the artboard centre:
    /// the 180x136 cell grid is even in both axes, so a cell boundary passes through `CENTER` and
    /// the cell right/below it is the tile colour (`layer.js:307-317`, `_makeBackgroundPaper`
    /// even-odd fill). On screen that is a 8 x zoom px lattice whose edges land on fractional
    /// positions: the reference resolves them with a one-pixel coverage ramp (e.g. row 298 crosses
    /// at x=302.30, 311.34, 320.30 ...), while a nearest-neighbour tiled texture snaps them to whole
    /// pixels. Baking the coverage reproduces those fractional edges.
    fn background_texture(self, ui: &Ui, map: Mapping) -> TextureHandle {
        let ppp = ui.ctx().pixels_per_point();
        let key = self.key(map, ppp);
        let size = key.size;
        let id = egui::Id::unique("paint-checker-background");
        let cached = ui
            .ctx()
            .data(|data| data.get_temp::<(CheckerKey, TextureHandle)>(id));
        if let Some((cached_key, handle)) = &cached
            && *cached_key == key
        {
            return handle.clone();
        }
        // Sample relative to the canvas centre: `canvas.min` cancels out, so the baked pixels are
        // the same for every screen position of the canvas (`background_texture`'s key relies on
        // this).
        let canvas_size = map.canvas.size();
        let center = pos2(canvas_size.x / 2.0, canvas_size.y / 2.0);

        // scratch-paint containers/paper-canvas.css:8,11 (#D9E3F2 light, #222 dark)
        let outside = self.outside_color();
        let board_center = self.board.center();
        let zoom = map.view.zoom;
        // Screen points per device pixel, and the same in world units.
        let step = 1.0 / f64::from(ppp);
        let extent = step / zoom;
        // scratch-paint helper/layer.js:190-232 builds a regular grid. Coverage
        // along each axis is independent, so evaluate the grid once per column/row.
        let axis = |length,
                    min,
                    screen_center,
                    world_center,
                    board_center,
                    workspace: std::ops::RangeInclusive<f64>,
                    board: std::ops::RangeInclusive<f64>| {
            (0..length)
                .map(|pixel| {
                    let screen = f64::from(min) + (pixel as f64 + 0.5) * step;
                    let world = world_center + (screen - f64::from(screen_center)) / zoom;
                    (
                        workspace.contains(&world),
                        board.contains(&world),
                        stripe_coverage(world - board_center, extent),
                    )
                })
                .collect::<Vec<_>>()
        };
        let columns = axis(
            size[0],
            0.0,
            center.x,
            map.view.center.x,
            board_center.x,
            self.workspace.x0..=self.workspace.x1,
            self.board.x0..=self.board.x1,
        );
        let rows = axis(
            size[1],
            0.0,
            center.y,
            map.view.center.y,
            board_center.y,
            self.workspace.y0..=self.workspace.y1,
            self.board.y0..=self.board.y1,
        );
        let mut pixels = Vec::with_capacity(size[0] * size[1]);
        let tile: [u8; 3] = if self.dark { [34; 3] } else { [217, 227, 242] };
        let row = |row_on_board: bool, y: f64| {
            columns
                .iter()
                .map(move |&(column_visible, column_on_board, x)| {
                    if !column_visible {
                        return outside;
                    }
                    // scratch-paint helper/layer.js:183-186,304-305,320,333
                    let light: [u8; 3] = match (self.dark, row_on_board && column_on_board) {
                        (true, true) => [17; 3],
                        (true, false) => [51; 3],
                        (false, true) => [255; 3],
                        (false, false) => [236, 241, 249],
                    };
                    let coverage: f64 = if self.bitmap {
                        x + y - 2.0 * x * y
                    } else {
                        1.0 - x - y + 2.0 * x * y
                    };
                    let [r, g, b] = std::array::from_fn(|i| {
                        let base = f64::from(light[i]);
                        (base + (f64::from(tile[i]) - base) * coverage * CHECKER_OPACITY).round()
                            as u8
                    });
                    Color32::from_rgb(r, g, b)
                })
        };
        // Only rows that cross a checker edge need unique coverage calculations.
        let mut repeated = [[None, None], [None, None]];
        for (visible, on_board, coverage) in rows {
            if !visible {
                pixels.resize(pixels.len() + size[0], outside);
            } else if coverage == 0.0 || coverage == 1.0 {
                let row = repeated[usize::from(on_board)][coverage as usize]
                    .get_or_insert_with(|| row(on_board, coverage).collect::<Vec<_>>());
                pixels.extend_from_slice(row);
            } else {
                pixels.extend(row(on_board, coverage));
            }
        }
        let options = TextureOptions {
            magnification: TextureFilter::Nearest,
            minification: TextureFilter::Nearest,
            wrap_mode: TextureWrapMode::ClampToEdge,
            mipmap_mode: None,
        };
        let image = ColorImage::new(size, pixels);
        let handle = if let Some((_, mut handle)) = cached {
            if handle.size() == size {
                handle.set_partial([0, 0], image, options);
            } else {
                handle.set(image, options);
            }
            handle
        } else {
            ui.ctx()
                .load_texture("Costume checkerboard", image, options)
        };
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, (key, handle.clone())));
        handle
    }

    fn show_tiled(self, ui: &Ui, painter: &egui::Painter, map: Mapping, cell_px: u32) {
        painter.rect_filled(map.canvas, 0.0, self.outside_color());
        let key = CheckerTileKey {
            cell_px,
            dark: self.dark,
            bitmap: self.bitmap,
        };
        let id = egui::Id::unique("paint-checker-tiles");
        let cached = ui.ctx().data(|data| data.get_temp::<CheckerTiles>(id));
        let tiles = if let Some(tiles) = cached
            && tiles.key == key
        {
            tiles
        } else {
            let cell = cell_px as usize;
            let tile: [u8; 3] = if self.dark { [34; 3] } else { [217, 227, 242] };
            let board_light: [u8; 3] = if self.dark { [17; 3] } else { [255; 3] };
            let ws_light: [u8; 3] = if self.dark { [51; 3] } else { [236, 241, 249] };
            let board = make_checker_tile(
                ui.ctx(),
                "Costume checkerboard board tile",
                cell,
                board_light,
                tile,
                self.bitmap,
            );
            let workspace = (!self.bitmap).then(|| {
                make_checker_tile(
                    ui.ctx(),
                    "Costume checkerboard workspace tile",
                    cell,
                    ws_light,
                    tile,
                    false,
                )
            });
            let tiles = CheckerTiles {
                key,
                board,
                workspace,
            };
            ui.ctx()
                .data_mut(|data| data.insert_temp(id, tiles.clone()));
            tiles
        };

        let board_center = self.board.center();
        let period_world = 2.0 * CHECKERBOARD_SIZE;
        let paint_rect = |handle: &TextureHandle, world_rect: Rect| {
            let screen = map.rect(world_rect).intersect(map.canvas);
            if !screen.is_positive() {
                return;
            }
            let w_min = map.to_world(screen.min) - board_center;
            let w_max = map.to_world(screen.max) - board_center;
            let uv = egui::Rect::from_min_max(
                pos2(
                    (w_min.x / period_world) as f32,
                    (w_min.y / period_world) as f32,
                ),
                pos2(
                    (w_max.x / period_world) as f32,
                    (w_max.y / period_world) as f32,
                ),
            );
            painter.image(handle.id(), screen, uv, Color32::WHITE);
        };
        if let Some(ws_tex) = &tiles.workspace {
            paint_rect(ws_tex, self.workspace);
        }
        paint_rect(&tiles.board, self.board);
    }

    /// Exact-coverage checkerboard covering the whole paper view.
    fn show(self, ui: &Ui, painter: &egui::Painter, map: Mapping, view_moving: bool) {
        let ppp = ui.ctx().pixels_per_point();
        let cell_px = CHECKERBOARD_SIZE * map.view.zoom * f64::from(ppp);
        let cell_int = cell_px.round().max(1.0);
        let is_int_cell = (cell_px - cell_int).abs() < 1e-3 && cell_int <= 256.0;
        // At very high browser zoom (devicePixelRatio 10) the canvas can exceed the driver's
        // texture limit; the cheap tiled path keeps the checker pattern scrolling there. The
        // canonical 1x/2x captures never reach the limit, so exact-coverage edges below are
        // unchanged. The tile is drawn with world-mapped UVs, so a clamped cell only softens it.
        let oversized = device_size(map.canvas, ppp)
            .iter()
            .any(|side| *side >= MAX_CHECKER_SIDE);
        if is_int_cell || (cell_int <= 256.0 && (oversized || view_moving)) {
            self.show_tiled(ui, painter, map, cell_int as u32);
            return;
        }
        if oversized {
            // Same cell cap as the tiled path above, so zooming never bakes a huge tile.
            self.show_tiled(ui, painter, map, 256);
            return;
        }
        let handle = self.background_texture(ui, map);
        painter.image(
            handle.id(),
            map.canvas,
            egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// Device-pixel size of the checkerboard bake.
///
/// The bake covers the whole canvas at device resolution. Very high browser zoom can make the
/// canvas's device size exceed the driver's texture limit (a 500 % browser zoom on a 2x display is
/// devicePixelRatio 10, so a 465x395 CSS canvas becomes 4650x3950 px); the surface is then capped
/// rather than uploaded and rejected. Capping only affects zoom levels far above the canonical
/// 1x/2x captures.
fn device_size(canvas: egui::Rect, ppp: f32) -> [usize; 2] {
    [
        ((canvas.width() * ppp).round() as usize).clamp(1, MAX_CHECKER_SIDE),
        ((canvas.height() * ppp).round() as usize).clamp(1, MAX_CHECKER_SIDE),
    ]
}

fn stripe_coverage(center: f64, width: f64) -> f64 {
    let period = 2.0 * CHECKERBOARD_SIZE;
    let integral = |point: f64| {
        (point / period).floor() * CHECKERBOARD_SIZE
            + point.rem_euclid(period).min(CHECKERBOARD_SIZE)
    };
    (integral(center + width / 2.0) - integral(center - width / 2.0)) / width
}

fn loupe(editor: &Editor, ui: &Ui, map: Mapping, checker: Checkerboard, position: Pos2) {
    // scratch-paint components/loupe/loupe.jsx:25-26 (loupeDiameter = ZOOM_SCALE * LOUPE_RADIUS * 2 = 120)
    const DIAMETER: usize = LOUPE_ZOOM_SCALE * LOUPE_RADIUS * 2;
    const RADIUS: f32 = DIAMETER as f32 / 2.0;
    let center = map.to_world(position);
    let scale = map.view.zoom * LOUPE_ZOOM_SCALE as f64;
    let origin = center - Vec2::new(f64::from(RADIUS) / scale, f64::from(RADIUS) / scale);
    let artwork = editor.scene.as_deref().and_then(|tree| {
        vector::render(
            tree,
            DIAMETER as u32,
            DIAMETER as u32,
            scale as f32,
            (-origin.x * scale) as f32,
            (-origin.y * scale) as f32,
        )
    });
    let mut pixels = Vec::with_capacity(DIAMETER * DIAMETER);
    for y in 0..DIAMETER {
        for x in 0..DIAMETER {
            let dx = x as f32 + 0.5 - RADIUS;
            let dy = y as f32 + 0.5 - RADIUS;
            if dx.hypot(dy) > RADIUS {
                pixels.push(Color32::TRANSPARENT);
                continue;
            }
            let point = center + Vec2::new(f64::from(dx), f64::from(dy)) / scale;
            let background = checker.color(point, 1.0 / scale);
            let color = match &editor.document {
                Document::Vector(_) => artwork
                    .as_ref()
                    .and_then(|pixmap| pixmap.pixel(x as u32, y as u32))
                    .map(|color| {
                        Color32::from_rgba_premultiplied(
                            color.red(),
                            color.green(),
                            color.blue(),
                            color.alpha(),
                        )
                    }),
                Document::Bitmap(bitmap) => bitmap.pixel(point),
            };
            pixels.push(color.map_or(background, |color| color_over(color, background)));
        }
    }
    let center_color = match &editor.document {
        Document::Vector(_) => artwork
            .as_ref()
            .and_then(|pixmap| pixmap.pixel((DIAMETER / 2) as u32, (DIAMETER / 2) as u32))
            .map(|color| {
                let c = color.demultiply();
                Color32::from_rgba_unmultiplied(c.red(), c.green(), c.blue(), c.alpha())
            })
            .unwrap_or_default(),
        Document::Bitmap(bitmap) => bitmap.pixel(center).unwrap_or_default(),
    };
    paint_loupe_circle(ui, position, pixels, DIAMETER, center_color, checker.dark);
}

fn stage_loupe(ui: &Ui, dark: bool, position: Pos2, patch: &StageColorPatch) {
    const DIAMETER: usize = LOUPE_ZOOM_SCALE * LOUPE_RADIUS * 2;
    const RADIUS: f32 = DIAMETER as f32 / 2.0;
    let pw = patch.width as usize;
    let ph = patch.height as usize;
    if pw == 0 || ph == 0 || patch.pixels.len() < pw * ph * 4 {
        return;
    }
    let mut pixels = Vec::with_capacity(DIAMETER * DIAMETER);
    for y in 0..DIAMETER {
        for x in 0..DIAMETER {
            let dx = x as f32 + 0.5 - RADIUS;
            let dy = y as f32 + 0.5 - RADIUS;
            if dx.hypot(dy) > RADIUS {
                pixels.push(Color32::TRANSPARENT);
                continue;
            }
            let sx = ((x as f32 / DIAMETER as f32) * pw as f32)
                .floor()
                .clamp(0.0, (pw - 1) as f32) as usize;
            let sy = ((y as f32 / DIAMETER as f32) * ph as f32)
                .floor()
                .clamp(0.0, (ph - 1) as f32) as usize;
            let i = (sy * pw + sx) * 4;
            let c = Color32::from_rgba_unmultiplied(
                patch.pixels[i],
                patch.pixels[i + 1],
                patch.pixels[i + 2],
                patch.pixels[i + 3],
            );
            pixels.push(color_over(c, Color32::WHITE));
        }
    }
    let center =
        Color32::from_rgba_unmultiplied(patch.rgba[0], patch.rgba[1], patch.rgba[2], patch.rgba[3]);
    paint_loupe_circle(ui, position, pixels, DIAMETER, center, dark);
}

fn paint_loupe_circle(
    ui: &Ui,
    position: Pos2,
    pixels: Vec<Color32>,
    diameter: usize,
    color: Color32,
    dark: bool,
) {
    let radius = diameter as f32 / 2.0;
    let id = egui::Id::unique("paint-eyedropper-loupe-texture");
    let image = ColorImage::new([diameter, diameter], pixels);
    let old = ui.ctx().data(|data| data.get_temp::<TextureHandle>(id));
    let texture = if let Some(mut texture) = old {
        texture.set(image, TextureOptions::NEAREST);
        texture
    } else {
        let texture = ui
            .ctx()
            .load_texture("Costume eyedropper", image, TextureOptions::NEAREST);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    };
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Foreground, id));
    let rect = egui::Rect::from_center_size(position, ScreenVec::splat(diameter as f32));
    painter.image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    // scratch-paint components/loupe/loupe.jsx:22-24,49-63, components/loupe/loupe.css:6,10
    let ring_visible = LOUPE_RING_WIDTH / 2.0;
    painter.circle_stroke(
        position,
        radius - ring_visible / 2.0,
        Stroke::new(ring_visible, color),
    );
    let border = Color32::from_gray(if dark { 0x88 } else { 0x22 });
    painter.circle_stroke(position, radius, Stroke::new(1.0, border));
    let center_border = if dark {
        Color32::from_gray(0x88)
    } else {
        Color32::BLACK
    };
    painter.rect(
        egui::Rect::from_center_size(position, ScreenVec::splat(LOUPE_BOX_SIZE)),
        0.0,
        color,
        Stroke::new(1.0, center_border),
        StrokeKind::Middle,
    );
}

fn color_over(foreground: Color32, background: Color32) -> Color32 {
    let alpha = u16::from(255 - foreground.a());
    let blend =
        |front: u8, back: u8| front.saturating_add(((u16::from(back) * alpha + 127) / 255) as u8);
    Color32::from_rgb(
        blend(foreground.r(), background.r()),
        blend(foreground.g(), background.g()),
        blend(foreground.b(), background.b()),
    )
}

pub(crate) struct DragTexture {
    handle: TextureHandle,
    origin: Point,
    scale: f64,
    visible: Rect,
}

// 背面、選択部分、前面を元の順で合成する。移動中に画面へ入る部分もあるので、
// 選択部分だけは表示範囲で切り取らない。
fn paint_drag_layers(drag: &mut DragScene, ui: &Ui, painter: &egui::Painter, map: Mapping) -> bool {
    if !drag.supports_partial || drag.layers.len() > 3 {
        return false;
    }
    let dpr = ui.ctx().pixels_per_point();
    let scale = map.view.zoom * f64::from(dpr);
    let visible = map.visible();
    let max_side = ui.input(|input| input.max_texture_side) as f64;
    let mut draws = Vec::with_capacity(drag.layers.len());
    for (layer, slot) in drag.layers.iter().zip(&mut drag.textures) {
        let (tree, delta, moving) = match layer {
            DragLayer::Static(tree) => (tree, Vec2::ZERO, false),
            DragLayer::Active { tree, delta } => (tree, *delta, true),
        };
        if slot
            .as_ref()
            .is_none_or(|tex| tex.scale != scale || tex.visible != visible)
        {
            let Some(bounds) = vector::artwork_bounds(tree) else {
                continue;
            };
            let bounds = if moving {
                bounds
            } else {
                bounds.intersect(visible)
            };
            if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
                continue;
            }
            let rect = map.rect(bounds);
            let min = (rect.min * dpr).floor() - vec2(2.0, 2.0);
            let max = (rect.max * dpr).ceil() + vec2(2.0, 2.0);
            let size = max - min;
            // 巨大な絵では従来の表示範囲だけの描画に戻す。
            if f64::from(size.max_elem()) > max_side || size.x * size.y > 4_194_304.0 {
                return false;
            }
            let origin = map.to_world(min / dpr);
            let Some(pixels) = vector::render(
                tree,
                size.x as u32,
                size.y as u32,
                scale as f32,
                (-origin.x * scale) as f32,
                (-origin.y * scale) as f32,
            ) else {
                return false;
            };
            let image = ColorImage::from_rgba_premultiplied(
                [pixels.width() as usize, pixels.height() as usize],
                pixels.data(),
            );
            *slot = Some(DragTexture {
                handle: ui
                    .ctx()
                    .load_texture("paint-drag", image, TextureOptions::LINEAR),
                origin,
                scale,
                visible,
            });
        }
        if let Some(tex) = slot {
            let dest = egui::Rect::from_min_size(
                map.to_screen(tex.origin + delta),
                tex.handle.size_vec2() / dpr,
            );
            draws.push((tex.handle.id(), dest));
        }
    }
    for (id, dest) in draws {
        painter.image(
            id,
            dest,
            egui::Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    true
}

fn image(editor: &mut Editor, ui: &Ui, painter: &egui::Painter, map: Mapping) {
    let dpr = ui.ctx().pixels_per_point();
    match &editor.document {
        Document::Bitmap(bitmap) => {
            let pixels = bitmap.pixels();
            let w = pixels.width() as usize;
            let h = pixels.height() as usize;
            let needs_upload = editor.texture.as_ref().is_none_or(|tex| {
                !tex.is_bitmap || tex.pixel_size != [w, h] || tex.generation != editor.generation
            });
            if needs_upload {
                let dirty = editor.bitmap_dirty.take();
                let options = TextureOptions::NEAREST;
                if let Some(tex) = &mut editor.texture
                    && tex.is_bitmap
                    && tex.pixel_size == [w, h]
                {
                    if let Some(damage) = dirty
                        && damage.from_generation == tex.generation
                    {
                        let rect = damage.bounds;
                        let x0 = (rect.x0.floor() as isize).clamp(0, w as isize) as usize;
                        let y0 = (rect.y0.floor() as isize).clamp(0, h as isize) as usize;
                        let x1 = (rect.x1.ceil() as isize).clamp(x0 as isize, w as isize) as usize;
                        let y1 = (rect.y1.ceil() as isize).clamp(y0 as isize, h as isize) as usize;
                        if x1 > x0 && y1 > y0 {
                            let sw = x1 - x0;
                            let sh = y1 - y0;
                            let raw = pixels.as_raw();
                            let mut sub = Vec::with_capacity(sw * sh);
                            for row in y0..y1 {
                                let start = (row * w + x0) * 4;
                                sub.extend(raw[start..start + sw * 4].chunks_exact(4).map(
                                    |rgba| {
                                        Color32::from_rgba_unmultiplied(
                                            rgba[0], rgba[1], rgba[2], rgba[3],
                                        )
                                    },
                                ));
                            }
                            let sub_img = ColorImage::new([sw, sh], sub);
                            tex.handle.set_partial([x0, y0], sub_img, options);
                        }
                    } else {
                        let full = ColorImage::from_rgba_unmultiplied([w, h], pixels.as_raw());
                        tex.handle.set_partial([0, 0], full, options);
                    }
                    tex.generation = editor.generation;
                } else {
                    let full = ColorImage::from_rgba_unmultiplied([w, h], pixels.as_raw());
                    let handle = ui
                        .ctx()
                        .load_texture("Scratch paint artwork", full, options);
                    editor.texture = Some(CanvasTexture {
                        handle,
                        generation: editor.generation,
                        is_bitmap: true,
                        pixel_size: [w, h],
                        used_pixel_size: [w, h],
                        vector_cache: None,
                    });
                }
            } else {
                editor.bitmap_dirty = None;
            }
            if let Some(tex) = &editor.texture {
                let rect = map.rect(editor.board);
                painter.with_clip_rect(rect).image(
                    tex.handle.id(),
                    rect,
                    egui::Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }
        Document::Vector(vector) => {
            if vector.items.is_empty() && editor.shape_preview.is_none() {
                editor.texture = None;
                editor.vector_damage = None;
                return;
            }
            if editor.shape_preview.is_none()
                && let Some(drag) = &mut editor.drag_scene
                && paint_drag_layers(
                    drag,
                    ui,
                    &painter.with_clip_rect(map.rect(workspace(editor.board))),
                    map,
                )
            {
                return;
            }
            let visible = map.visible();
            #[cfg(target_arch = "wasm32")]
            let has_text = vector.contains_text();
            #[cfg(target_arch = "wasm32")]
            let font_state = if has_text {
                crate::text_raster::font_state_for_canvas(ui.ctx())
            } else {
                (0, 0)
            };
            let cache_matches_view = editor.texture.as_ref().is_some_and(|tex| {
                tex.vector_cache.is_some_and(|cache| {
                    #[cfg(target_arch = "wasm32")]
                    if has_text && cache.font_state != font_state {
                        return false;
                    }
                    cache.zoom == map.view.zoom
                        && cache.dpr == dpr
                        && cache.coverage.contains_rect(visible)
                })
            });
            if cache_matches_view
                && editor.can_patch_vector
                && let Some(tex) = &mut editor.texture
                && let Some(damage) = &editor.vector_damage
                && tex.generation == damage.from_generation
                && tex.vector_cache.is_some_and(|cache| {
                    cache.coverage == cache.world_rect
                        || cache.world_rect.contains_rect(damage.bounds.inflate(
                            2.0 / (cache.zoom * f64::from(cache.dpr)),
                            2.0 / (cache.zoom * f64::from(cache.dpr)),
                        ))
                })
                && let Some(tree) = editor.scene.as_deref()
                && patch_vector_texture(
                    tex,
                    tree,
                    editor.drag_scene.as_ref(),
                    editor.shape_preview.as_deref(),
                    damage.bounds,
                )
            {
                tex.generation = editor.generation;
                editor.vector_damage = None;
            }
            let cache_hit = cache_matches_view
                && editor
                    .texture
                    .as_ref()
                    .is_some_and(|tex| tex.generation == editor.generation);
            if !cache_hit {
                let Some(tree) = editor.scene.as_deref() else {
                    return;
                };
                let scale = map.view.zoom * f64::from(dpr);
                let max_dim = ui.input(|i| i.max_texture_side) as f64;
                let same_scene = editor
                    .texture
                    .as_ref()
                    .is_some_and(|tex| tex.generation == editor.generation);
                let simple_art = editor.scene_bounds.supports_partial
                    && editor
                        .drag_scene
                        .as_ref()
                        .is_none_or(|d| d.supports_partial)
                    && editor
                        .shape_preview
                        .as_deref()
                        .is_none_or(vector::supports_partial_render);
                let changed_zoom = editor
                    .texture
                    .as_ref()
                    .and_then(|tex| tex.vector_cache)
                    .is_some_and(|cache| cache.zoom != map.view.zoom || cache.dpr != dpr);
                // A zoom already requires a fresh raster. Skip the pan margin for this frame
                // when cropping cannot affect isolated effects.
                let overscan = if same_scene && simple_art && changed_zoom {
                    0.0
                } else {
                    OVERSCAN_FRAC
                };
                // Paper CanvasView._setElementSize/update (paper-full.js:13581-13595,13624-13635)
                // draws in device pixels. Trim the pan margin to the texture limit before drawing.
                let raster_axis = |min: f32, max: f32| {
                    let min = (f64::from(min) * f64::from(dpr)).floor();
                    let max = (f64::from(max) * f64::from(dpr)).ceil();
                    let span = (max - min).max(1.0);
                    let margin = (span * overscan)
                        .floor()
                        .min(((max_dim - span).max(0.0) / 2.0).floor());
                    (min - margin, (span + 2.0 * margin).min(max_dim) as u32)
                };
                let (left, px_w) = raster_axis(map.canvas.left(), map.canvas.right());
                let (top, px_h) = raster_axis(map.canvas.top(), map.canvas.bottom());
                let world_origin = map.view.center
                    + Vec2::new(
                        (left - f64::from(map.canvas.center().x) * f64::from(dpr)) / scale,
                        (top - f64::from(map.canvas.center().y) * f64::from(dpr)) / scale,
                    );
                let world_rect = Rect::from_origin_size(
                    world_origin,
                    (f64::from(px_w) / scale, f64::from(px_h) / scale),
                );
                #[cfg(target_arch = "wasm32")]
                let viewport_tree = if editor.drag_scene.is_none() && has_text {
                    vector.viewport_tree(
                        &editor.project_fonts,
                        kurbo::Affine::scale(scale)
                            * kurbo::Affine::translate(-world_origin.to_vec2()),
                        px_w,
                        px_h,
                    )
                } else {
                    None
                };
                #[cfg(target_arch = "wasm32")]
                let tree = viewport_tree.as_ref().unwrap_or(tree);
                let preview = editor.shape_preview.as_deref();
                // Keep the padded edit texture when the scene changes, so a
                // moving object can still patch into the surrounding space.
                let crop = if same_scene && simple_art {
                    editor
                        .vector_artwork_bounds()
                        .and_then(|bounds| artwork_crop(bounds, world_origin, scale, [px_w, px_h]))
                } else {
                    None
                };
                let (pixel_size, offset) = crop.unwrap_or(([px_w, px_h], [0, 0]));
                if let Some(pixmap) = render_vector_artwork(
                    tree,
                    editor.drag_scene.as_ref(),
                    preview,
                    pixel_size,
                    scale,
                    world_origin,
                    offset,
                ) {
                    editor.vector_damage = None;
                    let [w, h] = pixel_size;
                    let [x, y] = offset;
                    let raster_rect = if crop.is_some() {
                        Rect::from_origin_size(
                            world_origin + Vec2::new(x as f64 / scale, y as f64 / scale),
                            (f64::from(w) / scale, f64::from(h) / scale),
                        )
                    } else {
                        world_rect
                    };
                    let used_size = [w as usize, h as usize];
                    let img = ColorImage::from_rgba_premultiplied(used_size, pixmap.data());
                    let options = TextureOptions::LINEAR;
                    let cache = Some(VectorCache {
                        world_rect: raster_rect,
                        coverage: world_rect,
                        zoom: map.view.zoom,
                        dpr,
                        #[cfg(target_arch = "wasm32")]
                        font_state,
                    });
                    if let Some(tex) = &mut editor.texture
                        && !tex.is_bitmap
                        && tex.pixel_size[0] >= used_size[0]
                        && tex.pixel_size[1] >= used_size[1]
                        && tex.pixel_size[0] <= used_size[0] + 256
                        && tex.pixel_size[1] <= used_size[1] + 256
                    {
                        if tex.pixel_size == used_size {
                            tex.handle.set_partial([0, 0], img, options);
                        } else {
                            // Clear 1-px guard strip on right/bottom when reusing a slightly larger texture.
                            let pad_w = (used_size[0] + 1).min(tex.pixel_size[0]);
                            let pad_h = (used_size[1] + 1).min(tex.pixel_size[1]);
                            let mut padded = vec![Color32::TRANSPARENT; pad_w * pad_h];
                            for row in 0..used_size[1] {
                                let src = row * used_size[0];
                                let dst = row * pad_w;
                                padded[dst..dst + used_size[0]]
                                    .copy_from_slice(&img.pixels[src..src + used_size[0]]);
                            }
                            tex.handle.set_partial(
                                [0, 0],
                                ColorImage::new([pad_w, pad_h], padded),
                                options,
                            );
                        }
                        tex.used_pixel_size = used_size;
                        tex.generation = editor.generation;
                        tex.vector_cache = cache;
                    } else {
                        let handle = ui.ctx().load_texture("Scratch paint artwork", img, options);
                        editor.texture = Some(CanvasTexture {
                            handle,
                            generation: editor.generation,
                            is_bitmap: false,
                            pixel_size: used_size,
                            used_pixel_size: used_size,
                            vector_cache: cache,
                        });
                    }
                }
            }
            if let Some(tex) = &editor.texture
                && let Some(cache) = tex.vector_cache
            {
                let raw_origin = map.to_screen(cache.world_rect.origin());
                let snapped = (raw_origin * dpr).round() / dpr;
                let origin = if raw_origin.distance(snapped) * dpr < 1e-3 {
                    snapped
                } else {
                    raw_origin
                };
                let size = vec2(tex.used_pixel_size[0] as f32, tex.used_pixel_size[1] as f32) / dpr;
                let uv_max = pos2(
                    tex.used_pixel_size[0] as f32 / tex.pixel_size[0] as f32,
                    tex.used_pixel_size[1] as f32 / tex.pixel_size[1] as f32,
                );
                painter
                    .with_clip_rect(map.rect(workspace(editor.board)))
                    .image(
                        tex.handle.id(),
                        egui::Rect::from_min_size(origin, size),
                        egui::Rect::from_min_max(Pos2::ZERO, uv_max),
                        Color32::WHITE,
                    );
            }
        }
    }
}

/// Keep the original device-pixel grid while dropping empty texture margins.
fn artwork_crop(
    bounds: Rect,
    origin: Point,
    scale: f64,
    [w, h]: [u32; 2],
) -> Option<([u32; 2], [usize; 2])> {
    // Match patch_vector_texture's antialiasing fringe.
    let x0 = ((bounds.x0 - origin.x) * scale - 2.0)
        .floor()
        .clamp(0.0, f64::from(w));
    let y0 = ((bounds.y0 - origin.y) * scale - 2.0)
        .floor()
        .clamp(0.0, f64::from(h));
    let x1 = ((bounds.x1 - origin.x) * scale + 2.0)
        .ceil()
        .clamp(0.0, f64::from(w));
    let y1 = ((bounds.y1 - origin.y) * scale + 2.0)
        .ceil()
        .clamp(0.0, f64::from(h));
    (x1 > x0 && y1 > y0 && (x0 > 0.0 || y0 > 0.0 || x1 < f64::from(w) || y1 < f64::from(h)))
        .then_some((
            [(x1 - x0) as u32, (y1 - y0) as u32],
            [x0 as usize, y0 as usize],
        ))
}

fn render_vector_artwork(
    tree: &resvg::usvg::Tree,
    drag_scene: Option<&DragScene>,
    preview: Option<&resvg::usvg::Tree>,
    [width, height]: [u32; 2],
    scale: f64,
    origin: Point,
    [x, y]: [usize; 2],
) -> Option<resvg::tiny_skia::Pixmap> {
    // Subtract the crop in device pixels so the patch and the full render use the same grid.
    let tx = (-origin.x * scale) as f32 - x as f32;
    let ty = (-origin.y * scale) as f32 - y as f32;
    let mut pixmap = if let Some(drag) = drag_scene {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
        for layer in &drag.layers {
            match layer {
                DragLayer::Static(layer_tree) => {
                    let transform =
                        resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32)
                            .post_translate(tx, ty);
                    resvg::render(layer_tree, transform, &mut pixmap.as_mut());
                }
                DragLayer::Active {
                    tree: layer_tree,
                    delta,
                } => {
                    let transform =
                        resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32)
                            .post_translate(
                                tx + (delta.x * scale) as f32,
                                ty + (delta.y * scale) as f32,
                            );
                    resvg::render(layer_tree, transform, &mut pixmap.as_mut());
                }
            }
        }
        pixmap
    } else {
        vector::render(tree, width, height, scale as f32, tx, ty)?
    };
    if let Some(preview) = preview {
        let transform = resvg::tiny_skia::Transform::from_scale(scale as f32, scale as f32)
            .post_translate(tx, ty);
        resvg::render(preview, transform, &mut pixmap.as_mut());
    }
    Some(pixmap)
}

fn patch_vector_texture(
    texture: &mut CanvasTexture,
    tree: &resvg::usvg::Tree,
    drag_scene: Option<&DragScene>,
    preview: Option<&resvg::usvg::Tree>,
    bounds: Rect,
) -> bool {
    let Some(cache) = texture.vector_cache else {
        return false;
    };
    let scale = cache.zoom * f64::from(cache.dpr);
    let origin = cache.world_rect.origin();
    let crop = Rect::new(
        (bounds.x0 - origin.x) * scale,
        (bounds.y0 - origin.y) * scale,
        (bounds.x1 - origin.x) * scale,
        (bounds.y1 - origin.y) * scale,
    )
    // Include the antialiasing fringe outside usvg's geometric bounds.
    .inflate(2.0, 2.0);
    let [w, h] = texture.used_pixel_size;
    let x0 = crop.x0.floor().clamp(0.0, w as f64) as usize;
    let y0 = crop.y0.floor().clamp(0.0, h as f64) as usize;
    let x1 = crop.x1.ceil().clamp(0.0, w as f64) as usize;
    let y1 = crop.y1.ceil().clamp(0.0, h as f64) as usize;
    if x0 >= x1 || y0 >= y1 {
        return true;
    }
    let size = [x1 - x0, y1 - y0];
    let Some(pixmap) = render_vector_artwork(
        tree,
        drag_scene,
        preview,
        [size[0] as u32, size[1] as u32],
        scale,
        origin,
        [x0, y0],
    ) else {
        return false;
    };
    let image = ColorImage::from_rgba_premultiplied(size, pixmap.data());
    texture
        .handle
        .set_partial([x0, y0], image, TextureOptions::LINEAR);
    true
}

fn drag_crosshair_alpha(editor: &Editor) -> Option<u8> {
    let gesture = editor.gesture.as_ref()?;
    match gesture.kind {
        GestureKind::Transform {
            handle: Handle::Center,
            ..
        } => Some(CROSSHAIR_FULL_ALPHA),
        GestureKind::Transform {
            handle: Handle::Move,
            ..
        } => {
            let bounds = editor.selection_bounds()?;
            let center = editor.board.center();
            let clamped = Point::new(
                center.x.clamp(bounds.x0, bounds.x1),
                center.y.clamp(bounds.y0, bounds.y1),
            );
            let dist = center.distance(clamped) * editor.view.zoom;
            if dist <= 0.0 {
                Some(CROSSHAIR_FULL_ALPHA)
            } else if dist < CROSSHAIR_FADE_DISTANCE {
                Some(
                    ((1.0 - dist / CROSSHAIR_FADE_DISTANCE) * f64::from(CROSSHAIR_FULL_ALPHA))
                        .round() as u8,
                )
            } else {
                None
            }
        }
        _ => None,
    }
}

fn crosshair_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    // scratch-paint helper/layer.js:8,231-274. Paper draws two sets of round-capped
    // lines and circles, scales their 20-unit bounds to 16 CSS px, and fades the group.
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="-10 -10 20 20">
        <g fill="none" stroke-linecap="round">
            <g stroke="#ffffff" stroke-width="6">
                <path d="M0 -7V7 M-7 0H7"/>
                <circle r="5.5"/>
            </g>
            <g stroke="#000000" stroke-width="2">
                <path d="M0 -7V7 M-7 0H7"/>
                <circle r="5.5"/>
            </g>
        </g>
    </svg>"##;
    let id = egui::Id::unique("paint-crosshair-texture");
    if let Some(handle) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    // Supersample for subpixel placement, as for the selection rotation arrow.
    let image = vector::rasterize_svg(SVG, 128, 128)?;
    let handle = ctx.load_texture("Costume center", image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

fn paint_crosshair(painter: &egui::Painter, handle: &TextureHandle, point: Pos2, alpha: u8) {
    const SIZE: f32 = 16.0;
    painter.image(
        handle.id(),
        egui::Rect::from_center_size(point, ScreenVec::splat(SIZE)),
        egui::Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::from_white_alpha(alpha),
    );
}

fn handles(rect: egui::Rect) -> [(Handle, Pos2); 9] {
    let center = rect.center();
    [
        (Handle::Scale { x: -1, y: -1 }, rect.left_top()),
        (Handle::Scale { x: 0, y: -1 }, pos2(center.x, rect.top())),
        (Handle::Scale { x: 1, y: -1 }, rect.right_top()),
        (Handle::Scale { x: -1, y: 0 }, pos2(rect.left(), center.y)),
        (Handle::Scale { x: 1, y: 0 }, pos2(rect.right(), center.y)),
        (Handle::Scale { x: -1, y: 1 }, rect.left_bottom()),
        (Handle::Scale { x: 0, y: 1 }, pos2(center.x, rect.bottom())),
        (Handle::Scale { x: 1, y: 1 }, rect.right_bottom()),
        (
            Handle::Rotate,
            pos2(center.x, rect.bottom() + ROTATE_HANDLE_OFFSET),
        ),
    ]
}

fn paint_path_outline(
    painter: &egui::Painter,
    map: Mapping,
    path: &kurbo::BezPath,
    transform: kurbo::Affine,
    stroke: Stroke,
) {
    let scale = (map.view.zoom
        * f64::from(painter.ctx().pixels_per_point())
        * transform.determinant().abs().sqrt().max(1e-6))
    .max(1e-3);
    let tolerance = (0.25 / scale).clamp(0.01, 2.0);
    let mut subpath = Vec::new();
    let flush = |pts: &mut Vec<Pos2>, closed: bool| {
        if pts.len() >= 2 {
            let taken = std::mem::take(pts);
            painter.add(if closed {
                egui::Shape::closed_line(taken, stroke)
            } else {
                egui::Shape::line(taken, stroke)
            });
        } else {
            pts.clear();
        }
    };
    kurbo::flatten(path.iter(), tolerance, |element| match element {
        kurbo::PathEl::MoveTo(point) => {
            flush(&mut subpath, false);
            subpath.push(map.to_screen(transform * point));
        }
        kurbo::PathEl::LineTo(point) => {
            subpath.push(map.to_screen(transform * point));
        }
        kurbo::PathEl::ClosePath => {
            flush(&mut subpath, true);
        }
        _ => {}
    });
    flush(&mut subpath, false);
}

fn paint_dashed_rect(
    painter: &egui::Painter,
    rect: egui::Rect,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let step = (dash + gap).max(1.0);
    for edge in 0..4 {
        let a = corners[edge];
        let b = corners[(edge + 1) % 4];
        let delta = b - a;
        let len = delta.length();
        if len <= 0.0 {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let end = (t + dash).min(len);
            painter.line_segment([a + dir * t, a + dir * end], stroke);
            t += step;
        }
    }
}

/// scratch-paint bounding-box-tool.js:270-292: the handle is a 1x20 stem from the bottom-center
/// plus the ARROW_PATH icon, both scaled 1/zoom so they keep this screen size.
fn paint_rotate_handle(painter: &egui::Painter, bounds: egui::Rect) {
    // `new paper.Path.Rectangle(segment.point + offset - (1, 0), segment.point)` scaled by 1/zoom:
    // a 1 CSS px wide, 20 CSS px tall stem from the bottom-center (bounding-box-tool.js:282-286).
    let stem = egui::Rect::from_min_max(
        pos2(bounds.center().x - 0.5, bounds.bottom()),
        pos2(
            bounds.center().x + 0.5,
            bounds.bottom() + ROTATE_HANDLE_OFFSET,
        ),
    );
    paint_crisp_bar(painter, stem, GUIDE);
    let arrow = rotate_arrow_rect(bounds);
    if let Some(texture) = rotate_arrow_texture(painter.ctx()) {
        painter.image(
            texture.id(),
            arrow,
            egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(arrow, 1.0, GUIDE);
    }
}

fn rotate_arrow_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let id = egui::Id::unique("paint-rotate-arrow-texture");
    if let Some(handle) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    let supersample = 8.0;
    let width = (ROTATE_ARROW_SIZE.x * supersample).round() as u32;
    let height = (ROTATE_ARROW_SIZE.y * supersample).round() as u32;
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\"><path d=\"{d}\" fill=\"#009dec\"/></svg>",
        w = ROTATE_ARROW_SIZE.x,
        h = ROTATE_ARROW_SIZE.y,
        d = ROTATE_ARROW_D,
    );
    let image = vector::rasterize_svg(&svg, width, height)?;
    let options = TextureOptions {
        magnification: TextureFilter::Linear,
        minification: TextureFilter::Linear,
        wrap_mode: TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    };
    let handle = ctx.load_texture("Painting rotation arrow", image, options);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

/// scratch-paint brush/eraser cursor previews.
///
/// Vector mode: `styleCursorPreview` (helper/style-path.js:605-616) draws an ellipse of radius
/// `brushSize / 2` (helper/blob-tools/blob.js:179-186) filled with the brush colour; erasers get a
/// white fill and a 1px `cornflowerblue` outline.
/// Bitmap mode: the `getBrushMark` stamp itself (helper/bitmap.js:239-273) placed at the floored
/// cursor position (helper/bit-tools/brush-tool.js:90-93): solid `size x size` squares for sizes
/// 1..=5, a filled ellipse above that, and erasers drawn as a guide-blue frame around white.
fn brush_cursor(editor: &Editor, painter: &egui::Painter, map: Mapping, pointer: Pos2) {
    let (diameter, erase) = match (editor.mode, editor.document.is_bitmap()) {
        (Mode::Brush, false) => (editor.vector_brush, false),
        // scratch-paint helper/bit-tools/line-tool.js:64-75 uses the same brush stamp.
        (Mode::Brush | Mode::Line, true) => (editor.bitmap_brush, false),
        (Mode::Eraser, false) => (editor.vector_eraser, true),
        (Mode::Eraser, true) => (editor.bitmap_eraser, true),
        _ => return,
    };
    if diameter <= 0.0 {
        return;
    }
    let zoom = editor.view.zoom;
    let color = editor.fill.colors[0].unwrap_or(Color32::BLACK);
    let world = map.to_world(pointer);
    if !editor.document.is_bitmap() {
        let radius = (diameter / 2.0 * zoom) as f32;
        if radius <= 0.0 {
            return;
        }
        let screen = map.to_screen(world);
        if erase {
            painter.circle(
                screen,
                radius,
                Color32::WHITE,
                Stroke::new(zoom as f32, CORNFLOWER_BLUE),
            );
        } else {
            painter.circle_filled(screen, radius, color);
        }
        return;
    }
    // Bitmap marks are integer-aligned rasters: `~~event.point` (brush-tool.js:91).
    let center = Point::new(world.x.trunc(), world.y.trunc());
    let size = diameter.trunc().max(1.0); // brush-tool.js:44 `Math.max(1, ~~size)`
    let half = (size / 2.0).ceil(); // bitmap.js:242 `roundedUpRadius`
    let offset = if (size as u32) & 1 == 1 { 1.0 } else { 0.0 }; // bitmap.js:249-250
    if size <= 5.0 {
        // bitmap.js:247-258: squares for pixel artists, one project-pixel frame for erasers.
        let tl = Point::new(center.x - half + offset, center.y - half + offset);
        let rect = egui::Rect::from_min_max(
            map.to_screen(tl),
            map.to_screen(Point::new(tl.x + size, tl.y + size)),
        );
        if erase {
            painter.rect_filled(rect, 0.0, GUIDE);
            if size > 2.0 {
                painter.rect_filled(rect.shrink(zoom as f32), 0.0, Color32::WHITE);
            }
        } else {
            painter.rect_filled(rect, 0.0, color);
        }
    } else {
        // bitmap.js:259-272: filled ellipse, plus a guide-blue 1px outline for erasers.
        let radius = (size / 2.0 * zoom) as f32;
        let screen = map.to_screen(center);
        if erase {
            painter.circle(
                screen,
                radius,
                Color32::WHITE,
                Stroke::new(zoom as f32, GUIDE),
            );
        } else {
            painter.circle_filled(screen, radius, color);
        }
    }
}

/// Fast screen-space round-cap/round-join stroke ribbon drawn as a single `egui::Mesh`.
/// Avoids O(n²) per-frame `linesweeper` unions, CPU rasterization, and GPU texture churn.
fn paint_stroke_blob(
    painter: &egui::Painter,
    map: Mapping,
    points: &[Point],
    width: f64,
    color: Color32,
) {
    let radius = (width * map.view.zoom * 0.5) as f32;
    if radius <= 0.0 || points.is_empty() {
        return;
    }
    if points.len() == 1 {
        painter.circle_filled(map.to_screen(points[0]), radius, color);
        return;
    }
    let segs = ((radius * 0.75).round() as usize).clamp(8, 24);
    let mut ring = [ScreenVec::ZERO; 24];
    let step = std::f32::consts::TAU / segs as f32;
    for (i, slot) in ring.iter_mut().take(segs).enumerate() {
        let angle = i as f32 * step;
        *slot = vec2(angle.cos() * radius, angle.sin() * radius);
    }
    let mut mesh = egui::Mesh::default();
    let add_disc = |mesh: &mut egui::Mesh, center: Pos2| {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(center, color);
        for offset in ring.iter().take(segs) {
            mesh.colored_vertex(center + *offset, color);
        }
        for i in 0..segs as u32 {
            let next = if i + 1 == segs as u32 { 0 } else { i + 1 };
            mesh.add_triangle(base, base + 1 + i, base + 1 + next);
        }
    };
    let mut prev = map.to_screen(points[0]);
    let mut prev_dir: Option<ScreenVec> = None;
    add_disc(&mut mesh, prev);
    for &world_pt in &points[1..] {
        let next = map.to_screen(world_pt);
        let delta = next - prev;
        let len = delta.length();
        if len <= 1e-4 {
            continue;
        }
        let dir = delta / len;
        let normal = vec2(-dir.y, dir.x) * radius;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(prev + normal, color);
        mesh.colored_vertex(prev - normal, color);
        mesh.colored_vertex(next - normal, color);
        mesh.colored_vertex(next + normal, color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
        if prev_dir.is_some_and(|pd| pd.dot(dir) < 0.985) {
            add_disc(&mut mesh, prev);
        }
        prev = next;
        prev_dir = Some(dir);
    }
    add_disc(&mut mesh, prev);
    if !mesh.vertices.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn guides(editor: &Editor, painter: &egui::Painter, map: Mapping, pointer: Option<Pos2>) {
    let stroke = Stroke::new(GUIDE_STROKE_WIDTH, GUIDE);
    if let Some(gesture) = &editor.gesture {
        if let GestureKind::Marquee { end, .. } = gesture.kind {
            // scratch-paint helper/guides.js:6,9,58-63 (GUIDE_GREY = '#aaaaaa', dashArray = [3, 3])
            paint_dashed_rect(
                painter,
                map.rect(Rect::from_points(gesture.start, end)),
                Stroke::new(GUIDE_STROKE_WIDTH, GUIDE_GREY),
                3.0,
                3.0,
            );
        }
        // Live Vector Brush & Eraser overlays (zero resvg rebuild / zero texture alloc per mousemove!).
        if !editor.document.is_bitmap()
            && let GestureKind::Paint {
                ref points,
                current,
                ..
            } = gesture.kind
        {
            if editor.mode == Mode::Brush
                && let Some(color) = editor.fill.colors[0]
            {
                paint_stroke_blob(painter, map, points, editor.vector_brush, color);
            } else if editor.mode == Mode::Eraser {
                // scratch-paint helper/style-path.js:595-597 fills one opaque white blob.
                paint_stroke_blob(painter, map, points, editor.vector_eraser, Color32::WHITE);
                // scratch-paint helper/blob-tools/blob.js:123-124 keeps the cursor above the blob.
                brush_cursor(editor, painter, map, map.to_screen(current));
            } else if editor.mode == Mode::Line
                && let Document::Vector(vector) = &editor.document
                && let Some(snap) = {
                    let tolerance = LINE_SNAP_TOLERANCE / editor.view.zoom;
                    editor
                        .line_preview_endpoints
                        .into_iter()
                        .flatten()
                        .find(|point| point.distance(current) < tolerance)
                        .or_else(|| {
                            vector
                                .snap_endpoint(current, tolerance, None)
                                .map(|hit| hit.point)
                        })
                }
            {
                // scratch-paint helper/guides.js:112-115 (radius 4, strokeWidth 1, fill rgba(255,255,255,0.5))
                painter.circle(
                    map.to_screen(snap),
                    SCALE_HANDLE_RADIUS,
                    Color32::from_white_alpha(128),
                    stroke,
                );
            }
        }
    }

    // Paint-snap guides (`paint-snap` addon)
    if !editor.snap_guides.is_empty() {
        // Every guide path uses `strokeWidth: 1 / paper.view.zoom`, i.e. a constant 1 screen px
        // (addons/paint-snap/updateSelectTool.js:27-29, updateScaleTool.js:26-28).
        let guide_stroke = GUIDE_STROKE_WIDTH * editor.view.zoom as f32;
        for guide in &editor.snap_guides {
            match *guide {
                SnapGuide::Line {
                    x0,
                    y0,
                    x1,
                    y1,
                    color,
                } => {
                    painter.line_segment(
                        [
                            map.to_screen(Point::new(x0, y0)),
                            map.to_screen(Point::new(x1, y1)),
                        ],
                        Stroke::new(guide_stroke, color),
                    );
                }
                SnapGuide::Point { x, y, color } => {
                    let p = map.to_screen(Point::new(x, y));
                    // paint-snap/updateSelectTool.js:51-70: `fillColor: "black"; opacity: 0.12`
                    // shadow at 5.5/zoom, then the `radius: 4 / zoom` guide point in the guide
                    // colour, both scaled by the canvas zoom like the reference paper paths.
                    let zoom = editor.view.zoom as f32;
                    painter.circle_filled(
                        p,
                        SCALE_HANDLE_SHADOW_RADIUS * zoom,
                        Color32::from_black_alpha(rw_addons::paint::SNAP_GUIDE_SHADOW_ALPHA),
                    );
                    painter.circle_filled(p, SCALE_HANDLE_RADIUS * zoom, color);
                }
            }
        }
    }

    if editor.gesture.is_none()
        && editor.eyedropper.is_none()
        && editor.text.is_none()
        && let Some(pointer) = pointer
    {
        let world = map.to_world(pointer);
        if matches!(editor.mode, Mode::Select | Mode::Reshape | Mode::Fill)
            && let Document::Vector(vector) = &editor.document
        {
            if editor.mode == Mode::Reshape {
                let tolerance = f64::from(RESHAPE_TOLERANCE) / editor.view.zoom;
                let selected_curve_hit = reshape_paths(editor, vector).iter().any(|leaf| {
                    vector
                        .anchors_at_ref(leaf)
                        .is_some_and(|(path, transform)| {
                            geometry::hits_curve(path, transform, world, tolerance, 0.0)
                        })
                });
                if !selected_curve_hit
                    && let Some(tree) = editor.scene.as_deref()
                    && let Some(leaf) = vector.hit_leaf_with_bounds(
                        tree,
                        Some(&editor.scene_bounds.visual),
                        world,
                        tolerance,
                    )
                    && editor.reshape_target.as_ref() != Some(&leaf)
                {
                    if let Some((path, transform)) = vector.anchors_at_ref(&leaf) {
                        // scratch-paint helper/guides.js:9,18 (setDefaultGuideStyle: strokeWidth 1)
                        paint_path_outline(painter, map, path, transform, stroke);
                    } else if let Some((path, transform)) = vector.leaf_bounds_outline(tree, &leaf)
                    {
                        paint_path_outline(painter, map, &path, transform, stroke);
                    }
                }
            } else if let Some(item) = editor.hit(world)
                && !editor.selection.items().contains(&item)
            {
                if let Some((path, transform)) = vector.anchors_ref(item) {
                    paint_path_outline(painter, map, path, transform, stroke);
                } else if let Some(bounds) = editor
                    .scene
                    .as_deref()
                    .and_then(|tree| vector.item_bounds_indexed(tree, &editor.scene_bounds, item))
                {
                    paint_crisp_rect(painter, map.rect(bounds), GUIDE);
                }
            }
        }
        brush_cursor(editor, painter, map, pointer);
        if editor.mode == Mode::Line
            && let Document::Vector(vector) = &editor.document
            && let Some(snap) =
                vector.snap_endpoint(world, LINE_SNAP_TOLERANCE / editor.view.zoom, None)
        {
            // scratch-paint helper/guides.js:112-115 (radius 4, strokeWidth 1, fill rgba(255,255,255,0.5))
            painter.circle(
                map.to_screen(snap.point),
                SCALE_HANDLE_RADIUS,
                Color32::from_white_alpha(128),
                stroke,
            );
        }
    }

    if editor.text.is_some() {
        if let Some(bounds) = editor.selection_bounds() {
            // scratch-paint helper/tools/text-tool.js:41-43,322-323 (TEXT_PADDING = 8, dashArray = [4, 4])
            // + helper/guides.js:9 (strokeWidth = 1)
            let rect = map.rect(bounds).expand(8.0);
            paint_dashed_rect(painter, rect, stroke, 4.0, 4.0);
        }
        return;
    }

    if editor.mode == Mode::Reshape {
        // scratch-paint helper/selection-tools/reshape-tool.js:48,92 sets handleSize to 8.
        // Its @turbowarp/paper dependency (package.json:27), paper-core.js:4775-4777,
        // 9287-9327 and 9445-9450 draws a 2.5px selection stroke and half-size handles.
        const HALF_HANDLE: f32 = (5.25 * 2.0 - 2.5) / 2.0;
        let stroke = Stroke::new(2.5, GUIDE);
        if let Document::Vector(vector) = &editor.document {
            let mut selected_by_path: std::collections::HashMap<
                &vector::NodePath,
                std::collections::BTreeSet<usize>,
            > = std::collections::HashMap::new();
            for anchor in &editor.anchors {
                selected_by_path
                    .entry(&anchor.path)
                    .or_default()
                    .insert(anchor.index);
            }
            for path_id in reshape_paths(editor, vector) {
                let Some((path, transform)) = vector.anchors_at_ref(&path_id) else {
                    continue;
                };
                paint_path_outline(painter, map, path, transform, stroke);
                let anchors = geometry::unique_anchors(path);
                let selected_set = selected_by_path.get(&path_id);
                let fully_selected = selected_set
                    .is_some_and(|set| anchors.iter().all(|(index, _)| set.contains(index)));
                if !fully_selected && let Some(set) = selected_set {
                    for &anchor_index in set {
                        if let Some(point) = path
                            .elements()
                            .get(anchor_index)
                            .copied()
                            .and_then(geometry::endpoint)
                        {
                            for control in geometry::control_handles(path, anchor_index)
                                .into_iter()
                                .flatten()
                            {
                                let control = map.to_screen(transform * control.point);
                                painter.line_segment(
                                    [map.to_screen(transform * point), control],
                                    stroke,
                                );
                                painter.add(egui::Shape::closed_line(
                                    vec![
                                        control + vec2(0.0, -HALF_HANDLE),
                                        control + vec2(HALF_HANDLE, 0.0),
                                        control + vec2(0.0, HALF_HANDLE),
                                        control + vec2(-HALF_HANDLE, 0.0),
                                    ],
                                    stroke,
                                ));
                            }
                        }
                    }
                }
                for (anchor_idx, point) in anchors {
                    let selected = selected_set.is_some_and(|set| set.contains(&anchor_idx));
                    let color = if selected {
                        GUIDE
                    } else {
                        Color32::from_white_alpha(128)
                    };
                    painter.circle(map.to_screen(transform * point), HALF_HANDLE, color, stroke);
                }
            }
        }
    } else if matches!(
        editor.mode,
        Mode::Select | Mode::Rectangle | Mode::Oval | Mode::Text
    ) && let Some(bounds) = editor.selection_bounds()
    {
        // scratch-paint bounding-box-tool.js:127-140: while moving or scaling, the bounds path and
        // its center anchor stay but the scale/rotation handles are removed; while rotating the
        // whole bounds path is removed.
        let transform = editor.gesture.as_ref().and_then(|gesture| {
            if let GestureKind::Transform { handle, .. } = &gesture.kind {
                Some(*handle)
            } else {
                None
            }
        });
        let rotating = matches!(transform, Some(Handle::Rotate));
        if !rotating {
            let rect = map.rect(bounds);
            // helper/guides.js:9 (strokeWidth = 1 / paper.view.zoom) -> a constant 1 CSS px outline.
            paint_crisp_rect(painter, rect, GUIDE);
            let anchor = rect.center();
            // scratch-paint helper/selection-tools/bounding-box-tool.js:13,216-227 (12x2 and 2x12, radius 1)
            for size in [
                vec2(SELECTION_ANCHOR_SIZE, 2.0),
                vec2(2.0, SELECTION_ANCHOR_SIZE),
            ] {
                paint_crisp_bar(painter, egui::Rect::from_center_size(anchor, size), GUIDE);
            }
            if transform.is_none() {
                for (handle, point) in handles(rect) {
                    if matches!(handle, Handle::Rotate) {
                        paint_rotate_handle(painter, rect);
                    } else {
                        painter.circle_filled(
                            point,
                            SCALE_HANDLE_SHADOW_RADIUS,
                            Color32::from_black_alpha(SCALE_HANDLE_SHADOW_ALPHA),
                        );
                        painter.circle_filled(point, SCALE_HANDLE_RADIUS, GUIDE);
                    }
                }
            }
        }
        // Paper.js additionally strokes every selected leaf's own segments
        // (src/item/Item.js:4795-4825 `_drawSelection` -> `Path#_drawSelected`,
        // src/path/PathItem.js:964-969, with `ctx.lineWidth = 2.5` set at src/item/Item.js:4778
        // in @turbowarp/paper 0.13.0). `paper.settings.handleSize` is 0 in the paint editor
        // (containers/paper-canvas.jsx:63-64), so only the contour shows. This is driven by
        // `item.selected`, so it appears in every tool that can have a selection - including while
        // a transform gesture runs (paper only removes the *bounds path* while rotating,
        // bounding-box-tool.js:103-108).
        if matches!(
            editor.mode,
            Mode::Select | Mode::Rectangle | Mode::Oval | Mode::Text
        ) && let Document::Vector(vector) = &editor.document
        {
            // @turbowarp/paper 0.13.0 src/item/Item.js:4778 (`ctx.lineWidth=2.5`, in CSS px: the
            // canvas context is permanently scaled by `pixelRatio` in `_setElementSize`).
            let contour = Stroke::new(2.5, GUIDE);
            let selected = editor.selection.items();
            for (path, path_transform) in vector.selection_contours(selected) {
                paint_path_outline(painter, map, &path, path_transform, contour);
            }
            // `<text>`/`<image>` are bounds items with no `_drawSelected`, so Paper falls back to
            // `_selectBounds` (src/item/Item.js:4774-4776, `_selectBounds: true`).
            for index in vector.bounds_only_selection(selected) {
                if let Some(bounds) = editor
                    .scene
                    .as_deref()
                    .and_then(|tree| vector.item_bounds(tree, index))
                {
                    paint_thick_rect(painter, map.rect(bounds), 2.5, GUIDE);
                }
            }
        }
    }
}

/// Snap a rect to the device pixel grid, keeping its size in whole device pixels.
fn snap_rect_to_device_grid(ctx: &egui::Context, rect: egui::Rect) -> egui::Rect {
    let ppp = ctx.pixels_per_point().max(1.0);
    let snap = |value: f32| (value * ppp).round() / ppp;
    let min = pos2(snap(rect.min.x), snap(rect.min.y));
    let width = ((snap(rect.max.x) - min.x) * ppp).round().max(1.0) / ppp;
    let height = ((snap(rect.max.y) - min.y) * ppp).round().max(1.0) / ppp;
    egui::Rect::from_min_size(min, vec2(width, height))
}

/// Stroke a rect outline with four 1-CSS-px lines snapped to the device grid.
///
/// scratch-paint draws every guide with `strokeWidth = 1 / paper.view.zoom` (helper/guides.js:9), so
/// the line is exactly 1 CSS px on screen at any zoom. Paper rasterises that on the canvas device
/// grid; drawing it through egui's antialiasing instead smears a fractional edge across two rows and
/// reads as a 2px box. Snapping each edge to the device grid keeps it 1 CSS px at every zoom and DPR.
fn paint_crisp_rect(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let rect = snap_rect_to_device_grid(painter.ctx(), rect);
    let line = 1.0_f32;
    for edge in [
        // top, bottom, left, right
        egui::Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + line)),
        egui::Rect::from_min_max(pos2(rect.left(), rect.bottom() - line), rect.right_bottom()),
        egui::Rect::from_min_max(rect.left_top(), pos2(rect.left() + line, rect.bottom())),
        egui::Rect::from_min_max(pos2(rect.right() - line, rect.top()), rect.right_bottom()),
    ] {
        if edge.width() > 0.0 && edge.height() > 0.0 {
            painter.rect_filled(edge, 0.0, color);
        }
    }
}

/// Fill an axis-aligned guide bar snapped to the device grid (the 12x2 / 2x12 selection anchor and
/// the rotation stem are solid fills, so only their edges need snapping).
fn paint_crisp_bar(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    painter.rect_filled(snap_rect_to_device_grid(painter.ctx(), rect), 0.0, color);
}

/// Stroke a rect outline at an arbitrary CSS-px width, snapped to the device grid.
///
/// Paper draws a selected item's bounds box at `ctx.lineWidth = 2.5`
/// (@turbowarp/paper 0.13.0 src/item/Item.js:4778), unlike the 1px guide paths. Painting four
/// solid edge bars instead of a stroked rect avoids egui's antialiasing turning a fractional
/// width into a blurred edge.
fn paint_thick_rect(painter: &egui::Painter, rect: egui::Rect, width: f32, color: Color32) {
    let rect = snap_rect_to_device_grid(painter.ctx(), rect);
    for edge in [
        egui::Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + width)),
        egui::Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - width),
            rect.right_bottom(),
        ),
        egui::Rect::from_min_max(rect.left_top(), pos2(rect.left() + width, rect.bottom())),
        egui::Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.right_bottom()),
    ] {
        if edge.width() > 0.0 && edge.height() > 0.0 {
            painter.rect_filled(edge, 0.0, color);
        }
    }
}

fn text(editor: &mut Editor, ui: &mut Ui, map: Mapping) {
    let Some(entry) = &mut editor.text else {
        return;
    };
    let edit_layout = match (&editor.document, editor.scene.as_deref(), entry.item) {
        (Document::Vector(vector), Some(scene), Some(index)) => vector
            .items
            .get(index)
            .and_then(|item| item.text_edit_layout(scene, index)),
        _ => None,
    };
    // scratch-paint helper/tools/text-tool.js:176-185,253-260 and PointText measured bounds.
    let (origin, leading) = edit_layout.unwrap_or_else(|| {
        let leading = f64::from(entry.size) * text_raster::TOOL_LEADING_RATIO;
        (
            entry.point - Vec2::new(0.0, text_raster::baseline_offset(leading)),
            leading,
        )
    });
    let pos = map.to_screen(origin);
    let rect = egui::Rect::from_min_max(pos, map.canvas.right_bottom());
    if !rect.is_positive() {
        editor.commit_text();
        return;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(map.canvas);
    child.spacing_mut().item_spacing = ScreenVec::ZERO;
    use rw_theme::text::{CostumeFont, Font, TextStyle};
    let font = CostumeFont::ALL
        .into_iter()
        .find(|font| font.name() == editor.font)
        .unwrap_or(CostumeFont::SansSerif);
    let style = TextStyle::new(Font::Costume(font), entry.size * editor.view.zoom as f32);
    let color = Color32::TRANSPARENT;
    let mut layout = |ui: &Ui, buffer: &dyn egui::TextBuffer, _: f32| {
        let mut job = egui::text::LayoutJob::simple(
            buffer.as_str().to_owned(),
            style.egui_id(),
            color,
            f32::INFINITY,
        );
        job.sections[0].format.line_height = Some((leading * map.view.zoom) as f32);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let response = child.add(
        egui::TextEdit::multiline(&mut entry.text)
            .layouter(&mut layout)
            .id(ui.scope_id().with("paint-text"))
            .desired_width(rect.width().min(320.0))
            .desired_rows(1)
            .margin(egui::Margin::ZERO)
            .font(style.egui_id())
            .text_color(color)
            .frame(egui::Frame::NONE),
    );
    let mut opening = false;
    if entry.focus {
        opening = true;
        response.request_focus();
        let still_clicking =
            ui.input(|input| input.pointer.primary_down() || input.pointer.primary_released());
        if response.has_focus() && !still_clicking {
            entry.focus = false;
        }
    }
    if response.changed() {
        editor.update_text(ui.input(|input| input.time));
        ui.ctx().request_repaint();
    }
    // Keep TextEdit alive while interacting with the Font dropdown or previewing fonts.
    let in_font_dropdown = editor.font_dropdown_active
        || editor.font_preview.is_some()
        || ui.input(|input| {
            input
                .pointer
                .interact_pos()
                .is_some_and(|p| editor.font_dropdown_rect.is_some_and(|r| r.contains(p)))
        });
    if child.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        response.surrender_focus();
        editor.cancel();
    } else if !opening
        && !in_font_dropdown
        && (response.lost_focus()
            || child.input(|input| input.modifiers.command && input.key_pressed(egui::Key::Enter)))
    {
        response.surrender_focus();
        editor.commit_text();
    }
}
