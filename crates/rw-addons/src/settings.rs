//! Port of TurboWarp's settings-store.js.
//!
//! Copyright (C) 2021 Thomas Weber
//! SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value, json};

use crate::catalog::{
    CATALOG, Condition, Manifest, STORAGE_VERSION, Setting, SettingKind, manifest,
};

type Overrides = Map<String, Value>;

#[derive(Debug, Clone, Copy)]
pub struct Capabilities {
    pub touch: bool,
    pub clipboard_write: bool,
    pub media_recorder: bool,
    pub scratch_desktop: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            touch: false,
            clipboard_write: true,
            media_recorder: true,
            scratch_desktop: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingChange {
    pub addon_id: String,
    pub setting_id: String,
    pub value: Value,
    pub reload_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    UnknownAddon(String),
    UnknownSetting(String),
    UnknownPreset(String),
    InvalidValue(String),
    InvalidImport,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAddon(id) => write!(f, "Unknown addon {id}"),
            Self::UnknownSetting(id) => write!(f, "Unknown setting {id}"),
            Self::UnknownPreset(id) => write!(f, "Unknown preset {id}"),
            Self::InvalidValue(id) => write!(f, "Invalid value for {id}"),
            Self::InvalidImport => f.write_str("The file must contain an addons settings object."),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Clone, Debug, Default)]
pub struct SettingsStore {
    storage: BTreeMap<String, Overrides>,
    capabilities: Capabilities,
    forced: Option<BTreeSet<String>>,
    changes: Vec<SettingChange>,
    modified: bool,
}

impl SettingsStore {
    pub fn new(capabilities: Capabilities) -> Self {
        Self {
            capabilities,
            ..Self::default()
        }
    }

    pub fn from_local_storage(text: &str, capabilities: Capabilities) -> Self {
        let mut store = Self::new(capabilities);
        if let Ok(Value::Object(mut data)) = serde_json::from_str::<Value>(text) {
            migrate(&mut data);
            store.replace_snapshot(&data);
        }
        store
    }

    pub fn force_enabled(&mut self, parameter: &str) {
        self.forced = Some(parameter.split(',').map(str::to_owned).collect());
    }

    pub fn is_forced(&self) -> bool {
        self.forced.is_some()
    }

    pub fn supported(&self, addon: &Manifest) -> bool {
        match addon.id.as_str() {
            "bitmap-copy" => self.capabilities.clipboard_write,
            "mediarecorder" => self.capabilities.media_recorder,
            "tw-disable-cloud-variables" => !self.capabilities.scratch_desktop,
            _ => true,
        }
    }

    pub fn default_enabled(&self, addon: &Manifest) -> bool {
        addon.enabled_by_default
            && !(addon.id == "editor-searchable-dropdowns" && self.capabilities.touch)
    }

    pub fn enabled(&self, id: &str) -> bool {
        manifest(id).is_some_and(|addon| self.enabled_manifest(addon))
    }

    pub(crate) fn enabled_manifest(&self, addon: &Manifest) -> bool {
        if !self.supported(addon) {
            return false;
        }
        if let Some(forced) = &self.forced {
            return forced.contains(&addon.id);
        }
        self.storage
            .get(&addon.id)
            .and_then(|overrides| overrides.get("enabled"))
            .map_or_else(|| self.default_enabled(addon), js_truthy)
    }

    pub fn setting(&self, addon_id: &str, id: &str) -> Option<&Value> {
        let setting = manifest(addon_id)?.setting(id)?;
        Some(
            self.storage
                .get(addon_id)
                .and_then(|overrides| overrides.get(id))
                .unwrap_or(&setting.default),
        )
    }

    pub fn set_enabled(&mut self, id: &str, value: Option<bool>) -> Result<(), SettingsError> {
        let addon = lookup(id)?;
        let previous = self.enabled(id);
        let default = self.default_enabled(addon);
        if let Some(forced) = &mut self.forced {
            if value.unwrap_or(default) {
                forced.insert(id.to_owned());
            } else {
                forced.remove(id);
            }
        }
        self.write_override(id, "enabled", value.map(Value::Bool));
        let enabled = self.enabled(id);
        if enabled != previous {
            self.changes.push(SettingChange {
                addon_id: id.to_owned(),
                setting_id: "enabled".to_owned(),
                value: Value::Bool(enabled),
                reload_required: !enabled && !addon.dynamic_disable,
            });
        }
        Ok(())
    }

