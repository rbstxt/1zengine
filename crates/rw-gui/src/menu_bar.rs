//! TurboWarp のメニューバー。`reference/scratch-gui/src/components/menu-bar/` を 1:1 で再現する。
//! 寸法・色は `menu-bar.css` / `menu.css` / `settings-menu.css` / `project-title-input.css` の
//! 数値をそのまま使う（1rem = 16px）。
//!
//! # ランタイムへ送る `Command`
//!
//! 既存の variant があるもの:
//! - File > Load from your computer → [`Command::LoadProject`]
//! - File > Save to your computer / Save to separate file... → [`Command::SaveProject`]
//! - File > Save as... / Save to {file} → `tw.saveAsNew` / `tw.saveToHandle` (File System Access)
//! - Cmd/Ctrl+S → `tw.smartSave` (scratch-gui containers/menu-bar-hoc.jsx:42)
//! - Edit > Turn on/off Turbo Mode → [`Command::SetTurboMode`]
//! - Edit > Turn on/off 60 FPS Mode → [`Command::SetFramerate`]
//!
//! Runtime commands are documented in docs/bridge.md.

mod assets;
mod browser_icon;
mod dropdown;
mod file_load;
mod label_text;
mod settings;

use egui::emath::GuiRounding;
use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use rw_bridge::Runtime;
use rw_core::{
    AddonSettingsRequest, AlertIcon, AlertLevel, AlertType, AppState, Command, ConfirmRequest,
    ModalKind,
};
use rw_theme::{
    Accent, Mode, REM, TextInput, Theme,
    blocks::BlockTheme,
    metrics,
    preferences::Preferences,
    text::{self, TextStyle},
};

use assets::Icon;
use dropdown::{Entry, MenuStyle};

const STATE_ID: &str = "rw_menu_bar_state";
const TITLE_ID: &str = "rw_menu_bar_title";
/// `$space` = 0.5rem = 8px (scratch-gui css/units.css:4, components/menu-bar/menu-bar.css:10,43,91).
const GAP: f32 = metrics::SPACE;
/// `.file-group .menu-bar-item { padding: 0 0.5rem }` (scratch-gui components/menu-bar/menu-bar.css:94-96).
const BAR_ITEM_PAD_X: f32 = 0.5 * REM;
/// Menu bar icon `<img width={20} height={20}>` (scratch-gui components/menu-bar/menu-bar.jsx:504-505,573-574,728-729,896-897,916-917, settings-menu.jsx:38-39).
const BAR_ICON_SIZE: f32 = 20.0;
/// `.collapsible-label { margin: 0 .25rem }` & `.dropdown-label` start margin (scratch-gui components/menu-bar/menu-bar.css:218-220, settings-menu.css:35,39).
const BAR_LABEL_MARGIN_X: f32 = 0.25 * REM;
/// `.dropdown-label { margin: 0 0.5rem 0 0.25rem }` end margin (scratch-gui components/menu-bar/settings-menu.css:35,39).
const SETTINGS_LABEL_MARGIN_END: f32 = 0.5 * REM;
/// Dropdown caret `<img width={8} height={5}>` (scratch-gui components/menu-bar/menu-bar.jsx:510-511,586-587,741-742, settings-menu.jsx:51-52).
const CARET_WIDTH: f32 = 8.0;
const CARET_HEIGHT: f32 = 5.0;
/// `@media only screen and (max-width: 1124px)` hides `.collapsible-label` & `.dropdown-label`
/// (scratch-gui components/menu-bar/menu-bar.css:222-225, settings-menu.css:65-69).
const COLLAPSE_LABELS_MAX_WIDTH: f32 = 1124.0;
/// `.divider { height: 34px }` (scratch-gui components/menu-bar/menu-bar.css:114-116).
const DIVIDER_HEIGHT: f32 = 34.0;
const DIVIDER_WIDTH: f32 = 1.0; // scratch-gui components/divider/divider.css:4
/// Blink's styled_stroke_data.cc:40-74 fits seven 3px dashes on a 34px edge.
/// Six adjusted gaps are closer to the preferred 2px gap than seven would be.
const DIVIDER_DASH_LEN: f32 = 3.0 * DIVIDER_WIDTH;
const DIVIDER_DASH_GAP: f32 = (DIVIDER_HEIGHT - 7.0 * DIVIDER_DASH_LEN) / 6.0;
/// `.outlined-button { padding-left: .75rem; padding-right: .75rem }` (scratch-gui components/button/button.css:10-11).
const BUTTON_PAD_X: f32 = 0.75 * REM;
/// `[dir="ltr"] .icon { margin-right: .5rem }` (scratch-gui components/button/button.css:19-25).
const BUTTON_ICON_GAP: f32 = 0.5 * REM;
/// `.community-button-icon { height: 1.25rem }` + `iconWidth={20} iconHeight={20}`
/// (scratch-gui components/menu-bar/community-button.css:8, community-button.jsx:21-22, tw-see-inside.css:10, tw-see-inside.jsx:21-22).
const COMMUNITY_ICON_SIZE: f32 = 1.25 * REM;
/// `.feedback-button { height: 34px }` (scratch-gui components/menu-bar/menu-bar.css:108-112).
const FEEDBACK_BUTTON_HEIGHT: f32 = 34.0;
/// `.title-field { font-size: .8rem }` (scratch-gui components/menu-bar/project-title-input.css:26).
const TITLE_FONT_SIZE: f32 = 0.8 * REM;
/// `$menu-bar-item-max-width` = 12rem (scratch-gui css/units.css:29, components/menu-bar/menu-bar.css:78).
const TITLE_MAX_WIDTH: f32 = 12.0 * REM;
const TITLE_MIN_WIDTH: f32 = 2.0 * REM; // scratch-gui components/menu-bar/menu-bar.css:82-85
const INLINE_MESSAGE_PAD_X: f32 = 0.5 * REM; // scratch-gui components/alerts/inline-message.css:11
const SAVE_STATUS_PAD_X: f32 = 0.5 * REM; // scratch-gui components/menu-bar/save-status.css:5
/// `$project-title-inactive` = rgba(255,255,255,.25) (scratch-gui css/colors.css).
const WHITE_25: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 64);
const FEEDBACK_URL: &str = "https://github.com/rbstxt/rustwarp";
/// `.author-info { margin-left: .25rem; margin-right: .6875rem }` (scratch-gui components/menu-bar/menu-bar.css:118-121).
const AUTHOR_MARGIN_LEFT: f32 = 0.25 * REM;
const AUTHOR_MARGIN_RIGHT: f32 = 0.6875 * REM;
/// `$menu-bar-button-size` = 2rem (scratch-gui css/units.css:14, components/menu-bar/user-avatar.css:5-6).
const AUTHOR_AVATAR_SIZE: f32 = 2.0 * REM;
/// `.avatar { margin-right: .5625rem }` (scratch-gui components/menu-bar/author-info.css:13).
const AUTHOR_AVATAR_GAP: f32 = 0.5625 * REM;
/// `$menu-bar-item-max-width` = 20rem (scratch-gui components/menu-bar/author-info.css:17,29).
const AUTHOR_MAX_TEXT_WIDTH: f32 = 20.0 * REM;
/// `$menu-bar-large-font-size` = 0.875rem (scratch-gui components/menu-bar/author-info.css:20).
const AUTHOR_TITLE_FONT_SIZE: f32 = 0.875 * REM;
/// `$menu-bar-standard-font-size` = 0.75rem (scratch-gui components/menu-bar/author-info.css:30).
const AUTHOR_USER_FONT_SIZE: f32 = 0.75 * REM;

/// 設定メニューの中のサブメニュー。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SubMenuId {
    Language,
    Blocks,
    Accent,
}

