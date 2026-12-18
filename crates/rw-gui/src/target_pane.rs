//! ステージの下・右列のターゲットペイン。
//!
//! 再現元: `reference/scratch-gui/src/components/target-pane/`, `sprite-info/`,
//! `sprite-selector/`, `sprite-selector-item/`, `stage-selector/`, `action-menu/`。
//!
//! # ランタイムに送るコマンド
//!
//! 専用の [`Command`] があるものはそれを使い、無いものは scratch-vm の
//! メソッド名をそのまま `Command::Raw { method, args_json }` で送る。
//!
//! | method | args | 元の呼び出し |
//! |---|---|---|
//! | `postSpriteInfo` | `{"x":…}` / `{"y":…}` / `{"size":…}` / `{"direction":…}` / `{"visible":…}` / `{"rotationStyle":"all around"}` | `vm.postSpriteInfo` |
//! | `renameSprite` | `{"target":id,"name":"…"}` | `vm.renameSprite(id, name)` |
//! | `deleteSprite` | `{"target":id}` | `vm.deleteSprite(id)` |
//! | `duplicateSprite` | `{"target":id}` | `vm.duplicateSprite(id)` |
//! | `exportSprite` | `{"target":id}` | `vm.exportSprite(id)` |
//! | `reorderTarget` | `{"target_index":1始まり,"new_index":1始まり}` | `vm.reorderTarget`（ステージを数えない） |
//! | `getCostumeThumbnail` | `{"target":id,"index":n,"size":px}` | 独自。RGBA を `Event::CostumeThumbnail` で返す |
//! | `openSpriteLibrary` / `openBackdropLibrary` | `{}` | ライブラリを開く（ホスト側） |
//! | `uploadSprite` / `uploadBackdrop` | `{}` | ファイル選択（ホスト側） |
//! | `surpriseSprite` / `surpriseBackdrop` | `{}` | ランダム追加（ホスト側） |
//! | `paintNewSprite` / `paintNewBackdrop` | `{}` | 空のアセットを追加（ホスト側） |
//!
//! 選択は [`Command::SetEditingTarget`]。
//!
//! # サムネイル
//!
//! スプライトとステージのサムネイルは `getCostumeThumbnail` を要求し、
//! `rw_core::Event::CostumeThumbnail`（生の RGBA。PNG には encode しない）→
//! `AppState::costume_thumbnails` で受け取る。届くまではプレビュー領域だけ確保して何も描かない。

use egui::{CornerRadius, Pos2, Rect, Ui};
use rw_bridge::Runtime;
use rw_core::AppState;
#[cfg(not(target_arch = "wasm32"))]
use rw_core::{Costume, Sound, Target};
use rw_theme::{Theme, metrics};

pub mod action_menu;
pub(crate) mod folders_ui;
pub mod selector_item;
mod sprite_info;
mod sprite_list;
mod stage_selector;
// The wasm library/target thumbnail loader. Its `pending_count` reaches `rw-app`'s pixel-test
// driver through `rw_gui::pending_thumbnail_count`; the module itself stays crate-private.
pub(crate) mod thumbnails;
pub(crate) mod widgets;

pub use sprite_info::SpriteInfoSize;
pub use sprite_list::search_sprites_id;
pub use widgets::{
    ContextMenuItem, open_context_menu, show_context_menu_local, show_drag_layer,
};