    pub fn set_setting(
        &mut self,
        addon_id: &str,
        id: &str,
        value: Value,
    ) -> Result<(), SettingsError> {
        let setting = lookup(addon_id)?
            .setting(id)
            .ok_or_else(|| SettingsError::UnknownSetting(id.to_owned()))?;
        let value = validate(setting, value)?;
        let current = self.setting(addon_id, id).unwrap_or(&setting.default);
        let next = value.as_ref().unwrap_or(&setting.default);
        if !js_equal(current, next) {
            self.changes.push(SettingChange {
                addon_id: addon_id.to_owned(),
                setting_id: id.to_owned(),
                value: next.clone(),
                reload_required: !setting.dynamic,
            });
        }
        self.write_override(addon_id, id, value);
        Ok(())
    }

    pub fn apply_preset(&mut self, addon_id: &str, id: &str) -> Result<(), SettingsError> {
        let addon = lookup(addon_id)?;
        let preset = addon
            .presets
            .iter()
            .find(|preset| preset.id == id)
            .ok_or_else(|| SettingsError::UnknownPreset(id.to_owned()))?;
        for setting in &addon.settings {
            let value = preset.values.get(&setting.id).unwrap_or(&setting.default);
            self.set_setting(addon_id, &setting.id, value.clone())?;
        }
        Ok(())
    }

    pub fn reset_addon(&mut self, id: &str, reset_enabled: bool) -> Result<(), SettingsError> {
        let addon = lookup(id)?;
        for setting in &addon.settings {
            if self
                .storage
                .get(id)
                .is_some_and(|values| values.contains_key(&setting.id))
            {
                self.set_setting(id, &setting.id, Value::Null)?;
            }
        }
        if reset_enabled {
            self.set_enabled(id, None)?;
        }
        Ok(())
    }

    pub fn reset_all(&mut self) {
        for addon in &CATALOG.addons {
            let _ = self.reset_addon(&addon.id, true);
        }
        self.modified |= !self.storage.is_empty();
        self.storage.clear();
    }

    pub fn condition(&self, addon_id: &str, condition: Option<&Condition>) -> bool {
        let Some(condition) = condition else {
            return true;
        };
        if let Some(ids) = &condition.addon_enabled
            && !ids.items().iter().any(|id| self.enabled(id))
        {
            return false;
        }
        condition.settings.iter().all(|(key, expected)| {
            self.setting(addon_id, key).is_some_and(|value| {
                if let Some(expected) = expected.as_array() {
                    expected.iter().any(|option| js_equal(option, value))
                } else {
                    js_equal(expected, value)
                }
            })
        })
    }

    pub fn export(&self, light_theme: bool) -> Value {
        let addons = CATALOG
            .addons
            .iter()
            .map(|addon| {
                let settings: Map<_, _> = addon
                    .settings
                    .iter()
                    .map(|setting| {
                        let value = self
                            .setting(&addon.id, &setting.id)
                            .unwrap_or(&setting.default);
                        (setting.id.clone(), value.clone())
                    })
                    .collect();
                (
                    addon.id.clone(),
                    json!({
                        "enabled": self.enabled(&addon.id),
                        "settings": settings,
                    }),
                )
            })
            .collect::<Map<_, _>>();
        json!({
            "core": {
                "lightTheme": light_theme,
                "version": format!("v1.0.0-tw-{}", CATALOG.revision),
            },
            "addons": addons,
        })
    }

    pub fn import(&mut self, data: &Value) -> Result<(), SettingsError> {
        let addons = data
            .get("addons")
            .and_then(Value::as_object)
            .ok_or(SettingsError::InvalidImport)?;
        for (id, data) in addons {
            if manifest(id).is_none() {
                continue;
            }
            if let Some(enabled) = data.get("enabled").and_then(Value::as_bool) {
                self.set_enabled(id, Some(enabled))?;
            }
            if let Some(settings) = data.get("settings").and_then(Value::as_object) {
                for (key, value) in settings {
                    let _ = self.set_setting(id, key, value.clone());
                }
            }
        }
        Ok(())
    }

