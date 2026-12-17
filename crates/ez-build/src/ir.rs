//! 生成途中の Scratch 用の中間表現。
//!
//! `ez-core` の式を、解決済みの Scratch 変数や一時変数で表す式に直し、
//! 定数のたたみ込みを行いながら組み立てる。書き出しは `lower` モジュールが行う。

use ez_core::{BinaryOp, MathOp};

/// 定数値。Scratch の値の変換と比較はこれを通す。
#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    Num(f64),
    Text(String),
    Bool(bool),
}

impl ConstVal {
    pub fn to_number(&self) -> f64 {
        match self {
            Self::Num(n) => *n,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Text(s) => text_to_number(s),
        }
    }

    pub fn to_scratch_string(&self) -> String {
        match self {
            Self::Num(n) => format_num(*n),
            Self::Bool(b) => {
                if *b {
                    "true".to_owned()
                } else {
                    "false".to_owned()
                }
            }
            Self::Text(s) => s.clone(),
        }
    }

    pub fn to_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Num(n) => !n.is_nan() && *n != 0.0,
            Self::Text(s) => ez_core::cast::truth_text(s),
        }
    }
}

/// 通し番号から、できるだけ短い ID を作る。
pub(crate) fn short_id(mut n: usize) -> String {
    const DIGITS: &[u8; 64] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_-";
    let mut chars = vec![char::from(DIGITS[n % 64])];
    n /= 64;
    while n > 0 {
        chars.push(char::from(DIGITS[n % 64]));
        n /= 64;
    }
    chars.iter().rev().collect()
}

/// 数値を Scratch (JavaScript) の文字列にする。
pub fn format_num(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    if value.fract() == 0.0 && value.abs() <= 9.0e15 {
        return format!("{}", value as i64);
    }
    format!("{value}")
}

/// scratch-vm の log 演算と同じ手順で10を底とする対数を取る。
pub fn scratch_log10(value: f64) -> f64 {
    value.ln() / std::f64::consts::LN_10
}

/// 文字列を数値として読めたら返す。空文字は数値にしない。
fn string_number(text: &str) -> Option<f64> {
    if text.trim().is_empty() {
        return None;
    }
    let value = ez_core::cast::parse_number(text);
    if value.is_nan() { None } else { Some(value) }
}

/// Scratch の `toNumber`。空文字と読めない文字列は 0。
pub fn text_to_number(text: &str) -> f64 {
    ez_core::cast::number_or_zero(ez_core::cast::parse_number(text))
}

/// Scratch の `isNumber` の代わり。数値として比較できる値か。
fn as_compare_number(value: &ConstVal) -> Option<f64> {
    match value {
        ConstVal::Num(n) => {
            if n.is_nan() {
                None
            } else {
                Some(*n)
            }
        }
        ConstVal::Text(s) => string_number(s).filter(|n| !n.is_nan()),
        ConstVal::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
    }
}

/// Scratch の比較の順序。両方数値なら数値で、それ以外は小文字にした文字列で比べる。
pub fn scratch_cmp(a: &ConstVal, b: &ConstVal) -> std::cmp::Ordering {
    if let (Some(x), Some(y)) = (as_compare_number(a), as_compare_number(b)) {
        return x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
    }
    a.to_scratch_string()
        .to_lowercase()
        .cmp(&b.to_scratch_string().to_lowercase())
}

/// Scratch の剰余。符号は割る数に合わせる。
pub fn scratch_mod(a: f64, b: f64) -> f64 {
    let mut result = a % b;
    if result / b < 0.0 {
        result += b;
    }
    result
}

