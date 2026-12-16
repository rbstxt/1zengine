use std::borrow::Cow;

use serde_json::Value;

type Labels = &'static [(&'static str, &'static str)];
type AddonMessages = &'static [((&'static str, &'static str), &'static str)];

include!(concat!(env!("OUT_DIR"), "/addon_locales.rs"));

#[derive(Default)]
pub struct Locale {
    name: String,
    labels: Labels,
    addons: AddonMessages,
}

impl Locale {
    /// Returns whether the locale changed.
    pub fn set(&mut self, locale: &str) -> bool {
        if self.name.eq_ignore_ascii_case(locale) {
            return false;
        }
        self.name = locale.to_ascii_lowercase();
        let base = self.name.split('-').next().unwrap_or("en");
        self.labels = select(LABELS, &self.name, base).unwrap_or_default();
        self.addons = select(ADDONS, &self.name, base).unwrap_or_default();
        true
    }

    pub fn label<'a>(&self, key: &'a str) -> &'a str {
        find(self.labels, key)
            .or_else(|| find(ENGLISH, key))
            .unwrap_or(key)
    }

    pub fn addon<'a>(&self, id: &str, key: &str, original: &'a str) -> &'a str {
        self.addons
            .binary_search_by(|&(entry, _)| entry.cmp(&(id, key)))
            .ok()
            .map_or(original, |index| self.addons[index].1)
    }
}

fn select<T: Copy>(table: &[(&str, T)], name: &str, base: &str) -> Option<T> {
    find(table, name).or_else(|| find(table, base))
}

fn find<T: Copy>(table: &[(&str, T)], key: &str) -> Option<T> {
    table
        .binary_search_by(|&(entry, _)| entry.cmp(key))
        .ok()
        .map(|index| table[index].1)
}

pub fn display_value(value: &Value) -> Cow<'_, str> {
    match value {
        Value::String(value) => Cow::Borrowed(value),
        _ => Cow::Owned(value.to_string()),
    }
}
