//! イージング曲線の計算。UIにもGPUにも依存しない。
//!
//! 計算式の正は `docs/engine.md`。`value` はメモリを確保せず、wasm32 でも動く。

use std::ops::Range;

/// `sample` が返す点の数の上限。
pub const MAX_SAMPLE_POINTS: usize = 2048;
const MAX_SAMPLE_DEPTH: u32 = 24;
const MIN_POWER: f64 = 0.1;
const MAX_POWER: f64 = 20.0;

/// イージングの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurveKind {
    In,
    Out,
    InOut,
    CircIn,
    CircOut,
    Elastic,
}

impl CurveKind {
    /// `ez-core::builtin::EASING_KINDS` と同じ名前から作る。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "In" => Some(Self::In),
            "Out" => Some(Self::Out),
            "InOut" => Some(Self::InOut),
            "CircIn" => Some(Self::CircIn),
            "CircOut" => Some(Self::CircOut),
            "Elastic" => Some(Self::Elastic),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::In => "In",
            Self::Out => "Out",
            Self::InOut => "InOut",
            Self::CircIn => "CircIn",
            Self::CircOut => "CircOut",
            Self::Elastic => "Elastic",
        }
    }
}

/// 1 本のイージング。時刻の単位は拍。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub kind: CurveKind,
    pub start: f64,
    pub length: f64,
    pub from: f64,
    pub to: f64,
    pub offset: f64,
    pub power: f64,
    pub speed: f64,
}

impl Curve {
    /// `beat` における値。Scratch の割り算に合わせ、`length` が 0 でも panic しない。
    #[inline]
    pub fn value(&self, beat: f64) -> f64 {
        if self.kind == CurveKind::InOut {
            let (first, second) = self.in_out_parts(beat);
            return first + second;
        }

        if self.kind == CurveKind::Elastic {
            let t = self.time(beat);
            let k = scratch_pow(1.0 - t, self.power);
            let phase = ((beat - self.offset - self.start) * 360.0 * self.speed).max(0.0);
            return phase.to_radians().cos() * (self.from - self.to) * k + self.to;
        }

        let t = self.time(beat);
        let e = match self.kind {
            CurveKind::In => scratch_pow(t, self.power),
            CurveKind::Out => 1.0 - scratch_pow(1.0 - t, self.power),
            CurveKind::CircIn => 1.0 - (1.0 - scratch_pow(t, self.power)).sqrt(),
            CurveKind::CircOut => (1.0 - scratch_pow(1.0 - t, self.power)).sqrt(),
            CurveKind::InOut | CurveKind::Elastic => unreachable!(),
        };
        e * (self.to - self.from) + self.from
    }

    /// 1 拍あたりの変化量。範囲外では 0。特異点でも無限大や NaN を返さない。
    #[inline]
    pub fn velocity(&self, beat: f64) -> f64 {
        if self.length == 0.0 || !self.length.is_finite() {
            return 0.0;
        }
        let t = raw_time(beat, self.offset, self.start, self.length);
        if !(0.0..=1.0).contains(&t) {
            return 0.0;
        }

        let result = match self.kind {
            CurveKind::In => {
                (self.to - self.from) * self.power * t.powf(self.power - 1.0) / self.length
            }
            CurveKind::Out => {
                (self.to - self.from) * self.power * (1.0 - t).powf(self.power - 1.0) / self.length
            }
            CurveKind::CircIn => {
                let inside = 1.0 - t.powf(self.power);
                (self.to - self.from) * self.power * t.powf(self.power - 1.0)
                    / (2.0 * inside.sqrt() * self.length)
            }
            CurveKind::CircOut => {
                let inside = 1.0 - (1.0 - t).powf(self.power);
                (self.to - self.from) * self.power * (1.0 - t).powf(self.power - 1.0)
                    / (2.0 * inside.sqrt() * self.length)
            }
            CurveKind::InOut => {
                let half = (self.to - self.from) * 0.5;
                if t <= 0.5 {
                    half * self.power * (2.0 * t).powf(self.power - 1.0) * 2.0 / self.length
                } else {
                    half * self.power * (2.0 - 2.0 * t).powf(self.power - 1.0) * 2.0 / self.length
                }
            }
            CurveKind::Elastic => {
                let x = beat - self.offset - self.start;
                let u = 1.0 - t;
                let k = u.powf(self.power);
                let dk = -self.power * u.powf(self.power - 1.0) / self.length;
                let (sin, cos, dtheta) = if x * self.speed > 0.0 {
                    let theta = std::f64::consts::TAU * x * self.speed;
                    (theta.sin(), theta.cos(), std::f64::consts::TAU * self.speed)
                } else {
                    (0.0, 1.0, 0.0)
                };
                (self.from - self.to) * (cos * dk - sin * dtheta * k)
            }
        };
        finite_or_zero(result)
    }

