//! `components/stage-header`, `components/green-flag`, `components/stop-all`,
//! `components/controls`, `components/turbo-mode`, `components/toggle-buttons` の再現。
//!
//! ヘッダーは `.stage-menu-wrapper` の矩形を受け取り、左に緑の旗 / 停止 /
//! Turbo Mode、右にステージサイズのトグルと全画面ボタンを CSS の値どおりに並べる。
//! 全画面時は `.stage-header-wrapper-overlay`（背景 `$fullscreen-accent`）になる。

use egui::emath::GuiRounding;
use egui::{CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_addons::{Addons, stage::ProjectMode};
use rw_bridge::Runtime;
use rw_core::{AppState, StageSizeMode};
use rw_theme::{Theme, metrics};

pub mod controls;
pub mod icons;

use icons::{Filter, Icon};

/// `$stage-menu-height` = 2.75rem = 44px.
// scratch-gui css/units.css:10, components/stage-header/stage-header.css:35
pub const HEADER_HEIGHT: f32 = metrics::STAGE_MENU_HEIGHT;
/// `.stage-button { width: calc(2rem + 2px); height: calc(2rem + 2px); }` and `.button { width: 34px; height: 34px; }`.
// scratch-gui components/stage-header/stage-header.css:68-69, components/toggle-buttons/toggle-buttons.css:19-20
const BUTTON_SIZE: f32 = 34.0;
/// `.stage-button { padding: 0.375rem; border: 1px solid ... }` (6px padding + 1px border = 7px).
// scratch-gui components/stage-header/stage-header.css:66,71
const STAGE_BUTTON_PADDING: f32 = 7.0;
/// `.button { padding: 0.25rem; }` = 4px.
// scratch-gui components/toggle-buttons/toggle-buttons.css:11
const TOGGLE_PADDING: f32 = 0.25 * rw_theme::REM;
/// `.stage-size-toggle-group, .settings-button { margin-right/left: .2rem }` = 3.2px.
// scratch-gui components/stage-header/stage-header.css:54-62
const TOGGLE_GAP: f32 = 0.2 * rw_theme::REM;
/// `$form-radius` = `calc($space / 2)` = 4px.
// scratch-gui css/units.css:19, components/stage-header/stage-header.css:51,67, components/toggle-buttons/toggle-buttons.css:57,64
const RADIUS: u8 = metrics::FORM_RADIUS as u8;
/// `border: 1px solid $ui-black-transparent`.
// scratch-gui components/stage-header/stage-header.css:66, components/toggle-buttons/toggle-buttons.css:13
const BORDER_WIDTH: f32 = 1.0;
// `.button > img` declares `transition: transform 0.1s`
// (scratch-gui components/toggle-buttons/toggle-buttons.css:28), but no rule in TurboWarp ever
// changes that transform on press or hover: the only `transform` on a toggle icon is the RTL
// mirror `[dir="rtl"] .stage-button-icon { transform: scaleX(-1) }`
// (components/stage-header/stage-header.css:87), which is a layout flip, not an animation. The
// pressed state is only `.button:active { background-color: $looks-transparent }`
// (components/toggle-buttons/toggle-buttons.css:79-81). Painting the icon at its full content box
// on every frame is therefore what the reference shows.

/// `.button:focus::before` (components/toggle-buttons/toggle-buttons.css:41-49) の対象のボタンを
/// 撮影時だけ focus させるための egui temp-data キー。
///
/// pixeldiff の RustWarp 側ドライバはシナリオのクリックを再現せず `stage_size` を直接設定する
/// （`crates/rw-app/src/pixel_test.rs`）。リファレンスはトグルを実際にクリックするので、その
/// DOM ボタンが `:focus` を持ち、1px `$looks-secondary` のリングが写る。撮影時だけ同じ
/// フォーカス状態を作る。
const CAPTURE_FOCUS_ID: &str = "rw_stage_size_toggle_capture_focus";

/// ステージサイズのトグルに撮影用のフォーカスを与える（撮影ドライバ専用）。
pub fn focus_size_toggle_for_capture(ctx: &egui::Context, mode: StageSizeMode) {
    let id = egui::Id::new(CAPTURE_FOCUS_ID);
    if ctx.data(|data| data.get_temp::<StageSizeMode>(id)) != Some(mode) {
        ctx.data_mut(|data| data.insert_temp(id, mode));
    }
}

/// ステージヘッダーを描くための矩形と状態。
#[derive(Clone, Copy, Debug)]
pub struct StageHeaderLayout {
    /// `.stage-menu-wrapper` の矩形。通常はヘッダー全幅、全画面ではステージ幅で中央寄せ。
    pub menu_rect: Rect,
    /// 解決済みのステージ表示サイズが small か（`.stage-controls` の isSmall）。
    pub small: bool,
    /// `showFixedLargeSize`（固定 large ステージを選べるか）。
    pub show_fixed_large: bool,
    /// 全画面 / 埋め込み用のオーバーレイヘッダーか（`.stage-header-wrapper-overlay`）。
    pub overlay: bool,
    /// 埋め込みモードか（`.stage-header-wrapper-overlay.embedded` — 背景透明 + 設定ボタン対応）。
    pub embedded: bool,
}

impl StageHeaderLayout {
    /// 通常のエディター用。`menu_rect` は `.stage-menu-wrapper` の矩形。
    pub fn editor(menu_rect: Rect, small: bool, show_fixed_large: bool) -> Self {
        Self {
            menu_rect,
            small,
            show_fixed_large,
            overlay: false,
            embedded: false,
        }
    }

    /// 全画面用。`menu_rect` はステージ幅で中央寄せした矩形。
    pub fn overlay(menu_rect: Rect, small: bool) -> Self {
        Self {
            menu_rect,
            small,
            show_fixed_large: false,
            overlay: true,
            embedded: false,
        }
    }

    /// 埋め込みモード用。`menu_rect` はステージ幅で中央寄せした矩形。
    pub fn embedded(menu_rect: Rect) -> Self {
        Self {
            menu_rect,
            small: false,
            show_fixed_large: false,
            overlay: true,
            embedded: true,
        }
    }
}

/// CSS の `getStageDimensions` と同じく、ヘッダーの最小幅の基準になる値を返す。
fn menu_y(menu_rect: Rect, height: f32) -> f32 {
    menu_rect.min.y + (menu_rect.height() - height) / 2.0
}

fn shrink_controls_rect(menu: Rect, flow_rtl: bool, right_cluster_w: f32, ctrl_h: f32) -> Rect {
    let reserve = (right_cluster_w + 4.0).clamp(0.0, menu.width());
    let y = menu_y(menu, ctrl_h);
    if flow_rtl {
        Rect::from_min_max(pos2(menu.min.x + reserve, y), pos2(menu.max.x, y + ctrl_h))
    } else {
        Rect::from_min_max(pos2(menu.min.x, y), pos2(menu.max.x - reserve, y + ctrl_h))
    }
}

struct EditorButtonsSizing {
    btn_w: f32,
    btn_h: f32,
    tool_w: f32,
    total_w: f32,
}

fn compute_editor_buttons_sizing(
    layout: StageHeaderLayout,
    addons: Option<&Addons>,
) -> EditorButtonsSizing {
    let compact = addons.map_or(rw_addons::theme::CompactMetrics::NORMAL, |a| {
        a.active().compact()
    });
    let base_btn = if !layout.overlay && compact.active {
        compact.stage_button_size
    } else {
        BUTTON_SIZE
    };
    let ctrl_btn = if !layout.overlay && compact.active {
        compact.stage_control_size
    } else {
        controls::BUTTON_SIZE
    };
    let base_tool = if !layout.overlay && compact.active {
        24.0
    } else {
        32.0
    };
    let stage_hidden = addons.is_some_and(Addons::stage_hidden);
    let hide_enabled = addons.is_some_and(|a| a.active().enabled("hide-stage"));
    let pause_enabled = addons.is_some_and(|a| a.active().enabled("pause"));
    let toggle_count = 2 + usize::from(layout.show_fixed_large) + usize::from(hide_enabled);
    let tools_count = addons.map_or(0, Addons::stage_tools_count);
    let primary_w = if stage_hidden {
        0.0
    } else {
        ctrl_btn * (2 + usize::from(pause_enabled)) as f32
    };
    let gaps = TOGGLE_GAP + if tools_count > 0 { TOGGLE_GAP } else { 0.0 };
    let normal_w = base_btn * (1 + toggle_count) as f32 + tools_count as f32 * base_tool + gaps;
    if primary_w + normal_w <= layout.menu_rect.width() {
        return EditorButtonsSizing {
            btn_w: base_btn,
            btn_h: base_btn,
            tool_w: base_tool,
            total_w: normal_w,
        };
    }
    let avail = (layout.menu_rect.width() - primary_w - gaps).max(0.0);
    let mut tool_w = 24.0_f32.min(base_tool);
    let mut btn_w = base_btn;
    let total_with_compact_tools = btn_w * (1 + toggle_count) as f32 + tool_w * tools_count as f32;
    if total_with_compact_tools > avail {
        let total_btns = (1 + toggle_count + tools_count) as f32;
        if total_btns > 0.0 {
            let shared = (avail / total_btns).clamp(20.0, base_btn).floor();
            btn_w = shared;
            tool_w = shared.min(24.0);
        }
    }
    let total_w = btn_w * (1 + toggle_count) as f32 + tool_w * tools_count as f32 + gaps;
    EditorButtonsSizing {
        btn_w,
        btn_h: base_btn,
        tool_w,
        total_w,
    }
}

/// ステージヘッダーを描く。
pub fn show(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    layout: StageHeaderLayout,
) {
    show_inner(ui, state, rt, theme, layout, None);
}

pub fn show_with_addons(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    layout: StageHeaderLayout,
    addons: &mut Addons,
) {
    show_inner(ui, state, rt, theme, layout, Some(addons));
}

fn show_inner(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    layout: StageHeaderLayout,
    mut addons: Option<&mut Addons>,
) {
    if layout.overlay {
        // `.stage-header-wrapper-overlay { background-color: $fullscreen-accent }`
        // `.stage-header-wrapper-overlay.embedded { background-color: transparent }`
        if !layout.embedded {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, theme.fullscreen_accent);
        }
        let settings_w = if layout.embedded && state.settings_button {
            TOGGLE_GAP + BUTTON_SIZE
        } else {
            0.0
        };
        let gamepad_w = addons
            .as_deref()
            .filter(|a| a.show_gamepad_button())
            .map_or(0.0, |a| TOGGLE_GAP + a.gamepad_button_width());
        let right_cluster_w = BUTTON_SIZE + settings_w + gamepad_w;
        show_controls(
            ui,
            state,
            rt,
            theme,
            layout,
            addons.as_deref(),
            right_cluster_w,
        );
        show_overlay_buttons(ui, state, theme, layout, addons);
    } else {
        let sizing = compute_editor_buttons_sizing(layout, addons.as_deref());
        if !addons.as_deref().is_some_and(Addons::stage_hidden) {
            show_controls(
                ui,
                state,
                rt,
                theme,
                layout,
                addons.as_deref(),
                sizing.total_w,
            );
        }
        show_editor_buttons(ui, state, theme, layout, addons.take(), sizing);
    }
}

