//! `.1z`（ZIP）の読み書き。
//!
//! `project.json` に [`Project`] を、`assets/<file>` に素材の原本を入れる。
//! `<file>` は `Costume::file` と `Sound::file` の値。

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write as _};
use std::sync::Arc;

use ez_core::{Project, ProjectError};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

/// 展開後の合計サイズの上限。
const MAX_TOTAL_SIZE: u64 = 1024 * 1024 * 1024;

/// `.1z` を読んだ結果。
#[derive(Clone, Debug, PartialEq)]
pub struct EzFile {
    pub project: Project,
    /// 素材名（`<file>`）から原本への対応。
    pub assets: BTreeMap<String, Arc<[u8]>>,
}

#[derive(Debug)]
pub enum FileError {
    /// ZIPとして読めない。
    BrokenZip(String),
    /// `project.json` がない。
    MissingProjectJson,
    /// `project.json` が読めない（`format` 不一致以外）。
    InvalidProject(String),
    /// 対応していない `format`。
    UnsupportedFormat(u32),
    /// 参照された素材が ZIP にない、または書き出すときに揃っていない。
    MissingAsset(String),
    /// 素材名が不正（`..`、絶対パス、区切りを含むなど）。
    InvalidName(String),
    /// 展開後の合計サイズが上限を超えた。
    TooLarge,
    /// ZIPを書き出せない。
    WriteZip(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BrokenZip(error) => write!(f, "Could not read the ZIP file: {error}"),
            Self::MissingProjectJson => write!(f, "project.json is missing"),
            Self::InvalidProject(error) => write!(f, "Could not read project.json: {error}"),
            Self::UnsupportedFormat(format) => {
                write!(f, "Unsupported project format: {format}")
            }
            Self::MissingAsset(name) => write!(f, "Missing asset: {name}"),
            Self::InvalidName(name) => write!(f, "Invalid asset name: {name}"),
            Self::TooLarge => write!(f, "The uncompressed size exceeds the 1 GiB limit"),
            Self::WriteZip(error) => write!(f, "Could not write the ZIP file: {error}"),
        }
    }
}

impl std::error::Error for FileError {}

fn validate_asset_name(name: &str) -> Result<(), FileError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.chars().any(|c| c.is_control())
    {
        return Err(FileError::InvalidName(name.to_owned()));
    }
    Ok(())
}

fn referenced_assets(project: &Project) -> Result<BTreeSet<String>, FileError> {
    let mut names = BTreeSet::new();
    for costume in &project.costumes {
        validate_asset_name(&costume.file)?;
        names.insert(costume.file.clone());
    }
    for sound in &project.sounds {
        validate_asset_name(&sound.file)?;
        names.insert(sound.file.clone());
    }
    Ok(names)
}

/// 宣言サイズを信用せず、実際に読みながら上限を確認する。
fn read_limited<R: Read>(mut reader: R, total: &mut u64) -> Result<Vec<u8>, FileError> {
    let mut out = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| FileError::BrokenZip(error.to_string()))?;
        if read == 0 {
            break;
        }
        *total = total.saturating_add(read as u64);
        if *total > MAX_TOTAL_SIZE {
            return Err(FileError::TooLarge);
        }
        out.extend_from_slice(&buffer[..read]);
    }
    Ok(out)
}

fn compression_method(name: &str) -> CompressionMethod {
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        // すでに圧縮されている形式は格納する。
        "png" | "jpg" | "jpeg" | "mp3" => CompressionMethod::Stored,
        _ => CompressionMethod::Deflated,
    }
}

/// 素材ファイル名を作るためのSHA-256。読み込みと同時に少しずつ進められる。
pub struct AssetNameHasher {
    inner: Sha256,
}

impl AssetNameHasher {
    pub fn new() -> Self {
        Self {
            inner: Sha256::new(),
        }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.inner.update(bytes);
    }

    pub fn finish_name(self, extension: &str) -> String {
        let digest = self.inner.finalize();
        let mut name = String::with_capacity(digest.len() * 2);
        for byte in digest {
            name.push_str(&format!("{byte:02x}"));
        }
        let extension: String = extension
            .trim_start_matches('.')
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if !extension.is_empty() {
            name.push('.');
            name.push_str(&extension);
        }
        name
    }
}

impl Default for AssetNameHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// 中身のSHA-256と拡張子から素材ファイル名を作る。
pub fn asset_file_name(bytes: &[u8], extension: &str) -> String {
    let mut hasher = AssetNameHasher::new();
    hasher.update(bytes);
    hasher.finish_name(extension)
}

