//! `components/tw-settings-modal/` の再現。
//!
//! 設定値は `rw_core::SettingsState` に保持し、変更時に scratch-vm のメソッドを
//! `Command::Raw` / `Command::SetFramerate` / `Command::SetInterpolation` で送る。
//! メソッド名の一覧は `modals.rs` の冒頭にある。
//!
//! レイアウトは scratch-gui `components/tw-settings-modal/settings-modal.css` をそのまま写す:
//!
//! ```text
//! .modal-content { max-width: 750px }                                  :5-7
//! .body { padding: 1.5rem 2.25rem; min-height: 150px;
//!         max-height: calc(100vh - 250px); overflow-y: auto }           :9-16
//! .header { margin: 0.5rem 0 0; font-weight: bold }                     :91-96
//! .divider { flex-grow: 1; margin-left: 1rem;
//!            border-top: 1px dashed $ui-tertiary }                      :97-101
//! .setting { padding: 0.5rem 1rem; margin: 0.25rem 0;
//!            border-radius: 4px }                                       :28-33
//! .setting.active { background: $badge-background }                     :34-36
//! .setting:hover, .setting:focus-within { background: $badge-border }   :37-40
//! .label { height: 32px; display: flex; align-items: center }           :42-47
//! .checkbox { margin-right: 0.5rem }                                    :60-62
//! .help-icon { width: 20px; height: 20px; margin-left: 0.5rem }         :64-72
//! ```
//!
//! 縦の間隔は CSS のマージン折りたたみに従う。隣り合う `.setting` の `margin: 0.25rem 0`
//! は 4px に折りたたまれ、`.setting` と `.header`（`margin-top: 0.5rem`）の間は 8px になる。

use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use rw_bridge::Runtime;
use rw_core::{AppState, Command, ModalKind, SettingsState};
use rw_theme::{
    TextInput, Theme,
    text::{self, Overflow, TextStyle},
};

use super::frame::{self, Palette};

/// `.modal-content { max-width: 750px }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:5-7
pub const WIDTH: f32 = 750.0;
/// `.body { padding: 1.5rem 2.25rem }` -> `24px 36px`.
// scratch-gui components/tw-settings-modal/settings-modal.css:11
const BODY_PAD_Y: f32 = 24.0;
const BODY_PAD_X: f32 = 36.0;
/// `.body { min-height: 150px; max-height: calc(100vh - 250px) }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:13-15
const BODY_MIN_HEIGHT: f32 = 150.0;
const BODY_MAX_HEIGHT_OFFSET: f32 = 250.0;
/// `@media (max-height: 600px) { .body { max-height: calc(100vh - 150px) } }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:17-24
const COMPACT_QUERY_HEIGHT: f32 = 600.0;
const COMPACT_BODY_MAX_HEIGHT_OFFSET: f32 = 150.0;
/// `.setting { padding: 0.5rem 1rem; margin: 0.25rem 0; border-radius: 4px }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:28-33
const SETTING_PAD_X: f32 = 16.0;
const SETTING_PAD_Y: f32 = 8.0;
const SETTING_MARGIN_Y: f32 = 4.0;
const SETTING_RADIUS: u8 = 4;
/// `.label { height: 32px }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:42-47
const LABEL_HEIGHT: f32 = 32.0;
/// `.checkbox { width: 18px; height: 18px }`（tw-fancy-checkbox/checkbox.css:5-6）と
/// `.checkbox { margin-right: 0.5rem }`（settings-modal.css:60-62）。
const CHECKBOX_SIZE: f32 = 18.0;
const CHECKBOX_MARGIN: f32 = 8.0;
/// `.help-icon { width: 20px; height: 20px; margin-left: 0.5rem }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:64-72
const HELP_ICON_SIZE: f32 = 20.0;
const HELP_ICON_MARGIN: f32 = 8.0;
/// `.header { margin: 0.5rem 0 0 }` / `.divider { margin-left: 1rem }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:91-101
const HEADER_MARGIN_TOP: f32 = 8.0;
const DIVIDER_MARGIN_LEFT: f32 = 16.0;
/// `.custom-stage-size-input { width: 80px }` / `.custom-stage-size > * { margin-right: 0.5rem }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:81-89
const STAGE_INPUT_WIDTH: f32 = 80.0;
const STAGE_CONTROL_GAP: f32 = 8.0;
/// `.input-form { height: 2rem; padding: 0 0.75rem; font-size: 0.625rem;
/// font-weight: bold; border-radius: 2rem }`.
// scratch-gui components/forms/input.css:4-20
const INPUT_HEIGHT: f32 = 32.0;
const INPUT_PAD_X: f32 = 12.0;
const INPUT_FONT_SIZE: f32 = 10.0;
const INPUT_RADIUS: u8 = 32;
/// `.warning { padding: 0.5rem 1rem; margin: 0.25rem 0; border-radius: 4px;
/// background: rgb(233, 233, 53); color: $text-primary-default }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:123-131
const WARNING_BG: Color32 = Color32::from_rgb(233, 233, 53);
const WARNING_TEXT: Color32 = Color32::from_rgb(87, 94, 117); // $text-primary #575E75
/// `.button { font-size: 14px; background-color: $looks-secondary; color: white;
/// padding: 0.5rem 1rem; border-radius: 4px; font-weight: bold }`.
// scratch-gui components/tw-settings-modal/settings-modal.css:103-113
const BUTTON_FONT_SIZE: f32 = 14.0;
const BUTTON_PAD_X: f32 = 16.0;
const BUTTON_PAD_Y: f32 = 8.0;
/// `p { font-size: 1rem; line-height: 1.5em }`.
// scratch-gui css/typography.css:10-13
const PARAGRAPH_LINE_HEIGHT: f32 = 24.0;
/// `body { font-family: "Helvetica Neue", Helvetica, Arial, sans-serif }` とブラウザ既定の
/// 1rem = 16px。`.modal-content` は `font-size` を上書きしないので、`.label` も `.header` も
/// 16px を継承する。
// scratch-gui css/typography.css:1-4, components/modal/modal.css:27-28
const BODY_FONT_SIZE: f32 = 16.0;
/// `<p>` のブラウザ既定マージン `1em 0`（`normalize.css:1` は `p` の margin を消していない）。
// scratch-gui components/normalize.css:1
const PARAGRAPH_MARGIN: f32 = 16.0;

