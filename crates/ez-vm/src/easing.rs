//! イージングの計算。式の正は `docs/engine.md`、種類名は `ez-curve` に合わせる。

use ez_curve::{BatchOrder, CurveKind};

use crate::value::num;

pub(crate) const DYN: u8 = 255;

pub(crate) fn shock_code(name: &str) -> Option<u8> {
    ez_core::builtin::SHOCKWAVE_KINDS
        .iter()
        .position(|item| *item == name)
        .map(|index| index as u8)
}

pub(crate) fn kind_code(name: &str) -> Option<u8> {
    kind_to_u8(CurveKind::from_name(name)?)
}

pub(crate) fn kind_from_u8(value: u8) -> Option<CurveKind> {
    Some(match value {
        0 => CurveKind::In,
        1 => CurveKind::Out,
        2 => CurveKind::InOut,
        3 => CurveKind::CircIn,
        4 => CurveKind::CircOut,
        5 => CurveKind::Elastic,
        _ => return None,
    })
}

fn kind_to_u8(kind: CurveKind) -> Option<u8> {
    Some(match kind {
        CurveKind::In => 0,
        CurveKind::Out => 1,
        CurveKind::InOut => 2,
        CurveKind::CircIn => 3,
        CurveKind::CircOut => 4,
        CurveKind::Elastic => 5,
    })
}

pub(crate) fn order_code(name: &str) -> Option<u8> {
    Some(match BatchOrder::from_name(name)? {
        BatchOrder::Forward => 0,
        BatchOrder::Backward => 1,
        BatchOrder::CurveIn => 2,
        BatchOrder::CurveOut => 3,
    })
}

