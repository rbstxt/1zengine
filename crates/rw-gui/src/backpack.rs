//! TurboWarp's local Backpack. The browser host owns IndexedDB and Scratch VM assets.

mod label_text;
mod platform;

use std::collections::HashSet;

use egui::{
    Align, Align2, Color32, Context, CornerRadius, DragAndDrop, Id, ImageSource, PointerButton,
    Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use rw_addons::SettingsStore;
use rw_i18n::t;
use rw_theme::{
    TextInput, Theme,
    text::{self, TextStyle},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::target_pane::ContextMenuItem;
use crate::target_pane::selector_item::{self, ItemOptions};
use crate::target_pane::widgets;

const HEADER_MARGIN: f32 = 8.0; // scratch-gui components/backpack/backpack.css:10 (margin-top: 0.5rem = 8px)
const HEADER_PADDING: f32 = 4.0; // scratch-gui components/backpack/backpack.css:13 (padding: 0.25rem = 4px)
const HEADER_BORDER: f32 = 1.0; // scratch-gui components/backpack/backpack.css:11 (border: 1px solid)
const HEADER_RADIUS: u8 = 8; // scratch-gui components/backpack/backpack.css:23,27 ($space = 0.5rem = 8px)
const ROW_HEIGHT: f32 = 88.0; // scratch-gui components/backpack/backpack.css:36 (min-height: 5.5rem = 88px)
const PAGE_SIZE: usize = 20; // scratch-gui containers/backpack.jsx (itemsPerPage = 20)
const TILE: Vec2 = vec2(64.0, 72.0); // scratch-gui components/backpack/backpack.css:76-77 (width: 4rem; height: 4.5rem)
const MARGIN: f32 = 4.0; // scratch-gui components/backpack/backpack.css:78 (margin: 0 0.25rem = 4px)
const FONT_SIZE: f32 = 13.6; // scratch-gui components/backpack/backpack.css:15,67,97 (font-size: 0.85rem = 13.6px)
const DROP_OVERLAY_OPACITY: f32 = 0.75; // scratch-gui components/backpack/backpack.css:59 (opacity: 0.75)
const MORE_RADIUS: u8 = 8; // scratch-gui components/backpack/backpack.css:96 (border-radius: 0.5rem = 8px)
const MORE_PAD: f32 = 8.0; // scratch-gui components/backpack/backpack.css:98 (padding: 0.5rem = 8px)
const MORE_MARGIN: f32 = 8.0; // scratch-gui components/backpack/backpack.css:99 (margin: 0.5rem = 8px)

/// Tiles per row for the backpack list at `width` CSS pixels.
///
/// Without the `expanded-backpack` addon the inner list is the base flex row
/// (`components/backpack/backpack.css:40-49`, a single sideways-scrolling `flex-direction: row`),
/// so everything stays in one unwrapped row. The addon switches the list to `flex-wrap: wrap` with
/// square `0.25rem` item margins (`addons/expanded-backpack/backpack.css:8-22`), so the tiles wrap
/// into as many columns as fit and stack into the taller `rows * 5.5rem` picker. Each wrapping cell
/// is the 64px tile plus `0.25rem` on both sides.
fn columns_for(width: f32, grid: bool) -> usize {
    if !grid {
        return usize::MAX;
    }
    (((width - 1.0) / (TILE.x + MARGIN * 2.0)).floor().max(1.0)) as usize
}

fn header_height(ctx: &Context) -> f32 {
    let label = t("gui.backpack.header", "Backpack");
    // scratch-gui components/backpack/backpack.css:11,13,15 (font-size: 0.85rem; padding: 0.25rem; border: 1px solid)
    // Match Chromium's DOM line-box height directly without a macOS-specific floor so Linux
    // Liberation Sans (15px + 10px = 25px), macOS Helvetica Neue (16px + 10px = 26px), and
    // CJK locales (e.g. 20px + 10px = 30px) align to the exact CSS pixel.
    let text_h = text::measure(ctx, &label, TextStyle::gui(FONT_SIZE))
        .y
        .round()
        .max(1.0);
    text_h + (HEADER_PADDING + HEADER_BORDER) * 2.0
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Costume,
    Sound,
    Script,
    Sprite,
}

impl Kind {
    fn label(self) -> String {
        match self {
            Self::Costume => t("gui.backpack.costumeLabel", "costume"),
            Self::Sound => t("gui.backpack.soundLabel", "sound"),
            Self::Script => t("gui.backpack.scriptLabel", "script"),
            Self::Sprite => t("gui.backpack.spriteLabel", "sprite"),
        }
    }
}

#[derive(Clone, Deserialize)]
struct Item {
    id: u64,
    name: String,
    kind: Kind,
    #[serde(deserialize_with = "thumbnail")]
    thumbnail: egui::load::Bytes,
}

fn thumbnail<'de, D: serde::Deserializer<'de>>(input: D) -> Result<egui::load::Bytes, D::Error> {
    Vec::<u8>::deserialize(input).map(|bytes| egui::load::Bytes::Shared(bytes.into()))
}

#[derive(Clone, Default, Deserialize)]
struct Contents {
    items: Vec<Item>,
    more: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetSource {
    pub(crate) kind: Kind,
    pub(crate) target: String,
    pub(crate) index: usize,
    pub(crate) asset_id: String,
}

#[derive(Clone)]
struct SpriteSource(String);

#[derive(Clone)]
struct SpriteFolderSource {
    name: String,
    sprite_ids: Vec<String>,
}

fn folder_confirm_id() -> Id {
    Id::unique("rw-backpack-folder-confirm")
}

#[derive(Clone)]
struct DraggedItem {
    id: u64,
    kind: Kind,
}

#[derive(Clone)]
struct Command {
    method: &'static str,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    args: Value,
}

fn reply_id() -> Id {
    Id::unique("rw-backpack-reply")
}

fn drop_area_id() -> Id {
    Id::unique("rw-backpack-drop-area")
}

fn commands_id() -> Id {
    Id::unique("rw-backpack-commands")
}

fn context_menu_id() -> Id {
    Id::unique("rw-backpack-context-menu")
}

fn forget_contents_images(ctx: &Context, contents: &Contents) {
    for item in &contents.items {
        ctx.forget_image(&format!("bytes://backpack/{}.png", item.id));
    }
}

fn enqueue(ctx: &Context, method: &'static str, args: Value) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Vec<Command>>(commands_id())
            .push(Command { method, args });
    });
    ctx.request_repaint();
}

pub(crate) fn drag_asset(ctx: &Context, kind: Kind, target: &str, index: usize, asset_id: &str) {
    DragAndDrop::set_payload(
        ctx,
        AssetSource {
            kind,
            target: target.to_owned(),
            index,
            asset_id: asset_id.to_owned(),
        },
    );
}

pub(crate) fn drag_sprite(ctx: &Context, target: &str) {
    DragAndDrop::set_payload(ctx, SpriteSource(target.to_owned()));
}

pub(crate) fn drag_sprite_folder(ctx: &Context, name: &str, sprite_ids: Vec<String>) {
    DragAndDrop::set_payload(
        ctx,
        SpriteFolderSource {
            name: name.to_owned(),
            sprite_ids,
        },
    );
}

pub(crate) fn take_pending_folder_save(ctx: &Context) -> Option<(String, Vec<String>)> {
    ctx.data_mut(|data| {
        let pending = data.get_temp::<(String, Vec<String>)>(folder_confirm_id());
        if pending.is_some() {
            data.remove::<(String, Vec<String>)>(folder_confirm_id());
        }
        pending
    })
}

pub(crate) fn save_sprites(ctx: &Context, sprite_ids: &[String]) {
    for id in sprite_ids {
        enqueue(ctx, "save", json!({ "kind": Kind::Sprite, "target": id }));
    }
}

pub(crate) fn is_drop_area(ctx: &Context, pointer: Pos2) -> bool {
    ctx.data(|data| data.get_temp::<Rect>(drop_area_id()))
        .is_some_and(|area| area.contains(pointer))
}

/// Restore a dragged item onto a compatible editor pane or sprite tile.
pub fn accept(
    ctx: &Context,
    rect: Rect,
    target: Option<&str>,
    allowed: &[Kind],
    position: Option<Pos2>,
) -> Option<Kind> {
    let hit = ctx.input(|input| {
        input.pointer.button_released(PointerButton::Primary)
            && input
                .pointer
                .interact_pos()
                .is_some_and(|point| rect.contains(point))
    });
    if !hit {
        return None;
    }
    let item = DragAndDrop::payload::<DraggedItem>(ctx)?;
    if !allowed.contains(&item.kind) || (item.kind != Kind::Sprite && target.is_none()) {
        return None;
    }
    DragAndDrop::clear_payload(ctx);
    widgets::clear_drag_preview(ctx);
    enqueue(
        ctx,
        "restore",
        json!({
            "id": item.id,
            "target": target,
            "position": position.map(|point| [point.x, point.y]),
        }),
    );
    Some(item.kind)
}

#[derive(Default)]
pub struct Backpack {
    expanded: bool,
    contents: Contents,
    pending: bool,
    limit: usize,
    refresh: bool,
    error: Option<String>,
    rename: Option<(u64, String)>,
}

impl Backpack {
    /// Reserve the strip below the editor before drawing its drag sources.
    pub fn layout(
        &self,
        ctx: &Context,
        panel: Rect,
        settings: &SettingsStore,
        visible: bool,
    ) -> Rect {
        let header_h = header_height(ctx);
        let height = if !visible {
            0.0
        } else if self.expanded {
            HEADER_MARGIN + header_h + ROW_HEIGHT * self.rows(settings)
        } else {
            HEADER_MARGIN + header_h
        };
        let strip = Rect::from_min_max(
            pos2(panel.left(), (panel.bottom() - height).max(panel.top())),
            panel.max,
        );
        ctx.data_mut(|data| {
            if visible && self.expanded {
                data.insert_temp(drop_area_id(), self.list_rect(ctx, strip));
            } else {
                data.remove::<Rect>(drop_area_id());
            }
        });
        strip
    }

    pub fn script_drop_zone(&self, ctx: &Context) -> Option<Rect> {
        ctx.data(|data| data.get_temp(drop_area_id()))
    }

    pub fn save_script(
        &self,
        ctx: &Context,
        target: &str,
        block: String,
        block_ids: Vec<String>,
        thumbnail: String,
    ) {
        enqueue(
            ctx,
            "save",
            json!({
                "kind": Kind::Script, "target": target, "block": block, "blockIds": block_ids, "thumbnail": thumbnail,
            }),
        );
    }

    fn list_rect(&self, ctx: &Context, strip: Rect) -> Rect {
        let header_h = header_height(ctx);
        Rect::from_min_max(
            pos2(
                strip.left(),
                (strip.top() + HEADER_MARGIN + header_h).min(strip.bottom()),
            ),
            strip.max,
        )
    }

    fn rows(&self, settings: &SettingsStore) -> f32 {
        if settings.enabled("expanded-backpack") {
            settings
                .number_setting("expanded-backpack", "rows")
                .clamp(1.0, 4.0) as f32
        } else {
            1.0
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        theme: &Theme,
        settings: &SettingsStore,
        dragging_script: bool,
    ) {
        let ctx = ui.ctx().clone();
        let rtl = rw_i18n::is_rtl();
        if strip.is_positive() {
            let header_h = header_height(&ctx);
            let header = Rect::from_min_size(
                pos2(strip.left(), strip.top() + HEADER_MARGIN),
                vec2(strip.width(), header_h),
            );
            let response = ui
                .interact(header, Id::unique("rw-backpack-header"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            // scratch-gui components/backpack/backpack.css:22-28 (border-top-right/left-radius: $space);
            // editor-stage-left/stageleft.css:30-35 flips the rounded top corner with the stage,
            // and hide-stage/style.css:6-10 squares it while the stage is hidden.
            let [nw, ne, _, _] = rw_addons::Addons::settings_for(ui.ctx())
                .map(|settings| {
                    settings.backpack_header_radius_when(
                        rtl,
                        HEADER_RADIUS,
                        rw_addons::Addons::stage_hidden_for(ui.ctx()),
                    )
                })
                .unwrap_or(if rtl {
                    [HEADER_RADIUS, 0, 0, 0]
                } else {
                    [0, HEADER_RADIUS, 0, 0]
                });
            let corners = CornerRadius {
                nw,
                ne,
                sw: 0,
                se: 0,
            };
            // Paint border-box fill first so the 1px translucent border composites over
            // `$ui-white` rather than the underlying workspace background (`$ui-primary`).
            ui.painter().rect_filled(header, corners, theme.ui_white);
            ui.painter().rect_stroke(
                header,
                corners,
                Stroke::new(HEADER_BORDER, theme.ui_black_transparent),
                StrokeKind::Inside,
            );
            draw_header_label(
                ui,
                header,
                &t("gui.backpack.header", "Backpack"),
                theme.text_primary,
                theme.ui_white,
            );
            let list = self.list_rect(&ctx, strip);
            if self.expanded && list.is_positive() {
                self.show_contents(ui, list, theme, settings, dragging_script);
            }
            if response.clicked() {
                self.expanded = !self.expanded;
                self.error = None;
                if self.expanded {
                    self.limit = PAGE_SIZE;
                    self.refresh = true;
                } else {
                    forget_contents_images(&ctx, &self.contents);
                    self.contents = Contents::default();
                }
                ctx.request_repaint();
            }
        }
        if let Some(action) = widgets::show_context_menu_local(ui, context_menu_id(), theme) {
            if let Some(id_str) = action.strip_prefix("rename:")
                && let Ok(id) = id_str.parse::<u64>()
                && let Some(item) = self.contents.items.iter().find(|item| item.id == id)
            {
                self.rename = Some((id, item.name.clone()));
            } else if let Some(id_str) = action.strip_prefix("delete:")
                && let Ok(id) = id_str.parse::<u64>()
            {
                ctx.forget_image(&format!("bytes://backpack/{id}.png"));
                enqueue(&ctx, "delete", json!({ "id": id }));
            }
        }
        self.rename_dialog(&ctx, theme);
        self.update(&ctx);
    }

    fn show_contents(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: &Theme,
        settings: &SettingsStore,
        dragging_script: bool,
    ) {
        let ctx = ui.ctx().clone();
        let rtl = rw_i18n::is_rtl();
        let border_x = if rtl {
            rect.left() + 0.5
        } else {
            rect.right() - 0.5
        };
        ui.painter().line_segment(
            [pos2(border_x, rect.top()), pos2(border_x, rect.bottom())],
            Stroke::new(1.0, theme.ui_black_transparent),
        );

        let asset = DragAndDrop::payload::<AssetSource>(&ctx);
        let sprite = DragAndDrop::payload::<SpriteSource>(&ctx);
        let folder = DragAndDrop::payload::<SpriteFolderSource>(&ctx);
        let (over, released) = ctx.input(|input| {
            (
                input
                    .pointer
                    .interact_pos()
                    .is_some_and(|point| rect.contains(point)),
                input.pointer.button_released(PointerButton::Primary),
            )
        });
        if over && released {
            if let Some(asset) = &asset {
                enqueue(&ctx, "save", json!(asset.as_ref()));
                DragAndDrop::clear_payload(&ctx);
                widgets::clear_drag_preview(&ctx);
            }
            if let Some(sprite) = &sprite {
                enqueue(
                    &ctx,
                    "save",
                    json!({ "kind": Kind::Sprite, "target": sprite.0 }),
                );
                DragAndDrop::clear_payload(&ctx);
                widgets::clear_drag_preview(&ctx);
            }
            if let Some(folder) = &folder {
                ctx.data_mut(|data| {
                    data.insert_temp(
                        folder_confirm_id(),
                        (folder.name.clone(), folder.sprite_ids.clone()),
                    );
                });
                DragAndDrop::clear_payload(&ctx);
                widgets::clear_drag_preview(&ctx);
            }
        }

        if let Some(error) = &self.error {
            let title = t("gui.backpack.errorBackpack", "Error loading backpack");
            draw_status(ui, rect, &format!("{title}\n{error}"), theme.text_primary);
        } else if self.pending && self.contents.items.is_empty() {
            draw_status(
                ui,
                rect,
                &t("gui.backpack.loadingBackpack", "Loading..."),
                theme.text_primary,
            );
        } else if self.contents.items.is_empty() {
            draw_status(
                ui,
                rect,
                &t("gui.backpack.emptyBackpack", "Backpack is empty"),
                theme.text_primary,
            );
        } else {
            self.tiles(ui, rect, theme, settings);
        }
        if over && (asset.is_some() || sprite.is_some() || folder.is_some() || dragging_script) {
            // scratch-gui components/backpack/backpack.css:59-60 (opacity: 0.75; background-color: $drop-highlight)
            ui.painter().rect_filled(
                rect,
                0,
                theme.drop_highlight.gamma_multiply(DROP_OVERLAY_OPACITY),
            );
        }
    }

    fn tiles(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme, settings: &SettingsStore) {
        let grid = settings.enabled("expanded-backpack");
        let enlarge = grid && settings.bool_setting("expanded-backpack", "upscale");
        let rtl = rw_i18n::is_rtl();
        let menu_id = context_menu_id();
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("rw-backpack-items")
                .max_rect(rect)
                .layout(egui::Layout::top_down(Align::Min)),
        );
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing = Vec2::ZERO;
        let scroll = if grid {
            ScrollArea::vertical()
        } else {
            ScrollArea::horizontal()
        };
        scroll
            .id_salt("rw-backpack-scroll")
            .max_height(rect.height())
            .max_width(rect.width())
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.set_min_width(rect.width());
                // expanded-backpack/backpack.css:8-15 sets the inner list to `flex-wrap: wrap`
                // with `align-items: flex-start` and `height: auto; max-height: 100%`, so items
                // flow left-to-right and wrap onto new rows that stack downward — wrapped rows
                // are what makes the taller (`rows * 5.5rem`) picker show multiple rows.
                //
                // The addon's square `0.25rem` item margins (`backpack.css:19-22`) give an
                // 80px cell. The base row keeps its prior 88px row height (5.5rem picker) with the
                // tile centred, so the no-addon picker is unchanged.
                let cell_size = if grid {
                    TILE + vec2(MARGIN * 2.0, MARGIN * 2.0)
                } else {
                    TILE + vec2(MARGIN * 2.0, ROW_HEIGHT - TILE.y)
                };
                let per_row = columns_for(rect.width(), grid);
                let row_layout = if rtl {
                    egui::Layout::right_to_left(Align::Center)
                } else {
                    egui::Layout::left_to_right(Align::Center)
                };
                for row in self.contents.items.chunks(per_row.max(1)) {
                    // `align-items: flex-start` keeps each wrapped row at its natural height.
                    ui.with_layout(row_layout, |ui| {
                        ui.set_min_width(rect.width());
                        for item in row {
                            let (cell, _) = ui.allocate_exact_size(
                                cell_size,
                                Sense::hover(),
                            );
                            // The base item (`margin: 0 0.25rem`) is centred in the 88px row; with
                            // the addon the 0.25rem margin is square and the item sits at the
                            // row's top-left (`align-items: flex-start`).
                            let tile = if grid {
                                Rect::from_min_size(cell.min + vec2(MARGIN, MARGIN), TILE)
                            } else {
                                Rect::from_center_size(cell.center(), TILE)
                            };
                            let painter = ui.painter_at(tile);
                            painter.rect_filled(tile, 8, theme.ui_primary);
                            let thumb_source = ImageSource::Bytes {
                                uri: format!("bytes://backpack/{}.png", item.id).into(),
                                bytes: item.thumbnail.clone(),
                            };
                            let options = ItemOptions {
                                name: &item.kind.label(),
                                details: Some(&item.name),
                                number: None,
                                selected: false,
                                show_delete: false,
                                thumbnail: Some(thumb_source.clone()),
                                placeholder: None,
                                // A backpack entry always carries its thumbnail bytes.
                                has_preview: true,
                                background_tint: None,
                                collage: None,
                                // expanded-backpack/_manifest_entry.js customCssVariables:
                                // `upscale` true -> var(--ui-white), false -> transparent.
                                thumbnail_backdrop: enlarge.then_some(theme.ui_white),
                                thumbnail_checkerboard: false,
                                hover_fill: Some(theme.ui_primary),
                                pane_background: None,
                            };
                            let response = selector_item::draw_with_thumbnail_limit(
                                ui,
                                &painter,
                                tile,
                                Id::unique(("rw-backpack-item", item.id)),
                                &options,
                                theme,
                                if enlarge { None } else { Some(32.0) },
                            )
                            .response;
                            if response.drag_started() {
                                DragAndDrop::set_payload(
                                    ui.ctx(),
                                    DraggedItem {
                                        id: item.id,
                                        kind: item.kind,
                                    },
                                );
                                widgets::set_drag_preview(
                                    ui.ctx(),
                                    widgets::DragPreview {
                                        source: Some(thumb_source.clone()),
                                        label: item.name.clone(),
                                        tint: None,
                                    },
                                );
                            }
                            if response.dragged() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                widgets::set_drag_preview(
                                    ui.ctx(),
                                    widgets::DragPreview {
                                        source: Some(thumb_source),
                                        label: item.name.clone(),
                                        tint: None,
                                    },
                                );
                            }
                            if response.drag_stopped() {
                                widgets::clear_drag_preview(ui.ctx());
                            }
                            if response.secondary_clicked()
                                && let Some(pos) = ui.ctx().pointer_interact_pos()
                            {
                                let mut items = Vec::new();
                                if item.kind != Kind::Sprite {
                                    items.push(ContextMenuItem::local(
                                        t("tw.spriteSelectorItem.rename", "rename"),
                                        false,
                                        format!("rename:{}", item.id),
                                    ));
                                }
                                // scratch-gui components/context-menu/context-menu.jsx:28-32.
                                items.push(ContextMenuItem::local_dangerous(
                                    t("gui.spriteSelectorItem.contextMenuDelete", "delete"),
                                    true,
                                    format!("delete:{}", item.id),
                                ));
                                widgets::open_context_menu(ui, menu_id, pos, items);
                            }
                        }
                        if self.contents.more
                            && row.last().map(|item| item.id)
                                == self.contents.items.last().map(|item| item.id)
                            && styled_more_button(ui, theme)
                        {
                            self.limit += PAGE_SIZE;
                            self.refresh = true;
                        }
                    });
                }
            });
    }

    fn rename_dialog(&mut self, ctx: &Context, theme: &Theme) {
        let Some((id, name)) = self.rename.as_mut() else {
            return;
        };
        let title = t("tw.backpack.rename", "New name:");
        let mut commit = false;
        let mut cancel = false;
        let item_id = *id;

        let screen = ctx.content_rect();
        // scratch-gui components/prompt/prompt.css:5 (width: 360px border-box -> 352px inner inside 4px*2 border)
        let modal_w = 352.0_f32.min((screen.width() - 32.0).max(260.0));
        let header_h = 50.0; // scratch-gui css/units.css:12, components/modal/modal.css:66 ($library-header-height: 3.125rem = 50px)
        let padding_x = 36.0; // scratch-gui components/prompt/prompt.css:10 (padding: 1.5rem 2.25rem)
        let padding_y = 24.0; // scratch-gui components/prompt/prompt.css:10 (padding: 1.5rem 2.25rem)
        let body_h = padding_y + 19.0 + 12.0 + 48.0 + 24.0 + 42.0 + padding_y;
        let modal_h = header_h + body_h;
        // scratch-gui components/modal/modal.css:21 (margin: 100px auto)
        let top = (screen.top() + 100.0).min((screen.bottom() - modal_h - 16.0).max(16.0));
        let modal_rect = Rect::from_min_size(
            pos2((screen.center().x - modal_w * 0.5).round(), top.round()),
            vec2(modal_w, modal_h),
        );

        let overlay_resp = egui::Area::new(Id::unique("rw-backpack-rename-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(rect, 0.0, theme.ui_modal_overlay);
                resp
            })
            .inner;
        if overlay_resp.clicked() {
            cancel = true;
        }

        egui::Area::new(Id::unique("rw-backpack-rename"))
            .order(egui::Order::Foreground)
            .fixed_pos(modal_rect.min)
            .show(ctx, |ui| {
                // scratch-gui components/modal/modal.css:23,25 (border: 4px solid $ui-white-transparent; border-radius: $space = 8px)
                let outer = modal_rect.expand(4.0);
                ui.painter()
                    .rect_filled(outer, CornerRadius::same(8), theme.ui_white_transparent);
                let header_rect =
                    Rect::from_min_size(modal_rect.min, vec2(modal_rect.width(), header_h));
                let body_rect = Rect::from_min_max(
                    pos2(modal_rect.left(), header_rect.bottom()),
                    modal_rect.max,
                );
                // Inner radius = outer radius 8px - border 4px = 4px (modal.css:23,25)
                ui.painter().rect_filled(
                    header_rect,
                    CornerRadius {
                        nw: 4,
                        ne: 4,
                        sw: 0,
                        se: 0,
                    },
                    theme.ui_modal_header_background,
                );
                ui.painter().rect_filled(
                    body_rect,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 4,
                        se: 4,
                    },
                    theme.ui_modal_background,
                );
                // scratch-gui components/modal/modal.css:74-75 (font-size: 1rem; font-weight: normal)
                text::paint_aligned(
                    ui.painter(),
                    header_rect.center(),
                    Align2::CENTER_CENTER,
                    &title,
                    TextStyle::gui(16.0),
                    theme.ui_modal_header_foreground,
                );
                // scratch-gui components/modal/modal.css:81 (padding: 1rem = 16px)
                // + components/close-button/close-button.css:10,18-21,35-39,63-66
                let rtl = rw_i18n::is_rtl();
                let close_center = if rtl {
                    pos2(header_rect.left() + 16.0 + 14.0, header_rect.center().y)
                } else {
                    pos2(header_rect.right() - 16.0 - 14.0, header_rect.center().y)
                };
                let close_rect = Rect::from_center_size(close_center, vec2(36.0, 36.0));
                let close_resp = ui
                    .interact(
                        close_rect,
                        ui.scope_id().with("bp-rename-close"),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let close_hovered = close_resp.hovered();
                let close_r = if close_hovered { 14.0 * 1.1 } else { 14.0 };
                let ring_w = if close_hovered { 4.0 } else { 2.0 };
                ui.painter()
                    .circle_filled(close_center, close_r, theme.ui_black_transparent);
                ui.painter().circle_stroke(
                    close_center,
                    close_r + ring_w * 0.5,
                    Stroke::new(ring_w, theme.ui_black_transparent),
                );
                let x_r = 6.0; // close-button.css:64-65 (0.75rem = 12px -> half = 6px)
                let x_stroke = Stroke::new(2.0, theme.ui_modal_header_foreground);
                ui.painter().line_segment(
                    [
                        close_center + vec2(-x_r, -x_r),
                        close_center + vec2(x_r, x_r),
                    ],
                    x_stroke,
                );
                ui.painter().line_segment(
                    [
                        close_center + vec2(x_r, -x_r),
                        close_center + vec2(-x_r, x_r),
                    ],
                    x_stroke,
                );
                if close_resp.clicked() {
                    cancel = true;
                }

                let content = Rect::from_min_size(
                    pos2(body_rect.left() + padding_x, body_rect.top() + padding_y),
                    vec2(
                        body_rect.width() - padding_x * 2.0,
                        body_rect.height() - padding_y,
                    ),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                    ui.set_width(content.width());
                    let label_h = 19.0;
                    // scratch-gui components/prompt/prompt.css:19-20 (font-weight: 500; margin: 0 0 0.75rem)
                    text::paint_aligned(
                        ui.painter(),
                        content.min,
                        Align2::LEFT_TOP,
                        &title,
                        TextStyle::gui(16.0).weight(text::Weight::Medium),
                        theme.text_primary,
                    );
                    let mut y = content.top() + label_h + 12.0;

                    // scratch-gui components/prompt/prompt.css:27-37 (height: 3rem = 48px, padding: 0 1rem = 16px, border-radius: 5px, font-size: .875rem = 14px)
                    let input_rect =
                        Rect::from_min_size(pos2(content.left(), y), vec2(content.width(), 48.0));
                    let input_id = ui.scope_id().with(("backpack-rename-input", item_id));
                    let first_frame = !ui
                        .ctx()
                        .data_mut(|data| data.get_temp::<bool>(input_id).unwrap_or(false));
                    let focused = first_frame || ui.memory(|memory| memory.has_focus(input_id));
                    ui.painter().rect(
                        input_rect,
                        CornerRadius::same(5),
                        theme.input_background,
                        if focused {
                            Stroke::new(2.0, theme.looks_secondary)
                        } else {
                            Stroke::new(1.0, theme.ui_black_transparent)
                        },
                        StrokeKind::Inside,
                    );
                    let response = ui.add(
                        TextInput::unframed(
                            name,
                            input_rect.shrink2(vec2(16.0, 0.0)),
                            TextStyle::gui(14.0),
                            theme.text_primary,
                        )
                        .id(input_id),
                    );
                    if first_frame {
                        ui.ctx().data_mut(|data| data.insert_temp(input_id, true));
                        response.request_focus();
                        if let Some(mut edit) = egui::TextEdit::load_state(ui.ctx(), input_id) {
                            edit.cursor
                                .set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    egui::text::CCursor::new(name.chars().count()),
                                )));
                            egui::TextEdit::store_state(ui.ctx(), input_id, edit);
                        }
                    }
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        commit = true;
                    }
                    y += 48.0 + 24.0; // prompt.css:28,33 (height: 3rem; margin-bottom: 1.5rem)

                    // scratch-gui components/prompt/prompt.css:58-80 (padding: 0.75rem 1rem, border-radius: 0.25rem, font-weight: 600, font-size: 0.85rem, gap: 0.5rem)
                    let ok_label = t("gui.prompt.ok", "OK");
                    let cancel_label = t("gui.prompt.cancel", "Cancel");
                    let button_style = TextStyle::gui(13.6).weight(text::Weight::SemiBold);
                    let ok_width = text::measure(ui.ctx(), &ok_label, button_style).x + 32.0;
                    let cancel_width =
                        text::measure(ui.ctx(), &cancel_label, button_style).x + 34.0;
                    let button_y = content.top().max(y) + 1.0;
                    let ok_rect = Rect::from_min_size(
                        pos2(content.right() - ok_width, button_y),
                        vec2(ok_width, 40.0),
                    );
                    let cancel_rect = Rect::from_min_size(
                        pos2(ok_rect.left() - 8.0 - cancel_width, button_y - 1.0),
                        vec2(cancel_width, 42.0),
                    );
                    let ok_resp = ui
                        .interact(ok_rect, ui.scope_id().with("bp-rename-ok"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter()
                        .rect_filled(ok_rect, CornerRadius::same(4), theme.looks_secondary);
                    text::paint_aligned(
                        ui.painter(),
                        ok_rect.center(),
                        Align2::CENTER_CENTER,
                        &ok_label,
                        button_style,
                        Color32::WHITE,
                    );
                    let cancel_resp = ui
                        .interact(
                            cancel_rect,
                            ui.scope_id().with("bp-rename-cancel"),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect(
                        cancel_rect,
                        CornerRadius::same(4),
                        theme.input_background,
                        Stroke::new(1.0, theme.ui_black_transparent),
                        StrokeKind::Inside,
                    );
                    text::paint_aligned(
                        ui.painter(),
                        cancel_rect.center(),
                        Align2::CENTER_CENTER,
                        &cancel_label,
                        button_style,
                        theme.text_primary,
                    );
                    if ok_resp.clicked() {
                        commit = true;
                    }
                    if cancel_resp.clicked() {
                        cancel = true;
                    }
                    let used_height = (button_y + 41.0 + padding_y - content.top()).max(0.0);
                    ui.allocate_rect(
                        Rect::from_min_size(content.min, vec2(content.width(), used_height)),
                        Sense::hover(),
                    );
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if commit && !name.is_empty() {
            enqueue(ctx, "rename", json!({ "id": item_id, "name": name }));
        }
        if commit || cancel {
            self.rename = None;
        }
    }

    fn update(&mut self, ctx: &Context) {
        if let Some(reply) = ctx.data_mut(|data| {
            data.remove_temp::<Option<Result<Option<Contents>, String>>>(reply_id())
                .flatten()
        }) {
            self.pending = false;
            match reply {
                Ok(Some(contents)) if self.expanded => {
                    let next_ids: HashSet<u64> = contents.items.iter().map(|i| i.id).collect();
                    for old in &self.contents.items {
                        if !next_ids.contains(&old.id) {
                            ctx.forget_image(&format!("bytes://backpack/{}.png", old.id));
                        }
                    }
                    self.contents = contents;
                }
                Ok(_) => {}
                Err(message) => self.error = Some(message),
            }
        }
        if self.pending {
            return;
        }
        let commands = ctx.data_mut(|data| {
            data.remove_temp::<Vec<Command>>(commands_id())
                .unwrap_or_default()
        });
        if commands.is_empty() && !self.refresh {
            return;
        }
        let needs_list = self.refresh || commands.iter().any(|command| command.method != "restore");
        self.error = None;
        self.pending = true;
        self.refresh = false;
        platform::dispatch(
            ctx,
            commands,
            (self.expanded && needs_list).then_some(self.limit.max(PAGE_SIZE)),
        );
        ctx.request_repaint();
    }
}

// scratch-gui components/backpack/backpack.css:90-101 (.more)
fn styled_more_button(ui: &mut Ui, theme: &Theme) -> bool {
    let label = t("gui.backpack.more", "More");
    let style = TextStyle::gui(FONT_SIZE).bold(); // backpack.css:95,97 (font-weight: bold; font-size: 0.85rem)
    let text_size = text::measure(ui.ctx(), &label, style);
    let btn_size = text_size + vec2(MORE_PAD * 2.0, MORE_PAD * 2.0); // backpack.css:98 (padding: 0.5rem)
    let (outer, _) = ui.allocate_exact_size(
        btn_size + vec2(MORE_MARGIN * 2.0, MORE_MARGIN * 2.0), // backpack.css:99 (margin: 0.5rem)
        Sense::hover(),
    );
    let btn_rect = Rect::from_center_size(outer.center(), btn_size);
    let response = ui
        .interact(btn_rect, Id::unique("rw-backpack-more"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(
        btn_rect,
        CornerRadius::same(MORE_RADIUS),
        theme.looks_secondary,
    ); // backpack.css:91,96
    text::paint_aligned(
        ui.painter(),
        btn_rect.center(),
        Align2::CENTER_CENTER,
        &label,
        style,
        theme.ui_white, // scratch-gui components/backpack/backpack.css:92 (color: $ui-white)
    );
    response.clicked()
}

fn draw_status(ui: &Ui, rect: Rect, label: &str, color: Color32) {
    text::paint_aligned(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        TextStyle::gui(FONT_SIZE),
        color,
    );
}

/// `.backpack-header` label: HTML text on the opaque `$ui-white` fill, so the browser
/// rasterizes it with LCD subpixel antialiasing (scratch-gui
/// components/backpack/backpack.css:11-15). Falls back to the shared text path when
/// the opaque-canvas tile is unavailable.
fn draw_header_label(ui: &Ui, rect: Rect, label: &str, color: Color32, background: Color32) {
    let style = TextStyle::gui(FONT_SIZE); // backpack.css:15 (font-size: 0.85rem = 13.6px)
    // This is a padded block with an inline line box, rather than a flex row.
    // scratch-gui components/backpack/backpack.css:9-16.
    let layout = text::layout(ui.ctx(), label, style, text::Overflow::Visible);
    let position = pos2(
        rect.center().x - layout.size.x * 0.5,
        rect.top() + HEADER_BORDER + HEADER_PADDING,
    );
    #[cfg(target_arch = "wasm32")]
    {
        // `.backpack-header` draws its 1px border inside the box (backpack.css:11), so the
        // opaque label tile must stay within that border's inner edge.
        let header_interior = rect.shrink(HEADER_BORDER);
        if label_text::paint_opaque_at(
            ui.painter(),
            position,
            header_interior,
            &layout,
            style,
            color,
            background,
        )
        .is_some()
        {
            return;
        }
    }
    let _ = background;
    layout.paint(ui.painter(), position, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_backpack_layout_tracks_measured_text_height_and_paints_border() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let settings = SettingsStore::default();
        let mut backpack = Backpack::default();
        let panel = Rect::from_min_size(pos2(0.0, 92.0), vec2(782.0, 628.0));

        let mut strip = Rect::NOTHING;
        let mut expected_header_h = 0.0;
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let label = t("gui.backpack.header", "Backpack");
            let text_h = text::measure(&ctx, &label, TextStyle::gui(FONT_SIZE))
                .y
                .round()
                .max(1.0);
            expected_header_h = text_h + (HEADER_PADDING + HEADER_BORDER) * 2.0;
            strip = backpack.layout(&ctx, panel, &settings, true);
            backpack.show(ui, strip, &theme, &settings, false);
        });

        assert_eq!(strip.left(), 0.0);
        assert_eq!(strip.right(), 782.0);
        assert_eq!(strip.bottom(), 720.0);
        assert_eq!(
            strip.height(),
            HEADER_MARGIN + expected_header_h,
            "Collapsed backpack height must equal 8px margin + measured text height + 10px padding/border"
        );
        let expected_header_rect = Rect::from_min_size(
            pos2(0.0, strip.top() + HEADER_MARGIN),
            vec2(782.0, expected_header_h),
        );
        let saw_header_fill = output.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                egui::epaint::Shape::Rect(r)
                    if r.rect == expected_header_rect
                        && r.fill == theme.ui_white
                        && r.corner_radius == CornerRadius { nw: 0, ne: HEADER_RADIUS, sw: 0, se: 0 }
            )
        });
        let saw_header_border = output.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                egui::epaint::Shape::Rect(r)
                    if r.rect == expected_header_rect
                        && r.stroke == Stroke::new(HEADER_BORDER, theme.ui_black_transparent)
            )
        });
        output.drop_without_applying_deltas();
        assert!(
            saw_header_fill,
            "Expected backpack header fill rect {expected_header_rect:?}"
        );
        assert!(
            saw_header_border,
            "Expected backpack header 1px border rect {expected_header_rect:?}"
        );
    }

    #[test]
    fn expanded_backpack_wraps_into_multiple_columns() {
        // 782px picker, 72px cells → 10 whole columns (782-1 = 781, 781/72 = 10.8).
        assert_eq!(columns_for(782.0, true), 10);
        assert_eq!(columns_for(152.0, true), 2);
        // A narrower strip still keeps one column (never zero).
        assert_eq!(columns_for(30.0, true), 1);
        // Without the addon the list stays a single sideways-scrolling row.
        assert_eq!(columns_for(782.0, false), usize::MAX);
    }
}
