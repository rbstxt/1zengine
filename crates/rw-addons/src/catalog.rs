//! Manifest types for the generated TurboWarp Addons catalog.

use std::ops::Deref;
use std::sync::LazyLock;

#[path = "manifest_details.rs"]
mod details;

pub use details::{
    Choice, Condition, Credit, ManifestDetails, Notice, NoticeKind, OneOrMany, Preset, Setting,
    SettingKind,
};

pub const STORAGE_KEY: &str = "tw:addons";
pub const STORAGE_VERSION: u64 = 5;

pub struct Catalog {
    pub revision: String,
    pub addons: Vec<Manifest>,
}

include!(concat!(env!("OUT_DIR"), "/addon_catalog.rs"));

pub static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let _span = crate::perf::span("addons-catalog");
    Catalog {
        revision: REVISION.to_owned(),
        addons: ROWS.iter().map(Manifest::from).collect(),
    }
});

pub fn manifest(id: &str) -> Option<&'static Manifest> {
    let index = ADDON_INDEX
        .binary_search_by_key(&id, |&(key, _)| key)
        .ok()?;
    CATALOG.addons.get(ADDON_INDEX[index].1)
}

struct CatalogRow {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    enabled_by_default: bool,
    dynamic_disable: bool,
    no_compiler: bool,
    tags: &'static [&'static str],
    details: &'static str,
}

pub struct Manifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled_by_default: bool,
    pub dynamic_disable: bool,
    pub no_compiler: bool,
    pub tags: Vec<String>,
    source: &'static str,
    details: std::sync::OnceLock<ManifestDetails>,
}

impl From<&CatalogRow> for Manifest {
    fn from(row: &CatalogRow) -> Self {
        Self {
            id: row.id.to_owned(),
            name: row.name.to_owned(),
            description: row.description.to_owned(),
            enabled_by_default: row.enabled_by_default,
            dynamic_disable: row.dynamic_disable,
            no_compiler: row.no_compiler,
            tags: row.tags.iter().map(|tag| (*tag).to_owned()).collect(),
            source: row.details,
            details: std::sync::OnceLock::new(),
        }
    }
}

impl Deref for Manifest {
    type Target = ManifestDetails;

    fn deref(&self) -> &ManifestDetails {
        self.details.get_or_init(|| {
            let _span = crate::perf::span("addons-manifest");
            // The build script validates each entry against this same type.
            serde_json::from_str(self.source).expect("validated addon details")
        })
    }
}

impl Manifest {
    pub fn setting(&self, id: &str) -> Option<&Setting> {
        self.settings.iter().find(|setting| setting.id == id)
    }
}
