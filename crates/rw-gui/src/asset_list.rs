//! コスチューム / サウンドタブの左側、アセット一覧。
//!
//! 再現元: `reference/scratch-gui/src/components/asset-panel/`
//! （`asset-panel.jsx`, `selector.jsx`, `sortable-asset.jsx`, `selector.css`）と
//! `sprite-selector-item/`。
//!
//! # 埋め込み API
//!
//! ```ignore
//! // 既定の選択位置（コスチュームなら editing target の currentCostume）
//! let selected = rw_gui::asset_list::show_kind(ui, state, rt, &theme, AssetKind::Costumes, None);
//! // 次フレーム以降は返り値をそのまま渡す
//! let selected = rw_gui::asset_list::show_kind(ui, state, rt, &theme, AssetKind::Costumes, selected);
//! ```
//!
//! `show_kind` は**セレクタ列だけ**を描く（幅 [`SELECTOR_WIDTH`] / [`NARROW_WIDTH`]）。
//! `asset-panel` の外枠（1px の枠、右側 8px の角丸、詳細エリアとの境界線）は
//! 呼び出し側のエディタが描く。列の幅は [`selector_width`] で取得できる。
//! 既存の `show` は互換のために残してある（コスチューム、選択位置は state から）。
//!
//! # ランタイムに送るコマンド
//!
//! | method | args | 元の呼び出し |
//! |---|---|---|
//! | `setCostume` | `{"index":n}` | `vm.editingTarget.setCostume(n)` |
//! | `deleteCostume` / `duplicateCostume` / `exportCostume` | `{"index":n}` | `vm.deleteCostume` など |
//! | `reorderCostume` | `{"target":id,"old_index":a,"new_index":b}` | `vm.reorderCostume(target, a, b)` |
//! | `deleteSound` / `duplicateSound` / `exportSound` | `{"index":n}` | `vm.deleteSound` など |
//! | `reorderSound` | `{"target":id,"old_index":a,"new_index":b}` | `vm.reorderSound(target, a, b)` |
//! | `openCostumeLibrary` / `openBackdropLibrary` / `openSoundLibrary` | `{}` | ライブラリを開く（ホスト側） |
//! | `uploadCostume` / `uploadBackdrop` / `uploadSound` | `{}` | ファイル選択（ホスト側） |
//! | `surpriseCostume` / `surpriseBackdrop` / `surpriseSound` | `{}` | ランダム追加（ホスト側） |
//! | `paintNewCostume` | `{}` | 空のコスチューム（ホスト側） |
//! | `recordSound` | `{}` | 録音モーダル（ホスト側） |
//!
//! サムネイルは [`crate::target_pane`] と同じ `getCostumeThumbnail` /
//! `Event::CostumeThumbnail` を使う。サウンドは固定アイコン。

use std::{collections::HashSet, sync::Arc};

use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};
use rw_addons::folders::{self, DisplayItem};
use rw_bridge::Runtime;
use rw_core::{AppState, Costume, Sound, Target};
use rw_theme::{Theme, metrics};

use crate::target_pane::action_menu::{self, ActionMenuSpec, MoreButton};
use crate::target_pane::folders_ui::{self, FolderTargetKind};
use crate::target_pane::selector_item::{self, ItemOptions};
use crate::target_pane::widgets::{self, MAIN_BUTTON, MenuResult, TooltipPlace, raw};
use crate::target_pane::{ContextMenuItem, thumbnails};

/// `selector.css` の `.wrapper { width: 150px; }`。
pub const SELECTOR_WIDTH: f32 = 150.0;
/// `@media only screen and (max-width: $full-size-paint) { width: 80px; }`
pub const NARROW_WIDTH: f32 = 80.0;
/// `selector.css:67` `.list-item { margin: 0.5rem auto }` → 8px の上下マージン（flex なので相殺しない）。
const ITEM_MARGIN: f32 = 8.0;
/// `selector.css:64-67` `.list-item { width: 5rem; height: 5rem }` → 80 × 80px。
const ITEM_HEIGHT: f32 = 80.0;
/// `selector.css:70-77` (`max-width: $full-size-paint`) では `.list-item { width: 4rem }` → 64px
/// （高さは 5rem のまま）。
const NARROW_ITEM_WIDTH: f32 = 64.0;
/// `selector.css:54-61` `.list-area:after { height: 70px }`（最後のタイルの下に余白を残す）。
const AFTER_SPACER: f32 = 70.0;
/// `selector.css:22` `.new-buttons { padding: 0.75rem 0 }` → メインボタンの下 12px。
const NEW_BUTTONS_PADDING: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AssetKind {
    Costumes,
    Sounds,
}

/// `asset-panel` の外枠（1px の枠、右側 8px の角丸、白背景）を描く。
/// `rect` はセレクタ列 + 詳細エリア全体。呼び出し側はこの中に
/// [`show_kind`] と詳細エリア（左に 1px の境界線）を置く。
pub fn draw_wrapper(painter: &egui::Painter, rect: Rect, theme: &Theme) {
    let rtl = rw_i18n::is_rtl();
    // editor-stage-left/stageleft.css:30-47 moves the rounded side when the stage is on the left;
    // hide-stage/style.css:6-10 squares it entirely while the stage is hidden.
    let hidden = rw_addons::Addons::stage_hidden_for(painter.ctx());
    let radius = match rw_addons::Addons::settings_for(painter.ctx()) {
        Some(settings) => {
            let [nw, ne, sw, se] = settings.editor_panel_radius_when(rtl, 8, hidden);
            egui::CornerRadius { nw, ne, sw, se }
        }
        None => egui::CornerRadius {
            nw: if rtl { 8 } else { 0 },
            ne: if rtl { 0 } else { 8 },
            sw: if rtl { 8 } else { 0 },
            se: if rtl { 0 } else { 8 },
        },
    };
    painter.rect_filled(rect, radius, theme.ui_white);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
}

pub fn draw_sound_wrapper(painter: &egui::Painter, rect: Rect, theme: &Theme, rtl: bool) {
    draw_panel_wrapper(painter, rect, theme.assets_background, theme, rtl);
}

