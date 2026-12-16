//! イージング曲線の計算だけを行うライブラリ。
//!
//! 計算式は `docs/engine.md` の Easing と Batch Easing が正。
//! VM と曲線の編集画面の両方が使う。依存を持たず、wasm32 でもそのまま動く。

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::cmp::Ordering;
use std::ops::Range;

/// `sample` が 1 回の呼び出しで `out` に追加する点の上限。
pub const MAX_SAMPLE_POINTS: usize = 4096;

/// `sample` の再帰の深さの上限。普通は点の上限のほうが先に効く。
const MAX_DEPTH: u32 = 16;

/// `Easing` ブロックの種類。名前は `ez-core` の `EASING_KINDS` と同じ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurveKind {
    /// `t^power`。はじめが緩やかで、あとが速い。
    In,
    /// `1 - (1 - t)^power`。はじめが速く、あとが緩やか。
    Out,
    /// 前半が `In`、後半が `Out` の 2 段。
    InOut,
    /// `1 - sqrt(1 - t^power)`。
    CircIn,
    /// `sqrt(1 - (1 - t)^power)`。
    CircOut,
    /// `Out` の包絡線に cos の揺れを掛けたもの。
    Elastic,
}

impl CurveKind {
    /// `EASING_KINDS` の名前から作る。知らない名前は `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "In" => Self::In,
            "Out" => Self::Out,
            "InOut" => Self::InOut,
            "CircIn" => Self::CircIn,
            "CircOut" => Self::CircOut,
            "Elastic" => Self::Elastic,
            _ => return None,
        })
    }

    /// `EASING_KINDS` の名前。
    pub fn name(self) -> &'static str {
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

/// `Easing` ブロック 1 個分の曲線。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// 曲線の種類。
    pub kind: CurveKind,
    /// 開始の拍。
    pub start: f64,
    /// 長さ（拍）。
    pub length: f64,
    /// 始めの値。
    pub from: f64,
    /// 終わりの値。
    pub to: f64,
    /// 開始をずらす拍。
    pub offset: f64,
    /// 強さ。
    pub power: f64,
    /// `Elastic` の揺れの速さ。
    pub speed: f64,
}

impl Default for Curve {
    /// 標準ブロックの既定値。`kind` は `InOut`。
    fn default() -> Self {
        Self {
            kind: CurveKind::InOut,
            start: 0.0,
            length: 1.0,
            from: 0.0,
            to: 1.0,
            offset: 0.0,
            power: 3.0,
            speed: 1.0,
        }
    }
}

/// `docs/engine.md` の `pow(a, b) = exp(ln(a) * b)`。
/// `a = 0` のとき `b > 0` なら 0、`b = 0` なら NaN（下流の `toNumber` で 0）になる。
#[inline]
fn pow(a: f64, b: f64) -> f64 {
    (a.ln() * b).exp()
}

/// 微分で使う `pow`。`0^0` は極限として 1 とみなす（`pow` では NaN になる）。
#[inline]
fn pow_d(a: f64, b: f64) -> f64 {
    if is_zero(a) && is_zero(b) {
        1.0
    } else {
        pow(a, b)
    }
}

#[allow(clippy::float_cmp)]
#[inline]
fn is_zero(x: f64) -> bool {
    x == 0.0
}

/// `t` での 0〜1 の進み具合。`InOut` と `Elastic` は形が違うのでここには来ない。
#[inline]
fn ease(kind: CurveKind, t: f64, power: f64) -> f64 {
    match kind {
        CurveKind::In => pow(t, power),
        CurveKind::Out => 1.0 - pow(1.0 - t, power),
        CurveKind::CircIn => 1.0 - (1.0 - pow(t, power)).sqrt(),
        CurveKind::CircOut => (1.0 - pow(1.0 - t, power)).sqrt(),
        CurveKind::InOut | CurveKind::Elastic => unreachable!("別の式で計算する"),
    }
}

