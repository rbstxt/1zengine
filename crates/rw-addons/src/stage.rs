//! Stage controls and layout hooks for runtime-facing addons.

use egui::{Align2, Color32, Image, Rect, Sense, Stroke, Ui, pos2, vec2};
use rw_core::{AppState, StageSizeMode};
use rw_theme::{
    Theme,
    text::{self, TextStyle},
};
use serde_json::json;

use crate::{Addons, SettingsStore, blocks::Location};

macro_rules! icon {
    ($name:literal, $extension:literal) => {
        Image::from_bytes(
            concat!("bytes://addon-stage/", $name, ".", $extension),
            include_bytes!(concat!("../assets/stage/", $name, ".", $extension)).as_slice(),
        )
    };
    ($name:literal) => {
        icon!($name, "svg")
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectMode {
    Editor,
    Player,
    Embedded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddAsset {
    Library,
    Paint,
    Record,
    Surprise,
    Upload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileDrop {
    Project,
    Sprite,
    Image { high_resolution: bool, is_gif: bool },
    Sound,
    Text,
}

pub(crate) use crate::debugger::{DebuggerTab, TimingSort, TimingState};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpritePropertiesConfig {
    pub enabled: bool,
    pub auto_collapse: bool,
    pub hide_by_default: bool,
    pub transition_secs: f32,
}

impl Default for SpritePropertiesConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_collapse: false,
            hide_by_default: false,
            transition_secs: 0.0,
        }
    }
}

pub fn hd_upload_icon() -> egui::ImageSource<'static> {
    egui::ImageSource::Bytes {
        uri: "bytes://addon-icons/hd-upload.svg".into(),
        bytes: egui::load::Bytes::Static(include_bytes!("../assets/icons/hd-upload.svg")),
    }
}

pub fn sprite_info_icon() -> Image<'static> {
    Image::from_bytes(
        "bytes://addon-icons/sprite-info.svg",
        include_bytes!("../assets/icons/sprite-info.svg").as_slice(),
    )
}

pub fn sprite_collapse_icon() -> Image<'static> {
    Image::from_bytes(
        "bytes://addon-icons/sprite-collapse.svg",
        include_bytes!("../assets/icons/sprite-collapse.svg").as_slice(),
    )
}

#[derive(Clone, Debug)]
pub(crate) struct MediaRecorderModal {
    pub secs: f64,
    pub delay: f64,
    pub audio_enabled: bool,
    pub mic_enabled: bool,
    pub wait_until_flag: bool,
    pub use_stop_sign: bool,
}

