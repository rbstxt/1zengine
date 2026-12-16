// SPDX-License-Identifier: GPL-3.0-only
//! Thin platform I/O trait isolating Web (Browser APIs) and Native (OS filesystem/clock)
//! differences from shared host orchestration logic.

use std::collections::BTreeMap;

/// Platform-specific host capabilities required by `rw-host-core`.
///
/// Web implementations back this with `Date.now()`, Cache Storage / `localStorage` / IndexedDB,
/// and `window.location.origin`. Native implementations back it with `SystemTime`, local disk
/// storage, and `None` (or a configured app origin).
pub trait PlatformIo {
    /// Current wall-clock time in Unix milliseconds.
    fn now_ms(&self) -> u64;

    /// Read a cached binary blob by key.
    fn cache_get(&self, key: &str) -> Option<Vec<u8>>;

    /// Insert or overwrite a cached binary blob by key.
    fn cache_put(&mut self, key: &str, data: &[u8]);

    /// Delete a cached entry by key if present.
    fn cache_delete(&mut self, key: &str);

    /// Current host origin (e.g. `"https://turbowarp.org"` on Web, `None` on headless/native).
    fn origin(&self) -> Option<&str>;
}

/// Deterministic in-memory [`PlatformIo`] implementation for tests and headless native runs.
#[derive(Clone, Debug, Default)]
pub struct MemoryPlatformIo {
    now_ms: u64,
    cache: BTreeMap<String, Vec<u8>>,
    origin: Option<String>,
}

impl MemoryPlatformIo {
    /// Create an empty `MemoryPlatformIo` starting at timestamp `0` with no origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a `MemoryPlatformIo` initialized with the given Unix timestamp in milliseconds.
    pub fn with_time(now_ms: u64) -> Self {
        Self {
            now_ms,
            cache: BTreeMap::new(),
            origin: None,
        }
    }

    /// Create a `MemoryPlatformIo` initialized with the given origin string.
    pub fn with_origin(origin: impl Into<String>) -> Self {
        Self {
            now_ms: 0,
            cache: BTreeMap::new(),
            origin: Some(origin.into()),
        }
    }

    /// Set the current clock value in milliseconds.
    pub fn set_now_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// Advance the clock by `delta_ms` milliseconds (saturating on overflow).
    pub fn advance_ms(&mut self, delta_ms: u64) {
        self.now_ms = self.now_ms.saturating_add(delta_ms);
    }

    /// Set or clear the origin.
    pub fn set_origin(&mut self, origin: Option<String>) {
        self.origin = origin;
    }

    /// Number of entries currently stored in the in-memory cache.
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Remove all entries from the in-memory cache.
    pub fn cache_clear(&mut self) {
        self.cache.clear();
    }
}

impl PlatformIo for MemoryPlatformIo {
    fn now_ms(&self) -> u64 {
        self.now_ms
    }

    fn cache_get(&self, key: &str) -> Option<Vec<u8>> {
        self.cache.get(key).cloned()
    }

    fn cache_put(&mut self, key: &str, data: &[u8]) {
        self.cache.insert(key.to_owned(), data.to_vec());
    }

    fn cache_delete(&mut self, key: &str) {
        self.cache.remove(key);
    }

    fn origin(&self) -> Option<&str> {
        self.origin.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_platform_io_clock_cache_and_origin() {
        let mut io = MemoryPlatformIo::with_time(1_000);
        assert_eq!(io.now_ms(), 1_000);
        assert_eq!(io.origin(), None);

        io.advance_ms(2_500);
        assert_eq!(io.now_ms(), 3_500);

        io.set_origin(Some("https://rustwarp.example".to_string()));
        assert_eq!(io.origin(), Some("https://rustwarp.example"));

        assert_eq!(io.cache_get("k1"), None);
        io.cache_put("k1", b"hello");
        assert_eq!(io.cache_get("k1"), Some(b"hello".to_vec()));
        assert_eq!(io.cache_len(), 1);

        io.cache_delete("k1");
        assert_eq!(io.cache_get("k1"), None);
        assert_eq!(io.cache_len(), 0);
    }
}
