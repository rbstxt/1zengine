//! `components/action-menu/action-menu.jsx` の移植。
//!
//! 丸いメインボタンと、ホバーで上に伸びる追加ボタン。
//! 開閉のタイミングは CSS / JS の値そのまま:
//! - マウスが外れてから 300ms で閉じ始める（`action-menu.jsx:10` `const CLOSE_DELAY = 300`）
//! - 追加ボタンは `.more-buttons { max-height: 0; transition: max-height 1s }` /
//!   `.expanded .more-buttons { max-height: 1000px }`（`action-menu.css:76-80,90-92`）で伸縮する。
//!   表示高さは `min(ボタン全高, max-height)` なので、4 ボタン（36px x4 = 144px）は
//!   `ease` で 1000px の 14.4% に達する ~129ms で全開になる（実測 145-160ms）。閉じるときは
//!   `max-height` が 144px を割るまで見た目が動かないため、マウスが外れてから ~862ms で
//!   縮み始め（実測 ~900ms）、`CLOSE_DELAY` 300ms + 1s で ~1.30s に消える（実測 ~1.31s）。
//! - ボタンを押した瞬間は `forceHidden`（`display: none`）で即座に消す
//!   （`action-menu.jsx:96-116` `clickDelayer`）
//! - `.button { transition: background-color 0.2s }`、`.main-button { transition: transform,
//!   box-shadow 0.5s }`（`action-menu.css:31-33,44-45`）: 背景色は 200ms で、外周リングは 500ms で
//!   変わり、`transform: scale(1.1)` は 0s なので即座に切り替わる。

use std::time::Duration;

use egui::{Color32, CornerRadius, ImageSource, Pos2, Rect, Sense, Ui, Vec2};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, EditorTab};
use rw_theme::{REM, Theme};

pub use super::widgets::TooltipPlace;
use super::widgets::{
    self, MAIN_BUTTON, MORE_BUTTON, extensions_primary, looks_secondary_dark, looks_transparent,
};

const CLOSE_DELAY: f64 = 0.300; // `action-menu.jsx:10`
/// `.more-buttons { transition: max-height 1s }` (`action-menu.css:76-80`).
const TRANSITION_SECS: f64 = 1.0;
/// `.expanded .more-buttons { max-height: 1000px }` (`action-menu.css:90-92`).
const MAX_HEIGHT: f32 = 1000.0;
/// `.button { transition: background-color 0.2s }` (`action-menu.css:31-33`).
const HOVER_FADE_SECS: f32 = 0.2;
/// `.main-button { transition: transform, box-shadow 0.5s }` (`action-menu.css:44-45`).
const RING_FADE_SECS: f32 = 0.5;

pub struct MoreButton {
    pub title: String,
    pub icon: ImageSource<'static>,
    pub action: Command,
}

pub struct ActionMenuSpec {
    pub title: String,
    pub main_icon: ImageSource<'static>,
    pub main_action: Command,
    pub more: Vec<MoreButton>,
    pub tooltip_place: TooltipPlace,
}

pub(crate) fn apply_hd_upload(ctx: &egui::Context, kind: &str, spec: &mut ActionMenuSpec) {
    let Some(settings) = rw_addons::Addons::settings_for(ctx) else {
        return;
    };
    if !settings.enabled("better-img-uploads") {
        return;
    }
    let method = match kind {
        "sprite" => "uploadHdSprite",
        "costume" => "uploadHdCostume",
        "backdrop" => "uploadHdBackdrop",
        _ => return,
    };
    let fitting = settings.hd_upload_fitting();
    let args_json = serde_json::json!([fitting]).to_string();
    spec.more.insert(
        0,
        MoreButton {
            title: rw_i18n::addon_msg_or("better-img-uploads/upload", "HD Upload").to_string(),
            icon: rw_addons::stage::hd_upload_icon(),
            action: widgets::raw(method, args_json),
        },
    );
}