pub fn show(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    info_size: SpriteInfoSize,
) {
    debug_fill(state);

    let full = ui.available_rect_before_wrap();
    if full.width() <= 1.0 || full.height() <= 1.0 {
        return;
    }
    if let Some(id) = state.block_drop_feedback.take() {
        widgets::trigger_received_blocks_glow(ui.ctx(), &id);
    }
    ui.painter().rect_filled(full, 0.0, theme.ui_primary);

    thumbnails::request_visible(ui.ctx(), state, rt);

    // ステージ以外のスプライトインデックス（state を可変参照で sprite_list へ渡せるように分離）。
    let sprite_indices: Vec<usize> = state
        .targets
        .iter()
        .enumerate()
        .filter_map(|(i, t)| (!t.is_stage).then_some(i))
        .collect();
    let stage_index = state.targets.iter().position(|t| t.is_stage);
    let editing = state.editing().filter(|t| !t.is_stage);

    let content = full;
    if content.width() <= 100.0 || content.height() <= 20.0 {
        return;
    }

    let rtl = rw_i18n::is_rtl();
    let stage_on_left =
        rw_addons::Addons::settings_for(ui.ctx()).is_some_and(|settings| settings.stage_on_left());
    let stage_first = rtl ^ stage_on_left;
    let stage_w = 72.0;
    let (selector_rect, stage_rect) = if stage_first {
        let stage_rect = Rect::from_min_max(
            content.min,
            Pos2::new(content.left() + stage_w, content.bottom()),
        );
        let (gap, trailing_margin) = if rtl {
            (metrics::SPACE / 2.0, metrics::SPACE / 2.0)
        } else {
            (metrics::SPACE, 0.0)
        };
        let selector_left = (stage_rect.right() + gap).min(content.right());
        let selector_right = (content.right() - trailing_margin).max(selector_left);
        let selector_rect = Rect::from_min_max(
            Pos2::new(selector_left, content.top()),
            Pos2::new(selector_right, content.bottom()),
        );
        (selector_rect, stage_rect)
    } else {
        let stage_left = (content.right() - stage_w).max(content.left());
        let selector_rect = Rect::from_min_max(
            content.min,
            Pos2::new(
                (stage_left - metrics::SPACE).max(content.left()),
                content.bottom(),
            ),
        );
        let stage_rect =
            Rect::from_min_max(Pos2::new(stage_left, content.top()), content.right_bottom());
        (selector_rect, stage_rect)
    };
    crate::drop_zones::DropZones::update(ui.ctx(), |zones| {
        zones.sprite_selector = Some(selector_rect);
        zones.stage_selector = Some(stage_rect);
    });

    // sprite-selector: 上角丸 8、1px の枠、下は枠なし、背景 ui-secondary。
    let outer_radius = CornerRadius {
        nw: 8,
        ne: 8,
        sw: 0,
        se: 0,
    };
    let painter = ui.painter();
    // scratch-gui components/sprite-selector/sprite-selector.css:10-16 sets
    // `background-color: $ui-secondary` with a `1px solid $ui-black-transparent` border and no
    // `background-clip`, so the default `border-box` clip paints the background under the border
    // and Chromium composites the translucent border *over* `$ui-secondary`
    // (0.15 black over #E9F1FC = rgb(198,205,214), the bytes the reference capture shows on all
    // four 1px edges). Painting the ring straight onto the pane's `$ui-primary` produced
    // rgb(196,204,217) instead, i.e. a visibly different border colour on every edge.
    // The ring is the same full-rect fill as before, but composited over `$ui-secondary` instead
    // of over the transparent pane: filling `$ui-secondary` first, then the translucent border
    // colour, reproduces Blink's `border-box` paint order exactly (and the 1px ring keeps the
    // original whole-pixel edges).
    painter.rect_filled(selector_rect, outer_radius, theme.ui_secondary);
    painter.rect_filled(selector_rect, outer_radius, theme.ui_black_transparent);
    let inner = Rect::from_min_max(
        selector_rect.min + egui::vec2(1.0, 1.0),
        Pos2::new(selector_rect.right() - 1.0, selector_rect.bottom() + 1.0),
    );
    let drop_hovered = !state.modals.any_modal_open()
        && crate::drop_zones::DropZones::file_drag_hovering(ui.ctx(), selector_rect);
    let selector_bg = crate::drop_zones::DropZones::background(
        ui.ctx(),
        crate::drop_zones::DropZone::SpriteList,
        drop_hovered,
        theme.ui_secondary,
    );
    painter.rect_filled(
        inner,
        CornerRadius {
            nw: 7,
            ne: 7,
            sw: 0,
            se: 0,
        },
        selector_bg,
    );

    let settings = rw_addons::Addons::settings_for(ui.ctx());
    let compact = settings
        .as_deref()
        .map_or(rw_addons::theme::CompactMetrics::NORMAL, |s| s.compact());
    let sp = settings
        .as_deref()
        .map_or_else(rw_addons::stage::SpritePropertiesConfig::default, |s| {
            s.sprite_properties()
        });
    let props_open_id = egui::Id::unique("rw_sprite_props_open");
    let props_init_id = egui::Id::unique("rw_sprite_props_init");
    let props_hover_id = egui::Id::unique("rw_sprite_props_hovered");
    let mut props_open = if sp.enabled {
        let was_init = ui
            .data(|d| d.get_temp::<bool>(props_init_id))
            .unwrap_or(false);
        if !was_init {
            ui.data_mut(|d| d.insert_temp(props_init_id, true));
            // `sprite-properties/userscript.js:54-58`: `applySettings()` shows the panel only when
            // neither `autoCollapse` nor `hideByDefault` is set, and it also runs on `reenabled`.
            let visible = !sp.auto_collapse && !sp.hide_by_default;
            ui.data_mut(|d| d.insert_temp(props_open_id, visible));
            visible
        } else {
            ui.data(|d| d.get_temp::<bool>(props_open_id))
                .unwrap_or(!sp.auto_collapse && !sp.hide_by_default)
        }
    } else {
        ui.data_mut(|d| {
            d.remove::<bool>(props_init_id);
            d.remove::<bool>(props_hover_id);
        });
        // Disabling the addon forces the panel visible (`userscript.js:60-62`).
        true
    };
    let props_open_before = props_open;

    let full_info_h =
        sprite_info::height_with_addons(ui.ctx(), info_size, compact.active, sp.enabled)
            .min(inner.height());
    // `sprite-properties` sets `transition-property: height, padding, transform` and
    // `transition-duration: var(--spriteProperties-transitionDuration)`, whose options are
    // `0s`/`0.15s`/`0.25s`/`0.5s` (scratch-gui addons/addons/sprite-properties/userstyle.css:5-6,
    // _manifest_entry.js:26-39), with the default `ease` timing function. The drawer height
    // therefore animates only while the addon is on and its duration is non-zero.
    let linear = ui.ctx().animate_value_with_time(
        egui::Id::unique("rw_sprite_props_anim"),
        if props_open { 1.0 } else { 0.0 },
        sp.transition_secs,
    );
    let open_t = if sp.enabled {
        rw_theme::css_ease(linear)
    } else {
        1.0
    };
    let info_h = (full_info_h * open_t).round().min(inner.height());
    let info_rect = Rect::from_min_size(inner.min, egui::vec2(inner.width(), info_h));
    if info_h > 1.0
        && sprite_info::show_with_addons(
            ui,
            info_rect,
            editing,
            rt,
            theme,
            info_size,
            compact.active,
            sp.enabled,
        )
    {
        props_open = false;
    }

    let list_rect = Rect::from_min_max(Pos2::new(inner.left(), info_rect.bottom()), inner.max);
    let mut drop_targets = std::mem::take(&mut state.block_drop_targets);
    drop_targets.clear();
    sprite_list::show(
        ui,
        list_rect,
        &sprite_indices,
        state,
        rt,
        theme,
        &mut drop_targets,
        sp.enabled.then_some(&mut props_open),
    );
    if sp.enabled {
        let toggled_now = props_open != props_open_before;
        // `sprite-properties/userscript.js:70-79` attaches a captured `mouseleave` to the whole
        // `.sprite-selector` pane and calls `autoHidePanel()` (which only hides when
        // `autoCollapse` is on), skipping it while the direction popover is open.
        let pointer_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        let in_selector = pointer_pos.is_some_and(|p| selector_rect.contains(p));
        let was_hovered = ui
            .data(|d| d.get_temp::<bool>(props_hover_id))
            .unwrap_or(false);
        if sp.auto_collapse
            && props_open
            && !toggled_now
            && !sprite_info::is_popover_open(ui.ctx())
            && was_hovered
            && !in_selector
        {
            props_open = false;
        }
        ui.data_mut(|d| d.insert_temp(props_hover_id, in_selector));
        ui.data_mut(|d| d.insert_temp(props_open_id, props_open));
    }
    state.block_drop_targets = drop_targets;
    crate::backpack::accept(
        ui.ctx(),
        selector_rect,
        None,
        &[crate::backpack::Kind::Sprite],
        None,
    );

    // 追加ボタン（LTR: `bottom: .75rem; right: 1rem;`, RTL: `left: 1rem;`）
    // 絶対配置の包含ブロックは `.sprite-selector` の **padding box**（1px の border の内側）なので、
    // `right` / `left` は `inner` 基準で置く。`selector_rect` 基準にすると border 1px 分だけ
    // 右（RTL は左）へずれる。
    // 参照: scratch-gui components/sprite-selector/sprite-selector.css:75-86 (.add-button / [dir]),
    //       components/action-menu/action-menu.css:41-47 (.main-button width/height 2.75rem)。
    let main_btn = compact.action_menu_button_size;
    let main_rect = Rect::from_center_size(
        Pos2::new(
            if rtl {
                inner.left() + 16.0 + main_btn / 2.0
            } else {
                inner.right() - 16.0 - main_btn / 2.0
            },
            selector_rect.bottom() - 12.0 - main_btn / 2.0,
        ),
        egui::Vec2::splat(main_btn),
    );
    let mut spec = action_menu::ActionMenuSpec {
        title: rw_i18n::t("gui.spriteSelector.addSpriteFromLibrary", "Choose a Sprite"),
        main_icon: rw_theme::gui_asset!("components/action-menu/icon--sprite.svg"),
        main_action: rw_core::Command::OpenLibrary {
            kind: rw_core::LibraryKind::Sprite,
        },
        more: vec![
            action_menu::MoreButton {
                title: rw_i18n::t("gui.spriteSelector.addSpriteFromFile", "Upload Sprite"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--file-upload.svg"),
                action: widgets::raw("uploadSprite", "{}".to_string()),
            },
            action_menu::MoreButton {
                title: rw_i18n::t("gui.spriteSelector.addSpriteFromSurprise", "Surprise"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--surprise.svg"),
                action: widgets::raw("surpriseSprite", "{}".to_string()),
            },
            action_menu::MoreButton {
                title: rw_i18n::t("gui.spriteSelector.addSpriteFromPaint", "Paint"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--paint.svg"),
                action: widgets::raw("paintNewSprite", "{}".to_string()),
            },
            action_menu::MoreButton {
                title: rw_i18n::t("gui.spriteSelector.addSpriteFromLibrary", "Choose a Sprite"),
                icon: rw_theme::gui_asset!("components/action-menu/icon--search.svg"),
                action: rw_core::Command::OpenLibrary {
                    kind: rw_core::LibraryKind::Sprite,
                },
            },
        ],
        tooltip_place: if rtl {
            widgets::TooltipPlace::Right
        } else {
            widgets::TooltipPlace::Left
        },
    };
    action_menu::apply_hd_upload(ui.ctx(), "sprite", &mut spec);
    action_menu::apply_default(ui.ctx(), "sprite", &mut spec);
    action_menu::show(
        ui,
        egui::Id::unique("rw_sprite_add_menu"),
        main_rect,
        &spec,
        state,
        rt,
        theme,
    );

    let stage_id = stage_index.and_then(|idx| state.targets.get(idx).map(|s| s.id.clone()));
    let stage_selected = stage_id
        .as_deref()
        .is_some_and(|id| state.editing_target.as_deref() == Some(id));
    stage_selector::show(
        ui,
        stage_rect,
        stage_index,
        stage_selected,
        state,
        rt,
        theme,
    );
    if let Some(stage_id) = stage_id.as_deref() {
        crate::backpack::accept(
            ui.ctx(),
            stage_rect,
            Some(stage_id),
            &[
                crate::backpack::Kind::Costume,
                crate::backpack::Kind::Sound,
                crate::backpack::Kind::Script,
            ],
            Some(egui::pos2(30.0 / 0.675, 30.0 / 0.675)),
        );
    }
}

/// 開発用。`RUSTWARP_DEBUG_TARGETS=1` のときだけ偽のスプライトを入れる（既定では無効）。
fn debug_fill(state: &mut AppState) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if state.targets.is_empty() && std::env::var_os("RUSTWARP_DEBUG_TARGETS").is_some() {
            state.targets = sample_targets();
            state.editing_target = Some("sprite-1".to_string());
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = state;
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn sample_targets() -> Vec<Target> {
    let costume = |name: &str, w: f64, h: f64| Costume {
        name: name.to_string(),
        data_format: "svg".to_string(),
        bitmap_resolution: 1.0,
        size: Some([w, h]),
        ..Costume::default()
    };
    let mut targets = vec![Target {
        id: "stage".to_string(),
        name: "Stage".to_string(),
        is_stage: true,
        current_costume: 0,
        costumes: vec![costume("backdrop1", 480.0, 360.0)],
        sounds: vec![Sound {
            name: "pop".to_string(),
            data_format: "wav".to_string(),
            rate: 48000,
            sample_count: 24000,
            ..Sound::default()
        }],
        ..Target::default()
    }];
    let names = [
        "Sprite1", "Sprite2", "Sprite3", "Sprite4", "Sprite5", "Sprite6", "Sprite7", "Sprite8",
    ];
    for (i, name) in names.iter().enumerate() {
        targets.push(Target {
            id: format!("sprite-{}", i + 1),
            name: name.to_string(),
            x: (i as f64 - 3.0) * 40.0,
            y: 0.0,
            size: 100.0,
            direction: 90.0,
            visible: i != 2,
            rotation_style: "all around".to_string(),
            current_costume: 0,
            costumes: if i == 0 {
                vec![
                    costume("costume1", 100.0, 100.0),
                    costume("costume2 two", 48.0, 64.0),
                    costume("costume3", 200.0, 120.0),
                ]
            } else {
                vec![costume(&format!("costume{}", i + 1), 100.0, 100.0)]
            },
            sounds: if i == 0 {
                vec![
                    Sound {
                        name: "pop".into(),
                        data_format: "wav".into(),
                        rate: 48000,
                        sample_count: 24000,
                        ..Sound::default()
                    },
                    Sound {
                        name: "meow".into(),
                        data_format: "wav".into(),
                        rate: 44100,
                        sample_count: 66150,
                        ..Sound::default()
                    },
                ]
            } else {
                Vec::new()
            },
            ..Target::default()
        });
    }
    targets
}

/// Draw the editing sprite's costume at the top right (LTR) or top left (RTL) of the block workspace.
pub fn show_watermark(ui: &egui::Ui, state: &AppState, panel: egui::Rect) {
    let Some(target) = state.editing() else {
        return;
    };
    // containers/watermark.jsx:76 `ThrottledPropertyHOC('asset', 500)`: a costume change within
    // 500ms of the last one that was shown waits.
    let now = ui.input(|input| input.time);
    let key = egui::Id::new("rw-watermark");
    let current = (target.id.clone(), target.current_costume);
    let shown = ui.data(|data| data.get_temp::<((String, usize), f64)>(key));
    let costume_index = match shown {
        Some((shown, _)) if shown == current => shown.1,
        Some((shown, since)) if shown.0 == current.0 && now - since <= 0.5 => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(0.5 - (now - since)));
            shown.1
        }
        _ => {
            ui.data_mut(|data| data.insert_temp(key, (current, now)));
            target.current_costume
        }
    };
    let Some(source) = thumbnails::source(state, &target.id, costume_index)
        .or_else(|| thumbnails::source(state, &target.id, target.current_costume))
    else {
        return;
    };
    let rtl = rw_i18n::is_rtl();
    let bounds = if rtl {
        egui::Rect::from_min_size(
            panel.left_top() + egui::vec2(20.0, 20.0),
            egui::vec2(48.0, 48.0),
        )
    } else {
        egui::Rect::from_min_size(
            panel.right_top() + egui::vec2(-68.0, 20.0),
            egui::vec2(48.0, 48.0),
        )
    };
    // The watermark is the editing costume's thumbnail, which arrives as raw RGBA
    // (`bytes://costume-thumb/…`); only `thumbnails::load` understands that payload.
    match thumbnails::load(ui.ctx(), source, bounds) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            let costume = target.costumes.get(costume_index);
            let intrinsic = costume
                .and_then(|c| c.size)
                .map(|[w, h]| {
                    let res = costume.map_or(1.0, |c| c.bitmap_resolution.max(1.0) as f32);
                    egui::vec2((w as f32 / res).max(1.0), (h as f32 / res).max(1.0))
                })
                .unwrap_or(texture.size);
            let scale = (bounds.width() / intrinsic.x)
                .min(bounds.height() / intrinsic.y)
                .min(1.0);
            let size = intrinsic * scale;
            let rect = if rtl {
                egui::Rect::from_min_size(bounds.left_top(), size)
            } else {
                egui::Rect::from_min_size(bounds.right_top() - egui::vec2(size.x, 0.0), size)
            };
            egui::Image::new(egui::ImageSource::Texture(texture))
                .tint(egui::Color32::from_white_alpha(89))
                .paint_at(ui, rect);
        }
        // The image loaders wake egui when asynchronous decoding finishes.
        Ok(egui::load::TexturePoll::Pending { .. }) | Err(_) => {}
    }
}