pub fn show_player(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    menu: Rect,
) {
    show_player_inner(ui, state, rt, theme, menu, None);
}

pub fn show_player_with_addons(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    menu: Rect,
    addons: &mut Addons,
) {
    show_player_inner(ui, state, rt, theme, menu, Some(addons));
}

fn show_player_inner(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    menu: Rect,
    addons: Option<&mut Addons>,
) {
    let rtl = rw_i18n::is_rtl();
    let reverse = addons
        .as_deref()
        .is_some_and(|addons| addons.active().reverse_stage_controls());
    let flow_rtl = rtl ^ reverse;
    let gamepad_w = addons
        .as_deref()
        .filter(|a| a.show_gamepad_button())
        .map_or(0.0, |a| TOGGLE_GAP + a.gamepad_button_width());
    let right_cluster_w = BUTTON_SIZE + gamepad_w;
    show_controls_with_mode(
        ui,
        state,
        rt,
        theme,
        StageHeaderLayout::editor(menu, false, false),
        ProjectMode::Player,
        addons.as_deref(),
        right_cluster_w,
    );
    let y = menu_y(menu, BUTTON_SIZE);
    let x = if flow_rtl {
        menu.left()
    } else {
        menu.right() - BUTTON_SIZE
    };
    let rect = Rect::from_min_size(pos2(x, y), vec2(BUTTON_SIZE, BUTTON_SIZE));
    if stage_button(ui, rect, Icon::Fullscreen, theme, rtl).clicked() {
        state.fullscreen = true;
    }
    if let Some(addons) = addons
        && addons.show_gamepad_button()
    {
        let gp_w = addons.gamepad_button_width();
        let gp_x = if flow_rtl {
            rect.max.x + TOGGLE_GAP
        } else {
            rect.min.x - TOGGLE_GAP - gp_w
        };
        let mut gp_ui = row(
            ui,
            Rect::from_min_size(pos2(gp_x, menu_y(menu, 32.0)), vec2(gp_w, 32.0)),
            flow_rtl,
        );
        addons.show_gamepad_tool(&mut gp_ui, theme);
    }
}

