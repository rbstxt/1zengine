//! Embedded translation table parsing.
//!
//! The format is produced by `tools/gen.mjs`; see the header of that file for
//! the byte layout. Blobs are embedded with `include_bytes!`, so every string
//! can be borrowed with a `'static` lifetime; parsing only allocates the
//! index vector for a locale the first time it is used.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn u16(&mut self) -> Option<u16> {
        let bytes = self.bytes.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes = self.bytes.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn str(&mut self) -> Option<&'a str> {
        let len = self.u16()? as usize;
        let bytes = self.bytes.get(self.pos..self.pos + len)?;
        self.pos += len;
        std::str::from_utf8(bytes).ok()
    }
}

/// A parsed locale table: `(key index, translation)` sorted by key index.
pub(crate) struct Table {
    entries: Vec<(u16, &'static str)>,
}

impl Table {
    fn validate(blob: &[u8]) -> bool {
        let mut cursor = Cursor::new(blob);
        let Some(count) = cursor.u32() else {
            return false;
        };
        let count = count as usize;
        if count > blob.len() / 4 {
            return false;
        }
        for _ in 0..count {
            if cursor.u16().is_none() || cursor.str().is_none() {
                return false;
            }
        }
        true
    }

    fn parse(blob: &'static [u8]) -> Option<Self> {
        let mut cursor = Cursor::new(blob);
        let count = cursor.u32()? as usize;
        // A count larger than the remaining bytes can only be corrupt data;
        // bail out instead of reserving gigabytes.
        if count > blob.len() / 4 {
            return None;
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let key = cursor.u16()?;
            let value = cursor.str()?;
            entries.push((key, value));
        }
        entries.sort_unstable_by_key(|(key, _)| *key);
        Some(Self { entries })
    }

    pub(crate) fn get(&self, key_index: usize) -> Option<&'static str> {
        let key = u16::try_from(key_index).ok()?;
        let position = self.entries.binary_search_by_key(&key, |(k, _)| *k).ok()?;
        Some(self.entries[position].1)
    }
}

fn parse_keys(blob: &'static [u8]) -> Vec<&'static str> {
    let mut cursor = Cursor::new(blob);
    let Some(count) = cursor.u32() else {
        return Vec::new();
    };
    let count = count as usize;
    if count > blob.len() / 3 {
        return Vec::new();
    }
    let mut keys = Vec::with_capacity(count);
    for _ in 0..count {
        let Some(key) = cursor.str() else {
            return Vec::new();
        };
        keys.push(key);
    }
    keys
}

/// One message namespace (`gui`, `blocks`, `addons`): a sorted key list shared
/// by every locale, an English fallback table and one blob per locale.
pub(crate) struct Namespace {
    keys_blob: &'static [u8],
    english_blob: &'static [u8],
    blobs: &'static [&'static [u8]],
    keys: OnceLock<Vec<&'static str>>,
    english: OnceLock<Option<Table>>,
    tables: OnceLock<Vec<OnceLock<Option<Table>>>>,
    dynamic: OnceLock<RwLock<HashMap<usize, Table>>>,
}