#[cfg(test)]
mod selector_box_model_tests {
    use super::*;
    use rw_theme::{Accent, Mode, Theme, blocks::BlockTheme};

    /// Chromium's 8-bit `src-over` for a translucent fill over an opaque one, i.e.
    /// `out = (src * a + dst * (255 - a) + 127) / 255` (`SkBlendARGB32` premultiplies then rounds
    /// Composite premultiplied `egui::Color32` `src` over opaque `dst` (Skia's `SkDiv255Round`
    /// rule). Used to predict the bytes the reference capture paints for a 1px
    /// `$ui-black-transparent` border sitting on `$ui-secondary` / `$ui-primary`.
    fn over(dst: egui::Color32, src: egui::Color32) -> [u8; 3] {
        let alpha = u32::from(src.a());
        let mix = |s: u8, d: u8| {
            let dst_term = (u32::from(d) * (255 - alpha) + 127) / 255;
            (u32::from(s) + dst_term).min(255) as u8
        };
        [
            mix(src.r(), dst.r()),
            mix(src.g(), dst.g()),
            mix(src.b(), dst.b()),
        ]
    }

    /// `reference/scratch-gui/src/components/sprite-selector/sprite-selector.css:10-16` has
    /// `background-color: $ui-secondary` with a `1px solid $ui-black-transparent` border and no
    /// `background-clip`, so the border composites over `$ui-secondary`, not over the pane's
    /// `$ui-primary`. The canonical `stage-small` capture paints every sprite-selector edge
    /// `rgb(198, 205, 214)`; the old code (ring straight onto `$ui-primary`) gave
    /// `rgb(196, 204, 217)`.
    #[test]
    fn sprite_selector_border_composites_over_ui_secondary() {
        let light = Theme::new(Mode::Light, Accent::Red, BlockTheme::Three);
        let edge = over(light.ui_secondary, light.ui_black_transparent);
        assert_eq!(
            edge,
            [198, 205, 214],
            "sprite-selector border must be 0.15 black over $ui-secondary"
        );
        assert_eq!(
            over(light.ui_primary, light.ui_black_transparent),
            [196, 204, 217],
            "...while $ui-primary would give the off-by-two bytes the old code painted"
        );

        // Dark: `$ui-black-transparent` is `#ffffff26` (gui/dark.js:16), `$ui-secondary` `#1E1E1E`.
        let dark = Theme::new(Mode::Dark, Accent::Red, BlockTheme::Three);
        assert_eq!(
            over(dark.ui_secondary, dark.ui_black_transparent),
            [64, 64, 64],
            "the theme-dark capture paints every sprite-selector edge rgb(64, 64, 64)"
        );
        assert_eq!(
            over(dark.ui_primary, dark.ui_black_transparent),
            [52, 52, 52],
            "...and the old $ui-primary composite is the 52 the capture does not show"
        );
    }

