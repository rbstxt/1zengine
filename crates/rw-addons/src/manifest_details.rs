use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub struct ManifestDetails {
    #[serde(default)]
    pub credits: Vec<Credit>,
    #[serde(default)]
    pub info: Vec<Notice>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub presets: Vec<Preset>,
}

#[derive(Deserialize)]
pub struct Credit {
    pub name: String,
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NoticeKind {
    #[default]
    Notice,
    Warning,
}

#[derive(Deserialize)]
pub struct Notice {
    pub id: String,
    pub text: String,
    #[serde(rename = "type", default)]
    pub kind: NoticeKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    pub default: Value,
    #[serde(default)]
    pub dynamic: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    #[serde(default)]
    pub potential_values: Vec<Choice>,
    #[serde(rename = "if")]
    pub condition: Option<Condition>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    Boolean,
    Integer,
    PositiveInteger,
    Color,
    Select,
    Untranslated,
    String,
    Key,
}

#[derive(Deserialize)]
pub struct Choice {
    pub id: Value,
    pub name: String,
}

#[derive(Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub values: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    pub addon_enabled: Option<OneOrMany<String>>,
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    pub fn items(&self) -> &[T] {
        match self {
            Self::One(item) => std::slice::from_ref(item),
            Self::Many(items) => items,
        }
    }
}
