//! `components/sprite-selector/sprite-list.jsx`。
//!
//! 5 列のスプライトタイル。ドラッグで並べ替え（`reorderTarget` / `folders`）、
//! 右クリックで複製 / 書き出し / 削除 / フォルダ操作。

use std::{collections::HashSet, ops::Range, sync::Arc};

use egui::{Color32, DragAndDrop, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use rw_addons::folders::{self, DisplayItem};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, ConfirmRequest};
use rw_theme::Theme;

use super::folders_ui::{self, FolderTargetKind};
use super::selector_item::{self, ItemOptions};
use super::widgets::{self, MenuResult, json_string, raw};
use super::{ContextMenuItem, thumbnails};

const MARGIN: f32 = 4.0; // `sprite-selector.css:37` `margin: calc($space / 2)`, $space = 0.5rem = 8px
const TILE_HEIGHT: f32 = 64.0; // `sprite-selector.css:36` `min-height: 4rem` = 64px
const SPRITES_PER_ROW: f32 = 5.0; // `css/units.css:6` `$sprites-per-row: 5`
const MIN_TILE_W: f32 = 64.0; // `sprite-selector.css:35` `min-width: 4rem`
const MAX_TILE_W: f32 = 96.0; // `sprite-selector.css:34` `max-width: 6rem`
const ROW_HEIGHT: f32 = TILE_HEIGHT + MARGIN * 2.0;

/// `.placeholder > .sprite { background: black; filter: opacity(15%) brightness(0%) }`
/// (`sprite-selector.css:124-127`): 15% of 255, `round(0.15 * 255) = 38`.
const PLACEHOLDER_ALPHA: u8 = 38;

/// Persistent-data key holding the `search-sprites` query.
///
/// A stable id (not a scoped `make_persistent_id`) so the addon runtime can clear it when the
/// editor re-mounts after leaving the player (search-sprites/userscript.js:54-65).
pub fn search_sprites_id() -> egui::Id {
    egui::Id::unique("rw_sprite_list_search_query")
}

#[derive(Clone, Default)]
struct ScrollState {
    offset: f32,
}

#[derive(Clone, Default)]
struct DragState {
    from_display: usize,
    active: bool,
    pos: Pos2,
}

