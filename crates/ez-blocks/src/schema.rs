//! 1z のブロックと rw-blocks の opcode、色、時間範囲の対応。

use ez_core::builtin::DefaultValue;
use ez_core::{Assign, BinaryOp, Builtin, Clock, Expr, MathOp, Param, ParamKind};

pub(crate) const TIME_BIT: u8 = 1;
pub(crate) const COLOR_BIT: u8 = 2;
pub(crate) const MENU_BIT: u8 = 4;
pub(crate) const COLOR2_BIT: u8 = 8;
pub(crate) const MENU2_BIT: u8 = 16;

pub(crate) const ROOT_INIT: &str = "ezroot_init";
pub(crate) const ROOT_FRAME: &str = "ezroot_frame";
pub(crate) const OP_INIT: &str = "ez_init";
pub(crate) const OP_FRAME: &str = "ez_frame";
pub(crate) const OP_FUNCTION: &str = "ez_function";

pub(crate) fn root_function(index: usize) -> String {
    format!("ezroot_fn_{index}")
}

pub(crate) fn block_ref(id: ez_core::BlockId) -> String {
    format!("b{}", id.0)
}

pub(crate) fn parse_block_ref(id: &str) -> Option<ez_core::BlockId> {
    id.strip_prefix('b')
        .filter(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|rest| rest.parse::<u32>().ok())
        .map(ez_core::BlockId)
}

pub(crate) fn builtin_key(builtin: Builtin) -> &'static str {
    match builtin {
        Builtin::Easing => "easing",
        Builtin::BatchEasing => "batch_easing",
        Builtin::Queue => "queue",
        Builtin::HsvaQueue => "hsva_queue",
        Builtin::Effect => "effect",
        Builtin::Cbg => "cbg",
        Builtin::Line => "line",
        Builtin::Arc => "arc",
        Builtin::Shape => "shape",
        Builtin::Shockwave => "shockwave",
        Builtin::Rotate => "rotate",
        Builtin::Distance => "distance",
        Builtin::Direction => "direction",
        Builtin::Clamp => "clamp",
        Builtin::Bezier => "bezier",
    }
}

pub(crate) fn builtin_from_key(key: &str) -> Option<Builtin> {
    Some(match key {
        "easing" => Builtin::Easing,
        "batch_easing" => Builtin::BatchEasing,
        "queue" => Builtin::Queue,
        "hsva_queue" => Builtin::HsvaQueue,
        "effect" => Builtin::Effect,
        "cbg" => Builtin::Cbg,
        "line" => Builtin::Line,
        "arc" => Builtin::Arc,
        "shape" => Builtin::Shape,
        "shockwave" => Builtin::Shockwave,
        "rotate" => Builtin::Rotate,
        "distance" => Builtin::Distance,
        "direction" => Builtin::Direction,
        "clamp" => Builtin::Clamp,
        "bezier" => Builtin::Bezier,
        _ => return None,
    })
}

pub(crate) fn builtin_opcode(builtin: Builtin, bits: u8) -> String {
    format!("ez_builtin_{}_{bits}", builtin_key(builtin))
}

pub(crate) fn parse_builtin_opcode(opcode: &str) -> Option<(Builtin, u8)> {
    let rest = opcode.strip_prefix("ez_builtin_")?;
    let (key, bits) = rest.rsplit_once('_')?;
    Some((builtin_from_key(key)?, bits.parse::<u8>().ok()?))
}

pub(crate) fn call_opcode(index: usize) -> String {
    format!("ez_call_{index}")
}

pub(crate) fn parse_call_opcode(opcode: &str) -> Option<usize> {
    opcode
        .strip_prefix("ez_call_")
        .and_then(|index| index.parse::<usize>().ok())
}

pub(crate) fn assign_key(how: Assign) -> &'static str {
    match how {
        Assign::Set => "set",
        Assign::Add => "add",
        Assign::Mul => "mul",
        Assign::Join => "join",
    }
}

pub(crate) fn assign_from_key(key: &str) -> Option<Assign> {
    Some(match key {
        "set" => Assign::Set,
        "add" => Assign::Add,
        "mul" => Assign::Mul,
        "join" => Assign::Join,
        _ => return None,
    })
}

pub(crate) fn assign_opcode(how: Assign, indexed: bool) -> String {
    format!(
        "ez_assign_{}{}",
        assign_key(how),
        if indexed { "_at" } else { "" }
    )
}

pub(crate) fn parse_assign_opcode(opcode: &str) -> Option<(Assign, bool)> {
    let rest = opcode.strip_prefix("ez_assign_")?;
    let (key, indexed) = rest
        .strip_suffix("_at")
        .map_or((rest, false), |key| (key, true));
    Some((assign_from_key(key)?, indexed))
}