pub(crate) fn order_from_u8(value: u8) -> Option<BatchOrder> {
    Some(match value {
        0 => BatchOrder::Forward,
        1 => BatchOrder::Backward,
        2 => BatchOrder::CurveIn,
        3 => BatchOrder::CurveOut,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(crate) struct EaseIn {
    pub beat: f64,
    pub start: f64,
    pub length: f64,
    pub from: f64,
    pub to: f64,
    pub offset: f64,
    pub power: f64,
    pub speed: f64,
}

/// 時間だけで決まる冪乗や三角関数。端点の計算には入れない。
#[derive(Clone, Copy)]
pub(crate) enum EaseShape {
    Simple(f64),
    InOut { first: f64, second: f64 },
    Elastic { k: f64, cos: f64 },
}

pub(crate) fn shape(kind: CurveKind, input: EaseIn) -> EaseShape {
    let beat = num(input.beat);
    let start = num(input.start);
    let length = num(input.length);
    let offset = num(input.offset);
    let power = num(input.power);
    let speed = num(input.speed);

    if kind == CurveKind::InOut {
        let half_length = length * 0.5;
        let first_t = clamp_scratch((beat - offset - start) / half_length);
        let second_t = clamp_scratch((beat - offset - (start + half_length)) / half_length);
        return EaseShape::InOut {
            first: scratch_pow(first_t, power),
            second: scratch_pow(1.0 - second_t, power),
        };
    }

    let t = clamp_scratch((beat - offset - start) / length);
    if kind == CurveKind::Elastic {
        let k = scratch_pow(1.0 - t, power);
        let phase = ((beat - offset - start) * 360.0 * speed).max(0.0);
        return EaseShape::Elastic {
            k,
            cos: phase.to_radians().cos(),
        };
    }

    let value = match kind {
        CurveKind::In => scratch_pow(t, power),
        CurveKind::Out => 1.0 - scratch_pow(1.0 - t, power),
        CurveKind::CircIn => 1.0 - (1.0 - scratch_pow(t, power)).sqrt(),
        CurveKind::CircOut => (1.0 - scratch_pow(1.0 - t, power)).sqrt(),
        CurveKind::InOut | CurveKind::Elastic => unreachable!(),
    };
    EaseShape::Simple(value)
}

/// 端点で確定するときだけ、その値を返す。
pub(crate) fn end_value(kind: CurveKind, input: EaseIn) -> Option<(f64, f64, f64)> {
    let beat = num(input.beat);
    let start = num(input.start);
    let length = num(input.length);
    let from = num(input.from);
    let to = num(input.to);
    let offset = num(input.offset);
    let power = num(input.power);
    let fast_end = power.is_finite() && power > 0.0;

    if kind == CurveKind::InOut {
        let half_length = length * 0.5;
        let first_t = clamp_scratch((beat - offset - start) / half_length);
        let second_t = clamp_scratch((beat - offset - (start + half_length)) / half_length);
        let middle = (from + to) * 0.5;
        let width = middle - from;
        let end_is_exact = fast_end && middle.is_finite() && width.is_finite();
        if end_is_exact && first_t == 0.0 && second_t == 0.0 {
            return Some((from, from, 0.0));
        }
        if end_is_exact && first_t == 1.0 && second_t == 1.0 {
            return Some((middle + width, middle, width));
        }
        return None;
    }

    let t = clamp_scratch((beat - offset - start) / length);
    if fast_end && kind != CurveKind::Elastic && (t == 0.0 || t == 1.0) {
        let value = t * (to - from) + from;
        return Some((value, value, 0.0));
    }
    None
}

/// 結果と、`InOut` を乗算するときの前半・後半。
#[cfg(test)]
pub(crate) fn eval(kind: CurveKind, input: EaseIn) -> (f64, f64, f64) {
    if let Some(value) = end_value(kind, input) {
        return value;
    }
    let shape = shape(kind, input);
    eval_with_shape(kind, input, shape)
}

/// 端点ではない入力へ、済んでいる時間側の計算を当てる。
pub(crate) fn eval_with_shape(kind: CurveKind, input: EaseIn, shape: EaseShape) -> (f64, f64, f64) {
    let from = num(input.from);
    let to = num(input.to);

    if kind == CurveKind::InOut {
        let middle = (from + to) * 0.5;
        let width = middle - from;
        let EaseShape::InOut { first, second } = shape else {
            unreachable!();
        };
        let first = first * width + from;
        let second = (1.0 - second) * width;
        return (first + second, first, second);
    }
    if kind == CurveKind::Elastic {
        let EaseShape::Elastic { k, cos } = shape else {
            unreachable!();
        };
        let value = cos * (from - to) * k + to;
        return (value, value, 0.0);
    }

    let EaseShape::Simple(e) = shape else {
        unreachable!();
    };
    let value = e * (to - from) + from;
    (value, value, 0.0)
}

/// `Out` を 0 から 1 へ、強さ `power` で進めた値。衝撃波の半径に使う。
pub(crate) fn unit_out(t: f64, power: f64) -> f64 {
    let t = clamp_scratch(t);
    1.0 - scratch_pow(1.0 - t, power)
}

pub(crate) fn element_offset(
    order: BatchOrder,
    n: f64,
    count: f64,
    offset: f64,
    step: f64,
    power: f64,
) -> f64 {
    let (Some(n), Some(count)) = (finite_usize(n), finite_usize(count)) else {
        return num(offset);
    };
    let offset = num(offset);
    if n >= count {
        return offset;
    }
    let step = num(step);
    let power = num(power);
    if count <= 1 {
        return offset;
    }
    let n = n as f64;
    let last = (count - 1) as f64;
    match order {
        BatchOrder::Forward => offset + n * step,
        BatchOrder::Backward => offset + (last - n) * step,
        BatchOrder::CurveIn => offset + scratch_pow(n / last, power) * (step - offset),
        BatchOrder::CurveOut => {
            offset + (1.0 - scratch_pow(1.0 - n / last, power)) * (step - offset)
        }
    }
}

#[inline]
fn clamp_scratch(value: f64) -> f64 {
    // NaN（長さ 0 で、ちょうど開始の拍）は Scratch の比較に合わせて 1 にする
    if value < 0.0 {
        0.0
    } else if value <= 1.0 {
        value
    } else {
        1.0
    }
}

#[inline]
fn scratch_pow(base: f64, exponent: f64) -> f64 {
    if base == 0.0 {
        if exponent >= 0.0 {
            return 0.0;
        }
        return if exponent < 0.0 {
            f64::INFINITY
        } else {
            f64::NAN
        };
    }
    if exponent.fract() == 0.0 && exponent.abs() <= 16.0 {
        return pow_int(base, exponent as i32);
    }
    if exponent == 0.5 {
        return base.sqrt();
    }
    (base.ln() * exponent).exp()
}

fn pow_int(base: f64, exponent: i32) -> f64 {
    if exponent == 0 {
        return 1.0;
    }
    let mut rest = exponent.unsigned_abs();
    let mut factor = base;
    let mut result = 1.0;
    while rest != 0 {
        if rest & 1 != 0 {
            result *= factor;
        }
        rest >>= 1;
        if rest != 0 {
            factor *= factor;
        }
    }
    if exponent < 0 { 1.0 / result } else { result }
}

fn finite_usize(value: f64) -> Option<usize> {
    if value.is_finite() && value >= 0.0 && value < usize::MAX as f64 {
        Some(value as usize)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: CurveKind, beat: f64, length: f64) -> f64 {
        eval(
            kind,
            EaseIn {
                beat,
                start: 0.0,
                length,
                from: 0.0,
                to: 10.0,
                offset: 0.0,
                power: 1.0,
                speed: 1.0,
            },
        )
        .0
    }

    #[test]
    fn endpoints_follow_engine_spec() {
        assert_eq!(at(CurveKind::In, 0.0, 1.0), 0.0);
        assert_eq!(at(CurveKind::In, 1.0, 1.0), 10.0);
        assert_eq!(at(CurveKind::In, 0.5, 1.0), 5.0);
        assert_eq!(at(CurveKind::InOut, 0.0, 2.0), 0.0);
        assert_eq!(at(CurveKind::InOut, 1.0, 2.0), 5.0);
        assert_eq!(at(CurveKind::InOut, 2.0, 2.0), 10.0);
        assert_eq!(at(CurveKind::Elastic, 0.0, 1.0), 0.0);
        assert_eq!(at(CurveKind::Elastic, 1.0, 1.0), 10.0);
        // 長さ 0 の開始拍は、NaN を Scratch の比較で 1 に丸めた結果になる。
        assert_eq!(at(CurveKind::In, 0.0, 0.0), 10.0);
        assert_eq!(at(CurveKind::In, 1.0, 0.0), 10.0);
        assert_eq!(at(CurveKind::In, -1.0, 0.0), 0.0);
    }
}