fn draw_panel_wrapper(
    painter: &egui::Painter,
    rect: Rect,
    fill: Color32,
    theme: &Theme,
    rtl: bool,
) {
    // Base LTR rounds the panel's right (stage-facing) side
    // (`components/asset-panel/asset-panel.css:14-20`); `editor-stage-left` flips it and
    // `hide-stage/style.css:6-10` squares it while the stage is hidden.
    let hidden = rw_addons::Addons::stage_hidden_for(painter.ctx());
    let radius = match rw_addons::Addons::settings_for(painter.ctx()) {
        Some(settings) => {
            let [nw, ne, sw, se] = settings.editor_panel_radius_when(rtl, 8, hidden);
            egui::CornerRadius { nw, ne, sw, se }
        }
        None => {
            let (left, right) = if rtl { (8, 0) } else { (0, 8) };
            egui::CornerRadius {
                nw: left,
                ne: right,
                sw: left,
                se: right,
            }
        }
    };
    // CSS paints the background across the whole border box (`background-clip: border-box`
    // is the initial value), so the translucent border sits on top of the wrapper's own
    // fill. Painting both in one `rect` call would composite the ring over whatever is
    // behind the wrapper (the `$ui-primary` page), which is visible as a bluish border.
    // scratch-gui components/asset-panel/asset-panel.css:4-11
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
}

/// セレクタ列と詳細エリアのあいだの 1px の境界線（`detail-area { border-left }` / RTL `border-right`）。
pub fn draw_detail_border(painter: &egui::Painter, detail_rect: egui::Rect, theme: &Theme) {
    let x = if rw_i18n::is_rtl() {
        detail_rect.right() - 0.5
    } else {
        detail_rect.left() + 0.5
    };
    painter.line_segment(
        [
            egui::Pos2::new(x, detail_rect.top()),
            egui::Pos2::new(x, detail_rect.bottom()),
        ],
        egui::Stroke::new(1.0, theme.ui_black_transparent),
    );
}

/// 画面幅による列幅（150px / 80px、`editor-compact` は 100px）。
pub fn selector_width(ctx: &egui::Context) -> f32 {
    if ctx.content_rect().width() <= metrics::FULL_SIZE_PAINT {
        NARROW_WIDTH
    } else if let Some(settings) = rw_addons::Addons::settings_for(ctx)
        && settings.compact().active
    {
        settings.compact().asset_selector_width
    } else {
        SELECTOR_WIDTH
    }
}

/// The costume selector can shrink down to the width of its tiles.
pub fn selector_width_for(ctx: &egui::Context, kind: AssetKind, inner_width: f32) -> f32 {
    let base = selector_width(ctx);
    if kind == AssetKind::Costumes {
        // scratch-paint components/paint-editor/paint-editor.css:29 plus the detail border
        // (scratch-gui components/asset-panel/asset-panel.css:30-36).
        // The 524px minimum belongs to the inner row. The outer editor adds
        // 12px per side, or 4px in the narrow media query (paint-editor.css:10,29,194-197).
        let padding = metrics::paint_editor_horizontal_padding(ctx.content_rect().width());
        let detail_min = metrics::PAINT_CANVAS_ROW_MIN_WIDTH + 2.0 * padding + 1.0;
        return (inner_width - detail_min)
            .clamp(selector_item_width(ctx).min(base), base)
            .min(inner_width);
    }
    base.min(inner_width)
}

/// asset-panel.css:26-32 leaves the selector and the detail pane at
/// flex-shrink: 1. Their scaled shrink weights therefore follow their bases.
pub fn selector_width_for_paint_basis(
    ctx: &egui::Context,
    inner_width: f32,
    existing: f32,
    paint_width: f32,
) -> f32 {
    let basis = selector_width(ctx);
    let total = basis + paint_width + 1.0; // asset-panel.css:34-35 (detail border).
    (basis * inner_width / total)
        .max(selector_item_width(ctx).min(basis))
        .min(existing)
}

fn selector_item_width(ctx: &egui::Context) -> f32 {
    // scratch-gui components/asset-panel/selector.css:64-77 ties tile width to the viewport.
    if ctx.content_rect().width() <= metrics::FULL_SIZE_PAINT {
        NARROW_ITEM_WIDTH
    } else {
        ITEM_HEIGHT
    }
}

/// 互換用。コスチュームの一覧を state の選択位置で描く。
pub fn show(ui: &mut Ui, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    let _ = show_kind(ui, state, rt, theme, AssetKind::Costumes, None);
}

/// The inner radius of the asset-panel wrapper, for a fill that reaches the panel edge.
///
/// `.wrapper` is a border box whose stage-facing side has both the 8px `border-radius` and the 1px
/// border (scratch-gui components/asset-panel/asset-panel.css:4-20), and neither `.wrapper` nor
/// `.detail-area` clips its children, so the border arc stays visible. The content fill that
/// reaches that edge has to use the inner radius — 8px minus the 1px border — or it squares the
/// arc off. `hide-stage/style.css:6-10` squares the wrapper entirely while the stage is hidden.
///
/// `fill_on_right` is the physical side the fill sits on, so callers that pass the wrong side get
/// square corners instead of rounding an interior edge.
pub fn panel_content_corners(
    ctx: &egui::Context,
    rtl: bool,
    fill_on_right: bool,
) -> egui::CornerRadius {
    let hidden = rw_addons::Addons::stage_hidden_for(ctx);
    let [nw, ne, sw, se] = match rw_addons::Addons::settings_for(ctx) {
        Some(settings) => settings.editor_panel_content_radius(rtl, hidden, fill_on_right),
        None => {
            // Base CSS (`asset-panel.css:14-20`): LTR rounds the right (stage-facing) edge.
            if fill_on_right == !rtl {
                let (left, right) = if rtl { (7, 0) } else { (0, 7) };
                [left, right, left, right]
            } else {
                [0; 4]
            }
        }
    };
    egui::CornerRadius { nw, ne, sw, se }
}