/// `ease` の `t` 微分。
#[inline]
fn ease_deriv(kind: CurveKind, t: f64, power: f64) -> f64 {
    match kind {
        CurveKind::In => power * pow_d(t, power - 1.0),
        CurveKind::Out => power * pow_d(1.0 - t, power - 1.0),
        CurveKind::CircIn => power * pow_d(t, power - 1.0) / (2.0 * (1.0 - pow(t, power)).sqrt()),
        CurveKind::CircOut => {
            power * pow_d(1.0 - t, power - 1.0) / (2.0 * (1.0 - pow(1.0 - t, power)).sqrt())
        }
        CurveKind::InOut | CurveKind::Elastic => unreachable!("別の式で計算する"),
    }
}

/// `p` を 0.1〜20 に収めて `f(p) = target` を解く。単調なので二分法で足りる。
/// 解が見つからないときは近い端、`f` が定数なら `fallback` を返す。
fn fit_bisect(f: impl Fn(f64) -> f64, target: f64, fallback: f64) -> f64 {
    let mut lo = 0.1_f64;
    let mut hi = 20.0_f64;
    let vlo = f(lo);
    let vhi = f(hi);
    if is_zero(vlo - vhi) {
        return fallback;
    }
    let (vmin, vmax) = if vlo < vhi { (vlo, vhi) } else { (vhi, vlo) };
    if target < vmin || target > vmax {
        return if (target - vlo).abs() <= (target - vhi).abs() {
            lo
        } else {
            hi
        };
    }
    for _ in 0..80 {
        if hi - lo < 1e-12 {
            break;
        }
        let mid = (lo + hi) * 0.5;
        let vm = f(mid);
        if vm.is_nan() {
            hi = mid;
            continue;
        }
        // `f` が増加でも減少でも、`vlo` と同じ側なら `lo` を進める
        if (vm - target) * (vlo - target) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    ((lo + hi) * 0.5).clamp(0.1, 20.0)
}

/// `BatchEasing` の順番。名前は `ez-core` の `BATCH_ORDERS` と同じ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BatchOrder {
    /// 前から順に `offset_step` ずつ。
    Forward,
    /// 後ろから順に `offset_step` ずつ。
    Backward,
    /// `offset_power` で間隔を変えつつ前から。
    CurveIn,
    /// `offset_power` で間隔を変えつつ後ろから。
    CurveOut,
}

impl BatchOrder {
    /// `BATCH_ORDERS` の名前から作る。知らない名前は `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "forward" => Self::Forward,
            "backward" => Self::Backward,
            "curve_in" => Self::CurveIn,
            "curve_out" => Self::CurveOut,
            _ => return None,
        })
    }

    /// `BATCH_ORDERS` の名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Backward => "backward",
            Self::CurveIn => "curve_in",
            Self::CurveOut => "curve_out",
        }
    }
}

impl Curve {
    /// `t = clamp((beat - offset - start) / length, 0, 1)`。
    /// `length = 0` は Scratch の割り算どおり ±∞ か NaN になり、`clamp` をそのまま通る。
    #[inline]
    fn t(&self, beat: f64) -> f64 {
        ((beat - self.offset - self.start) / self.length).clamp(0.0, 1.0)
    }

    /// `beat` での値。`docs/engine.md` の Easing どおり。
    ///
    /// 退化した引数（`length = 0` の境界や `power = 0` の端など）では NaN や無限大を
    /// 返しうる。呼び出し側で `toNumber` 相当の処理をする。
    #[inline]
    pub fn value(&self, beat: f64) -> f64 {
        match self.kind {
            CurveKind::InOut => {
                let (first, second) = self.in_out_parts(beat);
                first + second
            }
            CurveKind::Elastic => {
                let t = self.t(beat);
                // k は Out を 1 から 0 へ = pow(1 - t, power)
                let k = pow(1.0 - t, self.power);
                // p は度。Scratch の cos は度を取る。
                let p = ((beat - self.offset - self.start) * 360.0 * self.speed).max(0.0);
                p.to_radians().cos() * (self.from - self.to) * k + self.to
            }
            kind => {
                let e = ease(kind, self.t(beat), self.power);
                e * (self.to - self.from) + self.from
            }
        }
    }

