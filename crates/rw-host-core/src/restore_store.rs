// SPDX-License-Identifier: GPL-3.0-only
//! On-disk storage for restore points.
//!
//! TurboWarp stores restore points in IndexedDB (`DATABASE_NAME = 'TW_RestorePoints'`,
//! `reference/scratch-gui/src/lib/tw-restore-point-api.js:33-38`). The native desktop shell keeps the
//! same metadata model but persists it under the OS application-data directory:
//!
//! ```text
//! <app data>/restore-points/
//!   metadata.json
//!   archives/<id>.sb3
//!   thumbnails/<id>.png
//! ```
//!
//! `metadata.json` is [`RestorePointManager`]'s serialized state (the IndexedDB `meta` store plus
//! the manager bookkeeping), so the same retention rules apply to both hosts.
//!
//! This module only deals with paths and bytes; choosing the application-data directory is the
//! native shell's job (`eframe::storage_dir`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::restore_points::RestorePointManager;

const METADATA_FILE: &str = "metadata.json";
const ARCHIVE_DIR: &str = "archives";
const THUMBNAIL_DIR: &str = "thumbnails";

/// Filesystem-backed restore point store rooted at an application-data subdirectory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreStore {
    root: PathBuf,
}

impl RestoreStore {
    /// Create a store rooted at `root` (the directory is created on first write).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Root directory of this store.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn metadata_path(&self) -> PathBuf {
        self.root.join(METADATA_FILE)
    }

    fn archive_dir(&self) -> PathBuf {
        self.root.join(ARCHIVE_DIR)
    }

    fn thumbnail_dir(&self) -> PathBuf {
        self.root.join(THUMBNAIL_DIR)
    }

    /// Path of the `.sb3` archive belonging to restore point `id`.
    pub fn archive_path(&self, id: u64) -> PathBuf {
        self.archive_dir().join(format!("{id}.sb3"))
    }

    /// Path of the PNG thumbnail belonging to restore point `id`.
    pub fn thumbnail_path(&self, id: u64) -> PathBuf {
        self.thumbnail_dir().join(format!("{id}.png"))
    }

    /// Load the persisted manager, or `None` when no restore point has ever been saved.
    ///
    /// A metadata file that is present but unreadable (truncated, hand-edited, encrypted) is an
    /// `InvalidData` error rather than an empty database: the caller must not treat "I could not
    /// read the index" as "there is nothing to keep". TurboWarp repairs individual damaged fields
    /// (`parseMetadata`, `tw-restore-point-api.js:75-100`) and never deletes stored data because a
    /// read failed, so a caller that gets this error keeps the archives on disk for recovery.
    pub fn load_manager(&self) -> io::Result<Option<RestorePointManager>> {
        let path = self.metadata_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        match RestorePointManager::from_metadata_json(&String::from_utf8_lossy(&bytes)) {
            Ok(manager) => Ok(Some(manager)),
            Err(err) => {
                log_store_error(&format!(
                    "could not read restore point metadata {}: {err}",
                    path.display()
                ));
                Err(io::Error::new(io::ErrorKind::InvalidData, err))
            }
        }
    }

    /// Persist the manager metadata (written atomically through a sibling temp file).
    pub fn save_manager(&self, manager: &RestorePointManager) -> io::Result<()> {
        let json = manager
            .to_metadata_json()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        self.write_atomic(&self.metadata_path(), json.as_bytes())
    }

    /// Write a restore point `.sb3` archive.
    pub fn write_archive(&self, id: u64, bytes: &[u8]) -> io::Result<()> {
        self.write_atomic(&self.archive_path(id), bytes)
    }

    /// Read a restore point `.sb3` archive.
    pub fn read_archive(&self, id: u64) -> io::Result<Option<Vec<u8>>> {
        read_optional(&self.archive_path(id))
    }

    /// Write a restore point PNG thumbnail.
    pub fn write_thumbnail(&self, id: u64, png: &[u8]) -> io::Result<()> {
        self.write_atomic(&self.thumbnail_path(id), png)
    }

    /// Read a restore point PNG thumbnail.
    pub fn read_thumbnail(&self, id: u64) -> io::Result<Option<Vec<u8>>> {
        read_optional(&self.thumbnail_path(id))
    }

    /// Remove every file belonging to restore point `id`. Missing files are ignored.
    pub fn remove(&self, id: u64) {
        for path in [self.archive_path(id), self.thumbnail_path(id)] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => log_store_error(&format!(
                    "failed to remove restore point file {}: {err}",
                    path.display()
                )),
            }
        }
    }

    /// Remove files that do not belong to a retained restore point
    /// (`removeExtraneousData` in `tw-restore-point-api.js:104-140`).
    pub fn prune_unreferenced(&self, manager: &RestorePointManager) {
        let retain: Vec<String> = manager
            .list_newest_first()
            .iter()
            .map(|entry| entry.id.to_string())
            .collect();
        for (dir, extension) in [
            (self.archive_dir(), "sb3"),
            (self.thumbnail_dir(), "png"),
        ] {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if path.extension().and_then(|e| e.to_str()) != Some(extension) {
                    continue;
                }
                if !retain.iter().any(|id| id == stem) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }

    /// Delete every stored file (used by "delete all").
    pub fn clear(&self) {
        for dir in [self.archive_dir(), self.thumbnail_dir()] {
            let _ = fs::remove_dir_all(&dir);
        }
        let _ = fs::remove_file(self.metadata_path());
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension(format!(
            "{}.tmp",
            path.extension().and_then(|e| e.to_str()).unwrap_or("data")
        ));
        fs::write(&tmp, bytes)?;
        match fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(rename_err) => {
                // Windows cannot always rename over an existing file.
                match fs::remove_file(path) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => {
                        let _ = fs::remove_file(&tmp);
                        return Err(rename_err);
                    }
                }
                match fs::rename(&tmp, path) {
                    Ok(()) => Ok(()),
                    Err(err) => {
                        let _ = fs::remove_file(&tmp);
                        Err(err)
                    }
                }
            }
        }
    }
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn log_store_error(message: &str) {
    // `rw-host-core` intentionally has no `log` dependency; print to stderr only for
    // storage-level failures that would otherwise be silent.
    eprintln!("[rw-host-core] {message}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::restore_points::{RestorePointInput, RestorePointKind};

    fn temp_store(label: &str) -> (PathBuf, RestoreStore) {
        let dir = std::env::temp_dir().join(format!(
            "rustwarp_restore_store_{label}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        (dir.clone(), RestoreStore::new(dir))
    }

    fn input(title: &str, kind: RestorePointKind) -> RestorePointInput {
        RestorePointInput {
            title: title.into(),
            kind,
            project_size: 128,
            thumbnail_size: 4,
            thumbnail_width: 480,
            thumbnail_height: 360,
            assets: [("asset.svg".to_string(), 64)].into_iter().collect(),
        }
    }

    #[test]
    fn metadata_and_archives_round_trip_on_disk() {
        let (dir, store) = temp_store("round_trip");
        assert!(store.load_manager().unwrap().is_none());

        let mut manager = RestorePointManager::default();
        let (id, _) = manager.add_snapshot(input("Demo", RestorePointKind::Manual), 5_000);
        store.save_manager(&manager).unwrap();
        store.write_archive(id, b"archive-bytes").unwrap();
        store.write_thumbnail(id, b"png").unwrap();

        let loaded = store.load_manager().unwrap().unwrap();
        assert_eq!(loaded, manager);
        assert_eq!(store.read_archive(id).unwrap().unwrap(), b"archive-bytes");
        assert_eq!(store.read_thumbnail(id).unwrap().unwrap(), b"png");

        store.remove(id);
        assert!(store.read_archive(id).unwrap().is_none());
        assert!(store.read_thumbnail(id).unwrap().is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_metadata_is_reported_and_prune_removes_orphans() {
        let (dir, store) = temp_store("corrupt");
        fs::create_dir_all(dir.join("archives")).unwrap();
        fs::write(dir.join("metadata.json"), b"{not json").unwrap();
        let err = store
            .load_manager()
            .expect_err("corrupt metadata must not read as an empty database");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        fs::write(dir.join("archives").join("7.sb3"), b"orphan").unwrap();
        let manager = RestorePointManager::default();
        store.prune_unreferenced(&manager);
        assert!(!dir.join("archives").join("7.sb3").exists());

        store.write_archive(1, b"keep").unwrap();
        store.clear();
        assert!(!dir.exists() || fs::read_dir(&dir).unwrap().count() == 0);
        let _ = fs::remove_dir_all(dir);
    }
}
