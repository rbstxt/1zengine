//! イージングの計算は `ez-curve` に任せる。ここは命令の番号との対応だけ。

use ez_curve::{BatchOrder, Curve, CurveKind};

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

/// 結果と、`InOut` を乗算するときの前半・後半。
pub(crate) fn eval(kind: CurveKind, input: EaseIn) -> (f64, f64, f64) {
    let curve = curve_of(kind, &input);
    let beat = num(input.beat);
    if kind == CurveKind::InOut {
        let (inn, outn) = curve.in_out_parts(beat);
        (inn + outn, inn, outn)
    } else {
        let value = curve.value(beat);
        (value, value, 0.0)
    }
}

/// `Out` を 0 から 1 へ、強さ `power` で進めた値。衝撃波の半径に使う。
pub(crate) fn unit_out(t: f64, power: f64) -> f64 {
    Curve {
        kind: CurveKind::Out,
        start: 0.0,
        length: 1.0,
        from: 0.0,
        to: 1.0,
        offset: 0.0,
        power,
        speed: 1.0,
    }
    .value(t)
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
    ez_curve::batch_offset(order, n, count, offset, num(step), num(power))
}

fn curve_of(kind: CurveKind, input: &EaseIn) -> Curve {
    Curve {
        kind,
        start: num(input.start),
        length: num(input.length),
        from: num(input.from),
        to: num(input.to),
        offset: num(input.offset),
        power: num(input.power),
        speed: num(input.speed),
    }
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
    fn endpoints_follow_ez_curve() {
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