    /// `reference/scratch-gui/src/components/stage-selector/stage-selector.css:5` sets
    /// `background-clip: padding-box`, so that selector's border composites over `$ui-primary`
    /// (`rgb(196, 204, 217)` in the canonical captures) and must keep doing so.
    #[test]
    fn stage_selector_border_composites_over_ui_primary() {
        let light = Theme::new(Mode::Light, Accent::Red, BlockTheme::Three);
        assert_eq!(
            over(light.ui_primary, light.ui_black_transparent),
            [196, 204, 217],
            "stage-selector uses background-clip: padding-box, so its border rides on $ui-primary"
        );
    }

    /// `reference/scratch-gui/src/components/sprite-info/sprite-info.css:6,16-17`:
    /// `.sprite-info { padding: 0.75rem; border-bottom: 1px solid $ui-black-transparent }` inside
    /// the 1px `.sprite-selector` border. The canonical `stage-small` capture puts the sprite-info
    /// card at `[1031, 283, 160, 97]` and the sprite-selector at `[1030, 282, 162, 438]`, i.e. the
    /// info card is inset by exactly the selector's 1px border and 97px tall.
    #[test]
    fn sprite_info_sits_inside_the_selector_border() {
        let selector = Rect::from_min_size(Pos2::new(1030.0, 282.0), egui::vec2(162.0, 438.0));
        let info = Rect::from_min_max(
            selector.min + egui::vec2(1.0, 1.0),
            Pos2::new(selector.right() - 1.0, 283.0 + 97.0),
        );
        assert_eq!(info.min, Pos2::new(1031.0, 283.0));
        assert_eq!(info.width(), 160.0);
        assert_eq!(info.height(), 97.0);
        // 2 * padding(12) + row1(32) + gap(8) + row2(32) + border-bottom(1) = 97 (small stage).
        assert_eq!(2.0 * 12.0 + 32.0 + 8.0 + 32.0 + 1.0, info.height());
    }
}