pub fn const_binary(op: BinaryOp, a: &ConstVal, b: &ConstVal) -> ConstVal {
    let na = a.to_number();
    let nb = b.to_number();
    match op {
        BinaryOp::Add => ConstVal::Num(na + nb),
        BinaryOp::Sub => ConstVal::Num(na - nb),
        BinaryOp::Mul => ConstVal::Num(na * nb),
        BinaryOp::Div => ConstVal::Num(na / nb),
        BinaryOp::Mod => ConstVal::Num(scratch_mod(na, nb)),
        BinaryOp::Lt => ConstVal::Bool(scratch_cmp(a, b) == std::cmp::Ordering::Less),
        BinaryOp::Gt => ConstVal::Bool(scratch_cmp(a, b) == std::cmp::Ordering::Greater),
        BinaryOp::Eq => ConstVal::Bool(scratch_cmp(a, b) == std::cmp::Ordering::Equal),
        BinaryOp::And => ConstVal::Bool(a.to_bool() && b.to_bool()),
        BinaryOp::Or => ConstVal::Bool(a.to_bool() || b.to_bool()),
        BinaryOp::Join => ConstVal::Text(format!(
            "{}{}",
            a.to_scratch_string(),
            b.to_scratch_string()
        )),
        BinaryOp::Contains => {
            // `a` が `b` を含むか。ez-core の定義はこの向き。
            let hay = a.to_scratch_string().to_lowercase();
            let needle = b.to_scratch_string().to_lowercase();
            ConstVal::Bool(hay.contains(&needle))
        }
        BinaryOp::LetterOf => {
            let text = b.to_scratch_string();
            let chars: Vec<char> = text.chars().collect();
            let index = na as i64;
            let value = if index >= 1 && (index as usize) <= chars.len() {
                chars[(index - 1) as usize].to_string()
            } else {
                String::new()
            };
            ConstVal::Text(value)
        }
    }
}

pub fn const_math(op: MathOp, a: &ConstVal) -> ConstVal {
    let n = a.to_number();
    let value = match op {
        MathOp::Abs => n.abs(),
        MathOp::Floor => n.floor(),
        MathOp::Ceiling => n.ceil(),
        MathOp::Round => n.round(),
        MathOp::Sqrt => n.sqrt(),
        MathOp::Sin => (n * std::f64::consts::PI / 180.0).sin(),
        MathOp::Cos => (n * std::f64::consts::PI / 180.0).cos(),
        MathOp::Tan => (n * std::f64::consts::PI / 180.0).tan(),
        MathOp::Asin => n.asin() * 180.0 / std::f64::consts::PI,
        MathOp::Acos => n.acos() * 180.0 / std::f64::consts::PI,
        MathOp::Atan => n.atan() * 180.0 / std::f64::consts::PI,
        MathOp::Ln => n.ln(),
        MathOp::Log => scratch_log10(n),
        MathOp::Exp => n.exp(),
        MathOp::Exp10 => 10f64.powf(n),
    };
    ConstVal::Num(value)
}

/// 解決済みの式。
#[derive(Clone, Debug, PartialEq)]
pub enum SExpr {
    Num(f64),
    Text(String),
    Bool(bool),
    /// Scratch の変数 (一時変数も同じ形で表す)。
    Var {
        id: String,
        name: String,
        numeric: bool,
    },
    ListItem {
        id: String,
        name: String,
        index: Box<SExpr>,
    },
    ListLen {
        id: String,
        name: String,
    },
    ListContains {
        id: String,
        name: String,
        item: Box<SExpr>,
    },
    /// カスタムブロックの引数。
    Arg {
        name: String,
    },
    /// Scratch のプロジェクトタイマー（秒）。
    Timer,
    Binary {
        op: BinaryOp,
        a: Box<SExpr>,
        b: Box<SExpr>,
    },
    Not(Box<SExpr>),
    Math {
        op: MathOp,
        a: Box<SExpr>,
    },
    Length(Box<SExpr>),
}

impl SExpr {
    pub fn var(id: &str, name: &str, numeric: bool) -> Self {
        Self::Var {
            id: id.to_owned(),
            name: name.to_owned(),
            numeric,
        }
    }

