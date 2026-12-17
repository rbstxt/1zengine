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
    /// 固定レジスタへ置いた数値変数へ書く。スロットはフレーム前の退避に使う。
    NStoreFixed {
        slot: u32,
        reg: u16,
        src: u16,
    },
    NMove {
        dst: u32,
        src: u32,
    },
    /// 数値の二項計算を、途中レジスタを通さず変数へ書く。
    NBinStore {
        kind: u8,
        slot: u32,
        a: u16,
        b: u16,
    },
    /// 数値の二項計算を、固定レジスタへ置いた変数へ書く。
    NBinStoreFixed {
        kind: u8,
        slot: u32,
        reg: u16,
        a: u16,
        b: u16,
    },
    /// 数値の二項計算を、固定レジスタへ置いた変数へ加算または乗算する。
    NBinHowFixed {
        kind: u8,
        how: u8,
        slot: u32,
        reg: u16,
        a: u16,
        b: u16,
    },
    NAddTo {
        slot: u32,
        src: u16,
    },
    NAddToFixed {
        slot: u32,
        reg: u16,
        src: u16,
    },
    /// 固定レジスタへの数値加算が2つ続くとき、順序を保ったまま1命令で行う。
    NAddToFixed2 {
        slot_a: u32,
        reg_a: u16,
        src_a: u16,
        slot_b: u32,
        reg_b: u16,
        src_b: u16,
    },
    NMulTo {
        slot: u32,
        src: u16,
    },
    NMulToFixed {
        slot: u32,
        reg: u16,
        src: u16,
    },
    NLoadAt {
        dst: u16,
        base: u32,
        len: u32,
        idx: u16,
    },
    NLoadAtBin {
        kind: u8,
        dst: u16,
        base: u32,
        len: u32,
        a: u16,
        b: u16,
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
    /// 入れ子の数値二項計算。内側の丸めを残したまま外側まで計算する。
    NBin3 {
        outer: u8,
        inner: u8,
        inner_left: u8,
        dst: u16,
        a: u16,
        b: u16,
        c: u16,
    },
    /// 両側が入れ子の数値二項計算。3段の丸めを残したまま計算する。
    NBin4 {
        outer: u8,
        left: u8,
        right: u8,
        dst: u16,
        a: u16,
        b: u16,
        c: u16,
        d: u16,
    },
    /// `NBin` の入力のうち、slots の bit に応じた側を変数から直接読む。
    NBinVar {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
        slots: u8,
    },
    /// `NBin` の入力のうち、vals の bit に応じた側を値レジスタから数値へ直して読む。
    NBinVal {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
        vals: u8,
    },
    /// 固定長の数値配列から読んだ値を、もう片方の数値とその場で計算する。
    NBinLoadAt {
        kind: u8,
        index_kind: u8,
        dst: u16,
        value: u16,
        base: u32,
        len: u32,
        a: u16,
        b: u16,
        other: u16,
        array_first: u8,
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
    /// `NCmp` の入力のうち、slots の bit に応じた側を変数から直接読む。
    NCmpVar {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
        slots: u8,
    },
    /// `NCmp` の入力のうち、vals の bit に応じた側を値レジスタから数値へ直して読む。
    NCmpVal {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
        vals: u8,
    },
    /// 繰り返しのカウンタを進め、まだ回るなら本体の先頭へ戻る。
    NRepeat {
        counter: u16,
        limit: u16,
        ip: u32,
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
    JumpCmpIf {
        kind: u8,
        a: u16,
        b: u16,
        ip: u32,
    },
    JumpCmpIfNot {
        kind: u8,
        a: u16,
        b: u16,
        ip: u32,
    },
    /// 数値と固定長の数値配列の要素を比較して分岐する。範囲外の要素は空文字として比較する。
    JumpCmpNumAtIf {
        cmp: NumAtCmp,
        ip: u32,
    },
    JumpCmpNumAtIfNot {
        cmp: NumAtCmp,
        ip: u32,
    },
    JumpContainsIf {
        hay: u16,
        needle: u16,
        ip: u32,
    },
    JumpContainsIfNot {
        hay: u16,
        needle: u16,
        ip: u32,
    },
    JumpVIf {
        r: u16,
        ip: u32,
    },
    JumpVIfNot {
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
    VMove {
        dst: u32,
        src: u32,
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
    /// `VJoin` の入力のうち、nums の bit に応じた側を数値レジスタから直接読む。
    VJoinMixed {
        dst: u16,
        a: u16,
        b: u16,
        nums: u8,
    },
    VCmp {
        kind: u8,
        dst: u16,
        a: u16,
        b: u16,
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
    /// リストの値を数値へ直して読む。途中の値レジスタを作らない。
    LLoadNum {
        dst: u16,
        list: u32,
        idx: u16,
    },
    LLoadNumBin {
        kind: u8,
        dst: u16,
        list: u32,
        a: u16,
        b: u16,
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
    Call(u32),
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
pub(crate) enum CallMove {
    Num { slot: u32, src: u16 },
    NumVal { slot: u32, src: u16 },
    Val { slot: u32, src: u16 },
    ValNum { slot: u32, src: u16 },
}

#[derive(Clone, Debug)]
pub(crate) struct CallInst {
    pub func: u16,
    pub moves: Vec<CallMove>,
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
    /// 角度が定数なら 1。そのとき `cos` と `sin` は変換時に求めてある。
    pub angle_const: u8,
    pub cos: f64,
    pub sin: f64,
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
pub(crate) struct NumAtCmp {
    pub kind: u8,
    pub num: u16,
    pub base: u32,
    pub len: u32,
    pub index_kind: u8,
    pub a: u16,
    pub b: u16,
    pub num_first: u8,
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
    /// 連結を材料へ分け、名前を作るのは実行時だけにする。
    Template(u32),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CostumeTemplate {
    pub start: u32,
    pub len: u16,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CostumePart {
    Text(u32),
    Num(u16),
    Val(u16),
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
    /// 命令位置から元のブロックへの対応。実行時の命令にはしない。
    pub blocks: Vec<(u32, u32)>,
    pub consts: Vec<f64>,
    /// 先頭の定数レジスタの数。初期化の最初に一度だけ読み込む。
    pub const_count: u16,
    /// wasm 用にループの外へ出した定数レジスタ。
    pub const_holds: Vec<(u16, f64)>,
    /// 数値スロットから固定レジスタへの対応。配列の要素や置ききれない変数は `u16::MAX`。
    pub num_to_reg: Vec<u16>,
    /// 固定レジスタへ置いた数値スロットとレジスタ。フレームのたびに初期値へ戻す。
    pub num_reg_slots: Vec<(u32, u16)>,
    /// 先頭の文字列定数レジスタの数。初期化の最初に一度だけ読み込む。
    pub text_count: u16,
    /// 値スロットから固定レジスタへの対応。配列の要素や置ききれない変数は `u16::MAX`。
    pub val_to_reg: Vec<u16>,
    /// 固定レジスタへ置いた値スロットとレジスタ。フレームのたびに初期値へ戻す。
    pub val_reg_slots: Vec<(u32, u16)>,
    pub strs: Vec<std::sync::Arc<str>>,
    pub costume_templates: Vec<CostumeTemplate>,
    pub costume_parts: Vec<CostumePart>,
    pub calls: Vec<CallInst>,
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

#[cfg(feature = "op-counts")]
pub(crate) fn op_name(op: Op) -> &'static str {
    match op {
        Op::Stop => "Stop",
        Op::NImm { .. } => "NImm",
        Op::NCopy { .. } => "NCopy",
        Op::NLoad { .. } => "NLoad",
        Op::NStore { .. } => "NStore",
        Op::NStoreFixed { .. } => "NStoreFixed",
        Op::NMove { .. } => "NMove",
        Op::NBinStore { .. } => "NBinStore",
        Op::NBinStoreFixed { .. } => "NBinStoreFixed",
        Op::NBinHowFixed { .. } => "NBinHowFixed",
        Op::NAddTo { .. } => "NAddTo",
        Op::NAddToFixed { .. } => "NAddToFixed",
        Op::NAddToFixed2 { .. } => "NAddToFixed2",
        Op::NMulTo { .. } => "NMulTo",
        Op::NMulToFixed { .. } => "NMulToFixed",
        Op::NLoadAt { .. } => "NLoadAt",
        Op::NLoadAtBin { .. } => "NLoadAtBin",
        Op::NStoreAt { .. } => "NStoreAt",
        Op::NAddAt { .. } => "NAddAt",
        Op::NMulAt { .. } => "NMulAt",
        Op::NBin { .. } => "NBin",
        Op::NBin3 { .. } => "NBin3",
        Op::NBin4 { .. } => "NBin4",
        Op::NBinVar { .. } => "NBinVar",
        Op::NBinVal { .. } => "NBinVal",
        Op::NBinLoadAt { .. } => "NBinLoadAt",
        Op::NUn { .. } => "NUn",
        Op::NCmp { .. } => "NCmp",
        Op::NCmpVar { .. } => "NCmpVar",
        Op::NCmpVal { .. } => "NCmpVal",
        Op::NRepeat { .. } => "NRepeat",
        Op::NTruth { .. } => "NTruth",
        Op::Jump(_) => "Jump",
        Op::JumpIf { .. } => "JumpIf",
        Op::JumpIfNot { .. } => "JumpIfNot",
        Op::JumpCmpIf { .. } => "JumpCmpIf",
        Op::JumpCmpIfNot { .. } => "JumpCmpIfNot",
        Op::JumpCmpNumAtIf { .. } => "JumpCmpNumAtIf",
        Op::JumpCmpNumAtIfNot { .. } => "JumpCmpNumAtIfNot",
        Op::JumpContainsIf { .. } => "JumpContainsIf",
        Op::JumpContainsIfNot { .. } => "JumpContainsIfNot",
        Op::JumpVIf { .. } => "JumpVIf",
        Op::JumpVIfNot { .. } => "JumpVIfNot",
        Op::VImm { .. } => "VImm",
        Op::VBool { .. } => "VBool",
        Op::VFromNum { .. } => "VFromNum",
        Op::VFromFlag { .. } => "VFromFlag",
        Op::VToNum { .. } => "VToNum",
        Op::VLoad { .. } => "VLoad",
        Op::VStore { .. } => "VStore",
        Op::VMove { .. } => "VMove",
        Op::VLoadNumAt { .. } => "VLoadNumAt",
        Op::VAddTo { .. } => "VAddTo",
        Op::VMulTo { .. } => "VMulTo",
        Op::VJoinTo { .. } => "VJoinTo",
        Op::VJoin { .. } => "VJoin",
        Op::VJoinMixed { .. } => "VJoinMixed",
        Op::VCmp { .. } => "VCmp",
        Op::VTruth { .. } => "VTruth",
        Op::VLen { .. } => "VLen",
        Op::VLetter { .. } => "VLetter",
        Op::VContains { .. } => "VContains",
        Op::VLoadAt { .. } => "VLoadAt",
        Op::VStoreAt { .. } => "VStoreAt",
        Op::VAddAt { .. } => "VAddAt",
        Op::VMulAt { .. } => "VMulAt",
        Op::VJoinAt { .. } => "VJoinAt",
        Op::LLen { .. } => "LLen",
        Op::LLoad { .. } => "LLoad",
        Op::LLoadNum { .. } => "LLoadNum",
        Op::LLoadNumBin { .. } => "LLoadNumBin",
        Op::LStore { .. } => "LStore",
        Op::LAdd { .. } => "LAdd",
        Op::LMul { .. } => "LMul",
        Op::LJoin { .. } => "LJoin",
        Op::LPush { .. } => "LPush",
        Op::LClear { .. } => "LClear",
        Op::ZeroNum { .. } => "ZeroNum",
        Op::ZeroVal { .. } => "ZeroVal",
        Op::Clock { .. } => "Clock",
        Op::Call(_) => "Call",
        Op::Return { .. } => "Return",
        Op::Ease(_) => "Ease",
        Op::Batch(_) => "Batch",
        Op::Bezier(_) => "Bezier",
        Op::Rotate(_) => "Rotate",
        Op::Distance(_) => "Distance",
        Op::Direction(_) => "Direction",
        Op::ClampB(_) => "ClampB",
        Op::Draw(_) => "Draw",
        Op::Shock(_) => "Shock",
        Op::Effect { .. } => "Effect",
    }
}
