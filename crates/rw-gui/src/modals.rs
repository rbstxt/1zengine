//! モーダル・ライブラリ・設定・プロンプト・アラート・ローダー。
//!
//! 見た目は `reference/scratch-gui/src/components/{modal,library,library-item,tag-button,
//! tw-settings-modal,prompt,alerts,loader,tw-custom-extension-modal,tw-restore-point-modal}` と
//! `containers/*-library.jsx` の CSS / JSX を 1:1 で写している（1rem = 16px）。
//!
//! # 他のクレートから使う API
//!
//! 状態は `rw_core::AppState::modals`（[`rw_core::Modals`]）に置いてある。UI を描くのは
//! `rw-app` が毎フレーム呼ぶ [`show`] だけ。
//!
//! ```ignore
//! // ライブラリを開く
//! rw_gui::modals::open_library(&mut state, LibraryKind::Sprite);
//! // 変数名プロンプトを開き、結果を後で受け取る
//! let id = rw_gui::modals::prompt(&mut state, PromptRequest::variable(0, "New Variable", "Variable name"));
//! if let Some(result) = state.modals.take_prompt_result_matching(id) { /* … */ }
//! // アラート
//! state.modals.alert(Alert::warn("Could not save"));
//! ```
//!
//! Runtime commands are documented in docs/bridge.md.

mod alerts;
mod connection;
pub mod crash_message;
mod custom_extension;
pub mod data;
mod dialogs;
mod extension_gallery;
mod fonts;
pub mod frame;
pub mod stage_recording;
mod library;
pub mod loader;
pub mod project_load_error;
mod prompt;
mod security_manager;
mod settings;
mod sound_recorder;
mod unknown_platform;

use rw_bridge::Runtime;
use rw_core::{AppState, LibraryKind, ModalKind, PromptRequest};
use rw_theme::Theme;

// rw-app の install_image_loaders が https:// のサムネイルを読めるよう、
// このクレートで egui_extras の `http` feature を有効にしている。
use egui_extras as _;

pub use alerts::localized_message as localized_alert_message;
pub use connection::{is_hardware_extension, open_for_extension as open_connection_modal};
pub use dialogs::open_about;
pub use library::variable_prompt_command;
pub use settings::open_framerate_prompt;

/// モーダルを開く（他クレート向けの入口）。
pub fn open(state: &mut AppState, kind: ModalKind) {
    state.modals.open(kind);
}

/// ライブラリを開く。検索・タグ・ホバー状態はリセットされる。
pub fn open_library(state: &mut AppState, kind: LibraryKind) {
    state.modals.open_library(kind);
}

/// 最前面のモーダルを閉じる。
pub fn close(state: &mut AppState) {
    state.modals.close();
}

/// プロンプトを開き、割り当てた ID を返す。
pub fn prompt(state: &mut AppState, request: PromptRequest) -> u64 {
    state.modals.request_prompt(request)
}

/// 毎フレーム呼ぶ。アラート → ローダー → モーダル（下から上）の順に描く。
pub fn show(ctx: &egui::Context, state: &mut AppState, rt: &mut dyn Runtime, theme: &Theme) {
    #[cfg(not(target_arch = "wasm32"))]
    open_debug_modal_if_requested(state);
    alerts::show(ctx, state, rt, theme);
    // scratch-gui components/gui/gui.jsx:211-218,248-256 and
    // components/stage-wrapper/stage-wrapper.jsx:54-56.
    if (!state.player_only && !state.embedded) || state.fullscreen {
        loader::show(ctx, state, theme);
    }

    for kind in state.modals.stack() {
        match kind {
            ModalKind::Library(library_kind) => library::show(ctx, state, rt, theme, library_kind),
            ModalKind::SoundRecorder => sound_recorder::show(ctx, state, rt, theme),
            ModalKind::Settings => settings::show(ctx, state, rt, theme),
            ModalKind::Prompt => prompt::show(ctx, state, rt, theme),
            ModalKind::CustomExtension => custom_extension::show(ctx, state, rt, theme),
            ModalKind::SecurityManager => security_manager::show(ctx, state, rt, theme),
            ModalKind::UnknownPlatform => unknown_platform::show(ctx, state, rt, theme),
            ModalKind::Fonts => fonts::show(ctx, state, rt, theme),
            ModalKind::Connection => connection::show(ctx, state, rt, theme),
            ModalKind::Confirm
            | ModalKind::RestorePoints
            | ModalKind::InvalidProject
            | ModalKind::About
            | ModalKind::Username => dialogs::show(ctx, state, rt, theme, kind),
        }
    }
}