impl EzFile {
    pub fn read(bytes: &[u8]) -> Result<Self, FileError> {
        let mut archive =
            ZipArchive::new(Cursor::new(bytes)).map_err(|e| FileError::BrokenZip(e.to_string()))?;

        let mut project_index = None;
        let mut asset_indexes: BTreeMap<String, usize> = BTreeMap::new();
        for index in 0..archive.len() {
            let (name, is_dir) = {
                let file = archive
                    .by_index(index)
                    .map_err(|e| FileError::BrokenZip(e.to_string()))?;
                (file.name().to_owned(), file.is_dir())
            };
            if is_dir {
                continue;
            }
            if name == "project.json" {
                project_index = Some(index);
            } else if let Some(asset_name) = name.strip_prefix("assets/") {
                validate_asset_name(asset_name)?;
                asset_indexes.insert(asset_name.to_owned(), index);
            }
        }

        let project_index = project_index.ok_or(FileError::MissingProjectJson)?;

        let mut total: u64 = 0;
        let project_bytes = {
            let file = archive
                .by_index(project_index)
                .map_err(|e| FileError::BrokenZip(e.to_string()))?;
            read_limited(file, &mut total)?
        };
        let project_json = String::from_utf8(project_bytes)
            .map_err(|e| FileError::InvalidProject(e.to_string()))?;
        let project = Project::from_json(&project_json).map_err(|error| match error {
            ProjectError::Format(format) => FileError::UnsupportedFormat(format),
            other => FileError::InvalidProject(other.to_string()),
        })?;

        let referenced = referenced_assets(&project)?;
        let mut assets = BTreeMap::new();
        for name in referenced {
            let index = asset_indexes
                .get(&name)
                .copied()
                .ok_or_else(|| FileError::MissingAsset(name.clone()))?;
            let bytes = {
                let file = archive
                    .by_index(index)
                    .map_err(|e| FileError::BrokenZip(e.to_string()))?;
                read_limited(file, &mut total)?
            };
            assets.insert(name, Arc::from(bytes.into_boxed_slice()));
        }

        Ok(Self { project, assets })
    }

    pub fn write(&self) -> Result<Vec<u8>, FileError> {
        let referenced = referenced_assets(&self.project)?;
        let project_json = self
            .project
            .to_json()
            .map_err(|error| FileError::InvalidProject(error.to_string()))?;

        // (エントリ名, 中身, 圧縮方式)。参照されていない素材は書かない。
        let mut entries: Vec<(String, &[u8], CompressionMethod)> = Vec::new();
        for name in &referenced {
            let bytes = self
                .assets
                .get(name)
                .ok_or_else(|| FileError::MissingAsset(name.clone()))?;
            entries.push((format!("assets/{name}"), bytes, compression_method(name)));
        }
        entries.push((
            "project.json".to_owned(),
            project_json.as_bytes(),
            CompressionMethod::Deflated,
        ));
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        // 決定的な出力にするため、時刻は固定する。
        let fixed_time = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap_or_default();
        for (name, bytes, method) in entries {
            let options = SimpleFileOptions::default()
                .compression_method(method)
                .last_modified_time(fixed_time);
            writer
                .start_file(&name, options)
                .map_err(|e| FileError::WriteZip(e.to_string()))?;
            writer
                .write_all(bytes)
                .map_err(|e| FileError::WriteZip(e.to_string()))?;
        }
        let cursor = writer
            .finish()
            .map_err(|e| FileError::WriteZip(e.to_string()))?;
        Ok(cursor.into_inner())
    }