fn show_controls(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    layout: StageHeaderLayout,
    addons: Option<&Addons>,
    right_cluster_w: f32,
) {
    let mode = if layout.embedded {
        ProjectMode::Embedded
    } else if state.player_only {
        ProjectMode::Player
    } else {
        ProjectMode::Editor
    };
    show_controls_with_mode(ui, state, rt, theme, layout, mode, addons, right_cluster_w);
}

#[allow(clippy::too_many_arguments)]
fn show_controls_with_mode(
    ui: &mut Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    layout: StageHeaderLayout,
    mode: ProjectMode,
    addons: Option<&Addons>,
    right_cluster_w: f32,
) {
    let rtl = rw_i18n::is_rtl();
    let reverse = addons.is_some_and(|addons| addons.active().reverse_stage_controls());
    let flow_rtl = rtl ^ reverse;
    let ctrl_h = if !layout.overlay && mode == ProjectMode::Editor {
        addons.map_or(controls::HEIGHT, |a| {
            a.active().compact().stage_control_size
        })
    } else {
        controls::HEIGHT
    };
    let controls_rect = shrink_controls_rect(layout.menu_rect, flow_rtl, right_cluster_w, ctrl_h);
    controls::show_with_addons(
        ui,
        state,
        rt,
        theme,
        controls_rect,
        layout.small,
        mode,
        addons,
    );
}

