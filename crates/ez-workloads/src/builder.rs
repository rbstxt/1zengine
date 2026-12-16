//! ブロックの木と式を組み立てる小さなヘルパー。
//!
//! `BlockId` は [`Tree`] が通し番号で振るので、木の中で重ならない。

use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Clock, Expr, MathOp, Output, Place, Stmt,
};

/// ブロックに一意の [`BlockId`] を振りながら木を組み立てる。
pub struct Tree {
    next: u32,
}

impl Tree {
    pub fn new() -> Self {
        Self { next: 0 }
    }

    pub fn block(&mut self, stmt: Stmt) -> Block {
        let id = BlockId(self.next);
        self.next += 1;
        Block { id, stmt }
    }

    /// `to = value`（`how` 指定）。
    pub fn assign(&mut self, to: Place, how: Assign, value: Expr) -> Block {
        self.block(Stmt::Assign { to, how, value })
    }

    /// `var = value`。
    pub fn set(&mut self, var: &str, value: Expr) -> Block {
        self.assign(place(var), Assign::Set, value)
    }

    /// `var = var + value`。
    pub fn add(&mut self, var: &str, value: Expr) -> Block {
        self.assign(place(var), Assign::Add, value)
    }

    /// `var = var + 1`。繰り返しの番号に使う。
    pub fn incr(&mut self, var: &str) -> Block {
        self.add(var, num(1.0))
    }

    pub fn push(&mut self, list: &str, value: Expr) -> Block {
        self.block(Stmt::Push {
            list: list.to_owned(),
            value,
        })
    }

    pub fn if_(&mut self, cond: Expr, then: Vec<Block>, otherwise: Vec<Block>) -> Block {
        self.block(Stmt::If {
            cond,
            then,
            otherwise,
        })
    }

    pub fn repeat(&mut self, times: Expr, body: Vec<Block>) -> Block {
        self.block(Stmt::Repeat { times, body })
    }

    pub fn call(&mut self, function: &str, args: Vec<Expr>, outputs: Vec<Output>) -> Block {
        self.block(Stmt::Call {
            function: function.to_owned(),
            args,
            outputs,
        })
    }

    pub fn builtin(
        &mut self,
        builtin: Builtin,
        args: Vec<Option<Expr>>,
        outputs: Vec<Output>,
    ) -> Block {
        self.block(Stmt::Builtin {
            builtin,
            args,
            outputs,
        })
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

// 式の組み立て。

pub fn num(value: f64) -> Expr {
    Expr::Num { value }
}

pub fn text(value: &str) -> Expr {
    Expr::Text {
        value: value.to_owned(),
    }
}

pub fn boolean(value: bool) -> Expr {
    Expr::Bool { value }
}

/// 変数・配列の読み出し。`index` は 1 から始まる。
pub fn var(name: &str) -> Expr {
    Expr::Read { place: place(name) }
}

pub fn var_at(name: &str, index: Expr) -> Expr {
    Expr::Read {
        place: place_at(name, index),
    }
}

pub fn clock(clock: Clock) -> Expr {
    Expr::Clock { clock }
}

pub fn arg(name: &str) -> Expr {
    Expr::Arg {
        name: name.to_owned(),
    }
}

pub fn place(name: &str) -> Place {
    Place {
        var: name.to_owned(),
        index: None,
    }
}

/// 添字つきの `Place`。`index` は 1 から始まる。
pub fn place_at(name: &str, index: Expr) -> Place {
    Place {
        var: name.to_owned(),
        index: Some(Box::new(index)),
    }
}

/// `to` へ `Set` で書く出力先。
pub fn output(to: Place) -> Output {
    Output {
        to,
        how: Assign::Set,
    }
}

pub fn bin(kind: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind,
        a: Box::new(a),
        b: Box::new(b),
    }
}

pub fn math(kind: MathOp, a: Expr) -> Expr {
    Expr::Math {
        kind,
        a: Box::new(a),
    }
}

pub fn add(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Add, a, b)
}

pub fn sub(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Sub, a, b)
}

pub fn mul(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Mul, a, b)
}

pub fn div(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Div, a, b)
}

/// Scratch の剰余。結果の符号は `b` に合わせる。
pub fn md(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Mod, a, b)
}

pub fn lt(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Lt, a, b)
}

pub fn gt(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Gt, a, b)
}

pub fn eq(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Eq, a, b)
}

pub fn join(a: Expr, b: Expr) -> Expr {
    bin(BinaryOp::Join, a, b)
}

pub fn floor(a: Expr) -> Expr {
    math(MathOp::Floor, a)
}

pub fn sin(a: Expr) -> Expr {
    math(MathOp::Sin, a)
}

pub fn cos(a: Expr) -> Expr {
    math(MathOp::Cos, a)
}

// 標準ブロック。引数は `Builtin::params` の順にすべて渡す。

/// `Easing`。結果は `out` の変数へ `Set` で入る。
#[allow(clippy::too_many_arguments)]
pub fn easing(
    t: &mut Tree,
    kind: Expr,
    start: Expr,
    length: Expr,
    from: Expr,
    to: Expr,
    offset: Expr,
    power: Expr,
    speed: Expr,
    out: &str,
) -> Block {
    t.builtin(
        Builtin::Easing,
        vec![
            Some(kind),
            Some(start),
            Some(length),
            Some(from),
            Some(to),
            Some(offset),
            Some(power),
            Some(speed),
        ],
        vec![output(place(out))],
    )
}

