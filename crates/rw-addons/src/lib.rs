//! TurboWarp addon settings and Rust editor hooks.

pub mod blocks;
pub mod catalog;
pub mod debugger;
pub mod folders;
mod locales;
pub mod paint;
mod perf;
mod platform;
pub mod runtime;
mod settings;
mod settings_ui;
pub mod stage;
pub mod switches;
pub mod theme;
pub mod variable_manager;

use std::collections::BTreeSet;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
fn settings_route() -> egui::Id {
    egui::Id::unique("rw-addon-settings-route")
}

use rw_bridge::Runtime;
use rw_core::AppState;
use serde_json::Value;

pub use settings::{Capabilities, SettingChange, SettingsError, SettingsStore};

use platform::Platform;
use runtime::RuntimeState;

/// Page heading used by the addon settings document.
pub fn settings_title(locale: &str) -> &'static str {
    let mut messages = locales::Locale::default();
    messages.set(locale);
    messages.label("title")
}

pub struct Addons {
    desired: SettingsStore,
    active: Arc<SettingsStore>,
    platform: Platform,
    reload_required: bool,
    dirty: BTreeSet<String>,
    runtime: RuntimeState,
    blocks: blocks::BlockAddons,
    paint: paint::PaintAddons,
    stage: stage::StageAddons,
    variables: variable_manager::VariableManager,
    page: settings_ui::SettingsPage,
    last_editor_tab: Option<usize>,
    /// Last value of `tw-disable-cloud-variables` seen by `take_cloud_off_pending`.
    cloud_off_applied: bool,
}

impl Default for Addons {
    fn default() -> Self {
        let mut platform = Platform::new();
        let desired = platform.load();
        let active = Arc::new(desired.active_copy());
        Self {
            desired,
            active,
            platform,
            reload_required: false,
            page: settings_ui::SettingsPage::default(),
            last_editor_tab: None,
            cloud_off_applied: false,
            dirty: BTreeSet::new(),
            blocks: blocks::BlockAddons::default(),
            paint: paint::PaintAddons::default(),
            stage: stage::StageAddons::default(),
            variables: variable_manager::VariableManager::default(),
            runtime: RuntimeState {
                volume: 1.0,
                ..RuntimeState::default()
            },
        }
    }
}

impl Addons {
    pub fn settings(&self) -> &SettingsStore {
        &self.desired
    }

    pub fn settings_mut(&mut self) -> &mut SettingsStore {
        &mut self.desired
    }

    pub fn active(&self) -> &SettingsStore {
        &self.active
    }

    /// The active settings for editor components in the current egui frame.
    pub fn settings_for(ctx: &egui::Context) -> Option<Arc<SettingsStore>> {
        ctx.data(|data| data.get_temp(egui::Id::unique("rw-active-addons")))
    }

    /// Whether the hide-stage addon currently hides the stage, published for the current frame.
    ///
    /// Editor chrome painters that only receive a `Context` need it for the
    /// `hide-stage/style.css:6-10` corner override (`Addons::stage_hidden` lives on the
    /// non-`Send` addon state, which those painters cannot borrow).
    pub fn stage_hidden_for(ctx: &egui::Context) -> bool {
        ctx.data(|data| {
            data.get_temp::<bool>(egui::Id::unique("rw-addons-stage-hidden"))
                .unwrap_or(false)
        })
    }

    pub fn block_count_for(ctx: &egui::Context) -> Option<u32> {
        ctx.data(|data| data.get_temp(egui::Id::unique("rw-addon-block-count")))
            .flatten()
    }

    pub fn media_recorder_state_for(ctx: &egui::Context) -> runtime::MediaRecorderState {
        ctx.data(|data| data.get_temp(egui::Id::unique("rw-addon-media-recorder")))
            .unwrap_or_default()
    }

