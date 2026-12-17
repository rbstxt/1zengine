//! メニューから開ける約10秒のサンプル作品。
//! 中身は `tools/make_sample.py` が書いた `assets/sample.1z`。

use ez_core::Project;

use crate::archive::Assets;

const SAMPLE: &[u8] = include_bytes!("../../assets/sample.1z");

pub fn project_assets() -> (Project, Assets) {
    let file = ez_file::EzFile::read(SAMPLE).expect("failed to read sample.1z");
    let mut assets = Assets::default();
    for (name, bytes) in file.assets {
        assets.insert(name, bytes);
    }
    (file.project, assets)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use ez_file::EzFile;

    fn sample_file() -> EzFile {
        let (project, assets) = project_assets();
        EzFile {
            project,
            assets: assets
                .iter()
                .map(|(name, bytes)| (name.to_owned(), Arc::clone(bytes)))
                .collect(),
        }
    }

    #[test]
    fn archive_roundtrip() {
        let file = sample_file();
        let bytes = file.write().unwrap();
        let read = EzFile::read(&bytes).unwrap();
        assert_eq!(read, file);
    }

    #[test]
    fn sb3_builds() {
        let file = sample_file();
        let built = ez_build::build(&file, &ez_build::BuildOptions::default())
            .unwrap_or_else(|errors| panic!("failed to build sb3: {errors:?}"));
        assert!(!built.sb3.is_empty());
    }
}