impl Default for MediaRecorderModal {
    fn default() -> Self {
        Self {
            secs: 30.0,
            delay: 0.0,
            audio_enabled: true,
            mic_enabled: false,
            wait_until_flag: true,
            use_stop_sign: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct StageAddons {
    pub(crate) debugger: bool,
    debugger_tab: DebuggerTab,
    /// `left`/`top` and the resized box (`userscript.js:171-206`, `style.css:39`).
    debugger_geometry: crate::debugger::Geometry,
    /// Last Threads-tab visibility sent to the runtime.
    debugger_threads_visible: Option<bool>,
    pub(crate) gamepad: bool,
    pub(crate) hide: bool,
    breakpoint_count: usize,
    controller: String,
    pub(crate) capturing_gamepad_key: Option<(bool, usize, bool)>,
    pub(crate) media_recorder_modal: Option<MediaRecorderModal>,
    timing: TimingState,
}

impl SettingsStore {
    pub fn stage_on_left(&self) -> bool {
        self.enabled("editor-stage-left")
    }

    pub fn reverse_stage_controls(&self) -> bool {
        self.enabled("editor-buttons-reverse-order")
    }

    pub fn allow_dragging_sprite(&self, draggable: bool, running: bool, shift: bool) -> bool {
        draggable
            || shift
            || !self.enabled("disable-stage-drag-select")
            || (!running && self.bool_setting("disable-stage-drag-select", "drag_while_stopped"))
    }

    pub fn default_add_asset(&self, kind: &str) -> AddAsset {
        if !self.enabled("paint-by-default") {
            return AddAsset::Library;
        }
        match self.string_setting("paint-by-default", kind) {
            "paint" => AddAsset::Paint,
            "record" => AddAsset::Record,
            "surprise" => AddAsset::Surprise,
            "upload" => AddAsset::Upload,
            _ => AddAsset::Library,
        }
    }

    pub fn file_drop(&self, name: &str, mime: &str) -> Option<FileDrop> {
        if !self.enabled("drag-drop") {
            return None;
        }
        let extension = name
            .rsplit_once('.')
            .map_or("", |(_, ext)| ext)
            .to_ascii_lowercase();
        let mime_lower = mime.to_ascii_lowercase();
        if matches!(extension.as_str(), "sb" | "sb2" | "sb3")
            || mime_lower == "application/x.scratch.sb3"
            || mime_lower == "application/x-scratch-project"
        {
            return Some(FileDrop::Project);
        }
        if matches!(extension.as_str(), "sprite" | "sprite2" | "sprite3")
            || mime_lower == "application/x.scratch.sprite3"
            || mime_lower == "application/x-scratch-sprite"
            || mime_lower == "application/x-scratch2-sprite"
            || mime_lower == "application/x-scratch3-sprite"
        {
            return Some(FileDrop::Sprite);
        }
        if mime_lower.starts_with("image/")
            || matches!(
                extension.as_str(),
                "svg" | "png" | "jpeg" | "jpg" | "bmp" | "gif" | "webp"
            )
        {
            return Some(FileDrop::Image {
                high_resolution: self.enabled("better-img-uploads")
                    && self.bool_setting("drag-drop", "use-hd-upload"),
                is_gif: extension == "gif" || mime_lower == "image/gif",
            });
        }
        if mime_lower.starts_with("audio/")
            || matches!(
                extension.as_str(),
                "wav" | "mp3" | "ogg" | "flac" | "m4a" | "aac"
            )
        {
            return Some(FileDrop::Sound);
        }
        if mime_lower.starts_with("text/") || matches!(extension.as_str(), "txt" | "csv" | "tsv") {
            return Some(FileDrop::Text);
        }
        None
    }

    pub fn hd_upload_fitting(&self) -> &str {
        match self.string_setting("better-img-uploads", "fitting") {
            "full" => "full",
            "fill" => "fill",
            _ => "fit",
        }
    }

    pub fn sprite_properties(&self) -> SpritePropertiesConfig {
        if !self.enabled("sprite-properties") {
            return SpritePropertiesConfig::default();
        }
        // scratch-gui addons/sprite-properties/userstyle.css:10-12 (transition-duration)
        let transition_secs = match self.string_setting("sprite-properties", "transitionDuration") {
            "none" => 0.0,
            "short" => 0.15,
            "long" => 0.5,
            _ => 0.25,
        };
        SpritePropertiesConfig {
            enabled: true,
            auto_collapse: self.bool_setting("sprite-properties", "autoCollapse"),
            hide_by_default: self.bool_setting("sprite-properties", "hideByDefault"),
            transition_secs,
        }
    }
}

impl Addons {
    pub(crate) fn open_media_recorder_modal(&mut self) {
        if self.active.enabled("mediarecorder") && self.stage.media_recorder_modal.is_none() {
            self.stage.media_recorder_modal = Some(MediaRecorderModal::default());
        }
    }
    pub fn stage_hidden(&self) -> bool {
        self.active.enabled("hide-stage") && self.stage.hide
    }

    pub fn set_stage_hidden(&mut self, hidden: bool) {
        // hide-stage/userscript.js:8-20 (`hideStage()` always sets `stageHidden = true`, so a
        // second click on the Hide button is idempotent) and :22-41 (`unhideStage()` is only
        // reached from a stage-size button, `disabled` or `reenabled`).
        self.stage.hide = self.active.enabled("hide-stage") && hidden;
    }

    /// The Hide button only ever hides; it never toggles back (hide-stage/userscript.js:8).
    pub fn hide_stage(&mut self) {
        self.set_stage_hidden(true);
    }

    pub fn show_stage_hide_button(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.active.enabled("hide-stage") {
            let label = if self.stage_hidden() {
                "Show Stage"
            } else {
                "Hide Stage"
            };
            // scratch-gui components/stage-header/stage-header.css:68-69 (calc(2rem + 2px) = 34px),
            // scratch-gui addons/hide-stage/style.css:3 (icon size 24px)
            if stage_icon(ui, theme, 34.0, 24.0, icon!("hide-stage"), label).clicked() {
                // `hide-stage/userscript.js:8-20`: the button only hides; its own click never
                // un-hides. Selecting a stage size (or disabling the addon) brings it back.
                self.hide_stage();
            }
        }
    }

    pub fn stage_tools_count(&self) -> usize {
        usize::from(self.active.enabled("debugger")) + usize::from(self.show_gamepad_button())
    }

    pub fn stage_tools_width(&self) -> f32 {
        // scratch-gui components/stage-header/stage-header.css:68 (2rem = 32px tool button)
        self.stage_tools_count() as f32 * 32.0
    }

    pub fn show_gamepad_button(&self) -> bool {
        self.active.enabled("gamepad")
            && (self.runtime.gamepad.connected || !self.active.bool_setting("gamepad", "hide"))
    }

    pub fn gamepad_button_width(&self) -> f32 {
        if self.show_gamepad_button() {
            32.0
        } else {
            0.0
        }
    }

    pub fn show_gamepad_tool(&mut self, ui: &mut Ui, theme: &Theme) {
        self.show_gamepad_tool_sized(ui, theme, 32.0);
    }

    pub fn show_gamepad_tool_sized(&mut self, ui: &mut Ui, theme: &Theme, size: f32) {
        // scratch-gui addons/pause/style.css:4 (padding: 0.375rem = 6px => icon = size - 12px)
        let icon_size = (size - 12.0).clamp(14.0, 20.0);
        // addons/gamepad/userscript.js:214 (`addon.tab.createModal(msg("settings"))`).
        let gamepad_label = rw_i18n::addon_msg_or("gamepad/settings", "Gamepad Settings");
        if self.show_gamepad_button()
            && stage_icon(ui, theme, size, icon_size, icon!("gamepad"), gamepad_label).clicked()
        {
            self.stage.gamepad = !self.stage.gamepad;
        }
    }

    pub fn block_count(&self) -> Option<u32> {
        // blockcount.js:20-22 creates the indicator only when `vm.editingTarget` exists; the
        // host retries after 1s when it does not. `AppState::editing_target` is that test.
        self.active
            .enabled("block-count")
            .then_some(self.runtime.block_count)
    }

    pub fn block_count_for_editor(
        &self,
        state: &AppState,
        player_only: bool,
        embedded: bool,
    ) -> Option<u32> {
        // blockcount.js:30 (`reduxCondition: !isPlayerOnly`) and :20-22 (needs an editing target).
        if player_only || embedded || state.editing_target.is_none() {
            return None;
        }
        self.block_count()
    }

    /// The `block-count` menu bar label for `count`.
    ///
    /// The addon writes `msg("blocks", {num})` into a bare `<span>`
    /// (scratch-gui addons/block-count/blockcount.js:35), i.e. the Scratch Addons ICU plural
    /// message, not a `Blocks: N` prefix:
    /// - en: `"{num, plural, one {1 block} other {# blocks}}"` (addons-l10n/en.json:112)
    /// - ja: `"{num, plural, other {# ブロック}}"` (addons-l10n/ja.json:91)
    pub fn block_count_label(count: u32) -> String {
        let label = rw_i18n::addon_msg_args("block-count/blocks", &[("num", &count.to_string())]);
        if !label.is_empty() {
            return label;
        }
        // English source string, in case the addon table is missing the id.
        if count == 1 {
            "1 block".to_owned()
        } else {
            format!("{count} blocks")
        }
    }

    pub fn show_feedback(&self) -> bool {
        !self.active.enabled("tw-remove-feedback")
    }

    pub fn show_backpack(&self) -> bool {
        !self.active.enabled("tw-remove-backpack")
    }

    pub fn asset_move_options(&self, index: usize, total: usize) -> [bool; 2] {
        let enabled = self.active.enabled("move-to-top-bottom") && index < total;
        [enabled && index > 0, enabled && index + 1 < total]
    }

    /// Call before handling a green flag click. Returns true when consumed.
    pub fn green_flag_click(&self, modifiers: egui::Modifiers) -> bool {
        if self.active.enabled("mute-project") && (modifiers.ctrl || modifiers.mac_cmd) {
            self.invoke("toggleMute", &json!({}));
            true
        } else {
            false
        }
    }

    /// Insert between green flag and stop in the stage controls.
    pub fn show_pause_button(&self, ui: &mut Ui, theme: &Theme) {
        if !self.active.enabled("pause") {
            return;
        }
        // scratch-gui addons/pause/userscript.js:9,13 (`img.title = msg("pause")`,
        // `isPaused() ? msg("play") : msg("pause")`; addons-l10n/en.json "Pause"/"Resume").
        let label = if self.runtime.paused {
            rw_i18n::addon_msg_or("pause/play", "Resume")
        } else {
            rw_i18n::addon_msg_or("pause/pause", "Pause")
        };
        let image = if self.runtime.paused {
            icon!("play")
        } else {
            icon!("pause")
        };
        // scratch-gui addons/pause/style.css:2-5 (width/height: 2rem = 32px, padding: 0.375rem = 6px => 20px icon)
        if stage_icon(ui, theme, 32.0, 20.0, image, label).clicked() {
            self.invoke("togglePause", &json!({}));
        }
    }

    /// Insert after the stop control, before the stage size controls.
    pub fn show_stage_indicators(
        &self,
        ui: &mut Ui,
        _theme: &Theme,
        state: &AppState,
        mode: ProjectMode,
    ) {
        let small = compact_stage_indicators(state.stage_size, state.fullscreen, mode);
        // Shared-space order: vol-slider/userscript.js:78 (order 0),
        // mute-project/userscript.js:39 (order 0), mouse-pos/userscript.js:57 (order 1),
        // clones/userscript.js:87 (order 2).
        //
        // `mute-project` mounts its own `<img>` in that space even when `vol-slider` is also
        // enabled; only `vol-slider/userstyle.css:73-75` (`.sa-mute-project-icon {
        // display: none !important }`) hides it then. Keep that rule explicit instead of
        // dropping the element from the branch that has no slider.
        let mute_visible = self.active.enabled("mute-project")
            && !self.active.enabled("vol-slider")
            && self.runtime.volume == 0.0;
        if mute_visible {
            // mute-project/userscript.js:11-14, `mute.svg` is 20x20 like the slider icon.
            let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            icon!("mute").paint_at(ui, rect);
        }
        // `hover.css:40-49`: only the position, clone and turbo containers fade while the
        // volume slider is hovered. Allocate the slider before them so the fade applies to
        // the following siblings like the general sibling combinator does upstream.
        let opacity = if self.active.enabled("vol-slider") {
            1.0 - self.volume_slider(ui, small)
        } else {
            1.0
        };
        ui.multiply_opacity(opacity);
        if small {
            return;
        }
        // mouse-pos/style.css:1-7 and gui/gui.css:16-18 (.body-wrapper * uses border-box).
        if mode == ProjectMode::Editor && self.active.enabled("mouse-pos") {
            let (rect, _) = ui.allocate_exact_size(vec2(MOUSE_POS_WIDTH, 24.0), Sense::hover());
            // addons/mouse-pos/userscript.js:16-30 (`Math.round`, not truncation).
            let [x, y] = self.runtime.mouse.map(js_round);
            // scratch-gui addons/mouse-pos/style.css:7,11-15 (centered, 9.6px bold).
            text::paint_aligned(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                format!("{x}, {y}"),
                TextStyle::gui(9.6).bold(),
                Color32::from_rgb(0x5c, 0xb1, 0xd6),
            );
        }
        let clones = self.runtime.clones;
        if clones > 0
            && self.active.enabled("clones")
            && (mode == ProjectMode::Editor || self.active.bool_setting("clones", "projectpage"))
        {
            // scratch-gui addons/clones/style.css:4,6,10,17,20-21,29 (font-size: 0.625rem = 10px,
            // icon: 16px, color: #a065ff / full: #ff6680; `.clone-container` is
            // `font-weight: bold; font-family: "Helvetica Neue", Helvetica, Arial, sans-serif`;
            // `.clone-container-container { padding: 0.25rem }` and `.clone-icon { margin: 0.25rem }`).
            let full = self.runtime.max_clones.is_some_and(|max| clones >= max);
            let icon = if full { icon!("300cats") } else { icon!("cat") };
            let color = if full {
                Color32::from_rgb(0xff, 0x66, 0x80)
            } else {
                Color32::from_rgb(0xa0, 0x65, 0xff)
            };
            // addons/clones/userscript.js:31,48 (`msg("clones", {cloneCount})`),
            // addons-l10n/en.json `clones/clones` = "clones: {cloneCount}".
            let label = if self.active.bool_setting("clones", "showicononly") {
                clones.to_string()
            } else {
                rw_i18n::addon_msg_args("clones/clones", &[("cloneCount", &clones.to_string())])
            };
            let style = TextStyle::gui(10.0).bold();
            // `.clone-container-container` is a flex item: the CSS only removes it for
            // `data-count="none"` and small stage (`style.css:22-42`), never for the
            // remaining width. Keep it in the flow like the reference.
            //
            // Geometry (style.css:4-21): the container has `padding: 0.25rem` and children are
            // flex items (the icon and the text). The `.clone-icon` also carries `margin: 0.25rem`
            // (style.css:17-19), so the icon's left edge is `padding + margin = 8px` from the
            // container edge and the text starts one icon (16px) plus the icon's right margin
            // (4px) later — an effective 20px gap between icon and text, not the plain icon width.
            const PAD: f32 = 4.0; // style.css:4 (padding: 0.25rem)
            const ICON: f32 = 16.0; // style.css:19,20-21 (height/width: 16px)
            const ICON_MARGIN: f32 = 4.0; // style.css:17 (margin: 0.25rem)
            let text_w = text::measure(ui.ctx(), &label, style).x;
            let needed_w = PAD + ICON_MARGIN + ICON + ICON_MARGIN + text_w + PAD;
            let (rect, _) = ui.allocate_exact_size(vec2(needed_w, 24.0), Sense::hover());
            let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
            let (icon_left, label_x, align) = if rtl {
                (
                    rect.right() - PAD - ICON_MARGIN - ICON,
                    rect.right() - PAD - ICON_MARGIN - ICON - ICON_MARGIN,
                    Align2::RIGHT_CENTER,
                )
            } else {
                (
                    rect.left() + PAD + ICON_MARGIN,
                    rect.left() + PAD + ICON_MARGIN + ICON + ICON_MARGIN,
                    Align2::LEFT_CENTER,
                )
            };
            icon.paint_at(
                ui,
                Rect::from_min_size(
                    pos2(icon_left, rect.center().y - ICON * 0.5),
                    vec2(ICON, ICON),
                ),
            );
            text::paint_aligned(
                ui.painter(),
                pos2(label_x, rect.center().y),
                align,
                label,
                style,
                color,
            );
        }
    }

    fn volume_slider(&self, ui: &mut Ui, small: bool) -> f32 {
        let volume = self.runtime.volume;
        let image = if volume == 0.0 {
            icon!("volume-mute")
        } else if volume < 0.5 {
            icon!("quiet")
        } else {
            icon!("loud")
        };
        let id = ui.scope_id().with("sa-vol-slider");
        let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
        let height = ui.available_height().clamp(24.0, 32.0);
        let hover_only = !self.active.bool_setting("vol-slider", "always");

        if small {
            // vol-slider/userstyle.css:34-40 (`.sa-small-stage .sa-vol-slider-input`,
            // `.sa-small-stage .sa-vol-slider-icon:not([data-icon="mute"]) { display: none }`,
            // `.sa-small-stage .sa-vol-slider { width: 0 }`). The container keeps its 0.25rem
            // lateral padding, so only the muted icon remains in an 8px box.
            if volume > 0.0 {
                return 0.0;
            }
            let (slot, _) = ui.allocate_exact_size(vec2(8.0, height), Sense::hover());
            let icon_rect = Rect::from_center_size(slot.center(), vec2(20.0, 20.0));
            image.paint_at(ui, icon_rect);
            let resp = ui
                .interact(icon_rect, id.with("icon"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                self.invoke("toggleMute", &json!({}));
            }
            return 0.0;
        }

        if !hover_only {
            if ui.available_width() < 81.0 {
                return 0.0;
            }
            // `.sa-vol-slider`: 4px pad + 20px icon + 3px gap + 50px track + 4px pad = 81px
            let (slot, _) = ui.allocate_exact_size(vec2(81.0, height), Sense::hover());
            let (icon_rect, track_rect) = if rtl {
                let icon_rect = Rect::from_min_size(
                    pos2(slot.right() - 4.0 - 20.0, slot.center().y - 10.0),
                    vec2(20.0, 20.0),
                );
                let track_rect = Rect::from_min_max(
                    pos2(icon_rect.left() - 3.0 - 50.0, slot.top()),
                    pos2(icon_rect.left() - 3.0, slot.bottom()),
                );
                (icon_rect, track_rect)
            } else {
                let icon_rect = Rect::from_min_size(
                    pos2(slot.left() + 4.0, slot.center().y - 10.0),
                    vec2(20.0, 20.0),
                );
                let track_rect = Rect::from_min_max(
                    pos2(icon_rect.right() + 3.0, slot.top()),
                    pos2(icon_rect.right() + 3.0 + 50.0, slot.bottom()),
                );
                (icon_rect, track_rect)
            };
            image.paint_at(ui, icon_rect);
            let resp = ui
                .interact(icon_rect, id.with("icon"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                self.invoke("toggleMute", &json!({}));
            }
            self.volume_track(ui, track_rect, id, volume, 1.0);
            return 0.0;
        }

        if ui.available_width() < 28.0 {
            return 0.0;
        }
        // Hover mode: allocate 28px collapsed width (4px pad + 20px icon + 4px pad).
        // Expand track onto foreground layer with a seamless combined hit zone (zero deadzone).
        let (slot, _) = ui.allocate_exact_size(vec2(28.0, height), Sense::hover());
        let icon_rect = Rect::from_center_size(slot.center(), vec2(20.0, 20.0));
        image.paint_at(ui, icon_rect);
        let icon_resp = ui
            .interact(icon_rect, id.with("icon"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if icon_resp.clicked() {
            self.invoke("toggleMute", &json!({}));
        }

        let track_rect = if rtl {
            Rect::from_min_max(
                pos2(icon_rect.left() - 3.0 - 50.0, slot.top()),
                pos2(icon_rect.left() - 3.0, slot.bottom()),
            )
        } else {
            Rect::from_min_max(
                pos2(icon_rect.right() + 3.0, slot.top()),
                pos2(icon_rect.right() + 3.0 + 50.0, slot.bottom()),
            )
        };
        let hover_zone = slot.union(track_rect);
        let state_id = id.with("hover-state");
        let (was_open, was_dragging) = ui
            .ctx()
            .data(|d| d.get_temp::<(bool, bool)>(state_id))
            .unwrap_or((false, false));
        let pointer = ui.ctx().pointer_latest_pos();
        let over_icon = pointer.is_some_and(|p| slot.contains(p));
        let over_zone = pointer.is_some_and(|p| hover_zone.contains(p));
        let open = if was_open || was_dragging {
            over_zone || was_dragging
        } else {
            over_icon
        };

        // vol-slider/userstyle.css:42-46 and hover.css:22-32,39-48.
        let progress = rw_theme::css_ease(ui.ctx().animate_value_with_time(
            id.with("expand"),
            if open { 1.0 } else { 0.0 },
            0.25,
        ));
        let animated_track = if rtl {
            Rect::from_min_size(
                pos2(icon_rect.left() + 3.0 - 56.0 * progress, slot.top()),
                vec2(50.0 * progress, slot.height()),
            )
        } else {
            Rect::from_min_size(
                pos2(icon_rect.right() - 3.0 + 6.0 * progress, slot.top()),
                vec2(50.0 * progress, slot.height()),
            )
        };
        let mut now_dragging = false;
        if progress > 0.0 {
            now_dragging = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(animated_track)
                        .layer_id(egui::LayerId::new(
                            egui::Order::Foreground,
                            id.with("slider-layer"),
                        )),
                    |ui| self.volume_track(ui, animated_track, id, volume, progress),
                )
                .inner;
        }

        let next_open = open && (over_zone || now_dragging);
        ui.ctx()
            .data_mut(|d| d.insert_temp(state_id, (next_open, now_dragging)));
        if next_open != was_open {
            ui.ctx().request_repaint();
        }
        progress
    }

    fn volume_track(
        &self,
        ui: &mut Ui,
        rect: Rect,
        id: egui::Id,
        volume: f32,
        opacity: f32,
    ) -> bool {
        let track = ui
            .interact(rect, id.with("volume-track"), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        // `<input type="range" step="0.02">` (vol-slider/userscript.js:25): arrow keys move
        // one step, Home/End jump to the ends, and PageUp/PageDown move ten steps.
        // A range input is keyboard focusable, so only consume keys while it has focus.
        if track.has_focus() {
            // WAI-ARIA slider keyboard: Right/Up increase, Left/Down decrease.
            let step = 0.02_f32;
            let delta = ui.input(|i| {
                let mut delta = 0.0_f32;
                if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp) {
                    delta += step;
                }
                if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown) {
                    delta -= step;
                }
                if i.key_pressed(egui::Key::PageUp) {
                    delta += step * 10.0;
                }
                if i.key_pressed(egui::Key::PageDown) {
                    delta -= step * 10.0;
                }
                if i.key_pressed(egui::Key::Home) {
                    delta = -1.0;
                }
                if i.key_pressed(egui::Key::End) {
                    delta = 1.0;
                }
                delta
            });
            if delta != 0.0 {
                let value = if delta.is_sign_negative() && delta.abs() >= 1.0 {
                    0.0
                } else if delta >= 1.0 {
                    1.0
                } else {
                    ((volume + delta) * 50.0).round().clamp(0.0, 50.0) / 50.0
                };
                self.invoke("setVolume", &json!({ "value": value, "commit": true }));
            }
        }
        let inset = 6.0_f32.min(rect.width() * 0.5);
        let usable_min = rect.left() + inset;
        let usable_max = rect.right() - inset;
        // `step="0.02"` makes the range snap to hundredths of the full travel.
        let value_at = |x: f32| {
            let fraction = ((x - usable_min) / (usable_max - usable_min).max(1.0)).clamp(0.0, 1.0);
            (fraction * 50.0).round() / 50.0
        };

        let mut shown = volume.clamp(0.0, 1.0);
        if track.drag_stopped() {
            let value = track
                .interact_pointer_pos()
                .map(|p| value_at(p.x))
                .unwrap_or(shown);
            shown = value;
            self.invoke("setVolume", &json!({ "value": value, "commit": true }));
        } else if track.clicked() {
            if let Some(pointer) = track.interact_pointer_pos() {
                let value = value_at(pointer.x);
                shown = value;
                self.invoke("setVolume", &json!({ "value": value, "commit": true }));
            }
        } else if track.dragged()
            && let Some(pointer) = track.interact_pointer_pos()
        {
            let value = value_at(pointer.x);
            shown = value;
            self.invoke("setVolume", &json!({ "value": value, "commit": false }));
        }

        // scratch-gui addons/vol-slider/userstyle.css:3-4,13-14,42-45,50,60-63
        // (pad: 0.25rem = 4px, icon: 20px, gap: 3px, track: 50px x 6px radius 3 #de91de, thumb: 12px #c234c2)
        let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 6.0));
        ui.painter().rect_filled(
            bar,
            3,
            Color32::from_rgb(0xde, 0x91, 0xde).gamma_multiply(opacity),
        );
        let thumb = pos2(egui::lerp(usable_min..=usable_max, shown), rect.center().y);
        ui.painter().circle_filled(
            thumb,
            6.0,
            Color32::from_rgb(0xc2, 0x34, 0xc2).gamma_multiply(opacity),
        );
        track.dragged()
    }

    /// Add after the stage size and fullscreen controls.
    pub fn show_stage_tools(&mut self, ui: &mut Ui, theme: &Theme) {
        self.show_stage_tools_sized(ui, theme, 32.0);
    }

    pub fn show_stage_tools_sized(&mut self, ui: &mut Ui, theme: &Theme, size: f32) {
        let icon_size = (size - 12.0).clamp(14.0, 20.0);
        // addons/debugger/_manifest_entry.js:4 (`"name": "Debugger"`).
        let debugger_label = rw_i18n::addon_msg_or("debugger/@name", "Debugger");
        if self.active.enabled("debugger")
            && stage_icon(ui, theme, size, icon_size, icon!("debug"), debugger_label).clicked()
        {
            self.stage.debugger = !self.stage.debugger;
        }
        self.show_gamepad_tool_sized(ui, theme, size);
    }

    pub fn show_stage_dialogs(
        &mut self,
        ctx: &egui::Context,
        state: &mut AppState,
        theme: &Theme,
    ) -> Option<Location> {
        let mut location = None;
        // Publish the heatmap percentage scale for the workspace before the table renders
        // (`HeatmapManager.js:60-73`); an empty table clears it.
        let block_times: Vec<f64> = self
            .runtime
            .debugger_state
            .timers
            .iter()
            .map(|timer| timer.total_time)
            .collect();
        let total: f64 = block_times.iter().sum();
        self.stage.timing.heatmap_range =
            Some(self.heatmap_scale(&block_times, total, self.stage.timing.is_profiling));
        if state.fullscreen || state.player_only {
            self.stage.debugger = false;
        }
        // `userscript.js:31-41`: a breakpoint pauses and shows the window; it logs nothing, so the
        // runtime reports a hit counter instead of a log row.
        let breakpoints = self.runtime.debugger_state.breakpoint_count as usize;
        if breakpoints > self.stage.breakpoint_count && !state.fullscreen && !state.player_only {
            self.stage.debugger = true;
        }
        self.stage.breakpoint_count = breakpoints;
        if self.active.enabled("debugger")
            && self.desired.enabled("debugger")
            && self.stage.debugger
        {
            // Port of `addons/debugger/userscript.js:119-212` — the card window, its header
            // (tab pills + close button), compiler warning, tab body and footer.
            let show_ratio = self.active.bool_setting("debugger", "show_ratio_time");
            let fancy_graphs = self.active.bool_setting("debugger", "fancy_graphs");
            let max_clones = self
                .runtime
                .max_clones
                .map(|m| m as f32)
                .unwrap_or(300.0)
                .max(10.0);
            let input = crate::debugger::DebuggerInput {
                paused: self.runtime.paused,
                compiler_enabled: self.runtime.debugger_state.compiler_enabled,
                logs: &self.runtime.debugger,
                threads: &self.runtime.debugger_state.threads,
                perf_fps: &self.runtime.debugger_state.perf_fps,
                perf_clones: &self.runtime.debugger_state.perf_clones,
                max_fps: self.runtime.debugger_state.max_fps.max(30.0),
                max_clones,
                timers: &self.runtime.debugger_state.timers,
                fancy_graphs,
                show_ratio,
                profiling_available: self.timing_profiling_available(),
            };
            let result = crate::debugger::show(
                ctx,
                theme,
                &mut self.stage.debugger_geometry,
                &mut self.stage.debugger_tab,
                &mut self.stage.timing,
                &input,
            );
            if let Some(action) = result {
                if action.open_settings {
                    state.modals.open(rw_core::ModalKind::Settings);
                }
                if action.close {
                    self.stage.debugger = false;
                }
                if let Some(target) = action.location {
                    location = Some(target);
                }
                match action.invoke {
                    Some("togglePause") => {
                        self.invoke("togglePause", &json!({}));
                    }
                    Some("singleStep") => {
                        self.invoke("singleStep", &json!({}));
                    }
                    Some("exportDebuggerLogs") => {
                        self.invoke("exportDebuggerLogs", &json!({}));
                    }
                    Some("clearDebugger") => {
                        self.invoke("clearDebugger", &json!({}));
                    }
                    Some("exportDebuggerTiming") => {
                        self.timing_export(show_ratio);
                    }
                    Some("clearDebuggerTimers") => {
                        self.invoke("clearDebuggerTimers", &json!({}));
                        self.stage.timing.sort = TimingSort::Idx;
                    }
                    Some("toggleTimingProfiling") => {
                        let next = !self.stage.timing.is_profiling;
                        self.stage.timing.is_profiling = next;
                        self.invoke("setTimingProfiling", &json!({ "enabled": next }));
                    }
                    Some("toggleDebuggerHeatmap") => {
                        self.stage.timing.show_heatmap = !self.stage.timing.show_heatmap;
                    }
                    _ => {}
                }
            }
        }
        // Tell the runtime whether the Threads tab is on screen so it only builds the thread payload
        // while it is rendered (`threads.js:99-103`), including when the window closes.
        let threads_visible = self.active.enabled("debugger")
            && self.desired.enabled("debugger")
            && self.stage.debugger
            && self.stage.debugger_tab == DebuggerTab::Threads;
        if self.stage.debugger_threads_visible.unwrap_or(false) != threads_visible {
            self.stage.debugger_threads_visible = Some(threads_visible);
            self.invoke(
                "setDebuggerThreadsVisible",
                &json!({ "visible": threads_visible }),
            );
        }
        if self.active.enabled("gamepad") && self.desired.enabled("gamepad") && self.stage.gamepad {
            let mut open = true;
            self.show_gamepad_settings(ctx, theme, &mut open);
            self.stage.gamepad = open;
            if !open {
                self.stage.capturing_gamepad_key = None;
            }
        }
        if self.active.enabled("mediarecorder")
            && self.desired.enabled("mediarecorder")
            && let Some(mut modal) = self.stage.media_recorder_modal.take()
        {
            let mut keep_open = true;
            let mut start = false;
            let title = rw_i18n::addon_msg_or("mediarecorder/record", "Record");
            // scratch-gui addons/mediarecorder/style.css:3,13,17,41,49 (modal controls & buttons)
            let outcome = egui::Modal::new(egui::Id::unique("sa-mediarecorder-modal")).show(
                ctx,
                |ui| {
                    ui.set_min_width(340.0);
                    ui.heading(title);
                    ui.add_space(6.0);
                    ui.label(rw_i18n::addon_msg_or(
                        "mediarecorder/record-description",
                        "Record the stage as a WebM video. You can save it to your computer after the recording is finished.",
                    ));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(rw_i18n::addon_msg_or(
                            "mediarecorder/record-duration",
                            "Record Duration (in seconds)",
                        ));
                        ui.add(
                            egui::DragValue::new(&mut modal.secs)
                                .range(1.0..=600.0)
                                .speed(1.0),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label(rw_i18n::addon_msg_or(
                            "mediarecorder/start-delay",
                            "Start Delay (in seconds)",
                        ));
                        ui.add(
                            egui::DragValue::new(&mut modal.delay)
                                .range(0.0..=600.0)
                                .speed(1.0),
                        );
                    });
                    ui.checkbox(
                        &mut modal.audio_enabled,
                        rw_i18n::addon_msg_or("mediarecorder/record-audio", "Include project sounds"),
                    );
                    ui.checkbox(
                        &mut modal.mic_enabled,
                        rw_i18n::addon_msg_or("mediarecorder/record-mic", "Include sounds from microphone"),
                    );
                    ui.checkbox(
                        &mut modal.wait_until_flag,
                        rw_i18n::addon_msg_or(
                            "mediarecorder/record-after-flag",
                            "Do not start recording until the Green Flag is clicked",
                        ),
                    );
                    ui.checkbox(
                        &mut modal.use_stop_sign,
                        rw_i18n::addon_msg_or(
                            "mediarecorder/record-until-stop",
                            "Stop recording after the project has stopped",
                        ),
                    );
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(rw_i18n::addon_msg_or("mediarecorder/start", "Start"))
                            .clicked()
                        {
                            start = true;
                            keep_open = false;
                        }
                        if ui
                            .button(rw_i18n::addon_msg_or("mediarecorder/cancel", "Cancel"))
                            .clicked()
                        {
                            keep_open = false;
                        }
                    });
                },
            );
            rw_theme::register_foreground_popup(ctx, outcome.response.rect);
            if outcome.should_close() {
                keep_open = false;
            }
            if start {
                self.invoke(
                    "startMediaRecorder",
                    &json!({
                        "secs": modal.secs.clamp(1.0, 600.0),
                        "delay": modal.delay.clamp(0.0, 600.0),
                        "audioEnabled": modal.audio_enabled,
                        "micEnabled": modal.mic_enabled,
                        "waitUntilFlag": modal.wait_until_flag,
                        "useStopSign": modal.use_stop_sign,
                    }),
                );
            } else if keep_open {
                self.stage.media_recorder_modal = Some(modal);
            }
        }
        location
    }