#[derive(Clone)]
struct PendingBackpackConfirm {
    request_id: u64,
    sprite_ids: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    list_rect: Rect,
    sprite_indices: &[usize],
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    drop_targets: &mut Vec<(String, [f32; 4])>,
    mut sprite_props: Option<&mut bool>,
) {
    if list_rect.width() <= 0.0 || list_rect.height() <= 0.0 {
        return;
    }
    let settings = rw_addons::Addons::settings_for(ui.ctx());
    let folders_enabled = settings
        .as_deref()
        .is_some_and(|settings| settings.enabled("folders"));
    // search-sprites/userscript.js:54-65 re-mounts the box and calls `reset()` on every
    // editor mount after the player; a frame-stable id lets `Addons`/`App` clear it.
    let search_id = search_sprites_id();
    let search_enabled = settings
        .as_deref()
        .is_some_and(|settings| settings.enabled("search-sprites"));
    let search = search_enabled.then(|| {
        let font = sprite_search_font();
        // search-sprites/search-bar.css:7-15 leaves the native input line height at normal.
        let line_height = rw_theme::text::measure(ui.ctx(), "Mg", font).y;
        (font, search_height(line_height))
    });
    let query = if search_enabled {
        ui.data(|data| data.get_temp::<String>(search_id))
            .unwrap_or_default()
    } else {
        ui.data_mut(|data| data.remove::<String>(search_id));
        String::new()
    };
    let query = query.to_lowercase();
    let selected_folder = state
        .editing()
        .filter(|target| !target.is_stage)
        .and_then(|target| folders::split_name(&target.name).0)
        .map(ToOwned::to_owned);

    let pane_id = ui.make_persistent_id("rw_folders_sprites");
    let mut pane = folders_ui::load_pane_state(
        ui,
        pane_id,
        state.thumbnail_project_gen,
        state.editing_target.as_deref(),
        selected_folder.as_deref(),
    );
    folders_ui::poll_folder_prompt(state, &mut pane, rt);

    // Handle backpack folder drop confirmation if user dragged a folder onto Backpack.
    let bp_confirm_id = ui.make_persistent_id("rw_backpack_folder_confirm_req");
    if let Some((_folder_name, sprite_ids)) = crate::backpack::take_pending_folder_save(ui.ctx()) {
        // Scratch Addons addons/folders/userscript.js:1275 confirms with an empty title and
        // `msg("confirm-backpack-folder")` (addons-l10n/en.json: "Save entire folder to backpack?").
        let message = rw_i18n::addon_msg_or(
            "folders/confirm-backpack-folder",
            "Save entire folder to backpack?",
        )
        .to_owned();
        let req_id = state.modals.request_confirm(ConfirmRequest {
            id: 0,
            // Scratch's `confirm` draws no title for an empty string (api.js `createDialog`).
            title: String::new(),
            message,
            confirm_label: rw_i18n::t("gui.prompt.ok", "OK"),
            danger: false,
        });
        ui.data_mut(|d| {
            d.insert_temp(
                bp_confirm_id,
                PendingBackpackConfirm {
                    request_id: req_id,
                    sprite_ids,
                },
            )
        });
    }
    if let Some(pending) = ui.data(|d| d.get_temp::<PendingBackpackConfirm>(bp_confirm_id)) {
        if let Some(outcome) = state.modals.take_confirm_result() {
            if outcome.id == pending.request_id {
                if outcome.confirmed {
                    crate::backpack::save_sprites(ui.ctx(), &pending.sprite_ids);
                }
                ui.data_mut(|d| d.remove::<PendingBackpackConfirm>(bp_confirm_id));
            }
        } else if !state.modals.is_open(rw_core::ModalKind::Confirm) {
            ui.data_mut(|d| d.remove::<PendingBackpackConfirm>(bp_confirm_id));
        }
    }

    let selected = state.editing_target.as_deref();
    let sprite_at = |index: usize| {
        sprite_indices
            .get(index)
            .and_then(|&i| state.targets.get(i))
    };
    let layout = display_layout(
        ui,
        sprite_indices,
        state,
        settings.as_deref(),
        &pane.open_folders,
        query,
    );
    let display_items = &layout.items;
    let all_folders = &layout.folders;
    let visible = &layout.filtered;
    let display_index = |index| visible.get(index);
    let count = visible.len(display_items.len());

    let scroll_id = ui.make_persistent_id("sprite_list_scroll");
    let drag_id = ui.make_persistent_id("sprite_list_drag");
    let menu_id = egui::Id::unique("rw_sprite_context_menu");

    // `.items-wrapper` content box (`sprite-selector.css:62-70`): `100%` for the tile width is the
    // list width minus its 4px left and right padding.
    let content_w = list_rect.width() - MARGIN * 2.0;
    // `sprite-selector.css:33-35`: the tile is `width: calc((100% / $sprites-per-row) - $space)`
    // clamped by `min-width: 4rem` and `max-width: 6rem`. `$sprites-per-row` is the constant 5
    // (`css/units.css:6`), not the number of tiles that fit: a small-stage pane therefore renders
    // 64px tiles (the `4rem` floor) and wraps fewer per row instead of shrinking them further.
    let tile_w = (content_w / SPRITES_PER_ROW - MARGIN * 2.0).clamp(MIN_TILE_W, MAX_TILE_W);
    // `.items-wrapper` is `display: flex; flex-wrap: wrap` (`sprite-selector.css:62-65`), so a
    // tile occupies `tile_w` plus the 4px margins on both sides.
    let columns = ((content_w / (tile_w + MARGIN * 2.0)).floor() as usize).max(1);
    let step_x = tile_w + MARGIN * 2.0;
    let rows = count.div_ceil(columns);
    // `sprite-selector.css:67-70`: padding-top 4px, padding-bottom 8px.
    let search_h = search.map_or(0.0, |(_, height)| height);
    let content_h = search_h + MARGIN + rows as f32 * ROW_HEIGHT + 8.0;

    let mut scroll = ui
        .data(|d| d.get_temp::<ScrollState>(scroll_id))
        .unwrap_or_default();
    let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
    if hover_pos.is_some_and(|p| list_rect.contains(p)) && !state.modals.any_modal_open() {
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta != 0.0 {
            scroll.offset -= delta;
        }
    }
    let max_scroll = (content_h - list_rect.height()).max(0.0);
    scroll.offset = scroll.offset.clamp(0.0, max_scroll).round();
    ui.data_mut(|d| d.insert_temp(scroll_id, scroll.clone()));

    // search-sprites/userscript.js:61-63 puts the field immediately before the grid
    // inside .scroll-wrapper, which scrolls both (sprite-selector.css:45-56).
    let scroll_window = list_rect;
    let content_top = scroll_window.top() - scroll.offset;
    let grid_top = content_top + search_h;
    if let Some((font, height)) = search {
        let field = Rect::from_min_size(
            Pos2::new(scroll_window.left(), content_top),
            Vec2::new(scroll_window.width(), height),
        );
        if scroll_window.intersects(field) {
            ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
                ui.shrink_clip_rect(scroll_window);
                show_search(ui, field, search_id, theme, font);
            });
        }
    }
    let list_rect = Rect::from_min_max(
        Pos2::new(
            scroll_window.left(),
            grid_top.clamp(scroll_window.top(), scroll_window.bottom()),
        ),
        scroll_window.max,
    );
    let grid_offset = (list_rect.top() - grid_top).max(0.0);
    let visible_slots = visible_slots(count, columns, grid_offset, list_rect.height());
    // The host pops the newest queued job first. Submit prefetch work before
    // visible tiles and submit the visible tiles from bottom to top.
    let first_row = ((grid_offset - MARGIN) / ROW_HEIGHT).floor().max(0.0) as usize;
    let last_row = (((grid_offset + list_rect.height()) / ROW_HEIGHT)
        .ceil()
        .max(0.0) as usize)
        .min(rows);
    let first_visible = (first_row * columns).min(count);
    let end_visible = (last_row * columns).min(count);
    let prefetch_start = first_visible.saturating_sub(columns);
    let prefetch_end = ((last_row + 1) * columns).min(count);
    let requests = (prefetch_start..first_visible)
        .chain(end_visible..prefetch_end)
        .chain((first_visible..end_visible).rev());
    for index in requests {
        let display_item = &display_items[display_index(index)];
        match display_item {
            DisplayItem::Item { real_index, .. } => {
                if let Some(&target_idx) = sprite_indices.get(*real_index)
                    && let Some(target) = state.targets.get(target_idx)
                {
                    thumbnails::request_target_current(ui.ctx(), target, state, rt);
                }
            }
            DisplayItem::Folder {
                open: false,
                members,
                ..
            } => {
                for &member_idx in members.iter().take(4) {
                    if let Some(&target_idx) = sprite_indices.get(member_idx)
                        && let Some(target) = state.targets.get(target_idx)
                    {
                        thumbnails::request_target_current(ui.ctx(), target, state, rt);
                    }
                }
            }
            DisplayItem::Folder { open: true, .. } => {}
        }
    }

    let dragging_asset = DragAndDrop::payload::<crate::backpack::AssetSource>(ui.ctx());
    // `widgets::is_dragging_backpack_item` is true while a Backpack tile (costume / sound /
    // script / sprite) is being dragged out of the Backpack.
    let dragging_backpack = widgets::is_dragging_backpack_item(ui.ctx());
    let drag_pointer = ui
        .ctx()
        .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));
    let primary_released = ui
        .ctx()
        .input(|i| i.pointer.button_released(PointerButton::Primary));

    let painter = ui.painter().with_clip_rect(list_rect);
    // `.scroll-wrapper-dragging { background-color: $drop-highlight }` only applies while a
    // Backpack *sprite* is dragged (`sprite-list.jsx:38-42`, `sprite-selector.css:58-60`); block
    // drags and costume/sound drags keep `$ui-secondary` and only raise the tiles.
    let backpack_drop_tint =
        dragging_backpack && drag_pointer.is_some_and(|p| list_rect.contains(p));
    if backpack_drop_tint {
        painter.rect_filled(list_rect, 0.0, theme.drop_highlight);
    }
    // scratch-gui components/sprite-selector/sprite-list.jsx:57-69 also raises
    // the editing sprite for asset drags because self-sharing duplicates the asset.
    let asset_drag = dragging_asset.as_ref().is_some_and(|asset| {
        matches!(
            asset.kind,
            crate::backpack::Kind::Costume | crate::backpack::Kind::Sound
        )
    });
    let raise_for_asset = asset_drag || dragging_backpack;
    // The tiles are transparent cards over the pane's `$ui-secondary`
    // (`sprite-selector.css:10`), which is what an idle tile label is painted on. A drop tint
    // repaints the pane, so the label falls back to the grayscale painter while it is shown.
    let pane_background = (!backpack_drop_tint
        && !crate::drop_zones::DropZones::file_drag_hovering(ui.ctx(), list_rect))
    .then_some(theme.ui_secondary);
    let mut drag = ui
        .data(|d| d.get_temp::<DragState>(drag_id))
        .unwrap_or_default();

    let rtl = rw_i18n::is_rtl();
    // Sortable geometry. `sortable-hoc.jsx:39-49` snapshots every sortable wrapper's
    // `getBoundingClientRect()` when a drag starts and keeps using that snapshot until the drop,
    // so the slot under the pointer is always computed against the pre-drag grid.
    // (`sprite-list.jsx:86-95` maps the dragged item with flexbox `order: ordering.indexOf(index)`.)
    let tile_rect = |pos: usize| -> Rect {
        let col = pos % columns;
        let row = pos / columns;
        let x = if rtl {
            list_rect.right() - 2.0 * MARGIN - tile_w - col as f32 * step_x
        } else {
            list_rect.left() + 2.0 * MARGIN + col as f32 * step_x
        };
        let y = grid_top + 2.0 * MARGIN + row as f32 * ROW_HEIGHT;
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(tile_w, TILE_HEIGHT))
    };
    let mouse_over = |pos: Pos2| {
        list_rect
            .contains(pos)
            .then(|| grid_index_for_position(pos, count, columns, rtl, tile_rect))
            .flatten()
    };
    let drag_source_vis = drag
        .active
        .then(|| visible.position(drag.from_display, count))
        .flatten();
    let preview_drag = drag.active
        && drag_source_vis.is_some()
        && matches!(
            display_items.get(drag.from_display),
            Some(DisplayItem::Item { .. })
        );
    let dragging_folder = drag.active
        && matches!(
            display_items.get(drag.from_display),
            Some(DisplayItem::Folder { .. })
        );
    let hover_slot = drag
        .active
        .then(|| drag_pointer.and_then(mouse_over))
        .flatten();
    let moved = preview_drag
        .then(|| drag_source_vis.zip(hover_slot))
        .flatten();
    let source_slot = moved.map(|(_, target)| target).or(drag_source_vis);
    // The dragged tile continues receiving pointer input if its slot scrolls out of view.
    let extra = source_slot.filter(|pos| preview_drag && !visible_slots.contains(pos));
    let before = extra.filter(|pos| *pos < visible_slots.start);
    let after = extra.filter(|pos| *pos >= visible_slots.end);
    for pos in before.into_iter().chain(visible_slots).chain(after) {
        let vis_idx = reordered_index(pos, moved);
        let disp_idx = display_index(vis_idx);
        let display_item = &display_items[disp_idx];
        let rect = tile_rect(pos);
        let is_drag_source = preview_drag && drag_source_vis == Some(vis_idx);
        if !is_drag_source && (rect.bottom() < list_rect.top() || rect.top() > list_rect.bottom()) {
            continue;
        }

        match display_item {
            DisplayItem::Folder {
                name,
                occurrence,
                open,
                members,
            } => {
                let item_id = ui.make_persistent_id(("sprite_folder", name, occurrence));
                let details = folders_ui::folder_details(*open);
                let (thumbnail, collage) = if *open {
                    (Some(folders::folder_icon()), None)
                } else {
                    let mut slots = [None, None, None, None];
                    for (slot, &member_idx) in slots.iter_mut().zip(members.iter().take(4)) {
                        if let Some(sp) = sprite_at(member_idx) {
                            *slot = thumbnails::source(state, &sp.id, sp.current_costume);
                        }
                    }
                    (None, Some(slots))
                };
                let options = ItemOptions {
                    name,
                    details: Some(details),
                    number: None,
                    selected: false,
                    show_delete: false,
                    thumbnail,
                    placeholder: None,
                    // A folder always paints its icon or 2x2 collage.
                    has_preview: true,
                    background_tint: Some(folders::folder_color(name)),
                    collage,
                    thumbnail_backdrop: None,
                    thumbnail_checkerboard: false,
                    hover_fill: None,
                    pane_background,
                };
                let item = selector_item::draw(ui, &painter, rect, item_id, &options, theme);

                if item.response.secondary_clicked()
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                {
                    folders_ui::open_folder_context_menu(ui, menu_id, pos, name);
                }
                if item.response.drag_started_by(PointerButton::Primary) {
                    let ids: Vec<String> = members
                        .iter()
                        .filter_map(|&idx| sprite_at(idx).map(|s| s.id.clone()))
                        .collect();
                    crate::backpack::drag_sprite_folder(ui.ctx(), name, ids);
                    drag = DragState {
                        from_display: disp_idx,
                        active: true,
                        pos: rect.center(),
                    };
                }
                if item.response.dragged()
                    && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                {
                    drag.pos = p;
                    drag.active = true;
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                if item.response.drag_stopped()
                    && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                {
                    if !crate::backpack::is_drop_area(ui.ctx(), p)
                        && let Some(target_vis) = mouse_over(p)
                    {
                        let target_disp = display_index(target_vis);
                        if target_disp != drag.from_display
                            && let Some(plan) = folders::plan_reorder(
                                display_items,
                                sprite_indices.len(),
                                drag.from_display,
                                target_disp,
                            )
                        {
                            folders_ui::send_folder_reorder(
                                rt,
                                FolderTargetKind::Sprite,
                                None,
                                &plan,
                            );
                        }
                    }
                    drag.active = false;
                    widgets::clear_drag_preview(ui.ctx());
                }
                if item.response.clicked() && !item.response.dragged() {
                    if !pane.open_folders.remove(name) {
                        pane.open_folders.insert(name.clone());
                    }
                    ui.ctx().request_repaint();
                }

                // Folder tiles keep the pre-sortable preview: the folder itself is not moved by
                // `reorderTarget`, only handed to `folders::plan_reorder` on drop.
                if dragging_folder {
                    if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                        && mouse_over(p) == Some(vis_idx)
                    {
                        painter.rect_stroke(
                            rect.expand(2.0),
                            10.0,
                            Stroke::new(2.0, theme.looks_secondary),
                            StrokeKind::Outside,
                        );
                    }
                    if drag.from_display == disp_idx {
                        painter.rect_filled(rect, 8.0, theme.ui_black_transparent);
                    }
                }
            }
            DisplayItem::Item {
                real_index,
                label,
                in_folder,
            } => {
                let Some(sprite) = sprite_at(*real_index) else {
                    continue;
                };
                let item_id = ui.make_persistent_id(("sprite_tile", &sprite.id));
                // `sprite-list.jsx:86-95` / `sprite-selector.css:124-127`: the dragged tile is
                // replaced by a flat 15% black box at its target slot, so the gap shows where the
                // sprite will land. Everything inside (thumbnail, name, footer, border) turns
                // black at 15% because the filter applies to the whole tile.
                if is_drag_source {
                    let response = ui.interact(rect, item_id, Sense::CLICK | Sense::DRAG);
                    painter.rect_filled(rect, 8.0, Color32::from_black_alpha(PLACEHOLDER_ALPHA));
                    if response.dragged() {
                        drag.active = true;
                        if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                            drag.pos = p;
                        }
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    if response.drag_stopped() {
                        // `containers/target-pane.jsx:handleDrop`: `reorderTarget(index + 1,
                        // newIndex + 1)` (the stage is targets[0]); `sortable-hoc.jsx:151-168`
                        // computes `newIndex` from the pointer over the pre-drag boxes.
                        if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                            && !crate::backpack::is_drop_area(ui.ctx(), p)
                            && let Some(target_vis) = mouse_over(p)
                        {
                            let target_disp = display_index(target_vis);
                            if target_disp != drag.from_display {
                                if folders_enabled {
                                    if let Some(plan) = folders::plan_reorder(
                                        display_items,
                                        sprite_indices.len(),
                                        drag.from_display,
                                        target_disp,
                                    ) {
                                        folders_ui::send_folder_reorder(
                                            rt,
                                            FolderTargetKind::Sprite,
                                            None,
                                            &plan,
                                        );
                                    }
                                } else if let (
                                    Some(DisplayItem::Item {
                                        real_index: from_real,
                                        ..
                                    }),
                                    Some(DisplayItem::Item {
                                        real_index: to_real,
                                        ..
                                    }),
                                ) = (
                                    display_items.get(drag.from_display),
                                    display_items.get(target_disp),
                                ) && from_real != to_real
                                {
                                    // scratch-gui: ステージを数えないよう +1 した 1 始まりの index。
                                    rt.send(raw(
                                        "reorderTarget",
                                        format!("[{},{}]", from_real + 1, to_real + 1),
                                    ));
                                }
                            }
                        }
                        drag.active = false;
                        widgets::clear_drag_preview(ui.ctx());
                        ui.ctx().request_repaint();
                    }
                    continue;
                }
                let is_selected = selected == Some(sprite.id.as_str());
                // reference/scratch-gui/src/components/sprite-selector/sprite-list.jsx:51–67.
                let received_glow = widgets::received_blocks_glow_alpha(ui.ctx(), &sprite.id);
                let is_raised = raise_for_asset
                    || (state.dragging_block && !is_selected && received_glow.is_none());
                let visible_rect = rect.intersect(painter.clip_rect());
                let raised_hovered = is_raised
                    && widgets::target_hovered(ui.ctx().pointer_hover_pos(), visible_rect);
                let angle = widgets::sprite_wiggle_angle(ui.ctx(), item_id, raised_hovered);
                let scale_progress = ui.ctx().animate_bool_with_time_and_easing(
                    item_id.with("raised-hover-scale"),
                    raised_hovered,
                    0.25, // reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:88–95
                    rw_theme::css_ease,
                );
                let paint_start = (scale_progress > 0.0 || angle != 0.0)
                    .then(|| widgets::target_paint_start(&painter));
                // `.raised { transition: all 0.25s ease }` (sprite-selector.css:88-91) fades the
                // `$drop-highlight` tile background in / out over 250ms.
                let raised_alpha = ui.ctx().animate_bool_with_time_and_easing(
                    item_id.with("raised"),
                    is_raised,
                    0.25,
                    super::action_menu::css_ease,
                );
                if let Some(alpha) = received_glow {
                    // WP-3B: `.receivedBlocks` 250ms `0 0 10px #7fff1e` glow
                    // (scratch-gui components/sprite-selector/sprite-selector.css:114-122).
                    let glow_painter = ui.painter().with_clip_rect(list_rect.expand(12.0));
                    widgets::paint_received_blocks_glow(
                        &glow_painter,
                        rect,
                        egui::CornerRadius::same(8),
                        alpha,
                    );
                }
                let thumbnail = thumbnails::source(state, &sprite.id, sprite.current_costume);
                let options = ItemOptions {
                    name: label,
                    details: None,
                    number: None,
                    selected: is_selected,
                    show_delete: settings.as_deref().is_none_or(|settings| {
                        settings.show_asset_delete(rw_addons::theme::AssetKind::Sprite)
                    }),
                    thumbnail,
                    placeholder: None,
                    // `.sprite-selector-item` renders `.sprite-image-outer` as soon as the sprite
                    // has a costume (`sprite-selector-item.jsx:33-46`), so the label is always at
                    // the bottom even before RustWarp's asynchronous raster arrives
                    // (bug `thumb.png`: the label jumped from the top when the image landed).
                    has_preview: !sprite.costumes.is_empty(),
                    background_tint: if is_raised || raised_alpha > 0.0 {
                        Some(theme.drop_highlight.gamma_multiply(raised_alpha))
                    } else {
                        in_folder.as_deref().map(folders::folder_color)
                    },
                    collage: None,
                    thumbnail_backdrop: None,
                    thumbnail_checkerboard: false,
                    hover_fill: raised_hovered.then_some(theme.drop_highlight),
                    pane_background,
                };
                let item = selector_item::draw(ui, &painter, rect, item_id, &options, theme);
                if let Some(start) = paint_start {
                    widgets::transform_target_paint(
                        &painter,
                        start,
                        rect.center(),
                        if angle != 0.0 {
                            widgets::RAISED_HOVER_SCALE
                        } else {
                            egui::lerp(1.0..=widgets::RAISED_HOVER_SCALE, scale_progress)
                        },
                        angle,
                        painter.clip_rect(),
                    );
                }

                let mut info_badge_clicked = false;
                if options.selected
                    && let Some(props_open) = sprite_props.as_deref_mut()
                {
                    // sprite-properties/userstyle.css:54-79.
                    let badge_size = 16.0;
                    let badge_pos = if rtl {
                        Pos2::new(rect.right() - badge_size + 2.0, rect.top() - 2.0)
                    } else {
                        Pos2::new(rect.left() - 2.0, rect.top() - 2.0)
                    };
                    let badge_rect = Rect::from_min_size(badge_pos, Vec2::splat(badge_size));
                    let badge_hit = badge_rect.intersect(list_rect);
                    if !*props_open && badge_hit.is_positive() {
                        let badge_resp = ui
                            .interact(badge_hit, item_id.with("sprite_props_info"), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(rw_i18n::addon_msg_or(
                                "sprite-properties/open-properties-panel-tooltip",
                                "Open properties panel",
                            ));
                        painter.circle_filled(
                            badge_rect.center(),
                            badge_size * 0.5,
                            theme.looks_secondary,
                        );
                        rw_addons::stage::sprite_info_icon().paint_at(
                            ui,
                            Rect::from_center_size(badge_rect.center(), Vec2::splat(10.0)),
                        );
                        if badge_resp.clicked() {
                            *props_open = true;
                            info_badge_clicked = true;
                        }
                    }
                    if !info_badge_clicked && item.response.double_clicked() {
                        *props_open = !*props_open;
                    }
                }

                if item.delete_clicked {
                    // move-to-top-layer/userscript.js:5-13 listens on `document.body` and matches
                    // the enclosing `sprite-wrapper`, so a Shift-click on a descendant control
                    // (the delete badge here) also raises the sprite.
                    if ui.input(|input| input.modifiers.shift) {
                        rw_addons::Addons::move_sprite_to_front(ui.ctx(), &sprite.id);
                    }
                    rt.send(raw(
                        "deleteSprite",
                        format!("[{}]", json_string(&sprite.id)),
                    ));
                    continue;
                }
                let menu_position =
                    if *real_index == 0 && crate::take_pixel_action(ui.ctx(), "context-sprite") {
                        Some(rect.center())
                    } else {
                        sprite_menu_position(&item.response, list_rect)
                    };
                if let Some(pos) = menu_position {
                    let id = sprite.id.clone();
                    let mut items = sprite_menu_items(&id);
                    if folders_enabled {
                        folders_ui::append_asset_folder_menu_items(
                            &mut items,
                            in_folder.as_deref(),
                            all_folders,
                            &id,
                        );
                    }
                    super::widgets::open_context_menu(ui, menu_id, pos, items);
                }
                if item.response.drag_started_by(PointerButton::Primary) {
                    crate::backpack::drag_sprite(ui.ctx(), &sprite.id);
                    drag = DragState {
                        from_display: disp_idx,
                        active: true,
                        pos: rect.center(),
                    };
                }
                if item.response.dragged()
                    && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                {
                    drag.pos = p;
                    drag.active = true;
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                if !info_badge_clicked && item.response.clicked() && !item.response.dragged() {
                    // move-to-top-layer/userscript.js:5-13 raises the sprite on any Shift-click
                    // inside its `sprite-wrapper`. `Addons::move_sprite_to_front` is itself a
                    // no-op unless the addon is enabled.
                    if ui.input(|input| input.modifiers.shift) {
                        rw_addons::Addons::move_sprite_to_front(ui.ctx(), &sprite.id);
                    }
                    rt.send(Command::SetEditingTarget {
                        id: sprite.id.clone(),
                    });
                    rt.send(raw(
                        "highlightTarget",
                        format!("[{}]", json_string(&sprite.id)),
                    ));
                }
                if visible_rect.is_positive() {
                    drop_targets.push((
                        sprite.id.clone(),
                        [
                            visible_rect.min.x,
                            visible_rect.min.y,
                            visible_rect.max.x,
                            visible_rect.max.y,
                        ],
                    ));
                }
                crate::backpack::accept(
                    ui.ctx(),
                    visible_rect,
                    Some(&sprite.id),
                    &[
                        crate::backpack::Kind::Costume,
                        crate::backpack::Kind::Sound,
                        crate::backpack::Kind::Script,
                    ],
                    Some(egui::pos2(30.0 / 0.675, 30.0 / 0.675)),
                );

                let visible_tile = rect.intersect(list_rect);
                let pointer_over_tile = drag_pointer.is_some_and(|p| visible_tile.contains(p));
                if let Some(asset) = &dragging_asset
                    && pointer_over_tile
                    && primary_released
                {
                    let method = match asset.kind {
                        crate::backpack::Kind::Costume => Some("shareCostumeToTarget"),
                        crate::backpack::Kind::Sound => Some("shareSoundToTarget"),
                        _ => None,
                    };
                    if let Some(method) = method {
                        rt.send(raw(
                            method,
                            serde_json::json!([asset.index, sprite.id]).to_string(),
                        ));
                        widgets::trigger_received_blocks_glow(ui.ctx(), &sprite.id);
                        DragAndDrop::clear_payload(ui.ctx());
                        widgets::clear_drag_preview(ui.ctx());
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
    }

    // 可視スクロールバー（100 スプライト等でスクロール位置とドラッグ操作を提供）
    if max_scroll > 0.0 && scroll_window.height() > 16.0 {
        let track_w = 6.0;
        let track_x = if rtl {
            scroll_window.left() + 2.0
        } else {
            scroll_window.right() - track_w - 2.0
        };
        let track = Rect::from_min_size(
            Pos2::new(track_x, scroll_window.top() + 4.0),
            Vec2::new(track_w, (scroll_window.height() - 8.0).max(16.0)),
        );
        let ratio = (scroll_window.height() / content_h).clamp(0.1, 1.0);
        let thumb_h = (track.height() * ratio).max(20.0).min(track.height());
        let travel = (track.height() - thumb_h).max(1.0);
        let thumb_y = track.top() + (scroll.offset / max_scroll) * travel;
        let thumb = Rect::from_min_size(
            Pos2::new(track.left(), thumb_y),
            Vec2::new(track_w, thumb_h),
        );
        let bar_resp = ui.interact(
            track.expand2(Vec2::new(3.0, 0.0)),
            scroll_id.with("scrollbar"),
            Sense::click_and_drag(),
        );
        if (bar_resp.dragged() || bar_resp.clicked())
            && !state.modals.any_modal_open()
            && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
        {
            let frac = ((p.y - track.top() - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
            scroll.offset = (frac * max_scroll).round();
            ui.data_mut(|d| d.insert_temp(scroll_id, scroll.clone()));
            ui.ctx().request_repaint();
        }
        let thumb_alpha = if bar_resp.hovered() || bar_resp.dragged() {
            115
        } else {
            64
        };
        let thumb_color = if theme.mode == rw_theme::Mode::Dark {
            Color32::from_white_alpha(thumb_alpha)
        } else {
            Color32::from_black_alpha(thumb_alpha)
        };
        ui.painter_at(scroll_window)
            .rect_filled(thumb, 3.0, thumb_color);
    }

    // The dragged sprite itself follows the pointer as `DragLayer`'s bordered card
    // (`components/drag-layer/drag-layer.jsx:6-21`, `drag-layer.css:11-36`), not as a plain
    // thumbnail; `show_drag_layer` keeps painting folder drags.
    if drag.active {
        match display_items.get(drag.from_display) {
            Some(DisplayItem::Folder { name, .. }) => {
                widgets::set_drag_preview(
                    ui.ctx(),
                    widgets::DragPreview {
                        source: Some(folders::folder_icon()),
                        label: name.clone(),
                        tint: Some(folders::folder_color(name)),
                    },
                );
            }
            Some(DisplayItem::Item { real_index, .. }) => {
                if let Some(sprite) = sprite_at(*real_index)
                    && let Some(source) =
                        thumbnails::source(state, &sprite.id, sprite.current_costume)
                {
                    paint_drag_image(ui.ctx(), theme, drag.pos, source);
                }
            }
            None => {}
        }
    } else {
        drag.from_display = 0;
    }
    ui.data_mut(|d| d.insert_temp(drag_id, drag));

    if let Some(MenuResult::Local(action)) = widgets::show_context_menu_ext(ui, menu_id, theme, rt)
    {
        folders_ui::handle_folder_menu_action(
            &action,
            FolderTargetKind::Sprite,
            None,
            selected,
            |sprite_id| {
                state
                    .targets
                    .iter()
                    .find(|s| s.id == sprite_id)
                    .map(|s| folders::split_name(&s.name).1.to_owned())
                    .unwrap_or_default()
            },
            &mut state.modals,
            &mut pane,
            rt,
        );
    }

    folders_ui::sync_current_folder(
        &mut pane,
        FolderTargetKind::Sprite,
        selected_folder.as_deref(),
        folders_enabled,
    );
    folders_ui::save_pane_state(ui, pane_id, pane);
}

fn sprite_menu_position(response: &egui::Response, list: Rect) -> Option<Pos2> {
    // scratch-gui components/sprite-selector-item/sprite-selector-item.jsx:15-27,48-58:
    // ContextMenuTrigger wraps the whole tile, including its delete button.
    if response.container_secondary_clicked() || response.long_touched() {
        response
            .ctx
            .pointer_interact_pos()
            .filter(|&pos| list.contains(pos))
    } else {
        None
    }
}

fn sprite_menu_items(id: &str) -> Vec<ContextMenuItem> {
    let args = format!("[{}]", json_string(id));
    // scratch-gui components/sprite-selector-item/sprite-selector-item.jsx:58-95.
    vec![
        ContextMenuItem {
            label: rw_i18n::t("gui.spriteSelectorItem.contextMenuDuplicate", "duplicate"),
            dangerous: false,
            bordered: false,
            command: raw("duplicateSprite", args.clone()),
            local_action: None,
        },
        ContextMenuItem {
            label: rw_i18n::t("gui.spriteSelectorItem.contextMenuExport", "export"),
            dangerous: false,
            bordered: false,
            command: raw("exportSprite", args.clone()),
            local_action: None,
        },
        ContextMenuItem {
            label: rw_i18n::t("gui.spriteSelectorItem.contextMenuDelete", "delete"),
            dangerous: true,
            bordered: true,
            command: raw("deleteSprite", args),
            local_action: None,
        },
    ]
}

// search-sprites/search-bar.css:12,14.
const SEARCH_BORDER: f32 = 1.0;
const SEARCH_PAD_Y: f32 = 5.0;
const SEARCH_PAD_LEFT: f32 = 10.0;
const SEARCH_PAD_RIGHT: f32 = 20.0;
// search-sprites/search-bar.css:26-28 and userscript.js:45-48.
const SEARCH_RESET_PAD_RIGHT: f32 = 5.0;
const SEARCH_RESET_FONT_SIZE: f32 = 25.0;
const SEARCH_RESET_TEXT: &str = "×";

fn sprite_search_font() -> rw_theme::text::TextStyle {
    // search-sprites/search-bar.css:7-15 leaves the font to the browser. The input inherits the
    // `.sprite-selector` stack `"Helvetica Neue", Helvetica, Arial, sans-serif`
    // (components/sprite-selector/sprite-selector.css:8), because `normalize.css:2` only sets
    // `font: inherit` on `input` and `lib/normalize.css` is imported before the editor CSS
    // (`playground/import-first.js:3`). Rec1.png/search.png therefore render the placeholder at
    // 16px Helvetica, not at the 13.3333px `-webkit-small-control` UA default.
    rw_theme::text::TextStyle::gui(16.0)
}

fn search_height(line_height: f32) -> f32 {
    line_height + 2.0 * SEARCH_PAD_Y + SEARCH_BORDER
}

fn show_search(
    ui: &mut Ui,
    field: Rect,
    id: egui::Id,
    theme: &Theme,
    font: rw_theme::text::TextStyle,
) {
    // `:root { color-scheme: var(--color-scheme) }` (lib/themes/global-styles.css:7) makes the
    // native `<input>` use Blink's dark FieldText (white), light otherwise. The field's own
    // `background-color: transparent` (search-bar.css:9) leaves it inheriting the `color-scheme`.
    let value_color = if theme.color_scheme == rw_theme::Mode::Dark {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let mut query = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_default();
    let input_changed = ui
        .add(
            rw_theme::TextInput::unframed(&mut query, field, font, value_color)
                .margin(egui::Margin {
                    left: SEARCH_PAD_LEFT as i8,
                    right: SEARCH_PAD_RIGHT as i8,
                    top: SEARCH_PAD_Y as i8,
                    bottom: (SEARCH_PAD_Y + SEARCH_BORDER) as i8,
                })
                .width(field.width())
                .right_aligned(rw_i18n::is_rtl())
                .id(id.with("input"))
                // scratch-gui addons/addons-l10n/en.json:150 and ja.json:129.
                .hint_text(rw_i18n::addon_msg_or(
                    "search-sprites/placeholder",
                    "Search sprites...",
                ))
                .hint_when_focused() // search-sprites/userscript.js:11-18 uses a native input.
                // Chromium html.css:573-575 (input placeholder color).
                .hint_color(Color32::from_gray(117))
                .hint_alpha(1.0),
        )
        .changed();
    let mut cleared = false;
    if !query.is_empty() {
        // `.sa-search-sprites-reset { font-size: 25px; padding-right: 5px }` inherits the
        // `.sprite-selector` stack (search-bar.css:18-28, sprite-selector.css:8).
        let style = rw_theme::text::TextStyle::gui(SEARCH_RESET_FONT_SIZE);
        let reset_size = rw_theme::text::measure(ui.ctx(), SEARCH_RESET_TEXT, style);
        let clear = Rect::from_center_size(
            egui::pos2(
                field.right() - (reset_size.x + SEARCH_RESET_PAD_RIGHT) * 0.5,
                field.center().y,
            ),
            egui::vec2(reset_size.x + SEARCH_RESET_PAD_RIGHT, reset_size.y),
        );
        if ui
            .interact(clear, id.with("clear"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            query.clear();
            cleared = true;
        }
        rw_theme::text::paint_aligned(
            ui.painter(),
            egui::pos2(field.right() - SEARCH_RESET_PAD_RIGHT, field.center().y),
            egui::Align2::RIGHT_CENTER,
            SEARCH_RESET_TEXT,
            style,
            value_color,
        );
    }
    ui.painter().rect_filled(
        Rect::from_min_max(
            field.left_bottom() - egui::vec2(0.0, SEARCH_BORDER),
            field.max,
        ),
        0.0,
        theme.ui_black_transparent,
    );
    if input_changed || cleared {
        ui.data_mut(|data| data.insert_temp(id, query));
        ui.ctx().request_repaint();
    }
}

struct DisplayLayout {
    names: Vec<String>,
    items: Vec<DisplayItem>,
    folders: Vec<String>,
    folders_enabled: bool,
    open_folders: HashSet<String>,
    query: String,
    locale_revision: usize,
    filtered: FilteredIndices,
}

enum FilteredIndices {
    All,
    Matches(Vec<usize>),
}

impl FilteredIndices {
    fn len(&self, count: usize) -> usize {
        match self {
            Self::All => count,
            Self::Matches(indices) => indices.len(),
        }
    }

    fn get(&self, index: usize) -> usize {
        match self {
            Self::All => index,
            Self::Matches(indices) => indices[index],
        }
    }

    fn position(&self, index: usize, count: usize) -> Option<usize> {
        match self {
            Self::All => (index < count).then_some(index),
            Self::Matches(indices) => indices.binary_search(&index).ok(),
        }
    }
}

fn display_layout(
    ui: &Ui,
    sprite_indices: &[usize],
    state: &AppState,
    settings: Option<&rw_addons::SettingsStore>,
    open_folders: &HashSet<String>,
    query: String,
) -> Arc<DisplayLayout> {
    let id = ui.make_persistent_id("sprite-display-layout");
    let folders_enabled = settings.is_some_and(|settings| settings.enabled("folders"));
    let locale_revision = rw_i18n::revision();
    let names = || {
        sprite_indices
            .iter()
            .map(|&index| state.targets[index].name.as_str())
    };
    if let Some(layout) = ui.data(|data| data.get_temp::<Arc<DisplayLayout>>(id))
        && layout.folders_enabled == folders_enabled
        && (!folders_enabled || &layout.open_folders == open_folders)
        && layout.query == query
        && (query.is_empty() || layout.locale_revision == locale_revision)
        && layout.names.iter().map(String::as_str).eq(names())
    {
        return layout;
    }
    let names: Vec<_> = names().collect();
    let items = if let Some(settings) = settings {
        settings.folder_display_items(&names, open_folders)
    } else {
        names
            .iter()
            .enumerate()
            .map(|(real_index, name)| DisplayItem::Item {
                real_index,
                label: (*name).to_owned(),
                in_folder: None,
            })
            .collect()
    };
    let filtered = if query.is_empty() {
        FilteredIndices::All
    } else {
        FilteredIndices::Matches(
            items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    let matches = match item {
                        DisplayItem::Item { label, .. } => label.to_lowercase().contains(&query),
                        DisplayItem::Folder { name, open, .. } => {
                            name.to_lowercase().contains(&query)
                                || folders_ui::folder_details(*open)
                                    .to_lowercase()
                                    .contains(&query)
                        }
                    };
                    matches.then_some(index)
                })
                .collect(),
        )
    };
    let layout = Arc::new(DisplayLayout {
        names: names.into_iter().map(ToOwned::to_owned).collect(),
        folders: folders::all_folder_names(&items),
        items,
        folders_enabled,
        open_folders: open_folders.clone(),
        query,
        locale_revision,
        filtered,
    });
    ui.data_mut(|data| data.insert_temp(id, Arc::clone(&layout)));
    layout
}

/// A conservative row range including tiles touching the viewport edges.
fn visible_slots(count: usize, columns: usize, offset: f32, height: f32) -> Range<usize> {
    let start = ((offset - 2.0 * MARGIN - TILE_HEIGHT) / ROW_HEIGHT)
        .ceil()
        .max(0.0) as usize;
    let end = ((offset + height - 2.0 * MARGIN) / ROW_HEIGHT)
        .floor()
        .max(0.0) as usize
        + 1;
    (start * columns).min(count)..(end * columns).min(count)
}

fn reordered_index(pos: usize, moved: Option<(usize, usize)>) -> usize {
    match moved {
        Some((source, target)) if pos == target => source,
        Some((source, target)) if (source..target).contains(&pos) => pos + 1,
        Some((source, target)) if (target < pos && pos <= source) => pos - 1,
        _ => pos,
    }
}

/// The grid has disjoint row intervals. Only the row under the pointer can match, even
/// when the first/last row is extended to the outer edge by drag-utils.js.
fn grid_index_for_position(
    pos: Pos2,
    count: usize,
    columns: usize,
    rtl: bool,
    tile_rect: impl Fn(usize) -> Rect,
) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let first_rect = tile_rect(0);
    let row =
        (((pos.y - first_rect.top()) / ROW_HEIGHT).floor().max(0.0) as usize).min(last / columns);
    let start = row * columns;
    let end = (start + columns).min(count);
    let first_row_end = tile_rect(last.min(columns - 1));
    let bottom_edge = tile_rect(last).bottom();
    (start..end).find(|&index| {
        let rect = tile_rect(index);
        let min_x = if rect.left() == first_rect.left().min(first_row_end.left())
            || (rtl && index == last)
        {
            f32::NEG_INFINITY
        } else {
            rect.left()
        };
        let max_x = if rect.right() == first_rect.right().max(first_row_end.right())
            || (!rtl && index == last)
        {
            f32::INFINITY
        } else {
            rect.right()
        };
        (pos.y >= rect.top() || row == 0)
            && (pos.y <= rect.bottom() || rect.bottom() == bottom_edge)
            && (min_x..=max_x).contains(&pos.x)
    })
}

#[cfg(test)]
/// Port of `lib/drag-utils.js:indexForPositionOnList`: returns the index of the box under `pos`.
///
/// Boxes flush against an outer edge (of the whole list) are extended to infinity, and the last
/// box gets an infinite edge in the reading direction, so the empty space after the last tile
/// still maps to it. A position that lands in a gap between two boxes maps to neither, which is
/// how a drop in the 8px gutter becomes a no-op in TurboWarp.
fn index_for_position(pos: Pos2, boxes: &[Rect], rtl: bool) -> Option<usize> {
    if boxes.is_empty() {
        return None;
    }
    let left_edge = boxes.iter().map(|b| b.left()).fold(f32::INFINITY, f32::min);
    let right_edge = boxes
        .iter()
        .map(|b| b.right())
        .fold(f32::NEG_INFINITY, f32::max);
    let top_edge = boxes.iter().map(|b| b.top()).fold(f32::INFINITY, f32::min);
    let bottom_edge = boxes
        .iter()
        .map(|b| b.bottom())
        .fold(f32::NEG_INFINITY, f32::max);
    for (n, b) in boxes.iter().enumerate() {
        let mut min_x = if b.left() == left_edge {
            f32::NEG_INFINITY
        } else {
            b.left()
        };
        let mut max_x = if b.right() == right_edge {
            f32::INFINITY
        } else {
            b.right()
        };
        let min_y = if b.top() == top_edge {
            f32::NEG_INFINITY
        } else {
            b.top()
        };
        let max_y = if b.bottom() == bottom_edge {
            f32::INFINITY
        } else {
            b.bottom()
        };
        if n == boxes.len() - 1 {
            if rtl {
                min_x = f32::NEG_INFINITY;
            } else {
                max_x = f32::INFINITY;
            }
        }
        if pos.x >= min_x && pos.x <= max_x && pos.y >= min_y && pos.y <= max_y {
            return Some(n);
        }
    }
    None
}

/// `components/drag-layer/drag-layer.css:11-36`: the dragged costume follows the pointer inside a
/// white card with `border: 2px solid $looks-secondary`, `border-radius: 0.5rem`,
/// `box-shadow: 5px 5px 5px $shadow` and `padding: 0.25rem`. The image itself is at most 80x80
/// and at least 50x50, keeping its aspect ratio; `margin-left/-top: -50%` centres the card on
/// the pointer.
fn paint_drag_image(
    ctx: &egui::Context,
    theme: &Theme,
    pos: Pos2,
    source: egui::ImageSource<'static>,
) {
    const MAX: f32 = 80.0; // `max-width / max-height: 80px` (drag-layer.css:22-23)
    const MIN: f32 = 50.0; // `min-width / min-height: 50px` (drag-layer.css:25-26)
    const PADDING: f32 = 4.0; // `padding: 0.25rem` (drag-layer.css:30)
    const BORDER: f32 = 2.0; // `border: 2px solid $looks-secondary` (drag-layer.css:31-32)
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("rw-sprite-drag-image"),
    ));
    // Costume thumbnails are raw RGBA (`bytes://costume-thumb/…`); only `thumbnails::load`
    // understands that payload, so the drag card goes through it too.
    let texture = match thumbnails::load(
        ctx,
        source,
        Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(MAX)),
    ) {
        Ok(egui::load::TexturePoll::Ready { texture }) => texture,
        Ok(egui::load::TexturePoll::Pending { .. }) | Err(_) => return,
    };
    if texture.size.x <= 0.0 || texture.size.y <= 0.0 {
        return;
    }
    // CSS replaced-element sizing: `max-*` shrinks, `min-*` grows, and the minimum wins when both
    // would apply (e.g. a very tall costume stays at least 50px wide).
    let mut scale = (MAX / texture.size.x).min(MAX / texture.size.y).min(1.0);
    scale = scale.max((MIN / texture.size.x).max(MIN / texture.size.y));
    let image_size = texture.size * scale;
    let card = Rect::from_center_size(
        pos.round(),
        image_size + Vec2::splat(2.0 * (PADDING + BORDER)),
    );
    let radius = egui::CornerRadius::same(8); // `border-radius: 0.5rem` (drag-layer.css:33)
    let shadow = egui::epaint::Shadow {
        offset: [5, 5], // `box-shadow: 5px 5px 5px` (drag-layer.css:36)
        blur: 5,
        spread: 0,
        color: theme.shadow,
    };
    painter.add(shadow.as_shape(card, radius));
    painter.rect_filled(card, radius, theme.ui_white);
    painter.image(
        texture.id,
        Rect::from_center_size(card.center(), image_size),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.rect_stroke(
        card,
        radius,
        Stroke::new(BORDER, theme.looks_secondary),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 columns x 2 rows of 76x64 tiles with the 8px `$space` gutter, like the real grid.
    fn grid() -> Vec<Rect> {
        (0..5)
            .map(|i| {
                Rect::from_min_size(
                    Pos2::new(100.0 + (i % 3) as f32 * 84.0, 200.0 + (i / 3) as f32 * 72.0),
                    Vec2::new(76.0, 64.0),
                )
            })
            .collect()
    }

    /// `lib/drag-utils.js:indexForPositionOnList`: boxes on an outer edge extend to infinity,
    /// the 8px gutters between tiles map to no box, and empty space after the last tile maps to
    /// the last box.
    #[test]
    fn index_for_position_matches_drag_utils() {
        let boxes = grid();
        for (i, rect) in boxes.iter().enumerate() {
            assert_eq!(index_for_position(rect.center(), &boxes, false), Some(i));
        }
        // Right of the last tile of the first row still maps to that tile (right boundary edge).
        assert_eq!(
            index_for_position(Pos2::new(384.0, 210.0), &boxes, false),
            Some(2)
        );
        // Below the list maps to the last row.
        assert_eq!(
            index_for_position(Pos2::new(138.0, 332.0), &boxes, false),
            Some(3)
        );
        // The 8px gutter between two tiles is a hole: a drop there is a no-op.
        assert_eq!(
            index_for_position(Pos2::new(180.0, 210.0), &boxes, false),
            None
        );
        // The last box gets an infinite trailing edge (LTR).
        assert_eq!(
            index_for_position(Pos2::new(300.0, 300.0), &boxes, false),
            Some(4)
        );
        assert_eq!(index_for_position(Pos2::new(10.0, 10.0), &[], false), None);
    }

    #[test]
    fn sprite_search_uses_a_full_width_border_box() {
        // search-sprites/search-bar.css:7-14,26-28 and userscript.js:45-48.
        assert_eq!(SEARCH_PAD_Y, 5.0);
        assert_eq!(SEARCH_PAD_LEFT, 10.0);
        assert_eq!(SEARCH_PAD_RIGHT, 20.0);
        assert_eq!(SEARCH_RESET_PAD_RIGHT, 5.0);
        assert_eq!(SEARCH_RESET_FONT_SIZE, 25.0);
        assert_eq!(SEARCH_RESET_TEXT, "×");
        assert_eq!(search_height(15.0), 26.0);
        // The input inherits the `.sprite-selector` font stack, so `font: inherit` makes it 16px
        // and `line-height: normal` gives Blink's 18px line box: 18 + 2*5 + 1 = 29 CSS px of
        // field. Upstream rec1.png shows exactly 29 (the placeholder ink is 14.5px tall).
        // The old 13.3333px Arial UA default produced a 26.5px field with smaller ink, which is
        // the mismatch the reporter saw. search.png's 25.5px fill is that old field.
        assert_eq!(sprite_search_font().size, 16.0);
        assert_eq!(search_height(18.0), 29.0);

        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        let field = Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(200.0, 26.0));
        let id = egui::Id::new("sprite-search-geometry");
        let out = ctx.run_ui(Default::default(), |ui| {
            show_search(ui, field, id, &theme, sprite_search_font());
        });
        let border = Rect::from_min_max(egui::pos2(20.0, 45.0), egui::pos2(220.0, 46.0));
        assert!(
            out.shapes
                .iter()
                .any(|shape| matches!(&shape.shape, egui::Shape::Rect(r)
            if r.rect == border && r.fill == theme.ui_black_transparent))
        );
        out.drop_without_applying_deltas();
    }

    #[test]
    fn sprite_search_paints_the_japanese_hint_while_focused() {
        let _locale = rw_i18n::test_util::locale_guard("ja");
        let ctx = egui::Context::default();
        let theme = Theme::new(
            rw_theme::Mode::Dark,
            rw_theme::Accent::Red,
            rw_theme::blocks::BlockTheme::Three,
        );
        theme.install(&ctx);
        let id = egui::Id::new("sprite-search-test");
        for (query, focused, visible) in [("", false, true), ("", true, true), ("cat", true, false)]
        {
            ctx.data_mut(|data| data.insert_temp(id, query.to_owned()));
            let out = ctx.run_ui(Default::default(), |ui| {
                if focused {
                    ui.memory_mut(|memory| memory.request_focus(id.with("input")));
                }
                let bounds = ui.max_rect();
                let font = sprite_search_font();
                let height = search_height(rw_theme::text::measure(ui.ctx(), "Mg", font).y);
                let field = Rect::from_min_size(bounds.min, egui::vec2(bounds.width(), height));
                show_search(ui, field, id, &theme, font);
            });
            let hint_is_visible = out.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(run)
                    if run.galley.text() == "スプライトを検索..."
                        && shape.clip_rect.intersects(run.visual_bounding_rect())
                        && shape.clip_rect.is_positive())
            });
            out.drop_without_applying_deltas();
            assert_eq!(hint_is_visible, visible);
        }
    }

    #[test]
    fn right_click_on_selected_sprite_delete_badge_opens_sprite_menu() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState {
            editing_target: Some("sprite".into()),
            targets: vec![rw_core::Target {
                id: "sprite".into(),
                name: "Sprite".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut rt = rw_bridge::NullRuntime::default();
        let list = Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::splat(250.0));
        let pos = list.min + Vec2::new(64.0, 16.0);
        let mut frame = |events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        list,
                        &[0],
                        &mut state,
                        &mut rt,
                        &theme,
                        &mut Vec::new(),
                        None,
                    );
                },
            )
        };
        frame(vec![egui::Event::PointerMoved(pos)]).drop_without_applying_deltas();
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }])
            .drop_without_applying_deltas();
        }
        let out = frame(vec![]);
        let labels: Vec<&str> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(run) => Some(run.galley.text()),
                _ => None,
            })
            .collect();
        for label in ["duplicate", "export", "delete"] {
            assert!(
                labels.contains(&label),
                "missing menu item {label}: {labels:?}"
            );
        }
        out.drop_without_applying_deltas();
    }

    #[test]
    fn ordering_moves_the_dragged_item_to_the_hovered_slot() {
        for source in 0..12 {
            for target in 0..12 {
                let mut expected: Vec<_> = (0..12).collect();
                expected.remove(source);
                expected.insert(target, source);
                let actual = (0..12).map(|pos| reordered_index(pos, Some((source, target))));
                assert!(actual.eq(expected));
            }
        }
    }

    #[test]
    fn large_grid_visits_only_viewport_slots() {
        let columns = 5;
        let offset = 19.0 * ROW_HEIGHT + 22.0;
        let height = 288.0;
        let count = 2_000;
        let visible = visible_slots(count, columns, offset, height);
        let reference = (0..count).filter(|index| {
            let top = 2.0 * MARGIN + (index / columns) as f32 * ROW_HEIGHT - offset;
            top <= height && top + TILE_HEIGHT >= 0.0
        });
        assert_eq!(visible.len(), 25);
        assert!(visible.eq(reference));
    }

    #[test]
    fn grid_hit_test_matches_sortable_edge_and_gutter_behavior() {
        for rtl in [false, true] {
            for count in [0, 1, 4, 12, 203] {
                let columns = 5;
                let tile_rect = |index: usize| {
                    let x = (index % columns) as f32 * ROW_HEIGHT;
                    let x = if rtl { 350.0 - x } else { x };
                    let y = (index / columns) as f32 * ROW_HEIGHT - 45.0;
                    Rect::from_min_size(Pos2::new(x, y), Vec2::splat(TILE_HEIGHT))
                };
                let expected: Vec<_> = (0..count).map(tile_rect).collect();
                let last_y = tile_rect(count.saturating_sub(1)).bottom() as i32;
                for y in (-52..last_y + 16).step_by(4) {
                    for x in (-8..425).step_by(4) {
                        let pos = Pos2::new(x as f32, y as f32);
                        assert_eq!(
                            grid_index_for_position(pos, count, columns, rtl, tile_rect),
                            index_for_position(pos, &expected, rtl),
                            "{rtl} {count} {pos:?}"
                        );
                    }
                }
            }
        }
    }

    /// `.placeholder > .sprite { filter: opacity(15%) brightness(0%) }`.
    #[test]
    fn placeholder_is_fifteen_percent_black() {
        assert_eq!(PLACEHOLDER_ALPHA, (0.15_f32 * 255.0).round() as u8);
        assert_eq!(Color32::from_black_alpha(PLACEHOLDER_ALPHA).a(), 38);
    }
}
