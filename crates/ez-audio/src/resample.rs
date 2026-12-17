use crate::{AudioError, MAX_AUDIO_FRAMES};

const SINC_ZERO_CROSSINGS: f64 = 16.0;
const SINC_PHASES: usize = 512;
const MAX_SINC_COEFFICIENTS: usize = 1_000_000;

/// 位相ごとに係数を持つ窓付きsincのリサンプラー。係数は作成時にだけ計算する。
pub(crate) struct SincResampler {
    step: f64,
    output_len: usize,
    tap_radius: usize,
    taps: usize,
    table: Vec<f32>,
}

impl SincResampler {
    /// `step` は入力1フレームに対する出力位置の進みで、1より大きいほど間引く。
    pub(crate) fn new(step: f64, output_len: usize) -> Result<Self, AudioError> {
        if !step.is_finite() || step <= 0.0 {
            return Err(AudioError::InvalidOperation(
                "The resampling ratio is invalid".to_owned(),
            ));
        }
        if output_len > MAX_AUDIO_FRAMES {
            return Err(AudioError::InvalidOperation(
                "The converted sound is too long".to_owned(),
            ));
        }

        let cutoff = (1.0 / step).min(1.0);
        let support = SINC_ZERO_CROSSINGS / cutoff;
        let max_support = MAX_SINC_COEFFICIENTS / (SINC_PHASES + 1) / 2 - 2;
        if support > max_support as f64 {
            return Err(AudioError::InvalidOperation(
                "The resampling ratio is too high".to_owned(),
            ));
        }
        let tap_radius = support.ceil() as usize + 1;
        let taps = tap_radius * 2 + 1;
        let coefficients = (SINC_PHASES + 1).checked_mul(taps).ok_or_else(|| {
            AudioError::InvalidOperation("The resampling ratio is too high".to_owned())
        })?;
        if coefficients > MAX_SINC_COEFFICIENTS {
            return Err(AudioError::InvalidOperation(
                "The resampling ratio is too high".to_owned(),
            ));
        }

        let mut table = Vec::with_capacity(coefficients);
        for phase in 0..=SINC_PHASES {
            let fraction = phase as f64 / SINC_PHASES as f64;
            let row_start = table.len();
            let mut sum = 0.0f64;
            for tap in 0..taps {
                let offset = tap as i64 - tap_radius as i64;
                let coefficient = sinc_coefficient(fraction - offset as f64, support, cutoff);
                sum += coefficient;
                table.push(coefficient as f32);
            }
            if !sum.is_finite() || sum.abs() < f64::EPSILON {
                return Err(AudioError::InvalidOperation(
                    "Could not create resampling coefficients".to_owned(),
                ));
            }
            for coefficient in &mut table[row_start..] {
                *coefficient = (f64::from(*coefficient) / sum) as f32;
            }
        }

        Ok(Self {
            step,
            output_len,
            tap_radius,
            taps,
            table,
        })
    }

    /// `out` の長さを出力位置として使い、そこから最大 `frames` だけ続きを書く。
    pub(crate) fn write(&self, input: &[f32], out: &mut Vec<f32>, frames: usize) {
        if input.is_empty() || out.len() >= self.output_len {
            return;
        }
        let end = out.len().saturating_add(frames).min(self.output_len);
        out.reserve(end.saturating_sub(out.len()));

        if self.step == 1.0 && self.output_len == input.len() {
            out.extend_from_slice(&input[out.len()..end]);
            return;
        }

        while out.len() < end {
            let output_index = out.len();
            let position = output_index as f64 * self.step;
            let mut base = position.floor() as i64;
            let mut fraction = position - base as f64;
            if fraction >= 1.0 {
                base += 1;
                fraction = 0.0;
            }
            let phase_position = fraction * SINC_PHASES as f64;
            let phase = (phase_position.floor() as usize).min(SINC_PHASES - 1);
            let blend = (phase_position - phase as f64) as f32;
            let row0 = &self.table[phase * self.taps..(phase + 1) * self.taps];
            let row1 = &self.table[(phase + 1) * self.taps..(phase + 2) * self.taps];

            let first = base - self.tap_radius as i64;
            let last = base + self.tap_radius as i64;
            let mut sum = 0.0f32;
            if first >= 0 && last < input.len() as i64 {
                let first = first as usize;
                for (tap, (&coefficient0, &coefficient1)) in
                    row0.iter().zip(row1.iter()).enumerate()
                {
                    let coefficient = coefficient0 + (coefficient1 - coefficient0) * blend;
                    sum += input[first + tap] * coefficient;
                }
            } else {
                for (tap, (&coefficient0, &coefficient1)) in
                    row0.iter().zip(row1.iter()).enumerate()
                {
                    let coefficient = coefficient0 + (coefficient1 - coefficient0) * blend;
                    let index = (first + tap as i64).clamp(0, input.len() as i64 - 1) as usize;
                    sum += input[index] * coefficient;
                }
            }
            out.push(if sum.is_finite() { sum } else { 0.0 });
        }
    }

    pub(crate) fn resample(&self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.output_len);
        self.write(input, &mut out, self.output_len);
        out
    }
}

fn sinc_coefficient(delta: f64, support: f64, cutoff: f64) -> f64 {
    let u = delta / support;
    if u.abs() >= 1.0 {
        return 0.0;
    }
    let x = SINC_ZERO_CROSSINGS * u;
    let sinc = if x.abs() < 1e-12 {
        1.0
    } else {
        (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
    };
    let window = 0.42
        + 0.5 * (std::f64::consts::PI * u).cos()
        + 0.08 * (2.0 * std::f64::consts::PI * u).cos();
    cutoff * sinc * window
}

/// 変換後の長さを返す。比が1でも入力が空でもない限り、少なくとも1フレームにする。
pub(crate) fn resampled_len(
    input_len: usize,
    source_rate: u32,
    target_rate: u32,
) -> Result<usize, AudioError> {
    if source_rate == 0 || target_rate == 0 {
        return Err(AudioError::InvalidOperation(
            "Sample rate is zero".to_owned(),
        ));
    }
    if input_len == 0 || source_rate == target_rate {
        return Ok(input_len);
    }
    let len = input_len as f64 * f64::from(target_rate) / f64::from(source_rate);
    if !len.is_finite() || len > MAX_AUDIO_FRAMES as f64 {
        return Err(AudioError::InvalidOperation(
            "The converted sound is too long".to_owned(),
        ));
    }
    Ok((len.round() as usize).max(1))
}
