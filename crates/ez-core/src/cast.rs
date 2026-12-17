//! Scratch と同じ値の変換。VMと書き出しでそろえる。

/// JavaScript の `Number(text)` に近い変換。読めない文字列は NaN。
pub fn parse_number(value: &str) -> f64 {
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

/// 数値として使うときは NaN を 0 にする。
pub fn number_or_zero(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value }
}

/// 文字列を真偽値にする。空、"0"、"false" だけが false。
pub fn truth_text(value: &str) -> bool {
    !(value.is_empty() || value == "0" || value.eq_ignore_ascii_case("false"))
}

/// 数値を真偽値にする。0とNaNだけがfalse。
pub fn truth_number(value: f64) -> bool {
    value != 0.0 && !value.is_nan()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_javascript() {
        assert_eq!(parse_number("0x10"), 16.0);
        assert_eq!(parse_number("0b10"), 2.0);
        assert_eq!(parse_number("0o10"), 8.0);
        assert_eq!(parse_number(" 12.5 "), 12.5);
        assert!(parse_number("abc").is_nan());
        assert!(parse_number("infinity").is_nan());
    }

    #[test]
    fn strings_follow_scratch_truth() {
        assert!(!truth_text(""));
        assert!(!truth_text("0"));
        assert!(!truth_text("FALSE"));
        assert!(truth_text("abc"));
        assert!(truth_text(" 0 "));
    }
}
