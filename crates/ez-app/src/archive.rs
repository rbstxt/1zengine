//! `.1z` の読み書き。実装はtraitの後ろに置き、エディター本体から差し替えられるようにする。

use std::{collections::BTreeMap, sync::Arc};

use ez_core::Project;

/// 素材の原本。キーは `assets/` の下のファイル名。
#[derive(Clone, Debug, Default)]
pub struct Assets {
    files: BTreeMap<String, Arc<[u8]>>,
}

impl Assets {
    pub fn insert(&mut self, name: String, data: Arc<[u8]>) {
        self.files.insert(name, data);
    }

    pub fn get(&self, name: &str) -> Option<&Arc<[u8]>> {
        self.files.get(name)
    }

    pub fn remove(&mut self, name: &str) -> Option<Arc<[u8]>> {
        self.files.remove(name)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Arc<[u8]>)> {
        self.files.iter().map(|(name, data)| (name.as_str(), data))
    }
}

pub struct Archive {
    pub project: Project,
    pub assets: Assets,
}

/// エラーは、そのまま利用者に見せる英語の文。
pub trait ArchiveFormat {
    fn read(&self, bytes: &[u8]) -> Result<Archive, String>;
    fn write(&self, project: &Project, assets: &Assets) -> Result<Vec<u8>, String>;
}

/// `ez-file` のZIP実装。
pub struct EzFileFormat;

fn file_error_text(error: ez_file::FileError) -> String {
    match error {
        ez_file::FileError::BrokenZip(error) => format!("Could not read the ZIP file: {error}"),
        ez_file::FileError::MissingProjectJson => "project.json is missing".to_owned(),
        ez_file::FileError::InvalidProject(error) => {
            format!("Could not read project.json: {error}")
        }
        ez_file::FileError::UnsupportedFormat(format) => {
            format!("Unsupported format: format {format}")
        }
        ez_file::FileError::MissingAsset(name) => format!("Missing asset: {name}"),
        ez_file::FileError::InvalidName(name) => format!("Invalid asset name: {name}"),
        ez_file::FileError::TooLarge => "The uncompressed size exceeds the 1 GiB limit".to_owned(),
        ez_file::FileError::WriteZip(error) => format!("Could not write the ZIP file: {error}"),
    }
}

impl ArchiveFormat for EzFileFormat {
    fn read(&self, bytes: &[u8]) -> Result<Archive, String> {
        let file = ez_file::EzFile::read(bytes).map_err(file_error_text)?;
        let mut assets = Assets::default();
        for (name, data) in file.assets {
            assets.insert(name, data);
        }
        Ok(Archive {
            project: file.project,
            assets,
        })
    }

    fn write(&self, project: &Project, assets: &Assets) -> Result<Vec<u8>, String> {
        let assets: BTreeMap<_, _> = assets
            .iter()
            .map(|(name, data)| (name.to_owned(), data.clone()))
            .collect();
        ez_file::EzFile {
            project: project.clone(),
            assets,
        }
        .write()
        .map_err(file_error_text)
    }
}