pub(crate) fn apply_default(ctx: &egui::Context, kind: &str, spec: &mut ActionMenuSpec) {
    use rw_addons::stage::AddAsset;
    let Some(settings) = rw_addons::Addons::settings_for(ctx) else {
        return;
    };
    let prefix = match settings.default_add_asset(kind) {
        AddAsset::Library => return,
        AddAsset::Paint => "paintNew",
        AddAsset::Record => "record",
        AddAsset::Surprise => "surprise",
        AddAsset::Upload => "upload",
    };
    let Some(button) = spec.more.iter().find(|button| {
        matches!(&button.action, Command::Raw { method, .. } if method.starts_with(prefix))
    }) else {
        return;
    };
    // Upstream `paint-by-default/userscript.js` swaps only title and click action; main_icon stays unchanged.
    spec.title.clone_from(&button.title);
    spec.main_action = button.action.clone();
}

#[derive(Clone, Copy, Default)]
struct MenuState {
    open: bool,
    close_at: Option<f64>,
    force_hidden: bool,
    /// クリックで閉じた後、マウスが外れるまで再展開しない（React の mouseenter 相当）。
    closed_by_click: bool,
    /// CSS の `max-height` の現在値（px）と、それを動かしている transition。
    max_height: f32,
    anim: Option<DrawerAnim>,
}

#[derive(Clone, Copy)]
struct DrawerAnim {
    start: f64,
    from: f32,
    to: f32,
}

fn start_transition(state: &mut MenuState, now: f64, to: f32) {
    state.anim = Some(DrawerAnim {
        start: now,
        from: state.max_height,
        to,
    });
}

/// Visible drawer height: `min(content, max-height)` under `.more-buttons { overflow-y: hidden }`
/// (`action-menu.css:76-80`), and 0 while `.force-hidden` sets `display: none`
/// (`action-menu.css:94-96`).
fn revealed_height(max_height: f32, content_h: f32, force_hidden: bool) -> f32 {
    if force_hidden {
        0.0
    } else {
        max_height.min(content_h)
    }
}

/// `max-height` of `.more-buttons` at `elapsed` seconds into a `max-height 1s ease` transition
/// from `from` to `to` (`action-menu.css:76-80`).
fn max_height_at(from: f32, to: f32, elapsed: f64) -> f32 {
    from + (to - from) * ease_progress(elapsed)
}

/// `ease` progress for a 1s transition after `elapsed` seconds.
fn ease_progress(elapsed: f64) -> f32 {
    css_ease((elapsed / TRANSITION_SECS).clamp(0.0, 1.0) as f32)
}

/// CSS `ease` timing function, `cubic-bezier(0.25, 0.1, 0.25, 1)`, used by every `transition` in
/// `action-menu.css` that does not name another one.
pub(crate) fn css_ease(x: f32) -> f32 {
    cubic_bezier(0.25, 0.1, 0.25, 1.0, x)
}

/// Evaluate `cubic-bezier(x1, y1, x2, y2)` at `x` in `[0, 1]` (Newton iteration on the x curve,
/// the same parameterisation Chrome uses for `transition-timing-function`).
pub(super) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let mut t = x;
    for _ in 0..8 {
        let fx = ((ax * t + bx) * t + cx) * t - x;
        let dfx = (3.0 * ax * t + 2.0 * bx) * t + cx;
        if dfx.abs() < 1e-6 {
            break;
        }
        t = (t - fx / dfx).clamp(0.0, 1.0);
    }
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    ((ay * t + by) * t + cy) * t
}

/// `.more-icon { width: calc($more-button-size - 1rem) }` (`action-menu.css:121-124`): the SCSS
/// `$more-button-size` is baked into the stylesheet as 2.25rem, so the 36px - 16px = 20px icon is
/// **constant** — `editor-compact` shrinks the button to 2rem but does not touch `.more-icon`
/// (`addons/editor-compact/userstyle.css:212-217`).
const MORE_ICON_SIZE: f32 = MORE_BUTTON - REM;
/// `.main-icon` under `editor-compact` (`addons/editor-compact/userstyle.css:200-203`).
const MAIN_ICON_COMPACT: f32 = 24.0;
/// `.main-icon { width: calc($main-button-size - 1rem) }` (`action-menu.css:58-61`): 44px - 16px
/// = 28px. `editor-compact` overrides the image to 1.5rem (24px) alongside its 2rem button
/// (`addons/editor-compact/userstyle.css:196-203`).
const MAIN_ICON_SIZE: f32 = MAIN_BUTTON - REM;

