//! 式、入れ子の繰り返し、関数、配列の計算が多い題材。VMの計算を見る。
//!
//! 描画は50個だけで、計算の結果を位置に使うので計算は省かれない。

use ez_core::builtin::EASING_KINDS;
use ez_core::{Assign, Clock, Function, FunctionRole, Var, VarKind};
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

fn list(name: &str) -> Var {
    Var {
        name: name.to_owned(),
        kind: VarKind::List,
    }
}

pub fn build(scale: f64) -> EzFile {
    let easings = scaled(1000, scale);
    let batches = scaled(50, scale);
    let draws = scaled(50, scale);
    let mut t = Tree::new();

    // mid(v, lo, hi) -> result。ローカル r に集めてから出力へ写す。
    let mut mid_body = Vec::new();
    mid_body.push(t.assign(place("r"), Assign::Set, arg("v")));
    let lo_body = vec![t.assign(place("r"), Assign::Set, arg("lo"))];
    mid_body.push(t.if_(lt(arg("v"), arg("lo")), lo_body, Vec::new()));
    let hi_body = vec![t.assign(place("r"), Assign::Set, arg("hi"))];
    mid_body.push(t.if_(gt(arg("v"), arg("hi")), hi_body, Vec::new()));
    mid_body.push(t.assign(place("result"), Assign::Set, var("r")));

    // orbit(turns, cx, cy, rad) -> ox, oy。出力が2つある関数。
    let orbit_body = vec![
        t.assign(
            place("ox"),
            Assign::Set,
            add(
                arg("cx"),
                mul(arg("rad"), cos(mul(arg("turns"), num(360.0)))),
            ),
        ),
        t.assign(
            place("oy"),
            Assign::Set,
            add(
                arg("cy"),
                mul(arg("rad"), sin(mul(arg("turns"), num(360.0)))),
            ),
        ),
    ];

    let functions = vec![
        Function {
            name: "mid".to_owned(),
            params: vec!["v".to_owned(), "lo".to_owned(), "hi".to_owned()],
            template: None,
            outputs: vec!["result".to_owned()],
            locals: vec!["r".to_owned()],
            body: mid_body,
            role: FunctionRole::User,
        },
        Function {
            name: "orbit".to_owned(),
            params: vec![
                "turns".to_owned(),
                "cx".to_owned(),
                "cy".to_owned(),
                "rad".to_owned(),
            ],
            template: None,
            outputs: vec!["ox".to_owned(), "oy".to_owned()],
            locals: Vec::new(),
            body: orbit_body,
            role: FunctionRole::User,
        },
    ];

    let mut frame = Vec::new();

    // 式を直接評価する。
    frame.push(t.set(
        "acc",
        add(
            add(
                sin(mul(clock(Clock::Beat), num(90.0))),
                cos(mul(clock(Clock::Beat), num(60.0))),
            ),
            mul(md(clock(Clock::Beat), num(7.0)), num(3.0)),
        ),
    ));

    // 入れ子の繰り返し。内側で関数を呼び、結果を acc に足す。
    let inner = vec![
        t.incr("j"),
        t.call(
            "mid",
            vec![
                add(mul(var("i"), num(10.0)), var("j")),
                md(var("j"), num(30.0)),
                add(num(50.0), md(var("i"), num(20.0))),
            ],
            vec![output(place("rx"))],
        ),
        t.add("acc", var("rx")),
    ];

    let outer = vec![t.incr("i"), t.set("j", num(0.0)), t.repeat(num(8.0), inner)];

    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(8.0), outer));

    // 計算した番号での配列の読み書き。
    let body = vec![
        t.incr("i"),
        t.assign(
            place_at("tmp", add(md(var("i"), num(16.0)), num(1.0))),
            Assign::Set,
            mul(var("acc"), md(var("i"), num(7.0))),
        ),
        t.add(
            "acc",
            var_at("tmp", add(md(mul(var("i"), num(7.0)), num(16.0)), num(1.0))),
        ),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(48.0), body));

    // Easing を種類を変えながら繰り返す。
    let body = vec![
        t.incr("i"),
        easing(
            &mut t,
            var_at("ekinds", add(md(var("i"), num(6.0)), num(1.0))),
            md(var("i"), num(40.0)),
            add(num(6.0), md(var("i"), num(14.0))),
            md(mul(var("i"), num(3.0)), num(100.0)),
            md(mul(var("i"), num(7.0)), num(100.0)),
            md(var("i"), num(5.0)),
            add(num(1.0), mul(md(var("i"), num(4.0)), num(0.5))),
            add(num(0.5), md(var("i"), num(3.0))),
            "ev",
        ),
        t.add("acc", mul(var("ev"), num(0.01))),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(easings as f64), body));

    // Batch Easing。count 個へ書き、計算した番号で1個読む。
    let body = vec![
        t.incr("i"),
        batch_easing(
            &mut t,
            num(16.0),
            var_at("ekinds", add(md(var("i"), num(6.0)), num(1.0))),
            md(var("i"), num(8.0)),
            add(num(4.0), md(var("i"), num(10.0))),
            num(0.0),
            num(100.0),
            mul(md(var("i"), num(4.0)), num(0.5)),
            num(0.25),
            num(2.0),
            num(1.0),
            text("forward"),
            num(1.0),
            place_at("bvals", num(1.0)),
        ),
        t.add(
            "acc",
            var_at("bvals", add(md(var("i"), num(16.0)), num(1.0))),
        ),
        clamp(
            &mut t,
            md(var("acc"), num(200.0)),
            num(0.0),
            num(100.0),
            "rx",
        ),
        t.add("acc", mul(var("rx"), num(0.001))),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(batches as f64), body));

    // 描画。orbit の出力と acc を位置に使う。
    let body = vec![
        t.incr("i"),
        t.call(
            "orbit",
            vec![
                add(mul(var("i"), num(0.13)), div(clock(Clock::Beat), num(4.0))),
                num(0.0),
                num(0.0),
                add(num(60.0), md(var("i"), num(120.0))),
            ],
            vec![output(place("px")), output(place("py"))],
        ),
        queue(
            &mut t,
            add(
                var("px"),
                mul(num(30.0), sin(mul(md(var("acc"), num(360.0)), num(0.7)))),
            ),
            add(
                var("py"),
                mul(num(20.0), cos(mul(md(var("acc"), num(360.0)), num(0.3)))),
            ),
            md(add(var("acc"), mul(var("i"), num(17.0))), num(360.0)),
            add(num(40.0), md(var("i"), num(80.0))),
            join(text("k"), md(var("i"), num(10.0))),
            boolean(false),
            boolean(false),
        ),
    ];
    frame.push(t.set("i", num(0.0)));
    frame.push(t.repeat(num(draws as f64), body));

    // init で一覧と作業用の配列を用意する。
    let mut init = Vec::new();
    let init_body = vec![t.push("tmp", num(0.0)), t.push("bvals", num(0.0))];
    init.push(t.repeat(num(16.0), init_body));
    for &kind in EASING_KINDS {
        init.push(t.push("ekinds", text(kind)));
    }

    let mut project = skeleton("compute");
    project.vars = vec![
        scalar("acc"),
        scalar("i"),
        scalar("j"),
        scalar("rx"),
        scalar("ev"),
        scalar("px"),
        scalar("py"),
        list("tmp"),
        list("bvals"),
        list("ekinds"),
    ];
    project.functions = functions;
    project.init = init;
    project.frame = frame;

    ezfile(project, assets::glyph_costumes())
}