/// メニュー項目が選ばれたときの動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    NewProject,
    LoadFromComputer,
    SaveToHandle,
    SaveAsNew,
    SaveProject,
    PackageProject,
    RestorePoints,
    RestoreDeleted,
    ToggleTurbo,
    ToggleFramerate,
    ChangeUsername,
    ToggleCloudVariables,
    OpenAdvancedSettings,
    OpenAbout,
    OpenAddonSettings(&'static str),
    OpenFeedback,
    SetLanguage(&'static str),
    SetGuiTheme(Mode),
    SetBlocksTheme(BlockTheme),
    SetAccent(Accent),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PendingFileAction {
    NewProject,
    LoadFromComputer,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TopMenu {
    Settings,
    File,
    Edit,
    Compiler,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BarKind {
    Settings,
    File,
    Edit,
    Addons,
    Advanced,
    Compiler,
}

impl BarKind {
    fn menu(self) -> Option<TopMenu> {
        match self {
            Self::Settings => Some(TopMenu::Settings),
            Self::File => Some(TopMenu::File),
            Self::Edit => Some(TopMenu::Edit),
            Self::Compiler => Some(TopMenu::Compiler),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct MenuBarState {
    open: Option<TopMenu>,
    sub: Option<SubMenuId>,
    sub_pinned: bool,
    /// 前フレームのサブメニュー矩形（ホバーを維持するため）。
    sub_rect: Option<Rect>,
    last_sub: Option<SubMenuId>,
    language_scroll: f32,
    preferences: Preferences,
    /// scratch-l10n のロケールコード。
    locale: &'static str,
    fps: u32,
    pending_file_confirm: Option<(u64, PendingFileAction)>,
}

impl Default for MenuBarState {
    fn default() -> Self {
        Self {
            open: None,
            sub: None,
            sub_pinned: false,
            sub_rect: None,
            last_sub: None,
            language_scroll: 0.0,
            preferences: Preferences::default(),
            locale: rw_i18n::locale_code(),
            fps: 30,
            pending_file_confirm: None,
        }
    }
}

impl MenuBarState {
    fn close(&mut self) {
        self.open = None;
        self.sub = None;
        self.sub_pinned = false;
        self.sub_rect = None;
        self.last_sub = None;
    }
}

fn state_id() -> egui::Id {
    egui::Id::unique(STATE_ID)
}

fn bar_font(ctx: &egui::Context) -> TextStyle {
    // scratch-gui components/menu-bar/menu-bar.css:29 and css/units.css:25.
    TextStyle::gui(metrics::MENU_BAR_STANDARD_FONT_SIZE * rw_theme::player_rem_scale(ctx)).bold()
}

fn text_width(ctx: &egui::Context, text: &str) -> f32 {
    text::measure(ctx, text, bar_font(ctx)).x
}

fn centered_bar_child(parent: Rect, left: f32, size: Vec2) -> Rect {
    // scratch-gui components/menu-bar/menu-bar.css:41,61-65,90 and button.css:7-9.
    Rect::from_min_size(
        Pos2::new(left, parent.top() + (parent.height() - size.y) * 0.5),
        size,
    )
}

/// The surface under a run on the bar itself: the flat fill or the accent gradient.
///
/// The reference always paints the flat `$menu-bar-background`
/// (scratch-gui components/menu-bar/menu-bar.css:31-33); the rainbow accent adds an
/// `$menu-bar-background-image` gradient over it (lib/themes/accent/rainbow.js:19), which
/// the opaque tile reproduces in `label_text`.
fn bar_run_surface(
    theme: &Theme,
    foreground: Color32,
    clip: Rect,
    bar: Rect,
) -> label_text::Surface {
    label_text::Surface::on_bar(theme, foreground, clip, bar)
}

/// The surface under a run on a hovered/active bar item.
///
/// `.menu-bar-item.active, .menu-bar-item.hoverable:hover { background-color:
/// $ui-black-transparent }` (scratch-gui components/menu-bar/menu-bar.css:70-76). The
/// translucent fill is composited over a flat fill; the rainbow gradient cannot be
/// pre-composited, so hovered runs keep the grayscale painter there.
fn hover_surface(theme: &Theme, foreground: Color32, clip: Rect) -> Option<label_text::Surface> {
    if theme.menu_bar_background_image.is_some() {
        return None;
    }
    Some(label_text::Surface::new(
        foreground,
        label_text::over(theme.menu_bar_background, theme.ui_black_transparent),
        clip,
    ))
}

/// Paint a menu bar run on its opaque CSS surface.
///
/// `background` is the composited surface colour under the glyphs (bar fill, hovered bar
/// fill, title field fill or the white feedback button). Chromium uses LCD subpixel
/// antialiasing for the same text in the reference DOM, so painting through the opaque
/// tile in `label_text` reproduces the coloured fringes instead of grayscale coverage.
fn paint_run(
    painter: &egui::Painter,
    mut anchor: Pos2,
    align: Align2,
    value: &str,
    style: TextStyle,
    foreground: Color32,
    surface: Option<label_text::Surface>,
) {
    // CSS centers each flex child's line box (menu-bar.css:41,63,90,142 and
    // button.css:7-9). Apply the existing browser text-rasterization offset
    // consistently across labels. Replaced elements use their own CSS boxes.
    anchor.y += text::hidpi_centered_offset(painter.pixels_per_point());
    if let Some(surface) = surface
        && label_text::paint_opaque_aligned(painter, anchor, align, value, style, surface).is_some()
    {
        return;
    }
    text::paint_aligned(painter, anchor, align, value, style, foreground);
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
) -> Option<Preferences> {
    show_mode(ui, state, rt, theme, false)
}

pub fn show_player(
    ui: &mut egui::Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
) -> Option<Preferences> {
    let rect = Rect::from_min_size(
        ui.max_rect().min,
        Vec2::new(
            ui.max_rect().width(),
            metrics::MENU_BAR_HEIGHT * rw_theme::player_rem_scale(ui.ctx()),
        ),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        show_mode(ui, state, rt, theme, true)
    })
    .inner
}

fn show_mode(
    ui: &mut egui::Ui,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    player: bool,
) -> Option<Preferences> {
    let ctx = ui.ctx().clone();
    let bar_rect = ui.max_rect();
    let mut ms = ctx
        .data(|data| data.get_temp::<MenuBarState>(state_id()))
        .unwrap_or_default();
    let preferences = Preferences::from(theme);
    ms.preferences = preferences;
    ms.locale = rw_i18n::locale_code();
    ms.fps = state.modals.settings.framerate.round() as u32;
    if rw_theme::popups_dismissed(&ctx) {
        ms.close();
    }
    // GAP-3: Escape closes any open Menu Bar dropdown (File/Edit/Settings/Compiler and submenus).
    if ms.open.is_some()
        && !state.modals.any_modal_open()
        && ctx.input(|input| input.key_pressed(egui::Key::Escape))
    {
        ms.close();
    }

    if let Some((id, action)) = ms.pending_file_confirm {
        if let Some(outcome) = state.modals.take_confirm_result_matching(id) {
            ms.pending_file_confirm = None;
            if outcome.confirmed {
                execute_file_action(action, rt);
            }
        } else if !state.modals.is_open(ModalKind::Confirm) {
            ms.pending_file_confirm = None;
        }
    }

    // wasm のファイル選択は非同期なので、完了したものをここで拾う。
    for bytes in file_load::take_pending() {
        rt.send(Command::LoadProject { bytes });
    }

    theme.paint_menu_bar(ui.painter(), bar_rect);

    // menu-bar.jsx の handleKeyPress と同じ（Cmd+S / Ctrl+S, Cmd+O / Ctrl+O、Shift/Alt 併用は除外）。
    let (save_key, open_key) = ctx.input_mut(|input| {
        let mut save = false;
        let mut open = false;
        input.events.retain(|event| {
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
                && modifiers.matches_exact(egui::Modifiers::COMMAND)
            {
                if !save && *key == egui::Key::S {
                    save = true;
                    return false;
                }
                if !open && *key == egui::Key::O {
                    open = true;
                    return false;
                }
            }
            true
        });
        (save, open)
    });
    if save_key {
        ms.close();
        state.modals.show_standard_alert("saving");
        raw(rt, "tw.smartSave", "[]");
    }
    if open_key {
        ms.close();
        trigger_file_action(PendingFileAction::LoadFromComputer, &mut ms, state, rt);
    }

    let rtl = rw_i18n::is_rtl();
    let rem = rw_theme::player_rem_scale(&ctx);
    let gap = GAP * rem;
    let community_icon = COMMUNITY_ICON_SIZE * rem;
    let font = bar_font(&ctx);
    let fg = theme.menu_bar_foreground;
    use rw_addons::Addons;
    let settings = Addons::settings_for(&ctx);
    let visibility = settings.as_ref().map_or(
        rw_addons::theme::MenuBarVisibility {
            labels: bar_rect.width() > COLLAPSE_LABELS_MAX_WIDTH,
            icons: true,
            labels_plain: false,
        },
        |settings| settings.menu_bar_visibility(bar_rect.width()),
    );
    // Base breakpoint (scratch-gui components/menu-bar/menu-bar.css:216-226,
    // components/settings-menu/settings-menu.css:65-69) plus the `custom-menu-bar`
    // overrides (menu-labels.css:1-18, menu-icons.css:1-5).
    let show_labels = visibility.labels;
    let icons_visible = visibility.icons;
    let labels_plain = visibility.labels_plain;
    let show_feedback = settings
        .as_ref()
        .is_none_or(|settings| !settings.enabled("tw-remove-feedback"));

    // ---- メニュー項目 -------------------------------------------------------
    let show_compiler_errors =
        !state.compile_errors.is_empty() || crate::is_pixel_state(&ctx, "menu-compiler-errors");
    let (start, direction, text_align) = if rtl {
        (bar_rect.right(), -1.0, Align2::RIGHT_CENTER)
    } else {
        (bar_rect.left(), 1.0, Align2::LEFT_CENTER)
    };
    let mut cursor = start;
    let layout_start = crate::perf::start();
    let bar_items = [
        (BarKind::Compiler, Icon::Compiler, "", ""),
        (
            BarKind::Settings,
            Icon::Settings,
            "gui.menuBar.settings",
            "Settings",
        ),
        (BarKind::File, Icon::File, "gui.menuBar.file", "File"),
        (BarKind::Edit, Icon::Edit, "gui.menuBar.edit", "Edit"),
        (BarKind::Addons, Icon::Addons, "tw.menuBar.addons", "Addons"),
        (
            BarKind::Advanced,
            Icon::Advanced,
            "tw.menuBar.advanced",
            "Advanced",
        ),
    ]
    .map(|(kind, icon, message, fallback)| {
        if kind == BarKind::Compiler && !show_compiler_errors {
            return None;
        }
        let label =
            (show_labels && kind != BarKind::Compiler).then(|| rw_i18n::t(message, fallback));
        // custom-menu-bar/menu-labels.css:1-3 hides `[file-group] > [hoverable] > img`.
        // Compiler is wrapped in a bare `<div>` child (menu-bar.jsx:495-500), so its icon is
        // outside that child selector and stays visible; every other item loses its icon.
        // `icons_visible` covers the addon-less base breakpoint, where the base CSS already
        // hides the labels and keeps the icons.
        let show_icon = icons_visible || kind == BarKind::Compiler;
        let show_caret = show_icon && kind.menu().is_some();
        let icon_width = if show_icon { BAR_ICON_SIZE } else { 0.0 };
        let (margin_start, margin_end) = if label.is_some() && !labels_plain {
            let end = if kind == BarKind::Settings {
                SETTINGS_LABEL_MARGIN_END * rem
            } else {
                BAR_LABEL_MARGIN_X * rem
            };
            (BAR_LABEL_MARGIN_X * rem, end)
        } else {
            (0.0, 0.0)
        };
        let label_offset = BAR_ITEM_PAD_X * rem + icon_width + margin_start;
        let caret_offset =
            label_offset + label.as_ref().map_or(0.0, |label| text_width(&ctx, label)) + margin_end;
        let width =
            caret_offset + if show_caret { CARET_WIDTH } else { 0.0 } + BAR_ITEM_PAD_X * rem;
        let end = cursor + direction * width;
        let rect = Rect::from_min_max(
            Pos2::new(cursor.min(end), bar_rect.top()),
            Pos2::new(cursor.max(end), bar_rect.bottom()),
        );
        cursor = end + direction * gap;
        Some((
            kind,
            rect,
            label,
            label_offset,
            show_icon.then_some(icon),
            show_caret,
        ))
    });
    // TurboWarp appends this text-only button to the file group
    // (addons/mediarecorder/userscript.js:330-348).
    let recorder = (!player
        && settings
            .as_ref()
            .is_some_and(|s| s.enabled("mediarecorder")))
    .then(|| rt.stage_recording_status())
    .flatten()
    .map(|status| {
        let label = match status.as_str() {
            "webm" | "mp4" => rw_i18n::addon_msg("mediarecorder/record").to_owned(),
            "waiting" => rw_i18n::addon_msg("mediarecorder/click-flag").to_owned(),
            "stop" => rw_i18n::addon_msg("mediarecorder/stop").to_owned(),
            seconds => rw_i18n::addon_msg_args("mediarecorder/starting-in", &[("secs", seconds)]),
        };
        let end = cursor + direction * (text_width(&ctx, &label) + 2.0 * BAR_ITEM_PAD_X * rem);
        let rect = Rect::from_min_max(
            Pos2::new(cursor.min(end), bar_rect.top()),
            Pos2::new(cursor.max(end), bar_rect.bottom()),
        );
        cursor = end + direction * gap;
        (status, label, rect)
    });
    let items_span = (cursor - start).abs();
    crate::perf::span("first-pass-menu-bar-layout", layout_start);

    // ---- 区切り線 -----------------------------------------------------------
    // `.divider { border-right: 1px dashed $ui-black-transparent; height: 34px }`
    // (scratch-gui components/divider/divider.css:4, components/menu-bar/menu-bar.css:114-116).
    let divider_x = if rtl { cursor - DIVIDER_WIDTH } else { cursor };
    let divider_rect = Rect::from_min_size(
        Pos2::new(
            divider_x,
            bar_rect.top() + (bar_rect.height() - DIVIDER_HEIGHT) * 0.5,
        ),
        Vec2::new(DIVIDER_WIDTH, DIVIDER_HEIGHT),
    );
    for shape in egui::Shape::dashed_line(
        &[divider_rect.center_top(), divider_rect.center_bottom()],
        Stroke::new(DIVIDER_WIDTH, theme.ui_black_transparent),
        DIVIDER_DASH_LEN,
        DIVIDER_DASH_GAP,
    ) {
        ui.painter().add(shape);
    }

    // ---- 固定幅ボタンとプロジェクト名 ---------------------------------------
    let community_label = if player {
        rw_i18n::t("tw.menuBar.seeInside", "See inside")
    } else {
        rw_i18n::t("gui.menuBar.seeProjectPage", "See Project Page")
    };
    let feedback_label = "RustWarp GitHub".to_owned();
    let community_width = BUTTON_PAD_X * rem
        + community_icon
        + BUTTON_ICON_GAP * rem
        + text_width(&ctx, &community_label)
        + BUTTON_PAD_X * rem;
    let feedback_width =
        BUTTON_PAD_X * rem + text_width(&ctx, &feedback_label) + BUTTON_PAD_X * rem;

    // WP-4.4: `AuthorInfo` in Player Mode (scratch-gui components/menu-bar/menu-bar.jsx:943-952).
    let author_name = player
        .then(|| {
            state
                .author_username
                .as_deref()
                .filter(|a| !a.is_empty() && *a != state.username)
        })
        .flatten();
    let author_by_text = author_name.map(|author| {
        rw_i18n::t_args(
            "gui.authorInfo.byUser",
            "by {username}",
            &[("username", author)],
        )
    });

    // LV-06: Reserve width for trailing items (inline alert, save-status)
    // so they never collide with the Feedback button in long locales (ru/de/ja) at 1125..1280px.
    // scratch-gui components/menu-bar/menu-bar.css:10,139-143 & save-status.css:5 (.save-now { padding: 0 0.5rem })
    // & alerts/inline-message.css:11 (.inline-message { padding: 0 0.5rem })
    let mut trailing_width = 0.0_f32;
    // block-count appends a bare `<span>` as the last `.main-menu` flex child (`style.order = 1`),
    // i.e. after the Feedback `.menu-bar-item` and one bar `gap` further along
    // (addons/block-count/blockcount.js:31-35, components/menu-bar/menu-bar.css:5-11).
    // tw-remove-feedback hides only the link (addons/tw-remove-feedback/remove-feedback.css), so its
    // empty `.menu-bar-item` still takes a flex gap (components/menu-bar/menu-bar.jsx).
    let hidden_feedback_gap = if show_feedback { 0.0 } else { gap };
    let block_count_label = Addons::block_count_for(&ctx).map(Addons::block_count_label);
    // `.main-menu` is `flex-grow: 1` with the title field `flex: 1`, so the extra child eats into
    // the growable title slot instead of moving `.community-button`/`.feedback-button`
    // (components/menu-bar/menu-bar.css:38-46,70-85).
    let block_count_width = block_count_label.as_ref().map_or(0.0, |label| {
        text_width(&ctx, label) + gap + hidden_feedback_gap
    });
    if let Some(inline) = state
        .modals
        .alerts
        .iter()
        .rev()
        .find(|a| a.alert_type == AlertType::Inline)
    {
        let label = crate::modals::localized_alert_message(inline);
        let w = text::measure(&ctx, &label, TextStyle::gui(13.0).bold()).x
            + 2.0 * INLINE_MESSAGE_PAD_X
            + if inline.icon == Some(AlertIcon::Spinner) {
                28.0
            } else {
                0.0
            };
        trailing_width += w + gap;
    } else if state.project_changed {
        let save_label = if let Some(name) = &state.fs_handle_name {
            rw_i18n::t_args("tw.menuBar.saveAs", "Save as {file}", &[("file", name)])
        } else {
            rw_i18n::t("gui.menuBar.downloadToComputer", "Save to your computer")
        };
        trailing_width += text_width(&ctx, &save_label) + 2.0 * SAVE_STATUS_PAD_X + gap;
    }

    let available = bar_rect.width()
        - trailing_width
        - block_count_width
        - (items_span + DIVIDER_WIDTH + gap)
        - (gap
            + community_width
            + if show_feedback {
                gap + feedback_width
            } else {
                0.0
            });
    let author_info_width = if let Some(by_line) = author_by_text.as_deref() {
        let title_w = text::measure(
            &ctx,
            &state.project_title,
            TextStyle::gui(AUTHOR_TITLE_FONT_SIZE).bold(),
        )
        .x;
        let by_w = text::measure(&ctx, by_line, TextStyle::gui(AUTHOR_USER_FONT_SIZE).bold()).x;
        let text_w = title_w
            .max(by_w)
            .min(AUTHOR_MAX_TEXT_WIDTH)
            .min((available - AUTHOR_AVATAR_SIZE - AUTHOR_AVATAR_GAP).max(40.0));
        AUTHOR_AVATAR_SIZE + AUTHOR_AVATAR_GAP + text_w
    } else {
        0.0
    };
    let title_width = TITLE_MAX_WIDTH.min(available.max(TITLE_MIN_WIDTH));
    let (title_rect, author_rect, community_x, feedback_x) = if rtl {
        let title_right = divider_rect.left() - gap;
        let title_rect = Rect::from_min_size(
            Pos2::new(title_right - title_width, bar_rect.top()),
            Vec2::new(title_width, bar_rect.height()),
        );
        let author_rect = (author_info_width > 0.0).then(|| {
            Rect::from_min_size(
                Pos2::new(
                    title_right - AUTHOR_MARGIN_RIGHT - author_info_width,
                    bar_rect.top(),
                ),
                Vec2::new(author_info_width, bar_rect.height()),
            )
        });
        let community_right = if let Some(ar) = author_rect {
            ar.left() - AUTHOR_MARGIN_LEFT - gap
        } else if player {
            title_right
        } else {
            title_rect.left() - gap
        };
        let community_x = community_right - community_width;
        let feedback_x = community_x - gap - feedback_width;
        (title_rect, author_rect, community_x, feedback_x)
    } else {
        let title_x = divider_rect.right() + gap;
        let title_rect = Rect::from_min_size(
            Pos2::new(title_x, bar_rect.top()),
            Vec2::new(title_width, bar_rect.height()),
        );
        let author_rect = (author_info_width > 0.0).then(|| {
            Rect::from_min_size(
                Pos2::new(title_x + AUTHOR_MARGIN_LEFT, bar_rect.top()),
                Vec2::new(author_info_width, bar_rect.height()),
            )
        });
        let community_x = if let Some(ar) = author_rect {
            ar.right() + AUTHOR_MARGIN_RIGHT + gap
        } else if player {
            title_rect.left()
        } else {
            title_rect.right() + gap
        };
        let feedback_x = community_x + community_width + gap;
        (title_rect, author_rect, community_x, feedback_x)
    };

    // ---- バー項目の入力と描画 ----------------------------------------------
    let pointer = ctx.input(|input| input.pointer.hover_pos());
    let mut just_opened = false;

    let items_start = crate::perf::start();
    for (kind, rect, label, label_offset, icon, show_caret) in bar_items.iter().flatten() {
        let response = ui.interact(
            *rect,
            ui.scope_id().with(("rw_menu_bar_item", *kind as u8)),
            Sense::click(),
        );
        let open = kind.menu().is_some_and(|menu| ms.open == Some(menu));
        if response.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.hovered() || open {
            ui.painter()
                .rect_filled(*rect, 0.0, theme.ui_black_transparent);
        }

        let item_start = if rtl { rect.right() } else { rect.left() };
        let item_end = if rtl { rect.left() } else { rect.right() };
        let y = rect.center().y;
        let highlighted = response.hovered() || open;
        let label_surface = if highlighted {
            hover_surface(theme, fg, *rect)
        } else {
            Some(bar_run_surface(theme, fg, *rect, bar_rect))
        };
        if let Some(icon) = icon {
            let x = item_start + direction * (BAR_ITEM_PAD_X * rem + BAR_ICON_SIZE * 0.5);
            icon.paint(
                ui,
                centered_bar_child(*rect, x - BAR_ICON_SIZE * 0.5, Vec2::splat(BAR_ICON_SIZE)),
                None,
            );
        }
        if let Some(label) = label {
            paint_run(
                ui.painter(),
                Pos2::new(item_start + direction * label_offset, y),
                text_align,
                label,
                font,
                fg,
                label_surface,
            );
        }
        if *show_caret {
            let x = item_end - direction * (BAR_ITEM_PAD_X * rem + CARET_WIDTH * 0.5);
            Icon::DropdownCaret.paint(
                ui,
                centered_bar_child(
                    *rect,
                    x - CARET_WIDTH * 0.5,
                    Vec2::new(CARET_WIDTH, CARET_HEIGHT),
                ),
                None,
            );
        }

        if response.clicked() {
            match kind.menu() {
                Some(menu) => {
                    if ms.open == Some(menu) {
                        ms.close();
                    } else {
                        ms.open = Some(menu);
                        ms.sub = None;
                        ms.sub_pinned = false;
                        ms.sub_rect = None;
                        ms.last_sub = None;
                    }
                    just_opened = true;
                }
                None => {
                    ms.close();
                    match kind {
                        BarKind::Addons => state.addon_settings = Some(AddonSettingsRequest::All),
                        BarKind::Advanced => state.modals.open(ModalKind::Settings),
                        _ => {}
                    }
                }
            }
        }
    }

    if let Some((status, label, rect)) = recorder {
        let button = ui
            .interact(rect, ui.scope_id().with("stage-recording"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let surface = if button.hovered() {
            ui.painter()
                .rect_filled(rect, 0.0, theme.ui_black_transparent);
            hover_surface(theme, fg, rect)
        } else {
            Some(bar_run_surface(theme, fg, rect, bar_rect))
        };
        paint_run(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            &label,
            font,
            fg,
            surface,
        );
        let button = if status == "waiting" {
            button.on_hover_text(rw_i18n::addon_msg("mediarecorder/click-flag-description"))
        } else {
            button
        };
        if button.clicked() {
            ms.close();
            if matches!(status.as_str(), "webm" | "mp4") {
                crate::modals::stage_recording::open(&ctx, &status);
            } else {
                raw(rt, "stageRecording.stop", "[]");
            }
        }
    }
    crate::perf::span("first-pass-menu-bar-items", items_start);

    if !player {
        draw_title(ui, title_rect, bar_rect, state, rt, theme, pointer);
    } else if let (Some(ar), Some(author), Some(by_line)) =
        (author_rect, author_name, author_by_text.as_deref())
    {
        draw_author_info(ui, ar, state, author, by_line, rtl, theme);
    }
    let right_start = crate::perf::start();
    let community_rect = centered_bar_child(
        bar_rect,
        community_x,
        Vec2::new(community_width, metrics::MENU_BAR_BUTTON_SIZE * rem),
    );
    let community_surface =
        bar_run_surface(theme, theme.menu_bar_foreground, community_rect, bar_rect);
    draw_community(
        ui,
        community_rect,
        &community_label,
        player,
        rtl,
        theme,
        state,
        rt,
        &mut ms,
        community_surface,
    );
    if show_feedback {
        draw_feedback(
            ui,
            centered_bar_child(
                bar_rect,
                feedback_x,
                Vec2::new(feedback_width, FEEDBACK_BUTTON_HEIGHT),
            ),
            &feedback_label,
            theme,
        );
    }
    // `.account-info-group` is the second flex child of `.menu-bar`, after `.main-menu`
    // (`components/menu-bar/menu-bar.css:3-11,1037-1041`). `.menu-bar` is
    // `justify-content: space-between`, so the group is pushed to the trailing edge *only while
    // there is free space*; once the main menu's min-content exceeds the viewport the row simply
    // overflows to the right (`overflow` is visible) and the group sits right after the main
    // menu, off screen — it never paints back over the icon menus. Pinning it to
    // `bar_rect.right()` regardless is what put "Save to your computer" on top of the
    // addons/advanced icons, the divider and the outlined button at very high browser zoom.
    let mut right_inset = 0.0_f32;
    // The main menu's trailing edge in visual painting order. `.menu-bar` is
    // `display:flex; gap: 0.5rem` (menu-bar.css:3-11), so the next flex item
    // (`.account-info-group`) starts one bar `gap` past this edge; when the row overflows that
    // edge runs past the viewport and the group follows it off screen.
    let main_menu_edge = if rtl {
        // RTL: the trailing edge is the leftmost content x (rects are built with `min_size`).
        let base_left = if show_feedback {
            feedback_x
        } else {
            community_x
        };
        let mut left = base_left;
        // block-count's span hangs one `.main-menu` gap plus the hidden-feedback gap to the left
        // (addons/block-count/blockcount.js:31-35).
        if let Some(label) = &block_count_label {
            left -= gap + hidden_feedback_gap + text_width(&ctx, label);
        }
        left
    } else {
        let base_right = if show_feedback {
            feedback_x + feedback_width
        } else {
            community_x + community_width
        };
        let mut right = base_right;
        if let Some(label) = &block_count_label {
            right += gap + hidden_feedback_gap + text_width(&ctx, label);
        }
        right
    };
    // block-count appends a bare `<span>` to `.menu-bar_main-menu` with `style.order = 1`, so it is
    // the last flex child of the main menu, one `.main-menu` gap after the Feedback item.
    // It inherits `font-size: $menu-bar-standard-font-size` (0.75rem) /
    // `font-weight: bold` from `.menu-bar`
    // (addons/block-count/blockcount.js:23-35, components/menu-bar/menu-bar.css:28-43).
    // `.main-menu` is `flex-grow: 1`, so the span never shifts `.account-info-group`.
    if let Some(label) = &block_count_label {
        // `feedback_x`/`community_x` are left edges in both directions (rects are built with
        // `min_size`), so the span hangs off the opposite side per direction.
        let (anchor_left, anchor_width) = if show_feedback {
            (feedback_x, feedback_width)
        } else {
            (community_x, community_width)
        };
        let width = text_width(&ctx, label);
        let anchor_x = if rtl {
            anchor_left - gap - hidden_feedback_gap
        } else {
            anchor_left + anchor_width + gap + hidden_feedback_gap
        };
        let left = if rtl { anchor_x - width } else { anchor_x };
        let count_rect = Rect::from_min_size(
            Pos2::new(left, bar_rect.top()),
            Vec2::new(width, bar_rect.height()),
        );
        paint_run(
            ui.painter(),
            Pos2::new(anchor_x, bar_rect.center().y),
            text_align,
            label,
            font,
            fg,
            Some(bar_run_surface(theme, fg, count_rect, bar_rect)),
        );
    }

    // インラインアラート（`components/alerts/inline-message.jsx`）または未保存ステータス（`tw-save-status.jsx`）
    if let Some(inline) = state
        .modals
        .alerts
        .iter()
        .rev()
        .find(|a| a.alert_type == AlertType::Inline)
    {
        let label = crate::modals::localized_alert_message(inline);
        // `.inline-message { font-size: .8125rem }` (scratch-gui components/alerts/inline-message.css:10)
        // inherits `font-weight: bold` from `.menu-bar` (components/menu-bar/menu-bar.css:28-30).
        let style = TextStyle::gui(13.0).bold();
        let color = match inline.level {
            AlertLevel::Success => theme.ui_white_dim,
            AlertLevel::Info => theme.menu_bar_foreground,
            AlertLevel::Warn => theme.error_light,
        };
        let has_spinner = inline.icon == Some(AlertIcon::Spinner);
        // scratch-gui components/alerts/inline-message.css:11 (padding: 0 0.5rem = 8px)
        let pad = INLINE_MESSAGE_PAD_X;
        // The whole inline message is one `.account-info-group` child; size it to clamp on either
        // side (`.menu-bar { gap }` after the main menu, menu-bar.css:3-11).
        let inline_w =
            text::measure(&ctx, &label, style).x + 2.0 * pad + if has_spinner { 28.0 } else { 0.0 };
        if rtl {
            // Normal: text starts `pad` in from the left edge. Overflow: the group follows the
            // main menu one bar gap to its left instead of sliding back over the icon menus.
            let normal_left = bar_rect.left() + right_inset + pad;
            let overflow_left = main_menu_edge - gap - inline_w + pad;
            let text_left = normal_left.min(overflow_left);
            paint_run(
                ui.painter(),
                Pos2::new(text_left, bar_rect.center().y),
                Align2::LEFT_CENTER,
                &label,
                style,
                color,
                Some(bar_run_surface(theme, color, bar_rect, bar_rect)),
            );
            if has_spinner {
                let x = text_left + text::measure(&ctx, &label, style).x + 15.0;
                crate::modals::paint_spinner(
                    ui.painter(),
                    Pos2::new(x, bar_rect.center().y),
                    14.0,
                    WHITE_25,
                    Color32::WHITE,
                );
            }
        } else {
            // Normal: text ends `pad` in from the right edge. Overflow: the group follows the
            // main menu one bar gap to its right instead of sliding back over the icon menus.
            let normal_right = bar_rect.right() - right_inset - pad;
            let overflow_right = main_menu_edge + gap + inline_w - pad;
            let text_right = normal_right.max(overflow_right);
            paint_run(
                ui.painter(),
                Pos2::new(text_right, bar_rect.center().y),
                Align2::RIGHT_CENTER,
                &label,
                style,
                color,
                Some(bar_run_surface(theme, color, bar_rect, bar_rect)),
            );
            if has_spinner {
                let x = text_right - text::measure(&ctx, &label, style).x - 15.0;
                crate::modals::paint_spinner(
                    ui.painter(),
                    Pos2::new(x, bar_rect.center().y),
                    14.0,
                    WHITE_25,
                    Color32::WHITE,
                );
            }
        }
    } else if state.project_changed {
        let save_label = if let Some(name) = &state.fs_handle_name {
            rw_i18n::t_args("tw.menuBar.saveAs", "Save as {file}", &[("file", name)])
        } else {
            rw_i18n::t("gui.menuBar.downloadToComputer", "Save to your computer")
        };
        // scratch-gui components/menu-bar/save-status.css:5 (padding: 0 0.5rem = 8px each side)
        let save_w = text_width(&ctx, &save_label) + 2.0 * SAVE_STATUS_PAD_X;
        // `.menu-bar { justify-content: space-between; gap: 0.5rem }` (menu-bar.css:3-11): the group
        // is flush with the trailing edge while there is room, and follows the main menu one bar gap
        // past its trailing edge when the row overflows. Clamp on either side so it never slides
        // back over the icon menus.
        let save_rect = if rtl {
            let normal_left = bar_rect.left() + right_inset;
            let overflow_left = main_menu_edge - gap - save_w;
            let left = normal_left.min(overflow_left);
            Rect::from_min_size(
                Pos2::new(left, bar_rect.top()),
                Vec2::new(save_w, bar_rect.height()),
            )
        } else {
            let normal_right = bar_rect.right() - right_inset;
            let overflow_right = main_menu_edge + gap + save_w;
            let right = normal_right.max(overflow_right);
            Rect::from_min_size(
                Pos2::new(right - save_w, bar_rect.top()),
                Vec2::new(save_w, bar_rect.height()),
            )
        };
        let save_resp = ui.interact(
            save_rect,
            ui.scope_id().with("rw_menu_bar_save_status"),
            Sense::click(),
        );
        if save_resp.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            ui.painter()
                .rect_filled(save_rect, 0.0, theme.ui_black_transparent);
        }
        // `.save-now:hover { background-color: $ui-black-transparent }` (save-status.css:9-11).
        let save_surface = if save_resp.hovered() {
            hover_surface(theme, fg, save_rect)
        } else {
            Some(bar_run_surface(theme, fg, save_rect, bar_rect))
        };
        paint_run(
            ui.painter(),
            save_rect.center(),
            Align2::CENTER_CENTER,
            &save_label,
            font,
            fg,
            save_surface,
        );
        if save_resp.clicked() {
            ms.close();
            state.modals.show_standard_alert("saving");
            raw(rt, "tw.smartSave", "[]");
        }
    }
    crate::perf::span("first-pass-menu-bar-right", right_start);

    // ---- ドロップダウン ------------------------------------------------------
    if let Some(top) = ms.open {
        let (entries, style, max_height) = match top {
            TopMenu::Settings => (settings_entries(&ms), MenuStyle::Settings, None),
            TopMenu::File => (file_entries(state), MenuStyle::Plain, None),
            TopMenu::Edit => (edit_entries(state, &ms, player), MenuStyle::Plain, None),
            TopMenu::Compiler => (compiler_entries(state), MenuStyle::Plain, None),
        };
        let anchor = bar_items
            .iter()
            .flatten()
            .find(|(kind, ..)| kind.menu() == Some(top))
            .map(|(_, rect, ..)| *rect)
            .unwrap_or(bar_rect);
        let pos = Pos2::new(
            if rtl { anchor.right() } else { anchor.left() },
            bar_rect.bottom(),
        );
        let layout = dropdown::layout_aligned(&ctx, pos, &entries, style, max_height, rtl);

        // サブメニューはホバーでも開く（menu.css の :hover ルール）。
        if style == MenuStyle::Settings {
            let hovered_parent = pointer
                .and_then(|p| layout.item_rects.iter().position(|rect| rect.contains(p)))
                .filter(|&index| entries[index].submenu.is_some());
            if ms.sub_pinned {
                // クリックで開いたサブメニューはマウスが離れても閉じない。
            } else if let Some(index) = hovered_parent {
                ms.sub = entries[index].sub_id;
            } else if !ms
                .sub_rect
                .is_some_and(|rect| pointer.is_some_and(|p| rect.contains(p)))
            {
                ms.sub = None;
            }
        } else {
            ms.sub = None;
        }

        let sub_index = submenu_index(&entries, ms.sub);
        let mut main_scroll = 0.0;
        let outcome = dropdown::show(
            &ctx,
            egui::Id::unique(("rw_menu_bar_menu", top as u8)),
            &layout,
            &entries,
            style,
            theme,
            &mut main_scroll,
            sub_index,
            false,
        );

        let clicked = ctx.input(|input| input.pointer.any_click());
        let click_pos = ctx.input(|input| input.pointer.interact_pos());

        if let Some(index) = outcome.clicked_sub {
            ms.sub = entries[index].sub_id;
            ms.sub_pinned = true;
        } else if let Some(index) = outcome.clicked_item {
            if let Some(action) = entries[index].action {
                run_action(action, &ctx, &mut ms, state, rt);
            }
            ms.close();
        }

        // サブメニューを描く（ホバーで開いた場合も同じフレームで出す）。
        let sub_index = submenu_index(&entries, ms.sub);
        if let Some(index) = sub_index {
            let sub_entries = entries[index].submenu.as_deref().unwrap_or(&[]);
            let sub_style = match entries[index].sub_id {
                Some(SubMenuId::Language) => MenuStyle::Language,
                _ => MenuStyle::Themed,
            };
            let sub_max_height =
                (sub_style == MenuStyle::Language).then(|| ctx.content_rect().height() - 5.0 * REM);
            let sub_pos = if rtl {
                Pos2::new(
                    layout.rect.left() + 1.0,
                    layout.item_rects[index].top() - 1.0,
                )
            } else {
                Pos2::new(
                    layout.rect.right() - 1.0,
                    layout.item_rects[index].top() - 1.0,
                )
            };
            let sub_layout = dropdown::layout_aligned(
                &ctx,
                sub_pos,
                sub_entries,
                sub_style,
                sub_max_height,
                rtl,
            );

            if ms.sub != ms.last_sub {
                ms.last_sub = ms.sub;
                ms.language_scroll = 0.0;
                if sub_style == MenuStyle::Language
                    && let Some(max) = sub_max_height
                {
                    ms.language_scroll = language_scroll(sub_entries, max);
                }
            }
            let mut sub_scroll = ms.language_scroll;
            let sub_outcome = dropdown::show(
                &ctx,
                egui::Id::unique(("rw_menu_bar_submenu", ms.open.map(|m| m as u8))),
                &sub_layout,
                sub_entries,
                sub_style,
                theme,
                &mut sub_scroll,
                None,
                true,
            );
            ms.language_scroll = sub_scroll;
            ms.sub_rect = Some(sub_layout.rect);

            if let Some(index) = sub_outcome.clicked_item {
                if let Some(action) = sub_entries[index].action {
                    run_action(action, &ctx, &mut ms, state, rt);
                }
                ms.close();
            }
        } else {
            ms.sub_rect = None;
        }

        // メニューの外側をクリックしたら閉じる。
        let inside_popup = click_pos.is_some_and(|p| {
            layout.rect.contains(p) || ms.sub_rect.is_some_and(|rect| rect.contains(p))
        });
        if clicked && !just_opened && !inside_popup {
            ms.close();
        }
        if ms.open.is_some() {
            rw_theme::register_foreground_popup(&ctx, layout.rect);
            if let Some(sub_rect) = ms.sub_rect {
                rw_theme::register_foreground_popup(&ctx, sub_rect);
            }
        }
    }

    let changed = (preferences != ms.preferences).then_some(ms.preferences);
    ctx.data_mut(|data| data.insert_temp(state_id(), ms));
    changed
}

/// クリック位置からサブメニューを引く。
fn submenu_index(entries: &[Entry], sub: Option<SubMenuId>) -> Option<usize> {
    let sub = sub?;
    entries.iter().position(|entry| entry.sub_id == Some(sub))
}

/// 言語一覧を開いたときに選択中の言語が中央に来るスクロール位置（JS の
/// `scrollSelectedIntoView()` と同じ計算）。
///
/// `components/menu-bar/language-menu.jsx:54-58` は `scrollContainer.offsetHeight`、
/// つまり `ul` のボーダー込みの高さで割る。`max_height` は `.language-submenu > ul` の
/// `max-height`（menu.css:60-63）＝ content-box の高さなので、1px ボーダー 2 本を足す。
/// 1px 足りないと選択行以降が 1px 上にずれる（`tools/pixeldiff/reference/
/// menu-settings-language/layout.json` の English は y=353）。
fn language_scroll(entries: &[Entry], max_content_height: f32) -> f32 {
    let visible_height = max_content_height + dropdown::BORDER * 2.0;
    let selected = entries.iter().position(|entry| entry.checked).unwrap_or(0);
    let item_height = 34.0;
    let content = entries.len() as f32 * item_height;
    let selected_pos = selected as f32 * item_height;
    (selected_pos - (visible_height - item_height) / 2.0)
        .clamp(0.0, (content - visible_height).max(0.0))
}

fn settings_entries(menu: &MenuBarState) -> Vec<Entry> {
    #[allow(unused_mut)]
    let mut entries = settings::entries(menu);
    // `components/menu-bar/settings-menu.jsx:70` の `TWDesktopSettings` はホストが
    // `onClickDesktopSettings` を渡したときだけ出る（デスクトップアプリ専用）。Web ビルドの
    // リファレンスでは Settings メニューは 4 行だけ（`tools/pixeldiff/reference/
    // menu-settings/layout.json`: ul `[0,48,188,138]`、行は 49/83/117/151）。ここに About を
    // 足すとメニューが 42px 伸びて 5 行目の About が丸ごと差分になるので、ネイティブだけで出す。
    #[cfg(not(target_arch = "wasm32"))]
    entries
        .push(Entry::action(rw_i18n::t("gui.menuBar.about", "About"), Action::OpenAbout).section());
    entries
}

fn compiler_entries(state: &AppState) -> Vec<Entry> {
    let mut entries = vec![
        Entry::item(rw_i18n::t(
            "tw.menuBar.reportError1",
            "Some scripts encountered errors.",
        )),
        Entry::action(
            rw_i18n::t(
                "tw.menuBar.reportError2",
                "This is a bug. Please report it.",
            ),
            Action::OpenFeedback,
        ),
    ];
    if state.compile_errors.is_empty() {
        entries.push(Entry::item("Sprite1: Example compiler error").section());
    } else {
        for (idx, err) in state.compile_errors.iter().enumerate() {
            let label = if err.sprite.is_empty() {
                err.error.clone()
            } else {
                format!("{}: {}", err.sprite, err.error)
            };
            let entry = Entry::item(label);
            entries.push(if idx == 0 { entry.section() } else { entry });
        }
    }
    entries
}

fn file_entries(state: &AppState) -> Vec<Entry> {
    let mut entries = vec![
        Entry::action(rw_i18n::t("gui.menuBar.new", "New"), Action::NewProject),
        Entry::action(
            rw_i18n::t(
                "gui.sharedMessages.loadFromComputerTitle",
                "Load from your computer",
            ),
            Action::LoadFromComputer,
        )
        .section(),
    ];
    // scratch-gui components/menu-bar/menu-bar.jsx:638-692 と containers/sb3-downloader.jsx:203-215:
    // File System Access が使えるときは "Save as..." が常に出て、
    // "Save to {file}" はハンドルがあるときだけ、"Save to separate file..." は常に出る。
    // 使えないときは downloadProject の "Save to your computer" だけ（smartSave = downloadProject）。
    if state.fs_access_available {
        if let Some(name) = &state.fs_handle_name {
            entries.push(Entry::action(
                rw_i18n::t_args("tw.saveTo", "Save to {file}", &[("file", name)]),
                Action::SaveToHandle,
            ));
        }
        entries.push(Entry::action(
            rw_i18n::t("tw.saveAs", "Save as..."),
            Action::SaveAsNew,
        ));
        entries.push(Entry::action(
            rw_i18n::t("tw.oldDownload", "Save to separate file..."),
            Action::SaveProject,
        ));
    } else {
        // menu-bar.jsx:670-688 はどちらの分岐でも downloadProject を呼ぶ。
        entries.push(Entry::action(
            rw_i18n::t("gui.menuBar.downloadToComputer", "Save to your computer"),
            Action::SaveProject,
        ));
    }
    entries.push(
        Entry::action(
            rw_i18n::t("tw.menuBar.package", "Package project"),
            Action::PackageProject,
        )
        .section(),
    );
    entries.push(
        Entry::action(
            rw_i18n::t("tw.menuBar.restorePoints", "Restore points"),
            Action::RestorePoints,
        )
        .section(),
    );
    entries
}

fn edit_entries(state: &AppState, menu: &MenuBarState, player: bool) -> Vec<Entry> {
    let turbo_label = if state.turbo {
        rw_i18n::t("gui.menuBar.turboModeOff", "Turn off Turbo Mode")
    } else {
        rw_i18n::t("gui.menuBar.turboModeOn", "Turn on Turbo Mode")
    };
    let fps_label = if menu.fps == 60 {
        rw_i18n::t("tw.menuBar.60off", "Turn off 60 FPS Mode")
    } else {
        rw_i18n::t("tw.menuBar.60on", "Turn on 60 FPS Mode")
    };
    let mut entries = Vec::with_capacity(6);
    // WP-4.3: Hide Restore item in Player Mode (scratch-gui components/menu-bar/menu-bar.jsx:749).
    if !player && !state.player_only {
        let restore_label = match state.deleted_asset_kind.as_deref() {
            Some("sprite") => rw_i18n::t("gui.menuBar.restoreSprite", "Restore Sprite"),
            Some("costume") => rw_i18n::t("gui.menuBar.restoreCostume", "Restore Costume"),
            Some("sound") => rw_i18n::t("gui.menuBar.restoreSound", "Restore Sound"),
            _ => rw_i18n::t("gui.menuBar.restore", "Restore"),
        };
        let restore = Entry::action(restore_label, Action::RestoreDeleted);
        let restore = if state.deleted_asset_kind.is_none() {
            restore.disabled()
        } else {
            restore
        };
        entries.push(restore);
    }
    // TurboWarp では MenuSection の最初の子がコンポーネントなので、
    // ここには区切り線が入らない（上流の挙動をそのまま再現する）。
    entries.push(Entry::action(turbo_label, Action::ToggleTurbo));
    entries.push(Entry::action(fps_label, Action::ToggleFramerate));
    entries.push(Entry::action(
        rw_i18n::t("tw.menuBar.changeUsername", "Change Username"),
        Action::ChangeUsername,
    ));
    // Use the capability checked by scratch-gui components/menu-bar/menu-bar.jsx:803-808.
    // The tw-disable-cloud-variables addon clears this flag in RustWarp.
    // 能力が無いときもリファレンスは行を残して無効表示にする
    // （menu-bar.jsx:814-841 の `styles.disabled` と "Cloud Variables are not Available"）。
    entries.push(if state.can_use_cloud_variables {
        Entry::action(
            if state.cloud_variables_enabled {
                rw_i18n::t("tw.menuBar.cloudOff", "Disable Cloud Variables")
            } else {
                rw_i18n::t("tw.menuBar.cloudOn", "Enable Cloud Variables")
            },
            Action::ToggleCloudVariables,
        )
    } else {
        Entry::item(rw_i18n::t(
            "tw.menuBar.cloudUnavailable",
            "Cloud Variables are not Available",
        ))
        .disabled()
    });
    entries.push(
        Entry::action(
            rw_i18n::t("tw.menuBar.moreSettings", "Advanced Settings"),
            Action::OpenAdvancedSettings,
        )
        .section(),
    );
    entries
}

fn execute_file_action(action: PendingFileAction, rt: &mut dyn Runtime) {
    match action {
        PendingFileAction::NewProject => raw(rt, "tw.newProject", "[]"),
        PendingFileAction::LoadFromComputer => file_load::pick_and_load(rt),
    }
}

fn trigger_file_action(
    action: PendingFileAction,
    ms: &mut MenuBarState,
    state: &mut AppState,
    rt: &mut dyn Runtime,
) {
    if state.project_changed {
        let title = match action {
            PendingFileAction::NewProject => rw_i18n::t("gui.menuBar.new", "New"),
            PendingFileAction::LoadFromComputer => rw_i18n::t(
                "gui.sharedMessages.loadFromComputerTitle",
                "Load from your computer",
            ),
        };
        let id = state.modals.request_confirm(ConfirmRequest {
            id: 0,
            title,
            message: rw_i18n::t(
                "gui.sharedMessages.replaceProjectWarning",
                "Replace contents of the current project?",
            ),
            confirm_label: rw_i18n::t("gui.prompt.ok", "OK"),
            danger: false,
        });
        ms.pending_file_confirm = Some((id, action));
    } else {
        execute_file_action(action, rt);
    }
}

fn run_action(
    action: Action,
    ctx: &egui::Context,
    ms: &mut MenuBarState,
    state: &mut AppState,
    rt: &mut dyn Runtime,
) {
    match action {
        Action::NewProject => {
            trigger_file_action(PendingFileAction::NewProject, ms, state, rt);
        }
        Action::LoadFromComputer => {
            trigger_file_action(PendingFileAction::LoadFromComputer, ms, state, rt);
        }
        Action::SaveToHandle => {
            state.modals.show_standard_alert("saving");
            raw(rt, "tw.saveToHandle", "[]");
        }
        Action::SaveAsNew => {
            state.modals.show_standard_alert("saving");
            // The web picker opens immediately in the user gesture. Pass the editor title
            // directly so the picker can't race the queued tw.setProjectTitle update.
            #[cfg(target_arch = "wasm32")]
            {
                let default_title = rw_i18n::t("tw.gui.defaultProjectTitle", "Project");
                let title = if state.project_title.is_empty() {
                    default_title.as_str()
                } else {
                    state.project_title.as_str()
                };
                raw(rt, "tw.saveAsNew", &serde_json::json!([title]).to_string());
            }
            #[cfg(not(target_arch = "wasm32"))]
            raw(rt, "tw.saveAsNew", "[]");
        }
        Action::SaveProject => {
            state.modals.show_standard_alert("saving");
            rt.send(Command::SaveProject);
        }
        Action::PackageProject => raw(rt, "tw.openPackager", "[]"),
        Action::RestorePoints => {
            state.modals.restore_points.loading = true;
            state.modals.restore_points.error = None;
            state.modals.open(ModalKind::RestorePoints);
            raw(rt, "restorePoints.list", "[]");
        }
        Action::RestoreDeleted => raw(rt, "tw.restoreDeleted", "[]"),
        Action::ToggleTurbo => {
            let enabled = !state.turbo;
            rt.send(Command::SetTurboMode { enabled });
        }
        Action::ToggleFramerate => {
            let fps = if ms.fps == 60 { 30 } else { 60 };
            ms.fps = fps;
            rt.send(Command::SetFramerate { fps });
        }
        Action::ChangeUsername => {
            state.modals.show_username(&state.username, false);
        }
        Action::ToggleCloudVariables => raw(rt, "tw.toggleCloudVariables", "[]"),
        Action::OpenAdvancedSettings => state.modals.open(ModalKind::Settings),
        Action::OpenAbout => state.modals.open(ModalKind::About),
        Action::OpenAddonSettings(addon) => {
            state.addon_settings = Some(AddonSettingsRequest::Addon(addon.to_owned()));
        }
        Action::OpenFeedback => {
            ctx.open_url(egui::OpenUrl::new_tab(FEEDBACK_URL));
        }
        Action::SetLanguage(code) => {
            ms.locale = code;
            rw_i18n::set_locale_code(code);
            let messages: serde_json::Map<String, serde_json::Value> =
                rw_i18n::extension_messages()
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), serde_json::Value::String(v.to_owned())))
                    .collect();
            let args = serde_json::json!([code, messages]).to_string();
            raw(rt, "tw.setLocale", &args);
            if state.is_default_title {
                state.project_title = rw_i18n::t("tw.gui.defaultProjectTitle", "Project");
            }
        }
        Action::SetGuiTheme(mode) => ms.preferences.mode = mode,
        Action::SetBlocksTheme(blocks) => ms.preferences.blocks = blocks,
        Action::SetAccent(accent) => ms.preferences.accent = accent,
    }
}

pub(crate) fn raw(rt: &mut dyn Runtime, method: &str, args_json: &str) {
    rt.send(Command::Raw {
        method: method.to_owned(),
        args_json: args_json.to_owned(),
    });
}

fn truncate_utf16(s: &mut String, max_units: usize) {
    let mut units = 0;
    let mut cutoff = s.len();
    for (idx, ch) in s.char_indices() {
        let w = ch.len_utf16();
        if units + w > max_units {
            cutoff = idx;
            break;
        }
        units += w;
    }
    if cutoff < s.len() {
        s.truncate(cutoff);
    }
}

fn draw_title(
    ui: &mut egui::Ui,
    item_rect: Rect,
    bar: Rect,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    theme: &Theme,
    pointer: Option<Pos2>,
) {
    let id = egui::Id::unique(TITLE_ID);
    let (focused, had_focus) =
        ui.memory(|memory| (memory.has_focus(id), memory.had_focus_last_frame(id)));
    // The host can send fresh default project metadata after the locale loads.
    // Resolve it in the active locale (scratch-gui lib/titled-hoc.jsx:50-61).
    // Keep the draft intact through the frame that commits a blur.
    if state.is_default_title && !focused && !had_focus {
        let title = rw_i18n::t("tw.gui.defaultProjectTitle", "Project");
        if state.project_title != title {
            state.project_title = title;
        }
    }
    // scratch-gui components/menu-bar/project-title-input.css:11-27
    // `.title-field { border: 1px dashed $ui-black-transparent; border-radius: 4px;
    //   background-color: $project-title-inactive; background-clip: padding-box;
    //   height: auto; padding: .5rem; font-weight: bold; font-size: .8rem; }`
    // Full width of `.menu-bar-item.growable` (`192px` at 1280px, `menu-bar.css:78,83`).
    // A single-line <input> derives its height from the primary font's line box.
    // Fallback glyphs in its value affect the ink, not the control's height.
    // scratch-gui components/menu-bar/project-title-input.jsx:28-35, project-title-input.css:19-26.
    let compact = rw_addons::Addons::settings_for(ui.ctx())
        .is_some_and(|settings| settings.enabled("editor-compact"));
    // scratch-gui addons/editor-compact/userstyle.css:71-75 (0.75rem).
    let font_size = if compact { 12.0 } else { TITLE_FONT_SIZE };
    let input_h = if compact {
        // scratch-gui addons/editor-compact/userstyle.css:71-75 (1.5rem).
        24.0
    } else {
        let text_h = text::measure(ui.ctx(), "Mg", TextStyle::gui(font_size).bold())
            .y
            .round()
            .max(14.0);
        // 1px top/bottom border + 8px top/bottom padding + line-height.
        (text_h + 18.0).clamp(32.0, item_rect.height() - 4.0)
    };
    let input_rect = Rect::from_min_size(
        Pos2::new(
            item_rect.left(),
            item_rect.top() + (item_rect.height() - input_h) * 0.5,
        ),
        Vec2::new(item_rect.width().max(16.0), input_h),
    );
    let hovered = pointer.is_some_and(|p| input_rect.contains(p));

    // In browser <input>, pressing Escape does not blur or commit the title.
    if focused {
        ui.ctx().input_mut(|input| {
            input.events.retain(|ev| {
                !matches!(
                    ev,
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        ..
                    }
                )
            });
        });
    }

    let background = if focused {
        // scratch-gui components/menu-bar/project-title-input.css:47 (`background-color: $ui-white`)
        theme.ui_white
    } else if hovered {
        theme.project_title_hover
    } else {
        theme.project_title_inactive
    };
    if focused {
        // scratch-gui components/menu-bar/project-title-input.css:45-46 (`box-shadow: 0 0 0 4px $ui-white-transparent-default`)
        ui.painter()
            .rect_filled(input_rect.expand(4.0), 8.0, WHITE_25);
    }
    // `background-clip: padding-box` (`project-title-input.css:17`): clip fill inside the 1px border
    // so the 1px dashed `$ui-black-transparent` border composites over `$menu-bar-background`.
    let padding_box = input_rect.shrink(1.0);
    ui.painter().rect_filled(padding_box, 3.0, background);
    if focused {
        ui.painter().rect_stroke(
            input_rect,
            4.0,
            Stroke::new(1.0, Color32::TRANSPARENT),
            StrokeKind::Inside,
        );
    } else {
        let border_box = input_rect.round_to_pixels(ui.painter().pixels_per_point());
        dashed_rounded_rect(ui.painter(), border_box, 4.0, theme.ui_black_transparent);
    }

    // 1px border + 8px (`0.5rem`) horizontal padding (`project-title-input.css:12,20`).
    // Compact uses 4px padding plus the 1px border (editor-compact/userstyle.css:71-75).
    let padding = if compact {
        Vec2::splat(5.0)
    } else {
        Vec2::new(9.0, 6.0)
    };
    let content = input_rect.shrink2(padding);
    let text_color = if focused {
        theme.text_primary
    } else {
        theme.menu_bar_foreground
    };

    // CSS の input は padding 8px を含む 33px 全体がクリック領域。
    //
    // A focused field is a real `egui::TextEdit` (caret, selection, IME, drag).
    // An unfocused one is not: its galley is never visible, because an unfocused
    // single-line input zeroes its own mesh and the opaque tile below paints the
    // run. Building the editor anyway forces egui's lazy font parsing and
    // font-atlas build on the first frame, which is ~95 ms of first-call Wasm work
    // on a cold browser profile (`first-pass-menu-bar`, docs/perf.md §9). Hit-test
    // the field with its own id instead; a click requests focus and the next frame
    // builds the editor, exactly as the reference `<input>` behaves.
    let pending_select_key = id.with("pending_select_all");
    let focus_orig_key = id.with("focus_orig");
    let hit_id = if focused {
        ui.scope_id().with("rw_menu_bar_title_background")
    } else {
        id
    };
    let hit = ui.interact(input_rect, hit_id, Sense::click());
    if hit.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }
    if hit.clicked() {
        ui.memory_mut(|memory| memory.request_focus(id));
        ui.ctx()
            .data_mut(|d| d.insert_temp(pending_select_key, true));
    }
    let rtl = rw_i18n::is_rtl();
    let title_style = TextStyle::gui(font_size).bold();
    let response = if focused {
        ui.add(
            TextInput::unframed(&mut state.project_title, content, title_style, text_color)
                .id(id)
                .right_aligned(rtl)
                .char_limit(100)
                // `project-title-input.css:45-46` (`:focus { background-color: $ui-white }`): the
                // focused field is opaque, so Chromium keeps LCD coverage for the value.
                .background(theme.ui_white),
        )
    } else {
        hit
    };
    truncate_utf16(&mut state.project_title, 100);

    // The reference `<input>` is DOM text on the opaque title-field fill, so Chromium
    // rasterizes it with LCD subpixel antialiasing (`project-title-input.css:21-33`).
    // Repaint the same run through the opaque tile used for the rest of the menu bar; the
    // widget's grayscale run sits underneath and is fully covered by the tile.
    // Focused fields keep the widget's own run so the caret and selection stay visible.
    if !focused && !response.has_focus() && !state.project_title.is_empty() {
        let layout = text::layout(
            ui.ctx(),
            &state.project_title,
            title_style,
            text::Overflow::Ellipsis(content.width()),
        );
        let position = Pos2::new(
            if rtl {
                content.right() - layout.size.x
            } else {
                content.left()
            },
            content.center().y - layout.size.y * 0.5,
        );
        // `background-clip: padding-box` composites the fill (which may be the translucent
        // `$project-title-inactive`) over `$menu-bar-background` before the glyphs land.
        let ink = ui.painter().with_clip_rect(padding_box);
        let field_background = background;
        let flat_background = label_text::over(theme.menu_bar_background, field_background);
        let surface = label_text::Surface::new(text_color, flat_background, padding_box)
            .with_bar_gradient(theme, bar)
            .with_veil(field_background);
        let painted =
            label_text::paint_opaque_at(ui.painter(), position, &layout, title_style, surface)
                .is_some();
        if !painted {
            // Native builds have no opaque LCD tile; the unfocused `TextEdit` used to paint
            // this run itself, so paint it here.
            layout.paint(&ink, position, text_color);
        }
    }

    // WP-9.2: Select all on focus (scratch-gui components/menu-bar/project-title-input.jsx:23-25)
    // and track original title so unchanged blur does not mark project dirty or re-send.
    let pending_select = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(pending_select_key))
        .unwrap_or(false);
    if response.gained_focus() || (response.has_focus() && pending_select) {
        if response.gained_focus() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(focus_orig_key, state.project_title.clone()));
        }
        ui.ctx()
            .data_mut(|d| d.insert_temp(pending_select_key, false));
        if let Some(mut edit_state) = egui::TextEdit::load_state(ui.ctx(), id) {
            let len = state.project_title.chars().count();
            edit_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(len),
                )));
            egui::TextEdit::store_state(ui.ctx(), id, edit_state);
        }
        ui.ctx().request_repaint();
    }

    if state.project_title.is_empty() && !focused {
        // project-title-input.css:29-35 sets an italic placeholder with 0.8 opacity.
        // The input inherits its starting edge from the document direction.
        let (x, align) = if rtl {
            (content.right(), Align2::RIGHT_CENTER)
        } else {
            (content.left(), Align2::LEFT_CENTER)
        };
        let mut placeholder_style = TextStyle::gui(font_size);
        placeholder_style.italic = true;
        text::paint_aligned(
            &ui.painter().with_clip_rect(content),
            Pos2::new(x, content.center().y),
            align,
            rw_i18n::t("gui.gui.projectTitlePlaceholder", "Project title here"),
            placeholder_style,
            theme.menu_bar_foreground.gamma_multiply(0.8),
        );
    }

    if response.lost_focus() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(pending_select_key, false));
        let focus_orig = ui.ctx().data(|d| d.get_temp::<String>(focus_orig_key));
        let changed = focus_orig
            .as_deref()
            .is_none_or(|orig| orig != state.project_title.as_str());
        if changed {
            state.is_default_title = false;
            let args = serde_json::json!([state.project_title]).to_string();
            raw(rt, "tw.setProjectTitle", &args);
        }
    }
}