fn lerp_color(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionMenuClick {
    Main,
    More(usize),
}

/// 見た目と開閉だけを描くActionMenu。押された項目だけを返し、命令体系には依存しない。
#[allow(clippy::too_many_arguments)]
pub fn show_visual<'a, Title, Icon>(
    ui: &mut Ui,
    id: egui::Id,
    main_rect: Rect,
    main_title: &str,
    main_icon: ImageSource<'static>,
    more_len: usize,
    more_title: Title,
    more_icon: Icon,
    tooltip_place: TooltipPlace,
    theme: &Theme,
) -> Option<ActionMenuClick>
where
    Title: Fn(usize) -> &'a str,
    Icon: Fn(usize) -> ImageSource<'static>,
{
    let now = ui.input(|i| i.time);
    let mut state = ui
        .data_mut(|d| d.get_temp::<MenuState>(id))
        .unwrap_or_default();
    let mut clicked = None;

    let main_size = main_rect.width().min(main_rect.height()).max(20.0);
    let more_size = (main_size * (MORE_BUTTON / MAIN_BUTTON)).round().max(18.0);
    let content_h = more_size * more_len as f32;

    // `.more-buttons` の `max-height` を CSS の `transition: max-height 1s` どおりに進める。
    // 表示高さは `min(内容高, max-height)`（`overflow-y: hidden`）。
    if let Some(anim) = state.anim {
        let elapsed = now - anim.start;
        state.max_height = max_height_at(anim.from, anim.to, elapsed);
        if elapsed >= TRANSITION_SECS {
            state.max_height = anim.to;
            state.anim = None;
        } else {
            ui.ctx().request_repaint();
        }
    }
    let revealed = revealed_height(state.max_height, content_h, state.force_hidden);
    let menu_rect = Rect::from_min_max(
        Pos2::new(
            main_rect.center().x - more_size / 2.0,
            main_rect.top() - revealed,
        ),
        Pos2::new(main_rect.center().x + more_size / 2.0, main_rect.top()),
    );
    let cap_rect = Rect::from_min_max(
        Pos2::new(menu_rect.left(), menu_rect.top()),
        Pos2::new(menu_rect.right(), main_rect.top() + main_size / 2.0),
    );

    // コンテナ（メインボタン + 展開部）へのホバーで開き、離れて 300ms で閉じる。
    let pointer = ui.ctx().input(|i| i.pointer.hover_pos());
    let mut hovered = pointer.is_some_and(|p| main_rect.contains(p));
    if revealed > 0.0 && !state.force_hidden {
        hovered |= pointer.is_some_and(|p| cap_rect.contains(p) || menu_rect.contains(p));
    }
    if hovered {
        state.close_at = None;
        if !state.open && !state.closed_by_click && !state.force_hidden {
            state.open = true;
            start_transition(&mut state, now, MAX_HEIGHT);
            ui.ctx().request_repaint();
        }
    } else {
        state.closed_by_click = false;
        state.force_hidden = false;
    }
    if !hovered && state.open {
        if let Some(deadline) = state.close_at {
            let remaining = (deadline - now).max(0.0);
            if remaining <= 0.0 {
                state.open = false;
                state.close_at = None;
                start_transition(&mut state, now, 0.0);
                ui.ctx().request_repaint();
            } else {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(remaining));
            }
        } else {
            state.close_at = Some(now + CLOSE_DELAY);
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(CLOSE_DELAY));
        }
    }

    let painter = ui.painter();
    let dark = looks_secondary_dark(theme);
    let accent = theme.looks_secondary;
    let hover_color = extensions_primary(theme);

    // 上に伸びる暗い帯とボタン（メインボタンより先に描き、`more-buttons-outer` 相当のクリップで滑らかに展開）。
    if revealed > 0.001 && !state.force_hidden {
        let drawer_clip = cap_rect.intersect(ui.clip_rect());
        let drawer_painter = ui.painter().with_clip_rect(drawer_clip);
        drawer_painter.rect_filled(
            cap_rect,
            CornerRadius {
                nw: 36,
                ne: 36,
                sw: 0,
                se: 0,
            },
            dark,
        );
        let buttons_clip = menu_rect.intersect(ui.clip_rect());
        let buttons_painter = ui.painter().with_clip_rect(buttons_clip);
        for i in 0..more_len {
            // 配列の先頭が一番上。メニュー上端と一緒にメインボタンから滑らかにせり上がる。
            let top = menu_rect.top() + more_size * i as f32;
            let rect =
                Rect::from_min_size(Pos2::new(menu_rect.left(), top), Vec2::splat(more_size));
            let hit_rect = rect.intersect(menu_rect);
            if !hit_rect.is_positive() {
                continue;
            }
            let radius = if i == 0 {
                CornerRadius {
                    nw: 36,
                    ne: 36,
                    sw: 0,
                    se: 0,
                }
            } else {
                CornerRadius::ZERO
            };
            let button_id = id.with(("more", i));
            let response = ui.interact(
                hit_rect,
                button_id,
                if hit_rect.height() >= more_size * 0.5 {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let is_hovered = response.hovered();
            let hover_t = ui.ctx().animate_bool_with_time_and_easing(
                button_id.with("hover"),
                is_hovered,
                HOVER_FADE_SECS,
                css_ease,
            );
            buttons_painter.rect_filled(rect, radius, lerp_color(dark, hover_color, hover_t));
            // `.more-icon { width/height: calc($more-button-size - 1rem) }` (`action-menu.css:121-124`).
            let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(MORE_ICON_SIZE));
            widgets::paint_icon_in(&buttons_painter, icon_rect, more_icon(i));
            if is_hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                widgets::draw_tooltip(ui, rect, more_title(i), tooltip_place, theme);
            }
            if response.clicked() && !state.force_hidden {
                clicked = Some(ActionMenuClick::More(i));
                snap_close(ui.ctx(), id, &mut state);
            }
        }
    }

    // メインボタン
    let main_response = ui.interact(main_rect, id.with("main"), Sense::click());
    let main_hovered = main_response.hovered() && !state.force_hidden;
    let hover_t = ui.ctx().animate_bool_with_time_and_easing(
        id.with("main-hover"),
        main_hovered,
        HOVER_FADE_SECS,
        css_ease,
    );
    // `.main-button { transition: transform, box-shadow 0.5s }`: only the box-shadow ring gets the
    // 0.5s duration; `scale(1.1)` has no duration and snaps.
    let ring_t = ui.ctx().animate_bool_with_time_and_easing(
        id.with("main-ring"),
        main_hovered,
        RING_FADE_SECS,
        css_ease,
    );
    let scale = if main_hovered { 1.1 } else { 1.0 };
    let ring = 4.0 + 2.0 * ring_t;
    let center = main_rect.center();
    painter.circle_filled(
        center,
        main_size / 2.0 * scale + ring,
        looks_transparent(theme),
    );
    painter.circle_filled(
        center,
        main_size / 2.0 * scale,
        lerp_color(accent, hover_color, hover_t),
    );
    // `.main-icon { width/height: calc($main-button-size - 1rem) }` (`action-menu.css:58-61`); the
    // icon rides the button's `transform: scale(1.1)` on hover (`action-menu.css:49-55`).
    // `editor-compact` restates it as `1.5rem` for its 2rem button
    // (`addons/editor-compact/userstyle.css:196-203`).
    let compact = rw_addons::Addons::settings_for(ui.ctx())
        .map_or(rw_addons::theme::CompactMetrics::NORMAL, |settings| {
            settings.compact()
        })
        .active;
    let main_icon_size = if compact {
        MAIN_ICON_COMPACT
    } else {
        MAIN_ICON_SIZE
    };
    let icon_rect = Rect::from_center_size(center, Vec2::splat(main_icon_size * scale));
    if rw_i18n::is_rtl() {
        paint_icon_flipped(ui, icon_rect, main_icon.clone());
    } else {
        widgets::paint_icon(ui, icon_rect, main_icon.clone());
    }
    if main_hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        widgets::draw_tooltip(ui, main_rect, main_title, tooltip_place, theme);
    }
    if main_response.clicked() {
        clicked = Some(ActionMenuClick::Main);
        // `clickDelayer` blurs the button so it does not keep focus after being clicked
        // (`action-menu.jsx:104-114`).
        ui.memory_mut(|memory| memory.surrender_focus(id.with("main")));
        snap_close(ui.ctx(), id, &mut state);
    }

    ui.data_mut(|d| d.insert_temp(id, state));
    clicked
}