    pub fn local_storage_json(&self) -> String {
        let mut result = self.snapshot();
        result.insert("_".to_owned(), json!(STORAGE_VERSION));
        Value::Object(result).to_string()
    }

    pub fn snapshot(&self) -> Overrides {
        self.storage
            .iter()
            .filter(|(_, values)| !values.is_empty())
            .map(|(id, values)| (id.clone(), Value::Object(values.clone())))
            .collect()
    }

    pub(crate) fn channel_snapshot(&self) -> Overrides {
        CATALOG
            .addons
            .iter()
            .map(|addon| {
                let values = self.storage.get(&addon.id).cloned().unwrap_or_default();
                (addon.id.clone(), Value::Object(values))
            })
            .collect()
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn runtime_snapshot(&self) -> Overrides {
        let mut snapshot = self.channel_snapshot();
        if let Some(forced) = &self.forced {
            for (id, values) in &mut snapshot {
                values["enabled"] = Value::Bool(forced.contains(id));
            }
        }
        snapshot
    }

    pub(crate) fn replace_snapshot(&mut self, snapshot: &Overrides) {
        self.storage = snapshot
            .iter()
            .filter_map(|(id, value)| {
                let values = value.as_object()?;
                manifest(id)?;
                Some((id.clone(), values.clone()))
            })
            .collect();
    }

    pub(crate) fn active_copy(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            capabilities: self.capabilities,
            forced: self.forced.clone(),
            ..Self::default()
        }
    }

    pub(crate) fn apply_live(&mut self, desired: &Self, change: &SettingChange) {
        let id = &change.addon_id;
        if change.setting_id == "enabled" {
            if let Some(forced) = &mut self.forced {
                if desired.enabled(id) {
                    forced.insert(id.clone());
                } else {
                    forced.remove(id);
                }
            }
            if desired.enabled(id) && !self.enabled(id) {
                let all = desired.storage.get(id).cloned().unwrap_or_default();
                self.storage.insert(id.clone(), all);
            }
        }
        let value = desired
            .storage
            .get(id)
            .and_then(|values| values.get(&change.setting_id));
        self.write_override(id, &change.setting_id, value.cloned());
        self.modified = false;
    }

    pub(crate) fn apply_remote(&mut self, snapshot: &Overrides) {
        let mut desired = self.active_copy();
        let mut next = self.channel_snapshot();
        next.extend(snapshot.clone());
        desired.replace_snapshot(&next);
        for addon in &CATALOG.addons {
            let id = &addon.id;
            let old_enabled = self.enabled(id);
            let enabled = desired.enabled(id);
            if old_enabled != enabled && (enabled || addon.dynamic_disable) {
                self.apply_live(
                    &desired,
                    &SettingChange {
                        addon_id: id.clone(),
                        setting_id: "enabled".to_owned(),
                        value: Value::Bool(enabled),
                        reload_required: false,
                    },
                );
            }
            for setting in &addon.settings {
                if (setting.dynamic || !old_enabled)
                    && self.setting(id, &setting.id) != desired.setting(id, &setting.id)
                {
                    self.apply_live(
                        &desired,
                        &SettingChange {
                            addon_id: id.clone(),
                            setting_id: setting.id.clone(),
                            value: Value::Null,
                            reload_required: false,
                        },
                    );
                }
            }
        }
    }

    pub(crate) fn changes(&self) -> &[SettingChange] {
        &self.changes
    }

    pub(crate) fn take_changes(&mut self) -> (bool, Vec<SettingChange>) {
        (
            std::mem::take(&mut self.modified),
            std::mem::take(&mut self.changes),
        )
    }

    fn write_override(&mut self, addon: &str, id: &str, value: Option<Value>) {
        if let Some(value) = value {
            let values = self.storage.entry(addon.to_owned()).or_default();
            self.modified |= values.get(id) != Some(&value);
            values.insert(id.to_owned(), value);
        } else if let Some(values) = self.storage.get_mut(addon) {
            self.modified |= values.remove(id).is_some();
        }
    }
}

fn lookup(id: &str) -> Result<&'static Manifest, SettingsError> {
    manifest(id).ok_or_else(|| SettingsError::UnknownAddon(id.to_owned()))
}

