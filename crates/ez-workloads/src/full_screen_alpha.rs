//! 画面全体を覆う半透明の絵を1フレームに重ねる。塗る量を見る題材。

use ez_core::{Clock, Var, VarKind};
use ez_file::EzFile;

use crate::assets;
use crate::builder::*;
use crate::{ezfile, scaled, skeleton};

pub fn build(scale: f64) -> EzFile {
    let count = scaled(15, scale);
    let mut t = Tree::new();

    // 動く半分の振れ幅。偶数番目は 0 になり、そのまま止まる。
    let move_x = mul(md(var("i"), num(2.0)), num(32.0));
    let move_y = mul(md(var("i"), num(2.0)), num(26.0));

    let mut body = Vec::new();
    body.push(t.incr("i"));
    // ゆっくり揺れる位置。止まる半分は振幅0なので式は共通にする。
    let x = mul(
        move_x.clone(),
        sin(add(
            mul(clock(Clock::Beat), num(30.0)),
            mul(var("i"), num(37.0)),
        )),
    );
    let y = mul(
        move_y.clone(),
        cos(add(
            mul(clock(Clock::Beat), num(24.0)),
            mul(var("i"), num(53.0)),
        )),
    );
    // 明るさは動く半分だけ少し変える。
    let brightness = mul(
        md(var("i"), num(2.0)),
        sub(md(mul(var("i"), num(7.0)), num(21.0)), num(10.0)),
    );
    // ghost は全員にかける。55〜84でおおむね2〜4割の不透明度。
    let ghost = add(
        num(55.0),
        md(
            add(
                mul(var("i"), num(7.0)),
                mul(floor(mul(clock(Clock::Beat), num(2.0))), num(3.0)),
            ),
            num(30.0),
        ),
    );
    body.push(effect(
        &mut t,
        num(0.0),
        brightness,
        ghost,
        num(0.0),
        num(0.0),
        num(0.0),
        num(0.0),
    ));
    body.push(queue(
        &mut t,
        x,
        y,
        add(
            num(90.0),
            mul(
                md(var("i"), num(2.0)),
                mul(
                    num(6.0),
                    sin(add(
                        mul(clock(Clock::Beat), num(20.0)),
                        mul(var("i"), num(11.0)),
                    )),
                ),
            ),
        ),
        num(110.0),
        join(text("f"), md(var("i"), num(count as f64))),
        boolean(false),
        boolean(false),
    ));

    let mut project = skeleton("full_screen_alpha");
    project.vars = vec![Var {
        name: "i".to_owned(),
        kind: VarKind::Scalar,
    }];
    project.frame = vec![t.set("i", num(0.0)), t.repeat(num(count as f64), body)];

    ezfile(project, assets::panel_costumes(count))
}