    /// `InOut` を構成する前半と後半の値。VM が `Mul` で代入するときに使う。
    #[inline]
    pub fn in_out_parts(&self, beat: f64) -> (f64, f64) {
        let half_length = self.length * 0.5;
        let first_t = clamp_scratch((beat - self.offset - self.start) / half_length);
        let second_t =
            clamp_scratch((beat - self.offset - (self.start + half_length)) / half_length);
        let middle = (self.from + self.to) * 0.5;
        let width = middle - self.from;
        let first = scratch_pow(first_t, self.power) * width + self.from;
        let second = (1.0 - scratch_pow(1.0 - second_t, self.power)) * width;
        (first, second)
    }

    /// グラフ用に `[拍, 値]` の折れ線を作る。曲がりの強い所ほど細かくする。
    pub fn sample(&self, range: Range<f64>, out: &mut Vec<[f64; 2]>, tolerance: f64) {
        out.clear();
        let start = range.start;
        let end = range.end;
        if !start.is_finite() || !end.is_finite() || end <= start {
            return;
        }
        let tolerance = if tolerance.is_finite() && tolerance >= 0.0 {
            tolerance
        } else {
            0.001
        };

        // 曲線の外は平らなので、継ぎ目で必ず区切る。広い範囲を見ても短い曲線を見落とさない。
        let curve_start = self.start + self.offset;
        let curve_end = curve_start + self.length;
        let mut cuts = [
            start,
            curve_start,
            (curve_start + curve_end) * 0.5,
            curve_end,
            end,
        ];
        for cut in &mut cuts {
            *cut = if cut.is_finite() {
                cut.clamp(start, end)
            } else {
                start
            };
        }
        cuts.sort_by(f64::total_cmp);

        out.push([start, self.value(start)]);
        for cut in cuts.windows(2) {
            self.sample_span(cut[0], cut[1], out, tolerance);
        }
    }

    fn sample_span(&self, start: f64, end: f64, out: &mut Vec<[f64; 2]>, tolerance: f64) {
        let span = end - start;
        if span <= 0.0 {
            return;
        }
        let inside = (start + end) * 0.5 - self.start - self.offset;
        let waves = if self.kind == CurveKind::Elastic && inside > 0.0 && inside < self.length {
            (self.speed.abs() * span * 12.0).ceil() as usize
        } else {
            1
        };
        // 4 つの区間で点の上限を分け合う
        let budget = (MAX_SAMPLE_POINTS - 1) / 4;
        let segments = waves.clamp(1, budget / 2);
        let max_depth = (budget / segments).ilog2().min(MAX_SAMPLE_DEPTH);
        let mut a = start;
        let mut fa = self.value(a);
        for index in 1..=segments {
            let b = if index == segments {
                end
            } else {
                start + span * index as f64 / segments as f64
            };
            let fb = self.value(b);
            sample_segment(self, a, fa, b, fb, 0, max_depth, tolerance, out);
            a = b;
            fa = fb;
        }
    }