pub fn show(
    ui: &mut Ui,
    id: egui::Id,
    main_rect: Rect,
    spec: &ActionMenuSpec,
    app: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
) {
    let clicked = show_visual(
        ui,
        id,
        main_rect,
        &spec.title,
        spec.main_icon.clone(),
        spec.more.len(),
        |index| spec.more[index].title.as_str(),
        |index| spec.more[index].icon.clone(),
        spec.tooltip_place,
        theme,
    );
    match clicked {
        Some(ActionMenuClick::Main) => dispatch(app, rt, &spec.main_action),
        Some(ActionMenuClick::More(index)) => {
            if let Some(button) = spec.more.get(index) {
                dispatch(app, rt, &button.action);
            }
        }
        None => {}
    }
}

fn snap_close(ctx: &egui::Context, id: egui::Id, state: &mut MenuState) {
    state.open = false;
    state.close_at = None;
    state.force_hidden = true;
    state.closed_by_click = true;
    // `.force-hidden .more-buttons { display: none }` (`action-menu.css:94-96`): no animation.
    state.max_height = 0.0;
    state.anim = None;
    ctx.request_repaint();
}

fn paint_icon_flipped(ui: &Ui, rect: Rect, source: ImageSource<'static>) {
    let image = egui::Image::new(source);
    match image.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            let mut mesh = egui::epaint::Mesh::with_texture(texture.id);
            mesh.vertices = vec![
                egui::epaint::Vertex {
                    pos: rect.left_top(),
                    uv: egui::pos2(1.0, 0.0),
                    color: Color32::WHITE,
                },
                egui::epaint::Vertex {
                    pos: rect.right_top(),
                    uv: egui::pos2(0.0, 0.0),
                    color: Color32::WHITE,
                },
                egui::epaint::Vertex {
                    pos: rect.right_bottom(),
                    uv: egui::pos2(0.0, 1.0),
                    color: Color32::WHITE,
                },
                egui::epaint::Vertex {
                    pos: rect.left_bottom(),
                    uv: egui::pos2(1.0, 1.0),
                    color: Color32::WHITE,
                },
            ];
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            ui.painter().add(egui::Shape::mesh(mesh));
        }
        Ok(egui::load::TexturePoll::Pending { .. }) => {
            ui.ctx().request_repaint();
        }
        Err(_) => {}
    }
}

