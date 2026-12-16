//! 24fpsの連番のように数フレームおきに替わる絵。素材の読み込みを見る題材。

use ez_file::EzFile;

use crate::changing_costumes;

pub fn build(scale: f64) -> EzFile {
    // 60fps のステージで24fpsに進める。0.4 は 24/60。
    changing_costumes::build_rate(scale, "image_sequence", 24.0 / 60.0)
}