    /// 中身のSHA-256と拡張子からファイル名を作り、素材を追加してその名前を返す。
    /// 同じ中身がすでにある場合は、それを使い回す。
    pub fn add_asset(&mut self, bytes: Vec<u8>, extension: &str) -> String {
        let name = asset_file_name(&bytes, extension);
        match self.assets.get(&name) {
            Some(existing) if **existing == bytes[..] => {}
            _ => {
                self.assets
                    .insert(name.clone(), Arc::from(bytes.into_boxed_slice()));
            }
        }
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ez_core::{Costume, FORMAT, Sound, Stage, Timeline};

    fn sample_project() -> Project {
        Project {
            format: FORMAT,
            name: "テスト".to_owned(),
            stage: Stage {
                width: 480,
                height: 360,
                fps: 30.0,
            },
            timeline: Timeline {
                bpm: 120.0,
                offset: 0.0,
                end: 4.0,
                music: None,
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: Vec::new(),
            functions: Vec::new(),
            init: Vec::new(),
            frame: Vec::new(),
            costumes: vec![Costume {
                group: None,
                name: "コスチューム1".to_owned(),
                file: "a.png".to_owned(),
                center: [0.0, 0.0],
                size: [10.0, 10.0],
            }],
            sounds: vec![Sound {
                name: "音1".to_owned(),
                file: "b.svg".to_owned(),
                edits: ez_core::EditList::new(),
            }],
        }
    }

    fn sample_file() -> EzFile {
        let mut assets = BTreeMap::new();
        assets.insert(
            "a.png".to_owned(),
            Arc::from(vec![1u8, 2, 3].into_boxed_slice()),
        );
        assets.insert(
            "b.svg".to_owned(),
            Arc::from(b"<svg/>".to_vec().into_boxed_slice()),
        );
        // 参照されていない素材。
        assets.insert(
            "unused.txt".to_owned(),
            Arc::from(vec![9u8].into_boxed_slice()),
        );
        EzFile {
            project: sample_project(),
            assets,
        }
    }

    /// テスト用に、指定したエントリだけのZIPを作る。
    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let time = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap_or_default();
        for &(name, bytes) in entries {
            writer
                .start_file(name, SimpleFileOptions::default().last_modified_time(time))
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn roundtrip_and_deterministic() {
        let file = sample_file();
        let bytes1 = file.write().unwrap();
        let bytes2 = file.write().unwrap();
        assert_eq!(bytes1, bytes2);

        let read = EzFile::read(&bytes1).unwrap();
        assert_eq!(read.project, file.project);
        assert_eq!(read.assets.len(), 2);
        assert_eq!(&*read.assets["a.png"], &[1u8, 2, 3][..]);
        assert_eq!(&*read.assets["b.svg"], &b"<svg/>"[..]);
        assert!(!read.assets.contains_key("unused.txt"));
    }

    #[test]
    fn sound_edits_roundtrip_and_empty_edits_stay_hidden() {
        let mut file = sample_file();
        file.project.sounds[0]
            .edits
            .push(ez_core::EditOp::Trim { start: 4, end: 20 });
        let bytes = file.write().unwrap();
        let read = EzFile::read(&bytes).unwrap();
        assert_eq!(read.project.sounds[0].edits, file.project.sounds[0].edits);

        file.project.sounds[0].edits = ez_core::EditList::new();
        let unedited = file.write().unwrap();
        let mut archive = ZipArchive::new(Cursor::new(&unedited)).unwrap();
        let mut project_json = String::new();
        archive
            .by_name("project.json")
            .unwrap()
            .read_to_string(&mut project_json)
            .unwrap();
        assert!(!project_json.contains("edits"));
    }

    #[test]
    fn old_sound_without_edits_loads() {
        let file = sample_file();
        let bytes = file.write().unwrap();
        let read = EzFile::read(&bytes).unwrap();
        assert!(read.project.sounds[0].edits.is_empty());
    }

    #[test]
    fn costume_group_is_optional_and_roundtrips() {
        let mut project = sample_project();
        let json = project.to_json().unwrap();
        assert!(!json.contains("\"group\""));
        let read = Project::from_json(&json).unwrap();
        assert_eq!(read.costumes[0].group.as_deref(), None);

        project.costumes[0].group = Some("Group".into());
        let json = project.to_json().unwrap();
        let read = Project::from_json(&json).unwrap();
        assert_eq!(read.costumes[0].group.as_deref(), Some("Group"));
    }

    #[test]
    fn add_asset_deduplicates() {
        let mut file = sample_file();
        let before = file.assets.len();
        let first = file.add_asset(vec![1, 2, 3], "png");
        let second = file.add_asset(vec![1, 2, 3], ".PNG");
        assert_eq!(first, second);
        assert_eq!(file.assets.len(), before + 1);
        let hash = first.strip_suffix(".png").unwrap();
        assert!(hash.len() >= 32 && hash.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn broken_zip() {
        assert!(matches!(
            EzFile::read(b"not a zip"),
            Err(FileError::BrokenZip(_))
        ));
    }

    #[test]
    fn missing_project_json() {
        let bytes = zip_with(&[("assets/a.png", &[1u8][..])]);
        assert!(matches!(
            EzFile::read(&bytes),
            Err(FileError::MissingProjectJson)
        ));
    }

    #[test]
    fn unsupported_format() {
        let mut project = sample_project();
        project.format = FORMAT + 1;
        project.costumes.clear();
        project.sounds.clear();
        let bytes = zip_with(&[("project.json", project.to_json().unwrap().as_bytes())]);
        assert!(matches!(
            EzFile::read(&bytes),
            Err(FileError::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn missing_asset() {
        let project = sample_project();
        let bytes = zip_with(&[("project.json", project.to_json().unwrap().as_bytes())]);
        assert!(matches!(
            EzFile::read(&bytes),
            Err(FileError::MissingAsset(_))
        ));
    }

    #[test]
    fn invalid_names() {
        for bad in ["../evil.png", "/tmp/evil.png", "..\\evil.png", "sub/a.png"] {
            let mut project = sample_project();
            project.costumes[0].file = bad.to_owned();
            project.sounds.clear();
            let bytes = zip_with(&[("project.json", project.to_json().unwrap().as_bytes())]);
            assert!(
                matches!(EzFile::read(&bytes), Err(FileError::InvalidName(_))),
                "{bad}"
            );
        }
    }
}
