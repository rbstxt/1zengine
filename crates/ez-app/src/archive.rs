//! `.1z` の読み書き。`ez-file` ができるまでは、このtraitの後ろに置く。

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

/// `ez-file` をつなぐまでの仮の実装。
pub struct Unavailable;

impl ArchiveFormat for Unavailable {
    fn read(&self, _bytes: &[u8]) -> Result<Archive, String> {
        Err("`.1z` の読み込みはまだ使えません".into())
    }

    fn write(&self, _project: &Project, _assets: &Assets) -> Result<Vec<u8>, String> {
        Err("`.1z` の保存はまだ使えません".into())
    }
}