pub(crate) fn binary_key(kind: BinaryOp) -> &'static str {
    match kind {
        BinaryOp::Add => "add",
        BinaryOp::Sub => "sub",
        BinaryOp::Mul => "mul",
        BinaryOp::Div => "div",
        BinaryOp::Mod => "mod",
        BinaryOp::Lt => "lt",
        BinaryOp::Gt => "gt",
        BinaryOp::Eq => "eq",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
        BinaryOp::Join => "join",
        BinaryOp::Contains => "contains",
        BinaryOp::LetterOf => "letter_of",
    }
}

pub(crate) fn binary_from_key(key: &str) -> Option<BinaryOp> {
    Some(match key {
        "add" => BinaryOp::Add,
        "sub" => BinaryOp::Sub,
        "mul" => BinaryOp::Mul,
        "div" => BinaryOp::Div,
        "mod" => BinaryOp::Mod,
        "lt" => BinaryOp::Lt,
        "gt" => BinaryOp::Gt,
        "eq" => BinaryOp::Eq,
        "and" => BinaryOp::And,
        "or" => BinaryOp::Or,
        "join" => BinaryOp::Join,
        "contains" => BinaryOp::Contains,
        "letter_of" => BinaryOp::LetterOf,
        _ => return None,
    })
}

pub(crate) fn binary_opcode(kind: BinaryOp) -> String {
    format!("ez_binary_{}", binary_key(kind))
}

pub(crate) fn parse_binary_opcode(opcode: &str) -> Option<BinaryOp> {
    opcode.strip_prefix("ez_binary_").and_then(binary_from_key)
}

pub(crate) fn math_key(kind: MathOp) -> &'static str {
    match kind {
        MathOp::Abs => "abs",
        MathOp::Floor => "floor",
        MathOp::Ceiling => "ceiling",
        MathOp::Round => "round",
        MathOp::Sqrt => "sqrt",
        MathOp::Sin => "sin",
        MathOp::Cos => "cos",
        MathOp::Tan => "tan",
        MathOp::Asin => "asin",
        MathOp::Acos => "acos",
        MathOp::Atan => "atan",
        MathOp::Ln => "ln",
        MathOp::Log => "log",
        MathOp::Exp => "exp",
        MathOp::Exp10 => "exp10",
    }
}

pub(crate) fn math_from_key(key: &str) -> Option<MathOp> {
    Some(match key {
        "abs" => MathOp::Abs,
        "floor" => MathOp::Floor,
        "ceiling" => MathOp::Ceiling,
        "round" => MathOp::Round,
        "sqrt" => MathOp::Sqrt,
        "sin" => MathOp::Sin,
        "cos" => MathOp::Cos,
        "tan" => MathOp::Tan,
        "asin" => MathOp::Asin,
        "acos" => MathOp::Acos,
        "atan" => MathOp::Atan,
        "ln" => MathOp::Ln,
        "log" => MathOp::Log,
        "exp" => MathOp::Exp,
        "exp10" => MathOp::Exp10,
        _ => return None,
    })
}

pub(crate) fn clock_key(clock: Clock) -> &'static str {
    match clock {
        Clock::Beat => "beat",
        Clock::Seconds => "seconds",
        Clock::Section => "section",
        Clock::Lyric => "lyric",
    }
}

pub(crate) fn clock_from_key(key: &str) -> Option<Clock> {
    Some(match key {
        "beat" => Clock::Beat,
        "seconds" => Clock::Seconds,
        "section" => Clock::Section,
        "lyric" => Clock::Lyric,
        _ => return None,
    })
}

pub(crate) fn number_text(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1.0e15 {
        format!("{value:.0}")
    } else {
        serde_json::to_string(&value).unwrap_or_else(|_| "0".to_owned())
    }
}

pub(crate) fn expr_key(expr: &Expr) -> String {
    serde_json::to_string(expr).unwrap_or_default()
}

pub(crate) fn default_expr(param: &Param) -> Expr {
    match param.default {
        DefaultValue::Num(value) => Expr::Num { value },
        DefaultValue::Text(value) => Expr::Text {
            value: value.to_owned(),
        },
        DefaultValue::Flag(value) => Expr::Bool { value },
    }
}

/// 真偽の入力が空のときの式。`.1z` の型を増やさず、Scratch と同じく false になる空文字で表す。
pub(crate) fn empty_bool_expr() -> Expr {
    Expr::Text {
        value: String::new(),
    }
}

pub(crate) fn is_empty_bool_expr(expr: &Expr) -> bool {
    matches!(expr, Expr::Text { value } if value.is_empty())
}