fn js_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        _ => a == b,
    }
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        _ => true,
    }
}

fn validate(setting: &Setting, mut value: Value) -> Result<Option<Value>, SettingsError> {
    if value.is_null() {
        return Ok(None);
    }
    let valid = match setting.kind {
        SettingKind::Boolean => value.is_boolean(),
        SettingKind::Integer | SettingKind::PositiveInteger => value.is_number(),
        SettingKind::Untranslated | SettingKind::String => true,
        SettingKind::Key => value.is_string(),
        SettingKind::Select => setting
            .potential_values
            .iter()
            .any(|choice| js_equal(&choice.id, &value)),
        SettingKind::Color => {
            if let Some(color) = value.as_str() {
                let rgb = if color.len() == 9 {
                    color.get(..7)
                } else {
                    Some(color)
                };
                if let Some(rgb) = rgb.filter(|rgb| {
                    rgb.len() == 7
                        && rgb.starts_with('#')
                        && rgb[1..].bytes().all(|b| b.is_ascii_hexdigit())
                }) {
                    value = Value::String(rgb.to_owned());
                    true
                } else {
                    false
                }
            } else {
                false
            }
        }
    };
    valid
        .then_some(Some(value))
        .ok_or_else(|| SettingsError::InvalidValue(setting.id.clone()))
}

fn migrate(data: &mut Overrides) {
    let Some(version) = data
        .get("_")
        .and_then(|value| value.as_u64().or_else(|| value.as_str()?.parse().ok()))
        .filter(|version| *version != 0 && *version < STORAGE_VERSION)
    else {
        return;
    };
    if version < 2 {
        if enabled_raw(data, "tw-project-info") {
            data.insert("block-count".to_owned(), json!({"enabled": true}));
        }
        if enabled_raw(data, "tw-interface-customization") {
            let customization = data["tw-interface-customization"].clone();
            for (key, id) in [
                ("removeBackpack", "tw-remove-backpack"),
                ("removeFeedback", "tw-remove-feedback"),
            ] {
                if customization.get(key).is_some_and(js_truthy) {
                    data.insert(id.to_owned(), json!({"enabled": true}));
                }
            }
        }
    }
    if version < 3
        && let Some(flyout) = data.get_mut("hide-flyout").and_then(Value::as_object_mut)
        && flyout.get("enabled").is_some_and(js_truthy)
        && !flyout.contains_key("toggled")
    {
        flyout.insert("toggle".to_owned(), json!("hover"));
    }
    if version < 4
        && data.get("editor-devtools").and_then(|v| v.get("enabled")) == Some(&Value::Bool(false))
    {
        for id in ["find-bar", "middle-click-popup"] {
            data.insert(id.to_owned(), json!({"enabled": false}));
        }
    }
    if version < 5
        && let Some(fullscreen) = data.get_mut("fullscreen").and_then(Value::as_object_mut)
        && fullscreen.get("hideToolbar").is_some_and(js_truthy)
    {
        let toolbar = if fullscreen.get("hoverToolbar") == Some(&Value::Bool(false)) {
            "hide"
        } else {
            "hover"
        };
        fullscreen.insert("toolbar".to_owned(), json!(toolbar));
    }
}