struct SettingText {
    label: String,
    help: String,
    slug: &'static str,
}

fn texts() -> [SettingText; 9] {
    let fps_help_raw = rw_i18n::t_args(
        "tw.settingsModal.fpsHelp",
        "Runs scripts 60 times per second instead of 30. Most projects will not work properly with this enabled. You should try Interpolation with 60 FPS mode disabled if that is the case. {customFramerate}.",
        &[("customFramerate", "")],
    );
    let fps_help = fps_help_raw
        .trim_end()
        .trim_end_matches(" .")
        .trim_end_matches('.')
        .trim_end()
        .to_owned()
        + ".";
    [
        SettingText {
            label: rw_i18n::t("tw.settingsModal.fps", "60 FPS (Custom FPS)"),
            help: fps_help,
            slug: "custom-fps",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.interpolation", "Interpolation"),
            help: rw_i18n::t(
                "tw.settingsModal.interpolationHelp",
                "Makes projects appear smoother by interpolating sprite motion. Interpolation should not be used on 3D projects, raytracers, pen projects, and laggy projects as interpolation will make them run slower without making them appear smoother.",
            ),
            slug: "interpolation",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.highQualityPen", "High Quality Pen"),
            help: rw_i18n::t(
                "tw.settingsModal.highQualityPenHelp",
                "Allows pen projects to render at higher resolutions and disables some coordinate rounding in the editor. Not all projects benefit from this setting and it may impact performance.",
            ),
            slug: "high-quality-pen",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.warpTimer", "Warp Timer"),
            help: rw_i18n::t(
                "tw.settingsModal.warpTimerHelp",
                "Makes scripts check if they are stuck in a long or infinite loop and run at a low framerate instead of getting stuck until the loop finishes. This fixes most crashes but has a significant performance impact, so it's only enabled by default in the editor.",
            ),
            slug: "warp-timer",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.infiniteClones", "Infinite Clones"),
            help: rw_i18n::t(
                "tw.settingsModal.infiniteClonesHelp",
                "Disables Scratch's 300 clone limit.",
            ),
            slug: "infinite-clones",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.removeFencing", "Remove Fencing"),
            help: rw_i18n::t(
                "tw.settingsModal.removeFencingHelp",
                "Allows sprites to move offscreen, become as large or as small as they want, and makes touching blocks work offscreen.",
            ),
            slug: "remove-fencing",
        },
        SettingText {
            label: rw_i18n::t(
                "tw.settingsModal.removeMiscLimits",
                "Remove Miscellaneous Limits",
            ),
            help: rw_i18n::t(
                "tw.settingsModal.removeMiscLimitsHelp",
                "Removes sound effect limits and pen size limits.",
            ),
            slug: "remove-misc-limits",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.customStageSize", "Custom Stage Size:"),
            help: rw_i18n::t(
                "tw.settingsModal.customStageSizeHelp",
                "Changes the size of the Scratch stage from 480x360 to something else. Try 640x360 to make the stage widescreen. Very few projects will handle this properly.",
            ),
            slug: "custom-stage-size",
        },
        SettingText {
            label: rw_i18n::t("tw.settingsModal.disableCompiler", "Disable Compiler"),
            help: rw_i18n::t(
                "tw.settingsModal.disableCompilerHelp",
                "Disables the RustWarp compiler. You may want to enable this while editing projects so that scripts update immediately. Otherwise, you should never enable this.",
            ),
            slug: "disable-compiler",
        },
    ]
}