/// WP-4.4: `AuthorInfo` in Player Mode menu bar
/// (`reference/scratch-gui/src/components/menu-bar/author-info.{jsx,css}`, `user-avatar.css`).
fn draw_author_info(
    ui: &mut egui::Ui,
    rect: Rect,
    state: &AppState,
    author: &str,
    by_line: &str,
    rtl: bool,
    theme: &Theme,
) {
    let project_id = state
        .project_id
        .as_deref()
        .filter(|id| !id.is_empty() && *id != "0");
    let response = ui.interact(
        rect,
        ui.scope_id().with("rw_menu_bar_author_info"),
        if project_id.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = project_id.is_some() && response.hovered();
    if hovered {
        // scratch-gui components/menu-bar/author-info.css:49-51
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // Avatar (`32×32`, `border-radius: 4px`, `box-shadow: 0 0 0 1px $ui-black-transparent`)
    // scratch-gui components/menu-bar/user-avatar.css:4-10, author-info.css:12-14
    let avatar_y = rect.center().y - AUTHOR_AVATAR_SIZE * 0.5;
    let (avatar_rect, text_left, text_right) = if rtl {
        let av = Rect::from_min_size(
            Pos2::new(rect.right() - AUTHOR_AVATAR_SIZE, avatar_y),
            Vec2::splat(AUTHOR_AVATAR_SIZE),
        );
        (
            av,
            rect.left(),
            (av.left() - AUTHOR_AVATAR_GAP).max(rect.left()),
        )
    } else {
        let av = Rect::from_min_size(
            Pos2::new(rect.left(), avatar_y),
            Vec2::splat(AUTHOR_AVATAR_SIZE),
        );
        (
            av,
            (av.right() + AUTHOR_AVATAR_GAP).min(rect.right()),
            rect.right(),
        )
    };

    ui.painter()
        .rect_filled(avatar_rect, 4.0, theme.ui_white_transparent);
    if let Some(url) = state.author_thumbnail.as_deref().filter(|u| !u.is_empty()) {
        // Forget cached texture when thumbnail URL changes so memory stays bounded.
        let prev_key = egui::Id::unique("rw_author_avatar_url");
        let prev = ui.ctx().data(|d| d.get_temp::<String>(prev_key));
        if prev.as_deref() != Some(url) {
            if let Some(old) = prev {
                ui.ctx().forget_image(&old);
            }
            ui.ctx()
                .data_mut(|d| d.insert_temp(prev_key, url.to_owned()));
        }
        egui::Image::new(url.to_owned())
            .corner_radius(4.0)
            .paint_at(ui, avatar_rect);
    }
    ui.painter().rect_stroke(
        avatar_rect,
        4.0,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Outside,
    );

    let text_w = (text_right - text_left).max(1.0);
    let fg = theme.menu_bar_foreground;
    let title_style = TextStyle::gui(AUTHOR_TITLE_FONT_SIZE).bold();
    let title_layout = text::layout(
        ui.ctx(),
        &state.project_title,
        title_style,
        text::Overflow::Ellipsis(text_w),
    );
    let user_reg_style = TextStyle::gui(AUTHOR_USER_FONT_SIZE);
    let user_bold_style = TextStyle::gui(AUTHOR_USER_FONT_SIZE).bold();
    let by_layout = text::layout(
        ui.ctx(),
        by_line,
        user_reg_style,
        text::Overflow::Ellipsis(text_w),
    );
    let stack_h = title_layout.size.y + by_layout.size.y;
    let stack_top = (rect.center().y - stack_h * 0.5).round();

    let title_x = if rtl {
        text_right - title_layout.size.x
    } else {
        text_left
    };
    title_layout.paint(ui.painter(), Pos2::new(title_x, stack_top), fg);

    let user_y = stack_top + title_layout.size.y;
    // Render `{username}` bold inside `"by {username}"` (scratch-gui author-info.jsx:33-40, author-info.css:38-40).
    if let Some(idx) = by_line.find(author) {
        let prefix = &by_line[..idx];
        let suffix = &by_line[idx + author.len()..];
        let p_w = text::measure(ui.ctx(), prefix, user_reg_style).x;
        let u_w = text::measure(ui.ctx(), author, user_bold_style).x;
        let s_w = text::measure(ui.ctx(), suffix, user_reg_style).x;
        let total_w = p_w + u_w + s_w;
        if total_w <= text_w + 0.5 {
            let mut cursor_x = if rtl { text_right - total_w } else { text_left };
            if !prefix.is_empty() {
                text::paint_aligned(
                    ui.painter(),
                    Pos2::new(cursor_x, user_y),
                    Align2::LEFT_TOP,
                    prefix,
                    user_reg_style,
                    fg,
                );
                cursor_x += p_w;
            }
            text::paint_aligned(
                ui.painter(),
                Pos2::new(cursor_x, user_y),
                Align2::LEFT_TOP,
                author,
                user_bold_style,
                fg,
            );
            cursor_x += u_w;
            if !suffix.is_empty() {
                text::paint_aligned(
                    ui.painter(),
                    Pos2::new(cursor_x, user_y),
                    Align2::LEFT_TOP,
                    suffix,
                    user_reg_style,
                    fg,
                );
            }
        } else {
            let x = if rtl {
                text_right - by_layout.size.x
            } else {
                text_left
            };
            by_layout.paint(ui.painter(), Pos2::new(x, user_y), fg);
        }
    } else {
        let x = if rtl {
            text_right - by_layout.size.x
        } else {
            text_left
        };
        by_layout.paint(ui.painter(), Pos2::new(x, user_y), fg);
    }

    if hovered {
        // `.link:hover { text-decoration: underline }` (scratch-gui author-info.css:46-48).
        let ul_y = (stack_top + title_layout.size.y - 1.0).round();
        ui.painter().line_segment(
            [
                Pos2::new(title_x, ul_y),
                Pos2::new(title_x + title_layout.size.x, ul_y),
            ],
            Stroke::new(1.0, fg),
        );
    }
    if response.clicked()
        && let Some(id) = project_id
    {
        ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
            "https://scratch.mit.edu/projects/{id}"
        )));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_community(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    player: bool,
    rtl: bool,
    theme: &Theme,
    state: &mut AppState,
    rt: &mut dyn Runtime,
    ms: &mut MenuBarState,
    surface: label_text::Surface,
) {
    // Playwright (`web/tests/project-page.mjs`) clicks this rect to toggle
    // player <-> editor; the button is inside the canvas so it cannot be selected.
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            egui::Id::unique("rw_player_toggle_rect"),
            [rect.min.x, rect.min.y, rect.width(), rect.height()],
        );
    });
    // `.community-button { box-shadow: 0 0 0 1px $ui-black-transparent }`
    ui.painter().rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, theme.ui_black_transparent),
        StrokeKind::Outside,
    );
    // 参照実装の `.community-button` ラベルだけは、ワークスペースのズームが 2.0 以上に
    // なると LCD サブピクセル被覆を失ってグレースケールになる（同じ撮影の
    // `light_en_z2.0` / `dark_ja_z2.0` で、このボタンのグリフ端は G==B になり、他の
    // メニューバーラベルは色フリンジが残る。インク量は 407→343 に落ちる）。
    // `rw_theme::text::lcd_text_enabled` がその閾値（ズーム < 2.0）を持つ。
    let label_surface = rw_theme::text::lcd_text_enabled(ui.ctx()).then_some(surface);
    let rem = rw_theme::player_rem_scale(ui.ctx());
    let padding = BUTTON_PAD_X * rem;
    let icon_size = COMMUNITY_ICON_SIZE * rem;
    let icon_gap = BUTTON_ICON_GAP * rem;
    if rtl {
        Icon::Community.paint(
            ui,
            centered_bar_child(
                rect,
                rect.right() - padding - icon_size,
                Vec2::splat(icon_size),
            ),
            None,
        );
        paint_run(
            ui.painter(),
            Pos2::new(
                rect.right() - padding - icon_size - icon_gap,
                rect.center().y,
            ),
            Align2::RIGHT_CENTER,
            label,
            bar_font(ui.ctx()),
            theme.menu_bar_foreground,
            label_surface,
        );
    } else {
        Icon::Community.paint(
            ui,
            centered_bar_child(rect, rect.left() + padding, Vec2::splat(icon_size)),
            None,
        );
        paint_run(
            ui.painter(),
            Pos2::new(
                rect.left() + padding + icon_size + icon_gap,
                rect.center().y,
            ),
            Align2::LEFT_CENTER,
            label,
            bar_font(ui.ctx()),
            theme.menu_bar_foreground,
            label_surface,
        );
    }
    let response = ui.interact(
        rect,
        ui.scope_id().with("rw_menu_bar_community"),
        Sense::click(),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() {
        ms.close();
        if player {
            state.player_only = false;
            state.has_started = true;
            raw(rt, "tw.setInEditor", "[true]");
        } else {
            state.player_only = true;
            raw(rt, "tw.setInEditor", "[false]");
        }
    }
}