/// 一覧を描き、選択中のインデックスを返す。
pub fn show_kind(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    kind: AssetKind,
    selected: Option<usize>,
) -> Option<usize> {
    let _perf = crate::scroll_span(match kind {
        AssetKind::Costumes => "asset-list:costume",
        AssetKind::Sounds => "asset-list:sound",
    });
    let prepare_perf = crate::scroll_span("asset-list-layout");
    let rtl = rw_i18n::is_rtl();
    let full = ui.available_rect_before_wrap();
    let width = selector_width(ui.ctx()).min(full.width());
    let rect = if rtl {
        Rect::from_min_size(
            Pos2::new(full.right() - width, full.top()),
            Vec2::new(width, full.height()),
        )
    } else {
        Rect::from_min_size(full.min, Vec2::new(width, full.height()))
    };
    if rect.width() < 20.0 || rect.height() < 20.0 {
        return selected;
    }
    crate::drop_zones::DropZones::update(ui.ctx(), |zones| match kind {
        AssetKind::Costumes => zones.costumes_list = Some(rect),
        AssetKind::Sounds => zones.sounds_list = Some(rect),
    });
    let zone = match kind {
        AssetKind::Costumes => crate::drop_zones::DropZone::CostumesList,
        AssetKind::Sounds => crate::drop_zones::DropZone::SoundsList,
    };
    let background = crate::drop_zones::DropZones::background(
        ui.ctx(),
        zone,
        !state.modals.any_modal_open()
            && crate::drop_zones::DropZones::file_drag_hovering(ui.ctx(), rect),
        theme.ui_tertiary,
    );
    // `.wrapper` gives the selector its `$ui-tertiary` fill and does not clip it
    // (scratch-gui components/asset-panel/selector.css:7-14). The selector always sits at the
    // panel's inline start, which is the wrapper's rounded stage-facing edge only when that edge
    // is also the inline start (`editor-stage-left/stageleft.css:30-47` turns it into an interior
    // edge in the default layout). `panel_content_corners` returns zero for the wrong side.
    let corners = panel_content_corners(ui.ctx(), rtl, rtl);
    ui.painter().rect_filled(rect, corners, background);

    // 編集対象（ステージなら背景）と、そのアセット。
    let Some(target) = asset_target(state) else {
        return selected;
    };
    let is_stage = target.is_stage;
    let settings = rw_addons::Addons::settings_for(ui.ctx());
    let folders_enabled = settings
        .as_deref()
        .is_some_and(|settings| settings.enabled("folders"));
    let folder_kind = match kind {
        AssetKind::Costumes => FolderTargetKind::Costume,
        AssetKind::Sounds => FolderTargetKind::Sound,
    };
    let count = match kind {
        AssetKind::Costumes => target.costumes.len(),
        AssetKind::Sounds => target.sounds.len(),
    };

    let selection_id = ui.make_persistent_id(("sound_selection", target.id.as_str()));
    let selected = if kind == AssetKind::Sounds {
        ui.data_mut(|data| {
            if let Some((expected_count, index)) = data.get_temp::<(usize, usize)>(selection_id)
                && count >= expected_count
            {
                data.remove::<(usize, usize)>(selection_id);
                return Some(index);
            }
            selected
        })
    } else {
        selected
    };
    let selected = selected
        .filter(|&i| i < count)
        .unwrap_or(if kind == AssetKind::Costumes {
            target.current_costume.min(count.saturating_sub(1))
        } else {
            0
        });

    let selected_name = match kind {
        AssetKind::Costumes => target.costumes.get(selected).map(|c| c.name.as_str()),
        AssetKind::Sounds => target.sounds.get(selected).map(|s| s.name.as_str()),
    };
    let selected_folder = selected_name
        .and_then(|n| folders::split_name(n).0)
        .map(ToOwned::to_owned);
    let pane_id =
        ui.make_persistent_id(("rw_folders_assets", kind == AssetKind::Sounds, &target.id));
    let mut pane = folders_ui::load_pane_state(
        ui,
        pane_id,
        state.thumbnail_project_gen,
        selected_name,
        selected_folder.as_deref(),
    );
    folders_ui::poll_folder_prompt(state, &mut pane, rt);

    let Some(target) = asset_target(state) else {
        return Some(selected);
    };
    let layout = display_layout(ui, target, kind, settings.as_deref(), &pane.open_folders);
    let display_items = &layout.items;
    let display_count = display_items.len();

    let scroll_id = ui.make_persistent_id((
        "asset_list_scroll",
        kind == AssetKind::Sounds,
        &target.id,
        state.thumbnail_project_gen,
    ));
    let drag_id = scroll_id.with("drag");
    let menu_id = ui.make_persistent_id((
        "asset_list_menu",
        (kind == AssetKind::Sounds).then_some(&target.id),
    ));

    let stride = ITEM_HEIGHT + ITEM_MARGIN * 2.0;
    let content_h = ITEM_MARGIN + display_count as f32 * stride + AFTER_SPACER;
    let mut scroll = ui
        .data(|d| d.get_temp::<ScrollState>(scroll_id))
        .unwrap_or_default();
    let pass = ui.ctx().cumulative_pass_nr();
    let returned_to_list =
        scroll.last_selected.is_none() || pass.saturating_sub(scroll.last_pass) > 2;
    let selection_changed = scroll.last_selected != Some(selected);
    if (returned_to_list || selection_changed)
        && count > 0
        && let Some(disp_idx) = display_items.iter().position(|item| match item {
            DisplayItem::Item { real_index, .. } => *real_index == selected,
            DisplayItem::Folder {
                open: false,
                members,
                ..
            } => members.contains(&selected),
            DisplayItem::Folder { open: true, .. } => false,
        })
    {
        let item_top = ITEM_MARGIN + disp_idx as f32 * stride;
        let item_bottom = item_top + ITEM_HEIGHT;
        let visible_h = (rect.height() - AFTER_SPACER).max(ITEM_HEIGHT);
        if item_top < scroll.offset + ITEM_MARGIN {
            scroll.offset = (item_top - ITEM_MARGIN).max(0.0);
        } else if item_bottom > scroll.offset + visible_h {
            scroll.offset = (item_bottom - visible_h + ITEM_MARGIN).max(0.0);
        }
    }
    scroll.last_selected = Some(selected);
    scroll.last_pass = pass;
    if ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|p| rect.contains(p))
        && !state.modals.any_modal_open()
    {
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta != 0.0 {
            scroll.offset -= delta;
        }
    }
    scroll.offset = scroll
        .offset
        .clamp(0.0, (content_h - rect.height()).max(0.0))
        .round();
    ui.data_mut(|d| d.insert_temp(scroll_id, scroll.clone()));

    let item_w = selector_item_width(ui.ctx());
    let painter = ui.painter().with_clip_rect(rect);
    let mut drag = ui
        .data(|d| d.get_temp::<DragState>(drag_id))
        .unwrap_or_default();
    let mut clicked_index = None;
    let mut delete_index = None;
    let reorder_costumes = kind == AssetKind::Costumes && !folders_enabled;
    let pointer = ui.ctx().pointer_interact_pos();
    let costume_drop = (reorder_costumes && drag.active && drag.from < display_count)
        .then_some(pointer)
        .flatten()
        .filter(|&p| rect.contains(p) && !crate::backpack::is_drop_area(ui.ctx(), p))
        .map(|p| index_at(p, rect, scroll.offset, display_count));

    let first_visible =
        (((scroll.offset - ITEM_MARGIN) / stride).floor().max(0.0) as usize).min(display_count);
    let last_visible = (((scroll.offset + rect.height()) / stride).ceil().max(0.0) as usize + 1)
        .min(display_count);

    drop(prepare_perf);
    let prefetch_perf = crate::scroll_span("asset-list-prefetch");
    // Request thumbnails only for visible rows + collapsed folder 2x2 collage members.
    if kind == AssetKind::Costumes && display_count > 0 {
        let prefetch_start = first_visible.saturating_sub(2);
        let prefetch_end = (last_visible + 4).min(display_count);
        for item in &display_items[prefetch_start..prefetch_end] {
            match item {
                DisplayItem::Item { real_index, .. } => {
                    thumbnails::request(ui.ctx(), state, rt, target, *real_index);
                }
                DisplayItem::Folder {
                    open: false,
                    members,
                    ..
                } => {
                    for &m in members.iter().take(4) {
                        thumbnails::request(ui.ctx(), state, rt, target, m);
                    }
                }
                DisplayItem::Folder { open: true, .. } => {}
            }
        }
    }

    drop(prefetch_perf);
    let paint_perf = crate::scroll_span("asset-list-paint");
    let sound_icon = if rw_i18n::is_rtl() {
        rw_theme::gui_asset!("components/asset-panel/icon--sound-rtl.svg")
    } else {
        rw_theme::gui_asset!("components/asset-panel/icon--sound.svg")
    };

    for slot in first_visible..last_visible {
        // scratch-gui lib/sortable-hoc.jsx:53-68 moves the source to the drop
        // slot and shifts the intervening rows by one.
        let disp_idx = match costume_drop {
            Some(to) if slot == to => drag.from,
            Some(to) if drag.from <= slot && slot < to => slot + 1,
            Some(to) if to < slot && slot <= drag.from => slot - 1,
            _ => slot,
        };
        let display_item = &display_items[disp_idx];
        let top = rect.top() + ITEM_MARGIN + slot as f32 * stride - scroll.offset;
        let item_rect = Rect::from_min_size(
            Pos2::new(rect.center().x - item_w / 2.0, top),
            Vec2::new(item_w, ITEM_HEIGHT),
        );
        if item_rect.bottom() < rect.top() || item_rect.top() > rect.bottom() {
            continue;
        }

        match display_item {
            DisplayItem::Folder {
                name,
                occurrence,
                open,
                members,
            } => {
                let item_id = ui.make_persistent_id((
                    "asset_folder",
                    kind == AssetKind::Sounds,
                    name,
                    occurrence,
                ));
                let details = folders_ui::folder_details(*open);
                let (thumbnail, collage) = if *open {
                    (Some(folders::folder_icon()), None)
                } else {
                    let mut slots = [None, None, None, None];
                    match kind {
                        AssetKind::Costumes => {
                            for (slot, &m) in slots.iter_mut().zip(members.iter().take(4)) {
                                *slot = thumbnails::source(state, &target.id, m);
                            }
                        }
                        AssetKind::Sounds => {
                            for slot in slots.iter_mut().take(members.len().min(4)) {
                                *slot = Some(sound_icon.clone());
                            }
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
                    // Folder tiles always paint an icon or a collage, so the label is always at
                    // the bottom (sprite-selector-item.jsx:33-46).
                    has_preview: true,
                    background_tint: Some(folders::folder_color(name)),
                    collage,
                    thumbnail_backdrop: None,
                    thumbnail_checkerboard: false,
                    hover_fill: None,
                    pane_background: None,
                };
                let item = selector_item::draw(ui, &painter, item_rect, item_id, &options, theme);

                if item.response.secondary_clicked()
                    && let Some(pos) = ui.ctx().pointer_interact_pos()
                {
                    folders_ui::open_folder_context_menu(ui, menu_id, pos, name);
                }
                if item.response.drag_started() {
                    drag = DragState {
                        from: disp_idx,
                        active: true,
                        pos: item_rect.center(),
                    };
                }
                if item.response.dragged() {
                    if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                        drag.pos = p;
                        drag.active = true;
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                if item.response.drag_stopped()
                    && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                {
                    if rect.contains(p) && !crate::backpack::is_drop_area(ui.ctx(), p) {
                        let new_disp = index_at(p, rect, scroll.offset, display_count);
                        if new_disp != drag.from
                            && let Some(plan) =
                                folders::plan_reorder(display_items, count, drag.from, new_disp)
                        {
                            folders_ui::send_folder_reorder(
                                rt,
                                folder_kind,
                                Some(&target.id),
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
                if drag.active {
                    if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                        && index_at(p, rect, scroll.offset, display_count) == disp_idx
                    {
                        painter.rect_stroke(
                            item_rect.expand(2.0),
                            10.0,
                            Stroke::new(2.0, theme.looks_secondary),
                            StrokeKind::Outside,
                        );
                    }
                    if drag.from == disp_idx {
                        painter.rect_filled(item_rect, 8.0, theme.ui_black_transparent);
                    }
                }
            }
            DisplayItem::Item {
                real_index,
                label,
                in_folder,
            } => {
                let index = *real_index;
                let item_id =
                    ui.make_persistent_id(("asset_item", kind == AssetKind::Sounds, index));
                let (details, thumbnail, placeholder) = match kind {
                    AssetKind::Costumes => {
                        let Some(costume) = target.costumes.get(index) else {
                            continue;
                        };
                        (
                            costume_details(costume),
                            thumbnails::source(state, &target.id, index),
                            None,
                        )
                    }
                    AssetKind::Sounds => {
                        let Some(sound) = target.sounds.get(index) else {
                            continue;
                        };
                        (Some(sound_details(sound)), None, Some(sound_icon.clone()))
                    }
                };
                let show_delete = (match kind {
                    AssetKind::Costumes => count > 1,
                    AssetKind::Sounds => true,
                }) && settings.as_ref().is_none_or(|settings| {
                    settings.show_asset_delete(match kind {
                        AssetKind::Costumes => rw_addons::theme::AssetKind::Costume,
                        AssetKind::Sounds => rw_addons::theme::AssetKind::Sound,
                    })
                });
                // A costume tile always owns a costumeURL upstream, and a sound tile always paints
                // the sound icon, so the preview row is reserved before either source is ready.
                let has_preview = kind == AssetKind::Costumes || placeholder.is_some();
                let options = ItemOptions {
                    name: label,
                    details: details.as_deref(),
                    number: Some(index + 1),
                    selected: index == selected,
                    show_delete,
                    thumbnail,
                    placeholder,
                    has_preview,
                    background_tint: in_folder.as_deref().map(folders::folder_color),
                    collage: None,
                    thumbnail_backdrop: None,
                    thumbnail_checkerboard: false,
                    hover_fill: None,
                    pane_background: None,
                };
                let mut item_painter = painter.clone();
                if reorder_costumes && drag.active && drag.from == disp_idx {
                    // scratch-gui components/asset-panel/selector.css:81-84.
                    item_painter.set_opacity(0.0);
                    painter.rect_filled(item_rect, 8.0, Color32::from_black_alpha(38));
                }
                let item =
                    selector_item::draw(ui, &item_painter, item_rect, item_id, &options, theme);
                let delete_this = item.delete_clicked;

                if delete_this {
                    delete_index = Some(index);
                }
                let menu_position = if index == 0
                    && crate::take_pixel_action(
                        ui.ctx(),
                        match kind {
                            AssetKind::Costumes => "context-costume",
                            AssetKind::Sounds => "context-sound",
                        },
                    ) {
                    Some(item_rect.center())
                } else if item.response.secondary_clicked() {
                    ui.ctx().pointer_interact_pos()
                } else {
                    None
                };
                if !delete_this && let Some(pos) = menu_position {
                    open_item_menu(
                        ui,
                        menu_id,
                        pos,
                        kind,
                        index,
                        disp_idx,
                        display_items,
                        (count, &target.id),
                        folders_enabled,
                        in_folder.as_deref(),
                        &folders::all_folder_names(display_items),
                    );
                }
                if item.response.drag_started() {
                    let (backpack_kind, asset_id) = match kind {
                        AssetKind::Costumes => (
                            crate::backpack::Kind::Costume,
                            &target.costumes[index].asset_id,
                        ),
                        AssetKind::Sounds => {
                            (crate::backpack::Kind::Sound, &target.sounds[index].asset_id)
                        }
                    };
                    crate::backpack::drag_asset(
                        ui.ctx(),
                        backpack_kind,
                        &target.id,
                        index,
                        asset_id,
                    );
                    drag = DragState {
                        from: disp_idx,
                        active: true,
                        pos: item_rect.center(),
                    };
                }
                if item.response.dragged() {
                    if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                        drag.pos = p;
                        drag.active = true;
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                if !reorder_costumes
                    && item.response.drag_stopped()
                    && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                {
                    if rect.contains(p) && !crate::backpack::is_drop_area(ui.ctx(), p) {
                        let new_disp = index_at(p, rect, scroll.offset, display_count);
                        if new_disp != drag.from {
                            if folders_enabled {
                                if let Some(plan) =
                                    folders::plan_reorder(display_items, count, drag.from, new_disp)
                                {
                                    folders_ui::send_folder_reorder(
                                        rt,
                                        folder_kind,
                                        Some(&target.id),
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
                            ) =
                                (display_items.get(drag.from), display_items.get(new_disp))
                                && from_real != to_real
                            {
                                let method = match kind {
                                    AssetKind::Costumes => "reorderCostume",
                                    AssetKind::Sounds => "reorderSound",
                                };
                                rt.send(raw(
                                    method,
                                    format!(
                                        "[{},{},{}]",
                                        widgets::json_string(&target.id),
                                        from_real,
                                        to_real
                                    ),
                                ));
                            }
                        }
                    }
                    drag.active = false;
                    widgets::clear_drag_preview(ui.ctx());
                }
                if !delete_this && item.response.clicked() && !item.response.dragged() {
                    clicked_index = Some(index);
                }

                if !reorder_costumes && drag.active {
                    if let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
                        && rect.contains(p)
                        && index_at(p, rect, scroll.offset, display_count) == disp_idx
                    {
                        painter.rect_stroke(
                            item_rect.expand(2.0),
                            10.0,
                            Stroke::new(2.0, theme.looks_secondary),
                            StrokeKind::Outside,
                        );
                    }
                    if drag.from == disp_idx {
                        painter.rect_filled(item_rect, 8.0, theme.ui_black_transparent);
                    }
                }
            }
        }
    }

    drop(paint_perf);

    if reorder_costumes && drag.active && !ui.input(|i| i.pointer.primary_down()) {
        if let Some(to) = costume_drop
            && to != drag.from
            && ui.input(|i| i.pointer.primary_released())
        {
            rt.send(raw(
                "reorderCostume",
                serde_json::json!([target.id, drag.from, to]).to_string(),
            ));
        }
        drag.active = false;
        widgets::clear_drag_preview(ui.ctx());
    }

    // トップレベル DragLayer へドラッグ中プレビューを共有（一覧クリップ外でも表示）
    if drag.active {
        let preview = match display_items.get(drag.from) {
            Some(DisplayItem::Folder { name, .. }) => Some(widgets::DragPreview {
                source: Some(folders::folder_icon()),
                label: name.clone(),
                tint: Some(folders::folder_color(name)),
            }),
            Some(DisplayItem::Item {
                real_index, label, ..
            }) => {
                let source = match kind {
                    AssetKind::Costumes => thumbnails::source(state, &target.id, *real_index),
                    AssetKind::Sounds => Some(sound_icon.clone()),
                };
                Some(widgets::DragPreview {
                    source,
                    label: label.clone(),
                    tint: None,
                })
            }
            None => None,
        };
        if let Some(preview) = preview {
            widgets::set_drag_preview(ui.ctx(), preview);
        }
    } else {
        drag.from = 0;
    }
    ui.data_mut(|d| d.insert_temp(drag_id, drag));

    // 縦スクロールバー。`.list-area { overflow-y: auto; overflow-x: hidden }`
    // (selector.css:44-52) のネイティブバーは環境依存のブラウザ UI で `reference/` に値が無いため、
    // スプライト一覧 (`target_pane/sprite_list.rs`) と同じ 6px のオーバーレイサムでスクロール位置を
    // 見せ、ドラッグ操作も提供する。タイルは `margin: auto` の中央寄せのまま（バーは内容の上に重ねる）。
    let max_scroll = (content_h - rect.height()).max(0.0);
    if max_scroll > 0.0 && rect.height() > 16.0 {
        let track_w = 6.0;
        let track_x = if rw_i18n::is_rtl() {
            rect.left() + 2.0
        } else {
            rect.right() - track_w - 2.0
        };
        let track = Rect::from_min_size(
            Pos2::new(track_x, rect.top() + 4.0),
            Vec2::new(track_w, (rect.height() - 8.0).max(16.0)),
        );
        let ratio = (rect.height() / content_h).clamp(0.1, 1.0);
        let thumb_h = (track.height() * ratio).max(20.0).min(track.height());
        let travel = (track.height() - thumb_h).max(1.0);
        let thumb_y = track.top() + (scroll.offset / max_scroll) * travel;
        let thumb = Rect::from_min_size(
            Pos2::new(track.left(), thumb_y),
            Vec2::new(track_w, thumb_h),
        );
        let bar_response = ui.interact(
            track.expand2(Vec2::new(3.0, 0.0)),
            scroll_id.with("scrollbar"),
            egui::Sense::click_and_drag(),
        );
        if (bar_response.dragged() || bar_response.clicked())
            && !state.modals.any_modal_open()
            && let Some(p) = ui.ctx().input(|i| i.pointer.interact_pos())
        {
            let frac = ((p.y - track.top() - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
            scroll.offset = (frac * max_scroll).round();
            ui.data_mut(|d| d.insert_temp(scroll_id, scroll.clone()));
            ui.ctx().request_repaint();
        }
        let thumb_alpha = if bar_response.hovered() || bar_response.dragged() {
            115
        } else {
            64
        };
        let thumb_color = if theme.mode == rw_theme::Mode::Dark {
            Color32::from_white_alpha(thumb_alpha)
        } else {
            Color32::from_black_alpha(thumb_alpha)
        };
        painter.rect_filled(thumb, 3.0, thumb_color);
    }

    crate::perf::scroll_offset("asset-list", scroll.offset);
    let target_id = target.id.clone();

    // 追加ボタン（`.new-buttons { bottom: 0; padding: 0.75rem 0; }`）
    if kind != AssetKind::Sounds || state.audio_supported {
        let main_btn = settings
            .as_deref()
            .map_or(MAIN_BUTTON, |s| s.compact().action_menu_button_size);
        let main_rect = Rect::from_center_size(
            Pos2::new(
                rect.center().x,
                rect.bottom() - NEW_BUTTONS_PADDING - main_btn / 2.0,
            ),
            Vec2::splat(main_btn),
        );
        let mut spec = action_spec(kind, is_stage);
        let asset = match kind {
            AssetKind::Costumes if is_stage => "backdrop",
            AssetKind::Costumes => "costume",
            AssetKind::Sounds => "sound",
        };
        if kind == AssetKind::Costumes {
            action_menu::apply_hd_upload(ui.ctx(), asset, &mut spec);
        }
        action_menu::apply_default(ui.ctx(), asset, &mut spec);
        action_menu::show(ui, menu_id.with("add"), main_rect, &spec, state, rt, theme);
    }

    // 削除・選択の反映
    let mut return_selected = Some(selected);
    if let Some(index) = delete_index {
        let method = match kind {
            AssetKind::Costumes => "deleteCostume",
            AssetKind::Sounds => "deleteSound",
        };
        if kind == AssetKind::Sounds {
            rt.send(raw(
                method,
                serde_json::json!([index, target_id]).to_string(),
            ));
            return_selected = Some(index.max(selected).saturating_sub(1));
        } else {
            rt.send(raw(method, format!("[{index}]")));
        }
    } else if let Some(index) = clicked_index {
        if kind == AssetKind::Sounds {
            ui.data_mut(|data| data.remove::<(usize, usize)>(selection_id));
        }
        if kind == AssetKind::Costumes {
            rt.send(raw("setCostume", format!("[{index}]")));
        }
        return_selected = Some(index);
    }

    if let Some(menu_result) = widgets::show_context_menu_ext(ui, menu_id, theme, rt) {
        match menu_result {
            MenuResult::Command(rw_core::Command::Raw { method, args_json }) => {
                if kind == AssetKind::Sounds
                    && let Ok((index, id)) = serde_json::from_str::<(usize, String)>(&args_json)
                    && id == target_id
                {
                    if method == "duplicateSound" {
                        ui.data_mut(|data| data.insert_temp(selection_id, (count + 1, index + 1)));
                    } else if method == "deleteSound" {
                        return_selected = Some(index.max(selected).saturating_sub(1));
                    }
                }
            }
            MenuResult::Local(action) => {
                // `move-to-top-bottom/userscript.js:4-46`: reorder the original asset and then
                // select the moved row (upstream clicks `ctx.target` in a microtask).
                let method = match kind {
                    AssetKind::Costumes => "reorderCostume",
                    AssetKind::Sounds => "reorderSound",
                };
                let destination = if action == "asset-move-top" {
                    Some(0)
                } else if action == "asset-move-bottom" {
                    Some(count.saturating_sub(1))
                } else {
                    None
                };
                if let Some(destination) = destination {
                    let index = ui
                        .data(|data| data.get_temp::<usize>(menu_id.with("asset-index")))
                        .unwrap_or(0);
                    rt.send(raw(
                        method,
                        serde_json::json!([target_id, index, destination]).to_string(),
                    ));
                    // `ctx.target.click()` selects the moved tile after the reorder
                    // (userscript.js:15-19,37-41).
                    if kind == AssetKind::Sounds {
                        ui.data_mut(|data| {
                            data.insert_temp(selection_id, (count, destination));
                        });
                    } else {
                        rt.send(raw("setCostume", format!("[{destination}]")));
                    }
                    return_selected = Some(destination);
                }
                let selected_key = selected.to_string();
                folders_ui::handle_folder_menu_action(
                    &action,
                    folder_kind,
                    Some(target_id.clone()),
                    Some(&selected_key),
                    |idx_str| {
                        let idx = idx_str.parse::<usize>().unwrap_or(0);
                        layout
                            .names
                            .get(idx)
                            .map(|n| folders::split_name(n).1.to_owned())
                            .unwrap_or_default()
                    },
                    &mut state.modals,
                    &mut pane,
                    rt,
                );
            }
            MenuResult::Command(_) => {}
        }
    }

    folders_ui::sync_current_folder(
        &mut pane,
        folder_kind,
        selected_folder.as_deref(),
        folders_enabled,
    );
    folders_ui::save_pane_state(ui, pane_id, pane);
    return_selected
}

fn asset_target(state: &AppState) -> Option<&Target> {
    state
        .editing()
        .or_else(|| state.targets.iter().find(|target| target.is_stage))
}

struct DisplayLayout {
    names: Vec<String>,
    items: Vec<DisplayItem>,
    open_folders: HashSet<String>,
    folders_enabled: bool,
}

fn display_layout(
    ui: &Ui,
    target: &Target,
    kind: AssetKind,
    settings: Option<&rw_addons::SettingsStore>,
    open_folders: &HashSet<String>,
) -> Arc<DisplayLayout> {
    let id = egui::Id::new(("asset-display-layout", kind == AssetKind::Sounds));
    let folders_enabled = settings.is_some_and(|settings| settings.enabled("folders"));
    let names = || {
        let costumes = (kind == AssetKind::Costumes)
            .then_some(target.costumes.as_slice())
            .unwrap_or(&[]);
        let sounds = (kind == AssetKind::Sounds)
            .then_some(target.sounds.as_slice())
            .unwrap_or(&[]);
        costumes
            .iter()
            .map(|asset| asset.name.as_str())
            .chain(sounds.iter().map(|asset| asset.name.as_str()))
    };
    if let Some(layout) = ui.data(|data| data.get_temp::<Arc<DisplayLayout>>(id))
        && layout.folders_enabled == folders_enabled
        && (!folders_enabled || &layout.open_folders == open_folders)
        && layout.names.iter().map(String::as_str).eq(names())
    {
        return layout;
    }
    let names: Vec<&str> = names().collect();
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
    let layout = Arc::new(DisplayLayout {
        names: names.into_iter().map(ToOwned::to_owned).collect(),
        items,
        open_folders: open_folders.clone(),
        folders_enabled,
    });
    ui.data_mut(|data| data.insert_temp(id, layout.clone()));
    layout
}

fn costume_details(costume: &Costume) -> Option<String> {
    let [w, h] = costume.size?;
    let resolution = if costume.bitmap_resolution > 0.0 {
        costume.bitmap_resolution
    } else {
        1.0
    };
    Some(format!(
        "{} x {}",
        (w / resolution).ceil() as i64,
        (h / resolution).ceil() as i64
    ))
}

fn sound_details(sound: &Sound) -> String {
    if sound.rate == 0 {
        "0.00".to_string()
    } else {
        format!("{:.2}", sound.sample_count as f64 / sound.rate as f64)
    }
}

#[allow(clippy::too_many_arguments)]
fn open_item_menu(
    ui: &Ui,
    id: egui::Id,
    pos: Pos2,
    kind: AssetKind,
    index: usize,
    display_index: usize,
    display_items: &[DisplayItem],
    (count, target): (usize, &str),
    folders_enabled: bool,
    current_folder: Option<&str>,
    all_folders: &[String],
) {
    // The context menu resolves outside the per-tile loop; remember which asset opened it so a
    // local "move to top/bottom" action can reorder the right original index
    // (move-to-top-bottom/userscript.js:4-46).
    ui.data_mut(|data| data.insert_temp(id.with("asset-index"), index));
    let args = if kind == AssetKind::Sounds {
        serde_json::json!([index, target]).to_string()
    } else {
        format!("[{index}]")
    };
    let (duplicate, export) = match kind {
        AssetKind::Costumes => ("duplicateCostume", "exportCostume"),
        AssetKind::Sounds => ("duplicateSound", "exportSound"),
    };
    let delete = match kind {
        AssetKind::Costumes => "deleteCostume",
        AssetKind::Sounds => "deleteSound",
    };
    let mut items = vec![
        ContextMenuItem {
            label: rw_i18n::t("gui.spriteSelectorItem.contextMenuDuplicate", "duplicate"),
            dangerous: false,
            bordered: false,
            command: raw(duplicate, args.clone()),
            local_action: None,
        },
        ContextMenuItem {
            label: rw_i18n::t("gui.spriteSelectorItem.contextMenuExport", "export"),
            dangerous: false,
            bordered: false,
            command: raw(export, args.clone()),
            local_action: None,
        },
    ];
    if rw_addons::Addons::settings_for(ui.ctx())
        .is_some_and(|settings| settings.enabled("move-to-top-bottom"))
    {
        if folders_enabled {
            let folder_kind = match kind {
                AssetKind::Costumes => "costume",
                AssetKind::Sounds => "sound",
            };
            let last_disp = display_items.len().saturating_sub(1);
            // Scratch Addons addons/move-to-top-bottom/userscript.js:22,44 (label: msg("top"/"bottom")),
            // addons-l10n/en.json `move-to-top-bottom/top|bottom` = "move to top" / "move to bottom".
            let labels = [
                rw_i18n::addon_msg_or("move-to-top-bottom/top", "move to top"),
                rw_i18n::addon_msg_or("move-to-top-bottom/bottom", "move to bottom"),
            ];
            for (dest_disp, label) in [(0, labels[0]), (last_disp, labels[1])] {
                if display_index != dest_disp
                    && let Some(plan) =
                        folders::plan_reorder(display_items, count, display_index, dest_disp)
                {
                    items.push(ContextMenuItem {
                        label: label.to_owned(),
                        dangerous: false,
                        bordered: false,
                        command: raw(
                            "applyFolderReorder",
                            serde_json::json!([{
                                "kind": folder_kind,
                                "targetId": target,
                                "movingIndices": plan.moving_indices,
                                "insertIndex": plan.insert_index,
                                "newFolder": plan.new_folder,
                                "updateFolder": plan.update_folder,
                            }])
                            .to_string(),
                        ),
                        local_action: None,
                    });
                }
            }
        } else {
            let labels = [
                rw_i18n::addon_msg_or("move-to-top-bottom/top", "move to top"),
                rw_i18n::addon_msg_or("move-to-top-bottom/bottom", "move to bottom"),
            ];
            // userscript.js:4-46 reorders the original asset, then in a microtask emits the
            // targets update, emits the project change, and clicks `ctx.target` (the moved
            // tile) so the selection follows the move. The local action names the destination
            // so this pane can select the moved row after the reorder command.
            for (destination, label, action) in [
                (0, labels[0], "asset-move-top"),
                (count.saturating_sub(1), labels[1], "asset-move-bottom"),
            ] {
                if index != destination {
                    items.push(ContextMenuItem::local(label, false, action));
                }
            }
        }
    }
    if kind == AssetKind::Sounds || count > 1 {
        items.push(ContextMenuItem {
            label: rw_i18n::t("gui.spriteSelectorItem.contextMenuDelete", "delete"),
            dangerous: true,
            bordered: true,
            command: raw(delete, args),
            local_action: None,
        });
    }
    if folders_enabled {
        let idx_key = index.to_string();
        folders_ui::append_asset_folder_menu_items(
            &mut items,
            current_folder,
            all_folders,
            &idx_key,
        );
    }
    widgets::open_context_menu(ui, id, pos, items);
}

fn action_spec(kind: AssetKind, is_stage: bool) -> ActionMenuSpec {
    let (title, main_icon, more) = match kind {
        AssetKind::Costumes if is_stage => (
            rw_i18n::t("gui.costumeTab.addBackdropFromLibrary", "Choose a Backdrop"),
            rw_theme::gui_asset!("components/asset-panel/icon--add-backdrop-lib.svg"),
            vec![
                (
                    "gui.costumeTab.addFileBackdrop",
                    "Upload Backdrop",
                    "uploadBackdrop",
                    rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
                ),
                (
                    "gui.costumeTab.addSurpriseCostume",
                    "Surprise",
                    "surpriseBackdrop",
                    rw_theme::gui_asset!("components/action-menu/icon--surprise.svg"),
                ),
                (
                    "gui.costumeTab.addBlankCostume",
                    "Paint",
                    "paintNewBackdrop",
                    rw_theme::gui_asset!("components/action-menu/icon--paint.svg"),
                ),
                (
                    "gui.costumeTab.addBackdropFromLibrary",
                    "Choose a Backdrop",
                    "openBackdropLibrary",
                    rw_theme::gui_asset!("components/action-menu/icon--search.svg"),
                ),
            ],
        ),
        AssetKind::Costumes => (
            rw_i18n::t("gui.costumeTab.addCostumeFromLibrary", "Choose a Costume"),
            rw_theme::gui_asset!("components/asset-panel/icon--add-costume-lib.svg"),
            vec![
                (
                    "gui.costumeTab.addFileCostume",
                    "Upload Costume",
                    "uploadCostume",
                    rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
                ),
                (
                    "gui.costumeTab.addSurpriseCostume",
                    "Surprise",
                    "surpriseCostume",
                    rw_theme::gui_asset!("components/action-menu/icon--surprise.svg"),
                ),
                (
                    "gui.costumeTab.addBlankCostume",
                    "Paint",
                    "paintNewCostume",
                    rw_theme::gui_asset!("components/action-menu/icon--paint.svg"),
                ),
                (
                    "gui.costumeTab.addCostumeFromLibrary",
                    "Choose a Costume",
                    "openCostumeLibrary",
                    rw_theme::gui_asset!("components/action-menu/icon--search.svg"),
                ),
            ],
        ),
        AssetKind::Sounds => (
            rw_i18n::t("gui.soundTab.addSoundFromLibrary", "Choose a Sound"),
            rw_theme::gui_asset!("components/asset-panel/icon--add-sound-lib.svg"),
            vec![
                (
                    "gui.soundTab.fileUploadSound",
                    "Upload Sound",
                    "uploadSound",
                    rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
                ),
                (
                    "gui.soundTab.surpriseSound",
                    "Surprise",
                    "surpriseSound",
                    rw_theme::gui_asset!("components/action-menu/icon--surprise.svg"),
                ),
                (
                    "gui.soundTab.recordSound",
                    "Record",
                    "recordSound",
                    rw_theme::gui_asset!("components/asset-panel/icon--add-sound-record.svg"),
                ),
                (
                    "gui.soundTab.addSoundFromLibrary",
                    "Choose a Sound",
                    "openSoundLibrary",
                    rw_theme::gui_asset!("components/action-menu/icon--search.svg"),
                ),
            ],
        ),
    };
    ActionMenuSpec {
        title,
        main_icon,
        main_action: library_action(main_method(kind, is_stage)),
        more: more
            .into_iter()
            .map(|(id, default, method, icon)| MoreButton {
                title: rw_i18n::t(id, default),
                icon,
                action: if method.ends_with("Library") {
                    library_action(method)
                } else {
                    raw(method, "[]".to_string())
                },
            })
            .collect(),
        tooltip_place: if rw_i18n::is_rtl() {
            TooltipPlace::Left
        } else {
            TooltipPlace::Right
        },
    }
}

fn library_action(method: &str) -> rw_core::Command {
    use rw_core::LibraryKind;
    let kind = match method {
        "openBackdropLibrary" => LibraryKind::Backdrop,
        "openCostumeLibrary" => LibraryKind::Costume,
        _ => LibraryKind::Sound,
    };
    rw_core::Command::OpenLibrary { kind }
}

fn main_method(kind: AssetKind, is_stage: bool) -> &'static str {
    match kind {
        AssetKind::Costumes if is_stage => "openBackdropLibrary",
        AssetKind::Costumes => "openCostumeLibrary",
        AssetKind::Sounds => "openSoundLibrary",
    }
}

fn index_at(pos: Pos2, rect: Rect, scroll: f32, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let local = (pos.y - rect.top() - ITEM_MARGIN + scroll).max(0.0);
    let index = (local / (ITEM_HEIGHT + ITEM_MARGIN * 2.0)) as usize;
    index.min(count - 1)
}

#[derive(Clone, Default)]
struct ScrollState {
    offset: f32,
    last_selected: Option<usize>,
    last_pass: u64,
}

#[derive(Clone, Default)]
struct DragState {
    from: usize,
    active: bool,
    pos: Pos2,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costume_selector_shrinks_to_leave_room_for_the_canvas_and_padding() {
        for (viewport, expected) in [(1256.0, 127.0), (1257.0, 111.0)] {
            let ctx = egui::Context::default();
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(viewport, 720.0))),
                    ..Default::default()
                },
                |ui| {
                    assert_eq!(
                        selector_width_for(ui.ctx(), AssetKind::Costumes, 660.0),
                        expected
                    );
                    assert_eq!(
                        selector_width_for(ui.ctx(), AssetKind::Sounds, 660.0),
                        150.0
                    );
                },
            )
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn costume_details_use_ceil_and_resolution() {
        let mut costume = Costume {
            bitmap_resolution: 2.0,
            size: Some([101.0, 64.0]),
            ..Costume::default()
        };
        assert_eq!(costume_details(&costume).as_deref(), Some("51 x 32"));
        costume.bitmap_resolution = 1.0;
        assert_eq!(costume_details(&costume).as_deref(), Some("101 x 64"));
        costume.size = None;
        assert_eq!(costume_details(&costume), None);
    }

    #[test]
    fn sound_details_are_seconds_two_decimals() {
        let mut sound = Sound {
            rate: 48000,
            sample_count: 24000,
            ..Sound::default()
        };
        assert_eq!(sound_details(&sound), "0.50");
        sound.rate = 44100;
        sound.sample_count = 66150;
        assert_eq!(sound_details(&sound), "1.50");
        sound.rate = 0;
        assert_eq!(sound_details(&sound), "0.00");
    }

    #[test]
    fn index_at_uses_96px_steps() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(150.0, 400.0));
        assert_eq!(index_at(Pos2::new(75.0, 8.0), rect, 0.0, 5), 0);
        assert_eq!(index_at(Pos2::new(75.0, 104.0), rect, 0.0, 5), 1);
        assert_eq!(index_at(Pos2::new(75.0, 1000.0), rect, 0.0, 5), 4);
        assert_eq!(index_at(Pos2::new(75.0, 104.0), rect, 96.0, 5), 2);
    }
}