    pub fn open_media_recorder(ctx: &egui::Context) {
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("rw-addon-media-recorder-open"), true);
        });
    }

    pub fn stop_media_recorder(ctx: &egui::Context) {
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("rw-addon-media-recorder-stop"), true);
        });
    }

    pub fn runtime(&self) -> &RuntimeState {
        &self.runtime
    }

    pub fn set_editor_tab(&mut self, tab: usize) {
        if self.last_editor_tab == Some(tab) {
            return;
        }
        self.last_editor_tab = Some(tab);
        let _ = self.invoke("setEditorTab", &serde_json::json!({ "tab": tab }));
    }

    pub fn reload_required(&self) -> bool {
        self.reload_required
            || self
                .desired
                .changes()
                .iter()
                .any(|change| change.reload_required)
    }

    /// Apply the capture profile without publishing to addon storage.
    pub fn test_state(&mut self, pause_enabled: bool) {
        let enabled = if pause_enabled { "pause" } else { "" };
        self.desired.force_enabled(enabled);
        Arc::make_mut(&mut self.active).force_enabled(enabled);
    }

    pub fn open_settings(ctx: &egui::Context, addon: Option<&str>) {
        #[cfg(target_arch = "wasm32")]
        {
            let url = match addon {
                Some(id) => format!("addons.html#{id}"),
                None => "addons.html".into(),
            };
            let opened = web_sys::window().is_some_and(|window| {
                window
                    .open_with_url_and_target_and_features(&url, "_blank", "noopener")
                    .is_ok()
            });
            if !opened {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        ctx.data_mut(|data| {
            data.insert_temp(settings_route(), addon.unwrap_or_default().to_owned())
        });
    }

    pub fn is_settings_page(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            self.platform.is_settings_page()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    }

    pub fn settings_visible(&self, ctx: &egui::Context) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.is_settings_page()
        }
        #[cfg(not(target_arch = "wasm32"))]
        ctx.data(|data| data.get_temp::<String>(settings_route()).is_some())
    }

    /// Draw the entire addon settings page in the caller's central UI.
    pub fn show_settings(&mut self, ui: &mut egui::Ui, theme: &rw_theme::Theme, locale: &str) {
        self.platform.bind_context(ui.ctx());
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(query) = ui.data(|data| data.get_temp::<String>(settings_route())) {
            self.platform.set_search(query);
        }
        // Changes queued since the last frame were not committed yet, so the page must see the
        // composed state: upstream marks the page dirty from `setting-changed`
        // (`addons/settings/settings.jsx:960-985`), in the same React update that applies the new
        // value, not one render later.
        self.commit_settings();
        let reload_required = self.reload_required();
        let closable = !self.is_settings_page();
        let outcome = self.page.show(
            ui,
            settings_ui::PageState {
                store: &mut self.desired,
                dirty: &self.dirty,
                reload_required,
                closable,
                platform: &self.platform,
            },
            theme,
            locale,
        );
        self.commit_settings();
        if outcome.reload {
            self.reload();
        }
        if outcome.close {
            #[cfg(not(target_arch = "wasm32"))]
            ui.data_mut(|data| data.remove::<String>(settings_route()));
            self.page = settings_ui::SettingsPage::default();
            ui.ctx().request_repaint();
        }
    }

    pub fn reload(&mut self) {
        if !self.platform.reload() {
            self.active = Arc::new(self.desired.active_copy());
        }
        self.reload_required = false;
        self.dirty.clear();
    }

    pub fn commit_settings(&mut self) {
        let (modified, changes) = self.desired.take_changes();
        if !modified && changes.is_empty() {
            return;
        }
        let mut broadcast = false;
        for change in changes {
            self.dirty.insert(change.addon_id.clone());
            if change.reload_required {
                self.reload_required = true;
            } else {
                Arc::make_mut(&mut self.active).apply_live(&self.desired, &change);
                broadcast = true;
            }
        }
        self.platform
            .publish(&self.desired, &self.active, broadcast);
    }

    /// Apply a remote addon-settings snapshot received from `BroadcastChannel` or `storage`.
    /// Closes any open addon popups/overlays immediately when the snapshot disables that addon,
    /// even if the addon manifest does not set `dynamicDisable: true` (e.g. `debugger`).
    pub(crate) fn sync_remote_snapshot(&mut self, snapshot: &serde_json::Map<String, Value>) {
        let disabled_in_snapshot = |id: &str| {
            snapshot
                .get(id)
                .and_then(|value| value.get("enabled"))
                .and_then(Value::as_bool)
                == Some(false)
        };
        if disabled_in_snapshot("hide-stage") {
            self.stage.hide = false;
        }
        if disabled_in_snapshot("debugger") {
            self.stage.debugger = false;
        }
        if disabled_in_snapshot("gamepad") {
            self.stage.gamepad = false;
            self.stage.capturing_gamepad_key = None;
        }
        if disabled_in_snapshot("mediarecorder") {
            self.stage.media_recorder_modal = None;
        }
        Arc::make_mut(&mut self.active).apply_remote(snapshot);
        if let Some(stored) = self.platform.stored() {
            self.desired = stored;
        } else {
            self.desired.apply_remote(snapshot);
        }
        self.dirty.clear();
    }

    /// Lightweight per-frame synchronization for standalone `addons.html` (no VM/runtime polling).
    pub fn before_frame_settings(&mut self, ctx: &egui::Context) {
        self.platform.bind_context(ctx);
        self.commit_settings();
        for snapshot in self.platform.receive() {
            if let Some(snapshot) = snapshot.as_object() {
                self.sync_remote_snapshot(snapshot);
            }
        }
    }

    pub fn before_frame(&mut self, ctx: &egui::Context, state: &mut AppState, _: &mut dyn Runtime) {
        self.before_frame_settings(ctx);
        if !self.active.enabled("hide-stage") || !self.desired.enabled("hide-stage") {
            self.stage.hide = false;
        }
        if !self.active.enabled("debugger") || !self.desired.enabled("debugger") {
            self.stage.debugger = false;
        }
        if !self.active.enabled("gamepad") || !self.desired.enabled("gamepad") {
            self.stage.gamepad = false;
            self.stage.capturing_gamepad_key = None;
        }
        if !self.active.enabled("mediarecorder") || !self.desired.enabled("mediarecorder") {
            self.stage.media_recorder_modal = None;
        }
        // scratch-gui addons/addons/tw-disable-cloud-variables/userscript.js:1-6 dispatches only
        // `tw/SET_CLOUD {cloud: false}` once, on the addon's first run. It must not touch the
        // capability (`containers/tw-cloud-toggler.jsx:57`), because the addon manifest promises
        // "You can still re-enable them using the Edit > Enable cloud variables menu"
        // (addons/addons/tw-disable-cloud-variables/_manifest_entry.js). Re-running the write
        // every frame would also undo a later Edit toggle.
        if self.take_cloud_off_pending() {
            state.cloud_variables_enabled = false;
        }
        if ctx.data_mut(|data| {
            let open = data
                .get_temp::<bool>(egui::Id::unique("rw-addon-media-recorder-open"))
                .unwrap_or(false);
            if open {
                data.remove::<bool>(egui::Id::unique("rw-addon-media-recorder-open"));
            }
            open
        }) {
            self.open_media_recorder_modal();
        }
        if ctx.data_mut(|data| {
            let stop = data
                .get_temp::<bool>(egui::Id::unique("rw-addon-media-recorder-stop"))
                .unwrap_or(false);
            if stop {
                data.remove::<bool>(egui::Id::unique("rw-addon-media-recorder-stop"));
            }
            stop
        }) {
            self.invoke("stopMediaRecorder", &serde_json::json!({}));
        }
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-active-addons"),
                Arc::clone(&self.active),
            )
        });
        // Published before the editor chrome is laid out in the same frame, so painters that only
        // get a `Context` can apply `hide-stage/style.css:6-10`.
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-addons-stage-hidden"),
                self.stage_hidden(),
            )
        });
        if self.is_settings_page() {
            return;
        }
        if let Some(runtime) = self.platform.runtime_state() {
            self.blocks.reset_for_project(runtime.generation);
            self.runtime = runtime;
        }
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("rw-addon-media-recorder"),
                self.runtime.media_recorder.clone(),
            )
        });
        // Only schedule periodic polling when live runtime metrics actually change:
        // running VM (clones/debugger/stepping/mouse-pos), connected gamepad, or active stage mouse movement.
        // Event-driven controls (`pause`, `mute-project`, `vol-slider`, `fullscreen`) wake via host.notify().
        let active_running_poll = state.running
            && ["clones", "debugger", "editor-stepping", "gamepad"]
                .iter()
                .any(|id| self.active.enabled(id));
        let gamepad_poll = self.active.enabled("gamepad") && self.runtime.gamepad.connected;
        let mouse_pos_poll = self.active.enabled("mouse-pos")
            && state.stage_rect.is_some_and(|[x, y, w, h]| {
                let rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
                ctx.input(|i| {
                    i.pointer.delta() != egui::Vec2::ZERO
                        && i.pointer.hover_pos().is_some_and(|p| rect.contains(p))
                })
            });
        if active_running_poll || gamepad_poll || mouse_pos_poll {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // scratch-gui addons/block-count/_manifest_entry.js:3 (`editorOnly: true`)
        // scratch-gui addons/block-count/blockcount.js:20-22,30 (needs `vm.editingTarget` and
        // `reduxCondition: !isPlayerOnly`).
        let block_count = self.block_count_for_editor(state, state.player_only, state.embedded);
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::unique("rw-addon-block-count"), block_count)
        });
        #[cfg(not(target_arch = "wasm32"))]
        let wants_input = ctx.text_edit_focused();
        #[cfg(not(target_arch = "wasm32"))]
        if !wants_input
            && self.active.enabled("pause")
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::ALT, egui::Key::X))
        {
            self.invoke("togglePause", &serde_json::json!({}));
        }
    }

    pub fn on_event(&mut self, event: &rw_core::Event) {
        if matches!(event, rw_core::Event::ProjectLoaded) {
            self.blocks = blocks::BlockAddons::default();
        }
    }

    pub(crate) fn invoke(&self, method: &str, args: &Value) -> Option<Value> {
        self.platform.invoke(method, args)
    }

    pub fn move_sprite_to_front(ctx: &egui::Context, target: &str) {
        if Self::settings_for(ctx).is_some_and(|settings| settings.enabled("move-to-top-layer")) {
            Platform::new().invoke(
                "moveSpriteToFront",
                &serde_json::json!({ "target": target }),
            );
        }
    }

    pub fn set_current_folder(kind: &str, folder: Option<&str>) {
        Platform::new().invoke(
            "setCurrentFolder",
            &serde_json::json!({ "kind": kind, "folder": folder }),
        );
    }

    pub fn set_browser_fullscreen(&self, enabled: bool) {
        self.invoke(
            "browserFullscreen",
            &serde_json::json!({ "enabled": enabled }),
        );
    }

    /// Returns true exactly once, the frame `tw-disable-cloud-variables` first becomes active.
    ///
    /// `tw-disable-cloud-variables/userscript.js:1-6` runs `once("default", ...)`, so it
    /// dispatches `tw/SET_CLOUD {cloud: false}` a single time when the addon starts.
    /// Re-enabling cloud variables through Edit is not undone afterwards.
    pub(crate) fn take_cloud_off_pending(&mut self) -> bool {
        let active = self.active.enabled("tw-disable-cloud-variables");
        let changed = self.cloud_off_applied != active;
        self.cloud_off_applied = active;
        changed && active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_bridge::NullRuntime;
    use serde_json::json;

    #[test]
    fn block_count_hidden_in_player_only_and_embedded_modes() {
        let mut addons = Addons::default();
        addons.settings_mut().force_enabled("block-count");
        Arc::make_mut(&mut addons.active).force_enabled("block-count");
        addons.runtime.block_count = 42;

        let ctx = egui::Context::default();
        let mut rt = NullRuntime::default();

        // Editor mode exposes block count, but only once an editing target exists
        // (blockcount.js:20-22).
        let mut editor_state = AppState {
            editing_target: Some("sprite-1".into()),
            ..AppState::default()
        };
        addons.before_frame(&ctx, &mut editor_state, &mut rt);
        assert_eq!(Addons::block_count_for(&ctx), Some(42));

        // No editing target yet: `addLiveBlockCount` retries after 1s (blockcount.js:20-22).
        let mut empty_state = AppState::default();
        addons.before_frame(&ctx, &mut empty_state, &mut rt);
        assert_eq!(Addons::block_count_for(&ctx), None);

        // ?player=1 hides block count (block-count is editorOnly)
        let mut player_state = AppState {
            player_only: true,
            editing_target: Some("sprite-1".into()),
            ..AppState::default()
        };
        addons.before_frame(&ctx, &mut player_state, &mut rt);
        assert_eq!(Addons::block_count_for(&ctx), None);

        // ?embed hides block count as well
        let mut embed_state = AppState {
            embedded: true,
            editing_target: Some("sprite-1".into()),
            ..AppState::default()
        };
        addons.before_frame(&ctx, &mut embed_state, &mut rt);
        assert_eq!(Addons::block_count_for(&ctx), None);
    }

    #[test]
    fn block_count_label_uses_the_addon_plural_message() {
        let _locale = rw_i18n::test_util::locale_guard("en");
        // en: addons-l10n/en.json:112 `{num, plural, one {1 block} other {# blocks}}`
        assert_eq!(Addons::block_count_label(0), "0 blocks");
        assert_eq!(Addons::block_count_label(1), "1 block");
        assert_eq!(Addons::block_count_label(2), "2 blocks");
        assert_eq!(Addons::block_count_label(1234), "1,234 blocks");

        // ja: addons-l10n/ja.json:91 `{num, plural, other {# ブロック}}`
        assert!(rw_i18n::set_locale_code("ja"));
        assert_eq!(Addons::block_count_label(1), "1 ブロック");
        assert_eq!(Addons::block_count_label(42), "42 ブロック");
        assert_eq!(Addons::block_count_label(2097), "2,097 ブロック");
    }

    #[test]
    fn tw_disable_cloud_variables_clears_only_the_cloud_state() {
        let mut addons = Addons::default();
        addons
            .settings_mut()
            .force_enabled("tw-disable-cloud-variables");
        Arc::make_mut(&mut addons.active).force_enabled("tw-disable-cloud-variables");

        let ctx = egui::Context::default();
        let mut rt = NullRuntime::default();
        let mut state = AppState {
            cloud_variables_enabled: true,
            can_use_cloud_variables: true,
            ..AppState::default()
        };
        addons.before_frame(&ctx, &mut state, &mut rt);
        assert!(!state.cloud_variables_enabled);
        // Only `tw/SET_CLOUD {cloud:false}` is dispatched, so the capability survives and the
        // Edit menu can offer "Enable Cloud Variables" again
        // (scratch-gui addons/addons/tw-disable-cloud-variables/_manifest_entry.js).
        assert!(state.can_use_cloud_variables);

        // userscript.js:1-6 runs once: re-enabling through Edit stays enabled afterwards.
        state.cloud_variables_enabled = true;
        addons.before_frame(&ctx, &mut state, &mut rt);
        assert!(
            state.cloud_variables_enabled,
            "the addon must not re-disable cloud variables every frame"
        );

        // Disabling and re-enabling the addon dispatches the initial `false` again.
        addons
            .settings_mut()
            .set_enabled("tw-disable-cloud-variables", Some(false))
            .unwrap();
        Arc::make_mut(&mut addons.active).force_enabled("");
        addons.before_frame(&ctx, &mut state, &mut rt);
        assert!(state.cloud_variables_enabled);
        Arc::make_mut(&mut addons.active).force_enabled("tw-disable-cloud-variables");
        addons.before_frame(&ctx, &mut state, &mut rt);
        assert!(!state.cloud_variables_enabled);
    }

    #[test]
    fn remote_disable_clears_debugger_and_gamepad_popup_state_without_residue() {
        let mut addons = Addons::default();
        addons
            .settings_mut()
            .set_enabled("debugger", Some(true))
            .unwrap();
        addons
            .settings_mut()
            .set_enabled("gamepad", Some(true))
            .unwrap();
        addons.active = Arc::new(addons.desired.active_copy());
        addons.stage.debugger = true;
        addons.stage.gamepad = true;
        addons.stage.capturing_gamepad_key = Some((false, 0, true));

        // Remote snapshot disables both (debugger lacks dynamicDisable, gamepad has dynamicDisable)
        let off = json!({
            "debugger": { "enabled": false },
            "gamepad": { "enabled": false },
        });
        addons.sync_remote_snapshot(off.as_object().unwrap());
        assert!(
            !addons.stage.debugger,
            "debugger popup must close on remote disable"
        );
        assert!(
            !addons.stage.gamepad,
            "gamepad popup must close on remote disable"
        );
        assert!(addons.stage.capturing_gamepad_key.is_none());

        // Re-enabling both via remote snapshot must not resurrect previously closed popups
        let on = json!({
            "debugger": { "enabled": true },
            "gamepad": { "enabled": true },
        });
        addons.sync_remote_snapshot(on.as_object().unwrap());
        assert!(!addons.stage.debugger);
        assert!(!addons.stage.gamepad);
    }
}