fn draw_feedback(ui: &mut egui::Ui, rect: Rect, label: &str, theme: &Theme) {
    // `.feedback-button { background-color: white; height: 34px }` (scratch-gui components/menu-bar/menu-bar.css:108-112)
    ui.painter().rect_filled(rect, 4.0, Color32::WHITE);
    // `.feedback-link { color: $menu-bar-background }` (menu-bar.css:101-104): the run sits
    // on the opaque white button, so Chromium rasterizes it with LCD subpixel antialiasing.
    paint_run(
        ui.painter(),
        Pos2::new(
            rect.left() + BUTTON_PAD_X * rw_theme::player_rem_scale(ui.ctx()),
            rect.center().y,
        ),
        Align2::LEFT_CENTER,
        label,
        bar_font(ui.ctx()),
        theme.menu_bar_background,
        Some(label_text::Surface::new(
            theme.menu_bar_background,
            Color32::WHITE,
            rect,
        )),
    );
    let response = ui.interact(
        rect,
        ui.scope_id().with("rw_menu_bar_feedback"),
        Sense::click(),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(FEEDBACK_URL));
    }
}

/// scratch-gui components/menu-bar/project-title-input.css:12-13.
fn dashed_rounded_rect(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32) {
    use crate::border::{DASH_LENGTH, fit_dash_gap};
    use std::f32::consts::{FRAC_PI_2, PI};

    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    const ARC_SEGMENTS: u32 = 8;
    let arc = |points: &mut Vec<Pos2>, center: Pos2, from: f32, to: f32| {
        for step in 1..=ARC_SEGMENTS {
            let angle = from + (to - from) * (step as f32 / ARC_SEGMENTS as f32);
            points.push(Pos2::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            ));
        }
    };
    // Blink path_builder.cc:324-328 starts at the top-left tangent and carries
    // phase clockwise around the closed contour. CenterOutsets applies a zero
    // integer inset to a 1px border, so measure along the outer contour.
    let mut points = Vec::with_capacity(4 * (ARC_SEGMENTS as usize + 2));
    points.push(Pos2::new(rect.left() + radius, rect.top()));
    points.push(Pos2::new(rect.right() - radius, rect.top()));
    arc(
        &mut points,
        Pos2::new(rect.right() - radius, rect.top() + radius),
        -FRAC_PI_2,
        0.0,
    );
    points.push(Pos2::new(rect.right(), rect.bottom() - radius));
    arc(
        &mut points,
        Pos2::new(rect.right() - radius, rect.bottom() - radius),
        0.0,
        FRAC_PI_2,
    );
    points.push(Pos2::new(rect.left() + radius, rect.bottom()));
    arc(
        &mut points,
        Pos2::new(rect.left() + radius, rect.bottom() - radius),
        FRAC_PI_2,
        PI,
    );
    points.push(Pos2::new(rect.left(), rect.top() + radius));
    arc(
        &mut points,
        Pos2::new(rect.left() + radius, rect.top() + radius),
        PI,
        PI + FRAC_PI_2,
    );
    let perimeter = 2.0 * (rect.width() + rect.height() - 4.0 * radius) + 2.0 * PI * radius;
    let (_, gap) = fit_dash_gap(perimeter.trunc(), true);
    // Clip the butt-ended dashes inward to the 1px border ring.
    let corner_centers = rect.shrink(radius);
    let inset = |point: Pos2| point + (corner_centers.clamp(point) - point).normalized();
    let mut quads = Vec::new();
    for shape in egui::Shape::dashed_line(&points, Stroke::new(1.0, color), DASH_LENGTH, gap) {
        let egui::Shape::LineSegment { points: [a, b], .. } = shape else {
            continue;
        };
        quads.push(egui::Shape::convex_polygon(
            vec![a, b, inset(b), inset(a)],
            color,
            Stroke::NONE,
        ));
    }
    painter.extend(quads);
}

