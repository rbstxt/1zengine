//! Scratch の型変換と比較。`scratch-vm` の `src/util/cast.js` と `scratch3_operators.js` に合わせる。

use std::borrow::Cow;
use std::sync::Arc;

pub(crate) const BIN_ADD: u8 = 0;
pub(crate) const BIN_SUB: u8 = 1;
pub(crate) const BIN_MUL: u8 = 2;
pub(crate) const BIN_DIV: u8 = 3;
pub(crate) const BIN_MOD: u8 = 4;

pub(crate) const UN_ABS: u8 = 0;
pub(crate) const UN_FLOOR: u8 = 1;
pub(crate) const UN_CEIL: u8 = 2;
pub(crate) const UN_ROUND: u8 = 3;
pub(crate) const UN_SQRT: u8 = 4;
pub(crate) const UN_SIN: u8 = 5;
pub(crate) const UN_COS: u8 = 6;
pub(crate) const UN_TAN: u8 = 7;
pub(crate) const UN_ASIN: u8 = 8;
pub(crate) const UN_ACOS: u8 = 9;
pub(crate) const UN_ATAN: u8 = 10;
pub(crate) const UN_LN: u8 = 11;
pub(crate) const UN_LOG: u8 = 12;
pub(crate) const UN_EXP: u8 = 13;
pub(crate) const UN_EXP10: u8 = 14;

pub(crate) const CMP_LT: u8 = 0;
pub(crate) const CMP_GT: u8 = 1;
pub(crate) const CMP_EQ: u8 = 2;

/// 画面に出す値。数値の NaN はそのまま残る。
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Text(String),
    Bool(bool),
}

/// 実行中の値。文字列は共有して、フレームをまたぐコピーを軽くする。
#[derive(Clone, Debug)]
pub(crate) enum Cell {
    Num(f64),
    Text(Arc<str>),
    Bool(bool),
}

impl Cell {
    pub(crate) fn num(value: f64) -> Self {
        Self::Num(value)
    }

    pub(crate) fn text(value: impl AsRef<str>) -> Self {
        Self::Text(Arc::from(value.as_ref()))
    }

    pub(crate) fn to_value(&self) -> Value {
        match self {
            Self::Num(value) => Value::Num(*value),
            Self::Text(value) => Value::Text(value.to_string()),
            Self::Bool(value) => Value::Bool(*value),
        }
    }
}

/// 計算に入れるときの NaN 潰し。空文字は [`js_number`] 側で 0 になる。
#[inline]
pub(crate) fn num(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value }
}

pub(crate) fn bin_num(kind: u8, a: f64, b: f64) -> f64 {
    let a = num(a);
    let b = num(b);
    match kind {
        BIN_ADD => a + b,
        BIN_SUB => a - b,
        BIN_MUL => a * b,
        BIN_DIV => a / b,
        BIN_MOD => scratch_mod(a, b),
        _ => 0.0,
    }
}

pub(crate) fn un_num(kind: u8, value: f64) -> f64 {
    let value = num(value);
    match kind {
        UN_ABS => value.abs(),
        UN_FLOOR => value.floor(),
        UN_CEIL => value.ceil(),
        UN_ROUND => scratch_round(value),
        UN_SQRT => value.sqrt(),
        UN_SIN => scratch_sin(value),
        UN_COS => scratch_cos(value),
        UN_TAN => scratch_tan(value),
        UN_ASIN => (value.asin() * 180.0) / std::f64::consts::PI,
        UN_ACOS => (value.acos() * 180.0) / std::f64::consts::PI,
        UN_ATAN => (value.atan() * 180.0) / std::f64::consts::PI,
        UN_LN => value.ln(),
        UN_LOG => value.ln() / std::f64::consts::LN_10,
        UN_EXP => value.exp(),
        UN_EXP10 => 10.0_f64.powf(value),
        _ => 0.0,
    }
}

/// 除数の符号に合わせる剰余。
pub(crate) fn scratch_mod(n: f64, modulus: f64) -> f64 {
    let mut result = n % modulus;
    if result / modulus < 0.0 {
        result += modulus;
    }
    result
}

