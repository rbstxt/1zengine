//! 毎フレーム違うコスチュームを使う。素材の読み込みを見る題材。

use ez_core::{Clock, Var, VarKind};
use ez_file::EzFile;

use crate::assets;
use crate::builder::*;
use crate::{ezfile, scaled, skeleton};

pub fn build(scale: f64) -> EzFile {
    build_rate(scale, "changing_costumes", 1.0)
}

/// `rate` は1フレームで進むコマ数。1.0 が毎フレーム、0.4 が24fpsの連番。
pub(crate) fn build_rate(scale: f64, name: &str, rate: f64) -> EzFile {
    let count = scaled(96, scale);
    let mut t = Tree::new();

    // フレーム番号。120BPM・60fps なので拍は1フレームに 1/30 進む。
    // 量子化の誤差で1コマ戻らないよう 0.5 を足してから切り捨てる。
    let frame_index = floor(add(mul(clock(Clock::Beat), num(30.0)), num(0.5)));

    // 時刻だけでコマを決める。シークや逆再生でも同じ結果になる。
    let seq = floor(add(mul(var("f"), num(rate)), num(0.000001)));
    let costume = join(text("c"), md(seq, num(count as f64)));

    // 1440x1080 の絵を100/3%で出し、ステージ全体の480x360に合わせる。1画面に1枚。
    let frame = vec![
        t.set("f", frame_index),
        queue(
            &mut t,
            num(0.0),
            num(0.0),
            num(90.0),
            num(100.0 / 3.0),
            costume,
            boolean(false),
            boolean(false),
        ),
    ];

    let mut project = skeleton(name);
    project.vars = vec![Var {
        name: "f".to_owned(),
        kind: VarKind::Scalar,
    }];
    project.frame = frame;

    ezfile(project, assets::large_costumes(count))
}