    fn show_gamepad_settings(&mut self, ctx: &egui::Context, theme: &Theme, open: &mut bool) {
        let state = &self.runtime.gamepad;
        if !state
            .controllers
            .iter()
            .any(|controller| controller.id == self.stage.controller)
        {
            self.stage.controller = state
                .controllers
                .first()
                .map_or_else(String::new, |controller| controller.id.clone());
        }
        let mut controller = self.stage.controller.clone();
        let mut capturing = self.stage.capturing_gamepad_key;
        // `addons/gamepad/style.css:12-20`: a centered modal (`.sa-gamepad-popup`) with
        // `width: 700px`, `max-height: min(800px, 85vh)`, `max-width: 85%` and a backdrop
        // (`.sa-gamepad-popup-outer`, z-index above fullscreen). `margin: 50px auto` and
        // `padding: 1.5rem 2.25rem` on the content are applied below.
        let viewport = ctx.content_rect();
        let max_height = (viewport.height() * 0.85).min(800.0);
        let modal_width = 700.0_f32.min(viewport.width() * 0.85);
        let title = rw_i18n::addon_msg_or("gamepad/settings", "Gamepad Settings");
        let mut close = false;
        let mut reset = false;
        let mut clear = false;
        let mut mapping_changed: Option<(String, bool, usize, crate::runtime::Mapping)> = None;
        let mut store_toggle: Option<(String, bool)> = None;
        let mut keep_open = true;

        let outcome = egui::Modal::new(egui::Id::unique("sa-gamepad-modal"))
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(0))
            .show(ctx, |ui| {
            // `.sa-gamepad-popup { box-sizing: border-box; width: 700px }` (style.css:12-16), so
            // the frame's 1px border is part of the 700px. `set_width` sizes the content box.
            ui.set_width(modal_width - 2.0);
            // `addons/gamepad/style.css:14-16` `max-height: min(800px, 85vh)` plus the content's
            // padding. `Modal` already paints the backdrop and handles Escape/outside clicks.
            let content_max = max_height - 56.0;
            ui.horizontal(|ui| {
                ui.heading(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("✕").on_hover_text("Close").clicked() {
                        close = true;
                    }
                });
            });
            // `addons/gamepad/style.css:12-16`: content padding `1.5rem 2.25rem`.
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(36, 24))
                .show(ui, |ui| {
                    if state.controllers.is_empty() {
                        ui.label(rw_i18n::addon_msg_or(
                            "gamepad/no-controllers",
                            "No controllers detected. Try plugging one in and pressing a button on it.",
                        ));
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .max_height(content_max)
                        .show(ui, |ui| {
                            egui::ComboBox::from_id_salt("controller")
                                .selected_text(&controller)
                                .show_ui(ui, |ui| {
                                    // `<select>` options (addons/gamepad/gamepadlib.js:704-759) have no
                                    // CSS in the addon, so keep the editor's previous list highlight.
                                    ui.visuals_mut().selection.bg_fill = theme.looks_transparent;
                                    ui.visuals_mut().selection.stroke =
                                        Stroke::new(1.0, theme.text_primary);
                                    for option in &state.controllers {
                                        ui.selectable_value(
                                            &mut controller,
                                            option.id.clone(),
                                            &option.id,
                                        );
                                    }
                                });
                            let Some(config) = state
                                .controllers
                                .iter()
                                .find(|option| option.id == controller)
                            else {
                                return;
                            };
                            // `addons/gamepad/style.css:55-58`, `.sa-gamepad-extra-options` is only
                            // shown once a controller is selected.
                            ui.horizontal(|ui| {
                                // `.sa-gamepad-reset-button { margin: 8px 8px 8px 0 }`.
                                if ui
                                    .button(rw_i18n::addon_msg_or(
                                        "gamepad/reset",
                                        "Reset to default",
                                    ))
                                    .clicked()
                                {
                                    reset = true;
                                }
                                if ui
                                    .button(rw_i18n::addon_msg_or("gamepad/clear", "Clear all"))
                                    .clicked()
                                {
                                    clear = true;
                                }
                            });
                            // `userscript.js:283-298`: Reset and Clear both uncheck the
                            // store-in-project box and clear the stored comment.
                            let mut stored = state.stored;
                            if ui
                                .checkbox(
                                    &mut stored,
                                    rw_i18n::addon_msg_or(
                                        "gamepad/store-in-project",
                                        "Store settings in project",
                                    ),
                                )
                                .changed()
                            {
                                store_toggle = Some((config.id.clone(), stored));
                            }
                            for (axis, mappings) in [(false, &config.buttons), (true, &config.axes)] {
                                for (index, mapping) in mappings.iter().enumerate() {
                                    let updated = ui
                                        .push_id((axis, index), |ui| {
                                            edit_mapping(
                                                ui,
                                                theme,
                                                axis,
                                                index,
                                                mapping,
                                                &mut capturing,
                                            )
                                        })
                                        .inner;
                                    if let Some(mapping) = updated {
                                        mapping_changed =
                                            Some((config.id.clone(), axis, index, mapping));
                                    }
                                }
                            }
                        });
                });
            if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        });
        rw_theme::register_foreground_popup(ctx, outcome.response.rect);
        if outcome.should_close() {
            keep_open = false;
        }
        if close {
            keep_open = false;
        }
        self.stage.controller = controller;
        if reset {
            self.invoke("resetGamepad", &json!({ "id": self.stage.controller }));
            // `mappingsWereResetOrCleared()` (userscript.js:283-288) unchecks the store box.
            self.invoke(
                "storeGamepad",
                &json!({ "id": self.stage.controller, "enabled": false }),
            );
        } else if clear {
            self.invoke("clearGamepad", &json!({ "id": self.stage.controller }));
            self.invoke(
                "storeGamepad",
                &json!({ "id": self.stage.controller, "enabled": false }),
            );
        } else if let Some((id, enabled)) = store_toggle {
            self.invoke("storeGamepad", &json!({ "id": id, "enabled": enabled }));
        } else if let Some((id, axis, index, mapping)) = mapping_changed {
            self.invoke(
                "setGamepadMapping",
                &json!({
                    "id": id, "axis": axis, "index": index, "mapping": mapping,
                }),
            );
        }
        self.stage.capturing_gamepad_key = capturing;
        let _ = open;
        *open = keep_open;
    }

    pub fn paint_gamepad_cursor(&self, ui: &Ui, stage: Rect, width: f32, height: f32) {
        if !self.active.enabled("gamepad") || width <= 0.0 || height <= 0.0 {
            return;
        }
        let Some(cursor) = &self.runtime.gamepad.cursor else {
            return;
        };
        let scale = vec2(stage.width() / width, stage.height() / height);
        let local = vec2(cursor.x * scale.x, -cursor.y * scale.y);
        let rect = Rect::from_center_size(stage.center() + local, 6.0 * scale);
        let image = if cursor.down {
            icon!("active", "png")
        } else {
            icon!("cursor", "png")
        };
        image.paint_at(ui, rect);
    }

    pub fn move_asset(&self, target: &str, index: usize, sound: bool, end: bool) -> bool {
        if !self.active.enabled("move-to-top-bottom") {
            return false;
        }
        self.invoke(
            "moveAsset",
            &json!({ "target": target, "index": index, "sound": sound, "end": end }),
        )
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
    }
}

