use std::{
    collections::HashMap,
    io::{Cursor, Read},
    sync::{Arc, OnceLock, RwLock},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::read::ZlibDecoder;
use resvg::usvg;
use rw_core::CostumeFont;

pub(crate) const FAMILIES: [&str; 7] = [
    "Sans Serif",
    "Serif",
    "Handwriting",
    "Marker",
    "Curly",
    "Pixel",
    "Scratch",
];

pub(crate) const CHINESE: &str = r#""Microsoft YaHei", "微软雅黑", STXihei, "华文细黑""#;
pub(crate) const JAPANESE: &str = r#""ヒラギノ角ゴ Pro W3", "Hiragino Kaku Gothic Pro", Osaka, "メイリオ", Meiryo, "ＭＳ Ｐゴシック", "MS PGothic""#;
pub(crate) const KOREAN: &str = "Malgun Gothic";

pub(crate) const CJK_FAMILIES: [(&str, &str); 3] =
    [("中文", CHINESE), ("日本語", JAPANESE), ("한국어", KOREAN)];

#[cfg(target_arch = "wasm32")]
pub(crate) fn canvas_family(family: Option<&str>) -> &str {
    // scratch-paint helper/tools/text-tool.js:134-145 and lib/fonts.js:1-12
    // Pass the actual CSS family list through to Canvas2D, including its generic families.
    family
        .filter(|family| !family.trim().is_empty())
        .unwrap_or(FAMILIES[0])
}

pub(crate) fn is_builtin(family: &str) -> bool {
    FAMILIES.contains(&family) || CJK_FAMILIES.iter().any(|&(_, f)| f == family)
}

pub(crate) fn display_name<'a>(family: &'a str, project: &'a ProjectFonts) -> &'a str {
    if family == "Scratch" {
        return "Mopeds";
    }
    if let Some(&(label, _)) = CJK_FAMILIES.iter().find(|&&(_, f)| f == family) {
        return label;
    }
    if let Some((name, _)) = project.options.iter().find(|(_, f)| f == family) {
        return name;
    }
    family
}

pub(crate) fn primary_family_name(family: &str) -> &str {
    family
        .split(',')
        .next()
        .unwrap_or(family)
        .trim()
        .trim_matches(|ch| ch == '"' || ch == '\'')
}

const BUILTIN_FONT_FILENAMES: [&str; 7] = [
    "NotoSans-Medium.ttf",
    "SourceSerifPro-Regular.ttf",
    "handlee-regular.ttf",
    "Knewave.ttf",
    "Griffy-Regular.ttf",
    "Grand9K-Pixel.ttf",
    "ScratchSavers_b2.ttf",
];

#[cfg(not(target_arch = "wasm32"))]
const FONT_FILES: [&[u8]; 7] = [
    include_bytes!("../assets/fonts/NotoSans-Medium.ttf"),
    include_bytes!("../assets/fonts/SourceSerifPro-Regular.ttf"),
    include_bytes!("../assets/fonts/handlee-regular.ttf"),
    include_bytes!("../assets/fonts/Knewave.ttf"),
    include_bytes!("../assets/fonts/Griffy-Regular.ttf"),
    include_bytes!("../assets/fonts/Grand9K-Pixel.ttf"),
    include_bytes!("../assets/fonts/ScratchSavers_b2.ttf"),
];

fn builtin_font_index(name: &str) -> Option<usize> {
    let trimmed = name.trim();
    FAMILIES
        .iter()
        .position(|f| f.eq_ignore_ascii_case(trimmed))
        .or_else(|| {
            BUILTIN_FONT_FILENAMES.iter().position(|file| {
                file.eq_ignore_ascii_case(trimmed)
                    || file
                        .strip_suffix(".ttf")
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(trimmed))
            })
        })
}

struct RuntimeFontStore {
    builtins: [Option<Arc<Vec<u8>>>; 7],
    extras: HashMap<String, Arc<Vec<u8>>>,
    generation: u64,
    #[cfg(target_arch = "wasm32")]
    cached_fonts: Option<(u64, Arc<Fonts>)>,
}

impl Default for RuntimeFontStore {
    fn default() -> Self {
        Self {
            builtins: Default::default(),
            extras: HashMap::new(),
            generation: 0,
            #[cfg(target_arch = "wasm32")]
            cached_fonts: None,
        }
    }
}

fn runtime_fonts() -> &'static RwLock<RuntimeFontStore> {
    static STORE: OnceLock<RwLock<RuntimeFontStore>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(RuntimeFontStore::default()))
}