    /// 点 `(beat, value)` を通る power を探す。見つからなければ `None`。
    pub fn fit_power(&self, beat: f64, value: f64) -> Option<f64> {
        let delta = self.to - self.from;
        if self.length == 0.0 || delta == 0.0 {
            return None;
        }
        let t = raw_time(beat, self.offset, self.start, self.length);
        if !(0.0..1.0).contains(&t) {
            return None;
        }
        let e = (value - self.from) / delta;
        let power = match self.kind {
            CurveKind::In => power_from_ratio(e, t),
            CurveKind::Out => power_from_ratio(1.0 - e, 1.0 - t),
            CurveKind::CircIn => {
                let powered = 1.0 - (1.0 - e) * (1.0 - e);
                power_from_ratio(powered, t)
            }
            CurveKind::CircOut => power_from_ratio(1.0 - e * e, 1.0 - t),
            CurveKind::InOut => {
                if t == 0.5 {
                    None
                } else if t < 0.5 {
                    power_from_ratio(2.0 * e, 2.0 * t)
                } else {
                    power_from_ratio(2.0 * (1.0 - e), 2.0 - 2.0 * t)
                }
            }
            CurveKind::Elastic => {
                let envelope = ((value - self.to) / (self.from - self.to)).abs();
                power_from_ratio(envelope, 1.0 - t)
            }
        }?;
        Some(power.clamp(MIN_POWER, MAX_POWER))
    }

    #[inline]
    fn time(&self, beat: f64) -> f64 {
        clamp_scratch(raw_time(beat, self.offset, self.start, self.length))
    }
}

/// `BatchEasing` の要素の並ぶ向き。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BatchOrder {
    Forward,
    Backward,
    CurveIn,
    CurveOut,
}

impl BatchOrder {
    /// `ez-core::builtin::BATCH_ORDERS` と同じ名前から作る。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "forward" => Some(Self::Forward),
            "backward" => Some(Self::Backward),
            "curve_in" => Some(Self::CurveIn),
            "curve_out" => Some(Self::CurveOut),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Backward => "backward",
            Self::CurveIn => "curve_in",
            Self::CurveOut => "curve_out",
        }
    }
}

/// `n` 番目の要素に使う offset。`count` が 1 以下なら常に `offset`。
#[inline]
pub fn batch_offset(
    order: BatchOrder,
    n: usize,
    count: usize,
    offset: f64,
    offset_step: f64,
    offset_power: f64,
) -> f64 {
    if count <= 1 {
        return offset;
    }
    let n = n as f64;
    let last = (count - 1) as f64;
    match order {
        BatchOrder::Forward => offset + n * offset_step,
        BatchOrder::Backward => offset + (last - n) * offset_step,
        BatchOrder::CurveIn => {
            offset + scratch_pow(n / last, offset_power) * (offset_step - offset)
        }
        BatchOrder::CurveOut => {
            offset + (1.0 - scratch_pow(1.0 - n / last, offset_power)) * (offset_step - offset)
        }
    }
}

#[inline]
fn raw_time(beat: f64, offset: f64, start: f64, length: f64) -> f64 {
    (beat - offset - start) / length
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
            0.0
        } else if exponent < 0.0 {
            f64::INFINITY
        } else {
            f64::NAN
        }
    } else {
        (base.ln() * exponent).exp()
    }
}

#[inline]
fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

fn power_from_ratio(powered: f64, base: f64) -> Option<f64> {
    if powered < 0.0 || base <= 0.0 || base == 1.0 {
        return None;
    }
    let power = powered.ln() / base.ln();
    if power.is_nan() { None } else { Some(power) }
}