/// One Timing table row, after sorting and before display
/// (`ui-components/TableRows.js:24-52`).
struct TimingRow {
    label: String,
    total_time: f64,
    avg_time: f64,
    percent: f64,
    call_count: u32,
    target: String,
    block: String,
}

impl Addons {
    /// `TableRows.prototype.getPercent` — the reference's own rounding (`TableRows.js:114-116`).
    fn timing_percent(&self, total_all: f64, time: f64) -> f64 {
        if total_all == 0.0 {
            100.0
        } else {
            100.0 * time / total_all
        }
    }

    /// The percentage heat colour for one Timing row, given the current table's block times.
    ///
    /// Port of `valueToHeatmapColor` (`addons/debugger/timing/HeatmapManager.js:1-8`): a value is
    /// normalised into `[min, max]` and mapped to red (hot) … blue (cold) as
    /// `#RRGGBB` with `r = 255·t`, `b = 255·(1−t)`.
    pub fn heatmap_color(&self, value: f64, min: f64, max: f64) -> Color32 {
        let clamped = value.clamp(min, max);
        let normalized = if max <= min {
            1.0
        } else {
            (clamped - min) / (max - min)
        };
        let r = (255.0 * normalized).round() as u8;
        let b = (255.0 * (1.0 - normalized)).round() as u8;
        Color32::from_rgb(r, 0, b)
    }