/// 開発用: 環境変数 `RUSTWARP_MODAL` で指定したモーダルを起動時に開く。
/// 通常起動（未設定）では何もしない。
#[cfg(not(target_arch = "wasm32"))]
fn open_debug_modal_if_requested(state: &mut AppState) {
    {
        use std::sync::OnceLock;
        static REQUESTED: OnceLock<String> = OnceLock::new();
        let requested =
            REQUESTED.get_or_init(|| std::env::var("RUSTWARP_MODAL").unwrap_or_default());
        if requested.is_empty() {
            return;
        }
        if state.modals.any_modal_open() || state.modals.loader.visible {
            return;
        }
        match requested.as_str() {
            "sprites" => open_library(state, LibraryKind::Sprite),
            "costumes" => open_library(state, LibraryKind::Costume),
            "backdrops" => open_library(state, LibraryKind::Backdrop),
            "sounds" => open_library(state, LibraryKind::Sound),
            "extensions" => open_library(state, LibraryKind::Extension),
            "settings" => open(state, ModalKind::Settings),
            "prompt" => {
                let mut request = PromptRequest::variable(
                    0,
                    rw_i18n::t("gui.gui.newVariable", "New Variable"),
                    rw_i18n::t("gui.gui.variableName", "Variable name"),
                );
                request.kind = rw_core::PromptKind::Variable {
                    show_variable_options: true,
                    is_stage: false,
                    show_list_message: false,
                    show_cloud_option: true,
                    can_add_cloud_variable: true,
                    is_adding_cloud_variable_scratch_safe: true,
                };
                prompt(state, request);
            }
            "custom" => open(state, ModalKind::CustomExtension),
            "about" => open(state, ModalKind::About),
            "invalid" => state
                .modals
                .show_invalid_project("Corrupted zip: unexpected end of file"),
            "restore" => {
                state.modals.restore_points.points = vec![
                    rw_core::RestorePoint {
                        id: 1,
                        label: "Project".into(),
                        size_bytes: 1_240_000,
                        created: 1_764_267_843,
                        asset_count: 12,
                    },
                    rw_core::RestorePoint {
                        id: 2,
                        label: "Project".into(),
                        size_bytes: 1_190_000,
                        created: 1_764_267_543,
                        asset_count: 11,
                    },
                ];
                state.modals.restore_points.total_size = 1_300_000;
                open(state, ModalKind::RestorePoints);
            }
            "confirm" => {
                state.modals.request_confirm(rw_core::ConfirmRequest {
                    id: 0,
                    title: "Are you sure?".into(),
                    message: "This extension is incompatible with Scratch. Projects made with it cannot be uploaded to the Scratch website. Are you sure you want to enable it?".into(),
                    confirm_label: "OK".into(),
                    danger: true,
                });
            }
            "alerts" => {
                use std::sync::atomic::{AtomicBool, Ordering};
                static ALERTS_OPENED: AtomicBool = AtomicBool::new(false);
                if !ALERTS_OPENED.swap(true, Ordering::Relaxed) {
                    state
                        .modals
                        .alert(rw_core::Alert::warn("Could not save the project."));
                    state
                        .modals
                        .alert(rw_core::Alert::success("Project saved."));
                }
            }
            "loader" => {
                state.modals.show_loader(
                    rw_core::LoaderTitle::LoadingProject,
                    "Downloading assets (3/12) …",
                    0.25,
                );
            }
            _ => {}
        }
    }
}

pub(crate) fn paint_spinner(
    painter: &egui::Painter,
    center: egui::Pos2,
    diameter: f32,
    track: egui::Color32,
    highlight: egui::Color32,
) {
    // `.spinner` is a content box plus a `border-width: .1875rem` (3px) ring
    // (scratch-gui components/spinner/spinner.css:4-14,33-37 for `.small`), so `diameter`
    // is the outer edge of the track and the ring covers the outer 3px. `.spinner::after`
    // (spinner.css:24-31) is the same 3px border, offset by -3px, so the highlight band
    // is the same ring.
    let ring_width = 3.0;
    let outer_radius = diameter / 2.0;
    let ring_radius = (outer_radius - ring_width / 2.0).max(0.0);
    // epaint strokes a circle *outside* its path (`PathStroke::from(stroke).outside()`,
    // epaint-0.37.0/src/tessellator.rs `CircleShape`), so the track path is the ring's
    // inner edge; a centred path would grow the ring by one stroke width (the menu-bar
    // spinner measured 18px instead of 14px).
    let track_radius = (ring_radius - ring_width / 2.0).max(0.0);
    painter.circle_stroke(
        center,
        track_radius,
        egui::Stroke::new(ring_width, track),
    );
    let time = painter.ctx().input(|i| i.time);
    let start = -3.0 * std::f32::consts::FRAC_PI_4
        + spinner_rotation(time) * std::f32::consts::TAU;
    let arc: Vec<_> = (0..=16)
        .map(|step| {
            let angle = start + std::f32::consts::FRAC_PI_2 * (step as f32 / 16.0);
            center + egui::Vec2::angled(angle) * ring_radius
        })
        .collect();
    painter.add(egui::Shape::line(
        arc,
        egui::Stroke::new(ring_width, highlight),
    ));
    painter.ctx().request_repaint();
}

fn spinner_rotation(time: f64) -> f32 {
    // scratch-gui components/spinner/spinner.css:24-30,53-61.
    // Invert the cubic Bézier's x coordinate to obtain its y at the elapsed fraction.
    let progress = (time.rem_euclid(1.5) / 1.5) as f32;
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..16 {
        let t = (low + high) / 2.0;
        let x = 1.2 * t * (1.0 - t) + t * t * t;
        if x < progress {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) / 2.0;
    0.3 * t * (1.0 - t).powi(2) + 3.0 * t * t * (1.0 - t) + t * t * t
}

#[cfg(test)]
mod spinner_tests {
    use super::spinner_rotation;

    #[test]
    fn spinner_advances_and_repeats_at_the_css_period() {
        assert!(spinner_rotation(0.15) < spinner_rotation(0.40));
        assert!(spinner_rotation(0.75) > 0.5);
        assert!((spinner_rotation(0.40) - spinner_rotation(1.90)).abs() < 0.001);
    }
}