/// 設定モーダルを 1 フレーム描く。
pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    // カスタム FPS プロンプトの結果を反映する。
    if let Some(pending) = state.modals.settings.pending_framerate_prompt {
        if let Some(outcome) = state.modals.take_prompt_result_matching(pending) {
            if let Ok(fps) = outcome.value.trim().parse::<f32>()
                && fps.is_finite()
                && fps >= 0.0
            {
                state.modals.settings.framerate = fps;
                rt.send(Command::Raw {
                    method: "setFramerate".into(),
                    args_json: serde_json::to_string(&[fps]).unwrap_or_default(),
                });
            }
            state.modals.settings.pending_framerate_prompt = None;
        } else if !state.modals.is_open(ModalKind::Prompt) {
            // キャンセルされた
            state.modals.settings.pending_framerate_prompt = None;
        }
    }

    let pal = frame::palette(theme);
    // `ModalSpec::width` は枠の内側（`.body` の白い面）の幅。参考画像の外形は 758px で、
    // `.modal-content` の 4px ボーダーが外側に付く（`* { box-sizing: border-box }` は
    // `.modal-content *` にしか効かず、自身は content-box のまま）。`frame::modal` は
    // 与えられた幅にボーダー 8px を足して描くので、ここでは 8px を引いた 742 を渡す。
    // scratch-gui components/tw-settings-modal/settings-modal.css:5-7,
    // components/modal/modal.css:15-27
    let spec = frame::ModalSpec::new(rw_i18n::t("tw.settingsModal.title", "Advanced Settings"))
        .width(WIDTH - frame::BORDER * 2.0);
    let screen_h = ctx.content_rect().height();
    // `* { box-sizing: border-box }`（scratch-gui components/modal/modal.css:15-17）なので
    // `.body` の `max-height` は padding を含む外形の上限になる。
    // scratch-gui components/tw-settings-modal/settings-modal.css:13-24
    let max_body_height = if screen_h <= COMPACT_QUERY_HEIGHT {
        (screen_h - COMPACT_BODY_MAX_HEIGHT_OFFSET).max(BODY_MIN_HEIGHT)
    } else {
        (screen_h - BODY_MAX_HEIGHT_OFFSET).max(BODY_MIN_HEIGHT)
    };

    let close;
    let mut needs_framerate_prompt = false;
    {
        let settings = &mut state.modals.settings;
        let frame = frame::modal(ctx, theme, "settings-modal", &spec, |ui, body| {
            let content_width = body.width() - BODY_PAD_X * 2.0;
            let scroll_rect = Rect::from_min_size(body.min, vec2(body.width(), max_body_height));
            ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
                // Chromium はスクロール要素の端を白くフェードさせない。egui 既定の
                // 20px / 50% のフェードは本文下端の 20px（参考画像では `Danger Zone`
                // の行）を白く洗い流してしまうので切る。
                ui.spacing_mut().scroll.fade.strength = 0.0;
                egui::ScrollArea::vertical()
                    .max_height(max_body_height)
                    // Chromium の overlay スクロールバーはレイアウト幅を取らない
                    // （参考画像でも本文の右端は `.body` の padding box のまま）。
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add_space(BODY_PAD_Y);
                        // `.body { padding: 1.5rem 2.25rem }`: 左 36px のインセットを作り、
                        // 中身は 1 列に積む。
                        ui.horizontal_top(|ui| {
                            ui.add_space(BODY_PAD_X);
                            ui.vertical(|ui| {
                                ui.set_width(content_width);
                                let t = texts();
                                let mut wants_framerate_prompt = false;

                                header(
                                    ui,
                                    content_width,
                                    &pal,
                                    &rw_i18n::t("tw.settingsModal.featured", "Featured"),
                                );
                                wants_framerate_prompt |= boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    0,
                                    &t[0],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::Framerate,
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    1,
                                    &t[1],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::Interpolation,
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    2,
                                    &t[2],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::HighQualityPen,
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    3,
                                    &t[3],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::WarpTimer,
                                );

                                header(
                                    ui,
                                    content_width,
                                    &pal,
                                    &rw_i18n::t("tw.settingsModal.removeLimits", "Remove Limits"),
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    4,
                                    &t[4],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::InfiniteClones,
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    5,
                                    &t[5],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::RemoveFencing,
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    6,
                                    &t[6],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::RemoveLimits,
                                );

                                header(
                                    ui,
                                    content_width,
                                    &pal,
                                    &rw_i18n::t("tw.settingsModal.dangerZone", "Danger Zone"),
                                );

                                custom_stage_size(
                                    ui,
                                    content_width,
                                    settings,
                                    &t[7],
                                    &pal,
                                    theme,
                                    rt,
                                );
                                boolean_setting(
                                    ui,
                                    content_width,
                                    settings,
                                    8,
                                    &t[8],
                                    &pal,
                                    theme,
                                    rt,
                                    SettingKind::DisableCompiler,
                                );
                                store_project_options(ui, content_width, &pal, rt);

                                needs_framerate_prompt = wants_framerate_prompt;
                            });
                        });
                        ui.add_space(BODY_PAD_Y);
                    });
            });
        });
        close = frame.close;
    }

    if close {
        state.modals.close();
    }

    if needs_framerate_prompt {
        open_framerate_prompt(state, rt);
    }
}

#[derive(Clone, Copy)]
enum SettingKind {
    Framerate,
    Interpolation,
    HighQualityPen,
    WarpTimer,
    InfiniteClones,
    RemoveFencing,
    RemoveLimits,
    DisableCompiler,
}

fn value(settings: &SettingsState, kind: SettingKind) -> bool {
    match kind {
        SettingKind::Framerate => settings.framerate != 30.0,
        SettingKind::Interpolation => settings.interpolation,
        SettingKind::HighQualityPen => settings.high_quality_pen,
        SettingKind::WarpTimer => settings.warp_timer,
        SettingKind::InfiniteClones => settings.infinite_clones,
        SettingKind::RemoveFencing => settings.remove_fencing,
        SettingKind::RemoveLimits => settings.remove_misc_limits,
        SettingKind::DisableCompiler => settings.disable_compiler,
    }
}

fn set_value(settings: &mut SettingsState, kind: SettingKind, on: bool, rt: &mut dyn Runtime) {
    match kind {
        SettingKind::Framerate => {
            settings.framerate = if on { 60.0 } else { 30.0 };
            rt.send(Command::SetFramerate {
                fps: settings.framerate as u32,
            });
        }
        SettingKind::Interpolation => {
            settings.interpolation = on;
            rt.send(Command::SetInterpolation { enabled: on });
        }
        SettingKind::HighQualityPen => {
            settings.high_quality_pen = on;
            rt.send(Command::SetHighQualityPen { enabled: on });
        }
        SettingKind::WarpTimer => {
            settings.warp_timer = on;
            raw(
                rt,
                "setCompilerOptions",
                serde_json::json!([{ "warpTimer": on }]),
            );
        }
        SettingKind::InfiniteClones => {
            settings.infinite_clones = on;
            let max_clones = if on {
                serde_json::Value::Null
            } else {
                serde_json::json!(300)
            };
            raw(
                rt,
                "setRuntimeOptions",
                serde_json::json!([{ "maxClones": max_clones }]),
            );
        }
        SettingKind::RemoveFencing => {
            settings.remove_fencing = on;
            raw(
                rt,
                "setRuntimeOptions",
                serde_json::json!([{ "fencing": !on }]),
            );
        }
        SettingKind::RemoveLimits => {
            settings.remove_misc_limits = on;
            raw(
                rt,
                "setRuntimeOptions",
                serde_json::json!([{ "miscLimits": !on }]),
            );
        }
        SettingKind::DisableCompiler => {
            settings.disable_compiler = on;
            raw(
                rt,
                "setCompilerOptions",
                serde_json::json!([{ "enabled": !on }]),
            );
        }
    }
}