pub(crate) fn scratch_round(value: f64) -> f64 {
    let value = num(value);
    let floor = value.floor();
    let result = if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    };
    if result == 0.0 && value < 0.0 {
        -0.0
    } else {
        result
    }
}

fn round10(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let scaled = value * 1e10;
    let fast = scaled.round() / 1e10;
    let fraction = (scaled - scaled.trunc()).abs();
    if (fraction - 0.5).abs() > 4e-6 {
        return fast;
    }
    // 丸めの境目では、二進数の値を十進数へ正確に写してから丸める。
    format!("{value:.10}").parse().unwrap_or(fast)
}

fn radians(deg: f64) -> f64 {
    (std::f64::consts::PI * num(deg)) / 180.0
}

pub(crate) fn scratch_atan_deg(value: f64) -> f64 {
    (value.atan() * 180.0) / std::f64::consts::PI
}

pub(crate) fn scratch_sin(deg: f64) -> f64 {
    round10(radians(deg).sin())
}

pub(crate) fn scratch_cos(deg: f64) -> f64 {
    round10(radians(deg).cos())
}

pub(crate) fn scratch_tan(deg: f64) -> f64 {
    let angle = num(deg) % 360.0;
    if angle == -270.0 || angle == 90.0 {
        return f64::INFINITY;
    }
    if angle == -90.0 || angle == 270.0 {
        return f64::NEG_INFINITY;
    }
    round10(radians(angle).tan())
}

pub(crate) fn scratch_clamp(value: f64, min: f64, max: f64) -> f64 {
    let value = num(value);
    let min = num(min);
    let max = num(max);
    if value < min {
        min
    } else if max < value {
        max
    } else {
        value
    }
}

pub(crate) fn compare_nums(a: f64, b: f64) -> i32 {
    if a.is_nan() || b.is_nan() {
        return cmp_ignore_case(&number_string(a), &number_string(b));
    }
    if (a == f64::INFINITY && b == f64::INFINITY)
        || (a == f64::NEG_INFINITY && b == f64::NEG_INFINITY)
    {
        return 0;
    }
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        0
    }
}

pub(crate) fn cmp_flag(kind: u8, order: i32) -> f64 {
    let yes = match kind {
        CMP_LT => order < 0,
        CMP_GT => order > 0,
        _ => order == 0,
    };
    if yes { 1.0 } else { 0.0 }
}

pub(crate) fn js_number(cell: &Cell) -> f64 {
    match cell {
        Cell::Num(value) => *value,
        Cell::Bool(true) => 1.0,
        Cell::Bool(false) => 0.0,
        Cell::Text(value) => parse_js_number(value),
    }
}

pub(crate) fn to_number(cell: &Cell) -> f64 {
    num(js_number(cell))
}

pub(crate) fn truth_num(value: f64) -> bool {
    value != 0.0 && !value.is_nan()
}

pub(crate) fn truth(cell: &Cell) -> bool {
    match cell {
        Cell::Bool(value) => *value,
        Cell::Num(value) => truth_num(*value),
        Cell::Text(value) => {
            !(value.is_empty() || value.as_ref() == "0" || value.eq_ignore_ascii_case("false"))
        }
    }
}

pub(crate) fn compare(a: &Cell, b: &Cell) -> i32 {
    let mut n1 = js_number(a);
    let mut n2 = js_number(b);
    if n1 == 0.0 && not_actually_zero(a) {
        n1 = f64::NAN;
    } else if n2 == 0.0 && not_actually_zero(b) {
        n2 = f64::NAN;
    }
    if n1.is_nan() || n2.is_nan() {
        return cmp_ignore_case(&to_string(a), &to_string(b));
    }
    compare_nums(n1, n2)
}

fn not_actually_zero(cell: &Cell) -> bool {
    let Cell::Text(value) = cell else {
        return false;
    };
    value.trim().is_empty()
}

