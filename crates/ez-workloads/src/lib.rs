//! 速さの計測に使う `.1z` をコードで組み立てる。
//!
//! 題材は `docs/spec.md` の「速さの目標」にある表の下のもの。性質の違う題材を
//! そろえ、特定の作品に偏った最適化が効かないようにする。
//! すべて 480x360、60fps、120BPM、20拍、曲なしで、`scale` は量の倍率（1.0 が標準）。

mod assets;
mod builder;
mod changing_costumes;
mod compute;
mod full_screen_alpha;
mod image_sequence;
mod many_small;
mod shapes;

use std::collections::BTreeMap;

use ez_core::{FORMAT, Project, Section, Stage, Timeline};
use ez_file::EzFile;

/// 計測の題材。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Workload {
    /// 小さいコスチュームを1フレームに大量に出す。命令の数を見る。
    ManySmall,
    /// 画面全体の半透明を重ねる。塗る量を見る。
    FullScreenAlpha,
    /// 毎フレーム違うコスチュームを使う。素材の読み込みを見る。
    ChangingCostumes,
    /// 24fpsの連番のように数フレームおきに替わる。素材の読み込みを見る。
    ImageSequence,
    /// 線、Arc、Shape、効果付きの絵を大量に使う。シェーダーの重さを見る。
    Shapes,
    /// 式、繰り返し、関数、配列が多い。VMの計算を見る。
    Compute,
}

impl Workload {
    pub const ALL: [Self; 6] = [
        Self::ManySmall,
        Self::FullScreenAlpha,
        Self::ChangingCostumes,
        Self::ImageSequence,
        Self::Shapes,
        Self::Compute,
    ];

    /// `.1z` のファイル名などに使う名前。
    pub const fn name(self) -> &'static str {
        match self {
            Self::ManySmall => "many_small",
            Self::FullScreenAlpha => "full_screen_alpha",
            Self::ChangingCostumes => "changing_costumes",
            Self::ImageSequence => "image_sequence",
            Self::Shapes => "shapes",
            Self::Compute => "compute",
        }
    }

    /// 題材の `.1z` を組み立てる。同じ引数からは必ず同じ中身になる。
    ///
    /// `scale` は量の倍率。0 より大きい有限の値だけを使い、それ以外は 1.0 として扱う。
    pub fn build(self, scale: f64) -> EzFile {
        let scale = if scale.is_finite() {
            scale.clamp(0.01, 64.0)
        } else {
            1.0
        };
        match self {
            Self::ManySmall => many_small::build(scale),
            Self::FullScreenAlpha => full_screen_alpha::build(scale),
            Self::ChangingCostumes => changing_costumes::build(scale),
            Self::ImageSequence => image_sequence::build(scale),
            Self::Shapes => shapes::build(scale),
            Self::Compute => compute::build(scale),
        }
    }
}

/// コスチューム1枚分の素材。`EzFile::add_asset` で hash 名をもらってから登録する。
pub(crate) struct CostumeArt {
    pub name: String,
    pub bytes: Vec<u8>,
    pub extension: &'static str,
    pub center: [f64; 2],
    pub size: [f64; 2],
}

/// 題材に共通の `Project` の骨組み。中身は各題材が埋める。
pub(crate) fn skeleton(name: &str) -> Project {
    Project {
        format: FORMAT,
        name: name.to_owned(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 60.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 20.0,
            music: None,
            sync: Vec::new(),
            sections: vec![
                Section {
                    name: "導入".to_owned(),
                    start: 0.0,
                    end: 7.0,
                    fps: None,
                },
                Section {
                    name: "展開".to_owned(),
                    start: 7.0,
                    end: 14.0,
                    fps: None,
                },
                Section {
                    name: "まとめ".to_owned(),
                    start: 14.0,
                    end: 20.0,
                    fps: None,
                },
            ],
            lyrics: Vec::new(),
        },
        vars: Vec::new(),
        functions: Vec::new(),
        init: Vec::new(),
        frame: Vec::new(),
        costumes: Vec::new(),
        sounds: Vec::new(),
    }
}

/// `Project` とコスチュームの素材から `EzFile` を作る。
pub(crate) fn ezfile(project: Project, costumes: Vec<CostumeArt>) -> EzFile {
    let mut file = EzFile {
        project,
        assets: BTreeMap::new(),
    };
    for art in costumes {
        let file_name = file.add_asset(art.bytes, art.extension);
        file.project.costumes.push(ez_core::Costume {
            name: art.name,
            file: file_name,
            center: art.center,
            size: art.size,
            group: None,
        });
    }
    file
}

/// `base` を `scale` 倍にした個数。最低1個、整数に丸める。
pub(crate) fn scaled(base: usize, scale: f64) -> usize {
    ((base as f64) * scale).round().max(1.0) as usize
}