    /// `beat` での 1 拍あたりの変化量（`value` の `beat` 微分を解析的に求めたもの）。
    ///
    /// 変化がない範囲では 0。無限大や NaN は 0 に丸める。
    /// 端で傾きが無限大になる種類（`CircIn` の終わりなど）でも 0 を返す。
    #[inline]
    pub fn velocity(&self, beat: f64) -> f64 {
        let v = match self.kind {
            CurveKind::InOut => self.in_out_velocity(beat),
            CurveKind::Elastic => self.elastic_velocity(beat),
            kind => {
                let u = (beat - self.offset - self.start) / self.length;
                if !(0.0..=1.0).contains(&u) {
                    return 0.0;
                }
                ease_deriv(kind, u, self.power) * (self.to - self.from) / self.length
            }
        };
        if v.is_finite() { v } else { 0.0 }
    }

    /// `InOut` の前半と後半の値。その和が [`Curve::value`] になる。
    ///
    /// `Mul` で代入するときは、変数に前半を掛けて後半を足す。
    /// `InOut` 以外では `(value, 0)` を返す。
    pub fn in_out_parts(&self, beat: f64) -> (f64, f64) {
        if self.kind != CurveKind::InOut {
            return (self.value(beat), 0.0);
        }
        let mid = (self.from + self.to) * 0.5;
        let half = self.length * 0.5;
        // 前半: In(start, length / 2, from, mid)
        let t1 = ((beat - self.offset - self.start) / half).clamp(0.0, 1.0);
        let first = pow(t1, self.power) * (mid - self.from) + self.from;
        // 後半: Out(start + length / 2, length / 2, 0, mid - from)
        let t2 = ((beat - self.offset - self.start - half) / half).clamp(0.0, 1.0);
        let second = (1.0 - pow(1.0 - t2, self.power)) * (mid - self.from);
        (first, second)
    }

    /// `InOut` の速度。中央の拍は前半に含める（両側の傾きは等しい）。
    fn in_out_velocity(&self, beat: f64) -> f64 {
        let u = (beat - self.offset - self.start) / self.length;
        if !(0.0..=1.0).contains(&u) {
            return 0.0;
        }
        let mid = (self.from + self.to) * 0.5;
        let d = mid - self.from;
        let half = self.length * 0.5;
        // t1 = 2u、t2 = 2u - 1。dt/dbeat = 1 / half
        if u <= 0.5 {
            let t1 = (2.0 * u).clamp(0.0, 1.0);
            self.power * pow_d(t1, self.power - 1.0) * d / half
        } else {
            let t2 = (2.0 * u - 1.0).clamp(0.0, 1.0);
            self.power * pow_d(1.0 - t2, self.power - 1.0) * d / half
        }
    }

    /// `Elastic` の速度。`result = cos(θ) * (from - to) * k + to` を微分する。
    /// `θ` は度で `max(0, (beat - offset - start) * 360 * speed)` をラジアンにしたもの。
    fn elastic_velocity(&self, beat: f64) -> f64 {
        let u = (beat - self.offset - self.start) / self.length;
        if !(0.0..=1.0).contains(&u) {
            return 0.0;
        }
        let t = u.clamp(0.0, 1.0);
        let raw = (beat - self.offset - self.start) * 360.0 * self.speed;
        let theta = raw.max(0.0).to_radians();
        // max(0, ·) の折れ目をまたぐと位相は進まない
        let theta_d = if raw > 0.0 {
            (360.0 * self.speed).to_radians()
        } else {
            0.0
        };
        let k = pow(1.0 - t, self.power);
        let dk = -self.power * pow_d(1.0 - t, self.power - 1.0) / self.length;
        (self.from - self.to) * (-theta.sin() * theta_d * k + theta.cos() * dk)
    }