/// Registers font bytes at runtime (used on `wasm32` where the 7 built-in costume
/// `.ttf` fonts are externalized out of `.wasm` and fetched in the background).
/// `name` may be a Scratch family name (`"Sans Serif"`), filename (`"NotoSans-Medium.ttf"`),
/// stem (`"NotoSans-Medium"`), or a custom font key.
pub fn install_paint_font(name: &str, bytes: Vec<u8>) {
    if bytes.is_empty() {
        return;
    }
    let idx = builtin_font_index(name);
    #[cfg(target_arch = "wasm32")]
    if let Some(i) = idx {
        crate::text_raster::register_web_font(FAMILIES[i], &bytes);
    }
    let data = Arc::new(bytes);
    let mut store = runtime_fonts()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(i) = idx {
        store.builtins[i] = Some(data);
    } else {
        let key = name.trim().to_ascii_lowercase();
        if !key.is_empty() {
            store.extras.insert(key, data);
        }
    }
    store.generation = store.generation.wrapping_add(1);
    #[cfg(target_arch = "wasm32")]
    {
        store.cached_fonts = None;
    }
}

/// Returns registered bytes for `name` (or the embedded built-in bytes on native).
pub fn paint_font_bytes(name: &str) -> Option<Vec<u8>> {
    let idx = builtin_font_index(name);
    {
        let store = runtime_fonts()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(i) = idx
            && let Some(data) = &store.builtins[i]
        {
            return Some((**data).clone());
        }
        let key = name.trim().to_ascii_lowercase();
        if let Some(data) = store.extras.get(&key) {
            return Some((**data).clone());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(i) = idx {
        return Some(FONT_FILES[i].to_vec());
    }
    None
}

/// Decompress WOFF2 (`wOF2`) or WOFF1 (`wOFF`) font data into raw SFNT (TTF/OTF) bytes for `usvg::fontdb`.
/// Returns raw TTF/OTF/TTC bytes unchanged.
pub(crate) fn decode_font_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 4 {
        return None;
    }
    if &bytes[..4] == b"wOF2" {
        return woff2_patched::convert_woff2_to_ttf(&mut Cursor::new(bytes)).ok();
    }
    if &bytes[..4] == b"wOFF" {
        return decode_woff1(bytes);
    }
    Some(bytes.to_vec())
}

/// `fontdb::Source::Binary` payload for already-owned bytes. Raw SFNT (the common case) reuses the
/// shared buffer instead of copying the whole font, so only WOFF/WOFF2 data is decoded and
/// reallocated.
fn sfnt_source(bytes: Arc<Vec<u8>>) -> Option<Arc<dyn AsRef<[u8]> + Send + Sync>> {
    if bytes.len() < 4 {
        return None;
    }
    let source: Arc<dyn AsRef<[u8]> + Send + Sync> =
        if bytes.starts_with(b"wOF2") || bytes.starts_with(b"wOFF") {
            Arc::new(decode_font_bytes(bytes.as_slice())?)
        } else {
            bytes
        };
    Some(source)
}

fn decode_woff1(bytes: &[u8]) -> Option<Vec<u8>> {
    // WOFF 1.0 header is 44 bytes:
    //  0..4  signature ("wOFF")
    //  4..8  flavor (SFNT version)
    //  8..12 length
    // 12..14 numTables
    // 14..16 reserved
    // 16..20 totalSfntSize
    if bytes.len() < 44 {
        return None;
    }
    let read_u16 = |off: usize| -> Option<u16> {
        Some(u16::from_be_bytes(
            bytes.get(off..off + 2)?.try_into().ok()?,
        ))
    };
    let read_u32 = |off: usize| -> Option<u32> {
        Some(u32::from_be_bytes(
            bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    let flavor = read_u32(4)?;
    let num_tables = usize::from(read_u16(12)?);
    if num_tables == 0 || num_tables > 512 {
        return None;
    }
    let dir_end = 44usize.checked_add(num_tables.checked_mul(20)?)?;
    if dir_end > bytes.len() {
        return None;
    }

    struct Table {
        tag: [u8; 4],
        checksum: u32,
        data: Vec<u8>,
        orig_len: u32,
    }

    let mut tables = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let base = 44 + i * 20;
        let tag: [u8; 4] = bytes.get(base..base + 4)?.try_into().ok()?;
        let offset = read_u32(base + 4)? as usize;
        let comp_len = read_u32(base + 8)? as usize;
        let orig_len = read_u32(base + 12)?;
        let checksum = read_u32(base + 16)?;
        let end = offset.checked_add(comp_len)?;
        let slice = bytes.get(offset..end)?;
        // Cap decompressed table size to 64 MiB for safety against zip bombs.
        if orig_len > 64 * 1024 * 1024 {
            return None;
        }
        let data = if comp_len < orig_len as usize {
            let decoder = ZlibDecoder::new(slice);
            let mut out = Vec::with_capacity(orig_len as usize);
            decoder
                .take(u64::from(orig_len) + 1)
                .read_to_end(&mut out)
                .ok()?;
            if out.len() != orig_len as usize {
                return None;
            }
            out
        } else if comp_len == orig_len as usize {
            slice.to_vec()
        } else {
            return None;
        };
        tables.push(Table {
            tag,
            checksum,
            data,
            orig_len,
        });
    }

    // Build SFNT header (12 bytes) + table records (16 * num_tables bytes) + 4-byte padded table data.
    let n = num_tables as u16;
    let entry_selector = (15u16).saturating_sub(n.leading_zeros() as u16);
    let search_range = (1u16 << entry_selector) * 16;
    let range_shift = n * 16 - search_range;

    let mut out = Vec::with_capacity(bytes.len() * 2);
    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    let mut data_offset = (12 + num_tables * 16) as u32;
    for table in &tables {
        out.extend_from_slice(&table.tag);
        out.extend_from_slice(&table.checksum.to_be_bytes());
        out.extend_from_slice(&data_offset.to_be_bytes());
        out.extend_from_slice(&table.orig_len.to_be_bytes());
        let padded = (table.orig_len + 3) & !3;
        data_offset = data_offset.checked_add(padded)?;
    }
    for table in &tables {
        out.extend_from_slice(&table.data);
        let pad = (4 - (table.data.len() % 4)) % 4;
        out.resize(out.len() + pad, 0);
    }
    Some(out)
}

struct Fonts {
    database: Arc<usvg::fontdb::Database>,
    ids: [Option<usvg::fontdb::ID>; 7],
    #[cfg(target_arch = "wasm32")]
    generation: u64,
}

/// A `usvg::fontdb::Database` with the project's custom fonts merged in.
///
/// On `wasm32` the built-in fonts arrive asynchronously, so the built-in database (and every
/// `fontdb::ID` in it) changes when they load. Building the merged database is expensive — it
/// clones the whole database and runs `ttf_parser` over every custom font — so the result is
/// cached here and rebuilt only when `Fonts::generation` actually changes.
#[cfg(target_arch = "wasm32")]
struct MergedFonts {
    builtin_generation: u64,
    database: Arc<usvg::fontdb::Database>,
    custom_ids: Arc<Vec<(String, usvg::fontdb::ID)>>,
}

/// A merged font database plus its custom `(family, id)` pairs.
#[cfg(target_arch = "wasm32")]
type MergedFontDb = (
    Arc<usvg::fontdb::Database>,
    Arc<Vec<(String, usvg::fontdb::ID)>>,
);

#[derive(Default)]
pub(crate) struct ProjectFonts {
    pub options: Vec<(String, String)>,
    system_families: Vec<String>,
    data: Arc<Vec<(String, usvg::fontdb::ID)>>,
    database: Option<Arc<usvg::fontdb::Database>>,
    #[cfg(target_arch = "wasm32")]
    custom_sfnt: Vec<(String, Option<String>, Arc<dyn AsRef<[u8]> + Send + Sync>)>,
    /// Built-in font generation `database`/`data` were merged against, so the merged cache can be
    /// seeded from them without a first redundant rebuild.
    #[cfg(target_arch = "wasm32")]
    builtin_generation: u64,
    /// See [`MergedFonts`]. `std::sync::Mutex` keeps `ProjectFonts: Send + Sync` and needs no
    /// `wasm-bindgen` borrow juggling; on `wasm32` without threads an uncontended lock is free.
    #[cfg(target_arch = "wasm32")]
    merged: std::sync::Mutex<Option<MergedFonts>>,
}

impl ProjectFonts {
    pub fn new(fonts: &[CostumeFont]) -> Self {
        let mut result = Self::default();
        let builtin_fonts = builtin();
        #[cfg(target_arch = "wasm32")]
        {
            result.builtin_generation = builtin_fonts.generation;
        }
        let mut data = Vec::new();
        for font in fonts {
            result
                .options
                .push((font.name.clone(), font.family.clone()));
            let raw_bytes = font
                .data
                .as_ref()
                .and_then(|data| STANDARD.decode(data).ok());
            if let Some(raw_bytes) = raw_bytes {
                // Register original bytes (.woff2/.woff/.ttf/.otf) in browser document.fonts for Canvas2D.
                #[cfg(target_arch = "wasm32")]
                {
                    crate::text_raster::register_web_font(&font.name, &raw_bytes);
                    let primary = primary_family_name(&font.family);
                    if !primary.is_empty() && !primary.eq_ignore_ascii_case(&font.name) {
                        crate::text_raster::register_web_font(primary, &raw_bytes);
                    }
                }
                let raw_bytes = Arc::new(raw_bytes);
                if let Some(sfnt) = sfnt_source(raw_bytes) {
                    let database = result
                        .database
                        .get_or_insert_with(|| Arc::clone(&builtin_fonts.database));
                    if let Some(id) = Arc::make_mut(database)
                        .load_font_source(usvg::fontdb::Source::Binary(Arc::clone(&sfnt)))
                        .first()
                        .copied()
                    {
                        data.push((font.name.clone(), id));
                        let primary = primary_family_name(&font.family);
                        let primary_opt =
                            if !primary.is_empty() && !primary.eq_ignore_ascii_case(&font.name) {
                                data.push((primary.to_owned(), id));
                                Some(primary.to_owned())
                            } else {
                                None
                            };
                        // Keep the *decoded* SFNT: `fontdb` only understands TTF/OTF, and the
                        // merged cache re-parses these bytes when the built-in fonts change.
                        #[cfg(target_arch = "wasm32")]
                        result
                            .custom_sfnt
                            .push((font.name.clone(), primary_opt, sfnt));
                        #[cfg(not(target_arch = "wasm32"))]
                        let _ = primary_opt;
                    }
                }
            } else {
                result.system_families.push(font.name.clone());
                result.system_families.push(font.family.clone());
            }
        }
        result.data = Arc::new(data);
        result
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn is_system_font(&self, family: &str) -> bool {
        let primary = primary_family_name(family);
        self.system_families.iter().any(|candidate| {
            candidate.eq_ignore_ascii_case(family)
                || primary_family_name(candidate).eq_ignore_ascii_case(primary)
        })
    }

    #[allow(dead_code)]
    pub fn has_custom_data(&self, family: &str) -> bool {
        let primary = primary_family_name(family);
        self.data.iter().any(|(name, _)| {
            name.eq_ignore_ascii_case(family) || name.eq_ignore_ascii_case(primary)
        })
    }

    /// Returns the database and custom `(family, id)` pairs for the current built-in fonts.
    ///
    /// The merged database is built once per built-in generation and then reused, so an
    /// async-loaded built-in font no longer forces a full database clone plus a `ttf_parser`
    /// pass over every project font on each `rebuild_scene`.
    #[cfg(target_arch = "wasm32")]
    fn merged_fonts(&self, fonts: &Fonts) -> MergedFontDb {
        let mut cache = self
            .merged
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(cached) = cache.as_ref()
            && cached.builtin_generation == fonts.generation
        {
            return (Arc::clone(&cached.database), Arc::clone(&cached.custom_ids));
        }
        let (database, custom_ids) = if self.custom_sfnt.is_empty() {
            (Arc::clone(&fonts.database), Arc::clone(&self.data))
        } else if self.builtin_generation == fonts.generation
            && let Some(database) = &self.database
        {
            // `ProjectFonts::new` merged the custom fonts into a clone of the then-current
            // built-in database; reuse it verbatim while that database is still the current one.
            (Arc::clone(database), Arc::clone(&self.data))
        } else {
            // The built-in fonts finished loading after this project's fonts were merged, so the
            // stored IDs point into a stale database. Merge again against the current built-ins.
            let mut db = (*fonts.database).clone();
            let mut ids = Vec::with_capacity(self.data.len());
            for (name, primary, sfnt) in &self.custom_sfnt {
                if let Some(id) = db
                    .load_font_source(usvg::fontdb::Source::Binary(Arc::clone(sfnt)))
                    .first()
                    .copied()
                {
                    ids.push((name.clone(), id));
                    if let Some(primary) = primary {
                        ids.push((primary.clone(), id));
                    }
                }
            }
            (Arc::new(db), Arc::new(ids))
        };
        *cache = Some(MergedFonts {
            builtin_generation: fonts.generation,
            database: Arc::clone(&database),
            custom_ids: Arc::clone(&custom_ids),
        });
        (database, custom_ids)
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn build_fonts_from_slots(
    slots: &[Option<Arc<Vec<u8>>>; 7],
    #[cfg(target_arch = "wasm32")] generation: u64,
) -> Fonts {
    use usvg::fontdb::{Database, Source};
    let mut database = Database::new();
    let ids = std::array::from_fn(|i| {
        let sfnt = sfnt_source(Arc::clone(slots[i].as_ref()?))?;
        database
            .load_font_source(Source::Binary(sfnt))
            .first()
            .copied()
    });
    database.set_sans_serif_family("Noto Sans");
    database.set_serif_family("Source Serif Pro");
    Fonts {
        database: Arc::new(database),
        ids,
        #[cfg(target_arch = "wasm32")]
        generation,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn builtin() -> Arc<Fonts> {
    static FONTS: OnceLock<Arc<Fonts>> = OnceLock::new();
    Arc::clone(FONTS.get_or_init(|| {
        use usvg::fontdb::{Database, Source};
        let mut database = Database::new();
        let ids = FONT_FILES.map(|bytes| {
            database
                .load_font_source(Source::Binary(Arc::new(bytes)))
                .first()
                .copied()
        });
        database.set_sans_serif_family("Noto Sans");
        database.set_serif_family("Source Serif Pro");
        Arc::new(Fonts {
            database: Arc::new(database),
            ids,
        })
    }))
}

#[cfg(target_arch = "wasm32")]
fn builtin() -> Arc<Fonts> {
    {
        let store = runtime_fonts()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((cached_gen, ref cached)) = store.cached_fonts
            && cached_gen == store.generation
        {
            return Arc::clone(cached);
        }
    }
    let mut store = runtime_fonts()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((cached_gen, ref cached)) = store.cached_fonts
        && cached_gen == store.generation
    {
        return Arc::clone(cached);
    }
    let built = Arc::new(build_fonts_from_slots(&store.builtins, store.generation));
    store.cached_fonts = Some((store.generation, Arc::clone(&built)));
    built
}

#[allow(dead_code)]
pub(crate) fn svg_options(project: &ProjectFonts) -> usvg::Options<'static> {
    svg_options_with_crisp(project, false)
}

pub(crate) fn svg_options_with_crisp(
    project: &ProjectFonts,
    crisp: bool,
) -> usvg::Options<'static> {
    let fonts = builtin();
    // Both targets share the cached merged database. On `wasm32` it is rebuilt only when the
    // built-in generation changes; on native the built-ins are static so the cache is built once.
    #[cfg(target_arch = "wasm32")]
    let (fontdb, custom_ids) = project.merged_fonts(&fonts);
    #[cfg(not(target_arch = "wasm32"))]
    let (fontdb, custom_ids) = (
        project
            .database
            .clone()
            .unwrap_or_else(|| Arc::clone(&fonts.database)),
        Arc::clone(&project.data),
    );
    let builtin_ids = fonts.ids;
    let mut options = usvg::Options {
        font_family: FAMILIES[0].into(),
        fontdb,
        font_resolver: usvg::FontResolver {
            select_font: Box::new(move |font, database| {
                for family in font.families() {
                    if let usvg::FontFamily::Named(name) = family
                        && let Some((_, id)) = custom_ids
                            .iter()
                            .find(|(family, _)| family.eq_ignore_ascii_case(name))
                    {
                        return Some(*id);
                    }
                }
                for family in font.families() {
                    let index = match family {
                        usvg::FontFamily::Named(name) => FAMILIES
                            .iter()
                            .position(|candidate| name.eq_ignore_ascii_case(candidate)),
                        usvg::FontFamily::SansSerif => Some(0),
                        usvg::FontFamily::Serif => Some(1),
                        _ => None,
                    };
                    if let Some(index) = index
                        && let Some(id) = builtin_ids[index]
                    {
                        return Some(id);
                    }
                }
                usvg::FontResolver::default_font_selector()(font, database)
                    .or(builtin_ids[0])
                    .or_else(|| builtin_ids.iter().flatten().next().copied())
            }),
            ..Default::default()
        },
        // Costume SVGs never link to external files: a non-`data:` `xlink:href` would otherwise
        // make `usvg`'s default string resolver `std::fs::read` an absolute or relative path
        // (bug #15). Only `data:` images stay supported.
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    if crisp {
        options.shape_rendering = usvg::ShapeRendering::CrispEdges;
    }
    options
}

/// 編集画面とステージで共有する、組み込み書体入りのデータベース。
pub fn paint_font_database() -> Arc<usvg::fontdb::Database> {
    Arc::clone(&builtin().database)
}

/// rw-paint と同じ書体解決で SVG を読むための設定。外部画像は開かない。
pub fn paint_svg_options() -> usvg::Options<'static> {
    svg_options(&ProjectFonts::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    #[test]
    fn decode_woff1_round_trips_minimal_sfnt() {
        // Construct a valid 1-table WOFF1 container wrapping a compressible dummy table.
        let orig_table = b"hello woff1 table data!! ".repeat(8);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&orig_table).unwrap();
        let comp_table = encoder.finish().unwrap();
        assert!(comp_table.len() < orig_table.len());

        let mut woff = Vec::new();
        woff.extend_from_slice(b"wOFF"); // signature
        woff.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // flavor
        let total_len = (44 + 20 + comp_table.len()) as u32;
        woff.extend_from_slice(&total_len.to_be_bytes());
        woff.extend_from_slice(&1u16.to_be_bytes()); // numTables
        woff.extend_from_slice(&0u16.to_be_bytes()); // reserved
        woff.extend_from_slice(&((12 + 16 + orig_table.len()) as u32).to_be_bytes()); // totalSfntSize
        woff.extend_from_slice(&[0u8; 24]); // rest of 44-byte header
        // Table directory entry (20 bytes)
        woff.extend_from_slice(b"head");
        woff.extend_from_slice(&64u32.to_be_bytes()); // offset
        woff.extend_from_slice(&(comp_table.len() as u32).to_be_bytes());
        woff.extend_from_slice(&(orig_table.len() as u32).to_be_bytes());
        woff.extend_from_slice(&0x1234_5678u32.to_be_bytes()); // checksum
        woff.extend_from_slice(&comp_table);

        let sfnt = decode_font_bytes(&woff).expect("should decode WOFF1");
        assert_eq!(&sfnt[0..4], &0x0001_0000u32.to_be_bytes());
        assert_eq!(&sfnt[12..16], b"head");
        assert_eq!(&sfnt[28..28 + orig_table.len()], orig_table.as_slice());
    }

    #[test]
    fn decode_woff2_converts_bundled_font() {
        let woff2 = rw_theme::text::CostumeFont::Pixel.woff2();
        assert_eq!(&woff2[..4], b"wOF2");
        let ttf = decode_font_bytes(woff2).expect("should decode WOFF2 to TTF");
        assert!(ttf.len() > 100);
        // Verify ttf-parser via fontdb accepts the decoded TTF
        let mut db = usvg::fontdb::Database::new();
        let ids = db.load_font_source(usvg::fontdb::Source::Binary(Arc::new(ttf)));
        assert!(!ids.is_empty());
    }

    #[test]
    fn runtime_paint_font_registration_and_slots_fallback() {
        // Custom font name registers and retrieves cleanly.
        let dummy_custom = b"custom-test-font-bytes".to_vec();
        install_paint_font("TestCustomFont", dummy_custom.clone());
        assert_eq!(
            paint_font_bytes("TestCustomFont"),
            Some(dummy_custom.clone())
        );
        assert_eq!(paint_font_bytes("testcustomfont"), Some(dummy_custom));
        assert_eq!(paint_font_bytes("DefinitelyMissingFont"), None);

        // Built-in lookup accepts family name, filename, and stem.
        assert_eq!(builtin_font_index("Sans Serif"), Some(0));
        assert_eq!(builtin_font_index("NotoSans-Medium.ttf"), Some(0));
        assert_eq!(builtin_font_index("NotoSans-Medium"), Some(0));
        assert_eq!(builtin_font_index("Grand9K-Pixel.ttf"), Some(5));
        assert_eq!(builtin_font_index("Scratch"), Some(6));

        // Empty runtime slots build gracefully (no panics) and loaded slot populates its ID.
        let mut slots: [Option<Arc<Vec<u8>>>; 7] = Default::default();
        let empty = build_fonts_from_slots(&slots);
        assert!(empty.ids.iter().all(Option::is_none));

        let pixel_bytes = paint_font_bytes("Pixel").expect("native Pixel font bytes");
        slots[5] = Some(Arc::new(pixel_bytes));
        let partial = build_fonts_from_slots(&slots);
        assert!(partial.ids[5].is_some());
        assert!(partial.ids[0].is_none());
    }
}
