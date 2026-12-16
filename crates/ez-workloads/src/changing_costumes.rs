//! 毎フレーム違うコスチュームを使う。素材の読み込みを見る題材。

use ez_core::{Clock, Var, VarKind};
use ez_file::EzFile;

use crate::assets;
use crate::builder::*;
use crate::{ezfile, scaled, skeleton};

pub fn build(scale: f64) -> EzFile {
    let count = scaled(60, scale);
    let mut t = Tree::new();

    // フレーム番号。120BPM・60fps なので拍は1フレームに 1/30 進む。
    // 量子化の誤差で1コマ戻らないよう 0.5 を足してから切り捨てる。
    let frame_index = floor(add(mul(clock(Clock::Beat), num(30.0)), num(0.5)));

    // 3枚を横に並べ、縦は少しずらす。コスチュームは3枚ずつ進み、600フレームで一周する。
    const Y_BASE: [f64; 3] = [-60.0, 40.0, -20.0];
    let mut frame = vec![t.set("f", frame_index)];
    for (slot, &y_base) in Y_BASE.iter().enumerate() {
        let slot = slot as f64;
        let costume = join(
            text("c"),
            md(add(mul(var("f"), num(3.0)), num(slot)), num(count as f64)),
        );
        let x = add(
            num(-158.0 + 158.0 * slot),
            mul(
                num(10.0),
                sin(add(
                    mul(clock(Clock::Beat), num(40.0)),
                    num(slot * 120.0 + 30.0),
                )),
            ),
        );
        let y = add(
            num(y_base),
            mul(
                num(8.0),
                cos(add(mul(clock(Clock::Beat), num(33.0)), num(slot * 90.0))),
            ),
        );
        let direction = add(
            num(90.0),
            mul(
                num(2.0),
                sin(add(mul(clock(Clock::Beat), num(25.0)), num(slot * 140.0))),
            ),
        );
        frame.push(queue(
            &mut t,
            x,
            y,
            direction,
            num(28.0),
            costume,
            boolean(false),
            boolean(false),
        ));
    }

    let mut project = skeleton("changing_costumes");
    project.vars = vec![Var {
        name: "f".to_owned(),
        kind: VarKind::Scalar,
    }];
    project.frame = frame;

    ezfile(project, assets::photo_costumes(count))
}