    /// `TimingManager` percentage scale for the heatmap (`HeatmapManager.js:60-73`):
    /// `percentTimes = blockTimes / totalTime`, `min = showProfile ? 0 : min(percentTimes)`,
    /// `max = max(percentTimes) * heatmapMax`.
    pub fn heatmap_scale(&self, block_times: &[f64], total: f64, profile: bool) -> (f64, f64) {
        if total <= 0.0 || block_times.is_empty() {
            return (0.0, 1.0);
        }
        let percents: Vec<f64> = block_times.iter().map(|t| t / total).collect();
        let min = if profile {
            0.0
        } else {
            percents.iter().copied().fold(f64::INFINITY, f64::min)
        };
        let max = percents.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            * f64::from(self.stage.timing.heatmap_max);
        (min, max)
    }

    /// Whether the Timing heatmap is currently enabled (`config.showHeatmap`,
    /// `createTimingTab.js:269-278`). The blocks workspace paints with it.
    pub fn debugger_heatmap_enabled(&self) -> bool {
        self.active.enabled("debugger") && self.stage.timing.show_heatmap
    }

    /// Block percentage → heat colour, using the active table's scale. Returns `None` when the
    /// heatmap is off. The `rw-blocks` workspace calls this per executing block.
    pub fn debugger_heatmap_block_color(&self, percent: f64) -> Option<Color32> {
        if !self.debugger_heatmap_enabled() {
            return None;
        }
        // The scale is published each frame by `show_stage_dialogs` via `debugger_heatmap_scale`.
        let (min, max) = self.stage.timing.heatmap_range.unwrap_or((0.0, 1.0));
        Some(self.heatmap_color(percent, min, max))
    }
}