fn raw(rt: &mut dyn Runtime, method: &str, args: serde_json::Value) {
    rt.send(Command::Raw {
        method: method.into(),
        args_json: serde_json::to_string(&args).unwrap_or_default(),
    });
}

/// 本文のテキストを描く。HTML のテキストは不透明な面の上にあるので、Chromium は LCD
/// (subpixel) カバレッジで描く。`text::paint_opaque` で同じラスタライザを通し、使えない
/// 環境では通常のグレースケール描画へ落とす。
// Foreground inherits $ui-modal-foreground (scratch-gui components/modal/modal.css:13).
fn paint_text(
    ui: &Ui,
    position: egui::Pos2,
    layout: &text::TextLayout,
    color: Color32,
    background: Color32,
) {
    #[cfg(target_arch = "wasm32")]
    if text::paint_opaque(
        ui.ctx(),
        ui.painter(),
        Rect::from_min_size(position, layout.size),
        layout,
        color,
        background,
    )
    .is_some()
    {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = background;
    layout.paint(ui.painter(), position, color);
}

/// `.header` の 1 行: 太字の見出しと、その右へ伸びる 1px の破線。
///
/// `.header { display: flex; align-items: center; margin: 0.5rem 0 0 0; font-weight: bold }`、
/// `.divider { flex-grow: 1; margin-left: 1rem; border-top: 1px dashed $ui-tertiary }`
/// （scratch-gui components/tw-settings-modal/settings-modal.css:91-101）。
/// Chromium の `dashed` は 3px 塗り / 3px 空き。
fn header(ui: &mut Ui, width: f32, pal: &Palette, text: &str) {
    let rtl = rw_i18n::is_rtl();
    let style = TextStyle::gui(BODY_FONT_SIZE).bold();
    let galley = text::layout(ui.ctx(), text, style, Overflow::Visible);
    ui.add_space(HEADER_MARGIN_TOP);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size.y), Sense::hover());
    let ink_x = if rtl {
        rect.right() - galley.size.x
    } else {
        rect.left()
    };
    paint_text(
        ui,
        pos2(ink_x, rect.top()),
        &galley,
        pal.modal_foreground,
        pal.modal_background,
    );
    let y = rect.center().y.floor() + 0.5;
    let (start, end_x) = if rtl {
        (rect.left(), (ink_x - DIVIDER_MARGIN_LEFT).max(rect.left()))
    } else {
        (
            rect.left() + galley.size.x + DIVIDER_MARGIN_LEFT,
            rect.right(),
        )
    };
    let mut x = start;
    while x < end_x {
        let seg_end = (x + 3.0).min(end_x);
        ui.painter().line_segment(
            [pos2(x, y), pos2(seg_end, y)],
            Stroke::new(1.0, pal.ui_tertiary),
        );
        // 参考画像の破線は 3px 塗り / 2px 空き（周期 5px, y=195 で 385-387, 390-392, ...）。
        x += 5.0;
    }
}

/// `.setting` の角丸矩形を描き、その padding box を返す。
///
/// `.setting { padding: 0.5rem 1rem; margin: 0.25rem 0; border-radius: 4px }`。隣り合う
/// `.setting` の上下マージンは 4px に折りたたまれるので、呼び出し側は先に 4px だけ空ける
/// （scratch-gui components/tw-settings-modal/settings-modal.css:28-40）。
fn setting_box(
    ui: &mut Ui,
    width: f32,
    height: f32,
    active: bool,
    pal: &Palette,
) -> (Rect, Color32) {
    ui.add_space(SETTING_MARGIN_Y);
    let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let hovered = ui.rect_contains_pointer(row);
    let fill = if hovered {
        pal.badge_border // .setting:hover, .setting:focus-within { background: $badge-border }
    } else if active {
        pal.badge_background // .setting.active { background: $badge-background }
    } else {
        // scratch-gui components/tw-settings-modal/settings-modal.css:9-10
        pal.modal_background
    };
    ui.painter()
        .rect_filled(row, CornerRadius::same(SETTING_RADIUS), fill);
    (row.shrink2(vec2(SETTING_PAD_X, SETTING_PAD_Y)), fill)
}

fn help_icon_source(theme: &Theme) -> egui::ImageSource<'static> {
    const HELP_SVG: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/gui/components/tw-settings-modal/help-icon.svg"
    ));
    let color = theme.apply_filter_icon_black(Color32::BLACK);
    let hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
    let svg = HELP_SVG.replacen("<svg ", &format!("<svg fill=\"{hex}\" "), 1);
    egui::ImageSource::Bytes {
        uri: format!(
            "bytes://settings/help-icon-{:02x}{:02x}{:02x}.svg",
            color.r(),
            color.g(),
            color.b()
        )
        .into(),
        bytes: egui::load::Bytes::Shared(svg.into_bytes().into()),
    }
}

/// 本文中のリンク。色は `$link-color: #2255dd`
/// （scratch-gui lib/themes/gui/light.js:78）で、ホバー時に下線を引く。
fn paint_link(
    ui: &mut Ui,
    position: egui::Pos2,
    galley: &text::TextLayout,
    pal: &Palette,
    background: Color32,
    id: egui::Id,
) -> egui::Response {
    let rect = Rect::from_min_size(position, galley.size);
    paint_text(ui, position, galley, pal.link_color, background);
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        let y = (rect.bottom() - 1.0).floor() + 0.5;
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, pal.link_color),
        );
    }
    resp
}

