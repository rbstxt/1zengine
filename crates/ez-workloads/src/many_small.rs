//! 小さいコスチュームを1フレームに大量に出す。命令の数を見る題材。

use ez_core::{Clock, Var, VarKind};
use ez_file::EzFile;

use crate::assets;
use crate::builder::*;
use crate::{ezfile, scaled, skeleton};

pub fn build(scale: f64) -> EzFile {
    let count = scaled(2000, scale);
    let mut t = Tree::new();

    // 横位置。開始と長さ、範囲を i で散らし、20拍の間ずっと動かす。
    // 縦位置。種類を CircOut に変えて計算の道を分ける。
    // 1個ぶんの絵。向き、色、ghost は拍の式で動かす。
    let body = vec![
        t.incr("i"),
        easing(
            &mut t,
            text("InOut"),
            mul(md(var("i"), num(50.0)), num(0.2)),
            add(num(10.0), md(var("i"), num(8.0))),
            add(num(-230.0), md(mul(var("i"), num(37.0)), num(460.0))),
            sub(num(230.0), md(mul(var("i"), num(41.0)), num(460.0))),
            num(0.0),
            add(num(1.0), md(var("i"), num(4.0))),
            num(1.0),
            "vx",
        ),
        easing(
            &mut t,
            text("CircOut"),
            mul(md(var("i"), num(40.0)), num(0.25)),
            add(num(14.0), md(var("i"), num(6.0))),
            add(num(-165.0), md(mul(var("i"), num(29.0)), num(330.0))),
            sub(num(165.0), md(mul(var("i"), num(31.0)), num(330.0))),
            num(0.0),
            add(num(2.0), md(var("i"), num(3.0))),
            add(num(1.0), mul(md(var("i"), num(2.0)), num(0.5))),
            "vy",
        ),
        hsva_queue(
            &mut t,
            var("vx"),
            var("vy"),
            md(
                add(mul(var("i"), num(47.0)), mul(clock(Clock::Beat), num(20.0))),
                num(360.0),
            ),
            add(num(100.0), md(mul(var("i"), num(5.0)), num(60.0))),
            join(text("m"), md(var("i"), num(20.0))),
            boolean(false),
            boolean(false),
            md(
                add(mul(var("i"), num(29.0)), mul(clock(Clock::Beat), num(15.0))),
                num(100.0),
            ),
            add(num(50.0), md(mul(var("i"), num(3.0)), num(50.0))),
            add(num(50.0), md(mul(var("i"), num(11.0)), num(50.0))),
            md(
                add(mul(var("i"), num(17.0)), mul(clock(Clock::Beat), num(10.0))),
                num(60.0),
            ),
        ),
    ];

    let mut project = skeleton("many_small");
    project.vars = vec![
        Var {
            name: "i".to_owned(),
            kind: VarKind::Scalar,
        },
        Var {
            name: "vx".to_owned(),
            kind: VarKind::Scalar,
        },
        Var {
            name: "vy".to_owned(),
            kind: VarKind::Scalar,
        },
    ];
    project.frame = vec![t.set("i", num(0.0)), t.repeat(num(count as f64), body)];

    ezfile(project, assets::small_costumes())
}