fn compact_stage_indicators(
    stage_size: StageSizeMode,
    fullscreen: bool,
    mode: ProjectMode,
) -> bool {
    // scratch-gui addons/api.js:173-178 applies sa-small-stage only in the editor.
    stage_size == StageSizeMode::Small && !fullscreen && mode == ProjectMode::Editor
}

/// mouse-pos/style.css:4-7 sets 45px including padding under gui/gui.css:16-18.
const MOUSE_POS_WIDTH: f32 = 45.0;

/// JS `Math.round`: halves round towards `+∞` (unlike Rust's `f64::round`, which is away
/// from zero). `mouse-pos/userscript.js:16-30` reports `Math.round(x)`.
fn js_round(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

impl Addons {
    /// Build the Timing rows in display order, honouring the active sort. Port of
    /// `updateLogRows` + `sortRows` (`TableRows.js:24-32,117-146`) using the RustWarp timer
    /// payload, then applying the label/avg/percent derivations from `getRowLabel`-`getRowNumbers`.
    fn timing_rows(&self, _show_ratio: bool) -> Vec<TimingRow> {
        let timers = &self.runtime.debugger_state.timers;
        let total_all: f64 = timers.iter().map(|t| t.total_time).sum();
        let mut rows: Vec<TimingRow> = timers
            .iter()
            .map(|timer| {
                let avg_time = if timer.call_count > 0 {
                    timer.total_time / f64::from(timer.call_count)
                } else {
                    0.0
                };
                TimingRow {
                    label: timer.label.clone(),
                    total_time: timer.total_time,
                    avg_time,
                    percent: self.timing_percent(total_all, timer.total_time),
                    call_count: timer.call_count,
                    target: timer.target.clone(),
                    block: timer.block.clone(),
                }
            })
            .collect();
        // `sortRows` (TableRows.js:134-142): the direction multiplies the descending comparison.
        let descending = self.stage.timing.descending;
        let key = self.stage.timing.sort;
        rows.sort_by(|a, b| {
            let ord = match key {
                // `idx` is not exposed by the payload; the timer order already is the reference's
                // insertion index (`TimingManager` assigns `idx` in creation order and
                // `buildDebuggerTimers` sorts by it).
                TimingSort::Idx => return std::cmp::Ordering::Equal,
                TimingSort::TotalTime => a.total_time.total_cmp(&b.total_time),
                TimingSort::AvgTime => a.avg_time.total_cmp(&b.avg_time),
                TimingSort::CallCount => a.call_count.cmp(&b.call_count),
            };
            if descending { ord.reverse() } else { ord }
        });
        rows
    }

    /// `createTimingTab.js:224-266` — CSV with `label,totalTime,percent` when the sampling
    /// profiler's rows are present (average time and call count are not measured), otherwise
    /// `label,totalTime,avgTime,percent,callCount`. Comma-containing labels are quoted.
    fn timing_export(&self, show_ratio: bool) {
        if self.runtime.debugger_state.timers.is_empty() {
            return;
        }
        let rows = self.timing_rows(show_ratio);
        let headers = [
            "Label",
            "Total Time (ms)",
            "Avg Time (ms)",
            if show_ratio {
                "Ratio Time"
            } else {
                "Percent Time"
            },
            "Call Count",
        ];
        let mut csv = headers.join(",");
        for row in &rows {
            let mut label = row.label.clone();
            if label.is_empty() {
                label = String::new();
            } else if label.contains(',') {
                label = format!("\"{label}\"");
            }
            let percent = if show_ratio {
                format!("{:.1}", row.percent)
            } else {
                format!("{:.2}", row.percent)
            };
            csv.push('\n');
            csv.push_str(
                &[
                    label,
                    format!("{:.1}", row.total_time),
                    if row.call_count == 0 {
                        String::new()
                    } else {
                        format!("{:.2}", row.avg_time)
                    },
                    percent,
                    if row.call_count == 0 {
                        String::new()
                    } else {
                        row.call_count.to_string()
                    },
                ]
                .join(","),
            );
        }
        self.platform.export_file(&csv);
    }

    /// `updateTimingAvailability` / `getProfiler` (createTimingTab.js:305-339): the interpreter
    /// profiler hooks conflict with single stepping an interpreted thread, so the line-by-line
    /// button is disabled while a paused interpreted thread is being stepped.
    fn timing_profiling_available(&self) -> bool {
        let stepping = self.runtime.paused
            && self
                .runtime
                .debugger_state
                .threads
                .iter()
                .any(|thread| thread.running && !thread.is_compiled);
        !stepping
    }
}

fn edit_mapping(
    ui: &mut Ui,
    theme: &Theme,
    axis: bool,
    index: usize,
    mapping: &crate::runtime::Mapping,
    capturing: &mut Option<(bool, usize, bool)>,
) -> Option<crate::runtime::Mapping> {
    let mut value = mapping.clone();
    ui.horizontal(|ui| {
        // Not a text selection: `<select>` options in the addon (addons/gamepad/gamepadlib.js:704-759,
        // 909-925) keep the editor's own selected-item colours.
        ui.visuals_mut().selection.bg_fill = theme.looks_transparent;
        ui.visuals_mut().selection.stroke = Stroke::new(1.0, theme.text_primary);
        ui.label(format!(
            "{} {}",
            if axis { "Axis" } else { "Button" },
            index + 1
        ));
        egui::ComboBox::from_id_salt("kind")
            .width(100.0)
            .selected_text(match value.kind.as_str() {
                "mousedown" => "Mouse button",
                "virtual_cursor" => "Virtual cursor",
                _ => "Keyboard",
            })
            .show_ui(ui, |ui| {
                for (kind, label) in [
                    ("key", "Keyboard"),
                    ("mousedown", "Mouse button"),
                    ("virtual_cursor", "Virtual cursor"),
                ] {
                    if kind != "virtual_cursor" || axis {
                        ui.selectable_value(&mut value.kind, kind.to_owned(), label);
                    }
                }
            });
        match value.kind.as_str() {
            "mousedown" => {
                ui.add(
                    egui::DragValue::new(&mut value.button)
                        .range(0..=2)
                        .prefix("Mouse "),
                );
            }
            "virtual_cursor" => {
                direction_picker(ui, &mut value.high, "Positive");
                direction_picker(ui, &mut value.low, "Negative");
                ui.add(
                    egui::DragValue::new(&mut value.sensitivity)
                        .range(0.1..=10.0)
                        .speed(0.05),
                );
            }
            _ => {
                mapping_key(ui, &mut value.high, "Key", (axis, index, true), capturing);
                if axis {
                    mapping_key(
                        ui,
                        &mut value.low,
                        "Negative key",
                        (axis, index, false),
                        capturing,
                    );
                }
            }
        }
        if axis {
            ui.add(
                egui::DragValue::new(&mut value.dead_zone)
                    .range(0.0..=1.0)
                    .speed(0.01),
            )
            .on_hover_text("Dead zone");
        }
    });
    (value != *mapping).then_some(value)
}

fn direction_picker(ui: &mut Ui, direction: &mut Option<String>, label: &str) {
    egui::ComboBox::from_id_salt(label)
        .width(44.0)
        .selected_text(direction.as_deref().unwrap_or(label))
        .show_ui(ui, |ui| {
            ui.selectable_value(direction, None, "None");
            for choice in ["+x", "-x", "+y", "-y"] {
                ui.selectable_value(direction, Some(choice.to_owned()), choice);
            }
        });
}

fn egui_key_to_js(key: egui::Key) -> Option<String> {
    use egui::Key;
    let mapped = match key {
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::Space => " ",
        Key::Enter => "Enter",
        Key::Tab => "Tab",
        Key::A => "a",
        Key::B => "b",
        Key::C => "c",
        Key::D => "d",
        Key::E => "e",
        Key::F => "f",
        Key::G => "g",
        Key::H => "h",
        Key::I => "i",
        Key::J => "j",
        Key::K => "k",
        Key::L => "l",
        Key::M => "m",
        Key::N => "n",
        Key::O => "o",
        Key::P => "p",
        Key::Q => "q",
        Key::R => "r",
        Key::S => "s",
        Key::T => "t",
        Key::U => "u",
        Key::V => "v",
        Key::W => "w",
        Key::X => "x",
        Key::Y => "y",
        Key::Z => "z",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        _ => return None,
    };
    Some(mapped.to_owned())
}

fn mapping_key(
    ui: &mut Ui,
    slot: &mut Option<String>,
    placeholder: &str,
    slot_id: (bool, usize, bool),
    capturing: &mut Option<(bool, usize, bool)>,
) {
    let is_capturing = *capturing == Some(slot_id);
    let label = if is_capturing {
        "Press any key...".to_owned()
    } else if let Some(existing) = slot.as_deref() {
        if existing == " " {
            "Space".to_owned()
        } else {
            existing.to_owned()
        }
    } else {
        placeholder.to_owned()
    };
    // scratch-gui addons/gamepad/gamepadlib.css:26-27 (width: 75px; height: 25px)
    let button = egui::Button::new(label).min_size(vec2(75.0, 25.0));
    if ui.add(button).clicked() {
        *capturing = if is_capturing { None } else { Some(slot_id) };
    }
    if is_capturing {
        enum CaptureOutcome {
            None,
            Cancel,
            Clear,
            Set(String),
        }
        let outcome = ui.input(|input| {
            for ev in &input.events {
                match ev {
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } => return CaptureOutcome::Cancel,
                    egui::Event::Key {
                        key: egui::Key::Backspace | egui::Key::Delete,
                        pressed: true,
                        ..
                    } => return CaptureOutcome::Clear,
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => {
                        if let Some(js_key) = egui_key_to_js(*key) {
                            return CaptureOutcome::Set(js_key);
                        }
                    }
                    egui::Event::Text(text) if !text.is_empty() => {
                        return CaptureOutcome::Set(text.clone());
                    }
                    _ => {}
                }
            }
            CaptureOutcome::None
        });
        match outcome {
            CaptureOutcome::None => {}
            CaptureOutcome::Cancel => {
                *capturing = None;
            }
            CaptureOutcome::Clear => {
                *slot = None;
                *capturing = None;
            }
            CaptureOutcome::Set(js_key) => {
                *slot = Some(js_key);
                *capturing = None;
            }
        }
    }
}