/// `.label` の 1 行ぶんの配置。`display: flex; align-items: center` なので、18px の
/// チェックボックスと 16px のラベル、20px のヘルプアイコンが 32px の帯の中央に並ぶ。
/// `.checkbox { margin-right: 0.5rem }` と `.help-icon { margin-left: 0.5rem }`
/// （scratch-gui components/tw-settings-modal/settings-modal.css:42-47,60-72）。
fn label_row(label_rect: Rect, label_size: egui::Vec2, rtl: bool) -> (Rect, Rect, Rect) {
    let cy = label_rect.center().y;
    let content_w = CHECKBOX_SIZE + CHECKBOX_MARGIN + label_size.x;
    let check = Rect::from_min_size(
        pos2(
            if rtl {
                label_rect.right() - content_w
            } else {
                label_rect.left()
            },
            cy - CHECKBOX_SIZE * 0.5,
        ),
        egui::Vec2::splat(CHECKBOX_SIZE),
    );
    let label = Rect::from_min_size(
        pos2(
            if rtl {
                label_rect.right() - label_size.x
            } else {
                check.right() + CHECKBOX_MARGIN
            },
            cy - label_size.y * 0.5,
        ),
        label_size,
    );
    let help = Rect::from_min_size(
        pos2(
            if rtl {
                check.left() - HELP_ICON_MARGIN - HELP_ICON_SIZE
            } else {
                label.right() + HELP_ICON_MARGIN
            },
            cy - HELP_ICON_SIZE * 0.5,
        ),
        egui::Vec2::splat(HELP_ICON_SIZE),
    );
    (check, label, help)
}

/// `.detail` の中身。ヘルプ本文のあとに、インラインで `{' '}<a>Learn more.</a>` が続き、
/// カスタム FPS だけは本文の `{customFramerate}` の位置にリンクが入る
/// （scratch-gui components/tw-settings-modal/settings-modal.jsx:31-38,168-201）。
///
/// 位置は `.detail` ブロックの左上からの相対座標で持つ（行の確保後に絶対座標が決まるため）。
struct Detail {
    help: text::TextLayout,
    extra: Option<(text::TextLayout, egui::Pos2)>,
    learn: (text::TextLayout, egui::Pos2),
    /// `.detail` ブロックの高さ。
    height: f32,
}

struct DetailPaint {
    extra_clicked: bool,
    learn_clicked: bool,
}

impl Detail {
    fn new(ctx: &egui::Context, width: f32, help: &str, extra: Option<&str>, learn: &str) -> Self {
        let style = TextStyle::gui(BODY_FONT_SIZE);
        let space = text::measure_width(ctx, " ", style);
        let help = text::layout(ctx, help, style, Overflow::Wrap(width));
        // 続きのテキストは最終行のインライン位置から始まる。
        let (mut cursor_x, mut line_top, mut line_height) = help
            .lines
            .last()
            .map_or((0.0, 0.0, help.line_height), |line| {
                (line.width, help.size.y - line.height, line.height)
            });
        let mut bottom = help.size.y;
        let mut place = |value: &str| {
            let galley = text::layout(ctx, value, style, Overflow::Visible);
            let mut x = cursor_x + space;
            // 行に収まらなければ次の行頭へ回る。
            if cursor_x > 0.0 && x + galley.size.x > width + 0.01 {
                line_top += line_height;
                x = 0.0;
                bottom += line_height;
            }
            let position = pos2(x, line_top);
            cursor_x = x + galley.size.x;
            line_height = line_height.max(galley.size.y);
            bottom = bottom.max(line_top + line_height);
            (galley, position)
        };
        let extra = match extra {
            Some(value) => Some(place(value)),
            None => None,
        };
        let learn = place(learn);
        Self {
            help,
            extra,
            learn,
            height: bottom,
        }
    }