pub(crate) fn test_menu(ctx: &egui::Context, name: &str) {
    let mut menu = MenuBarState::default();
    (menu.open, menu.sub) = match name {
        "menu-settings" => (Some(TopMenu::Settings), None),
        "menu-settings-language" => (Some(TopMenu::Settings), Some(SubMenuId::Language)),
        "menu-settings-block-colors" => (Some(TopMenu::Settings), Some(SubMenuId::Blocks)),
        "menu-settings-accent" => (Some(TopMenu::Settings), Some(SubMenuId::Accent)),
        "menu-file" => (Some(TopMenu::File), None),
        "menu-edit" => (Some(TopMenu::Edit), None),
        "menu-compiler-errors" => (Some(TopMenu::Compiler), None),
        _ => (None, None),
    };
    menu.sub_pinned = menu.sub.is_some();
    ctx.data_mut(|data| data.insert_temp(state_id(), menu));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_core::Event;

    #[derive(Default)]
    struct RecordingRuntime {
        commands: Vec<Command>,
    }

    impl Runtime for RecordingRuntime {
        fn send(&mut self, cmd: Command) {
            self.commands.push(cmd);
        }
        fn poll(&mut self) -> Vec<Event> {
            Vec::new()
        }
        fn set_stage_rect(&mut self, _rect: Option<[f32; 4]>) {}
    }

    fn run_bar(
        ctx: &egui::Context,
        input: egui::RawInput,
        state: &mut AppState,
        rt: &mut RecordingRuntime,
        theme: &Theme,
        player: bool,
    ) -> egui::FullOutput {
        run_bar_width(ctx, 1280.0, input, state, rt, theme, player)
    }

    fn run_bar_width(
        ctx: &egui::Context,
        width: f32,
        input: egui::RawInput,
        state: &mut AppState,
        rt: &mut RecordingRuntime,
        theme: &Theme,
        player: bool,
    ) -> egui::FullOutput {
        let bar_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, metrics::MENU_BAR_HEIGHT));
        let mut raw = input;
        raw.screen_rect = Some(bar_rect);
        ctx.run_ui(raw, |ui| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                if player {
                    show_player(ui, state, rt, theme);
                } else {
                    show(ui, state, rt, theme);
                }
            });
        })
    }

    fn install_custom_menu_bar(ctx: &egui::Context, mode: Option<&str>) {
        let mut store = rw_addons::SettingsStore::new(rw_addons::Capabilities::default());
        if let Some(labels_mode) = mode {
            store.set_enabled("custom-menu-bar", Some(true)).unwrap();
            store
                .set_setting(
                    "custom-menu-bar",
                    "menu-labels",
                    serde_json::json!(labels_mode),
                )
                .unwrap();
        }
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-active-addons"),
                std::sync::Arc::new(store),
            );
        });
    }

    fn title_input_left(output: &egui::FullOutput, theme: &Theme) -> f32 {
        output
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::epaint::Shape::Rect(r) if r.fill == theme.project_title_inactive => {
                    // padding-box is inset by 1px from outer `.title-field` (`project-title-input.css:12,17`).
                    Some(r.rect.left() - 1.0)
                }
                _ => None,
            })
            .expect("Expected unfocused project title padding-box fill rect")
    }

    fn painted_texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
        output
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::epaint::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect()
    }

    fn click_bar(
        ctx: &egui::Context,
        pos: Pos2,
        state: &mut AppState,
        rt: &mut RecordingRuntime,
        theme: &Theme,
        player: bool,
    ) {
        let mut down = egui::RawInput::default();
        down.events.push(egui::Event::PointerMoved(pos));
        down.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        run_bar(ctx, down, state, rt, theme, player).drop_without_applying_deltas();

        let mut up = egui::RawInput::default();
        up.events.push(egui::Event::PointerMoved(pos));
        up.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        run_bar(ctx, up, state, rt, theme, player).drop_without_applying_deltas();
    }

    #[test]
    fn menu_bar_flex_boxes_are_centered_at_reference_css_coordinates() {
        // css/units.css:8,25,27 and menu-bar.css:41,63-65,111,115.
        // The icon and caret sizes come from the JSX cited above BAR_ICON_SIZE and CARET_WIDTH.
        let row = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, metrics::MENU_BAR_HEIGHT));
        assert_eq!(row.center().y, 24.0);
        let icon = centered_bar_child(row, 0.0, Vec2::splat(BAR_ICON_SIZE));
        let caret = centered_bar_child(row, 0.0, Vec2::new(CARET_WIDTH, CARET_HEIGHT));
        let community =
            centered_bar_child(row, 0.0, Vec2::new(20.0, metrics::MENU_BAR_BUTTON_SIZE));
        let feedback = centered_bar_child(row, 0.0, Vec2::new(20.0, FEEDBACK_BUTTON_HEIGHT));
        assert_eq!((icon.top(), icon.bottom()), (14.0, 34.0));
        assert_eq!((caret.top(), caret.bottom()), (21.5, 26.5));
        assert_eq!((community.top(), community.bottom()), (8.0, 40.0));
        assert_eq!((feedback.top(), feedback.bottom()), (7.0, 41.0));
    }

    #[test]
    fn menu_bar_labels_share_the_same_centered_text_position_at_each_dpr() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();
        install_block_count(&ctx, 1);

        // Reference TurboWarp puts "File"/"Addons" ink on rows 19..27 at DPR=1 and on
        // CSS rows 20.5..28.5 (device 41..57) at DPR=2, i.e. one CSS px lower on HiDPI.
        let mut file_top = Vec::new();
        for ppp in [1.0_f32, 2.0] {
            let mut raw = egui::RawInput::default();
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let out = run_bar_width(&ctx, 1280.0, raw, &mut state, &mut rt, &theme, false);
            let texts = painted_texts(&out);
            let text_top = |name| {
                out.shapes
                    .iter()
                    .find_map(|painted| match &painted.shape {
                        egui::Shape::Text(run) if run.galley.text() == name => Some(run.pos.y),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{name} label must render at ppp={ppp}"))
            };
            let file_y = text_top("File");
            // Flex centers these boxes independently. They inherit the same font
            // and line metrics (menu-bar.css:28-43,61-65 and button.css:6-9).
            for name in [
                "Settings",
                "Edit",
                "Addons",
                "Advanced",
                "See Project Page",
                "RustWarp GitHub",
                "1 block",
            ] {
                assert_eq!(text_top(name), file_y, "{name} at ppp={ppp}");
            }
            out.drop_without_applying_deltas();
            let (_, rect) = texts
                .iter()
                .find(|(t, _)| t == "File")
                .unwrap_or_else(|| panic!("File label must render at ppp={ppp}"));
            assert!(
                rect.top() >= 0.0 && rect.top() < metrics::MENU_BAR_HEIGHT,
                "File at ppp={ppp} must sit inside the 48px menu bar, got {rect:?}"
            );
            file_top.push(rect.top());
        }

        let delta = file_top[1] - file_top[0];
        assert!(
            (delta - rw_theme::text::hidpi_centered_offset(2.0)).abs() < 0.001,
            "menu bar labels must drop by the HiDPI baseline offset (1 CSS px) at DPR=2, got {delta}"
        );
    }

    #[test]
    fn block_count_label_sits_after_the_feedback_button_in_the_reference_plural_form() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();

        // No block-count addon: no label, and the Feedback button keeps its reference position
        // (reference `menu-file` layout: +8px after the see-project-page item ends at 832.5).
        let plain = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let plain_texts = painted_texts(&plain);
        plain.drop_without_applying_deltas();
        assert!(
            !plain_texts
                .iter()
                .any(|(t, _)| t.ends_with("block") || t.ends_with("blocks")),
            "block-count label must not render while the addon is disabled"
        );
        let (_, plain_feedback) = plain_texts
            .iter()
            .find(|(t, _)| t == "RustWarp GitHub")
            .expect("Feedback button label");

        // Enabled addon: `msg("blocks", {num})` -> "{num, plural, one {1 block} other {# blocks}}"
        // (addons/block-count/blockcount.js:35, addons-l10n/en.json:112).
        install_block_count(&ctx, 1);
        let one = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let one_texts = painted_texts(&one);
        one.drop_without_applying_deltas();
        let (count_text, count_rect) = one_texts
            .iter()
            .find(|(t, _)| t == "1 block")
            .unwrap_or_else(|| panic!("expected the addon's singular label, got {one_texts:?}"));
        assert_eq!(count_text, "1 block");
        let (_, feedback_one) = one_texts
            .iter()
            .find(|(t, _)| t == "RustWarp GitHub")
            .expect("Feedback button label");
        // The span is a `.main-menu` flex child after the Feedback `.menu-bar-item`: one
        // `gap: 0.5rem` (8px) to the right of that item, whose button label starts `.75rem` inside
        // the button (`button.css:10-11`); `.main-menu { flex-grow: 1 }` keeps the trailing buttons
        // where they were (components/menu-bar/menu-bar.css:5-11,38-46).
        let feedback_item_right =
            feedback_one.left() + text_width(&ctx, "RustWarp GitHub") + BUTTON_PAD_X;
        assert!(
            (count_rect.left() - (feedback_item_right + GAP)).abs() < 0.01,
            "block count must start one gap after the Feedback item: count={count_rect:?} \
             feedback ink {feedback_one:?} -> item right {feedback_item_right}"
        );
        assert!(
            (feedback_one.left() - plain_feedback.left()).abs() < 0.01,
            "enabling block-count must not move the Feedback button (feedback {plain_feedback:?} -> {feedback_one:?})"
        );
        assert!(
            count_rect.right() < 1280.0 - metrics::MENU_BAR_BUTTON_SIZE,
            "block count must stay left of the account-info group: {count_rect:?}"
        );

        // Plural form and Japanese message: addons-l10n/ja.json:91 `{num, plural, other {# ブロック}}`.
        install_block_count(&ctx, 3);
        let three = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let three_texts = painted_texts(&three);
        three.drop_without_applying_deltas();
        assert!(
            three_texts.iter().any(|(t, _)| t == "3 blocks"),
            "expected plural '3 blocks', got {three_texts:?}"
        );

        assert!(rw_i18n::set_locale_code("ja"));
        let ja = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let ja_texts = painted_texts(&ja);
        ja.drop_without_applying_deltas();
        assert!(
            ja_texts.iter().any(|(t, _)| t == "3 ブロック"),
            "expected the ja plural label, got {ja_texts:?}"
        );
    }

    fn install_block_count(ctx: &egui::Context, count: u32) {
        let mut store = rw_addons::SettingsStore::new(rw_addons::Capabilities::default());
        store.force_enabled("block-count");
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-active-addons"),
                std::sync::Arc::new(store),
            );
            data.insert_temp(egui::Id::unique("rw-addon-block-count"), Some(count));
        });
    }

    #[test]
    fn save_status_renders_on_1280px_menu_bar_when_dirty_and_triggers_smart_save() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();

        // Clean state: TWSaveStatus is hidden.
        let clean_out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let clean_texts = painted_texts(&clean_out);
        clean_out.drop_without_applying_deltas();
        assert!(
            !clean_texts
                .iter()
                .any(|(t, _)| t == "Save to your computer"),
            "TWSaveStatus should not render when project_changed == false"
        );

        // Dirty state: TWSaveStatus renders on the right side of the 1280px menu bar.
        state.apply(&Event::ProjectChanged);
        assert!(state.project_changed);
        let dirty_out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let dirty_texts = painted_texts(&dirty_out);
        dirty_out.drop_without_applying_deltas();

        let (_, save_rect) = dirty_texts
            .iter()
            .find(|(t, _)| t == "Save to your computer")
            .expect(
                "TWSaveStatus 'Save to your computer' must render when project_changed == true",
            );
        assert!(
            save_rect.left() > 1050.0 && save_rect.right() <= 1280.0,
            "TWSaveStatus should render at the right edge of the 1280px menu bar, got {save_rect:?}"
        );
        // `save-status.css:5` (`padding: 0 0.5rem`): text right edge sits ~8px from bar_rect.right() (1280px),
        // not double-inset at 16px (`<= 1264`).
        assert!(
            save_rect.right() >= 1268.0 && save_rect.right() <= 1274.0,
            "TWSaveStatus text right edge should have 8px padding from 1280px right edge, got {save_rect:?}"
        );
        assert!(
            save_rect.top() >= 0.0 && save_rect.bottom() <= metrics::MENU_BAR_HEIGHT,
            "TWSaveStatus should fit vertically inside the menu bar, got {save_rect:?}"
        );

        // Clicking TWSaveStatus triggers tw.smartSave.
        click_bar(&ctx, save_rect.center(), &mut state, &mut rt, &theme, false);
        assert!(
            rt.commands.iter().any(|cmd| matches!(
                cmd,
                Command::Raw { method, .. } if method == "tw.smartSave"
            )),
            "Clicking TWSaveStatus should emit tw.smartSave, got {:?}",
            rt.commands
        );

        // menu-bar.jsx:1037-1041 renders TWSaveStatus in the player menu too.
        state.modals.alerts.clear();
        let player_out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            true,
        );
        let player_texts = painted_texts(&player_out);
        player_out.drop_without_applying_deltas();
        assert!(
            player_texts
                .iter()
                .any(|(t, _)| t == "Save to your computer"),
            "TWSaveStatus should render in player mode when dirty"
        );
    }

    #[test]
    fn see_project_page_button_rect_and_click_toggle_player_mode() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();

        let out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let texts = painted_texts(&out);
        out.drop_without_applying_deltas();

        let (_, label_rect) = texts
            .iter()
            .find(|(t, _)| t == "See Project Page")
            .expect("'See Project Page' button must render in editor mode");
        // Button includes 12px left pad + 20px icon + 8px gap + label + 12px right pad;
        // at 1280px it follows the 192px title input (x ~ 491..683), placing the button around x ~ 691..843.
        let button_rect = Rect::from_min_max(
            Pos2::new(label_rect.left() - 40.0, 8.0),
            Pos2::new(label_rect.right() + 12.0, 40.0),
        );
        assert!(
            button_rect.contains(Pos2::new(767.0, 24.0)),
            "'See Project Page' button rect {button_rect:?} should contain canonical click point (767, 24)"
        );
        assert!(
            !button_rect.contains(Pos2::new(595.0, 24.0)),
            "x=595 lies inside the 192px title input, not the 'See Project Page' button ({button_rect:?})"
        );

        // Clicking 'See Project Page' switches to player mode and sends tw.setInEditor([false]).
        click_bar(
            &ctx,
            Pos2::new(767.0, 24.0),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        assert!(
            state.player_only,
            "Clicking 'See Project Page' must set state.player_only = true"
        );
        assert!(
            rt.commands.iter().any(|cmd| matches!(
                cmd,
                Command::Raw { method, args_json } if method == "tw.setInEditor" && args_json == "[false]"
            )),
            "Expected tw.setInEditor([false]), got {:?}",
            rt.commands
        );

        // In player mode, clicking 'See inside' switches back to editor mode and sends tw.setInEditor([true]).
        rt.commands.clear();
        let player_out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            true,
        );
        let player_texts = painted_texts(&player_out);
        player_out.drop_without_applying_deltas();
        let (_, see_inside_rect) = player_texts
            .iter()
            .find(|(t, _)| t == "See inside")
            .expect("'See inside' button must render in player mode");
        click_bar(
            &ctx,
            see_inside_rect.center(),
            &mut state,
            &mut rt,
            &theme,
            true,
        );
        assert!(
            !state.player_only,
            "Clicking 'See inside' must set state.player_only = false"
        );
        assert!(
            state.has_started,
            "Clicking 'See inside' must set state.has_started = true"
        );
        assert!(
            rt.commands.iter().any(|cmd| matches!(
                cmd,
                Command::Raw { method, args_json } if method == "tw.setInEditor" && args_json == "[true]"
            )),
            "Expected tw.setInEditor([true]), got {:?}",
            rt.commands
        );
    }

    #[test]
    fn player_mode_renders_author_info_and_hides_restore_in_edit_menu() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState {
            player_only: true,
            project_title: "Wave4 Cloud Showcase".into(),
            project_id: Some("123456789".into()),
            author_username: Some("AdaLovelace".into()),
            author_id: Some("424242".into()),
            username: "player1234".into(),
            ..Default::default()
        };
        let mut rt = RecordingRuntime::default();

        let out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            true,
        );
        let texts = painted_texts(&out);
        out.drop_without_applying_deltas();

        assert!(
            texts.iter().any(|(t, _)| t == "Wave4 Cloud Showcase"),
            "Player menu bar must render project title in AuthorInfo: {texts:?}"
        );
        assert!(
            texts.iter().any(|(t, _)| t.contains("AdaLovelace")),
            "Player menu bar must render author username in AuthorInfo: {texts:?}"
        );
        assert!(
            texts.iter().any(|(t, _)| t == "RustWarp GitHub"),
            "Menu bar must render 'RustWarp GitHub' instead of 'TurboWarp Feedback': {texts:?}"
        );
        assert!(
            !texts.iter().any(|(t, _)| t.contains("TurboWarp")),
            "Menu bar must not self-identify as TurboWarp: {texts:?}"
        );

        let edit_entries_player = edit_entries(&state, &MenuBarState::default(), true);
        assert!(
            !edit_entries_player
                .iter()
                .any(|e| e.label.to_ascii_lowercase().starts_with("restore")),
            "Player Edit menu must hide Restore item"
        );
        let mut editor_state = state.clone_for_test();
        editor_state.player_only = false;
        let edit_entries_editor = edit_entries(&editor_state, &MenuBarState::default(), false);
        assert!(
            edit_entries_editor
                .iter()
                .any(|e| e.label.to_ascii_lowercase().starts_with("restore")),
            "Editor Edit menu must still include Restore item"
        );
    }

    #[test]
    fn editor_project_title_selects_all_on_focus_and_clean_blur_does_not_commit() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState {
            project_title: "Project".into(),
            is_default_title: true,
            ..Default::default()
        };
        let mut rt = RecordingRuntime::default();

        // Warm up frame so title input is laid out.
        run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        )
        .drop_without_applying_deltas();

        // Click inside title input (x=560, y=24) and blur without editing -> must not emit tw.setProjectTitle.
        click_bar(
            &ctx,
            Pos2::new(560.0, 24.0),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        )
        .drop_without_applying_deltas();
        click_bar(
            &ctx,
            Pos2::new(10.0, 46.0),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        )
        .drop_without_applying_deltas();
        assert!(
            !rt.commands.iter().any(
                |c| matches!(c, Command::Raw { method, .. } if method == "tw.setProjectTitle")
            ),
            "Clean blur without edit must not emit tw.setProjectTitle, got {:?}",
            rt.commands
        );

        // Focus again and type 'Q' -> select-all replaces "Project" with "Q".
        click_bar(
            &ctx,
            Pos2::new(560.0, 24.0),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        )
        .drop_without_applying_deltas();
        let mut type_q = egui::RawInput::default();
        type_q.events.push(egui::Event::Text("Q".into()));
        run_bar(&ctx, type_q, &mut state, &mut rt, &theme, false).drop_without_applying_deltas();
        assert_eq!(
            state.project_title, "Q",
            "Focusing project title must select all so typing 'Q' replaces 'Project'"
        );
    }

    #[test]
    fn editor_localizes_default_title_from_project_metadata() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        assert!(rw_i18n::set_locale_code("ja"));
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState {
            project_title: "Project".into(),
            is_default_title: true,
            ..Default::default()
        };
        let mut rt = RecordingRuntime::default();

        run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        )
        .drop_without_applying_deltas();
        assert_eq!(state.project_title, "プロジェクト");
        assert!(rt.commands.is_empty());

        state.project_title = "Project".into();
        state.is_default_title = false;
        run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        )
        .drop_without_applying_deltas();
        assert_eq!(state.project_title, "Project");
    }

    #[test]
    fn title_input_uses_full_192px_width_and_padding_box_clip() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState {
            project_title: "Project".into(),
            is_default_title: true,
            ..Default::default()
        };
        let mut rt = RecordingRuntime::default();

        let out = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let padding_box = out.shapes.iter().find_map(|cs| match &cs.shape {
            egui::epaint::Shape::Rect(r) if r.fill == theme.project_title_inactive => Some(r.rect),
            _ => None,
        });
        out.drop_without_applying_deltas();

        let pb = padding_box.expect("Expected unfocused project title padding-box fill rect");
        // Outer `.title-field` is `192px` wide (`menu-bar.css:78,83`), and `background-clip: padding-box`
        // (`project-title-input.css:17`) clips fill inside the 1px border (`190px` inner width).
        assert!(
            (pb.width() - 190.0).abs() < 0.01,
            "Expected 190px padding-box width inside 192px title field, got {pb:?}"
        );
        assert!(
            pb.height() >= 30.0 && pb.height() <= 34.0,
            "Expected ~31px padding-box height inside 33px title field, got {pb:?}"
        );
    }

    #[test]
    fn file_menu_matches_turbowarp_when_picker_is_available_without_a_file() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut state = AppState::default();
        state.fs_access_available = true;
        state.fs_handle_name = None;

        // scratch-gui components/menu-bar/menu-bar.jsx:638-692: with a File System Access picker
        // but no file handle, TurboWarp shows "Save as..." and "Save to separate file..." inside
        // the same MenuSection as "Load from your computer" (no "Save to your computer" entry).
        let entries = file_entries(&state);
        let labels: Vec<&str> = entries.iter().map(|entry| entry.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "New",
                "Load from your computer",
                "Save as...",
                "Save to separate file...",
                "Package project",
                "Restore points",
            ]
        );
        assert_eq!(entries[2].action, Some(Action::SaveAsNew));
        assert_eq!(entries[3].action, Some(Action::SaveProject));
        assert!(
            !entries[2].section,
            "save items share the load item's MenuSection"
        );
        assert!(!entries[3].section);
        assert!(
            entries[4].section,
            "Package project starts a new MenuSection"
        );
    }

    #[test]
    fn file_menu_prepends_save_to_file_when_a_handle_exists() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut state = AppState::default();
        state.fs_access_available = true;
        state.fs_handle_name = Some("My Project.sb3".into());

        // menu-bar.jsx:645-658 only shows "Save to {file}" when a file handle exists.
        let entries = file_entries(&state);
        assert_eq!(entries[2].label, "Save to My Project.sb3");
        assert_eq!(entries[2].action, Some(Action::SaveToHandle));
        assert_eq!(entries[3].action, Some(Action::SaveAsNew));
        assert_eq!(entries[4].action, Some(Action::SaveProject));
    }

    #[test]
    fn file_menu_without_picker_downloads_directly() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let mut state = AppState::default();
        state.fs_access_available = false;
        state.fs_handle_name = None;

        // sb3-downloader.jsx:208-215: without the picker `smartSave` is `downloadProject`, and
        // menu-bar.jsx:670-688 labels that item "Save to your computer".
        let entries = file_entries(&state);
        assert_eq!(entries[2].label, "Save to your computer");
        assert_eq!(
            entries[2].action,
            Some(Action::SaveProject),
            "the fallback item must download instead of opening the unavailable picker"
        );
        assert!(!entries[2].section);
    }

    #[test]
    fn settings_about_entry_opens_about_modal_and_closes_menu() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();

        // Appending About after a divider preserves existing Settings item indices (0..4).
        let entries = settings_entries(&MenuBarState::default());
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].label, "Language");
        assert_eq!(entries[4].label, "About");
        assert!(
            entries[4].section,
            "About entry should have a top section divider"
        );
        assert_eq!(entries[4].action, Some(Action::OpenAbout));

        let run_full_screen = |input: egui::RawInput,
                               state: &mut AppState,
                               rt: &mut RecordingRuntime|
         -> egui::FullOutput {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
            let bar_rect =
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, metrics::MENU_BAR_HEIGHT));
            let mut raw = input;
            raw.screen_rect = Some(screen);
            ctx.run_ui(raw, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                    show(ui, state, rt, &theme);
                });
            })
        };
        let click_at = |pos: Pos2, state: &mut AppState, rt: &mut RecordingRuntime| {
            let mut down = egui::RawInput::default();
            down.events.push(egui::Event::PointerMoved(pos));
            down.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            run_full_screen(down, state, rt).drop_without_applying_deltas();

            let mut up = egui::RawInput::default();
            up.events.push(egui::Event::PointerMoved(pos));
            up.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            run_full_screen(up, state, rt).drop_without_applying_deltas();
        };

        // Render closed bar and find Settings item.
        let initial_out = run_full_screen(egui::RawInput::default(), &mut state, &mut rt);
        let initial_texts = painted_texts(&initial_out);
        initial_out.drop_without_applying_deltas();
        assert!(
            !initial_texts.iter().any(|(t, _)| t == "About"),
            "About entry must not render when Settings dropdown is closed"
        );
        let (_, settings_rect) = initial_texts
            .iter()
            .find(|(t, _)| t == "Settings")
            .expect("Settings menu item must render on menu bar");

        // Open Settings dropdown and locate About item.
        click_at(settings_rect.center(), &mut state, &mut rt);
        let open_out = run_full_screen(egui::RawInput::default(), &mut state, &mut rt);
        let open_texts = painted_texts(&open_out);
        open_out.drop_without_applying_deltas();
        let (_, about_rect) = open_texts
            .iter()
            .find(|(t, _)| t == "About")
            .expect("About entry must render inside open Settings dropdown");
        assert!(
            about_rect.top() > metrics::MENU_BAR_HEIGHT,
            "About entry should render inside the dropdown below the menu bar, got {about_rect:?}"
        );

        // Hover then click About -> opens ModalKind::About and closes dropdown.
        assert!(!state.modals.is_open(ModalKind::About));
        click_at(about_rect.center(), &mut state, &mut rt);
        assert!(
            state.modals.is_open(ModalKind::About),
            "Clicking Settings -> About must open ModalKind::About"
        );
        let menu_state = ctx
            .data(|d| d.get_temp::<MenuBarState>(state_id()))
            .expect("MenuBarState should be stored");
        assert!(
            menu_state.open.is_none(),
            "Clicking Settings -> About must close the dropdown menu"
        );
    }

    #[test]
    fn custom_menu_bar_collapses_labels_to_icons_at_1124px_breakpoint() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();

        let mut wide_title_left = None;
        for (width, mode, show_labels) in [
            (1125.0, Some("both"), true),
            (1124.0, Some("both"), false),
            (1100.0, None, false),
            (1100.0, Some("labels"), false),
        ] {
            install_custom_menu_bar(&ctx, mode);
            let output = run_bar_width(
                &ctx,
                width,
                egui::RawInput::default(),
                &mut state,
                &mut rt,
                &theme,
                false,
            );
            let texts = painted_texts(&output);
            let title_left = title_input_left(&output, &theme);
            output.drop_without_applying_deltas();
            for label in ["Settings", "File", "Edit", "Addons", "Advanced"] {
                assert_eq!(
                    texts.iter().any(|(text, _)| text == label),
                    show_labels,
                    "unexpected visibility for {label} at {width}px in mode {mode:?}"
                );
            }
            if let Some(wide_left) = wide_title_left {
                assert!(
                    title_left <= wide_left - 150.0,
                    "expected room for the project title at {width}px in mode {mode:?}"
                );
            } else {
                wide_title_left = Some(title_left);
            }
        }
    }

    #[test]
    fn custom_menu_bar_labels_mode_hides_icons_and_carets_and_reduces_width() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let mut state = AppState::default();
        let mut rt = RecordingRuntime::default();

        install_custom_menu_bar(&ctx, Some("both"));
        let out_both = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let title_left_both = title_input_left(&out_both, &theme);
        out_both.drop_without_applying_deltas();

        install_custom_menu_bar(&ctx, Some("labels"));
        let out_labels = run_bar(
            &ctx,
            egui::RawInput::default(),
            &mut state,
            &mut rt,
            &theme,
            false,
        );
        let texts_labels = painted_texts(&out_labels);
        let title_left_labels = title_input_left(&out_labels, &theme);
        out_labels.drop_without_applying_deltas();

        assert!(
            texts_labels.iter().any(|(t, _)| t == "Settings")
                && texts_labels.iter().any(|(t, _)| t == "File")
                && texts_labels.iter().any(|(t, _)| t == "Edit"),
            "Expected menu labels visible in custom-menu-bar labels mode, got {texts_labels:?}"
        );
        // 5 icons (5*20=100) + 5 start margins (5*4=20) + end margins (8+4+4+4+4=24) + 3 carets (3*8=24) = 168px.
        let delta = title_left_both - title_left_labels;
        assert!(
            (delta - 168.0).abs() < 0.01,
            "Expected labels mode to reduce menu bar width by 168px, got delta={delta} (both={title_left_both}, labels={title_left_labels})"
        );
    }

    #[test]
    fn edit_menu_shows_disabled_cloud_variables_when_unavailable() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        let menu_state = MenuBarState::default();

        let mut unavailable_state = AppState {
            can_use_cloud_variables: false,
            cloud_variables_enabled: false,
            ..Default::default()
        };
        let entries_unavailable = edit_entries(&unavailable_state, &menu_state, false);
        assert!(
            entries_unavailable
                .iter()
                .any(|e| e.label == "Cloud Variables are not Available"
                    && e.disabled
                    && e.action.is_none()),
            "Edit menu must keep a disabled Cloud Variables row when the project cannot use \
             cloud variables (scratch-gui components/menu-bar/menu-bar.jsx:814-841), got {:?}",
            entries_unavailable
                .iter()
                .map(|e| &e.label)
                .collect::<Vec<_>>()
        );

        unavailable_state.can_use_cloud_variables = true;
        unavailable_state.cloud_variables_enabled = true;
        let entries_disable = edit_entries(&unavailable_state, &menu_state, false);
        assert!(
            entries_disable
                .iter()
                .any(|e| e.label == "Disable Cloud Variables"
                    && e.action == Some(Action::ToggleCloudVariables)),
            "Edit menu should show Disable Cloud Variables when available and enabled"
        );
        assert!(
            !entries_disable
                .iter()
                .any(|e| e.label == "Cloud Variables are not Available"),
            "Available cloud variables must not show the unavailable placeholder"
        );

        unavailable_state.cloud_variables_enabled = false;
        let entries_enable = edit_entries(&unavailable_state, &menu_state, false);
        assert!(
            entries_enable
                .iter()
                .any(|e| e.label == "Enable Cloud Variables"
                    && e.action == Some(Action::ToggleCloudVariables)),
            "Edit menu should show Enable Cloud Variables when available and disabled"
        );
    }

    trait AppStateTestExt {
        fn clone_for_test(&self) -> AppState;
    }
    impl AppStateTestExt for AppState {
        fn clone_for_test(&self) -> AppState {
            AppState {
                player_only: self.player_only,
                project_title: self.project_title.clone(),
                project_id: self.project_id.clone(),
                author_username: self.author_username.clone(),
                author_id: self.author_id.clone(),
                username: self.username.clone(),
                ..Default::default()
            }
        }
    }
}