#[allow(clippy::too_many_arguments)]
fn sample_segment(
    curve: &Curve,
    a: f64,
    fa: f64,
    b: f64,
    fb: f64,
    depth: u32,
    max_depth: u32,
    tolerance: f64,
    out: &mut Vec<[f64; 2]>,
) {
    if out.len() >= MAX_SAMPLE_POINTS {
        return;
    }
    if depth >= max_depth {
        out.push([b, fb]);
        return;
    }
    let middle = a + (b - a) * 0.5;
    let fm = curve.value(middle);
    let q1 = a + (b - a) / 3.0;
    let q2 = a + (b - a) * 2.0 / 3.0;
    let f1 = curve.value(q1);
    let f2 = curve.value(q2);
    let error1 = (f1 - (fa + (fb - fa) / 3.0)).abs();
    let error2 = (fm - (fa + (fb - fa) * 0.5)).abs();
    let error3 = (f2 - (fa + (fb - fa) * 2.0 / 3.0)).abs();
    let error = if error1.is_finite() && error2.is_finite() && error3.is_finite() {
        error1.max(error2).max(error3)
    } else {
        f64::INFINITY
    };

    if error <= tolerance {
        out.push([b, fb]);
        return;
    }
    sample_segment(
        curve,
        a,
        fa,
        middle,
        fm,
        depth + 1,
        max_depth,
        tolerance,
        out,
    );
    sample_segment(
        curve,
        middle,
        fm,
        b,
        fb,
        depth + 1,
        max_depth,
        tolerance,
        out,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(kind: CurveKind, power: f64) -> Curve {
        Curve {
            kind,
            start: 1.0,
            length: 2.0,
            from: 0.0,
            to: 1.0,
            offset: 0.0,
            power,
            speed: 0.0,
        }
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    }

    #[test]
    fn kind_names_match_builtin_table() {
        for name in ["In", "Out", "InOut", "CircIn", "CircOut", "Elastic"] {
            let kind = CurveKind::from_name(name).unwrap();
            assert_eq!(kind.name(), name);
        }
        assert!(CurveKind::from_name("in").is_none());
    }

    #[test]
    fn known_values() {
        close(curve(CurveKind::In, 2.0).value(2.0), 0.25);
        close(curve(CurveKind::Out, 2.0).value(2.0), 0.75);
        close(
            curve(CurveKind::CircIn, 2.0).value(2.0),
            1.0 - 0.75_f64.sqrt(),
        );
        close(curve(CurveKind::CircOut, 2.0).value(2.0), 0.75_f64.sqrt());
        close(curve(CurveKind::InOut, 2.0).value(1.5), 0.125);
        close(curve(CurveKind::InOut, 2.0).value(2.5), 0.875);

        let mut elastic = curve(CurveKind::Elastic, 1.0);
        elastic.speed = 0.0;
        close(elastic.value(2.0), 0.5);
    }

    #[test]
    fn ends_and_outside() {
        for kind in [
            CurveKind::In,
            CurveKind::Out,
            CurveKind::InOut,
            CurveKind::CircIn,
            CurveKind::CircOut,
            CurveKind::Elastic,
        ] {
            let c = curve(kind, 2.0);
            close(c.value(0.0), 0.0);
            close(c.value(4.0), 1.0);
        }
    }

    #[test]
    fn zero_length_follows_scratch_division() {
        let mut c = curve(CurveKind::In, 2.0);
        c.length = 0.0;
        close(c.value(0.5), 0.0);
        close(c.value(1.5), 1.0);
        close(c.value(1.0), 1.0);
        assert_eq!(c.velocity(1.0), 0.0);
    }

    #[test]
    fn negative_power_and_zero_speed_are_safe() {
        let c = curve(CurveKind::In, -0.5);
        assert!(c.value(2.0).is_finite());
        assert_eq!(c.velocity(0.0), 0.0);

        let mut elastic = curve(CurveKind::Elastic, 2.0);
        elastic.speed = 0.0;
        assert!(elastic.value(2.0).is_finite());
        assert!(elastic.velocity(2.0).is_finite());
    }

    #[test]
    fn velocity_matches_numeric_derivative() {
        for kind in [
            CurveKind::In,
            CurveKind::Out,
            CurveKind::InOut,
            CurveKind::CircIn,
            CurveKind::CircOut,
        ] {
            let c = curve(kind, 2.5);
            let beat = 2.17;
            let h = 1e-6;
            let numeric = (c.value(beat + h) - c.value(beat - h)) / (2.0 * h);
            let exact = c.velocity(beat);
            assert!(
                (exact - numeric).abs() < 2e-5,
                "{kind:?}: {exact} != {numeric}"
            );
        }

        let mut elastic = curve(CurveKind::Elastic, 2.0);
        elastic.speed = 2.0;
        let beat = 2.17;
        let h = 1e-6;
        let numeric = (elastic.value(beat + h) - elastic.value(beat - h)) / (2.0 * h);
        assert!((elastic.velocity(beat) - numeric).abs() < 2e-4);
    }

    #[test]
    fn fit_power_round_trip() {
        for (kind, beat) in [
            (CurveKind::In, 2.2),
            (CurveKind::Out, 2.2),
            (CurveKind::InOut, 1.7),
            (CurveKind::InOut, 2.4),
            (CurveKind::CircIn, 2.2),
            (CurveKind::CircOut, 2.2),
        ] {
            let c = curve(kind, 2.5);
            let fitted = c.fit_power(beat, c.value(beat)).unwrap();
            assert!((fitted - 2.5).abs() < 1e-9, "{kind:?}: {fitted}");
        }

        let mut elastic = curve(CurveKind::Elastic, 2.5);
        elastic.length = 1.0;
        elastic.speed = 1.0;
        let beat = 1.5;
        let fitted = elastic.fit_power(beat, elastic.value(beat)).unwrap();
        assert!((fitted - 2.5).abs() < 1e-9);
    }

    #[test]
    fn fit_power_rejects_points_outside_range() {
        let c = curve(CurveKind::In, 2.0);
        assert!(c.fit_power(0.0, 0.0).is_none());
        assert!(c.fit_power(4.0, 1.0).is_none());
        assert!(c.fit_power(1.0, 0.0).is_none());
        assert!(c.fit_power(3.0, 1.0).is_none());

        let mut flat = c;
        flat.to = flat.from;
        assert!(flat.fit_power(2.0, 0.0).is_none());
    }

    #[test]
    fn in_out_connects_at_center() {
        let c = curve(CurveKind::InOut, 3.0);
        close(c.value(2.0), 0.5);
        let before = c.value(2.0 - 1e-7);
        let after = c.value(2.0 + 1e-7);
        assert!((before - after).abs() < 1e-5, "{before} != {after}");
        let (first, second) = c.in_out_parts(2.0);
        close(first + second, 0.5);
    }

    #[test]
    fn batch_order_offsets() {
        assert_eq!(BatchOrder::from_name("forward"), Some(BatchOrder::Forward));
        assert_eq!(batch_offset(BatchOrder::Forward, 2, 5, 1.0, 0.25, 1.0), 1.5);
        assert_eq!(
            batch_offset(BatchOrder::Backward, 2, 5, 1.0, 0.25, 1.0),
            1.5
        );
        close(
            batch_offset(BatchOrder::CurveIn, 2, 5, 1.0, 3.0, 2.0),
            1.0 + (2.0 / 4.0_f64).powi(2) * 2.0,
        );
        close(batch_offset(BatchOrder::CurveIn, 0, 1, 1.0, 3.0, 2.0), 1.0);
        close(batch_offset(BatchOrder::CurveOut, 0, 1, 1.0, 3.0, 0.0), 1.0);
    }

    #[test]
    fn sample_finds_a_short_curve_in_a_long_range() {
        let mut points = Vec::new();
        curve(CurveKind::InOut, 3.0).sample(0.0..1000.0, &mut points, 0.001);
        assert!(points.iter().any(|p| (p[1] - 0.5).abs() < 0.01));
        assert!(points.len() > 10);
    }

    #[test]
    fn sample_is_bounded_and_covers_range() {
        let mut c = curve(CurveKind::Elastic, 2.0);
        c.speed = 3.0;
        let mut points = Vec::new();
        c.sample(0.0..4.0, &mut points, 0.001);
        assert!(points.len() <= MAX_SAMPLE_POINTS);
        assert_eq!(points.first().unwrap()[0], 0.0);
        assert_eq!(points.last().unwrap()[0], 4.0);
        assert!(points.len() > 20);
        assert!(points.windows(2).all(|pair| pair[0][0] < pair[1][0]));
    }
}