    /// ブロックを `origin.x` を左端、`top` を上端として描く。
    fn paint(
        &self,
        ui: &mut Ui,
        origin: egui::Pos2,
        top: f32,
        pal: &Palette,
        background: Color32,
        extra_id: egui::Id,
        learn_id: egui::Id,
    ) -> DetailPaint {
        let at = |offset: egui::Pos2| pos2(origin.x + offset.x, top + offset.y);
        paint_text(
            ui,
            pos2(origin.x, top),
            &self.help,
            pal.modal_foreground,
            background,
        );
        let extra_clicked = self.extra.as_ref().is_some_and(|(galley, offset)| {
            paint_link(ui, at(*offset), galley, pal, background, extra_id).clicked()
        });
        let learn_clicked = paint_link(
            ui,
            at(self.learn.1),
            &self.learn.0,
            pal,
            background,
            learn_id,
        )
        .clicked();
        DetailPaint {
            extra_clicked,
            learn_clicked,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn boolean_setting(
    ui: &mut Ui,
    width: f32,
    settings: &mut SettingsState,
    index: usize,
    text: &SettingText,
    pal: &Palette,
    theme: &Theme,
    rt: &mut dyn Runtime,
    kind: SettingKind,
) -> bool {
    let rtl = rw_i18n::is_rtl();
    let on = value(settings, kind);
    let help_open = settings.help_open[index];
    let inner_w = (width - SETTING_PAD_X * 2.0).max(80.0);
    // ラベルは 1 行に収まる幅で折り返す（`.setting` の padding box が上限）。
    let max_label_w =
        (inner_w - CHECKBOX_SIZE - CHECKBOX_MARGIN - HELP_ICON_MARGIN - HELP_ICON_SIZE).max(60.0);
    let label_galley = text::layout(
        ui.ctx(),
        &text.label,
        TextStyle::gui(BODY_FONT_SIZE),
        Overflow::Wrap(max_label_w),
    );
    let header_h = label_galley.size.y.max(LABEL_HEIGHT);

    // カスタム FPS は本文の `{customFramerate}` の位置にリンクを差し込む。英語の文面では
    // プレースホルダが文末にあるので、本文のあとにリンクが続く
    // （scratch-gui components/tw-settings-modal/settings-modal.jsx:168-201）。
    let fps_extra = (index == 0).then(|| {
        rw_i18n::t(
            "tw.settingsModal.fpsHelp.customFramerate",
            "Click to use a framerate other than 30 or 60",
        )
    });
    let help_body = match fps_extra.as_deref() {
        Some(extra) => text.help.replacen(extra, "", 1).trim_end().to_owned(),
        None => text.help.clone(),
    };
    let learn_label = rw_i18n::t("gui.alerts.cloudInfoLearnMore", "Learn more.");

    // `.detail` は行の確保前に高さだけ測る（`row_height` に含めるため）。
    let detail = help_open.then(|| {
        Detail::new(
            ui.ctx(),
            inner_w,
            &help_body,
            fps_extra.as_deref(),
            &learn_label,
        )
    });
    let detail_height = detail.as_ref().map_or(0.0, |detail| detail.height);
    let row_height = SETTING_PAD_Y * 2.0 + header_h + detail_height;
    let (content, background) = setting_box(ui, width, row_height, on, pal);
    let label_rect = Rect::from_min_size(content.min, vec2(inner_w, header_h));
    let (check, label_rect, help_rect) = label_row(label_rect, label_galley.size, rtl);
    let hit = Rect::from_min_max(
        pos2(check.left(), label_rect.top()),
        pos2(label_rect.right().max(check.right()), label_rect.bottom()),
    );
    let mut clicked = ui
        .interact(hit, ui.scope_id().with(("setting", index)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    if frame::checkbox(ui, check, on, pal, &format!("setting-check-{index}")) {
        clicked = true;
    }
    paint_text(
        ui,
        label_rect.min,
        &label_galley,
        pal.modal_foreground,
        background,
    );
    egui::Image::new(help_icon_source(theme)).paint_at(ui, help_rect);
    let help_resp = ui
        .interact(
            help_rect,
            ui.scope_id().with(("setting-help", index)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(rw_i18n::t("tw.settingsModal.help", "Click for help"));
    if help_resp.clicked() {
        settings.help_open[index] = !settings.help_open[index];
    }

    let mut wants_framerate_prompt = false;
    if let Some(detail) = &detail {
        let painted = detail.paint(
            ui,
            content.min,
            label_rect.bottom(),
            pal,
            background,
            ui.scope_id().with(("custom-fps-link", index)),
            ui.scope_id().with(("learn-more", index)),
        );
        wants_framerate_prompt |= painted.extra_clicked;
        if painted.learn_clicked {
            open_url(rt, &format!("https://docs.turbowarp.org/{}", text.slug));
        }
    }

    if clicked {
        let next = !on;
        if next {
            settings.help_open[index] = true;
        }
        set_value(settings, kind, next, rt);
    }
    wants_framerate_prompt
}

fn open_url(rt: &mut dyn Runtime, url: &str) {
    rt.send(Command::Raw {
        method: "openURL".into(),
        args_json: serde_json::to_string(&[url]).unwrap_or_default(),
    });
}

/// `CustomStageSize`（scratch-gui components/tw-settings-modal/settings-modal.jsx:311-372）。
///
/// `.label` は 32px の 1 行で、`Custom Stage Size:` のテキスト、80px の数値入力、`×`、
/// 80px の数値入力、ヘルプアイコンが左から並ぶ。`.custom-stage-size > *` の
/// `margin-right: 0.5rem` が各要素の後ろに 8px を足し、ヘルプアイコンの `margin-left: 0.5rem`
/// と合わせて最後の入力との間は 16px になる
/// （scratch-gui components/tw-settings-modal/settings-modal.css:64-72,81-89）。
fn custom_stage_size(
    ui: &mut Ui,
    width: f32,
    settings: &mut SettingsState,
    text: &SettingText,
    pal: &Palette,
    theme: &Theme,
    rt: &mut dyn Runtime,
) {
    let rtl = rw_i18n::is_rtl();
    let on = settings.custom_stage_size_enabled();
    let help_open = settings.help_open[7];
    let inner_w = (width - SETTING_PAD_X * 2.0).max(80.0);
    let label_galley = text::layout(
        ui.ctx(),
        &text.label,
        TextStyle::gui(BODY_FONT_SIZE),
        Overflow::Visible,
    );
    let times_galley = text::layout(
        ui.ctx(),
        "×",
        TextStyle::gui(BODY_FONT_SIZE),
        Overflow::Visible,
    );
    let controls_w = label_galley.size.x
        + STAGE_CONTROL_GAP
        + STAGE_INPUT_WIDTH
        + STAGE_CONTROL_GAP
        + times_galley.size.x
        + STAGE_CONTROL_GAP
        + STAGE_INPUT_WIDTH
        + STAGE_CONTROL_GAP
        + HELP_ICON_MARGIN
        + HELP_ICON_SIZE;
    let wrap_controls = controls_w > inner_w;
    let header_h = if wrap_controls {
        LABEL_HEIGHT + INPUT_HEIGHT + STAGE_CONTROL_GAP
    } else {
        LABEL_HEIGHT
    };
    let learn_label = rw_i18n::t("gui.alerts.cloudInfoLearnMore", "Learn more.");
    let detail = help_open.then(|| Detail::new(ui.ctx(), inner_w, &text.help, None, &learn_label));
    let detail_height = detail.as_ref().map_or(0.0, |detail| detail.height);
    let warning = settings.stage_width >= 1000 || settings.stage_height >= 1000;
    let warning_msg = rw_i18n::t(
        "tw.settingsModal.largeStageWarning",
        "Using a custom stage size this large is not recommended! Instead, use a lower size with the same aspect ratio and let fullscreen mode upscale it to match the user's display.",
    );
    // `.warning` は `.setting` の内側のブロックなので、親の padding 16px の内側にさらに
    // `padding: 0.5rem 1rem` が入る（scratch-gui
    // components/tw-settings-modal/settings-modal.css:123-131）。
    let warning_inner_w = (inner_w - SETTING_PAD_X * 2.0).max(60.0);
    let warning_galley = warning.then(|| {
        text::layout(
            ui.ctx(),
            &warning_msg,
            TextStyle::gui(BODY_FONT_SIZE).line_height(PARAGRAPH_LINE_HEIGHT),
            Overflow::Wrap(warning_inner_w),
        )
    });
    let warning_height = warning_galley.as_ref().map_or(0.0, |g| {
        g.size.y + SETTING_PAD_Y * 2.0 + SETTING_MARGIN_Y * 2.0
    });
    let row_height = SETTING_PAD_Y * 2.0 + header_h + detail_height + warning_height;
    let (content, background) = setting_box(ui, width, row_height, on, pal);
    let label_rect = Rect::from_min_size(content.min, vec2(inner_w, header_h));
    let controls_cy = if wrap_controls {
        label_rect.top() + LABEL_HEIGHT + INPUT_HEIGHT * 0.5
    } else {
        label_rect.center().y
    };
    let label_y = if wrap_controls {
        label_rect.top() + (LABEL_HEIGHT - label_galley.size.y) * 0.5
    } else {
        label_rect.center().y - label_galley.size.y * 0.5
    };
    let label_x = if rtl {
        label_rect.right() - label_galley.size.x
    } else {
        label_rect.left()
    };
    paint_text(
        ui,
        pos2(label_x, label_y),
        &label_galley,
        pal.modal_foreground,
        background,
    );

    let mut x = if wrap_controls || rtl {
        label_rect.left()
    } else {
        label_x + label_galley.size.x + STAGE_CONTROL_GAP
    };
    let width_rect = Rect::from_min_size(
        pos2(x, controls_cy - INPUT_HEIGHT * 0.5),
        vec2(STAGE_INPUT_WIDTH, INPUT_HEIGHT),
    );
    let width_commit = stage_size_input(
        ui,
        width_rect,
        &mut settings.stage_width_text,
        pal,
        "stage-width-input",
    );
    x += STAGE_INPUT_WIDTH + STAGE_CONTROL_GAP;
    text::paint_aligned(
        ui.painter(),
        pos2(x, controls_cy),
        Align2::LEFT_CENTER,
        "×",
        TextStyle::gui(BODY_FONT_SIZE),
        pal.modal_foreground,
    );
    x += times_galley.size.x + STAGE_CONTROL_GAP;
    let height_rect = Rect::from_min_size(
        pos2(x, controls_cy - INPUT_HEIGHT * 0.5),
        vec2(STAGE_INPUT_WIDTH, INPUT_HEIGHT),
    );
    let height_commit = stage_size_input(
        ui,
        height_rect,
        &mut settings.stage_height_text,
        pal,
        "stage-height-input",
    );
    x += STAGE_INPUT_WIDTH + STAGE_CONTROL_GAP + HELP_ICON_MARGIN;

    if width_commit || height_commit {
        let was_custom = settings.custom_stage_size_enabled();
        if let Ok(value) = settings.stage_width_text.trim().parse::<i32>() {
            settings.stage_width = value.clamp(0, 1024);
        }
        if let Ok(value) = settings.stage_height_text.trim().parse::<i32>() {
            settings.stage_height = value.clamp(0, 1024);
        }
        settings.stage_width_text = settings.stage_width.to_string();
        settings.stage_height_text = settings.stage_height.to_string();
        if !was_custom && settings.custom_stage_size_enabled() {
            settings.help_open[7] = true;
        }
        send_stage_size(settings, rt);
    }
    let help_rect = Rect::from_min_size(
        pos2(x, controls_cy - HELP_ICON_SIZE * 0.5),
        egui::Vec2::splat(HELP_ICON_SIZE),
    );
    egui::Image::new(help_icon_source(theme)).paint_at(ui, help_rect);
    let help_resp = ui
        .interact(
            help_rect,
            ui.scope_id().with("stage-size-help"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(rw_i18n::t("tw.settingsModal.help", "Click for help"));
    if help_resp.clicked() {
        settings.help_open[7] = !settings.help_open[7];
    }

    let mut bottom = label_rect.bottom();
    if let Some(detail) = &detail {
        let painted = detail.paint(
            ui,
            content.min,
            bottom,
            pal,
            background,
            ui.scope_id().with("stage-fps-link"),
            ui.scope_id().with("stage-learn-more"),
        );
        if painted.learn_clicked {
            open_url(rt, &format!("https://docs.turbowarp.org/{}", text.slug));
        }
        bottom += detail.height;
    }

    if let Some(warning_galley) = warning_galley {
        let warning_rect = Rect::from_min_size(
            pos2(content.left() + SETTING_PAD_X, bottom + SETTING_MARGIN_Y),
            vec2(warning_inner_w, warning_galley.size.y + SETTING_PAD_Y * 2.0),
        );
        ui.painter()
            .rect_filled(warning_rect, CornerRadius::same(SETTING_RADIUS), WARNING_BG);
        paint_text(
            ui,
            pos2(
                warning_rect.left() + SETTING_PAD_X,
                warning_rect.top() + SETTING_PAD_Y,
            ),
            &warning_galley,
            WARNING_TEXT,
            WARNING_BG,
        );
    }
}

fn send_stage_size(settings: &SettingsState, rt: &mut dyn Runtime) {
    rt.send(Command::SetStageSize {
        width: settings.stage_width.max(1) as u32,
        height: settings.stage_height.max(1) as u32,
    });
}

/// `components/forms/input.css` の丸い数値入力。Enter / フォーカス喪失で確定する。
///
/// 入力は `rect` に固定して描き、親 `Ui` のレイアウトカーソルを動かさない。
/// `TextInput::unframed` は内部で `scope_builder` を使ってカーソルを進めるため、親に
/// 直接足すと次の設定ボックスが入力の下端 + 4px から始まり、開いているヘルプ
/// （`.detail` ブロック）の上に重なってしまう。カーソルを進めるのは
/// [`setting_box`] の `allocate_exact_size` だけにする。
fn stage_size_input(ui: &mut Ui, rect: Rect, text: &mut String, pal: &Palette, id: &str) -> bool {
    ui.painter().rect(
        rect,
        CornerRadius::same(INPUT_RADIUS),
        pal.input_background,
        Stroke::new(1.0, pal.ui_black_transparent),
        StrokeKind::Inside,
    );
    // `new_child` は親のカーソルを進めない（egui-0.37.0 `Ui::new_child` の doc コメント）。
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let resp = child.add(
        TextInput::unframed(
            text,
            rect.shrink2(vec2(INPUT_PAD_X, 0.0)),
            TextStyle::gui(INPUT_FONT_SIZE).bold(),
            pal.modal_foreground,
        )
        .id(egui::Id::unique(id))
        .centered(true),
    );
    resp.lost_focus()
}

/// `StoreProjectOptions`（scratch-gui components/tw-settings-modal/settings-modal.jsx:383-412）。
fn store_project_options(ui: &mut Ui, width: f32, pal: &Palette, rt: &mut dyn Runtime) {
    let rtl = rw_i18n::is_rtl();
    let inner_w = (width - SETTING_PAD_X * 2.0).max(80.0);
    let label = rw_i18n::t(
        "tw.settingsModal.storeProjectOptions",
        "Store settings in project",
    );
    let btn_style = TextStyle::gui(BUTTON_FONT_SIZE).bold();
    let btn_galley = text::layout(ui.ctx(), &label, btn_style, Overflow::Visible);
    let btn_w = (btn_galley.size.x + BUTTON_PAD_X * 2.0).min(inner_w);
    let help_text = rw_i18n::t(
        "tw.settingsModal.storeProjectOptionsHelp",
        "Stores the selected settings in the project so they will be automatically applied when RustWarp loads this project. Warp timer and disable compiler will not be saved.",
    );
    let help_galley = text::layout(
        ui.ctx(),
        &help_text,
        TextStyle::gui(BODY_FONT_SIZE).line_height(PARAGRAPH_LINE_HEIGHT),
        Overflow::Wrap(inner_w),
    );
    // `<div className={styles.setting}><div><button/><p/></div></div>`: `.setting` の
    // padding の内側で button の下に `<p>`（上下 1em マージン）が続く。
    let btn_h = btn_galley.size.y + BUTTON_PAD_Y * 2.0;
    let row_h = SETTING_PAD_Y * 2.0 + btn_h + PARAGRAPH_MARGIN * 2.0 + help_galley.size.y;
    let (content, background) = setting_box(ui, width, row_h, false, pal);
    let btn_x = if rtl {
        content.right() - btn_w
    } else {
        content.left()
    };
    let button = Rect::from_min_size(pos2(btn_x, content.top()), vec2(btn_w, btn_h));
    let resp = ui
        .interact(
            button,
            ui.scope_id().with("store-project-options"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(
        button,
        CornerRadius::same(SETTING_RADIUS),
        pal.looks_secondary,
    );
    text::paint_aligned(
        ui.painter(),
        button.center(),
        Align2::CENTER_CENTER,
        &label,
        btn_style,
        Color32::WHITE,
    );
    if resp.clicked() {
        raw(rt, "storeProjectOptions", serde_json::json!([]));
    }
    let help_x = if rtl {
        content.right() - help_galley.size.x
    } else {
        content.left()
    };
    paint_text(
        ui,
        pos2(help_x, button.bottom() + PARAGRAPH_MARGIN),
        &help_galley,
        pal.modal_foreground,
        background,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The custom-stage-size inputs must not move the parent `Ui`'s layout cursor.
    ///
    /// `.custom-stage-size` is a single flex row inside the `.setting` box
    /// (scratch-gui components/tw-settings-modal/settings-modal.jsx:311-372), so the following
    /// `.setting` starts after the whole row, including the `.detail` help block that the
    /// `?` icon reveals. A `TextInput` added straight to the row's `Ui` advances the cursor to
    /// the input's bottom, which put the next `.setting` 4px (`margin: 0.25rem 0`) below the
    /// input and painted it over the description.
    #[test]
    fn stage_size_inputs_do_not_advance_the_row_cursor() {
        let ctx = egui::Context::default();
        let theme = Theme::default();
        theme.install(&ctx);
        let pal = frame::palette(&theme);
        let mut width_text = String::from("480");
        let mut height_text = String::from("360");
        let mut cursors: Option<(Rect, Rect)> = None;
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0))),
                ..Default::default()
            },
            |ui| {
                let before = ui.cursor();
                let width =
                    Rect::from_min_size(egui::Pos2::ZERO, vec2(STAGE_INPUT_WIDTH, INPUT_HEIGHT));
                stage_size_input(ui, width, &mut width_text, &pal, "stage-width-input");
                stage_size_input(
                    ui,
                    width.translate(vec2(STAGE_INPUT_WIDTH + STAGE_CONTROL_GAP, 0.0)),
                    &mut height_text,
                    &pal,
                    "stage-height-input",
                );
                cursors = Some((before, ui.cursor()));
            },
        )
        .drop_without_applying_deltas();

        let (before, after) = cursors.expect("one frame");
        assert_eq!(
            before, after,
            "the inputs must leave the parent's layout cursor untouched"
        );
    }
}

/// 「カスタム FPS」リンクから呼ぶ。プロンプトを開く。
pub fn open_framerate_prompt(state: &mut AppState, rt: &mut dyn Runtime) {
    let _ = rt;
    let default = format!("{}", state.modals.settings.framerate);
    let id = state.modals.request_prompt(rw_core::PromptRequest::text(
        0,
        rw_i18n::t("tw.settingsModal.title", "Advanced Settings"),
        rw_i18n::t("tw.menuBar.newFramerate", "New framerate:"),
        default,
    ));
    state.modals.settings.pending_framerate_prompt = Some(id);
}