    /// グラフ上の点 `(beat, value)` を通る `power` を探す。`0.1`〜`20` に収める。
    ///
    /// `beat` が範囲外、`length` が 0、`from == to` のときは `None`。
    /// `Elastic` は揺れではなく包絡線 `k` に合わせる。
    pub fn fit_power(&self, beat: f64, value: f64) -> Option<f64> {
        if is_zero(self.length) || is_zero(self.from - self.to) {
            return None;
        }
        if !beat.is_finite() || !value.is_finite() {
            return None;
        }
        let u = (beat - self.offset - self.start) / self.length;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let fallback = self.power.clamp(0.1, 20.0);
        let p = if self.kind == CurveKind::Elastic {
            let t = u.clamp(0.0, 1.0);
            let target = (value - self.to) / (self.from - self.to);
            fit_bisect(|p| pow(1.0 - t, p), target, fallback)
        } else {
            fit_bisect(|p| Curve { power: p, ..*self }.value(beat), value, fallback)
        };
        Some(p)
    }

    /// `range` の `[拍, 値]` の折れ線を `out` の末尾に追加する。
    ///
    /// 曲がりの強い所ほど `tolerance`（値の単位）より細かく刻む。
    /// `Elastic` は `speed` の振動を拾うだけの最低限の等分割を先に行う。
    /// 追加する点は [`MAX_SAMPLE_POINTS`] 個まで。`out` はクリアしない。
    pub fn sample(&self, range: Range<f64>, out: &mut Vec<[f64; 2]>, tolerance: f64) {
        if !(range.start < range.end) || !range.start.is_finite() || !range.end.is_finite() {
            return;
        }
        let tol = if tolerance.is_finite() {
            tolerance.max(0.0)
        } else {
            0.0
        };
        let len = range.end - range.start;
        // Elastic は speed 回/拍で振るので、その分だけ細かい格子から始める
        let cycles = if self.kind == CurveKind::Elastic {
            self.speed.abs() * len
        } else {
            0.0
        };
        let grid = ((cycles * 8.0).ceil() as usize).clamp(1, MAX_SAMPLE_POINTS / 2);

        // 終端の 1 点分を残しておく
        let mut budget = MAX_SAMPLE_POINTS.saturating_sub(2);
        let mut a = range.start;
        let mut fa = self.value(a);
        out.push([a, fa]);
        for i in 1..=grid {
            let b = if i == grid {
                range.end
            } else {
                range.start + len * (i as f64 / grid as f64)
            };
            let fb = self.value(b);
            self.subdivide(a, b, fa, fb, tol, 0, &mut budget, out);
            a = b;
            fa = fb;
        }
        // 予算切れで終端が欠けたときの保険
        let done =
            matches!(out.last(), Some(p) if p[0].partial_cmp(&range.end) == Some(Ordering::Equal));
        if !done {
            out.push([range.end, self.value(range.end)]);
        }
    }

    /// `[a, b]` を適応的に刻む。3 等分点で弦からのずれを見て、足りなければ中点で分ける。
    #[allow(clippy::too_many_arguments)]
    fn subdivide(
        &self,
        a: f64,
        b: f64,
        fa: f64,
        fb: f64,
        tol: f64,
        depth: u32,
        budget: &mut usize,
        out: &mut Vec<[f64; 2]>,
    ) {
        if *budget == 0 {
            return;
        }
        if depth >= MAX_DEPTH {
            out.push([b, fb]);
            *budget -= 1;
            return;
        }
        // 中点だけでは S 字のずれを見逃すので 3 等分点で測る
        let third = (b - a) / 3.0;
        let d1 = (self.value(a + third) - (fa + (fb - fa) / 3.0)).abs();
        let d2 = (self.value(a + 2.0 * third) - (fa + 2.0 * (fb - fa) / 3.0)).abs();
        if d1.max(d2) > tol {
            let m = (a + b) * 0.5;
            let fm = self.value(m);
            self.subdivide(a, m, fa, fm, tol, depth + 1, budget, out);
            self.subdivide(m, b, fm, fb, tol, depth + 1, budget, out);
        } else {
            out.push([b, fb]);
            *budget -= 1;
        }
    }
}