fn show_overlay_buttons(
    ui: &mut Ui,
    state: &mut AppState,
    theme: &Theme,
    layout: StageHeaderLayout,
    addons: Option<&mut Addons>,
) {
    let rtl = rw_i18n::is_rtl();
    let reverse = addons
        .as_deref()
        .is_some_and(|addons| addons.active().reverse_stage_controls());
    let flow_rtl = rtl ^ reverse;
    let menu = layout.menu_rect;
    let y = menu_y(menu, BUTTON_SIZE);

    let fs_x = if flow_rtl {
        menu.min.x
    } else {
        menu.max.x - BUTTON_SIZE
    };
    let fs_rect = Rect::from_min_size(pos2(fs_x, y), vec2(BUTTON_SIZE, BUTTON_SIZE));
    let fs_icon = if state.fullscreen {
        Icon::Unfullscreen
    } else {
        Icon::Fullscreen
    };
    if stage_button(ui, fs_rect, fs_icon, theme, rtl).clicked() {
        state.fullscreen = !state.fullscreen;
    }

    let mut edge_rect = fs_rect;

    // Embedded settings button (`?settings-button`)
    if layout.embedded && state.settings_button {
        let settings_x = if flow_rtl {
            edge_rect.max.x + TOGGLE_GAP
        } else {
            edge_rect.min.x - TOGGLE_GAP - BUTTON_SIZE
        };
        let settings_rect =
            Rect::from_min_size(pos2(settings_x, y), vec2(BUTTON_SIZE, BUTTON_SIZE));
        if stage_button(ui, settings_rect, Icon::Settings, theme, rtl).clicked() {
            state.modals.open(rw_core::ModalKind::Settings);
        }
        edge_rect = settings_rect;
    }

    if let Some(addons) = addons
        && addons.show_gamepad_button()
    {
        let gp_w = addons.gamepad_button_width();
        let gp_x = if flow_rtl {
            edge_rect.max.x + TOGGLE_GAP
        } else {
            edge_rect.min.x - TOGGLE_GAP - gp_w
        };
        let mut gp_ui = row(
            ui,
            Rect::from_min_size(pos2(gp_x, menu_y(menu, 32.0)), vec2(gp_w, 32.0)),
            flow_rtl,
        );
        addons.show_gamepad_tool(&mut gp_ui, theme);
    }
}