fn enabled_raw(data: &Overrides, addon: &str) -> bool {
    data.get(addon)
        .and_then(|v| v.get("enabled"))
        .is_some_and(js_truthy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_matches_turbowarp_defaults() {
        let desktop = SettingsStore::default();
        let touch = SettingsStore::new(Capabilities {
            touch: true,
            clipboard_write: false,
            ..Capabilities::default()
        });
        assert_eq!(CATALOG.addons.len(), 81);
        assert_eq!(
            CATALOG
                .addons
                .iter()
                .filter(|addon| desktop.enabled(&addon.id))
                .count(),
            21
        );
        assert!(!touch.enabled("editor-searchable-dropdowns"));
        assert!(!touch.enabled("bitmap-copy"));
    }

    #[test]
    fn reload_prompt_covers_every_upstream_and_rustwarp_reload_case() {
        // `addons/settings/settings.jsx:960-985` raises the prompt when a committed change has
        // `reloadRequired`: a disable without `dynamicDisable`, or a setting without `dynamic`.
        // The 11 addons without `dynamicDisable` are the ones whose disable needs a reload.
        const RELOAD_ON_DISABLE: [&str; 11] = [
            "2d-color-picker",
            "cat-blocks",
            "custom-zoom",
            "debugger",
            "editor-devtools",
            "folders",
            "mediarecorder",
            "middle-click-popup",
            "tw-disable-cloud-variables",
            "tw-disable-compiler",
            "tw-disable-vibration",
        ];
        for addon in &CATALOG.addons {
            let manifest_dynamic = addon.dynamic_disable;
            let expected = !RELOAD_ON_DISABLE.contains(&addon.id.as_str());
            assert_eq!(
                manifest_dynamic, expected,
                "{} dynamicDisable disagrees with the audited reload set",
                addon.id
            );
        }
        for id in RELOAD_ON_DISABLE {
            let mut store = SettingsStore::new(Capabilities::default());
            store.set_enabled(id, Some(true)).unwrap();
            store.take_changes();
            assert!(store.enabled(id), "{id} must be enabled first");
            store.set_enabled(id, Some(false)).unwrap();
            let changes = store.take_changes().1;
            assert!(
                changes.iter().any(|change| change.reload_required),
                "{id} must request a reload when disabled"
            );
        }

        // A `dynamicDisable` addon disables live, but any non-`dynamic` setting still prompts.
        let mut store = SettingsStore::new(Capabilities::default());
        store.set_enabled("search-sprites", Some(true)).unwrap();
        store.take_changes();
        assert!(store.enabled("search-sprites"));
        store.set_enabled("search-sprites", Some(false)).unwrap();
        assert!(
            !store
                .take_changes()
                .1
                .iter()
                .any(|change| change.reload_required),
            "a dynamicDisable addon disables live"
        );
        let setting = manifest("hide-flyout")
            .unwrap()
            .setting("lockLoad")
            .unwrap();
        assert!(!setting.dynamic, "lockLoad is a reload setting");
        store
            .set_setting("hide-flyout", "lockLoad", json!(true))
            .unwrap();
        assert!(
            store
                .take_changes()
                .1
                .iter()
                .any(|change| change.reload_required),
            "a non-dynamic setting must request a reload"
        );
    }

    #[test]
    fn bundled_addons_keep_manifest_defaults_and_bounds() {
        let store = SettingsStore::default();
        // addons/addons/onion-skinning/_manifest_entry.js:21-59,108-109
        assert!(store.enabled("onion-skinning"));
        assert_eq!(
            store.setting("onion-skinning", "default"),
            Some(&json!(false))
        );
        for (id, default) in [
            ("previous", 1),
            ("next", 0),
            ("opacity", 25),
            ("opacityStep", 10),
        ] {
            let setting = manifest("onion-skinning").unwrap().setting(id).unwrap();
            assert_eq!(setting.default, json!(default));
            assert_eq!(
                (setting.min, setting.max, setting.dynamic),
                (Some(0.0), Some(100.0), false)
            );
        }
        // addons/addons/custom-block-shape/_manifest_entry.js:24-25,38-65
        let shape = manifest("custom-block-shape").unwrap();
        assert!(!store.enabled(&shape.id));
        assert!(shape.dynamic_disable);
        for (id, min, max) in [
            ("paddingSize", 50.0, 200.0),
            ("cornerSize", 0.0, 300.0),
            ("notchSize", 0.0, 150.0),
        ] {
            let setting = shape.setting(id).unwrap();
            assert_eq!(setting.default, json!(100));
            assert_eq!(
                (setting.min, setting.max, setting.dynamic),
                (Some(min), Some(max), true)
            );
        }
    }

    #[test]
    fn migrates_sparse_storage_without_dropping_unknown_settings() {
        let store = SettingsStore::from_local_storage(
            r#"{
            "_":1,
            "tw-project-info":{"enabled":true},
            "tw-interface-customization":{"enabled":true,"removeBackpack":true},
            "editor-devtools":{"enabled":false},
            "hide-flyout":{"enabled":true,"futureSetting":42},
            "fullscreen":{"enabled":true,"hideToolbar":true,"hoverToolbar":false},
            "unknown-addon":{"enabled":true}
        }"#,
            Capabilities::default(),
        );
        assert!(store.enabled("block-count"));
        assert!(store.enabled("tw-remove-backpack"));
        assert!(!store.enabled("find-bar"));
        assert!(!store.enabled("middle-click-popup"));
        assert_eq!(store.string_setting("hide-flyout", "toggle"), "hover");
        assert_eq!(store.string_setting("fullscreen", "toolbar"), "hide");
        let saved: Value = serde_json::from_str(&store.local_storage_json()).unwrap();
        assert_eq!(saved["_"], 5);
        assert_eq!(saved["hide-flyout"]["futureSetting"], 42);
        assert!(saved.get("unknown-addon").is_none());
    }

    #[test]
    fn imports_scratch_addons_colors_and_round_trips_export() {
        let mut store = SettingsStore::default();
        store.import(&json!({"addons": {
            "editor-theme3": {"enabled": true, "settings": {"motion-color": "#123456aa", "text": "no-such-option"}},
            "unknown-addon": {"enabled": true, "settings": {}}
        }})).unwrap();
        assert!(store.enabled("editor-theme3"));
        assert_eq!(
            store.string_setting("editor-theme3", "motion-color"),
            "#123456"
        );
        assert_eq!(store.string_setting("editor-theme3", "text"), "white");
        let export = store.export(true);
        let mut duplicate = SettingsStore::default();
        duplicate.import(&export).unwrap();
        assert_eq!(export, duplicate.export(true));
    }

    #[test]
    fn presets_replace_setting_overrides_and_reset_preserves_enabled() {
        let mut store = SettingsStore::default();
        store.set_enabled("editor-theme3", Some(true)).unwrap();
        store
            .set_setting("editor-theme3", "motion-color", json!("#123456"))
            .unwrap();
        store.apply_preset("editor-theme3", "dark").unwrap();
        assert_eq!(
            store.string_setting("editor-theme3", "motion-color"),
            "#004099"
        );
        let theme = manifest("editor-theme3").unwrap();
        let addon_color = theme.setting("sa-color").unwrap();
        assert!(!store.condition(&theme.id, addon_color.condition.as_ref()));
        store.set_enabled("debugger", Some(true)).unwrap();
        assert!(store.condition(&theme.id, addon_color.condition.as_ref()));
        store.reset_addon("editor-theme3", false).unwrap();
        assert!(store.enabled("editor-theme3"));
        assert_eq!(
            store.string_setting("editor-theme3", "motion-color"),
            "#4C97FF"
        );
        store.reset_all();
        assert_eq!(store.local_storage_json(), r#"{"_":5}"#);
    }

    #[test]
    fn remote_updates_preserve_loaded_non_dynamic_state() {
        let mut active = SettingsStore::default();
        let mut remote = active.active_copy();
        remote.set_enabled("editor-devtools", Some(false)).unwrap();
        remote.set_enabled("pause", Some(false)).unwrap();
        remote
            .set_setting("onion-skinning", "next", json!(2))
            .unwrap();
        active.apply_remote(&remote.channel_snapshot());
        assert!(active.enabled("editor-devtools"));
        assert!(!active.enabled("pause"));
        assert_eq!(active.number_setting("onion-skinning", "next"), 0.0);
    }

    #[test]
    fn block_switch_table_preserves_connections_and_palette_profiles() {
        let mut store = SettingsStore::default();
        let original: Vec<_> = store.block_switches("motion_setx", None).collect();
        assert!(original.iter().any(|rule| {
            rule.opcode.as_deref() == Some("motion_changexby")
                && rule
                    .remap_input_name
                    .get("X")
                    .is_some_and(|name| name == "DX")
        }));
        store
            .set_setting("block-switching", "motion", json!(false))
            .unwrap();
        assert_eq!(store.block_switches("motion_setx", None).count(), 0);
        store.set_enabled("editor-theme3", Some(true)).unwrap();
        store.apply_preset("editor-theme3", "black").unwrap();
        let motion = store.block_colors("motion", None).unwrap();
        assert_eq!(motion.primary, egui::Color32::from_gray(40));
        assert_eq!(motion.tertiary, egui::Color32::from_rgb(128, 181, 255));
    }
}