    /// 定数として評価できる値。
    pub fn const_val(&self) -> Option<ConstVal> {
        match self {
            Self::Num(n) => Some(ConstVal::Num(*n)),
            Self::Text(s) => Some(ConstVal::Text(s.clone())),
            Self::Bool(b) => Some(ConstVal::Bool(*b)),
            _ => None,
        }
    }

    /// 数値としての下読みで意味が変わらない式か。
    /// `+ 0` や `* 1` を消せるのはこの式だけにする。
    pub fn is_numeric(&self) -> bool {
        match self {
            Self::Num(_) => true,
            Self::Var { numeric, .. } => *numeric,
            Self::ListLen { .. } => true,
            Self::Math { .. } => true,
            Self::Length(_) => true,
            Self::Binary { op, .. } => matches!(
                op,
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod
            ),
            _ => false,
        }
    }

    fn is_const_num(&self, value: f64) -> bool {
        matches!(self, Self::Num(n) if *n == value)
    }
}

pub(crate) fn binary(op: BinaryOp, a: SExpr, b: SExpr) -> SExpr {
    if let (Some(x), Some(y)) = (a.const_val(), b.const_val()) {
        return match const_binary(op, &x, &y) {
            ConstVal::Num(n) => SExpr::Num(n),
            ConstVal::Text(s) => SExpr::Text(s),
            ConstVal::Bool(v) => SExpr::Bool(v),
        };
    }
    match op {
        BinaryOp::Add => {
            if a.is_const_num(0.0) && b.is_numeric() {
                return b;
            }
            if b.is_const_num(0.0) && a.is_numeric() {
                return a;
            }
        }
        BinaryOp::Sub if b.is_const_num(0.0) && a.is_numeric() => {
            return a;
        }
        BinaryOp::Mul => {
            if a.is_const_num(1.0) && b.is_numeric() {
                return b;
            }
            if b.is_const_num(1.0) && a.is_numeric() {
                return a;
            }
        }
        BinaryOp::Div if b.is_const_num(1.0) && a.is_numeric() => {
            return a;
        }
        _ => {}
    }
    SExpr::Binary {
        op,
        a: Box::new(a),
        b: Box::new(b),
    }
}

pub fn s_add(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Add, a, b)
}

pub fn s_sub(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Sub, a, b)
}

pub fn s_mul(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Mul, a, b)
}

pub fn s_div(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Div, a, b)
}

pub fn s_mod(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Mod, a, b)
}

pub fn s_lt(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Lt, a, b)
}

pub fn s_gt(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Gt, a, b)
}

pub fn s_eq(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Eq, a, b)
}

pub fn s_and(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::And, a, b)
}

pub fn s_or(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Or, a, b)
}

pub fn s_join(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Join, a, b)
}

pub fn s_contains(a: SExpr, b: SExpr) -> SExpr {
    binary(BinaryOp::Contains, a, b)
}

pub fn s_not(a: SExpr) -> SExpr {
    if let Some(v) = a.const_val() {
        return SExpr::Bool(!v.to_bool());
    }
    SExpr::Not(Box::new(a))
}

pub fn s_math(op: MathOp, a: SExpr) -> SExpr {
    if let Some(ConstVal::Num(n)) = a.const_val().map(|v| const_math(op, &v)) {
        return SExpr::Num(n);
    }
    SExpr::Math { op, a: Box::new(a) }
}

pub fn s_length(a: SExpr) -> SExpr {
    if let Some(v) = a.const_val() {
        let text = v.to_scratch_string();
        return SExpr::Num(text.encode_utf16().count() as f64);
    }
    SExpr::Length(Box::new(a))
}