fn cmp_ignore_case(a: &str, b: &str) -> i32 {
    if a.is_ascii() && b.is_ascii() {
        for (left, right) in a.bytes().zip(b.bytes()) {
            let left = left.to_ascii_lowercase();
            let right = right.to_ascii_lowercase();
            if left != right {
                return if left < right { -1 } else { 1 };
            }
        }
        return match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Greater => 1,
            std::cmp::Ordering::Equal => 0,
        };
    }
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    let mut left = a.encode_utf16();
    let mut right = b.encode_utf16();
    loop {
        match (left.next(), right.next()) {
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) => return if x < y { -1 } else { 1 },
            (None, Some(_)) => return -1,
            (Some(_), None) => return 1,
            (None, None) => return 0,
        }
    }
}

pub(crate) fn to_string(cell: &Cell) -> String {
    match cell {
        Cell::Num(value) => number_string(*value),
        Cell::Bool(true) => "true".to_string(),
        Cell::Bool(false) => "false".to_string(),
        Cell::Text(value) => value.to_string(),
    }
}

pub(crate) fn number_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value == f64::INFINITY {
        return "Infinity".to_string();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let abs = value.abs();
    if (1e-6..1e21).contains(&abs) {
        if value.fract() == 0.0 && abs < 9_007_199_254_740_992.0 {
            return format!("{}", value as i64);
        }
        return format!("{value}");
    }
    let text = format!("{value:e}");
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return text;
    };
    if exponent.starts_with('-') {
        format!("{mantissa}e{exponent}")
    } else {
        format!("{mantissa}e+{exponent}")
    }
}

pub(crate) fn join_cells(a: &Cell, b: &Cell) -> Cell {
    if let (Cell::Text(a), Cell::Text(b)) = (a, b) {
        if a.is_empty() {
            return Cell::Text(Arc::clone(b));
        }
        if b.is_empty() {
            return Cell::Text(Arc::clone(a));
        }
        return Cell::Text(join_str(a, b));
    }
    let a = cell_string(a);
    let b = cell_string(b);
    Cell::Text(join_str(&a, &b))
}

pub(crate) fn cell_string(cell: &Cell) -> Cow<'_, str> {
    match cell {
        Cell::Num(value) => Cow::Owned(number_string(*value)),
        Cell::Bool(true) => Cow::Borrowed("true"),
        Cell::Bool(false) => Cow::Borrowed("false"),
        Cell::Text(value) => Cow::Borrowed(value.as_ref()),
    }
}

pub(crate) fn join_str(a: &str, b: &str) -> Arc<str> {
    if a.is_empty() {
        Arc::from(b)
    } else if b.is_empty() {
        Arc::from(a)
    } else {
        Arc::from(format!("{a}{b}"))
    }
}