/// `BatchEasing` の `n` 番目（0 始まり）の要素の `offset`。
///
/// `count` が 1 でも NaN にならない。
pub fn batch_offset(
    order: BatchOrder,
    n: usize,
    count: usize,
    offset: f64,
    offset_step: f64,
    offset_power: f64,
) -> f64 {
    /// `batch_offset` 用の `pow`。NaN は `toNumber` と同じく 0 にする。
    fn batch_pow(a: f64, b: f64) -> f64 {
        let v = pow(a, b);
        if v.is_nan() { 0.0 } else { v }
    }

    let n = n as f64;
    let v = match order {
        BatchOrder::Forward => offset + n * offset_step,
        BatchOrder::Backward => offset + (count as f64 - 1.0 - n) * offset_step,
        BatchOrder::CurveIn | BatchOrder::CurveOut => {
            // count = 1 では n / (count - 1) が 0 / 0 になるので 0 とみなす
            let r = if count <= 1 {
                0.0
            } else {
                n / (count as f64 - 1.0)
            };
            let span = offset_step - offset;
            if order == BatchOrder::CurveIn {
                offset + batch_pow(r, offset_power) * span
            } else {
                offset + (1.0 - batch_pow(1.0 - r, offset_power)) * span
            }
        }
    };
    if v.is_nan() { 0.0 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(kind: CurveKind) -> Curve {
        Curve {
            kind,
            power: 2.0,
            ..Curve::default()
        }
    }

    fn assert_close(a: f64, b: f64, eps: f64) {
        assert!((a - b).abs() <= eps, "{a} != {b}");
    }

    #[test]
    fn names() {
        for (name, kind) in [
            ("In", CurveKind::In),
            ("Out", CurveKind::Out),
            ("InOut", CurveKind::InOut),
            ("CircIn", CurveKind::CircIn),
            ("CircOut", CurveKind::CircOut),
            ("Elastic", CurveKind::Elastic),
        ] {
            assert_eq!(CurveKind::from_name(name), Some(kind));
            assert_eq!(kind.name(), name);
        }
        assert_eq!(CurveKind::from_name("in"), None);
        assert_eq!(BatchOrder::from_name("forward"), Some(BatchOrder::Forward));
        assert_eq!(
            BatchOrder::from_name("curve_out"),
            Some(BatchOrder::CurveOut)
        );
        assert_eq!(BatchOrder::from_name("sideways"), None);
    }

    #[test]
    fn values() {
        // power = 2、from 0、to 1、length 1、start 0
        let c = curve(CurveKind::In);
        assert_close(c.value(0.5), 0.25, 1e-12);
        assert_close(c.value(1.0), 1.0, 1e-12);
        assert_close(c.value(-0.5), 0.0, 1e-12);

        let c = curve(CurveKind::Out);
        assert_close(c.value(0.5), 0.75, 1e-12);

        let c = curve(CurveKind::CircIn);
        assert_close(c.value(0.5), 1.0 - 0.75f64.sqrt(), 1e-12);

        let c = curve(CurveKind::CircOut);
        assert_close(c.value(0.5), 0.75f64.sqrt(), 1e-12);
    }

    #[test]
    fn in_out_values() {
        let c = curve(CurveKind::InOut);
        assert_close(c.value(0.0), 0.0, 1e-12);
        assert_close(c.value(0.25), 0.125, 1e-12);
        assert_close(c.value(0.5), 0.5, 1e-12);
        assert_close(c.value(0.75), 0.875, 1e-12);
        assert_close(c.value(1.0), 1.0, 1e-12);

        // parts の和が value で、中央でつながる
        let (first, second) = c.in_out_parts(0.75);
        assert_close(first, 0.5, 1e-12);
        assert_close(second, 0.375, 1e-12);
        assert_close(first + second, c.value(0.75), 1e-12);
        assert_close(c.velocity(0.5 - 1e-4), c.velocity(0.5 + 1e-4), 1e-2);

        // InOut 以外では (value, 0)
        let c = curve(CurveKind::In);
        let (v, s) = c.in_out_parts(0.5);
        assert_close(v, c.value(0.5), 1e-12);
        assert_close(s, 0.0, 0.0);
    }

    #[test]
    fn elastic_values() {
        // speed = 0 なら揺れず、value = 1 - (1 - t)^power（from 0、to 1）
        let mut c = curve(CurveKind::Elastic);
        c.speed = 0.0;
        assert_close(c.value(0.0), 0.0, 1e-12);
        assert_close(c.value(0.5), 0.75, 1e-12);
        assert_close(c.value(1.0), 1.0, 1e-12);

        // power = 1、speed = 1: 位相は beat * 360 度
        let mut c = curve(CurveKind::Elastic);
        c.power = 1.0;
        assert_close(c.value(0.25), 1.0, 1e-9); // cos(90°) = 0
        assert_close(c.value(0.5), 1.5, 1e-9); // cos(180°) = -1、k = 0.5
        assert_close(c.value(0.75), 1.0, 1e-6); // cos(270°) ≈ 0
        assert_close(c.value(-1.0), 0.0, 1e-12); // 範囲の前は from
        assert_close(c.value(2.0), 1.0, 1e-12); // 範囲の後は to
    }

    #[test]
    fn zero_length() {
        let mut c = curve(CurveKind::In);
        c.length = 0.0;
        assert_close(c.value(0.5), 1.0, 1e-12); // t = +∞ → to
        assert_close(c.value(-0.5), 0.0, 1e-12); // t = -∞ → from
        assert!(c.value(0.0).is_nan()); // 0 / 0
        assert_close(c.velocity(0.5), 0.0, 0.0);
        assert_close(c.velocity(0.0), 0.0, 0.0);
        assert!(c.fit_power(0.5, 0.5).is_none());
    }

    #[test]
    fn negative_power() {
        let mut c = curve(CurveKind::In);
        c.power = -1.0;
        // e = t^-1 = 2（t = 0.5）
        assert_close(c.value(0.5), 2.0, 1e-9);
    }

    #[test]
    fn velocity_matches_numeric() {
        let h = 1e-5;
        for kind in [
            CurveKind::In,
            CurveKind::Out,
            CurveKind::CircIn,
            CurveKind::CircOut,
            CurveKind::InOut,
            CurveKind::Elastic,
        ] {
            let mut c = curve(kind);
            c.power = 2.5;
            for b in [0.13, 0.37, 0.62, 0.88] {
                let analytic = c.velocity(b);
                let numeric = (c.value(b + h) - c.value(b - h)) / (2.0 * h);
                assert!(
                    (analytic - numeric).abs() <= 1e-3 * numeric.abs().max(1.0),
                    "kind={kind:?} beat={b}: analytic={analytic} numeric={numeric}"
                );
            }
        }
        // 範囲外は 0
        let c = curve(CurveKind::In);
        assert_close(c.velocity(-1.0), 0.0, 0.0);
        assert_close(c.velocity(2.0), 0.0, 0.0);
    }

    #[test]
    fn fit_power_roundtrip() {
        for kind in [
            CurveKind::In,
            CurveKind::Out,
            CurveKind::CircIn,
            CurveKind::CircOut,
            CurveKind::InOut,
        ] {
            let mut c = curve(kind);
            c.power = 3.0;
            let b = 0.37;
            let v = c.value(b);
            let p = c.fit_power(b, v).unwrap();
            assert!((p - 3.0).abs() < 1e-6, "kind={kind:?} p={p}");
        }
        // Elastic は包絡線に合わせる: t = 0.4、k = 0.6^2 = 0.36 → value = 0.64
        let mut c = curve(CurveKind::Elastic);
        c.power = 2.0;
        let p = c.fit_power(0.4, 0.64).unwrap();
        assert!((p - 2.0).abs() < 1e-6, "p={p}");

        // 範囲外と退化は None
        let c = curve(CurveKind::In);
        assert!(c.fit_power(-0.5, 0.5).is_none());
        assert!(c.fit_power(1.5, 0.5).is_none());
        let mut flat = curve(CurveKind::In);
        flat.from = flat.to = 5.0;
        assert!(flat.fit_power(0.5, 5.0).is_none());
    }

    #[test]
    fn batch_offsets() {
        assert_close(
            batch_offset(BatchOrder::Forward, 2, 5, 10.0, 1.0, 1.0),
            12.0,
            0.0,
        );
        assert_close(
            batch_offset(BatchOrder::Backward, 0, 5, 10.0, 1.0, 1.0),
            14.0,
            0.0,
        );
        // curve_in: 0 + (2/4)^2 * (10 - 0) = 2.5
        assert_close(
            batch_offset(BatchOrder::CurveIn, 2, 5, 0.0, 10.0, 2.0),
            2.5,
            1e-9,
        );
        // curve_out: 0 + (1 - (1 - 2/4)^2) * 10 = 7.5
        assert_close(
            batch_offset(BatchOrder::CurveOut, 2, 5, 0.0, 10.0, 2.0),
            7.5,
            1e-9,
        );

        // count = 1 でも NaN にならない
        for order in [
            BatchOrder::Forward,
            BatchOrder::Backward,
            BatchOrder::CurveIn,
            BatchOrder::CurveOut,
        ] {
            for power in [0.0, 1.0, 3.0] {
                assert!(batch_offset(order, 0, 1, 1.0, 2.0, power).is_finite());
            }
        }
        assert_close(
            batch_offset(BatchOrder::CurveIn, 0, 1, 1.0, 2.0, 0.0),
            1.0,
            0.0,
        );
        assert_close(
            batch_offset(BatchOrder::CurveOut, 0, 1, 1.0, 2.0, 0.0),
            1.0,
            0.0,
        );
    }

    #[test]
    fn sample_covers_elastic_peaks() {
        let mut c = curve(CurveKind::Elastic);
        c.power = 1.0;
        c.speed = 4.0;
        c.length = 2.0;
        let mut out = Vec::new();
        c.sample(0.0..2.0, &mut out, 0.01);
        assert!(out.len() > 100);
        assert!(out.len() <= MAX_SAMPLE_POINTS);
        let max_y = out.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_y > 1.5, "max_y={max_y}");
        assert_close(out.first().unwrap()[0], 0.0, 0.0);
        assert_close(out.last().unwrap()[0], 2.0, 0.0);
    }

    #[test]
    fn sample_respects_cap() {
        let c = curve(CurveKind::Elastic);
        let mut out = Vec::new();
        c.sample(0.0..100.0, &mut out, 0.0);
        assert!(out.len() <= MAX_SAMPLE_POINTS);
    }

    #[test]
    fn sample_basic() {
        let c = curve(CurveKind::In);
        let mut out = Vec::new();
        c.sample(0.0..1.0, &mut out, 0.001);
        assert!(out.len() >= 2);
        assert!(out.windows(2).all(|w| w[0][0] <= w[1][0]));
    }
}
