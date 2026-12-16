//! Block transformation rules from TurboWarp's block-switching userscript.

use std::{collections::BTreeMap, sync::LazyLock};

use serde::Deserialize;
use serde_json::Value;

use crate::SettingsStore;

static RULES: LazyLock<BTreeMap<String, SwitchRule>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/block-switches.json"))
        .expect("bundled block-switching rules must be valid")
});

#[derive(Deserialize)]
struct SwitchRule {
    category: String,
    options: Vec<BlockSwitch>,
}

/// Apply in one undo group. Detach connected non-shadow inputs listed in
/// `split_inputs` before rebuilding the block and restoring its parent link.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockSwitch {
    #[serde(default)]
    pub is_noop: bool,
    pub opcode: Option<String>,
    pub msg: Option<String>,
    /// scratch-gui addon message id (`block-switching/debugger_log`), for the rules whose
    /// label is an addon string rather than a block name.
    pub msg_key: Option<String>,
    pub field_value: Option<String>,
    #[serde(default)]
    pub split_inputs: Vec<String>,
    #[serde(default)]
    pub remap_input_name: BTreeMap<String, String>,
    #[serde(default)]
    pub remap_shadow_type: BTreeMap<String, String>,
    #[serde(default)]
    pub map_field_values: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub mutate: BTreeMap<String, Value>,
    #[serde(default)]
    pub create_inputs: BTreeMap<String, ShadowInput>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShadowInput {
    pub shadow_type: String,
    pub value: Value,
}

impl ShadowInput {
    pub fn field(&self) -> &'static str {
        match self.shadow_type.as_str() {
            "text" => "TEXT",
            "colour_picker" => "COLOUR",
            _ => "NUM",
        }
    }

    pub fn resolve(&self, random_rgb: u32) -> Value {
        if self.value.get("randomColor").is_some() {
            Value::String(format!("#{:06x}", random_rgb & 0xffffff))
        } else {
            self.value.clone()
        }
    }
}

impl SettingsStore {
    pub fn block_switches(
        &self,
        opcode: &str,
        procedure: Option<&str>,
    ) -> impl Iterator<Item = &'static BlockSwitch> {
        let id = "block-switching";
        let show_noops = self.bool_setting(id, "noop");
        let rule = RULES
            .get(
                procedure
                    .filter(|_| opcode == "procedures_call")
                    .unwrap_or(opcode),
            )
            .filter(|rule| self.enabled(id) && self.bool_setting(id, &rule.category));
        rule.into_iter()
            .flat_map(|rule| &rule.options)
            .filter(move |option| show_noops || !option.is_noop)
    }

    /// Pass all same-shape arguments when `customargsmode` is "all", or only
    /// those in the enclosing definition when it is "defOnly".
    pub fn argument_switches<'a>(
        &self,
        current: &str,
        arguments: impl IntoIterator<Item = &'a str>,
    ) -> Vec<BlockSwitch> {
        let id = "block-switching";
        if !self.enabled(id) || !self.bool_setting(id, "customargs") {
            return Vec::new();
        }
        let show_noops = self.bool_setting(id, "noop");
        let mut seen = std::collections::BTreeSet::new();
        arguments
            .into_iter()
            .filter(|argument| (show_noops || *argument != current) && seen.insert(*argument))
            .map(|argument| BlockSwitch {
                is_noop: current == argument,
                opcode: None,
                msg: Some(argument.to_owned()),
                msg_key: None,
                field_value: Some(argument.to_owned()),
                split_inputs: Vec::new(),
                remap_input_name: BTreeMap::new(),
                remap_shadow_type: BTreeMap::new(),
                map_field_values: BTreeMap::new(),
                mutate: BTreeMap::new(),
                create_inputs: BTreeMap::new(),
            })
            .collect()
    }
}