fn parse_js_number(value: &str) -> f64 {
    let text = value.trim();
    if text.is_empty() {
        return 0.0;
    }
    match text {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if let Some(value) = parse_prefixed_integer(text) {
        return value;
    }
    if !is_js_decimal(text) {
        return f64::NAN;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

fn parse_prefixed_integer(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'0' {
        return None;
    }
    let radix = match bytes[1] {
        b'x' | b'X' => 16,
        b'b' | b'B' => 2,
        b'o' | b'O' => 8,
        _ => return None,
    };
    let mut value = 0.0;
    for &byte in &bytes[2..] {
        let digit = match byte {
            b'0'..=b'9' => u32::from(byte - b'0'),
            b'a'..=b'f' => u32::from(byte - b'a') + 10,
            b'A'..=b'F' => u32::from(byte - b'A') + 10,
            _ => return Some(f64::NAN),
        };
        if digit >= radix {
            return Some(f64::NAN);
        }
        value = value * f64::from(radix) + f64::from(digit);
    }
    Some(value)
}

fn is_js_decimal(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        1
    } else {
        0
    };
    let mut digits = 0_usize;
    while at < bytes.len() && bytes[at].is_ascii_digit() {
        at += 1;
        digits += 1;
    }
    if at < bytes.len() && bytes[at] == b'.' {
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_digit() {
            at += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return false;
    }
    if at < bytes.len() && matches!(bytes[at], b'e' | b'E') {
        at += 1;
        if at < bytes.len() && matches!(bytes[at], b'+' | b'-') {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && bytes[at].is_ascii_digit() {
            at += 1;
        }
        if at == start {
            return false;
        }
    }
    at == bytes.len()
}

pub(crate) fn utf16_len(value: &str) -> f64 {
    value.encode_utf16().count() as f64
}

pub(crate) fn letter_index(index: f64) -> Option<usize> {
    let index = num(index) - 1.0;
    if index < 0.0 {
        return None;
    }
    Some(index as usize)
}

pub(crate) fn letter_unit(index: f64, value: &str) -> Option<u16> {
    let at = letter_index(index)?;
    if value.is_ascii() {
        return value.as_bytes().get(at).copied().map(u16::from);
    }
    value.encode_utf16().nth(at)
}

pub(crate) fn contains(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if hay.is_ascii() && needle.is_ascii() {
        let hay = hay.as_bytes();
        let needle = needle.as_bytes();
        return hay.len() >= needle.len()
            && hay
                .windows(needle.len())
                .any(|part| part.eq_ignore_ascii_case(needle));
    }
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// 1 始まりの添字。範囲外は None。
pub(crate) fn list_index(raw: f64, len: usize) -> Option<usize> {
    if !raw.is_finite() {
        return None;
    }
    let raw = raw.floor();
    if raw < 1.0 {
        return None;
    }
    let index = raw as usize;
    if index < 1 || index > len {
        None
    } else {
        Some(index - 1)
    }
}

pub(crate) fn finite_i64(value: f64) -> Option<i64> {
    if !value.is_finite() || value.fract() != 0.0 || value.abs() >= 9_007_199_254_740_992.0 {
        return None;
    }
    Some(value as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_compare() {
        assert_eq!(to_number(&Cell::text("")), 0.0);
        assert_eq!(to_number(&Cell::text("  ")), 0.0);
        assert_eq!(to_number(&Cell::Num(f64::NAN)), 0.0);
        assert_eq!(to_number(&Cell::text("12")), 12.0);
        assert_eq!(bin_num(BIN_ADD, f64::NAN, 1.0), 1.0);
        assert!(bin_num(BIN_DIV, 0.0, 0.0).is_nan());
        assert_eq!(scratch_mod(-5.0, 3.0), 1.0);
        assert_eq!(scratch_mod(5.0, -3.0), -1.0);
        assert_eq!(scratch_mod(-5.0, -3.0), -2.0);
        assert_eq!(scratch_round(1.5), 2.0);
        assert_eq!(scratch_round(-1.5), -1.0);
        assert_eq!(scratch_sin(90.0), 1.0);
        assert_eq!(scratch_cos(0.0), 1.0);
        assert_eq!(scratch_tan(90.0), f64::INFINITY);
        assert_eq!(compare(&Cell::text("A"), &Cell::text("a")), 0);
        assert!(compare(&Cell::text(""), &Cell::Num(0.0)) < 0);
        assert_eq!(compare(&Cell::Num(1.0), &Cell::text("1")), 0);
        assert!(compare(&Cell::text("\u{e000}"), &Cell::text("\u{10000}")) > 0);
        assert_eq!(compare(&Cell::Bool(false), &Cell::Num(0.0)), 0);
        assert!(!truth(&Cell::text("false")));
        assert!(truth(&Cell::text("hello")));
        assert_eq!(to_string(&Cell::Num(12.0)), "12");
        assert_eq!(to_number(&Cell::text("0x10")), 16.0);
        assert_eq!(to_number(&Cell::text("0b10")), 2.0);
        assert_eq!(to_number(&Cell::text("0o10")), 8.0);
        assert_eq!(to_number(&Cell::text("inf")), 0.0);
        assert_eq!(to_number(&Cell::text("infinity")), 0.0);
        assert_eq!(scratch_round(0.49999999999999994), 0.0);
        assert_eq!(number_string(1e21), "1e+21");
        assert_eq!(number_string(1e-7), "1e-7");
        assert_eq!(number_string(1e20), "100000000000000000000");
        assert_eq!(number_string(0.000001), "0.000001");
    }
}
