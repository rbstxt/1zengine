//! 変換後の命令。数値レジスタと値レジスタは関数ごとに範囲を分ける。

use crate::geom::Cubic;

pub(crate) const HOW_SET: u8 = 0;
pub(crate) const HOW_ADD: u8 = 1;
pub(crate) const HOW_MUL: u8 = 2;
pub(crate) const HOW_JOIN: u8 = 3;

pub(crate) const CLK_BEAT: u8 = 0;
pub(crate) const CLK_SECONDS: u8 = 1;
pub(crate) const CLK_SECTION: u8 = 2;
pub(crate) const CLK_LYRIC: u8 = 3;

/// 再帰がないので、呼び出し先のレジスタは呼び出し元と重ならない。
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Stop,
    SetBlock(u32),
    NImm {
        dst: u16,
        c: u32,
    },
    NCopy {
        dst: u16,
        src: u16,
    },
    NLoad {
        dst: u16,
        slot: u32,
    },
    NStore {
        slot: u32,
        src: u16,
    },
    NAddTo {
        slot: u32,
        src: u16,
    },
    NMulTo {
        slot: u32,
        src: u16,
    },
    NLoadAt {
        dst: u16,
        base: u32,
        len: u32,
        idx: u16,
    },
    NStoreAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    NAddAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    NMulAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    NBin {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
    },
    NUn {
        kind: u8,
        dst: u16,
        a: u16,
    },
    NCmp {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
    },
    NClamp {
        dst: u16,
        v: u16,
        lo: u16,
        hi: u16,
    },
    NTruth {
        dst: u16,
        src: u16,
    },
    Jump(u32),
    JumpIf {
        r: u16,
        ip: u32,
    },
    JumpIfNot {
        r: u16,
        ip: u32,
    },
    VImm {
        dst: u16,
        s: u32,
    },
    VBool {
        dst: u16,
        v: u8,
    },
    VFromNum {
        dst: u16,
        src: u16,
    },
    /// 0 以外を真にする。真偽値の変数へ戻すときに使う。
    VFromFlag {
        dst: u16,
        src: u16,
    },
    VToNum {
        dst: u16,
        src: u16,
    },
    VLoad {
        dst: u16,
        slot: u32,
    },
    VStore {
        slot: u32,
        src: u16,
    },
    VLoadNumAt {
        dst: u16,
        base: u32,
        len: u32,
        idx: u16,
    },
    VAddTo {
        slot: u32,
        src: u16,
    },
    VMulTo {
        slot: u32,
        src: u16,
    },
    VJoinTo {
        slot: u32,
        src: u16,
    },
    VJoin {
        dst: u16,
        a: u16,
        b: u16,
    },
    VCmp {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
    },
    VNot {
        dst: u16,
        src: u16,
    },
    VTruth {
        dst: u16,
        src: u16,
    },
    VLen {
        dst: u16,
        src: u16,
    },
    VLetter {
        dst: u16,
        s: u16,
        i: u16,
    },
    VContains {
        dst: u16,
        hay: u16,
        needle: u16,
    },
    VLoadAt {
        dst: u16,
        base: u32,
        len: u32,
        idx: u16,
    },
    VStoreAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    VAddAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    VMulAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    VJoinAt {
        base: u32,
        len: u32,
        idx: u16,
        src: u16,
    },
    LLen {
        dst: u16,
        list: u32,
    },
    LLoad {
        dst: u16,
        list: u32,
        idx: u16,
    },
    LStore {
        list: u32,
        idx: u16,
        src: u16,
    },
    LAdd {
        list: u32,
        idx: u16,
        src: u16,
    },
    LMul {
        list: u32,
        idx: u16,
        src: u16,
    },
    LJoin {
        list: u32,
        idx: u16,
        src: u16,
    },
    LPush {
        list: u32,
        src: u16,
    },
    LClear {
        list: u32,
    },
    ZeroNum {
        slot: u32,
    },
    ZeroVal {
        slot: u32,
        text: u8,
    },
    Clock {
        dst: u16,
        kind: u8,
    },
    Call {
        func: u16,
    },
    Return {
        func: u16,
    },
    Ease(u16),
    Batch(u16),
    Bezier(u16),
    Rotate(u16),
    Distance(u16),
    Direction(u16),
    ClampB(u16),
    Draw(u16),
    Shock(u16),
    Effect {
        mode: u8,
        r: [u16; 7],
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Dest {
    Num(u32),
    NumAt { base: u32, len: u32, idx: u16 },
    Val(u32),
    ValAt { base: u32, len: u32, idx: u16 },
    List { id: u32, idx: u16 },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EaseInst {
    pub kind: u8,
    pub kind_reg: u16,
    pub start: u16,
    pub length: u16,
    pub from: u16,
    pub to: u16,
    pub offset: u16,
    pub power: u16,
    pub speed: u16,
    pub dest: Dest,
    pub how: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum BatchStore {
    Num { base: u32, len: u32 },
    Val { base: u32, len: u32 },
    List { id: u32 },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BatchInst {
    pub count: u16,
    pub start_index: u16,
    pub kind: u8,
    pub kind_reg: u16,
    pub order: u8,
    pub order_reg: u16,
    pub start: u16,
    pub length: u16,
    pub from: u16,
    pub to: u16,
    pub offset: u16,
    pub step: u16,
    pub power: u16,
    pub speed: u16,
    pub offset_power: u16,
    pub how: u8,
    pub store: BatchStore,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BezierInst {
    /// `u32::MAX` なら `points` レジスタの文字列を使う。
    pub points_const: u32,
    pub points: u16,
    pub t: u16,
    pub x: Dest,
    pub y: Dest,
    pub x_how: u8,
    pub y_how: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PairInst {
    pub a: u16,
    pub b: u16,
    pub c: u16,
    pub d: u16,
    pub x: Dest,
    pub y: Dest,
    pub x_how: u8,
    pub y_how: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OneInst {
    pub a: u16,
    pub b: u16,
    pub c: u16,
    pub d: u16,
    pub dest: Dest,
    pub how: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CostumeSrc {
    Index(u32),
    /// 定数の名前が無い。文字列プールの番号。
    Missing(u32),
    Dynamic(u16),
    Prefix {
        prefix: u32,
        num: u16,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawInst {
    pub block: u32,
    pub op: u8,
    pub r: [u16; 12],
    pub shape: u8,
    pub shape_reg: u16,
    pub costume: CostumeSrc,
}

pub(crate) const DRAW_QUEUE: u8 = 0;
pub(crate) const DRAW_HSVA: u8 = 1;
pub(crate) const DRAW_LINE: u8 = 2;
pub(crate) const DRAW_ARC: u8 = 3;
pub(crate) const DRAW_SHAPE: u8 = 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShockInst {
    pub block: u32,
    pub shape: u8,
    pub shape_reg: u16,
    pub start: u16,
    pub length: u16,
    pub x: u16,
    pub y: u16,
    pub direction: u16,
    pub size: u16,
    pub grid: u16,
    pub h: u16,
    pub s: u16,
    pub v: u16,
    pub a: u16,
    pub no_shadow: u16,
    pub stroke_width: u16,
    pub stroke_h: u16,
    pub stroke_s: u16,
    pub stroke_v: u16,
    pub stroke_a: u16,
    pub no_camera: u16,
}

#[derive(Clone, Debug)]
pub(crate) struct Compiled {
    pub ops: Vec<Op>,
    pub consts: Vec<f64>,
    pub strs: Vec<std::sync::Arc<str>>,
    pub eases: Vec<EaseInst>,
    pub batches: Vec<BatchInst>,
    pub beziers: Vec<BezierInst>,
    pub curves: Vec<std::sync::Arc<[Cubic]>>,
    pub rotates: Vec<PairInst>,
    pub distances: Vec<OneInst>,
    pub directions: Vec<OneInst>,
    pub clamps: Vec<OneInst>,
    pub draws: Vec<DrawInst>,
    pub shocks: Vec<ShockInst>,
    pub func_entry: Vec<u32>,
    pub init_ip: u32,
    pub frame_ip: u32,
    pub nregs: u16,
    pub vregs: u16,
}