pub(crate) fn is_time_pair(params: &[Param], index: usize) -> bool {
    params
        .get(index)
        .is_some_and(|param| param.kind == ParamKind::Beat)
        && params
            .get(index + 1)
            .is_some_and(|param| param.kind == ParamKind::Duration)
}

pub(crate) fn is_color_start(params: &[Param], index: usize) -> bool {
    params
        .get(index)
        .is_some_and(|param| param.kind == ParamKind::Hue)
        && params
            .get(index + 1)
            .is_some_and(|param| param.kind == ParamKind::Saturation)
        && params
            .get(index + 2)
            .is_some_and(|param| param.kind == ParamKind::Value)
        && params
            .get(index + 3)
            .is_some_and(|param| param.kind == ParamKind::Ghost)
}

pub(crate) fn effective_num(args: &[Option<Expr>], params: &[Param], index: usize) -> Option<f64> {
    match args.get(index).and_then(Option::as_ref) {
        Some(Expr::Num { value }) => Some(*value),
        None => match params.get(index)?.default {
            DefaultValue::Num(value) => Some(value),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn effective_text(
    args: &[Option<Expr>],
    params: &[Param],
    index: usize,
) -> Option<String> {
    match args.get(index).and_then(Option::as_ref) {
        Some(Expr::Text { value }) => Some(value.clone()),
        None => match params.get(index)?.default {
            DefaultValue::Text(value) => Some(value.to_owned()),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn color_bit(params: &[Param], index: usize) -> u8 {
    let ordinal = params[..index]
        .iter()
        .enumerate()
        .filter(|(before, _)| is_color_start(params, *before))
        .count();
    if ordinal == 0 { COLOR_BIT } else { COLOR2_BIT }
}

pub(crate) fn menu_bit(params: &[Param], index: usize) -> u8 {
    let ordinal = params[..index]
        .iter()
        .filter(|param| matches!(param.kind, ParamKind::Choice(_) | ParamKind::Costume))
        .count();
    if ordinal == 0 { MENU_BIT } else { MENU2_BIT }
}

pub(crate) fn builtin_features(builtin: Builtin, args: &[Option<Expr>]) -> u8 {
    let params = builtin.params();
    let mut bits = 0;
    for index in 0..params.len() {
        if is_time_pair(params, index)
            && effective_num(args, params, index).is_some()
            && effective_num(args, params, index + 1).is_some()
        {
            bits |= TIME_BIT;
        }
        if is_color_start(params, index)
            && (index..=index + 3).all(|i| effective_num(args, params, i).is_some())
        {
            bits |= color_bit(params, index);
        }
        if matches!(
            params[index].kind,
            ParamKind::Choice(_) | ParamKind::Costume
        ) && effective_text(args, params, index).is_some()
        {
            bits |= menu_bit(params, index);
        }
    }
    bits
}

/// 足し算の誤差（5.15 + 2.2 が 7.3500000000000005 になるなど）を欄に出さない。
/// 元の値は別に控えてあるので、書き換えない限り値は変わらない。
pub fn format_time_range(start: f64, length: f64) -> String {
    let tidy = |value: f64| number_text((value * 1.0e9).round() / 1.0e9);
    format!("{} – {}", tidy(start), tidy(start + length))
}

pub fn parse_time_range(text: &str) -> Option<(f64, f64)> {
    for separator in [" – ", " - ", "–", ","] {
        if let Some((start, end)) = text.split_once(separator) {
            let start = start.trim().parse::<f64>().ok()?;
            let end = end.trim().parse::<f64>().ok()?;
            return Some((start, end - start));
        }
    }
    for (index, _) in text.match_indices('-') {
        if index == 0 || matches!(text.as_bytes().get(index - 1), Some(b'e' | b'E')) {
            continue;
        }
        if let (Some(start), Some(end)) = (
            text[..index].trim().parse::<f64>().ok(),
            text[index + 1..].trim().parse::<f64>().ok(),
        ) {
            return Some((start, end - start));
        }
    }
    None
}

fn channel(value: f64) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn hsva_to_hex(h: f64, s: f64, v: f64, ghost: f64) -> String {
    let hue = (h / 100.0).rem_euclid(1.0) * 6.0;
    let saturation = (s / 100.0).clamp(0.0, 1.0);
    let value = (v / 100.0).clamp(0.0, 1.0);
    let sector = hue.floor() as i32;
    let fraction = hue - hue.floor();
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let t = value * (1.0 - saturation * (1.0 - fraction));
    let (r, g, b) = match sector {
        0 => (value, t, p),
        1 => (q, value, p),
        2 => (p, value, t),
        3 => (p, q, value),
        4 => (t, p, value),
        _ => (value, p, q),
    };
    let alpha = channel(((100.0 - ghost) / 100.0).clamp(0.0, 1.0));
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        channel(r),
        channel(g),
        channel(b),
        alpha
    )
}

pub fn hex_to_hsva(text: &str) -> Option<(f64, f64, f64, f64)> {
    let hex = text.strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let part = |index| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok();
    let r = f64::from(part(0)?) / 255.0;
    let g = f64::from(part(2)?) / 255.0;
    let b = f64::from(part(4)?) / 255.0;
    let alpha = if hex.len() == 8 {
        f64::from(part(6)?) / 255.0
    } else {
        1.0
    };
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    } / 6.0;
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    Some((
        hue * 100.0,
        saturation * 100.0,
        max * 100.0,
        (1.0 - alpha) * 100.0,
    ))
}

pub(crate) fn escape_message(text: &str) -> String {
    text.replace('%', "%%")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProcPart {
    Label(String),
    Arg(char),
}

/// Scratch/TurboWarp の proccode を読む。`\%s` などは字面どおりのラベル。
pub(crate) fn parse_proccode(proccode: &str) -> Vec<ProcPart> {
    let mut parts = Vec::new();
    let mut label = String::new();
    let bytes = proccode.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 2 < bytes.len() && bytes[index + 1] == b'%' {
            let next = bytes[index + 2];
            if matches!(next, b's' | b'b' | b'n') {
                label.push('%');
                label.push(next as char);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'%'
            && index + 1 < bytes.len()
            && matches!(bytes[index + 1], b's' | b'b' | b'n')
        {
            if !label.trim().is_empty() {
                parts.push(ProcPart::Label(label.trim().to_owned()));
            }
            label.clear();
            parts.push(ProcPart::Arg(bytes[index + 1] as char));
            index += 2;
            continue;
        }
        let character = proccode[index..].chars().next().unwrap();
        label.push(character);
        index += character.len_utf8();
    }
    if !label.trim().is_empty() {
        parts.push(ProcPart::Label(label.trim().to_owned()));
    }
    parts
}

/// `template` がない関数の、これまでの「名前 引数…」に相当する proccode。
pub(crate) fn fallback_proccode(name: &str, params: &[String]) -> String {
    let mut parts = vec![name.trim().to_owned()];
    parts.extend(params.iter().map(|_| "%s".to_owned()));
    parts.join(" ")
}

pub(crate) fn function_proccode(function: &ez_core::Function) -> String {
    function
        .template
        .clone()
        .unwrap_or_else(|| fallback_proccode(&function.name, &function.params))
}

/// proccode の引数位置へ名前を入れ、Project 上の関数名を作る。
pub(crate) fn function_name_from_proccode(proccode: &str, params: &[String]) -> String {
    let mut out = String::new();
    let mut param = 0;
    let bytes = proccode.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 1 < bytes.len()
            && matches!(bytes[index + 1], b's' | b'b' | b'n')
        {
            if let Some(name) = params.get(param) {
                out.push_str(name);
            }
            param += 1;
            index += 2;
            continue;
        }
        if bytes[index] == b'\\' && index + 2 < bytes.len() && bytes[index + 1] == b'%' {
            index += 1;
            continue;
        }
        let character = proccode[index..].chars().next().unwrap();
        out.push(character);
        index += character.len_utf8();
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "block".to_owned()
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use super::{ProcPart, function_name_from_proccode, function_proccode, parse_proccode};
    use ez_core::{Function, FunctionRole};

    #[test]
    fn template_places_arguments_and_keeps_escaped_percent() {
        let code = r"Line ( %s , %s )";
        let parts = parse_proccode(code);
        assert_eq!(
            parts,
            vec![
                ProcPart::Label("Line (".to_owned()),
                ProcPart::Arg('s'),
                ProcPart::Label(",".to_owned()),
                ProcPart::Arg('s'),
                ProcPart::Label(")".to_owned()),
            ]
        );
        let params = vec!["x".to_owned(), "y".to_owned()];
        assert_eq!(function_name_from_proccode(code, &params), "Line ( x , y )");
        assert_eq!(
            parse_proccode(r"say \%s now"),
            vec![ProcPart::Label(r"say %s now".to_owned())]
        );
        let function = Function {
            name: "Line ( x , y )".to_owned(),
            params,
            template: Some(code.to_owned()),
            outputs: Vec::new(),
            locals: Vec::new(),
            body: Vec::new(),
            role: FunctionRole::User,
        };
        assert_eq!(function_proccode(&function), code);
    }
}