/// `Batch Easing`。`first` から `count` 個分へ順に書く。
#[allow(clippy::too_many_arguments)]
pub fn batch_easing(
    t: &mut Tree,
    count: Expr,
    kind: Expr,
    start: Expr,
    length: Expr,
    from: Expr,
    to: Expr,
    offset: Expr,
    offset_step: Expr,
    power: Expr,
    speed: Expr,
    order: Expr,
    offset_power: Expr,
    first: Place,
) -> Block {
    t.builtin(
        Builtin::BatchEasing,
        vec![
            Some(count),
            Some(kind),
            Some(start),
            Some(length),
            Some(from),
            Some(to),
            Some(offset),
            Some(offset_step),
            Some(power),
            Some(speed),
            Some(order),
            Some(offset_power),
        ],
        vec![output(first)],
    )
}

/// `Queue`。`costume` はコスチューム名の式。
#[allow(clippy::too_many_arguments)]
pub fn queue(
    t: &mut Tree,
    x: Expr,
    y: Expr,
    direction: Expr,
    size: Expr,
    costume: Expr,
    no_camera: Expr,
    no_color: Expr,
) -> Block {
    t.builtin(
        Builtin::Queue,
        vec![
            Some(x),
            Some(y),
            Some(direction),
            Some(size),
            Some(costume),
            Some(no_camera),
            Some(no_color),
        ],
        Vec::new(),
    )
}

/// `HSVA Queue`。`h` `s` `v` `a` は色と透明度。
#[allow(clippy::too_many_arguments)]
pub fn hsva_queue(
    t: &mut Tree,
    x: Expr,
    y: Expr,
    direction: Expr,
    size: Expr,
    costume: Expr,
    no_camera: Expr,
    no_hue: Expr,
    h: Expr,
    s: Expr,
    v: Expr,
    a: Expr,
) -> Block {
    t.builtin(
        Builtin::HsvaQueue,
        vec![
            Some(x),
            Some(y),
            Some(direction),
            Some(size),
            Some(costume),
            Some(no_camera),
            Some(no_hue),
            Some(h),
            Some(s),
            Some(v),
            Some(a),
        ],
        Vec::new(),
    )
}

/// `Effect`。以後の `Queue` が使う効果を決める。
#[allow(clippy::too_many_arguments)]
pub fn effect(
    t: &mut Tree,
    color: Expr,
    brightness: Expr,
    ghost: Expr,
    fisheye: Expr,
    whirl: Expr,
    pixelate: Expr,
    mosaic: Expr,
) -> Block {
    t.builtin(
        Builtin::Effect,
        vec![
            Some(color),
            Some(brightness),
            Some(ghost),
            Some(fisheye),
            Some(whirl),
            Some(pixelate),
            Some(mosaic),
        ],
        Vec::new(),
    )
}

/// `Line`。`weighted` と `shadow` は旗。
#[allow(clippy::too_many_arguments)]
pub fn line(
    t: &mut Tree,
    x1: Expr,
    y1: Expr,
    x2: Expr,
    y2: Expr,
    width: Expr,
    h: Expr,
    s: Expr,
    v: Expr,
    a: Expr,
    weighted: Expr,
    shadow: Expr,
    no_camera: Expr,
) -> Block {
    t.builtin(
        Builtin::Line,
        vec![
            Some(x1),
            Some(y1),
            Some(x2),
            Some(y2),
            Some(width),
            Some(h),
            Some(s),
            Some(v),
            Some(a),
            Some(weighted),
            Some(shadow),
            Some(no_camera),
        ],
        Vec::new(),
    )
}

/// `Arc`。`inner` と `outer` は直径。
#[allow(clippy::too_many_arguments)]
pub fn arc(
    t: &mut Tree,
    x: Expr,
    y: Expr,
    start_angle: Expr,
    end_angle: Expr,
    inner: Expr,
    outer: Expr,
    h: Expr,
    s: Expr,
    v: Expr,
    a: Expr,
    no_camera: Expr,
) -> Block {
    t.builtin(
        Builtin::Arc,
        vec![
            Some(x),
            Some(y),
            Some(start_angle),
            Some(end_angle),
            Some(inner),
            Some(outer),
            Some(h),
            Some(s),
            Some(v),
            Some(a),
            Some(no_camera),
        ],
        Vec::new(),
    )
}

/// `Shape`。`inner` と `outer` は `ShapeKind::points` に掛ける倍率の2倍。
#[allow(clippy::too_many_arguments)]
pub fn shape(
    t: &mut Tree,
    kind: Expr,
    x: Expr,
    y: Expr,
    inner: Expr,
    outer: Expr,
    direction: Expr,
    h: Expr,
    s: Expr,
    v: Expr,
    a: Expr,
    no_camera: Expr,
) -> Block {
    t.builtin(
        Builtin::Shape,
        vec![
            Some(kind),
            Some(x),
            Some(y),
            Some(inner),
            Some(outer),
            Some(direction),
            Some(h),
            Some(s),
            Some(v),
            Some(a),
            Some(no_camera),
        ],
        Vec::new(),
    )
}

/// `Clamp`。結果は `out` の変数へ `Set` で入る。
pub fn clamp(t: &mut Tree, value: Expr, min: Expr, max: Expr, out: &str) -> Block {
    t.builtin(
        Builtin::Clamp,
        vec![Some(value), Some(min), Some(max)],
        vec![output(place(out))],
    )
}