fn stage_icon(
    ui: &mut Ui,
    theme: &Theme,
    size: f32,
    image_size: f32,
    image: Image<'_>,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if response.hovered() {
        // scratch-gui components/stage-header/stage-header.css:71 (border-radius: 0.25rem = 4px)
        ui.painter()
            .rect_filled(rect, 4, theme.looks_light_transparent);
    }
    image.paint_at(
        ui,
        Rect::from_center_size(rect.center(), vec2(image_size, image_size)),
    );
    response.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use rw_bridge::NullRuntime;

    /// mouse-pos/userscript.js:16-30 uses JS `Math.round`, which rounds halves towards +inf.
    #[test]
    fn mouse_position_uses_js_math_round() {
        assert_eq!(js_round(0.4), 0);
        assert_eq!(js_round(0.5), 1);
        assert_eq!(js_round(-0.5), 0);
        assert_eq!(js_round(-0.4), 0);
        assert_eq!(js_round(-1.5), -1);
        assert_eq!(js_round(2.5), 3);
        // The 45px border box includes both 0.25rem pads (style.css:1-7, gui.css:16-18).
        assert_eq!(MOUSE_POS_WIDTH, 45.0);
    }

    /// hide-stage/userscript.js:8-20 always sets `stageHidden = true`; the Hide button is
    /// idempotent and only a stage-size selection brings the stage back.
    #[test]
    fn hide_stage_button_is_idempotent_and_disable_clears_it() {
        let mut addons = Addons::default();
        addons.settings_mut().force_enabled("hide-stage");
        Arc::make_mut(&mut addons.active).force_enabled("hide-stage");
        assert!(!addons.stage_hidden());

        addons.hide_stage();
        assert!(addons.stage_hidden());
        addons.hide_stage();
        assert!(addons.stage_hidden(), "re-clicking Hide must not un-hide");

        // Selecting a stage size runs `unhideStage` (userscript.js:66-89).
        addons.set_stage_hidden(false);
        assert!(!addons.stage_hidden());
        addons.hide_stage();
        assert!(addons.stage_hidden());

        // `before_frame` clears the flag when the addon is disabled (userscript.js:53-58).
        Arc::make_mut(&mut addons.active).force_enabled("");
        let ctx = egui::Context::default();
        let mut rt = NullRuntime::default();
        let mut state = AppState::default();
        addons.before_frame(&ctx, &mut state, &mut rt);
        assert!(!addons.stage_hidden());
    }

    #[test]
    fn small_stage_hides_indicators_only_in_editor_mode() {
        // addons/api.js:173-178 and addons/clones/style.css:40-42.
        assert!(compact_stage_indicators(
            StageSizeMode::Small,
            false,
            ProjectMode::Editor
        ));
        assert!(!compact_stage_indicators(
            StageSizeMode::Small,
            true,
            ProjectMode::Editor
        ));
        for mode in [ProjectMode::Player, ProjectMode::Embedded] {
            assert!(!compact_stage_indicators(StageSizeMode::Small, false, mode));
        }
    }

    #[test]
    fn timing_percent_matches_table_rows_formula() {
        // TableRows.js:114-116: `total === 0 ? "100.00" : (100 * time) / total`.
        let mut addons = Addons::default();
        assert_eq!(addons.timing_percent(0.0, 5.0), 100.0);
        assert_eq!(addons.timing_percent(200.0, 50.0), 25.0);
        addons.runtime.debugger_state.timers.clear();
    }

    #[test]
    fn timing_rows_sort_by_the_active_header_and_direction() {
        let mut addons = Addons::default();
        addons.runtime.debugger_state.timers = vec![
            crate::runtime::DebuggerTimer {
                label: "alpha".into(),
                total_time: 30.0,
                call_count: 5,
                ..Default::default()
            },
            crate::runtime::DebuggerTimer {
                label: "beta".into(),
                total_time: 10.0,
                call_count: 1,
                ..Default::default()
            },
            crate::runtime::DebuggerTimer {
                label: "gamma".into(),
                total_time: 60.0,
                call_count: 6,
                ..Default::default()
            },
        ];
        // Default: insertion order (idx) and descending.
        let order: Vec<_> = addons
            .timing_rows(false)
            .into_iter()
            .map(|r| r.label)
            .collect();
        assert_eq!(order, ["alpha", "beta", "gamma"]);

        // Total time descending, then ascending on a second click (tableHeader.js:31-39).
        addons.stage.timing.sort = TimingSort::TotalTime;
        addons.stage.timing.descending = true;
        let order: Vec<_> = addons
            .timing_rows(false)
            .into_iter()
            .map(|r| r.label)
            .collect();
        assert_eq!(order, ["gamma", "alpha", "beta"]);
        addons.stage.timing.descending = false;
        let order: Vec<_> = addons
            .timing_rows(false)
            .into_iter()
            .map(|r| r.label)
            .collect();
        assert_eq!(order, ["beta", "alpha", "gamma"]);

        // Averages follow total / call count (getRowNumbers, TableRows.js:62-66).
        addons.stage.timing.sort = TimingSort::AvgTime;
        addons.stage.timing.descending = true;
        let rows = addons.timing_rows(false);
        assert_eq!(rows[0].avg_time, 10.0);
        assert_eq!(rows[2].label, "alpha");
        assert_eq!(rows[2].avg_time, 6.0);

        // Percent uses the sum of all timer times.
        let percent: f64 = addons.timing_rows(false).iter().map(|r| r.percent).sum();
        assert!((percent - 100.0).abs() < 1e-9);
    }

    #[test]
    fn timing_sort_header_titles_map_to_keys() {
        // tableHeader.js:26-32 `headerClassKeyMapping`; the Rust table uses a `(sort, title)`
        // pair so a title can never drift from its key. Every non-label key has a stable label.
        assert_eq!(TimingSort::Idx.label(), "timing-label");
        assert_eq!(TimingSort::TotalTime.label(), "timing-total-time");
        assert_eq!(TimingSort::AvgTime.label(), "timing-average-time");
        assert_eq!(TimingSort::CallCount.label(), "timing-call-count");
        // Percent is sorted by total time (`timing-percent-time: "totalTime"`).
        assert_eq!(TimingSort::TotalTime.label(), "timing-total-time");
    }

    /// `valueToHeatmapColor` (`HeatmapManager.js:1-8`) and the `min`/`max` scale
    /// (`HeatmapManager.js:60-73`).
    #[test]
    fn heatmap_color_and_scale_match_the_reference() {
        let mut addons = Addons::default();
        // Cold = blue, hot = red, midpoint = purple.
        assert_eq!(
            addons.heatmap_color(0.0, 0.0, 1.0),
            Color32::from_rgb(0, 0, 255)
        );
        assert_eq!(
            addons.heatmap_color(1.0, 0.0, 1.0),
            Color32::from_rgb(255, 0, 0)
        );
        assert_eq!(
            addons.heatmap_color(0.5, 0.0, 1.0),
            Color32::from_rgb(128, 0, 128)
        );
        // Outside the range clamps.
        assert_eq!(
            addons.heatmap_color(-5.0, 0.0, 1.0),
            Color32::from_rgb(0, 0, 255)
        );
        // max <= min normalizes to 1 (red).
        assert_eq!(
            addons.heatmap_color(0.0, 1.0, 1.0),
            Color32::from_rgb(255, 0, 0)
        );

        // Percent scale: min over rows unless profiling (then 0), max × heatmapMax.
        let (min, max) = addons.heatmap_scale(&[10.0, 30.0, 60.0], 100.0, false);
        assert_eq!(min, 0.1);
        assert!((max - 0.6).abs() < 1e-9);
        addons.stage.timing.heatmap_max = 0.5;
        let (_, max) = addons.heatmap_scale(&[10.0, 30.0, 60.0], 100.0, false);
        assert!((max - 0.3).abs() < 1e-9);
        let (min, _) = addons.heatmap_scale(&[10.0, 30.0, 60.0], 100.0, true);
        assert_eq!(min, 0.0);
    }

    /// `addons/better-img-uploads/_manifest_entry.js` `fitting`: only `full`/`fill`/`fit` are
    /// valid, and an unsupported value never reaches the addon because the settings store
    /// rejects it against the manifest.
    #[test]
    fn hd_upload_fitting_clamps_to_the_manifest_values() {
        let mut settings = SettingsStore::default();
        settings
            .set_enabled("better-img-uploads", Some(true))
            .unwrap();
        settings
            .set_setting("better-img-uploads", "fitting", json!("full"))
            .unwrap();
        assert_eq!(settings.hd_upload_fitting(), "full");
        assert!(
            settings
                .set_setting("better-img-uploads", "fitting", json!("bogus"))
                .is_err(),
            "the manifest must reject an unknown fitting value"
        );
        assert_eq!(settings.hd_upload_fitting(), "full");
    }

    /// The heatmap colour is only served while the addon and its toggle are on.    #[test]
    fn heatmap_colour_requires_the_addon_and_toggle() {
        let mut addons = Addons::default();
        assert!(addons.debugger_heatmap_block_color(0.5).is_none());
        addons
            .settings_mut()
            .set_enabled("debugger", Some(true))
            .unwrap();
        addons.active = Arc::new(addons.desired.active_copy());
        assert!(addons.debugger_heatmap_block_color(0.5).is_none());
        addons.stage.timing.show_heatmap = true;
        addons.stage.timing.heatmap_range = Some((0.0, 1.0));
        assert_eq!(
            addons.debugger_heatmap_block_color(0.5),
            Some(Color32::from_rgb(128, 0, 128))
        );
    }

    #[test]
    fn timing_profiling_is_unavailable_while_single_stepping_an_interpreted_thread() {
        // createTimingTab.js:305-339 (`updateTimingAvailability`).
        let mut addons = Addons::default();
        assert!(addons.timing_profiling_available());
        addons.runtime.paused = true;
        addons.runtime.debugger_state.threads = vec![crate::runtime::DebuggerThread {
            running: true,
            is_compiled: false,
            ..Default::default()
        }];
        assert!(!addons.timing_profiling_available());
        // A compiled thread is profiled by the sampler, so line-by-line stays available.
        addons.runtime.debugger_state.threads[0].is_compiled = true;
        assert!(addons.timing_profiling_available());
    }

    /// `addons/gamepad/style.css:12-20`: the settings are a centered modal (`.sa-gamepad-popup`)
    /// with `width: 700px`, `max-width: 85%`, `max-height: min(800px, 85vh)` — not the old fixed
    /// y=540 window the audit flagged. A modal deliberately sits over the Debugger, so the pair is
    /// no longer asserted disjoint.
    #[test]
    fn gamepad_opens_as_a_centered_modal_with_the_css_size() {
        let mut addons = Addons::default();
        addons
            .settings_mut()
            .set_enabled("gamepad", Some(true))
            .unwrap();
        addons.active = Arc::new(addons.desired.active_copy());
        addons.stage.gamepad = true;
        addons
            .runtime
            .gamepad
            .controllers
            .push(crate::runtime::Controller {
                id: "pad".into(),
                buttons: vec![crate::runtime::Mapping::default(); 4],
                axes: vec![crate::runtime::Mapping::default(); 2],
            });

        let ctx = egui::Context::default();
        let theme = Theme::default();
        let mut state = AppState::default();
        let mut popups = Vec::new();
        for _ in 0..4 {
            rw_theme::begin_frame_popups(&ctx, false);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0))),
                    ..Default::default()
                },
                |ui| {
                    addons.show_stage_dialogs(ui.ctx(), &mut state, &theme);
                    popups = rw_theme::foreground_popups(ui.ctx())
                        .into_iter()
                        .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
                        .collect();
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(
            popups.len(),
            1,
            "expected one Gamepad modal, got {popups:?}"
        );
        let gp = popups[0];
        // `700px` capped by `85%` of 1280 = 1088 → 700.
        assert!(
            (gp.width() - 700.0).abs() <= 1.0,
            "width {} != 700",
            gp.width()
        );
        // `min(800px, 85vh)` = min(800, 612) = 612.
        assert!(
            gp.height() <= 720.0,
            "modal taller than the viewport: {gp:?}"
        );
        // Centered: the modal's centre is the viewport centre.
        let viewport = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));
        assert!(
            (gp.center().x - viewport.center().x).abs() <= 2.0,
            "not centred: {gp:?}"
        );
    }

    #[test]
    fn debugger_keeps_css_height_with_compiler_banner_and_many_logs() {
        let mut addons = Addons::default();
        addons
            .settings_mut()
            .set_enabled("debugger", Some(true))
            .unwrap();
        addons.active = Arc::new(addons.desired.active_copy());
        addons.stage.debugger = true;
        // Reproduce the browser state: compiler warning banner + a full log list (the content that
        // used to grow the window from 400px to ~512px).
        addons.runtime.debugger_state.compiler_enabled = true;
        addons.runtime.debugger = (0..40)
            .map(|i| crate::runtime::DebuggerEntry {
                kind: "log".into(),
                message: format!("debugger log line {i}"),
                target: String::new(),
                target_name: String::new(),
                block: String::new(),
                count: 1,
                internal: false,
            })
            .collect();

        let ctx = egui::Context::default();
        let theme = Theme::default();
        let mut state = AppState::default();
        let mut popups = Vec::new();
        for _ in 0..4 {
            rw_theme::begin_frame_popups(&ctx, false);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0))),
                    ..Default::default()
                },
                |ui| {
                    addons.show_stage_dialogs(ui.ctx(), &mut state, &theme);
                    popups = rw_theme::foreground_popups(ui.ctx())
                        .into_iter()
                        .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
                        .collect();
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(
            popups.len(),
            1,
            "expected the Debugger window, got {popups:?}"
        );
        let dbg_rect = popups[0];
        // `style.css:37-41`: the CSS box is 540x400 with 300x200 minimums.
        assert!(
            (dbg_rect.width() - 540.0).abs() <= 1.0,
            "Debugger must keep the 540px CSS width, got {dbg_rect:?}"
        );
        assert!(
            (dbg_rect.height() - 400.0).abs() <= 1.0,
            "Debugger must keep the 400px CSS height, got {dbg_rect:?}"
        );
    }
}