impl Namespace {
    pub(crate) const fn new(
        keys_blob: &'static [u8],
        english_blob: &'static [u8],
        blobs: &'static [&'static [u8]],
    ) -> Self {
        Self {
            keys_blob,
            english_blob,
            blobs,
            keys: OnceLock::new(),
            english: OnceLock::new(),
            tables: OnceLock::new(),
            dynamic: OnceLock::new(),
        }
    }

    fn keys(&self) -> &[&'static str] {
        self.keys.get_or_init(|| parse_keys(self.keys_blob))
    }

    fn english(&self) -> Option<&Table> {
        self.english
            .get_or_init(|| Table::parse(self.english_blob))
            .as_ref()
    }

    fn dynamic_map(&self) -> &RwLock<HashMap<usize, Table>> {
        self.dynamic.get_or_init(|| RwLock::new(HashMap::new()))
    }

    /// Installs a dynamically fetched locale blob for `locale_index`.
    /// Validates the binary table before retaining it and is idempotent per locale.
    pub(crate) fn install_dynamic(&self, locale_index: usize, blob: Vec<u8>) -> bool {
        if !Table::validate(&blob) {
            return false;
        }
        let mut map = self
            .dynamic_map()
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if map.contains_key(&locale_index) {
            return true;
        }
        let leaked: &'static [u8] = Box::leak(blob.into_boxed_slice());
        let Some(table) = Table::parse(leaked) else {
            return false;
        };
        map.insert(locale_index, table);
        true
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn has_dynamic(&self, locale_index: usize) -> bool {
        self.dynamic.get().is_some_and(|lock| {
            lock.read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .contains_key(&locale_index)
        })
    }

    #[cfg(test)]
    pub(crate) fn remove_dynamic(&self, locale_index: usize) {
        if let Some(lock) = self.dynamic.get() {
            lock.write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&locale_index);
        }
    }

    fn table(&self, locale_index: usize) -> Option<&Table> {
        let tables = self
            .tables
            .get_or_init(|| (0..self.blobs.len()).map(|_| OnceLock::new()).collect());
        tables
            .get(locale_index)?
            .get_or_init(|| Table::parse(self.blobs[locale_index]))
            .as_ref()
    }

    #[cfg(test)]
    pub(crate) fn key_index_pub(&self, id: &str) -> Option<usize> {
        self.key_index(id)
    }

    fn key_index(&self, id: &str) -> Option<usize> {
        self.keys().binary_search(&id).ok()
    }

    /// Translation in exactly this locale, if the locale has one.
    pub(crate) fn translation(&self, locale_index: usize, id: &str) -> Option<&'static str> {
        let key = self.key_index(id)?;
        if let Some(lock) = self.dynamic.get() {
            let map = lock.read().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(table) = map.get(&locale_index) {
                return table.get(key);
            }
        }
        self.table(locale_index)?.get(key)
    }

    /// Translation in this locale, falling back to English.
    #[allow(dead_code)]
    pub(crate) fn message(&self, locale_index: usize, id: &str) -> Option<&'static str> {
        self.message_with_fallback(locale_index, None, id)
    }

    /// Translation in this locale, optionally trying a regional parent locale before English.
    pub(crate) fn message_with_fallback(
        &self,
        locale_index: usize,
        fallback_index: Option<usize>,
        id: &str,
    ) -> Option<&'static str> {
        if let Some(value) = self.translation(locale_index, id) {
            return Some(value);
        }
        if let Some(parent) = fallback_index
            && let Some(value) = self.translation(parent, id)
        {
            return Some(value);
        }
        let key = self.key_index(id)?;
        self.english()?.get(key)
    }

    /// All non-empty `(key, message)` pairs in this locale (falling back to English).
    pub(crate) fn all_messages(&self, locale_index: usize) -> Vec<(&'static str, &'static str)> {
        let keys = self.keys();
        let english = self.english();
        if let Some(lock) = self.dynamic.get() {
            let map = lock.read().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(table) = map.get(&locale_index) {
                let mut out = Vec::with_capacity(keys.len());
                for (i, &key) in keys.iter().enumerate() {
                    if let Some(val) = table.get(i).or_else(|| english.and_then(|e| e.get(i)))
                        && !val.is_empty()
                    {
                        out.push((key, val));
                    }
                }
                return out;
            }
        }
        let table = self.table(locale_index);
        let mut out = Vec::with_capacity(keys.len());
        for (i, &key) in keys.iter().enumerate() {
            if let Some(val) = table
                .and_then(|t| t.get(i))
                .or_else(|| english.and_then(|e| e.get(i)))
                && !val.is_empty()
            {
                out.push((key, val));
            }
        }
        out
    }

    /// Test hook: parses a locale blob and returns its entry count.
    #[cfg(test)]
    pub(crate) fn parsed_entries(&self, locale_index: usize) -> Option<usize> {
        self.table(locale_index).map(|table| table.entries.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keys_and_tables() {
        // Built by hand, mirroring the generator's layout.
        let mut keys = Vec::new();
        keys.extend_from_slice(&2u32.to_le_bytes());
        for key in ["a.b", "c.d"] {
            keys.extend_from_slice(&(key.len() as u16).to_le_bytes());
            keys.extend_from_slice(key.as_bytes());
        }
        let keys: &'static [u8] = Box::leak(keys.into_boxed_slice());

        let mut blob = Vec::new();
        blob.extend_from_slice(&1u32.to_le_bytes());
        blob.extend_from_slice(&1u16.to_le_bytes()); // key index 1 ("c.d")
        blob.extend_from_slice(&3u16.to_le_bytes());
        blob.extend_from_slice(b"xyz");
        let blob: &'static [u8] = Box::leak(blob.into_boxed_slice());

        let table = Table::parse(blob).expect("valid table");
        assert_eq!(table.get(1), Some("xyz"));
        assert_eq!(table.get(0), None);

        let blobs: &'static [&'static [u8]] = Box::leak(vec![blob].into_boxed_slice());
        let namespace = Namespace::new(keys, blob, blobs);
        assert_eq!(namespace.message(0, "c.d"), Some("xyz"));
        assert_eq!(namespace.message(0, "a.b"), None);
        assert_eq!(namespace.message(0, "missing"), None);
    }

    #[test]
    fn rejects_truncated_blobs() {
        let blob: &'static [u8] = Box::leak(vec![9, 0, 0, 0, 1].into_boxed_slice());
        assert!(Table::parse(blob).is_none());
    }

    #[test]
    fn dynamic_namespace_install_and_fallback() {
        let mut keys = Vec::new();
        keys.extend_from_slice(&2u32.to_le_bytes());
        for key in ["a.b", "c.d"] {
            keys.extend_from_slice(&(key.len() as u16).to_le_bytes());
            keys.extend_from_slice(key.as_bytes());
        }
        let keys: &'static [u8] = Box::leak(keys.into_boxed_slice());

        let mut en_blob = Vec::new();
        en_blob.extend_from_slice(&2u32.to_le_bytes());
        for (idx, val) in [(0u16, "Alpha"), (1u16, "Beta")] {
            en_blob.extend_from_slice(&idx.to_le_bytes());
            en_blob.extend_from_slice(&(val.len() as u16).to_le_bytes());
            en_blob.extend_from_slice(val.as_bytes());
        }
        let en_blob: &'static [u8] = Box::leak(en_blob.into_boxed_slice());

        // Simulates wasm32 where embedded non-English blobs are empty.
        let ns = Namespace::new(keys, en_blob, &[]);
        assert!(!ns.has_dynamic(5));
        assert_eq!(ns.message(5, "a.b"), Some("Alpha"));
        assert_eq!(ns.message(5, "c.d"), Some("Beta"));
        assert!(!ns.install_dynamic(5, vec![9, 0, 0, 0, 1]));
        assert!(!ns.has_dynamic(5));

        let mut dyn_blob = Vec::new();
        dyn_blob.extend_from_slice(&1u32.to_le_bytes());
        dyn_blob.extend_from_slice(&0u16.to_le_bytes());
        let val = "アルファ";
        dyn_blob.extend_from_slice(&(val.len() as u16).to_le_bytes());
        dyn_blob.extend_from_slice(val.as_bytes());

        assert!(ns.install_dynamic(5, dyn_blob));
        assert!(ns.has_dynamic(5));
        assert_eq!(ns.message(5, "a.b"), Some("アルファ"));
        // Missing key in dynamic table still falls back to English.
        assert_eq!(ns.message(5, "c.d"), Some("Beta"));
        assert_eq!(
            ns.all_messages(5),
            vec![("a.b", "アルファ"), ("c.d", "Beta")]
        );
    }
}