/// `exp(ln(a) * b)` の累乗。小さい整数の指数は掛け算にする。
/// 呼ぶ側は底が負にならない式だけ渡す。指数 0 は元の式のまま出す。
pub fn s_pow(a: SExpr, b: SExpr) -> SExpr {
    if let (Some(x), Some(y)) = (a.const_val(), b.const_val()) {
        let result = (x.to_number().ln() * y.to_number()).exp();
        return SExpr::Num(result);
    }
    if let SExpr::Num(p) = b {
        if p == 1.0 {
            return s_mul(a, SExpr::Num(1.0));
        }
        if p == 2.0 {
            return s_mul(a.clone(), a);
        }
        if p == 3.0 {
            return s_mul(s_mul(a.clone(), a.clone()), a);
        }
        if p == 4.0 {
            let sq = s_mul(a.clone(), a);
            return s_mul(sq.clone(), sq);
        }
        if p == 5.0 {
            let sq = s_mul(a.clone(), a.clone());
            return s_mul(s_mul(sq.clone(), sq), a);
        }
        if p == 6.0 {
            let sq = s_mul(a.clone(), a.clone());
            let cube = s_mul(sq, a);
            return s_mul(cube.clone(), cube);
        }
        if p == -1.0 {
            return s_div(SExpr::Num(1.0), a);
        }
        if p == -2.0 {
            return s_div(SExpr::Num(1.0), s_mul(a.clone(), a));
        }
    }
    let ln_a = s_math(MathOp::Ln, a);
    s_math(MathOp::Exp, s_mul(ln_a, b))
}

/// 生成した文。
#[derive(Clone, Debug, PartialEq)]
pub enum SStmt {
    SetVar {
        id: String,
        name: String,
        value: SExpr,
    },
    SetEffect {
        effect: &'static str,
        value: SExpr,
    },
    Goto {
        x: SExpr,
        y: SExpr,
    },
    PointDir {
        dir: SExpr,
    },
    SetSize {
        size: SExpr,
    },
    SwitchCostume {
        costume: SExpr,
    },
    Stamp,
    PenClear,
    Hide,
    ResetTimer,
    ClearGfx,
    PlaySound {
        name: SExpr,
    },
    If {
        cond: SExpr,
        then: Vec<SStmt>,
        els: Vec<SStmt>,
    },
    Repeat {
        times: SExpr,
        body: Vec<SStmt>,
    },
    RepeatUntil {
        cond: SExpr,
        body: Vec<SStmt>,
    },
    /// 書き出し側の定義を呼ぶ。引数は直接渡す引数だけを順に並べる。
    Call {
        def: usize,
        args: Vec<SExpr>,
    },
    Stop,
    AddToList {
        id: String,
        name: String,
        item: SExpr,
    },
    ClearList {
        id: String,
        name: String,
    },
    DeleteList {
        id: String,
        name: String,
        index: SExpr,
    },
    ReplaceList {
        id: String,
        name: String,
        index: SExpr,
        item: SExpr,
    },
}

/// カスタムブロックの定義。
#[derive(Clone, Debug)]
pub struct DefInfo {
    pub proccode: String,
    /// 直接渡す引数の名前。順序はプロトコードのプレースホルダと合わせる。
    pub direct_params: Vec<String>,
    pub arg_ids: Vec<String>,
    pub warp: bool,
    pub body: Vec<SStmt>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_by_zero_is_nan() {
        assert!(scratch_mod(5.0, 0.0).is_nan());
        assert!(scratch_mod(-5.0, 0.0).is_nan());
        assert_eq!(scratch_mod(-5.0, 3.0), 1.0);
        assert_eq!(scratch_mod(5.0, -3.0), -1.0);
    }

    #[test]
    fn booleans_compare_as_numbers() {
        assert_eq!(
            const_binary(BinaryOp::Eq, &ConstVal::Bool(true), &ConstVal::Num(1.0)),
            ConstVal::Bool(true)
        );
        assert_eq!(
            const_binary(BinaryOp::Eq, &ConstVal::Bool(false), &ConstVal::Num(0.0)),
            ConstVal::Bool(true)
        );
        assert_eq!(
            const_binary(
                BinaryOp::Eq,
                &ConstVal::Bool(true),
                &ConstVal::Text("true".to_owned())
            ),
            ConstVal::Bool(true)
        );
    }
}
