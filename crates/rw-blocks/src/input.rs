use super::*;
use egui::Response;

/// `Blockly.DRAG_RADIUS` (scratch-blocks/core/constants.js:33): the pointer must travel this many
/// **CSS pixels** — never workspace units — before a workspace block starts following it.
/// `Blockly.Gesture.updateDragDelta_` compares `Coordinate.magnitude(currentXY - mouseDownXY_)`
/// (`core/gesture.js:296-321`), and both operands are `e.clientX/clientY` window pixels, so the
/// threshold is independent of `workspace.scale`.
pub(super) const DRAG_RADIUS: f32 = 3.0;

/// `Blockly.FLYOUT_DRAG_RADIUS` (scratch-blocks/core/constants.js:40): the same test for a drag
/// that starts inside the flyout, again in CSS pixels (`core/gesture.js:312-313`).
pub(super) const FLYOUT_DRAG_RADIUS: f32 = 10.0;

/// `Blockly.VerticalFlyout.prototype.isDragTowardWorkspace`: a drag is toward the workspace
/// inside ±`dragAngleRange_` (70°) of the edge's orthogonal
/// (`core/flyout_vertical.js:699-717`, `core/flyout_base.js:259`). The flyout is on the right
/// in RTL (`core/flyout_vertical.js:711-717`).
fn flyout_drag_toward_workspace(delta: egui::Vec2) -> bool {
    const RANGE: f32 = 70.0; // scratch-blocks/core/flyout_base.js:259
    let direction = delta.y.atan2(delta.x).to_degrees();
    if rw_i18n::is_rtl() {
        direction < -180.0 + RANGE || direction > 180.0 - RANGE
    } else {
        direction > -RANGE && direction < RANGE
    }
}

// scratch-blocks/core/workspace_svg.js の onMouseWheel_ と同じ単位で受け取る。
fn wheel_input(input: &egui::InputState, step: f32) -> (Vec2, f32, bool) {
    let mut scroll = Vec2::ZERO;
    let mut zoom = 1.0;
    let mut wheel = false;
    for event in &input.events {
        match event {
            egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } => {
                wheel = true;
                let delta = *delta
                    * if *unit == egui::MouseWheelUnit::Line {
                        15.0
                    } else {
                        1.0
                    };
                if modifiers.ctrl || modifiers.command {
                    zoom *= step.powf(delta.y / 50.0);
                } else if modifiers.shift && delta.x == 0.0 {
                    scroll.x += delta.y;
                } else {
                    scroll += delta;
                }
            }
            egui::Event::Zoom(factor) => {
                // eframe の Web 版はトラックパッドのピンチを exp(deltaY / 100) に変換する。
                #[cfg(target_arch = "wasm32")]
                {
                    zoom *= step.powf(2.0 * factor.ln());
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    zoom *= *factor;
                }
            }
            _ => {}
        }
    }
    if let Some(touch) = input.multi_touch() {
        zoom = touch.zoom_delta;
    }
    (scroll, zoom, wheel)
}

