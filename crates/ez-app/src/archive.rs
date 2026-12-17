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

    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.files.retain(|name, _| keep(name));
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

/// エラーは、そのまま利用者に見せる日本語の文。
pub trait ArchiveFormat {
    fn read(&self, bytes: &[u8]) -> Result<Archive, String>;
    fn write(&self, project: &Project, assets: &Assets) -> Result<Vec<u8>, String>;
}

/// `ez-file` のZIP実装。
pub struct EzFileFormat;

impl ArchiveFormat for EzFileFormat {
    fn read(&self, bytes: &[u8]) -> Result<Archive, String> {
        let file = ez_file::EzFile::read(bytes).map_err(|error| error.to_string())?;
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
        .map_err(|error| error.to_string())
    }
}
