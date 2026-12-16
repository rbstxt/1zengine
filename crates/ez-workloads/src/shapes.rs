//! 線、Arc、Shape、影の線、色つきの絵、効果つきの絵を大量に使う。シェーダーの重さを見る題材。

use ez_core::builtin::SHAPE_KINDS;
use ez_core::{Clock, Var, VarKind};
use ez_file::EzFile;

use crate::assets;
use crate::builder::*;
use crate::{ezfile, scaled, skeleton};

fn scalar(name: &str) -> Var {
    Var {
        name: name.to_owned(),
        kind: VarKind::Scalar,
    }
}

pub fn build(scale: f64) -> EzFile {
    let lines = scaled(300, scale);
    let arcs = scaled(100, scale);
    let shapes_n = scaled(60, scale);
    let shadows = scaled(20, scale);
    let hsva_queues = scaled(50, scale);
    let fx_queues = scaled(50, scale);

    let mut t = Tree::new();
    let mut frame = Vec::new();
    let beat = || clock(Clock::Beat);

    // --- Line ---
    // i で位置、角度、長さ、色を散らし、拍で角度と色を動かす。
    let mut body = Vec::with_capacity(6);
    body.push(t.incr("i"));
    body.push(t.set(
        "px",
        sub(md(mul(var("i"), num(67.0)), num(440.0)), num(220.0)),
    ));
    body.push(t.set(
        "py",
        sub(
            md(
                add(mul(var("i"), num(89.0)), mul(beat(), num(6.0))),
                num(320.0),
            ),
            num(160.0),
        ),
    ));
    body.push(t.set(
        "an",
        md(
            add(mul(var("i"), num(47.0)), mul(beat(), num(8.0))),
            num(360.0),
        ),
    ));
    body.push(t.set(
        "ln",
        add(num(10.0), md(mul(var("i"), num(13.0)), num(60.0))),
    ));
    let half = mul(var("ln"), num(0.5));
    let ca = cos(var("an"));
    let sa = sin(var("an"));
    body.push(line(
        &mut t,
        sub(var("px"), mul(ca.clone(), half.clone())),
        sub(var("py"), mul(sa.clone(), half.clone())),
        add(var("px"), mul(ca, half.clone())),
        add(var("py"), mul(sa, half)),
        add(num(1.0), md(mul(var("i"), num(3.0)), num(4.0))),
        md(
            add(mul(var("i"), num(31.0)), mul(beat(), num(10.0))),
            num(100.0),
        ),
        add(num(40.0), md(mul(var("i"), num(7.0)), num(60.0))),
        add(num(40.0), md(mul(var("i"), num(11.0)), num(60.0))),
        add(num(30.0), md(mul(var("i"), num(5.0)), num(50.0))),
        eq(md(var("i"), num(3.0)), num(0.0)),
        boolean(false),
        boolean(false),
    ));
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(lines as f64), body));

    // --- Arc ---
    // 内側と外側は直径。開始角から30〜149度の弧を描く。
    let body = vec![
        t.incr("i"),
        t.set(
            "px",
            sub(
                md(
                    add(mul(var("i"), num(59.0)), mul(beat(), num(3.0))),
                    num(440.0),
                ),
                num(220.0),
            ),
        ),
        t.set(
            "py",
            sub(
                md(
                    add(mul(var("i"), num(71.0)), mul(beat(), num(2.0))),
                    num(320.0),
                ),
                num(160.0),
            ),
        ),
        t.set(
            "an",
            md(
                add(mul(var("i"), num(53.0)), mul(beat(), num(15.0))),
                num(360.0),
            ),
        ),
        t.set("u", add(num(5.0), md(mul(var("i"), num(3.0)), num(20.0)))),
        arc(
            &mut t,
            var("px"),
            var("py"),
            var("an"),
            add(
                var("an"),
                add(num(30.0), md(mul(var("i"), num(7.0)), num(120.0))),
            ),
            var("u"),
            add(
                var("u"),
                add(num(10.0), md(mul(var("i"), num(5.0)), num(60.0))),
            ),
            md(
                add(mul(var("i"), num(19.0)), mul(beat(), num(8.0))),
                num(100.0),
            ),
            add(num(45.0), md(mul(var("i"), num(5.0)), num(55.0))),
            add(num(45.0), md(mul(var("i"), num(13.0)), num(55.0))),
            add(num(20.0), md(mul(var("i"), num(3.0)), num(50.0))),
            boolean(false),
        ),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(arcs as f64), body));

    // --- Shape ---
    // 形は init で入れた一覧から番号で選ぶ。
    let body = vec![
        t.incr("i"),
        t.set(
            "px",
            sub(md(mul(var("i"), num(83.0)), num(440.0)), num(220.0)),
        ),
        t.set(
            "py",
            sub(
                md(
                    add(mul(var("i"), num(97.0)), mul(beat(), num(4.0))),
                    num(320.0),
                ),
                num(160.0),
            ),
        ),
        t.set("u", add(num(8.0), md(mul(var("i"), num(5.0)), num(25.0)))),
        shape(
            &mut t,
            var_at("shapes", add(md(var("i"), num(5.0)), num(1.0))),
            var("px"),
            var("py"),
            var("u"),
            add(
                var("u"),
                add(num(12.0), md(mul(var("i"), num(7.0)), num(40.0))),
            ),
            md(
                add(mul(var("i"), num(41.0)), mul(beat(), num(15.0))),
                num(360.0),
            ),
            md(
                add(mul(var("i"), num(23.0)), mul(beat(), num(12.0))),
                num(100.0),
            ),
            add(num(50.0), md(mul(var("i"), num(9.0)), num(50.0))),
            add(num(50.0), md(mul(var("i"), num(4.0)), num(50.0))),
            add(num(20.0), md(mul(var("i"), num(4.0)), num(60.0))),
            boolean(false),
        ),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(shapes_n as f64), body));

    // --- 影の Line ---
    // width が5未満なので、端にいくほど薄い影になる。
    let body = vec![
        t.incr("i"),
        t.set(
            "px",
            sub(md(mul(var("i"), num(71.0)), num(440.0)), num(220.0)),
        ),
        t.set(
            "py",
            sub(
                md(
                    add(mul(var("i"), num(43.0)), mul(beat(), num(5.0))),
                    num(320.0),
                ),
                num(160.0),
            ),
        ),
        line(
            &mut t,
            var("px"),
            var("py"),
            add(
                var("px"),
                sub(md(mul(var("i"), num(13.0)), num(60.0)), num(30.0)),
            ),
            add(
                var("py"),
                sub(md(mul(var("i"), num(7.0)), num(40.0)), num(20.0)),
            ),
            add(num(2.0), md(var("i"), num(3.0))),
            md(mul(var("i"), num(17.0)), num(100.0)),
            num(80.0),
            add(num(10.0), md(var("i"), num(20.0))),
            num(40.0),
            boolean(false),
            boolean(true),
            boolean(false),
        ),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(shadows as f64), body));

    // --- HSVA Queue ---
    let body = vec![
        t.incr("i"),
        t.set(
            "px",
            sub(md(mul(var("i"), num(97.0)), num(440.0)), num(220.0)),
        ),
        t.set(
            "py",
            sub(
                md(
                    add(mul(var("i"), num(53.0)), mul(beat(), num(3.0))),
                    num(320.0),
                ),
                num(160.0),
            ),
        ),
        hsva_queue(
            &mut t,
            var("px"),
            var("py"),
            md(
                add(mul(var("i"), num(29.0)), mul(beat(), num(18.0))),
                num(360.0),
            ),
            add(num(60.0), md(mul(var("i"), num(7.0)), num(120.0))),
            join(text("s"), md(var("i"), num(8.0))),
            boolean(false),
            boolean(false),
            md(
                add(mul(var("i"), num(23.0)), mul(beat(), num(12.0))),
                num(100.0),
            ),
            add(num(50.0), md(mul(var("i"), num(5.0)), num(50.0))),
            add(num(50.0), md(mul(var("i"), num(9.0)), num(50.0))),
            add(num(20.0), md(var("i"), num(40.0))),
        ),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(hsva_queues as f64), body));

    // --- Effect + Queue ---
    // 偶数番目は fisheye、奇数番目は brightness を効かせる。
    // Effect は以後の Queue に効くので、必ず Queue の直前に置く。
    let mut body = Vec::new();
    body.push(t.incr("i"));
    body.push(t.set(
        "px",
        sub(
            md(
                add(mul(var("i"), num(61.0)), mul(beat(), num(2.0))),
                num(440.0),
            ),
            num(220.0),
        ),
    ));
    body.push(t.set(
        "py",
        sub(
            md(
                add(mul(var("i"), num(47.0)), mul(beat(), num(3.0))),
                num(320.0),
            ),
            num(160.0),
        ),
    ));
    let fisheye = mul(
        sub(num(1.0), md(var("i"), num(2.0))),
        sub(
            md(
                add(
                    mul(var("i"), num(7.0)),
                    mul(floor(mul(beat(), num(3.0))), num(11.0)),
                ),
                num(161.0),
            ),
            num(80.0),
        ),
    );
    let brightness = mul(
        md(var("i"), num(2.0)),
        sub(md(mul(var("i"), num(9.0)), num(41.0)), num(20.0)),
    );
    body.push(effect(
        &mut t,
        md(
            add(
                mul(var("i"), num(3.0)),
                mul(floor(mul(beat(), num(2.0))), num(5.0)),
            ),
            num(100.0),
        ),
        brightness,
        md(var("i"), num(20.0)),
        fisheye,
        num(0.0),
        num(0.0),
        num(0.0),
    ));
    body.push(queue(
        &mut t,
        var("px"),
        var("py"),
        md(
            add(mul(var("i"), num(31.0)), mul(beat(), num(10.0))),
            num(360.0),
        ),
        add(num(80.0), md(mul(var("i"), num(6.0)), num(60.0))),
        join(text("s"), md(add(var("i"), num(3.0)), num(8.0))),
        boolean(false),
        boolean(false),
    ));
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(fx_queues as f64), body));

    // 形の一覧は init で1回だけ作る。
    let mut init = Vec::new();
    for &kind in SHAPE_KINDS {
        init.push(t.push("shapes", text(kind)));
    }

    let mut project = skeleton("shapes");
    project.vars = vec![
        scalar("i"),
        scalar("px"),
        scalar("py"),
        scalar("an"),
        scalar("ln"),
        scalar("u"),
        Var {
            name: "shapes".to_owned(),
            kind: VarKind::List,
        },
    ];
    project.init = init;
    project.frame = frame;

    ezfile(project, assets::shape_costumes())
}