impl Editor {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn input(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        workspace: Rect,
        flyout: Rect,
        categories: Rect,
        state: &mut AppState,
        rt: &mut dyn Runtime,
        palette: Palette,
    ) {
        let (
            pointer,
            press_origin,
            pressed,
            released,
            down,
            middle_pressed,
            middle_released,
            middle_down,
            (wheel, zoom, wheel_event),
            modifiers,
            escape,
        ) = ui.input(|input| {
            (
                input.pointer.interact_pos(),
                input.pointer.press_origin(),
                input.pointer.button_pressed(PointerButton::Primary),
                input.pointer.button_released(PointerButton::Primary),
                input.pointer.button_down(PointerButton::Primary),
                input.pointer.button_pressed(PointerButton::Middle),
                input.pointer.button_released(PointerButton::Middle),
                input.pointer.button_down(PointerButton::Middle),
                wheel_input(input, self.options.zoom_step),
                input.modifiers,
                input.key_pressed(Key::Escape),
            )
        });
        if escape {
            if self.editing_comment.is_some() {
                self.finish_editing_comment(rt);
                return;
            }
            if self.drag.is_some() || self.press.is_some() {
                self.cancel_drag();
                return;
            }
        }
        // Scratch closes DropDownDiv when the workspace gesture starts and opens the
        // clicked field on release (core/gesture.js:483–501, 591–592, 730–732).
        if pressed
            && pointer.is_some_and(|pos| response.rect.contains(pos))
            && ui.rect_contains_pointer(response.rect)
            && self.field.as_ref().is_some_and(|edit| {
                layout::is_menu(&edit.field.arg) && edit.field.arg.kind != "field_numberdropdown"
            })
        {
            self.field = None;
        }
        if self.dialog.is_some()
            || self.field.is_some()
            || response.context_menu_opened()
            || state.modals.blocks_input()
        {
            return;
        }
        let click_to_drop = self.drag.as_ref().is_some_and(|drag| drag.click_to_drop);
        let Some(pointer) = pointer else {
            if !down && !click_to_drop {
                self.cancel_drag();
            }
            self.maybe_shortcuts(ui, workspace, state, rt);
            return;
        };
        if let Some(editing_id) = self.editing_comment.clone() {
            let in_body = self
                .workspace
                .comments
                .get(&editing_id)
                .filter(|c| !c.minimized)
                .is_some_and(|c| self.view(workspace).rect(comment_body(c)).contains(pointer));
            if pressed {
                if in_body {
                    return;
                }
                self.finish_editing_comment(rt);
            } else if in_body {
                return;
            }
        }
        let inside = response.rect.contains(pointer) && ui.rect_contains_pointer(response.rect);
        let visible_flyout = self.visible_flyout(flyout);
        let in_flyout = self.options.show_flyout
            && visible_flyout.is_positive()
            && visible_flyout.contains(pointer);
        if click_to_drop {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let drag_at = self.view(workspace).world(pointer);
            if let Some(drag) = &mut self.drag {
                drag.at = drag_at - drag.offset;
                let snap = if workspace.contains(pointer) {
                    connect::find(
                        &self.layout,
                        &drag.layout,
                        &self.workspace,
                        &drag.workspace,
                        &self.definitions,
                        &drag.root,
                        drag.at,
                        drag.snap.as_ref(),
                    )
                } else {
                    None
                };
                if drag.snap.as_ref().map(|snap| &snap.dock) != snap.as_ref().map(|snap| &snap.dock)
                {
                    drag.preview = snap.as_ref().and_then(|snap| {
                        connect::preview(
                            ui.ctx(),
                            &self.workspace,
                            &self.layout,
                            drag,
                            snap,
                            &self.definitions,
                            palette,
                            state,
                        )
                    });
                }
                drag.snap = snap;
            }
            if pressed {
                self.finish_drag(
                    ui.ctx(),
                    pointer,
                    workspace,
                    flyout,
                    categories,
                    state,
                    rt,
                    palette,
                );
            }
            return;
        }
        if inside
            && (workspace.contains(pointer) || in_flyout)
            && (wheel_event || zoom != 1.0)
            && (self.drag.is_some() || self.press.is_some())
        {
            // Blockly ends the active gesture on wheel events (dropping a dragged
            // block in place rather than reverting it) before scrolling/zooming.
            if self.drag.is_some() {
                self.finish_drag(
                    ui.ctx(),
                    pointer,
                    workspace,
                    flyout,
                    categories,
                    state,
                    rt,
                    palette,
                );
            } else {
                self.press = None;
            }
        }
        if inside && self.drag.is_none() {
            if categories.contains(pointer) {
                self.category_scroll -= wheel.y;
            } else if in_flyout {
                let horizontal_wheel = if modifiers.shift && wheel.x == 0.0 {
                    wheel.y
                } else {
                    wheel.x
                };
                if horizontal_wheel != 0.0 {
                    self.flyout_scroll_x -= horizontal_wheel;
                }
                if wheel.y != 0.0 && !(modifiers.shift && wheel.x == 0.0) {
                    self.flyout_scroll_target = None;
                    self.flyout_scroll -= wheel.y;
                }
            } else if workspace.contains(pointer) {
                if zoom != 1.0 {
                    self.zoom_to(pointer, workspace, self.zoom * zoom);
                }
                self.pan += wheel;
            }
            // scratch-blocks ends the flyout and workspace wheel handlers with
            // `preventDefault` (`core/flyout_vertical.js:448-450`,
            // `core/workspace_svg.js:1495`), so a wheel over the palette or the block
            // area never scrolls the page under the editor -- even mid-gesture, because
            // the handlers are bound to the workspace's own SVG group. The category
            // rail is a plain scrolling element upstream and does let the page scroll
            // (measured on turbowarp.org: wheel over the rail scrolls the document),
            // so it is deliberately not consumed here.
            // egui's `ScrollArea` consumes `smooth_scroll_delta` the same way
            // (`egui-0.37 src/containers/scroll_area.rs:1361-1373`); zero it so the
            // page `ScrollArea` in `rw-app` does not also move.
            if (workspace.contains(pointer) || in_flyout)
                && ui.input(|i| i.smooth_scroll_delta != Vec2::ZERO)
            {
                ui.input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        if let Some(target) = self.flyout_scroll_target {
            let target = target.min(self.flyout_limit(flyout));
            let now = ui.input(|input| input.time);
            let (start_time, start_scroll) = *self
                .flyout_scroll_start
                .get_or_insert((now, self.flyout_scroll));
            // scratch-blocks/core/flyout_base.js:267,658-689.
            let elapsed_steps = ((now - start_time) / 0.060 + 1.0) as f32;
            let remaining = (target - start_scroll) * 0.3_f32.powf(elapsed_steps);
            // hide-flyout/userscript.js:212-222 skips scrolling on category-click open.
            if std::mem::take(&mut self.flyout_skip_scroll_animation) || remaining.abs() < 1.0 {
                self.flyout_scroll = target;
                self.flyout_scroll_target = None;
            } else {
                self.flyout_scroll = target - remaining;
                ui.ctx().request_repaint();
            }
        }
        self.clamp_scroll(workspace, flyout, categories);
        if middle_pressed && inside && workspace.contains(pointer) && self.drag.is_none() {
            self.press = Some(Press::MiddleCandidate {
                start: pointer,
                pan: self.pan,
            });
        }
        if middle_down && let Some(press) = self.press.take() {
            match press {
                Press::MiddleCandidate { start, pan } => {
                    if (pointer - start).length() >= 3.0 {
                        self.pan = pan + (pointer - start);
                        self.press = Some(Press::Pan { start, pan });
                    } else {
                        self.press = Some(Press::MiddleCandidate { start, pan });
                    }
                }
                Press::Pan { start, pan } => {
                    self.pan = pan + (pointer - start);
                    self.press = Some(Press::Pan { start, pan });
                }
                other => self.press = Some(other),
            }
        }
        if middle_released
            && matches!(
                self.press,
                Some(Press::MiddleCandidate { .. } | Press::Pan { .. })
            )
        {
            self.press = None;
        }
        if pressed && inside {
            response.request_focus();
            if self
                .report_copy_rect
                .is_some_and(|rect| rect.contains(pointer))
            {
                return;
            }
            if self.options.show_zoom_controls {
                let buttons = self.zoom_button_rects();
                if let Some(index) = buttons.iter().position(|rect| rect.contains(pointer)) {
                    // scratch-blocks/core/options.js:194 (scaleSpeed = 1.2), workspace_svg.js:1755
                    let next = match index {
                        0 => self.zoom * self.options.zoom_step,
                        1 => self.zoom / self.options.zoom_step,
                        _ => self.options.start_zoom,
                    };
                    self.zoom_to(workspace.center(), workspace, next);
                    if index == 2 {
                        self.center_workspace(workspace);
                    }
                    return;
                }
            }
            if let Some(bar) = self.scrollbar_at(workspace, flyout, pointer) {
                if bar.flyout {
                    self.flyout_scroll_target = None;
                }
                self.report = None;
                self.press = None;
                let mouse = bar.axis(pointer.to_vec2());
                if bar.handle_clip().contains(pointer) {
                    // scratch-blocks/core/scrollbar.js:752-761 records the handle and mouse.
                    self.press = Some(Press::Scrollbar {
                        horizontal: bar.horizontal,
                        flyout: bar.flyout,
                        start_mouse: mouse,
                        start_handle: bar.handle_position(),
                    });
                } else {
                    let position = bar.page_toward(mouse);
                    self.scroll_from_handle(workspace, &bar, position);
                }
                return;
            } else if categories.contains(pointer) {
                if let Some(index) = self.category_index_at(categories, pointer)
                    && let Some(category) = self.flyout.categories.get(index)
                {
                    // `.scratchCategoryMenuItem` binds `mouseup` to
                    // `toolbox.setSelectedItemFactory(this)` (scratch-blocks/core/toolbox.js:732-733),
                    // which the hide-flyout addon patches (userscript.js:181-202).
                    let category_id = category.id.clone();
                    let category_y = category.y;
                    let collapse_click = self.options.category_click_collapses_flyout
                        && self.options.show_flyout
                        && self.selected_category_index() == Some(index);
                    if collapse_click {
                        self.palette_collapsed = true;
                        self.options.show_flyout = false;
                    } else {
                        if self.options.category_click_collapses_flyout && self.palette_collapsed {
                            self.palette_collapsed = false;
                            self.options.show_flyout = self.base_options.show_flyout;
                        }
                        let should_scroll = true;
                        let consumed = self.flyout_category_click(&category_id, should_scroll);
                        if !consumed {
                            self.flyout_scroll_target = Some(category_y * START_SCALE);
                            self.flyout_scroll_start = None;
                        }
                    }
                    let compact = self
                        .addon_settings
                        .as_deref()
                        .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
                    let columns = self
                        .addon_settings
                        .as_deref()
                        .is_some_and(|s| s.enabled("columns"));
                    if !columns {
                        let ext_h = if compact.active {
                            compact.toolbox_ext_btn_height
                        } else {
                            EXTENSION_HEIGHT
                        };
                        let rail_h = (categories.height() - ext_h).max(0.0);
                        self.category_scroll = if compact.active {
                            toolbox::ensure_category_visible(
                                index,
                                36.0,
                                rail_h,
                                self.category_scroll,
                                self.flyout.categories.len(),
                            )
                        } else {
                            toolbox::ensure_category_visible_heights(
                                index,
                                &self.category_row_heights,
                                CATEGORY_ROW,
                                rail_h,
                                self.category_scroll,
                                self.flyout.categories.len(),
                            )
                        };
                    }
                    ui.ctx().request_repaint();
                }
            } else if in_flyout {
                self.flyout_scroll_target = None;
                let at = self.flyout_view(flyout).world(pointer);
                let content_hit = self
                    .visible_flyout(toolbox::flyout_clip(flyout))
                    .contains(pointer);
                // Check expanded checkbox hit-targets BEFORE block hit-testing (Scratch's 40x40 hitbox).
                if let Some((id, source, displayed_id)) = self
                    .flyout
                    .checkboxes
                    .iter()
                    .filter(|c| content_hit && c.rect.expand(12.0).contains(at))
                    .min_by(|a, b| {
                        a.rect
                            .center()
                            .distance_sq(at)
                            .total_cmp(&b.rect.center().distance_sq(at))
                    })
                    .map(|c| (c.id.clone(), c.source.clone(), c.displayed_id.clone()))
                {
                    self.toggle_flyout_checkbox(&id, &source, &displayed_id, rt);
                    return;
                }
                let flyout_viewport = self.viewport(flyout, self.flyout_view(flyout));
                self.press = Some(
                    if content_hit
                        && let Some(block) = self.flyout.layout.hit_in(at, flyout_viewport)
                    {
                        let is_shadow = self
                            .flyout
                            .workspace
                            .blocks
                            .get(&block.id)
                            .is_some_and(|b| b.shadow);
                        Press::Block {
                            id: if is_shadow {
                                self.flyout
                                    .layout
                                    .scripts
                                    .iter()
                                    .find(|s| s.blocks.iter().any(|b| b.id == block.id))
                                    .map_or_else(|| block.id.clone(), |s| s.root.clone())
                            } else {
                                block.id.clone()
                            },
                            from_flyout: true,
                            at: pointer,
                        }
                    } else {
                        Press::FlyoutScroll {
                            start: pointer,
                            scroll: vec2(self.flyout_scroll_x, self.flyout_scroll),
                        }
                    },
                );
            } else if workspace.contains(pointer) {
                let at = self.view(workspace).world(pointer);
                if let Some((id, _)) = self
                    .workspace
                    .comments
                    .iter()
                    .rev()
                    .find(|(_, c)| !c.minimized && comment_resize(c).contains(at))
                    .map(|(id, c)| (id.clone(), c.size))
                {
                    let size = self
                        .workspace
                        .comments
                        .get(&id)
                        .map_or(vec2(200.0, 200.0), |c| c.size);
                    self.press = Some(Press::ResizeComment { id, at, size });
                } else if let Some((id, original)) = self
                    .workspace
                    .comments
                    .iter()
                    .rev()
                    .find(|(_, c)| comment_header(c).contains(at))
                    .map(|(id, c)| (id.clone(), c.at))
                {
                    self.press = Some(Press::Comment { id, at, original });
                } else if let Some(id) = self
                    .workspace
                    .comments
                    .iter()
                    .rev()
                    .find(|(_, c)| !c.minimized && comment_body(c).contains(at))
                    .map(|(id, _)| id.clone())
                {
                    self.editing_comment_before = Some(self.workspace.clone());
                    self.editing_comment = Some(id);
                    return;
                } else if let Some(block) = self
                    .layout
                    .hit_in(at, self.viewport(workspace, self.view(workspace)))
                {
                    self.press = Some(Press::Block {
                        id: block.id.clone(),
                        from_flyout: false,
                        at: pointer,
                    });
                } else {
                    self.press = Some(Press::Pan {
                        start: pointer,
                        pan: self.pan,
                    });
                }
            }
        }
        if down && let Some(press) = self.press.take() {
            match press {
                Press::Block {
                    id,
                    from_flyout,
                    at,
                } => {
                    // `Blockly.Gesture.updateDragDelta_` measures `currentXY - mouseDownXY_` in
                    // window CSS pixels (`core/gesture.js:296-321`) against `Blockly.DRAG_RADIUS`
                    // (3) / `Blockly.FLYOUT_DRAG_RADIUS` (10) (`core/constants.js:33,40`). The
                    // origin must be the actual press point, not this frame's `interact_pos`:
                    // egui coalesces the `PointerMoved`s of the press frame, so `at` and the
                    // current pointer can already be several pixels apart by the first frame
                    // that reports the button as down. Using `press_origin` keeps the travel
                    // measured from the click, in screen pixels, at every zoom level.
                    let origin = press_origin.unwrap_or(at);
                    let delta = pointer - origin;
                    let threshold = if from_flyout {
                        FLYOUT_DRAG_RADIUS
                    } else {
                        DRAG_RADIUS
                    };
                    if delta.length() <= threshold {
                        self.press = Some(Press::Block {
                            id,
                            from_flyout,
                            at,
                        });
                    } else if from_flyout
                        && (self.flyout_limit(flyout) > 0.0 || self.flyout_x_limit(flyout) > 0.0)
                        && !flyout_drag_toward_workspace(delta)
                    {
                        // A flyout drag outside the 70° cone orthogonal to the flyout edge scrolls
                        // the flyout instead of creating a block
                        // (`core/flyout_base.js:259`, `core/flyout_vertical.js:699-717`).
                        self.flyout_scroll -= delta.y;
                        self.flyout_scroll_x -= delta.x;
                        self.press = Some(Press::FlyoutScroll {
                            start: at,
                            scroll: vec2(self.flyout_scroll_x, self.flyout_scroll) + delta,
                        });
                    } else if let Some(id) = self.drag_target(id, from_flyout) {
                        self.start_drag(
                            ui.ctx(),
                            id,
                            from_flyout,
                            at,
                            workspace,
                            flyout,
                            state,
                            palette,
                        );
                        if self.layout_dirty {
                            self.rebuild_layout(ui.ctx(), state, palette);
                        }
                    }
                }
                Press::Pan { start, pan } => {
                    self.pan = pan + (pointer - start);
                    self.press = Some(Press::Pan { start, pan });
                }
                Press::FlyoutScroll { start, scroll } => {
                    let delta = pointer - start;
                    self.flyout_scroll_x = scroll.x - delta.x;
                    self.flyout_scroll = scroll.y - delta.y;
                    self.press = Some(Press::FlyoutScroll { start, scroll });
                }
                Press::Scrollbar {
                    horizontal,
                    flyout: is_flyout,
                    start_mouse,
                    start_handle,
                } => {
                    if let Some(bar) = self
                        .scrollbars(workspace, flyout)
                        .into_iter()
                        .find(|bar| bar.horizontal == horizontal && bar.flyout == is_flyout)
                    {
                        // scratch-blocks/core/scrollbar.js:780-786.
                        let delta = bar.axis(pointer.to_vec2()) - start_mouse;
                        self.scroll_from_handle(workspace, &bar, start_handle + delta);
                    }
                    self.press = Some(Press::Scrollbar {
                        horizontal,
                        flyout: is_flyout,
                        start_mouse,
                        start_handle,
                    });
                }
                press @ (Press::Comment { .. }
                | Press::ResizeComment { .. }
                | Press::MiddleCandidate { .. }) => self.press = Some(press),
            }
        }
        let drag_at = self.view(workspace).world(pointer);
        if let Some(drag) = &mut self.drag {
            drag.at = drag_at - drag.offset;
            let snap = if workspace.contains(pointer) {
                connect::find(
                    &self.layout,
                    &drag.layout,
                    &self.workspace,
                    &drag.workspace,
                    &self.definitions,
                    &drag.root,
                    drag.at,
                    drag.snap.as_ref(),
                )
            } else {
                None
            };
            if drag.snap.as_ref().map(|snap| &snap.dock) != snap.as_ref().map(|snap| &snap.dock) {
                drag.preview = snap.as_ref().and_then(|snap| {
                    connect::preview(
                        ui.ctx(),
                        &self.workspace,
                        &self.layout,
                        drag,
                        snap,
                        &self.definitions,
                        palette,
                        state,
                    )
                });
            }
            drag.snap = snap;
        }
        if released {
            if self
                .script_drop_zone
                .is_some_and(|zone| zone.contains(pointer))
                && let Some(drag) = &self.drag
            {
                if drag.from_workspace()
                    && let Some(script) = drag.layout.scripts.first()
                {
                    self.script_drop = Some(ScriptDrop {
                        block: drag.root.clone(),
                        block_ids: drag.workspace.blocks.keys().cloned().collect(),
                        thumbnail: export::script_svg(
                            script,
                            drag.layout.text.weight == rw_theme::text::Weight::Bold,
                            drag.layout.text.shadow,
                        ),
                    });
                }
                self.cancel_drag();
                return;
            }
            if self.drag.is_some() {
                self.finish_drag(
                    ui.ctx(),
                    pointer,
                    workspace,
                    flyout,
                    categories,
                    state,
                    rt,
                    palette,
                );
            } else {
                let press = self.press.take();
                match press {
                    Some(Press::Block {
                        from_flyout, at, ..
                    }) if {
                        // Same CSS-pixel test `updateDragDelta_` uses (`core/gesture.js:296-321`);
                        // a release beyond the radius is a drag, not a click.
                        let origin = press_origin.unwrap_or(at);
                        let threshold = if from_flyout {
                            FLYOUT_DRAG_RADIUS
                        } else {
                            DRAG_RADIUS
                        };
                        (pointer - origin).length() <= threshold
                    } =>
                    {
                        let touch = ui.input(|input| {
                            input.any_touches()
                                || input
                                    .events
                                    .iter()
                                    .any(|event| matches!(event, egui::Event::Touch { .. }))
                        });
                        self.click_block(pointer, workspace, flyout, from_flyout, touch, rt);
                    }
                    Some(Press::FlyoutScroll { start, .. })
                        if (pointer - start).length() <= 3.0 && in_flyout =>
                    {
                        self.click_flyout(pointer, flyout, rt);
                    }
                    Some(Press::Comment { id, at, original }) => {
                        let before = self.workspace.clone();
                        let click = self.view(workspace).world(pointer);
                        let rtl = rw_i18n::is_rtl();
                        if let Some(comment) = self.workspace.comments.get_mut(&id) {
                            let delta = click - at;
                            let header = comment_header(comment);
                            if delta.length() >= 3.0 {
                                comment.at = original + delta;
                                if self.addon_settings.as_deref().is_some_and(|settings| {
                                    settings.enabled("tw-straighten-comments")
                                }) && let Some(block) = comment
                                    .block
                                    .as_deref()
                                    .and_then(|id| self.layout.block(id))
                                {
                                    comment.at.y = block.bounds.center().y
                                        - comment_header(comment).height() * 0.5;
                                }
                            } else if (!rtl && click.x < header.left() + 32.0)
                                || (rtl && click.x > header.right() - 32.0)
                            {
                                comment.minimized = !comment.minimized;
                                if comment.minimized && self.editing_comment.as_deref() == Some(&id)
                                {
                                    self.editing_comment = None;
                                    self.editing_comment_before = None;
                                }
                            } else if (!rtl && click.x > header.right() - 32.0)
                                || (rtl && click.x < header.left() + 32.0)
                            {
                                self.workspace.comments.remove(&id);
                                if self.editing_comment.as_deref() == Some(&id) {
                                    self.editing_comment = None;
                                    self.editing_comment_before = None;
                                }
                            }
                        }
                        self.finish(before, rt);
                    }
                    Some(Press::ResizeComment { id, at, size }) => {
                        let before = self.workspace.clone();
                        let delta = self.view(workspace).world(pointer) - at;
                        if let Some(comment) = self.workspace.comments.get_mut(&id) {
                            comment.size = (size + delta).max(vec2(64.0, 54.0));
                        }
                        self.finish(before, rt);
                    }
                    Some(Press::Pan { start, .. }) if (pointer - start).length() <= 3.0 => {
                        self.selected_block = None;
                    }
                    _ => {}
                }
            }
            self.press = None;
        }
        self.maybe_shortcuts(ui, workspace, state, rt);
        self.clamp_scroll(workspace, flyout, categories);
        if let Some(cursor) =
            self.desired_cursor(pointer, inside, in_flyout, workspace, flyout, categories)
        {
            ui.ctx().set_cursor_icon(cursor);
        }
    }

    /// Resolve hover / drag cursor for the block workspace, flyout, and category rail
    /// (`scratch-blocks/core/css.js:400,408,521,534,712,1332`, `field_textinput.js:102`).
    pub(crate) fn desired_cursor(
        &self,
        pointer: Pos2,
        inside: bool,
        in_flyout: bool,
        workspace: Rect,
        flyout: Rect,
        categories: Rect,
    ) -> Option<egui::CursorIcon> {
        if self.drag.is_some() {
            if self.drag_would_delete(pointer, flyout, categories) {
                // `.blocklyDragging.blocklyDraggingDelete` / `.blocklyToolboxDelete` show the
                // closed-hand delete cursor (`core/css.js:432-442`).
                return Some(egui::CursorIcon::NoDrop);
            }
            return Some(egui::CursorIcon::Grabbing); // scratch-blocks/core/css.js:408 (.blocklyDragging)
        }
        if let Some(press) = &self.press {
            return match press {
                Press::Block { .. } | Press::Pan { .. } | Press::Comment { .. } => {
                    Some(egui::CursorIcon::Grabbing)
                }
                Press::ResizeComment { .. } => Some(egui::CursorIcon::ResizeNwSe),
                Press::FlyoutScroll { .. }
                | Press::Scrollbar { .. }
                | Press::MiddleCandidate { .. } => None,
            };
        }
        if !inside {
            return None;
        }
        if self.options.show_zoom_controls {
            if self
                .zoom_button_rects()
                .iter()
                .any(|rect| rect.contains(pointer))
            {
                return Some(egui::CursorIcon::PointingHand); // scratch-blocks/core/css.js:521,534
            }
        }
        if categories.contains(pointer) {
            let (rects, extension) = self.category_rects(categories);
            let columns = self
                .addon_settings
                .as_deref()
                .is_some_and(|s| s.enabled("columns"));
            let button = if columns {
                columns_button_rect(categories, rw_i18n::is_rtl())
            } else {
                extension
            };
            if (self.options.show_extension_button && button.contains(pointer))
                || (pointer.y < extension.top() && rects.iter().any(|r| r.contains(pointer)))
            {
                return Some(egui::CursorIcon::PointingHand); // scratch-blocks/core/css.js:1332
            }
            return None;
        }
        if in_flyout {
            if !self
                .visible_flyout(toolbox::flyout_clip(flyout))
                .contains(pointer)
            {
                return None;
            }
            let at = self.flyout_view(flyout).world(pointer);
            if self
                .flyout
                .checkboxes
                .iter()
                .any(|c| c.rect.expand(12.0).contains(at))
                || self
                    .flyout
                    .labels
                    .iter()
                    .any(|l| l.action.is_some() && l.rect.contains(at))
            {
                return Some(egui::CursorIcon::PointingHand);
            }
            let flyout_viewport = self.viewport(flyout, self.flyout_view(flyout));
            if self.flyout.layout.hit_in(at, flyout_viewport).is_some() {
                return Some(egui::CursorIcon::Grab); // scratch-blocks/core/css.js:400 (.blocklyDraggable)
            }
            return None;
        }
        if workspace.contains(pointer) {
            let at = self.view(workspace).world(pointer);
            if self
                .workspace
                .comments
                .values()
                .any(|c| !c.minimized && comment_resize(c).contains(at))
            {
                return Some(egui::CursorIcon::ResizeNwSe); // scratch-blocks/core/css.js:712
            }
            if self
                .workspace
                .comments
                .values()
                .any(|c| comment_header(c).contains(at))
            {
                return Some(egui::CursorIcon::Grab);
            }
            let workspace_viewport = self.viewport(workspace, self.view(workspace));
            if let Some(block) = self.layout.hit_in(at, workspace_viewport) {
                let local = at - block.at.to_vec2();
                if block.measure.fields.iter().any(|f| {
                    f.rect.contains(local)
                        && matches!(
                            f.arg.kind.as_str(),
                            "field_input"
                                | "field_number"
                                | "field_numberdropdown"
                                | "field_textdropdown"
                        )
                }) {
                    return Some(egui::CursorIcon::Text); // scratch-blocks/core/field_textinput.js:102
                }
                return Some(egui::CursorIcon::Grab); // scratch-blocks/core/css.js:400 (.blocklyDraggable)
            }
        }
        None
    }

    pub(super) fn finish_editing_comment(&mut self, rt: &mut dyn Runtime) {
        self.editing_comment = None;
        if let Some(before) = self.editing_comment_before.take() {
            self.finish(before, rt);
        }
    }

    /// `WorkspaceSvg.isDeleteArea` for the toolbox (`core/workspace_svg.js:1342-1357`).
    ///
    /// `Toolbox.getClientRect` returns `flyout_.getClientRect()` (`core/toolbox.js:295-303`) and
    /// `VerticalFlyout.getClientRect` is that element's *current* client rect extended all the way
    /// to the viewport edge on the toolbox side, keeping its own top/bottom
    /// (`core/flyout_vertical.js:718-740`). So the delete area is the palette as drawn: the open
    /// flyout (whose rect extends over the `.blocklyToolboxDiv` category rail in LTR, and over the
    /// rail on the right in RTL) plus the rail itself.
    ///
    /// The rail is always a delete area: upstream's toolbox div stays in place while the flyout
    /// slides away, so a block dropped on the rail is trashed even when the flyout is closed
    /// (hide-flyout addon). The flyout only counts while it is actually shown — the hidden
    /// (`hide-flyout`) area is ordinary workspace there, which is exactly the addon's documented
    /// "Palette area hover mode only extends the viewing area" behaviour.
    pub(crate) fn over_delete_area(&self, pointer: Pos2, flyout: Rect, categories: Rect) -> bool {
        let within_span = |area: Rect| {
            area.is_positive() && pointer.y >= area.top() && pointer.y <= area.bottom()
        };
        let past_edge = |area: Rect| {
            if rw_i18n::is_rtl() {
                pointer.x >= area.left()
            } else {
                pointer.x <= area.right()
            }
        };
        within_span(categories) && past_edge(categories)
            || self.options.show_flyout && within_span(flyout) && past_edge(flyout)
    }

    pub(crate) fn drag_would_delete(&self, pointer: Pos2, flyout: Rect, categories: Rect) -> bool {
        let Some(drag) = &self.drag else {
            return false;
        };
        // `InsertionMarkerManager.shouldDelete_`: the top block must be deletable and unparented
        // (`core/insertion_marker_manager.js:451-461`).
        self.over_delete_area(pointer, flyout, categories) && drag.deletable
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_drag(
        &mut self,
        ctx: &Context,
        pointer: Pos2,
        workspace: Rect,
        flyout: Rect,
        categories: Rect,
        state: &mut AppState,
        rt: &mut dyn Runtime,
        palette: Palette,
    ) {
        // reference/scratch-gui/src/containers/target-pane.jsx:163–166 shares
        // with the hovered non-editing target, then marks it as having received blocks.
        if let Some(dest_id) = state.block_drop_target_at([pointer.x, pointer.y]).cloned()
            && let Some(drag) = &self.drag
            && drag.from_workspace()
        {
            let block_ids: Vec<String> = drag.workspace.blocks.keys().cloned().collect();
            let source_id = state.editing_target.clone();
            self.cancel_drag();
            raw(
                rt,
                "shareBlocksToTarget",
                json!([block_ids, dest_id, source_id]),
            );
            state.block_drop_feedback = Some(dest_id);
            return;
        }
        // 2. `WorkspaceSvg.isDeleteArea` wins over workspace containment: the toolbox delete
        // rectangle is the palette as drawn — the category rail plus the flyout rect extended to
        // the viewport edge, both keeping their own top/bottom (`core/workspace_svg.js:1342-1357`,
        // `core/toolbox.js:295-303`, `core/flyout_vertical.js:718-740`). It must be checked before
        // workspace containment because with the hide-flyout addon the workspace rect covers the
        // palette area too, and a block released there must still be trashed.
        // scratch-blocks caches `deleteAreaToolbox_ = flyout_.getClientRect()` and refreshes it
        // after each hide-flyout transition settles (`core/workspace_svg.js:1298-1318`;
        // hide-flyout userscript.js:74-77/92-95 call `recordCachedAreas()`), so the edge follows
        // the flyout while it is open.
        let over_delete = self.over_delete_area(pointer, flyout, categories);
        if over_delete || !workspace.contains(pointer) {
            let deletable = self.drag_would_delete(pointer, flyout, categories);
            if !deletable {
                let proc_blocked = over_delete
                    && self
                        .drag
                        .as_ref()
                        .is_some_and(|drag| drag.procedure_blocked);
                self.cancel_drag();
                if proc_blocked {
                    self.warn_procedure_used();
                }
                return;
            }
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        let dragged_from_workspace = drag.from_workspace();
        let before = drag
            .before
            .or_else(|| self.local_edit.is_none().then(|| self.workspace.clone()));
        let no_bumping = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("no-script-bumping"));
        // A delete-area release never re-inserts: with hide-flyout the workspace rect overlaps the
        // palette, and scratch-blocks trashes the block there regardless of containment.
        if workspace.contains(pointer) && !over_delete {
            let did_snap = drag.snap.is_some();
            let at = self
                .addon_settings
                .as_deref()
                .map_or(drag.at, |settings| settings.snap_script(drag.at));
            let final_at = drag.snap.as_ref().map_or(at, |snap| snap.at);
            let delta = final_at - drag.origin_at;
            let mut moving = drag.workspace;
            for comment in moving.comments.values_mut() {
                comment.at += delta;
            }
            let fast_translate_script = drag.snap.is_none().then_some(drag.hidden_script).flatten();
            let changed = drag.snap.as_ref().map(|snap| match &snap.dock {
                connect::Dock::At(socket, _) => socket.parent().clone(),
                connect::Dock::Before(id) | connect::Dock::Surround { target: id, .. } => {
                    id.clone()
                }
            });
            connect::drop(
                &mut self.workspace,
                moving,
                &drag.root,
                at,
                drag.snap,
                &self.layout,
                &self.definitions,
            );
            if let Some(script_idx) = fast_translate_script
                && self
                    .layout
                    .scripts
                    .get(script_idx)
                    .is_some_and(|s| s.root == drag.root)
            {
                self.layout.translate_script(script_idx, delta);
                self.layout.rebuild_spatial_index();
                if !no_bumping {
                    let bumps = connect::bump_neighbours(
                        &mut self.workspace,
                        &self.layout,
                        &self.definitions,
                        &drag.root,
                    );
                    if !bumps.is_empty() {
                        for (idx, bump_delta) in bumps {
                            self.layout.translate_script(idx, bump_delta);
                        }
                        self.layout.rebuild_spatial_index();
                    }
                }
                self.selected_block = Some(drag.root);
                self.finish_drop(before, rt);
                if did_snap && let Some(settings) = self.addon_settings.as_deref() {
                    settings.play_editor_sound("click");
                }
                self.layout_dirty = false;
                self.search_generation = self.search_generation.wrapping_add(1);
                self.press = None;
                return;
            }
            let mut layout =
                self.layout_after_edit(ctx, state, palette, [changed.as_deref(), Some(&drag.root)]);
            if !no_bumping && let Some(index) = layout.script_index_of(&drag.root) {
                let target_root = &layout.scripts[index].root;
                let bumps = connect::bump_neighbours(
                    &mut self.workspace,
                    &layout,
                    &self.definitions,
                    target_root,
                );
                if !bumps.is_empty() {
                    for (script_idx, delta) in bumps {
                        layout.translate_script(script_idx, delta);
                    }
                    layout.rebuild_spatial_index();
                }
            }
            self.selected_block = Some(drag.root);
            self.finish_drop(before, rt);
            if did_snap && let Some(settings) = self.addon_settings.as_deref() {
                settings.play_editor_sound("click");
            }
            self.adopt_layout(layout);
            self.press = None;
            return;
        } else {
            self.selected_block = None;
        }
        // 差分だけ持っていたときは、消した塊の分を配置とパレットに知らせる。
        if drag.patch.is_some() {
            self.layout_dirty = true;
            if drag
                .workspace
                .blocks
                .values()
                .any(|b| b.opcode == "procedures_prototype")
            {
                self.flyout_dirty = true;
            }
        }
        self.finish_drop(before, rt);
        if dragged_from_workspace && let Some(settings) = self.addon_settings.as_deref() {
            settings.play_editor_sound("delete");
        }
        self.press = None;
    }

    fn finish_drop(&mut self, before: Option<Workspace>, rt: &mut dyn Runtime) {
        if let Some(before) = before {
            self.finish(before, rt);
        } else {
            self.local_edit = Some(true);
            self.binary_hash = None;
        }
    }

    fn drag_target(&self, mut id: Id, from_flyout: bool) -> Option<Id> {
        if from_flyout {
            let block = self.flyout.workspace.blocks.get(&id)?;
            return block
                .attrs
                .get("disabled")
                .is_none_or(|value| value != "true")
                .then_some(id);
        }
        let block = self.workspace.blocks.get(&id)?;
        if block.shadow && !block.opcode.starts_with("argument_reporter_") {
            id = self.workspace.parent_of(id.as_str())?.parent().clone();
        }
        self.workspace
            .blocks
            .get(&id)?
            .attrs
            .get("movable")
            .is_none_or(|value| value != "false")
            .then_some(id)
    }

    pub(super) fn ensure_flyout_block_registered(
        &mut self,
        source: &Id,
        vm_id: &Id,
        rt: &mut dyn Runtime,
    ) {
        let flyout = &self.flyout.workspace;
        let Some(src_block) = flyout.blocks.get(source) else {
            return;
        };
        let (xml, mut ids) = flyout.block_xml(source, |_| true);
        if let Some(root) = ids.first_mut() {
            root.clone_from(vm_id);
        }
        let mut source_attr = String::new();
        model::escape(&mut source_attr, source);
        let mut id_attr = String::new();
        model::escape(&mut id_attr, vm_id);
        let (search, replace) = (format!("id=\"{source_attr}\""), format!("id=\"{id_attr}\""));
        if self.monitor_specs.get(vm_id) != Some(&xml) {
            send(
                rt,
                json!({
                    "type": "create",
                    "listener": "flyout",
                    "blockId": vm_id,
                    "ids": ids,
                    "xml": xml.replacen(&search, &replace, 1),
                }),
            );
            for (name, field) in &src_block.fields {
                let value = field.id.as_ref().unwrap_or(&field.text);
                send(
                    rt,
                    json!({
                        "type": "change",
                        "listener": "flyout",
                        "blockId": vm_id,
                        "element": "field",
                        "name": name,
                        "newValue": value,
                    }),
                );
            }
            self.monitor_specs.insert(vm_id.clone(), xml);
        }
    }

    fn toggle_flyout_checkbox(
        &mut self,
        id: &Id,
        source: &Id,
        displayed_id: &Id,
        rt: &mut dyn Runtime,
    ) {
        let enabled = !self.monitors.contains(displayed_id);
        self.ensure_flyout_block_registered(source, id, rt);
        send(
            rt,
            json!({
                "type": "change",
                "listener": "flyout",
                "blockId": id,
                "element": "checkbox",
                "newValue": enabled,
            }),
        );
        if enabled {
            self.monitors.insert(displayed_id.clone());
        } else {
            self.monitors.remove(displayed_id);
        }
    }

    fn click_block(
        &mut self,
        pointer: Pos2,
        workspace: Rect,
        flyout: Rect,
        from_flyout: bool,
        touch: bool,
        rt: &mut dyn Runtime,
    ) {
        let (layout, model, view, viewport) = if from_flyout {
            let view = self.flyout_view(flyout);
            (
                &self.flyout.layout,
                &self.flyout.workspace,
                view,
                self.viewport(flyout, view),
            )
        } else {
            let view = self.view(workspace);
            (
                &self.layout,
                &self.workspace,
                view,
                self.viewport(workspace, view),
            )
        };
        let at = view.world(pointer);
        let Some(block) = layout.hit_in(at, viewport) else {
            return;
        };
        let offset = at - block.at.to_vec2();
        // パレットの値ブロックは、フィールドを押しても結果表示にする。
        let flyout_reporter = from_flyout
            && matches!(
                block.measure.outline.shape,
                definitions::Shape::Round | definitions::Shape::Boolean
            );
        if let Some(field) = (!flyout_reporter)
            .then(|| {
                block
                    .measure
                    .fields
                    .iter()
                    .find(|f| f.rect.contains(offset))
            })
            .flatten()
        {
            if field.arg.kind == "field_checkbox" && !from_flyout {
                // ローカル編集では全体の複製と全面再配置を避け、変わったブロックだけ測り直す。
                let before = (self.local_edit.is_none()).then(|| self.workspace.clone());
                if let Some(model_block) = self.workspace.blocks.get_mut(&block.id) {
                    let checked = model_block
                        .fields
                        .get(&field.arg.name)
                        .is_some_and(|field| field.text == "true");
                    model_block.fields.insert(
                        field.arg.name.clone(),
                        crate::model::Field {
                            text: if checked { "false" } else { "true" }.to_owned(),
                            ..crate::model::Field::default()
                        },
                    );
                }
                if let Some(before) = before {
                    self.finish(before, rt);
                } else {
                    if let Some(edited) = &mut self.local_edit {
                        *edited = true;
                    }
                    self.binary_hash = None;
                    self.pending_changed_blocks.clear();
                    self.pending_changed_blocks.push(block.id.clone());
                    self.layout_dirty = true;
                }
                return;
            }
            let value = model
                .blocks
                .get(&block.id)
                .and_then(|b| b.fields.get(&field.arg.name))
                .map(|f| f.id.as_ref().unwrap_or(&f.text).clone())
                .unwrap_or_else(|| field.arg.default_value());
            self.field = Some(FieldEdit {
                search: String::new(),
                highlighted: None,
                block: block.id.clone(),
                from_flyout,
                field: field.clone(),
                value,
                anchor: view.rect(field.rect.translate(block.at.to_vec2())),
                fresh: true,
                touch,
                popup_size: None,
                opened_at: None,
                hsv: None,
                eyedropper: false,
                matrix_painting: None,
                cached_options: None,
                displayed_octave: None,
                last_glissando: None,
                selection: None,
            });
        } else if from_flyout {
            let root_id = self
                .flyout
                .layout
                .scripts
                .iter()
                .find(|s| s.blocks.iter().any(|b| b.id == block.id))
                .map_or_else(|| block.id.clone(), |s| s.root.clone());
            let vm_id =
                toolbox::canonical_flyout_id(&self.flyout.workspace, &root_id, &self.definitions);
            let is_reporter = matches!(
                block.measure.outline.shape,
                definitions::Shape::Round | definitions::Shape::Boolean
            );
            let clicked_block = block.id.clone();
            self.ensure_flyout_block_registered(&root_id, &vm_id, rt);
            self.flyout_report_map
                .insert(vm_id.clone(), root_id.clone());
            // 値ブロックが押されたときは、見本の中のそのブロック自体を送って結果表示に使う。
            let clicked = if is_reporter { clicked_block } else { vm_id };
            send(
                rt,
                json!({
                    "type": "ui",
                    "listener": "flyout",
                    "element": "stackclick",
                    "blockId": clicked,
                }),
            );
        } else {
            self.selected_block = Some(block.id.clone());
            // `doBlockClick_` fires the scratch-specific stack-click event on the clicked
            // stack's root so the VM toggles the whole script (`core/gesture.js:756-761`).
            // 値ブロックが押されたときは、そのブロック自体を送って結果表示に使う。
            let root = self
                .layout
                .script_index_of(&block.id)
                .map_or(&block.id, |index| &self.layout.scripts[index].root);
            let clicked = if matches!(
                block.measure.outline.shape,
                definitions::Shape::Round | definitions::Shape::Boolean
            ) {
                &block.id
            } else {
                root
            };
            send(
                rt,
                json!({"type":"ui","element":"stackclick","blockId":clicked}),
            );
        }
    }

    fn click_flyout(&mut self, pointer: Pos2, flyout: Rect, rt: &mut dyn Runtime) {
        if !self
            .visible_flyout(toolbox::flyout_clip(flyout))
            .contains(pointer)
        {
            return;
        }
        let point = self.flyout_view(flyout).world(pointer);
        if let Some(action) = self
            .flyout
            .labels
            .iter()
            .find(|label| label.rect.contains(point))
            .and_then(|l| l.action.clone())
        {
            match action {
                toolbox::FlyoutAction::Variable(kind) => {
                    self.dialog = Some(widgets::Dialog::Variable {
                        request: None,
                        kind,
                        id: None,
                        value: String::new(),
                        local: false,
                        cloud: false,
                        target_block: None,
                    })
                }
                toolbox::FlyoutAction::Procedure => {
                    self.dialog = Some(widgets::Dialog::Procedure(widgets::Procedure::default()))
                }
                toolbox::FlyoutAction::Extension { key, data } => {
                    let payload = if data.is_empty() { key } else { data };
                    raw(rt, "handleExtensionButtonPress", json!([payload]))
                }
                toolbox::FlyoutAction::OpenUrl(url) => raw(rt, "openURL", json!([url])),
            }
        } else if let Some((id, source, displayed_id)) = self
            .flyout
            .checkboxes
            .iter()
            .filter(|c| c.rect.expand(12.0).contains(point))
            .min_by(|a, b| {
                a.rect
                    .center()
                    .distance_sq(point)
                    .total_cmp(&b.rect.center().distance_sq(point))
            })
            .map(|c| (c.id.clone(), c.source.clone(), c.displayed_id.clone()))
        {
            self.toggle_flyout_checkbox(&id, &source, &displayed_id, rt);
        }
    }

    fn maybe_shortcuts(
        &mut self,
        ui: &egui::Ui,
        workspace: Rect,
        state: &AppState,
        rt: &mut dyn Runtime,
    ) {
        if self.drag.is_none()
            && self.editing_comment.is_none()
            && !state.fullscreen
            && !state.modals.blocks_input()
            && self.field.is_none()
            && self.dialog.is_none()
            && !ui.ctx().text_edit_focused()
        {
            self.shortcuts(ui, workspace, state, rt);
        }
    }

    fn shortcuts(
        &mut self,
        ui: &egui::Ui,
        workspace: Rect,
        state: &AppState,
        rt: &mut dyn Runtime,
    ) {
        let external_history = self.external_history;
        let (undo, redo, copy, cut, paste, delete) = ui.input_mut(|input| {
            let command = egui::Modifiers::COMMAND;
            let shift_command = command | egui::Modifiers::SHIFT;
            let redo = !external_history
                && (input.consume_key(shift_command, Key::Z) || input.consume_key(command, Key::Y));
            (
                !external_history && input.consume_key(command, Key::Z),
                redo,
                input.consume_key(command, Key::C),
                input.consume_key(command, Key::X),
                input.consume_key(command, Key::V),
                input.consume_key(egui::Modifiers::NONE, Key::Delete)
                    || input.consume_key(egui::Modifiers::NONE, Key::Backspace),
            )
        });
        if redo || undo {
            self.history(redo, rt);
        } else if copy
            && self.selected_block.is_none()
            && self
                .addon_settings
                .as_deref()
                .is_some_and(|s| s.enabled("copy-reporter"))
            && let Some((_, text)) = &self.report
        {
            rw_addons::blocks::copy_text_to_clipboard(ui.ctx(), text);
        } else if let Some(id) = self.selected_block.clone() {
            let movable = self.workspace.blocks.get(&id).is_some_and(|block| {
                block
                    .attrs
                    .get("movable")
                    .is_none_or(|value| value != "false")
            });
            let heal = !self
                .workspace
                .blocks
                .get(&id)
                .is_some_and(|b| b.opcode == "procedures_definition");
            let deletable = self.can_delete_stack(&self.workspace, &id, heal);
            if (copy || cut)
                && movable
                && deletable
                && let Some(block) = self.layout.block(&id)
            {
                self.clipboard = Some((self.workspace.clone(), id.clone(), block.at, true));
            }
            if (delete || (cut && movable)) && deletable {
                self.remove_block(&id, heal, rt);
            }
        }
        if paste && let Some((source, id, at, include_next)) = self.clipboard.take() {
            let is_stage = state.editing().is_some_and(|t| t.is_stage);
            let paste_at = if let Some(settings) = self
                .addon_settings
                .as_deref()
                .filter(|s| s.paste_at_cursor())
                && let Some(hover) = ui
                    .ctx()
                    .pointer_hover_pos()
                    .filter(|p| workspace.contains(*p))
            {
                settings.snap_script(self.view(workspace).world(hover))
            } else {
                at
            };
            self.paste_blocks(&source, &id, paste_at, include_next, is_stage, rt);
            self.clipboard = Some((source, id, at, include_next));
        }
    }

    pub(super) fn center_workspace(&mut self, rect: Rect) {
        self.pan = self.layout.bounds.map_or(Vec2::ZERO, |bounds| {
            rect.size() / 2.0
                - self.hide_flyout_origin_offset
                - bounds.center().to_vec2() * self.zoom
        });
    }

    pub(super) fn flyout_limit(&self, rect: Rect) -> f32 {
        if !rect.is_positive() {
            return 0.0;
        }
        let view_height = toolbox::flyout_view_height(rect.height());
        self.flyout.scroll_limit(view_height)
    }

    pub(crate) fn category_rects(&self, categories: Rect) -> (Vec<Rect>, Rect) {
        let compact = self
            .addon_settings
            .as_deref()
            .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
        let columns = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("columns"));
        let ext_h = if !self.options.show_extension_button {
            0.0
        } else if columns {
            columns_footer_height(&self.flyout.categories)
        } else if compact.active {
            compact.toolbox_ext_btn_height
        } else {
            EXTENSION_HEIGHT
        };
        let extension = Rect::from_min_max(
            pos2(
                categories.left(),
                (categories.bottom() - ext_h).max(categories.top()),
            ),
            categories.max,
        );
        let count = self.flyout.categories.len();
        let mut rects = Vec::with_capacity(count);
        if columns {
            let row_h = columns_row_height(compact);
            // scratch-gui/src/addons/addons/columns/style.css:8-10 (columns: 2, column-gap: 0.5rem, padding: 0.25rem)
            let col_w = (categories.width() - 2.0 * COLUMNS_MENU_PADDING - COLUMNS_COLUMN_GAP)
                .max(20.0)
                * 0.5;
            let rtl = rw_i18n::is_rtl();
            for i in 0..count {
                let (row, col) = columns_category_row_col(&self.flyout.categories, i);
                let section_padding = if is_columns_builtin_category(&self.flyout.categories[i].id)
                {
                    0.0
                } else {
                    2.0 * COLUMNS_MENU_PADDING
                };
                let visual_col = if rtl { 1 - col } else { col };
                let x = categories.left()
                    + COLUMNS_MENU_PADDING
                    + visual_col as f32 * (col_w + COLUMNS_COLUMN_GAP);
                let y =
                    categories.top() + COLUMNS_MENU_PADDING + section_padding + row as f32 * row_h
                        - self.category_scroll;
                rects.push(Rect::from_min_size(pos2(x, y), vec2(col_w, row_h)));
            }
        } else if compact.active {
            let row_h = 36.0;
            for i in 0..count {
                rects.push(Rect::from_min_size(
                    categories.min + vec2(0.0, i as f32 * row_h - self.category_scroll),
                    vec2(categories.width(), row_h),
                ));
            }
        } else {
            let mut y = categories.top() - self.category_scroll;
            for i in 0..count {
                let row_h = self.category_row_height_at(i);
                rects.push(Rect::from_min_size(
                    pos2(categories.left(), y),
                    vec2(categories.width(), row_h),
                ));
                y += row_h;
            }
        }
        (rects, extension)
    }

    pub(crate) fn category_index_at(&self, categories: Rect, pointer: Pos2) -> Option<usize> {
        let (rects, extension) = self.category_rects(categories);
        if !categories.contains(pointer)
            || (extension.height() > 0.0 && pointer.y >= extension.top())
        {
            return None;
        }
        rects.iter().position(|r| r.contains(pointer))
    }

    pub(crate) fn selected_category_index(&self) -> Option<usize> {
        let effective_scroll = self.flyout_scroll_target.unwrap_or(self.flyout_scroll);
        // scratch-blocks/core/flyout_base.js:641-654 compares the rounded workspace position.
        let workspace_y = js_round(effective_scroll / START_SCALE);
        self.flyout
            .categories
            .iter()
            .rposition(|category| category.y <= workspace_y)
            .or((!self.flyout.categories.is_empty()).then_some(0))
    }

    fn clamp_scroll(&mut self, workspace: Rect, flyout: Rect, categories: Rect) {
        self.flyout_scroll = self.flyout_scroll.clamp(0.0, self.flyout_limit(flyout));
        self.flyout_scroll_x = self.flyout_scroll_x.clamp(0.0, self.flyout_x_limit(flyout));
        let compact = self
            .addon_settings
            .as_deref()
            .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
        let columns = self
            .addon_settings
            .as_deref()
            .is_some_and(|s| s.enabled("columns"));
        let (total_cat_h, ext_h) = if !self.options.show_extension_button {
            let total = if columns {
                columns_menu_height(&self.flyout.categories, compact)
            } else if compact.active {
                self.flyout.categories.len() as f32 * 36.0
            } else {
                (0..self.flyout.categories.len())
                    .map(|i| self.category_row_height_at(i))
                    .sum::<f32>()
            };
            (total, 0.0)
        } else if columns {
            (
                columns_menu_height(&self.flyout.categories, compact),
                columns_footer_height(&self.flyout.categories),
            )
        } else if compact.active {
            (
                self.flyout.categories.len() as f32 * 36.0,
                compact.toolbox_ext_btn_height,
            )
        } else {
            (
                (0..self.flyout.categories.len())
                    .map(|i| self.category_row_height_at(i))
                    .sum::<f32>(),
                EXTENSION_HEIGHT,
            )
        };
        self.category_scroll = self.category_scroll.clamp(
            0.0,
            (total_cat_h - (categories.height() - ext_h).max(0.0)).max(0.0),
        );
        let (min, max) = self.pan_limits(workspace);
        self.pan = self.pan.clamp(min, max);
    }

    fn pan_limits(&self, rect: Rect) -> (Vec2, Vec2) {
        // Scratch Blocks includes the bounds of free workspace comments along with
        // scripts (scratch-blocks/core/workspace_svg.js:1477-1510).
        let bounds = self
            .workspace
            .comments
            .values()
            .filter(|c| c.block.is_none())
            .map(comment_rect)
            .fold(self.layout.bounds.unwrap_or(Rect::NOTHING), Rect::union);
        let bounds = if bounds == Rect::NOTHING {
            Rect::from_pos(Pos2::ZERO)
        } else {
            bounds
        };
        let (min, max) = scroll_limits(bounds * self.zoom, workspace_view_size(rect));
        (
            min - self.hide_flyout_origin_offset,
            max - self.hide_flyout_origin_offset,
        )
    }

    fn flyout_x_limit(&self, flyout: Rect) -> f32 {
        if rw_i18n::is_rtl() {
            return 0.0;
        }
        let view_width = toolbox::flyout_clip(flyout).width();
        (self.flyout.scroll_content_width() - view_width).max(0.0)
    }

    pub(super) fn scrollbars(&self, workspace: Rect, flyout: Rect) -> Vec<Scrollbar> {
        let rtl = rw_i18n::is_rtl();
        let mut bars = Vec::new();
        let thickness = scrollbar_thickness();
        let (min, max) = self.pan_limits(workspace);
        let view = Rect::from_min_size(workspace.min, workspace_view_size(workspace));
        let content = view.size() + (max - min);
        let scroll = max - self.pan;
        for horizontal in [true, false] {
            if let Some(bar) =
                Scrollbar::new(view, horizontal, true, rtl, thickness, content, scroll)
            {
                bars.push(bar);
            }
        }
        if self.options.show_flyout && flyout.is_positive() {
            // scratch-blocks/core/flyout_vertical.js:247-252,269-279.
            // The clip supplies the metric sizes. The scrollbar starts at absoluteTop.
            let clip = toolbox::flyout_clip(flyout);
            let view = clip.translate(vec2(0.0, toolbox::FLYOUT_SCROLLBAR_PADDING));
            let content_height = self.flyout.scroll_content_height(view.height());
            // 本家のパレットには横スクロールバーがないため、縦だけ出す。
            if let Some(bar) = Scrollbar::new(
                view,
                false,
                false,
                rtl,
                thickness,
                vec2(view.width(), content_height),
                vec2(0.0, self.flyout_scroll),
            ) {
                bars.push(bar);
            }
        }
        bars
    }

    pub(super) fn scrollbar_at(
        &self,
        workspace: Rect,
        flyout: Rect,
        pointer: Pos2,
    ) -> Option<Scrollbar> {
        // The flyout scrollbar is above the main pair (scratch-blocks/core/css.js:753-759).
        self.scrollbars(workspace, flyout)
            .into_iter()
            .rev()
            .find(|bar| self.scrollbar_track(bar).contains(pointer))
    }

    pub(super) fn scrollbar_track(&self, bar: &Scrollbar) -> Rect {
        if bar.flyout {
            self.visible_flyout(bar.track)
        } else {
            bar.track
        }
    }

    fn scroll_from_handle(&mut self, workspace: Rect, bar: &Scrollbar, position: f32) {
        let scroll = bar.scroll_for_position(position);
        if bar.flyout {
            if bar.horizontal {
                self.flyout_scroll_x = scroll;
            } else {
                // scratch-blocks/core/flyout_vertical.js:291-301.
                self.flyout_scroll = scroll;
            }
        } else {
            // scratch-blocks/core/workspace_svg.js:2165-2176.
            let (_, max) = self.pan_limits(workspace);
            if bar.horizontal {
                self.pan.x = max.x - scroll;
            } else {
                self.pan.y = max.y - scroll;
            }
        }
    }
}

/// Reserve at least half a viewport around the blocks, as Scratch Blocks does.
pub(super) fn scroll_limits(bounds: Rect, view: Vec2) -> (Vec2, Vec2) {
    let lo = bounds.min.to_vec2();
    let hi = bounds.max.to_vec2();
    let content_lo = (lo - view / 2.0).min(hi - view);
    let content_hi = (hi + view / 2.0).max(lo + view);
    (view - content_hi, -content_lo)
}

pub(super) const EXTENSION_HEIGHT: f32 = 54.0;
pub(super) const CATEGORY_ROW: f32 = 46.0;
// scratch-gui/src/addons/addons/columns/style.css:9,10,28,29,35 (1rem = 16px)
pub(super) const COLUMNS_MENU_PADDING: f32 = 4.0; // 0.25rem (.scratchCategoryMenu padding)
pub(super) const COLUMNS_COLUMN_GAP: f32 = 8.0; // 0.5rem (.scratchCategoryMenu column-gap)
pub(super) const COLUMNS_ITEM_PADDING: f32 = 4.0; // 0.25rem (.scratchCategoryMenuItem padding)
pub(super) const COLUMNS_ITEM_RADIUS: f32 = 14.0; // 0.875rem (.scratchCategoryMenuItem border-radius)
pub(super) const COLUMNS_BUBBLE_GAP: f32 = 8.0; // 0.5rem (.scratchCategoryItemBubble margin-inline-end)

/// Built-in categories that stay in `.scratchCategoryMenu` (`columns: 2`, column-major)
/// while extension categories move to `.scratchCategorySecondMenu` (`grid-template-columns: repeat(2, 1fr)`).
/// Source: scratch-gui/src/addons/addons/columns/userscript.js:89-120.
pub(super) fn is_columns_builtin_category(id: &str) -> bool {
    matches!(
        id,
        "motion"
            | "looks"
            | "sound"
            | "events"
            | "control"
            | "sensing"
            | "operators"
            | "variables"
            | "lists"
            | "myBlocks"
    )
}

/// Row height for a 2-column category item: bubble height (`1.25rem` = 20px,
/// scratch-blocks/core/css.js:1345-1346; or compact bubble) + `2 * 0.25rem` padding
/// (scratch-gui/src/addons/addons/columns/style.css:28).
pub(super) fn columns_row_height(compact: rw_addons::theme::CompactMetrics) -> f32 {
    compact.toolbox_bubble_size + 2.0 * COLUMNS_ITEM_PADDING
}

// blocks/blocks.css:45 adds a 1px bottom border to the toolbox's offsetHeight.
pub(super) const COLUMNS_BORDER: f32 = 1.0;

pub(super) fn columns_footer_height(categories: &[toolbox::Category]) -> f32 {
    // columns/style.css:13-22 reserves 2rem with an empty second menu and 2.25rem
    // with extensions. editor-compact/userstyle.css excludes columns from its button override.
    let padding = if categories
        .iter()
        .all(|c| is_columns_builtin_category(&c.id))
    {
        32.0
    } else {
        36.0
    };
    padding + COLUMNS_BORDER
}

pub(super) fn columns_menu_height(
    categories: &[toolbox::Category],
    compact: rw_addons::theme::CompactMetrics,
) -> f32 {
    // columns/style.css:7-22 gives the extension grid the same top padding as
    // the primary menu, with its bottom padding accounted for by the footer.
    let extension_padding = if categories
        .iter()
        .all(|c| is_columns_builtin_category(&c.id))
    {
        0.0
    } else {
        COLUMNS_MENU_PADDING
    };
    columns_total_rows(categories) as f32 * columns_row_height(compact)
        + 2.0 * COLUMNS_MENU_PADDING
        + extension_padding
}

pub(super) fn columns_button_rect(categories: Rect, rtl: bool) -> Rect {
    // columns/style.css:40-49 (8px inline margin, 292×26 content box).
    // gui.css:247 and blocks.css:43-61 give the button and toolbox 1px borders.
    // The button is positioned in the tab panel, one pixel outside the injection SVG.
    let width = 294.0_f32.min((categories.width() - 16.0).max(0.0));
    let x = if rtl {
        categories.right() + COLUMNS_BORDER - 8.0 - width
    } else {
        categories.left() - COLUMNS_BORDER + 8.0
    };
    // columns/userscript.js sets the top to toolbox offsetHeight minus 33px.
    let y = categories.bottom() - COLUMNS_BORDER - 33.0;
    Rect::from_min_size(pos2(x, y), vec2(width, 28.0))
}

/// Compute `(row, col)` for category `index` in `columns` addon mode:
/// built-in categories fill column-major (`columns: 2`), and extension categories fill
/// row-major in the 2-column grid beneath them (columns/style.css:8,15-16, userscript.js:89-120).
pub(super) fn columns_category_row_col(
    categories: &[toolbox::Category],
    index: usize,
) -> (usize, usize) {
    let builtin_count = categories
        .iter()
        .filter(|c| is_columns_builtin_category(&c.id))
        .count();
    let builtin_rows = builtin_count.div_ceil(2);
    if categories
        .get(index)
        .is_some_and(|c| is_columns_builtin_category(&c.id))
    {
        let pos = categories[..index]
            .iter()
            .filter(|c| is_columns_builtin_category(&c.id))
            .count();
        let rows = builtin_rows.max(1);
        (pos % rows, pos / rows)
    } else {
        let ext_pos = categories[..index]
            .iter()
            .filter(|c| !is_columns_builtin_category(&c.id))
            .count();
        (builtin_rows + ext_pos / 2, ext_pos % 2)
    }
}

pub(super) fn columns_total_rows(categories: &[toolbox::Category]) -> usize {
    let builtin_count = categories
        .iter()
        .filter(|c| is_columns_builtin_category(&c.id))
        .count();
    let ext_count = categories.len().saturating_sub(builtin_count);
    builtin_count.div_ceil(2) + ext_count.div_ceil(2)
}

pub(super) struct Scrollbar {
    pub track: Rect,
    pub handle: Rect,
    pub horizontal: bool,
    pub flyout: bool,
    content_length: f32,
}

impl Scrollbar {
    fn new(
        view: Rect,
        horizontal: bool,
        paired: bool,
        rtl: bool,
        thickness: f32,
        content: Vec2,
        scroll: Vec2,
    ) -> Option<Self> {
        // scratch-blocks/core/scrollbar.js:478-494,547-561.
        let corner = if paired { thickness } else { 0.0 };
        let track = if horizontal {
            let x = view.left() + 0.5 + if rtl { corner } else { 0.0 };
            let y = view.bottom() - thickness - 0.5;
            Rect::from_min_size(
                pos2(x, y),
                vec2((view.width() - 1.0 - corner).max(0.0), thickness),
            )
        } else {
            let x = if rtl {
                view.left() + 0.5
            } else {
                view.right() - thickness - 0.5
            };
            let y = view.top() + 0.5;
            Rect::from_min_size(
                pos2(x, y),
                vec2(thickness, (view.height() - 1.0 - corner).max(0.0)),
            )
        };
        let axis = |v: Vec2| if horizontal { v.x } else { v.y };
        let extent = axis(track.size());
        let content_length = axis(content);
        // Paired tracks stay visible. Unpaired tracks hide when their content fits
        // (scratch-blocks/core/scrollbar.js:508-513,575-578). A zero-sized SVG has no ink or hit area.
        if extent == 0.0 || (!paired && extent >= content_length) {
            return None;
        }
        Some(Self::for_track(
            track,
            horizontal,
            !paired,
            content_length,
            axis(view.size()),
            axis(scroll),
        ))
    }

    pub(super) fn for_track(
        track: Rect,
        horizontal: bool,
        flyout: bool,
        content_length: f32,
        view: f32,
        scroll: f32,
    ) -> Self {
        let (extent, thickness) = if horizontal {
            (track.width(), track.height())
        } else {
            (track.height(), track.width())
        };
        let ratio = extent / content_length;
        let ratio = if ratio.is_finite() { ratio } else { 0.0 };
        // scratch-blocks/core/scrollbar.js:515-526,580-591,824-830.
        let size = (view * ratio).max(0.0);
        let start = constrain_handle(scroll * ratio, extent, size);
        let inset = SCROLLBAR_HANDLE_INSET / 2.0;
        // scratch-blocks/core/scrollbar.js:218-235.
        let handle = if horizontal {
            Rect::from_min_size(
                track.min + vec2(start, inset),
                vec2(size, thickness - SCROLLBAR_HANDLE_INSET),
            )
        } else {
            Rect::from_min_size(
                track.min + vec2(inset, start),
                vec2(thickness - SCROLLBAR_HANDLE_INSET, size),
            )
        };
        Self {
            track,
            handle,
            horizontal,
            flyout,
            content_length,
        }
    }

    fn axis(&self, v: Vec2) -> f32 {
        if self.horizontal { v.x } else { v.y }
    }

    pub(super) fn handle_clip(&self) -> Rect {
        // The handle is inside the outer SVG whose dimension is the track extent
        // (scratch-blocks/core/scrollbar.js:380-383,614-627).
        self.handle.intersect(self.track)
    }

    fn handle_position(&self) -> f32 {
        self.axis(self.handle.min - self.track.min)
    }

    fn page_toward(&self, mouse: f32) -> f32 {
        // scratch-blocks/core/scrollbar.js:714-725.
        let start = self.axis(self.handle.min.to_vec2());
        let length = self.axis(self.handle.size());
        let page = length * 0.95;
        let step = if mouse <= start {
            -page
        } else if mouse >= start + length {
            page
        } else {
            0.0
        };
        self.handle_position() + step
    }

    fn scroll_for_position(&self, position: f32) -> f32 {
        // scratch-blocks/core/scrollbar.js:824-848.
        let extent = self.axis(self.track.size());
        let position = constrain_handle(position, extent, self.axis(self.handle.size()));
        (position / extent) * self.content_length
    }

    pub(super) fn corner_radius(&self) -> f32 {
        let thickness = if self.horizontal {
            self.track.height()
        } else {
            self.track.width()
        };
        ((thickness - SCROLLBAR_HANDLE_INSET) / 2.0).floor() // scratch-blocks/core/scrollbar.js:619
    }

    pub(super) fn color(palette: Palette, hover: bool) -> Color32 {
        // Both scrollbar SVGs are siblings of their workspace SVG (scratch-blocks/core/scrollbar.js:614-628).
        // The background and pair's corner rect are transparent (core/scrollbar.js:50-58,
        // core/css.js:766-768). Hovering either the handle or background selects scrollbarHover.
        palette.get(if hover { "scrollbarHover" } else { "scrollbar" }) // core/css.js:770-777
    }
}

fn constrain_handle(position: f32, extent: f32, length: f32) -> f32 {
    // scratch-blocks/core/scrollbar.js:824-830.
    position.max(0.0).min((extent - length).max(0.0))
}

fn workspace_view_size(rect: Rect) -> Vec2 {
    // scratch-blocks/core/blockly.js:130-134,165-173 reads integer offsetWidth/offsetHeight.
    vec2(js_round(rect.width()), js_round(rect.height()))
}

const SCROLLBAR_HANDLE_INSET: f32 = 5.0; // scratch-blocks/core/scrollbar.js:218-235

fn scrollbar_thickness() -> f32 {
    // scratch-blocks/core/scrollbar.js:301-304 (CSS pixels, independent of DPR).
    #[cfg(target_arch = "wasm32")]
    if TOUCH_ENABLED.with(|enabled| *enabled) {
        return 14.0;
    }
    11.0
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    // Closure's goog/events/browserfeature.js:79-86 (google-closure-library 20190301.0.0,
    // pinned by reference/scratch-blocks/package.json).
    static TOUCH_ENABLED: bool = {
        use js_sys::Reflect;
        use wasm_bindgen::JsValue;
        let get = |object: &JsValue, key: &str| {
            Reflect::get(object, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
        };
        let has_touch = |object: &JsValue| {
            Reflect::has(object, &JsValue::from_str("ontouchstart")).unwrap_or(false)
        };
        let global = js_sys::global();
        let root = get(&get(&global, "document"), "documentElement");
        let navigator = get(&global, "navigator");
        has_touch(&global)
            || has_touch(&root)
            || get(&navigator, "maxTouchPoints").is_truthy()
            || get(&navigator, "msMaxTouchPoints").is_truthy()
    };
}

const ZOOM_ICON_SIZE: f32 = 36.0; // scratch-blocks/core/zoom_controls.js:68
const ZOOM_ICON_GAP: f32 = 8.0; // scratch-blocks/core/zoom_controls.js:82
const ZOOM_MARGIN_BOTTOM: f32 = 12.0; // scratch-blocks/core/zoom_controls.js:89
const ZOOM_MARGIN_SIDE: f32 = 12.0; // scratch-blocks/core/zoom_controls.js:96
const ZOOM_GROUP_HEIGHT: f32 = 3.0 * ZOOM_ICON_SIZE + 2.0 * ZOOM_ICON_GAP; // scratch-blocks/core/zoom_controls.js:75,207-209,244-246,283-285

impl Editor {
    pub(super) fn zoom_button_rects(&self) -> [Rect; 3] {
        // scratch-gui/src/addons/addons/custom-zoom/style.css:9-14 translates each image in +X.
        let slide = (1.0 - self.zoom_controls_alpha) * 80.0;
        zoom_buttons(
            self.scroll_view_rect,
            rw_i18n::is_rtl(),
            scrollbar_thickness(),
            slide,
        )
    }
}

fn zoom_buttons(view: Rect, rtl: bool, scrollbar: f32, slide: f32) -> [Rect; 3] {
    // The SVG dimensions come from offsetWidth/offsetHeight (scratch-blocks/core/blockly.js:165-173).
    // The vertical toolbox is at the start edge, so the opposite edge is shared with the SVG
    // (core/options.js:78-96, core/workspace_svg.js:2102-2126).
    let side = ZOOM_MARGIN_SIDE + scrollbar;
    let x = if rtl {
        view.left() + side
    } else {
        view.left() + js_round(view.width()) - ZOOM_ICON_SIZE - side
    };
    // core/workspace_svg.js:463-468 passes scrollbar thickness as the initial bottom offset.
    // core/zoom_controls.js:137-139,163-185 adds the controls' own margins.
    let y =
        view.top() + js_round(view.height()) - ZOOM_GROUP_HEIGHT - ZOOM_MARGIN_BOTTOM - scrollbar;
    core::array::from_fn(|i| {
        let min = pos2(x + slide, y + i as f32 * (ZOOM_ICON_SIZE + ZOOM_ICON_GAP));
        Rect::from_min_size(min, Vec2::splat(ZOOM_ICON_SIZE))
    })
}

pub(super) fn comment_rect(comment: &model::Comment) -> Rect {
    let size = if comment.minimized {
        vec2(200.0, 32.0)
    } else {
        comment.size.max(vec2(64.0, 54.0))
    };
    Rect::from_min_size(comment.at, size)
}

pub(super) fn comment_header(comment: &model::Comment) -> Rect {
    Rect::from_min_size(comment.at, vec2(comment_rect(comment).width(), 32.0))
}

pub(super) fn comment_body(comment: &model::Comment) -> Rect {
    let rect = comment_rect(comment);
    Rect::from_min_max(pos2(rect.left(), rect.top() + 32.0), rect.max)
}

fn comment_resize(comment: &model::Comment) -> Rect {
    let corner = comment_rect(comment).right_bottom();
    Rect::from_min_max(corner - Vec2::splat(16.0), corner + Vec2::splat(4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_wheel_matches_scratch_steps_without_residual_motion() {
        let mut input = egui::InputState::default();
        let wheel = |unit, delta, modifiers| egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        };
        input.events.push(wheel(
            egui::MouseWheelUnit::Point,
            vec2(0.0, 50.0),
            egui::Modifiers::CTRL,
        ));
        input.events.push(wheel(
            egui::MouseWheelUnit::Line,
            vec2(0.0, -2.0),
            egui::Modifiers::SHIFT,
        ));
        assert_eq!(wheel_input(&input, 1.2), (vec2(-30.0, 0.0), 1.2, true));
        input.events.clear();
        input.smooth_scroll_delta = vec2(0.0, -21.0);
        assert_eq!(wheel_input(&input, 1.2), (Vec2::ZERO, 1.0, false));
    }

    #[test]
    fn paired_scrollbars_leave_the_corner_in_ltr_and_rtl() {
        // scratch-blocks/core/scrollbar.js:50-58,128-138,218-235,301-304,478-526,547-591,619-626.
        let view = Rect::from_min_size(pos2(60.0, 90.0), vec2(212.0, 112.0));
        let content = view.size() * 2.0;
        for (rtl, thickness, horizontal_x, vertical_x, length) in [
            (false, 11.0, 60.5, 260.5, 200.0),
            (true, 11.0, 71.5, 60.5, 200.0),
            (true, 14.0, 74.5, 60.5, 197.0),
        ] {
            let horizontal =
                Scrollbar::new(view, true, true, rtl, thickness, content, Vec2::ZERO).unwrap();
            let vertical =
                Scrollbar::new(view, false, true, rtl, thickness, content, Vec2::ZERO).unwrap();
            assert_eq!(horizontal.track.min, pos2(horizontal_x, 201.5 - thickness));
            assert_eq!(vertical.track.min, pos2(vertical_x, 90.5));
            assert_eq!(horizontal.track.size(), vec2(length, thickness));
            assert_eq!(vertical.track.bottom(), horizontal.track.top());
            if rtl {
                assert_eq!(vertical.track.right(), horizontal.track.left());
            } else {
                assert_eq!(vertical.track.left(), horizontal.track.right());
            }
            assert_eq!(
                horizontal.handle.size(),
                vec2(length / 2.0, thickness - 5.0)
            );
            assert_eq!(horizontal.handle.top(), horizontal.track.top() + 2.5);
            assert_eq!(vertical.handle.left(), vertical.track.left() + 2.5);
            assert_eq!(
                horizontal.corner_radius(),
                if thickness == 14.0 { 4.0 } else { 3.0 }
            );
        }
    }

    #[test]
    fn unpaired_scrollbar_visibility_clamping_and_page_steps_match_svg_metrics() {
        // scratch-blocks/core/scrollbar.js:547-591,714-731,824-848.
        let view = Rect::from_min_size(pos2(60.0, 92.0), vec2(248.0, 101.0));
        let flyout = |content, scroll| {
            Scrollbar::new(
                view,
                false,
                false,
                false,
                11.0,
                vec2(248.0, content),
                vec2(0.0, scroll),
            )
        };
        assert!(flyout(100.0, 0.0).is_none());
        let clipped = flyout(100.5, f32::INFINITY).unwrap();
        assert!(clipped.handle.height() > clipped.track.height());
        assert_eq!(clipped.handle_clip().height(), clipped.track.height());
        assert_eq!(clipped.handle_position(), 0.0);

        let thumb = flyout(10_100.0, 5050.0).unwrap();
        assert_eq!(thumb.track.min, pos2(296.5, 92.5));
        assert_eq!(thumb.track.height(), 100.0);
        assert_eq!(thumb.handle.size(), vec2(6.0, 1.0));
        assert_eq!(thumb.handle_position(), 50.0);
        assert_eq!(thumb.page_toward(thumb.track.top()), 49.05);
        assert_eq!(thumb.page_toward(thumb.track.bottom()), 50.95);
        assert_eq!(thumb.scroll_for_position(50.0), 5050.0);
        assert_eq!(thumb.scroll_for_position(f32::NAN), 0.0);
        assert_eq!(thumb.scroll_for_position(f32::INFINITY), 9999.0);
    }

    #[test]
    fn scrollbar_colors_follow_gui_mode_and_high_contrast_inheritance() {
        // scratch-gui/src/lib/themes/blocks/three.js:84-85,
        // lib/themes/gui/dark.js:56 and lib/themes/index.js:49-54,116-122.
        for (mode, high_contrast, normal) in [
            (
                rw_theme::Mode::Light,
                false,
                Color32::from_rgb(0xce, 0xcd, 0xce),
            ),
            (
                rw_theme::Mode::Light,
                true,
                Color32::from_rgb(0xce, 0xcd, 0xce),
            ),
            (rw_theme::Mode::Dark, false, Color32::from_gray(0x66)),
            (rw_theme::Mode::Dark, true, Color32::from_gray(0x66)),
        ] {
            let theme = Theme {
                mode,
                ..Theme::default()
            };
            let palette = Palette::new(&theme, false, high_contrast);
            assert_eq!(Scrollbar::color(palette, false), normal);
            assert_eq!(
                Scrollbar::color(palette, true),
                Color32::from_rgb(0xce, 0xcd, 0xce)
            );
        }
    }

    #[test]
    fn zoom_rects_follow_svg_metrics_in_css_pixels() {
        // scratch-blocks/core/zoom_controls.js:68-96,137-139,163-185,207-285.
        // Canonical editor outer rect is [0,92]..[782,686]; the SVG origin is inset by 1px.
        let view = Rect::from_min_max(pos2(61.0, 93.0), pos2(783.0, 687.0));
        let canonical = zoom_buttons(view, false, 11.0, 0.0);
        assert_eq!(
            canonical.map(|r| r.min),
            [pos2(724.0, 540.0), pos2(724.0, 584.0), pos2(724.0, 628.0),]
        );
        assert_eq!(canonical.map(|r| r.size()), [vec2(36.0, 36.0); 3]);
        // offsetHeight rounds to the nearest CSS pixel. Touch moves the group inward by 3px
        // on both axes (core/blockly.js:165-173, core/scrollbar.js:301-304).
        let resized = Rect::from_min_size(view.min, vec2(721.75, 400.6));
        assert_eq!(
            zoom_buttons(resized, false, 14.0, 0.0)[0].min,
            pos2(721.0, 344.0)
        );
        assert_eq!(
            zoom_buttons(resized, true, 14.0, 0.0)[0].min,
            pos2(87.0, 344.0)
        );
        assert_eq!(
            zoom_buttons(resized, true, 14.0, 80.0)[0].min,
            pos2(167.0, 344.0)
        );
    }
}