#[derive(Clone, Copy)]
enum ToggleItem {
    HideStage,
    Size(StageSizeMode, Icon),
}

fn show_editor_buttons(
    ui: &mut Ui,
    state: &mut AppState,
    theme: &Theme,
    layout: StageHeaderLayout,
    mut addons: Option<&mut Addons>,
    sizing: EditorButtonsSizing,
) {
    let rtl = rw_i18n::is_rtl();
    let menu = layout.menu_rect;
    let btn_w = sizing.btn_w;
    let btn_h = sizing.btn_h;
    let y = menu_y(menu, btn_h);
    let stage_hidden = addons.as_deref().is_some_and(Addons::stage_hidden);
    let hide_enabled = addons
        .as_deref()
        .is_some_and(|a| a.active().enabled("hide-stage"));
    let reverse = addons
        .as_deref()
        .is_some_and(|addons| addons.active().reverse_stage_controls() && !addons.stage_hidden());
    let flow_rtl = rtl ^ reverse;
    let flip_toggle_icons = rtl
        ^ addons
            .as_deref()
            .is_some_and(|addons| addons.active().stage_on_left());

    // 全画面ボタン（`.stage-size-row > div > .stage-button`）
    let fullscreen_x = if flow_rtl {
        menu.min.x
    } else {
        menu.max.x - btn_w
    };
    let fullscreen_rect = Rect::from_min_size(pos2(fullscreen_x, y), vec2(btn_w, btn_h));
    if stage_button(ui, fullscreen_rect, Icon::Fullscreen, theme, rtl).clicked() {
        state.fullscreen = true;
    }

    // `.stage-size-toggle-group { margin-right: .2rem }` (LTR) / `margin-left: .2rem` (RTL)
    let mut buttons: Vec<ToggleItem> = Vec::with_capacity(4);
    if hide_enabled {
        buttons.push(ToggleItem::HideStage);
    }
    buttons.push(ToggleItem::Size(StageSizeMode::Small, Icon::SmallStage));
    if layout.show_fixed_large {
        buttons.push(ToggleItem::Size(StageSizeMode::Large, Icon::LargeStage));
    }
    buttons.push(ToggleItem::Size(
        StageSizeMode::Full,
        if layout.show_fixed_large {
            Icon::FullStage
        } else {
            Icon::LargeStage
        },
    ));

    let group_width = btn_w * buttons.len() as f32;
    let group_left = if flow_rtl {
        fullscreen_rect.max.x + TOGGLE_GAP
    } else {
        fullscreen_rect.min.x - TOGGLE_GAP - group_width
    };
    // scratch-gui components/stage-header/stage-header.css:48-52 (.stage-size-row > *)
    let group_rect = Rect::from_min_size(pos2(group_left, y), vec2(group_width, btn_h));
    ui.painter()
        .rect_filled(group_rect, CornerRadius::same(RADIUS), theme.ui_white);

    let count = buttons.len();
    let dark = theme.mode == rw_theme::Mode::Dark;
    let mut focused_button: Option<(Rect, CornerRadius)> = None;
    // 選択中ボタンのリングが次のボタンの内側ボーダーに重なる位置（LTR は右端、RTL は左端）。
    let mut focus_end_divider: Option<f32> = None;
    for (index, item) in buttons.iter().enumerate() {
        // `editor-buttons-reverse-order` moves the toggle group as a unit without reversing
        // `[Hide, Small, Large, Full]` internally; only `rtl` mirrors internal order.
        let visual_index = if rtl { count - 1 - index } else { index };
        let rect = Rect::from_min_size(
            pos2(group_left + btn_w * visual_index as f32, y),
            vec2(btn_w, btn_h),
        );
        let is_leftmost = visual_index == 0;
        let is_rightmost = visual_index + 1 == count;
        let corners = CornerRadius {
            nw: if is_leftmost { RADIUS } else { 0 },
            sw: if is_leftmost { RADIUS } else { 0 },
            ne: if is_rightmost { RADIUS } else { 0 },
            se: if is_rightmost { RADIUS } else { 0 },
        };
        let tooltip = match *item {
            ToggleItem::HideStage => {
                rw_i18n::addon_msg_or("hide-stage/hide-stage", "Hide stage").to_owned()
            }
            ToggleItem::Size(StageSizeMode::Small, _) => {
                rw_i18n::t("gui.stageHeader.stageSizeSmall", "Switch to small stage")
            }
            ToggleItem::Size(StageSizeMode::Large | StageSizeMode::Constrained, _) => {
                rw_i18n::t("gui.stageHeader.stageSizeLarge", "Switch to large stage")
            }
            ToggleItem::Size(StageSizeMode::Full, _) => {
                if layout.show_fixed_large {
                    rw_i18n::t("tw.stageHeader.full", "Switch to full stage")
                } else {
                    rw_i18n::t("gui.stageHeader.stageSizeLarge", "Switch to large stage")
                }
            }
        };
        let id = ui.scope_id().with(("stage_size_toggle", index));
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tooltip);
        // A mouse click gives the DOM button focus, and `.button:focus::before`
        // (scratch-gui components/toggle-buttons/toggle-buttons.css:41-49) paints the
        // 1px `$looks-secondary` ring over the button's border box even for pointer
        // focus (`:focus`, not `:focus-visible`). egui only focuses on request.
        // The pixeldiff driver sets `stage_size` directly instead of clicking, so the
        // matching toggle takes the same focus through `focus_size_toggle_for_capture`.
        let capture_focus = ui
            .ctx()
            .data(|data| data.get_temp::<StageSizeMode>(egui::Id::new(CAPTURE_FOCUS_ID)));
        let focus_requested = match *item {
            ToggleItem::Size(mode, _) => capture_focus == Some(mode),
            ToggleItem::HideStage => false,
        };
        if response.clicked() || focus_requested {
            response.request_focus();
        }
        let (selected, icon) = match *item {
            ToggleItem::HideStage => (stage_hidden, Icon::HideStage),
            ToggleItem::Size(mode, icon) => (!stage_hidden && state.stage_size == mode, icon),
        };
        let dom_last = index + 1 == count;
        // scratch-gui components/toggle-buttons/toggle-buttons.css:79-81 (:active).
        let pressed = response.contains_pointer()
            && ui.input(|input| {
                input.pointer.primary_down()
                    && input
                        .pointer
                        .press_origin()
                        .is_some_and(|pos| rect.contains(pos))
            });
        if pressed {
            // `.button:active { background-color: $looks-transparent }`
            ui.painter()
                .rect_filled(rect, corners, theme.looks_transparent);
        } else if selected {
            // `.button[aria-pressed='true'] { background-color: $looks-light-transparent }`
            ui.painter()
                .rect_filled(rect, corners, theme.looks_light_transparent);
        }
        if response.has_focus() {
            // `.button:focus::before` (scratch-gui components/toggle-buttons/toggle-buttons.css:41-49)
            // is inset `1px` from the button's padding box. A button that is not the last DOM
            // child drops its end-side border (`border-right: none` in LTR,
            // `border-left: none` in RTL), so its padding box is 1px wider on that side and the
            // ring's end edge lands 1px past the button box, on the next button's border.
            let mut ring = rect;
            if !dom_last {
                if rtl {
                    ring.min.x -= BORDER_WIDTH;
                    focus_end_divider = Some(ring.min.x + 0.5);
                } else {
                    ring.max.x += BORDER_WIDTH;
                    focus_end_divider = Some(ring.max.x - 0.5);
                }
            }
            focused_button = Some((ring, corners));
        }
        let filter = if selected {
            Filter::Accent
        } else {
            Filter::IconGray { dark }
        };
        // `.button { padding: 0.25rem; border: 1px solid $ui-black-transparent; }` に
        // `[dir="ltr"] .button:not(:last-child) { border-right: none; }`（RTL では
        // `[dir="rtl"] .button:not(:last-child) { border-left: none; border-right: 1px solid }`）が
        // 重なるため、内容ボックスの横幅はボタンごとに非対称になる。2 ボタン構成なら
        // 左ボタンは `34 - 1(border-left) - 8(padding) = 25px`、右ボタンは
        // `34 - 2(border) - 8(padding) = 24px`、高さは両方 `34 - 2 - 8 = 24px`。
        // `.button > img` は `width: 100%; height: 100%`（`styles.stageButtonIcon`）なので
        // アイコンはこの内容ボックスをそのまま満たす。
        // scratch-gui components/toggle-buttons/toggle-buttons.css:11-13,27-34
        // scratch-gui components/stage-header/stage-header.jsx:214-241 (iconClassName)
        let (border_left, border_right) = if rtl {
            (if dom_last { BORDER_WIDTH } else { 0.0 }, BORDER_WIDTH)
        } else {
            (BORDER_WIDTH, if dom_last { BORDER_WIDTH } else { 0.0 })
        };
        let content = Rect::from_min_max(
            pos2(
                rect.min.x + border_left + TOGGLE_PADDING,
                rect.min.y + BORDER_WIDTH + TOGGLE_PADDING,
            ),
            pos2(
                rect.max.x - border_right - TOGGLE_PADDING,
                rect.max.y - BORDER_WIDTH - TOGGLE_PADDING,
            ),
        );
        let icon_rect = Rect::from_center_size(
            content.center(),
            vec2(content.width().max(12.0), content.height().max(12.0)),
        );
        // `.sa-hide-stage-button .stage-button-icon { height: auto }`
        // (scratch-gui/src/addons/addons/hide-stage/style.css:1-4) keeps the SVG's 1:1 aspect
        // ratio: `width: 100%` of the 25px content box (`34 - 1px border-left - 8px padding`; the
        // non-last button keeps only its start-side border, see the comment above) and a `height`
        // that is `auto`, so the 20x20 icon renders 25x25 and the button's flex `align-items:
        // center` centres it in the 34px box. Every other button uses the CSS `height: 100%`
        // (scratch-gui components/stage-header/stage-header.css:80-84), i.e. 25x24.
        let icon_size = match *item {
            ToggleItem::HideStage => vec2(content.width(), content.width()),
            _ => vec2(content.width().max(12.0), content.height().max(12.0)),
        };
        let icon_rect = Rect::from_center_size(content.center(), icon_size);
        if flip_toggle_icons {
            icons::paint_flipped(ui, icon, filter, theme.looks_secondary, icon_rect);
        } else {
            icons::paint(ui, icon, filter, theme.looks_secondary, icon_rect);
        }
        if response.clicked() {
            match *item {
                ToggleItem::HideStage => {
                    if let Some(addons) = addons.as_deref_mut() {
                        // `hide-stage/userscript.js:8-20`: the Hide button is idempotent.
                        addons.hide_stage();
                    }
                }
                ToggleItem::Size(mode, _) => {
                    state.stage_size = mode;
                    if let Some(addons) = addons.as_deref_mut() {
                        addons.set_stage_hidden(false);
                    }
                }
            }
        }
    }
    // scratch-gui components/toggle-buttons/toggle-buttons.css:13,32-39
    ui.painter().rect_stroke(
        group_rect,
        CornerRadius::same(RADIUS),
        Stroke::new(BORDER_WIDTH, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    for i in 1..count {
        let div_x = group_left + btn_w * i as f32 + 0.5;
        ui.painter().line_segment(
            [
                pos2(div_x, y + BORDER_WIDTH),
                pos2(div_x, y + btn_h - BORDER_WIDTH),
            ],
            Stroke::new(BORDER_WIDTH, theme.ui_black_transparent),
        );
    }
    if let Some((focus_rect, focus_corners)) = focused_button {
        // scratch-gui components/toggle-buttons/toggle-buttons.css:41-49 (.button:focus::before)
        ui.painter().rect_stroke(
            focus_rect,
            focus_corners,
            Stroke::new(BORDER_WIDTH, theme.looks_secondary),
            StrokeKind::Inside,
        );
    }
    if let Some(div_x) = focus_end_divider {
        // 次の DOM ボタンの内側ボーダーはリングより後に描かれるため、リングの端を覆う。
        // scratch-gui components/toggle-buttons/toggle-buttons.css:27-34 (.button:not(:last-child))
        ui.painter().line_segment(
            [pos2(div_x, y), pos2(div_x, y + btn_h)],
            Stroke::new(BORDER_WIDTH, theme.ui_black_transparent),
        );
    }
    let Some(addons) = addons else {
        return;
    };
    let tools_count = addons.stage_tools_count();
    let width = tools_count as f32 * sizing.tool_w;
    if width > 0.0 {
        let left = if flow_rtl {
            group_rect.right() + TOGGLE_GAP
        } else {
            group_left - TOGGLE_GAP - width
        };
        let mut tools = row(
            ui,
            Rect::from_min_size(
                pos2(left, menu_y(menu, sizing.tool_w)),
                vec2(width, sizing.tool_w),
            ),
            flow_rtl,
        );
        addons.show_stage_tools_sized(&mut tools, theme, sizing.tool_w);
    }
}

pub(super) fn row(ui: &mut Ui, rect: Rect, reverse: bool) -> Ui {
    let layout = if reverse {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    child.spacing_mut().item_spacing.x = 0.0;
    child
}

/// `.stage-button`（全画面 / 全画面解除 / 設定）。
fn stage_button(ui: &mut Ui, rect: Rect, icon: Icon, theme: &Theme, rtl: bool) -> Response {
    let tooltip = match icon {
        Icon::Fullscreen => rw_i18n::t("gui.stageHeader.fullscreenControl", "Full Screen Control"),
        Icon::Unfullscreen => {
            rw_i18n::t("gui.stageHeader.stageSizeUnFull", "Exit full screen mode")
        }
        Icon::Settings => rw_i18n::t("tw.openAdvanced", "Open advanced settings"),
        _ => String::new(),
    };
    let mut response = ui
        .interact(
            rect,
            ui.scope_id().with(("stage_header_btn", icon as u8)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if !tooltip.is_empty() {
        response = response.on_hover_text(tooltip);
    }
    let painter = ui.painter();
    // scratch-gui components/stage-header/stage-header.css:66-70,76-78
    let chrome_rect = rect.round_to_pixels(painter.pixels_per_point());
    painter.rect_filled(chrome_rect, CornerRadius::same(RADIUS), theme.ui_white);
    if response.is_pointer_button_down_on() {
        painter.rect_filled(
            chrome_rect,
            CornerRadius::same(RADIUS),
            theme.looks_transparent,
        );
    }
    painter.rect_stroke(
        chrome_rect,
        CornerRadius::same(RADIUS),
        Stroke::new(BORDER_WIDTH, theme.ui_black_transparent),
        StrokeKind::Inside,
    );
    // `.stage-button-icon { filter: $filter-icon-gray }`
    let icon_side = (rect.width() - STAGE_BUTTON_PADDING * 2.0)
        .min(rect.height() - STAGE_BUTTON_PADDING * 2.0)
        .max(12.0);
    let icon_rect = Rect::from_center_size(rect.center(), vec2(icon_side, icon_side));
    let filter = Filter::IconGray {
        dark: theme.mode == rw_theme::Mode::Dark,
    };
    if rtl {
        icons::paint_flipped(ui, icon, filter, theme.looks_secondary, icon_rect);
    } else {
        icons::paint(ui, icon, filter, theme.looks_secondary, icon_rect);
    }
    response
}
