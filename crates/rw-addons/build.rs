use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

#[allow(dead_code)]
#[path = "src/manifest_details.rs"]
mod manifest_details;

#[derive(Deserialize)]
struct InputCatalog {
    revision: String,
    addons: Vec<InputAddon>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InputAddon {
    id: String,
    name: String,
    description: String,
    #[serde(default)]
    enabled_by_default: bool,
    #[serde(default)]
    dynamic_disable: bool,
    #[serde(default)]
    no_compiler: bool,
    #[serde(default)]
    tags: Vec<String>,
    credits: Option<Value>,
    info: Option<Value>,
    settings: Option<Value>,
    presets: Option<Value>,
}

type Messages = BTreeMap<String, String>;

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> T {
    println!("cargo:rerun-if-changed={}", path.display());
    let data = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&data).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn catalog(out: &mut impl Write) -> std::io::Result<()> {
    let input: InputCatalog = read_json(Path::new("../../web/addons/manifests.json"));
    writeln!(out, "const REVISION: &str = {:?};", input.revision)?;
    writeln!(out, "static ROWS: &[CatalogRow] = &[")?;
    let mut index = BTreeMap::new();
    for (i, addon) in input.addons.into_iter().enumerate() {
        let details: BTreeMap<_, _> = [
            ("credits", addon.credits),
            ("info", addon.info),
            ("settings", addon.settings),
            ("presets", addon.presets),
        ]
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect();
        let details = serde_json::to_string(&details).expect("serialize addon details");
        serde_json::from_str::<manifest_details::ManifestDetails>(&details)
            .unwrap_or_else(|error| panic!("{}: {error}", addon.id));
        writeln!(
            out,
            "CatalogRow {{ id: {:?}, name: {:?}, description: {:?}, enabled_by_default: {}, dynamic_disable: {}, no_compiler: {}, tags: &{:?}, details: {:?} }},",
            addon.id,
            addon.name,
            addon.description,
            addon.enabled_by_default,
            addon.dynamic_disable,
            addon.no_compiler,
            addon.tags,
            details
        )?;
        assert!(index.insert(addon.id, i).is_none(), "duplicate addon id");
    }
    writeln!(out, "];\nstatic ADDON_INDEX: &[(&str, usize)] = &[")?;
    for (id, i) in index {
        writeln!(out, "({id:?}, {i}),")?;
    }
    writeln!(out, "];")
}

fn locales(out: &mut impl Write) -> std::io::Result<()> {
    let english: Messages = read_json(Path::new("assets/en.json"));
    let labels: BTreeMap<String, Messages> = read_json(Path::new("assets/translations.json"));
    writeln!(
        out,
        "static ENGLISH: Labels = &{:?};",
        english.iter().collect::<Vec<_>>()
    )?;
    writeln!(out, "static LABELS: &[(&str, Labels)] = &[")?;
    for (locale, messages) in labels {
        writeln!(
            out,
            "({locale:?}, &{:?}),",
            messages.iter().collect::<Vec<_>>()
        )?;
    }
    writeln!(out, "];\nstatic ADDONS: &[(&str, AddonMessages)] = &[")?;

    let directory = Path::new("assets/locales");
    println!("cargo:rerun-if-changed={}", directory.display());
    let mut paths = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    for path in paths
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
    {
        let locale = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("locale stem");
        let messages: Messages = read_json(path);
        let messages: BTreeMap<_, _> = messages
            .iter()
            .filter_map(|(key, value)| key.split_once("/@").map(|parts| (parts, value)))
            .collect();
        writeln!(
            out,
            "({locale:?}, &{:?}),",
            messages.iter().collect::<Vec<_>>()
        )?;
    }
    writeln!(out, "];")
}

fn main() -> std::io::Result<()> {
    let out = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    let out = Path::new(&out);
    let mut catalog_out = BufWriter::new(File::create(out.join("addon_catalog.rs"))?);
    catalog(&mut catalog_out)?;
    catalog_out.flush()?;
    let mut locale_out = BufWriter::new(File::create(out.join("addon_locales.rs"))?);
    locales(&mut locale_out)?;
    locale_out.flush()
}