fn dispatch(app: &mut AppState, rt: &mut dyn Runtime, action: &Command) {
    match action {
        Command::OpenLibrary { kind } => {
            app.modals.open_library(*kind);
        }
        Command::Raw { method, .. } => {
            match method.as_str() {
                "paintNewSprite" | "paintNewBackdrop" | "uploadBackdrop" | "uploadHdBackdrop" => {
                    app.tab = EditorTab::Costumes;
                }
                "surpriseSprite" => {
                    app.tab = EditorTab::Code;
                }
                "surpriseSound" | "uploadSound" | "recordSound" => {
                    app.select_last_sound_on_next_update = true;
                }
                _ => {}
            }
            rt.send(action.clone());
        }
        _ => {
            rt.send(action.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cubic-bezier(0.25, 0.1, 0.25, 1)` — Chrome's `ease`. Values below are the same curve
    /// evaluated in a browser (`cubic-bezier` at x = 0.5 → 0.8024).
    #[test]
    fn css_ease_matches_the_browser_curve() {
        assert_eq!(css_ease(0.0), 0.0);
        assert!((css_ease(1.0) - 1.0).abs() < 1e-4);
        assert!((css_ease(0.5) - 0.8024).abs() < 1e-3);
        let mut last = -1.0;
        for step in 0..=20 {
            let x = step as f32 / 20.0;
            let y = css_ease(x);
            assert!(y >= last, "ease must be monotonic, got {y} after {last}");
            assert!((0.0..=1.0).contains(&y));
            last = y;
        }
    }

    /// `.more-buttons` は `max-height: 0 -> 1000px` を 1s `ease` で動かす
    /// (`action-menu.css:76-80,90-92`)。4 ボタン 144px は `ease(t) >= 0.144`（t ≈ 0.129s）で全開。
    /// 閉じるときは `max-height` が 144px を割るまで（`ease(t) >= 0.856`、t ≈ 0.560s）見た目が
    /// 変わらないので、実測の wall-clock は「hover から ~145-160ms で全開」「マウスが外れてから
    /// ~860ms で縮み始め」「~1.30s で消える」になる。Codex が headless Chromium で
    /// turbowarp.org を測った値（145-160ms / ~900ms / ~1.31s）と一致すること。
    #[test]
    fn drawer_timing_matches_measured_turbowarp_animation() {
        let content = 144.0_f32; // 4 x 36px `.more-button`
        let open_ms = (0..=1000)
            .find(|ms| {
                revealed_height(
                    max_height_at(0.0, MAX_HEIGHT, *ms as f64 / 1000.0),
                    content,
                    false,
                ) >= content - 0.5
            })
            .expect("drawer opens within the 1s transition");
        // Model 129ms; headless Chromium measuring turbowarp.org saw 145-160ms (frame quantisation).
        assert!(
            (120..=165).contains(&open_ms),
            "expected ~130-160ms to reveal 144px, got {open_ms}ms"
        );

        // Collapse starts CLOSE_DELAY (300ms) after the pointer leaves.
        let shrink_ms = (0..=1000)
            .find(|ms| {
                revealed_height(
                    max_height_at(MAX_HEIGHT, 0.0, *ms as f64 / 1000.0),
                    content,
                    false,
                ) < content - 1.0
            })
            .expect("drawer shrinks within the 1s transition");
        assert_eq!(CLOSE_DELAY, 0.300);
        let shrink_wall = 300 + shrink_ms;
        // Model 862ms; measured ~900ms. `max-height` starts at 1000px, so `ease` must return it to
        // 144px (ease(t) = 0.856, t = 0.560s) before a single pixel of the drawer moves.
        assert!(
            (830..=920).contains(&shrink_wall),
            "expected the first visible shrink ~860-900ms after the pointer leaves, got {shrink_wall}ms"
        );
        let gone_wall = 300 + (TRANSITION_SECS * 1000.0) as u32;
        assert_eq!(gone_wall, 1300);
        assert_eq!(
            revealed_height(
                max_height_at(MAX_HEIGHT, 0.0, TRANSITION_SECS),
                content,
                false
            ),
            0.0
        );

        // `.force-hidden { display: none }` hides the drawer in the same frame, no transition.
        assert_eq!(revealed_height(MAX_HEIGHT, content, true), 0.0);
        // `min(content, max-height)`: above 144px the extra height is clipped away.
        assert_eq!(revealed_height(400.0, content, false), content);
    }

    #[test]
    fn hover_colour_lerp_hits_both_ends() {
        let a = Color32::from_rgb(0xB7, 0x4E, 0x4E);
        let b = Color32::from_rgb(0xF2, 0x73, 0x5A);
        assert_eq!(lerp_color(a, b, 0.0), a);
        assert_eq!(lerp_color(a, b, 1.0), b);
        assert_eq!(lerp_color(a, b, 2.0), b);
        let mid = lerp_color(a, b, 0.5);
        assert!(mid.r() > a.r() && mid.r() < b.r());
    }
}
