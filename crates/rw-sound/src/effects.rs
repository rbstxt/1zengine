//! scratch-gui の `lib/audio/audio-effects.js` と `lib/audio/effects/*` の Rust 移植。
//!
//! 元実装は WebAudio の OfflineAudioContext でレンダリングする。ここでは同じ信号グラフと
//! パラメータオートメーションをサンプル単位でシミュレートする。
//!
//! 一致させるもの:
//! - 再生レート比 `2^(4/12)`、`setValueAtTime` による区間ゲート
//! - GainNode の線形/指数ランプ（フェード、音量、ミュート）
//! - DelayNode(0.25s) + feedback gain 0.3 + effectInput gain 0.75 のエコー
//! - Robot のリングモジュレータ（50Hz）とダイオード非線形、ハイパス、コンプレッサ
//! - 選択範囲だけを反転する reverse
//! - DynamicsCompressorNode は Chromium の `DynamicsCompressor` をそのまま移植
//! - Chromium の AudioBufferSourceNode と同じ 128 フレーム単位の再生レートと補間

// Chromium の係数をそのまま転記している（f32 の精度を超える桁は丸められる）。
#![allow(clippy::excessive_precision)]

use crate::audio::AudioBuffer;

/// scratch-gui の `pitchRatio = Math.pow(2, 4 / 12)`（長三度）。
pub const PITCH_RATIO: f64 = 1.259_921_049_894_873_2;

pub const ECHO_DELAY_TIME: f64 = 0.25;
pub const ECHO_TAIL_SECONDS: f64 = 0.75;

/// Upper bound on any rendered effect, in samples: the 10 MB asset limit
/// (`audio::SOUND_BYTE_LIMIT` = 5,000,000 16-bit samples) plus the longest echo tail at the
/// highest Web Audio rate (768,000 × 0.75 s). Same order as `audio::MAX_RESAMPLE_SAMPLES`,
/// which already bounds a hostile upload rate.
pub const MAX_EFFECT_SAMPLES: usize = 20_000_000;

/// Web Audio API render quantum (128 frames): delay feedback cycles add 1 quantum on the back-edge.
const WEBAUDIO_RENDER_QUANTUM: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    Robot,
    Reverse,
    Louder,
    Softer,
    Faster,
    Slower,
    Echo,
    FadeIn,
    FadeOut,
    Mute,
}

impl Effect {
    /// `AudioEffects.effectTypes` の文字列。
    pub fn id(self) -> &'static str {
        match self {
            Self::Robot => "robot",
            Self::Reverse => "reverse",
            Self::Louder => "higher",
            Self::Softer => "lower",
            Self::Faster => "faster",
            Self::Slower => "slower",
            Self::Echo => "echo",
            Self::FadeIn => "fade in",
            Self::FadeOut => "fade out",
            Self::Mute => "mute",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "robot" => Self::Robot,
            "reverse" => Self::Reverse,
            "higher" => Self::Louder,
            "lower" => Self::Softer,
            "faster" => Self::Faster,
            "slower" => Self::Slower,
            "echo" => Self::Echo,
            "fade in" => Self::FadeIn,
            "fade out" => Self::FadeOut,
            "mute" => Self::Mute,
            _ => return None,
        })
    }
}

/// エフェクト適用結果。
#[derive(Clone, Debug)]
pub struct Processed {
    pub buffer: AudioBuffer,
    /// `AudioEffects.adjustedTrimStart`（サウンド全体に対する 0..1）
    pub adjusted_trim_start: f64,
    /// `AudioEffects.adjustedTrimEnd`
    pub adjusted_trim_end: f64,
}

struct Plan {
    trim_start_seconds: f64,
    trim_end_seconds: f64,
    adjusted_start_seconds: f64,
    adjusted_end_seconds: f64,
    playback_rate: f64,
    sample_count: usize,
}

/// `AudioEffects` のコンストラクタと同じ計算で、出力長・調整後のトリム・再生レートを求める。
fn plan(buffer: &AudioBuffer, effect: Effect, trim_start: f64, trim_end: f64) -> Plan {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let trim_start = trim_start.clamp(0.0, 1.0);
    let trim_end = trim_end.clamp(0.0, 1.0);

    let trim_start_seconds = trim_start * len as f64 / rate;
    let trim_end_seconds = trim_end * len as f64 / rate;
    let affected_sample_count = ((trim_end_seconds - trim_start_seconds) * rate)
        .floor()
        .max(0.0) as usize;
    let unaffected_sample_count = len.saturating_sub(affected_sample_count);

    let mut playback_rate = 1.0;
    let mut adjusted_affected_sample_count = affected_sample_count;
    let mut sample_count = len;
    match effect {
        Effect::Echo => {
            sample_count = len.max(
                ((trim_end_seconds + ECHO_TAIL_SECONDS) * rate)
                    .floor()
                    .max(0.0) as usize,
            );
        }
        Effect::Faster => {
            playback_rate = PITCH_RATIO;
            adjusted_affected_sample_count =
                (affected_sample_count as f64 / playback_rate).floor() as usize;
            sample_count = unaffected_sample_count + adjusted_affected_sample_count;
        }
        Effect::Slower => {
            playback_rate = 1.0 / PITCH_RATIO;
            adjusted_affected_sample_count =
                (affected_sample_count as f64 / playback_rate).floor() as usize;
            sample_count = unaffected_sample_count + adjusted_affected_sample_count;
        }
        _ => {}
    }

    let adjusted_start_seconds = trim_start_seconds;
    let adjusted_end_seconds = trim_start_seconds + adjusted_affected_sample_count as f64 / rate;

    Plan {
        trim_start_seconds,
        trim_end_seconds,
        adjusted_start_seconds,
        adjusted_end_seconds,
        playback_rate,
        sample_count,
    }
}

/// `new AudioEffects(buffer, name, trimStart, trimEnd).process()` 相当。
/// `samples.len() < 2` のときは scratch-gui と同じく何もしない（`None`）。
pub fn apply(
    effect: Effect,
    buffer: &AudioBuffer,
    trim_start: f64,
    trim_end: f64,
) -> Option<Processed> {
    if buffer.samples.len() < 2 || buffer.sample_rate == 0 {
        return None;
    }
    let plan = plan(buffer, effect, trim_start, trim_end);
    if plan.sample_count == 0 || plan.sample_count > MAX_EFFECT_SAMPLES {
        // Echo sizes its output from `trimEnd + TAIL_SECONDS` times the sample rate
        // (`audio-effects.js:41-44`). A WAV `fmt ` chunk can claim any rate, and
        // `OfflineAudioContext` would throw for one outside 3000..768000 Hz, so such a sound
        // is unrenderable in TurboWarp too; refuse instead of allocating the buffer.
        return None;
    }
    let rate = buffer.sample_rate as f64;
    let duration = plan.sample_count as f64 / rate;

    let samples: Vec<f32> = match effect {
        Effect::Reverse => reverse(buffer, &plan),
        Effect::Faster | Effect::Slower => playback_rate(buffer, &plan),
        Effect::Louder => volume(buffer, &plan, 1.25),
        Effect::Softer => volume(buffer, &plan, 0.75),
        Effect::FadeIn => fade(buffer, &plan, true),
        Effect::FadeOut => fade(buffer, &plan, false),
        Effect::Mute => mute(buffer, &plan),
        Effect::Echo => echo(buffer, &plan),
        Effect::Robot => robot(buffer, &plan),
    };

    Some(Processed {
        buffer: AudioBuffer::new(samples, buffer.sample_rate),
        adjusted_trim_start: if duration > 0.0 {
            plan.adjusted_start_seconds / duration
        } else {
            0.0
        },
        adjusted_trim_end: if duration > 0.0 {
            plan.adjusted_end_seconds / duration
        } else {
            0.0
        },
    })
}

fn reverse(buffer: &AudioBuffer, plan: &Plan) -> Vec<f32> {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let start = (plan.trim_start_seconds * rate).floor().max(0.0) as usize;
    let end = (plan.trim_end_seconds * rate).floor().max(0.0) as usize;
    let start = start.min(len);
    let end = end.min(len);
    let mut out = buffer.samples.clone();
    if start >= end {
        return out;
    }
    for i in start..end {
        out[i] = buffer.samples[end - 1 - (i - start)];
    }
    out
}

/// Match Chromium's AudioBufferSourceNode at the buffer's native sample rate.
fn playback_rate(buffer: &AudioBuffer, plan: &Plan) -> Vec<f32> {
    const RENDER_QUANTUM: usize = 128;
    let sample_rate = f64::from(buffer.sample_rate);
    let mut output = vec![0.0; plan.sample_count];
    let mut position = 0.0;
    for (quantum, frames) in output.chunks_mut(RENDER_QUANTUM).enumerate() {
        // playbackRate is k-rate. Blink evaluates the float32 AudioParam at the
        // first frame of each render quantum and keeps it constant for that block.
        let time = (quantum * RENDER_QUANTUM) as f64 / sample_rate;
        let step = if time >= plan.adjusted_start_seconds && time < plan.adjusted_end_seconds {
            f64::from(plan.playback_rate as f32)
        } else {
            1.0
        };
        for frame in frames {
            let index = position as usize;
            let Some(&sample) = buffer.samples.get(index) else {
                return output;
            };
            let fraction = position - index as f64;
            let sample = f64::from(sample);
            let value = if let Some(&next) = buffer.samples.get(index + 1) {
                (1.0 - fraction) * sample + fraction * f64::from(next)
            } else {
                // Blink extrapolates from the last two samples for the final
                // fractional frame, then leaves the rest of the output silent.
                let previous = f64::from(buffer.samples[index - 1]);
                sample + (sample - previous) * fraction
            };
            *frame = value as f32;
            position += step;
        }
    }
    output
}

fn volume(buffer: &AudioBuffer, plan: &Plan, volume: f64) -> Vec<f32> {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let mut out = Vec::with_capacity(len);
    for (n, &sample) in buffer.samples.iter().enumerate() {
        let t = n as f64 / rate;
        let gain = volume_gain(
            t,
            plan.adjusted_start_seconds,
            plan.adjusted_end_seconds,
            volume,
            0.01,
        );
        out.push((sample as f64 * gain) as f32);
    }
    out
}

fn fade(buffer: &AudioBuffer, plan: &Plan, fade_in: bool) -> Vec<f32> {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let mut out = Vec::with_capacity(len);
    for (n, &sample) in buffer.samples.iter().enumerate() {
        let t = n as f64 / rate;
        let gain = fade_gain(
            t,
            plan.adjusted_start_seconds,
            plan.adjusted_end_seconds,
            fade_in,
        );
        out.push((sample as f64 * gain) as f32);
    }
    out
}

fn mute(buffer: &AudioBuffer, plan: &Plan) -> Vec<f32> {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let mut out = Vec::with_capacity(len);
    for (n, &sample) in buffer.samples.iter().enumerate() {
        let t = n as f64 / rate;
        let gain = mute_gain(
            t,
            plan.adjusted_start_seconds,
            plan.adjusted_end_seconds,
            0.001,
        );
        out.push((sample as f64 * gain) as f32);
    }
    out
}

fn echo(buffer: &AudioBuffer, plan: &Plan) -> Vec<f32> {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let delay_samples = ECHO_DELAY_TIME * rate;
    let mut delay_line = vec![0.0f64; plan.sample_count];
    let mut feedback_line = vec![0.0f64; plan.sample_count];
    let mut compressor_input = Vec::with_capacity(plan.sample_count);

    for n in 0..plan.sample_count {
        let t = n as f64 / rate;
        let x = if n < len {
            buffer.samples[n] as f64
        } else {
            0.0
        };
        let gate = if t >= plan.adjusted_start_seconds && t < plan.adjusted_end_seconds {
            0.75
        } else {
            0.0
        };
        let read_pos = n as f64 - delay_samples;
        let delayed = if read_pos < 0.0 {
            0.0
        } else {
            read_interp(&delay_line, read_pos)
        };
        compressor_input.push((x + delayed) as f32);
        let feedback = if n >= WEBAUDIO_RENDER_QUANTUM {
            0.3 * feedback_line[n - WEBAUDIO_RENDER_QUANTUM]
        } else {
            0.0
        };
        feedback_line[n] = delayed;
        delay_line[n] = gate * x + feedback;
    }
    Compressor::new(buffer.sample_rate as f32).process(&compressor_input)
}

fn robot(buffer: &AudioBuffer, plan: &Plan) -> Vec<f32> {
    let rate = buffer.sample_rate as f64;
    let len = buffer.samples.len();
    let mut highpass = Highpass::new(1000.0, rate);
    let mut compressor_input = Vec::with_capacity(len);
    let mut passthrough = Vec::with_capacity(len);

    for (n, &sample) in buffer.samples.iter().enumerate() {
        let t = n as f64 / rate;
        let x = sample as f64;
        let effect_gate = if t >= plan.adjusted_start_seconds && t < plan.adjusted_end_seconds {
            1.0
        } else {
            0.0
        };
        let passthrough_gate = 1.0 - effect_gate;
        let oscillator = (std::f64::consts::TAU * 50.0 * t).sin();
        let v_in = 0.5 * oscillator;
        let effect_in = effect_gate * x;

        let comp_in = -(diode(v_in) + diode(-v_in))
            + diode(-(effect_in + v_in))
            + diode(effect_in + v_in)
            + highpass.process(effect_in);

        compressor_input.push(comp_in as f32);
        passthrough.push((passthrough_gate * x) as f32);
    }

    let compressed = Compressor::new(buffer.sample_rate as f32).process(&compressor_input);
    passthrough
        .iter()
        .zip(compressed.iter())
        .map(|(&dry, &wet)| dry + wet)
        .collect()
}

fn volume_gain(t: f64, start: f64, end: f64, volume: f64, ramp: f64) -> f64 {
    let ramp_start = (start - ramp).max(0.0);
    if t < ramp_start {
        1.0
    } else if t < start {
        if start <= ramp_start {
            volume
        } else {
            volume.powf((t - ramp_start) / (start - ramp_start))
        }
    } else if t < end {
        volume
    } else if t < end + ramp {
        if ramp <= 0.0 {
            1.0
        } else {
            volume * (1.0 / volume).powf((t - end) / ramp)
        }
    } else {
        1.0
    }
}

fn fade_gain(t: f64, start: f64, end: f64, fade_in: bool) -> f64 {
    if t < start {
        1.0
    } else if t < end {
        let x = (t - start) / (end - start);
        if fade_in { x } else { 1.0 - x }
    } else {
        1.0
    }
}

fn mute_gain(t: f64, start: f64, end: f64, ramp: f64) -> f64 {
    let ramp_start = (start - ramp).max(0.0);
    if t < ramp_start {
        1.0
    } else if t < start {
        if start <= ramp_start {
            0.0
        } else {
            1.0 - (t - ramp_start) / (start - ramp_start)
        }
    } else if t < end {
        0.0
    } else if t < end + ramp {
        (t - end) / ramp
    } else {
        1.0
    }
}

fn read_interp(samples: &[f64], pos: f64) -> f64 {
    if pos < 0.0 {
        return 0.0;
    }
    let index = pos.floor() as usize;
    let frac = pos - index as f64;
    let a = samples.get(index).copied().unwrap_or(0.0);
    let b = samples.get(index + 1).copied().unwrap_or(0.0);
    a + (b - a) * frac
}

/// RobotEffect の `createDiodeNode` の曲線（Parker の区分関数）を
/// Chrome の WaveShaperNode と同じ 1024 点カーブ＋線形補間で評価する。
fn diode(v: f64) -> f64 {
    static CURVE: std::sync::OnceLock<[f32; 1024]> = std::sync::OnceLock::new();
    let curve = CURVE.get_or_init(|| {
        let mut curve = [0.0f32; 1024];
        for (i, value) in curve.iter_mut().enumerate() {
            let voltage = 2.0 * (i as f64 / 1024.0) - 1.0;
            *value = diode_transform(voltage) as f32;
        }
        curve
    });
    let virtual_index = 0.5 * (v + 1.0) * (curve.len() - 1) as f64;
    if virtual_index < 0.0 {
        curve[0] as f64
    } else if virtual_index >= (curve.len() - 1) as f64 {
        curve[curve.len() - 1] as f64
    } else {
        let index = virtual_index as usize;
        let factor = virtual_index - index as f64;
        let v1 = curve[index] as f64;
        let v2 = curve[index + 1] as f64;
        (1.0 - factor) * v1 + factor * v2
    }
}

fn diode_transform(v: f64) -> f64 {
    const VB: f64 = 0.2;
    const VL: f64 = 0.4;
    const H: f64 = 0.65;
    if v <= VB {
        0.0
    } else if v <= VL {
        H * (v - VB).powi(2) / ((2.0 * VL) - (2.0 * VB))
    } else {
        (H * v) - (H * VL) + (H * (v - VB).powi(2) / ((2.0 * VL) - (2.0 * VB)))
    }
}

/// WebAudio の DynamicsCompressorNode（Chromium の `DynamicsCompressor`）の移植。
///
/// 移植元: third_party/blink/renderer/platform/audio/dynamics_compressor.cc
/// Copyright (C) 2011 Google Inc. / Apple Inc. (BSD-3-Clause)。
///
/// パラメータは scratch-gui が設定する値に固定:
/// threshold -5dB, knee 15dB, ratio 12, attack 0s, release 0.25s。
/// モノラル入力は WebAudio 内部で 2 チャンネルに複製され、検波は最大値、
/// 出力は同一なのでモノラル 1 本で計算できる。
struct Compressor {
    sample_rate: f32,
    // 静的カーブ
    db_threshold: f32,
    linear_threshold: f32,
    db_knee: f32,
    ratio: f32,
    slope: f32,
    knee: f32,
    knee_threshold: f32,
    db_knee_threshold: f32,
    db_yknee_threshold: f32,
    linear_post_gain: f32,
    // ステート
    detector_average: f32,
    compressor_gain: f32,
    db_max_attack_compression_diff: f32,
    metering_gain: f32,
    metering_release_k: f32,
    pre_delay_buffer: [f32; MAX_PRE_DELAY_FRAMES],
    pre_delay_read_index: usize,
    pre_delay_write_index: usize,
    last_pre_delay_frames: usize,
}

const MAX_PRE_DELAY_FRAMES: usize = 1024;
const MAX_PRE_DELAY_FRAMES_MASK: usize = MAX_PRE_DELAY_FRAMES - 1;
const DEFAULT_PRE_DELAY_FRAMES: usize = 256;
const PRE_DELAY_SECONDS: f32 = 0.006;
const METERING_RELEASE_TIME_CONSTANT: f32 = 0.325;
const SAT_RELEASE_TIME: f32 = 0.0025;
const RELEASE_ZONE1: f32 = 0.09;
const RELEASE_ZONE2: f32 = 0.16;
const RELEASE_ZONE3: f32 = 0.42;
const RELEASE_ZONE4: f32 = 0.98;
const A_BASE: f32 = 0.9999999999999998 * RELEASE_ZONE1 + 1.8432219684323923e-16 * RELEASE_ZONE2
    - 1.9373394351676423e-16 * RELEASE_ZONE3
    + 8.824516011816245e-18 * RELEASE_ZONE4;
const B_BASE: f32 = -1.5788320352845888 * RELEASE_ZONE1 + 2.3305837032074286 * RELEASE_ZONE2
    - 0.9141194204840429 * RELEASE_ZONE3
    + 0.1623677525612032 * RELEASE_ZONE4;
const C_BASE: f32 = 0.5334142869106424 * RELEASE_ZONE1 - 1.272736789213631 * RELEASE_ZONE2
    + 0.9258856042207512 * RELEASE_ZONE3
    - 0.18656310191776226 * RELEASE_ZONE4;
const D_BASE: f32 = 0.08783463138207234 * RELEASE_ZONE1 - 0.1694162967925622 * RELEASE_ZONE2
    + 0.08588057951595272 * RELEASE_ZONE3
    - 0.00429891410546283 * RELEASE_ZONE4;
const E_BASE: f32 = -0.042416883008123074 * RELEASE_ZONE1 + 0.1115693827987602 * RELEASE_ZONE2
    - 0.09764676325265872 * RELEASE_ZONE3
    + 0.028494263462021576 * RELEASE_ZONE4;
const PI_OVER_TWO: f32 = 1.570_796_4;

impl Compressor {
    fn new(sample_rate: f32) -> Self {
        let mut compressor = Self {
            sample_rate,
            db_threshold: f32::NAN,
            linear_threshold: 0.0,
            db_knee: 0.0,
            ratio: 0.0,
            slope: 0.0,
            knee: 0.0,
            knee_threshold: 0.0,
            db_knee_threshold: 0.0,
            db_yknee_threshold: 0.0,
            linear_post_gain: 1.0,
            detector_average: 0.0,
            compressor_gain: 1.0,
            db_max_attack_compression_diff: -1.0,
            metering_gain: 1.0,
            metering_release_k: 1.0 - (-1.0 / (sample_rate * METERING_RELEASE_TIME_CONSTANT)).exp(),
            pre_delay_buffer: [0.0; MAX_PRE_DELAY_FRAMES],
            pre_delay_read_index: 0,
            pre_delay_write_index: DEFAULT_PRE_DELAY_FRAMES,
            last_pre_delay_frames: DEFAULT_PRE_DELAY_FRAMES,
        };
        compressor.update_static_curve(-5.0, 15.0, 12.0);
        // Makeup gain with empirical/perceptual tuning.
        compressor.linear_post_gain = (1.0 / compressor.saturate(1.0, compressor.knee)).powf(0.6);
        compressor.set_pre_delay_time(PRE_DELAY_SECONDS);
        compressor
    }

    fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let attack_time: f32 = 0.0; // compressor.attack.value = 0
        let release_time: f32 = 0.25;
        let attack_frames = attack_time.max(0.001) * self.sample_rate;
        let release_frames = self.sample_rate * release_time;
        let sat_release_frames = SAT_RELEASE_TIME * self.sample_rate;
        let a = release_frames * A_BASE;
        let b = release_frames * B_BASE;
        let c = release_frames * C_BASE;
        let d = release_frames * D_BASE;
        let e = release_frames * E_BASE;

        let mut out = vec![0.0f32; input.len()];
        let mut frame_index = 0;
        while frame_index < input.len() {
            self.detector_average = ensure_finite(self.detector_average, 1.0);
            let desired_gain = self.detector_average;
            let scaled_desired_gain = desired_gain.asin() / PI_OVER_TWO;
            let is_releasing = scaled_desired_gain > self.compressor_gain;

            let db_compression_diff = if scaled_desired_gain == 0.0 {
                if is_releasing { -1.0 } else { 1.0 }
            } else {
                linear_to_decibels(self.compressor_gain / scaled_desired_gain)
            };

            let envelope_rate = if is_releasing {
                self.db_max_attack_compression_diff = -1.0;
                let db_compression_diff = ensure_finite(db_compression_diff, -1.0);
                let x = 0.25 * (db_compression_diff.clamp(-12.0, 0.0) + 12.0);
                let x2 = x * x;
                let x3 = x2 * x;
                let x4 = x2 * x2;
                let calc_release_frames = a + b * x + c * x2 + d * x3 + e * x4;
                let db_per_frame = 5.0 / calc_release_frames;
                decibels_to_linear(db_per_frame)
            } else {
                let db_compression_diff = ensure_finite(db_compression_diff, 1.0);
                if self.db_max_attack_compression_diff == -1.0
                    || self.db_max_attack_compression_diff < db_compression_diff
                {
                    self.db_max_attack_compression_diff = db_compression_diff;
                }
                let db_eff_atten_diff = self.db_max_attack_compression_diff.max(0.5);
                let x = 0.25 / db_eff_atten_diff;
                1.0 - x.powf(1.0 / attack_frames)
            };

            let loop_frames = 32.min(input.len() - frame_index);
            for _ in 0..loop_frames {
                let undelayed_source = input[frame_index];
                self.pre_delay_buffer[self.pre_delay_write_index] = undelayed_source;
                let compressor_input = undelayed_source.abs();

                let abs_input = compressor_input;
                let shaped_input = self.saturate(abs_input, self.knee);
                let attenuation = if abs_input <= 0.0001 {
                    1.0
                } else {
                    shaped_input / abs_input
                };
                let db_attenuation = (-linear_to_decibels(attenuation)).max(2.0);
                let db_per_frame = db_attenuation / sat_release_frames;
                let sat_release_rate = decibels_to_linear(db_per_frame) - 1.0;
                let is_release = attenuation > self.detector_average;
                let rate = if is_release { sat_release_rate } else { 1.0 };
                self.detector_average += (attenuation - self.detector_average) * rate;
                self.detector_average = self.detector_average.min(1.0);
                self.detector_average = ensure_finite(self.detector_average, 1.0);

                if envelope_rate < 1.0 {
                    self.compressor_gain +=
                        (scaled_desired_gain - self.compressor_gain) * envelope_rate;
                } else {
                    self.compressor_gain *= envelope_rate;
                    self.compressor_gain = self.compressor_gain.min(1.0);
                }

                let post_warp_compressor_gain = (PI_OVER_TWO * self.compressor_gain).sin();
                let total_gain = self.linear_post_gain * post_warp_compressor_gain;

                let db_real_gain = linear_to_decibels(post_warp_compressor_gain);
                if db_real_gain < self.metering_gain {
                    self.metering_gain = db_real_gain;
                } else {
                    self.metering_gain +=
                        (db_real_gain - self.metering_gain) * self.metering_release_k;
                }

                out[frame_index] = self.pre_delay_buffer[self.pre_delay_read_index] * total_gain;
                frame_index += 1;
                self.pre_delay_read_index =
                    (self.pre_delay_read_index + 1) & MAX_PRE_DELAY_FRAMES_MASK;
                self.pre_delay_write_index =
                    (self.pre_delay_write_index + 1) & MAX_PRE_DELAY_FRAMES_MASK;
            }
        }
        out
    }

    fn knee_curve(&self, x: f32, k: f32) -> f32 {
        if x < self.linear_threshold {
            return x;
        }
        self.linear_threshold + (1.0 - (-k * (x - self.linear_threshold)).exp()) / k
    }

    fn saturate(&self, x: f32, k: f32) -> f32 {
        if x < self.knee_threshold {
            return self.knee_curve(x, k);
        }
        let db_x = linear_to_decibels(x);
        let db_y = self.db_yknee_threshold + self.slope * (db_x - self.db_knee_threshold);
        decibels_to_linear(db_y)
    }

    fn k_at_slope(&self, desired_slope: f32) -> f32 {
        let db_x = self.db_threshold + self.db_knee;
        let x = decibels_to_linear(db_x);
        let mut x2 = 1.0;
        let mut db_x2 = 0.0;
        if x >= self.linear_threshold {
            x2 = x * 1.001;
            db_x2 = linear_to_decibels(x2);
        }
        let mut min_k = 0.1f32;
        let mut max_k = 10000.0f32;
        let mut k = 5.0f32;
        let mut slope = 1.0f32;
        for _ in 0..15 {
            if x >= self.linear_threshold {
                let db_y = linear_to_decibels(self.knee_curve(x, k));
                let db_y2 = linear_to_decibels(self.knee_curve(x2, k));
                slope = (db_y2 - db_y) / (db_x2 - db_x);
            }
            if slope < desired_slope {
                max_k = k;
            } else {
                min_k = k;
            }
            k = (min_k * max_k).sqrt();
        }
        k
    }

    fn update_static_curve(&mut self, db_threshold: f32, db_knee: f32, ratio: f32) {
        self.db_threshold = db_threshold;
        self.linear_threshold = decibels_to_linear(db_threshold);
        self.db_knee = db_knee;
        self.ratio = ratio;
        self.slope = 1.0 / ratio;
        let k = self.k_at_slope(self.slope);
        self.db_knee_threshold = db_threshold + db_knee;
        self.knee_threshold = decibels_to_linear(self.db_knee_threshold);
        self.db_yknee_threshold = linear_to_decibels(self.knee_curve(self.knee_threshold, k));
        self.knee = k;
    }

    fn set_pre_delay_time(&mut self, pre_delay_time: f32) {
        let mut pre_delay_frames = (pre_delay_time * self.sample_rate) as usize;
        if pre_delay_frames > MAX_PRE_DELAY_FRAMES - 1 {
            pre_delay_frames = MAX_PRE_DELAY_FRAMES - 1;
        }
        if self.last_pre_delay_frames != pre_delay_frames {
            self.last_pre_delay_frames = pre_delay_frames;
            self.pre_delay_buffer = [0.0; MAX_PRE_DELAY_FRAMES];
            self.pre_delay_read_index = 0;
            self.pre_delay_write_index = pre_delay_frames;
        }
    }
}

fn ensure_finite(x: f32, default_value: f32) -> f32 {
    if x.is_finite() { x } else { default_value }
}

fn linear_to_decibels(linear: f32) -> f32 {
    20.0 * linear.log10()
}

fn decibels_to_linear(decibels: f32) -> f32 {
    10f32.powf(0.05 * decibels)
}

/// BiquadFilterNode(type=highpass, frequency=1000, Q=1dB) の RBJ 実装。
struct Highpass {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Highpass {
    fn new(frequency: f64, sample_rate: f64) -> Self {
        // WebAudio は highpass の Q を dB として扱う（既定値 1）。
        let q = 10f64.powf(1.0 / 20.0);
        let nyquist = sample_rate / 2.0;
        let frequency = frequency.min(nyquist).max(0.0);
        let w0 = std::f64::consts::TAU * frequency / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cos_w0) / 2.0 / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: (1.0 + cos_w0) / 2.0 / a0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(samples: Vec<f32>, rate: u32) -> AudioBuffer {
        AudioBuffer::new(samples, rate)
    }

    fn constant(len: usize, value: f32) -> Vec<f32> {
        vec![value; len]
    }

    #[test]
    fn reverse_only_reverses_selection() {
        let buffer = buffer(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0], 6);
        let processed = apply(Effect::Reverse, &buffer, 1.0 / 6.0, 4.0 / 6.0).unwrap();
        assert_eq!(processed.buffer.samples, vec![0.0, 3.0, 2.0, 1.0, 4.0, 5.0]);
        assert_eq!(processed.adjusted_trim_start, 1.0 / 6.0);
        assert_eq!(processed.adjusted_trim_end, 4.0 / 6.0);
    }

    #[test]
    fn fade_in_ramps_only_inside_selection() {
        let buffer = buffer(constant(1000, 1.0), 1000);
        let processed = apply(Effect::FadeIn, &buffer, 0.2, 0.4).unwrap();
        let s = &processed.buffer.samples;
        assert_eq!(s[0], 1.0);
        assert_eq!(s[199], 1.0);
        assert!((s[200] - 0.0).abs() < 1e-6);
        assert!((s[300] - 0.5).abs() < 1e-6);
        assert!((s[399] - 0.995).abs() < 1e-6);
        assert_eq!(s[400], 1.0);
        assert_eq!(s[999], 1.0);
        assert!((processed.adjusted_trim_start - 0.2).abs() < 1e-9);
        assert!((processed.adjusted_trim_end - 0.4).abs() < 1e-9);
    }

    #[test]
    fn fade_out_jumps_back_to_full_gain_at_end() {
        let buffer = buffer(constant(1000, 1.0), 1000);
        let processed = apply(Effect::FadeOut, &buffer, 0.2, 0.4).unwrap();
        let s = &processed.buffer.samples;
        assert_eq!(s[199], 1.0);
        assert!((s[200] - 1.0).abs() < 1e-6);
        assert!((s[300] - 0.5).abs() < 1e-6);
        assert!((s[399] - 0.005).abs() < 1e-6);
        // setValueAtTime(1, endSeconds) after the ramp
        assert_eq!(s[400], 1.0);
    }

    #[test]
    fn mute_has_one_millisecond_ramps() {
        // Chrome の MuteEffect 実測値（44100Hz、0.2..0.4 秒）。
        let buffer = buffer(constant(10_000, 1.0), 44_100);
        let processed = apply(Effect::Mute, &buffer, 0.2, 0.4).unwrap();
        let s = &processed.buffer.samples;
        assert_eq!(s[0], 1.0);
        assert!((s[1989] - 0.2494331).abs() < 1e-5);
        assert!((s[1990] - 0.22675735).abs() < 1e-5);
        assert!((s[1995] - 0.1133787).abs() < 1e-5);
        assert!((s[2000] - 0.0).abs() < 1e-6);
        assert!((s[3000] - 0.0).abs() < 1e-6);
        assert!((s[4000] - 0.0).abs() < 1e-6);
        assert!((s[4005] - 0.11337868).abs() < 1e-5);
        assert!((s[4010] - 0.22675736).abs() < 1e-5);
        assert!((s[9999] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn louder_uses_exponential_ramps() {
        // 期待値は Chrome の OfflineAudioContext で scratch-gui の VolumeEffect を
        // レンダリングした実測値（44100Hz、0.2..0.4 秒）。
        let buffer = buffer(constant(10_000, 1.0), 44_100);
        let processed = apply(Effect::Louder, &buffer, 0.2, 0.4).unwrap();
        let s = &processed.buffer.samples;
        assert_eq!(s[0], 1.0);
        assert!((s[1989] - 1.2430619).abs() < 1e-5);
        assert!((s[1990] - 1.2436911).abs() < 1e-5);
        assert!((s[1995] - 1.2468415).abs() < 1e-5);
        assert!((s[2000] - 1.25).abs() < 1e-6);
        assert!((s[3000] - 1.25).abs() < 1e-6);
        assert!((s[4000] - 1.25).abs() < 1e-6);
        assert!((s[4005] - 1.2468415).abs() < 1e-5);
        assert!((s[4010] - 1.2436911).abs() < 1e-5);
        assert_eq!(s[9999], 1.0);
    }

    #[test]
    fn softer_uses_075_gain() {
        let buffer = buffer(constant(100, 0.5), 1000);
        let processed = apply(Effect::Softer, &buffer, 0.0, 1.0).unwrap();
        assert!((processed.buffer.samples[50] - 0.375).abs() < 1e-6);
    }

    #[test]
    fn faster_adjusts_length_and_trims_like_scratch_gui() {
        // TurboWarp の実測値（44100Hz、trim 0.29915966..0.6）と同じ数値になること。
        let buffer = buffer(constant(44_100, 0.0), 44_100);
        let trim_start = 178.0 / 595.0;
        let processed = apply(Effect::Faster, &buffer, trim_start, 0.6).unwrap();
        assert_eq!(processed.buffer.samples.len(), 41_363);
        assert!(
            (processed.adjusted_trim_start - 0.318_956).abs() < 1e-5,
            "{}",
            processed.adjusted_trim_start
        );
        assert!(
            (processed.adjusted_trim_end - 0.573_531).abs() < 1e-5,
            "{}",
            processed.adjusted_trim_end
        );
    }

    #[test]
    fn slower_adjusts_length_like_scratch_gui() {
        let buffer = buffer(constant(1000, 0.0), 1000);
        let processed = apply(Effect::Slower, &buffer, 0.2, 0.6).unwrap();
        // affected 400, playbackRate 0.7937005 -> floor(503.97) = 503
        assert_eq!(processed.buffer.samples.len(), 600 + 503);
    }

    #[test]
    fn speed_effects_match_chromium_offline_render() {
        // Sample counts and FNV-style hashes of every float32 sample returned by
        // scratch-gui/src/lib/audio/audio-effects.js in Chromium 159.0.8154.6.
        // The sawtooth input exposes phase errors and end-of-buffer handling.
        let cases = [
            (
                44_100,
                44_100,
                0.2,
                0.6,
                [(40_460, 0xe7ba66d4), (48_685, 0x13128c64)],
            ),
            (
                1_003,
                22_050,
                0.0,
                1.0,
                [(796, 0xa857accf), (1_263, 0x9b4341b9)],
            ),
            (
                2_000,
                8_000,
                0.064,
                0.512,
                [(1_815, 0x9705c1bd), (2_232, 0x105ef5c7)],
            ),
            (2, 8_000, 0.0, 1.0, [(1, 0xfbd15d1f), (2, 0xa1baaaf2)]),
            (100, 8_000, 0.9, 0.99, [(98, 0x9a67974d), (102, 0x374bff1d)]),
            (
                4_400,
                22_050,
                0.37,
                1.0,
                [(3_828, 0xa2da6705), (5_120, 0x12cc3ce3)],
            ),
        ];
        for (len, rate, start, end, expected) in cases {
            let samples = (0..len)
                .map(|i| ((i * 671 % 1021) - 510) as f32 / 512.0)
                .collect();
            let buffer = buffer(samples, rate);
            for (effect, (length, hash)) in
                [Effect::Faster, Effect::Slower].into_iter().zip(expected)
            {
                let processed = apply(effect, &buffer, start, end).unwrap();
                let samples = processed.buffer.samples;
                assert_eq!(samples.len(), length, "{effect:?} {len}");
                let actual = samples.iter().fold(2166136261u32, |hash, sample| {
                    (hash ^ sample.to_bits()).wrapping_mul(16777619)
                });
                assert_eq!(actual, hash, "{effect:?} {len}");
            }
        }
    }

    #[test]
    fn echo_delay_feedback_and_tail() {
        // Chrome の OfflineAudioContext で scratch-gui の EchoEffect を
        // レンダリングした実測値（8000Hz、8000 サンプル、trim 0..0.5）。
        // コンプレッサのプリディレイ（0.006s = 48 サンプル）を含む。
        let buffer = buffer(constant(8000, 0.1), 8000);
        let processed = apply(Effect::Echo, &buffer, 0.0, 0.5).unwrap();
        let s = &processed.buffer.samples;
        assert_eq!(s.len(), 10_000); // max(8000, (0.5 + 0.75) * 8000)
        assert!((processed.adjusted_trim_end - 0.4).abs() < 1e-6);
        assert_eq!(s[0], 0.0);
        assert_eq!(s[47], 0.0);
        assert!((s[48] - 0.0006917999).abs() < 1e-8);
        assert!((s[49] - 0.0006940158).abs() < 1e-8);
        assert!((s[2000] - 0.09226039).abs() < 1e-7);
        assert!((s[4000] - 0.18686562).abs() < 1e-7);
        assert!((s[7999] - 0.13801360).abs() < 1e-7);
        assert!((s[8000] - 0.13801360).abs() < 1e-7);
        assert!((s[9999] - 0.009369976).abs() < 1e-7);
    }

    #[test]
    fn echo_feedback_adds_128_frame_webaudio_quantum_delay() {
        // Impulse at index 1000 @ 16000 Hz (0.25s = 4000 samples, pre-delay = 96 samples):
        // Direct peak: 1000 + 96 = 1096
        // 1st echo: 1096 + 4000 = 5096 (forward path, no +128)
        // 2nd echo: 5096 + 4128 = 9224 (feedback cycle +128)
        // 3rd echo: 9224 + 4128 = 13352 (feedback cycle +128)
        let mut samples = vec![0.0f32; 16_000];
        samples[1000] = 0.5;
        let buf = buffer(samples, 16_000);
        let processed = apply(Effect::Echo, &buf, 0.0, 1.0).unwrap();
        let s = &processed.buffer.samples;
        for &peak in &[1096usize, 5096, 9224, 13352] {
            assert!(
                s[peak].abs() > 0.01,
                "expected echo peak at {peak}, got {}",
                s[peak]
            );
            assert!(
                s[peak - 1].abs() < s[peak].abs() * 0.1,
                "peak at {peak} should be sharp (prev={})",
                s[peak - 1]
            );
        }
        // Verify no premature 2nd echo at 5096 + 4000 = 9096
        assert!(
            s[9096].abs() < 1e-4,
            "unexpected premature echo at 9096: {}",
            s[9096]
        );
    }

    #[test]
    fn echo_with_full_selection_keeps_length_and_adds_tail_only_when_needed() {
        let buffer = buffer(constant(2000, 0.1), 1000);
        let processed = apply(Effect::Echo, &buffer, 0.0, 0.9).unwrap();
        assert_eq!(processed.buffer.samples.len(), 2550); // (0.9 * 2 + 0.75) * 1000
        let full = apply(Effect::Echo, &buffer, 0.0, 0.5).unwrap();
        assert_eq!(full.buffer.samples.len(), 2000);
    }

    #[test]
    fn robot_matches_chrome_offline_render() {
        // Chrome の OfflineAudioContext で scratch-gui の RobotEffect を
        // レンダリングした実測値（44100Hz、4410 サンプル、trim 0.1..0.2）。
        let samples: Vec<f32> = (0..4410)
            .map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / 44100.0).sin() as f32 * 0.2)
            .collect();
        let buffer = buffer(samples, 44100);
        let processed = apply(Effect::Robot, &buffer, 0.1, 0.2).unwrap();
        let s = &processed.buffer.samples;
        assert_eq!(s.len(), 4410);
        assert!((processed.adjusted_trim_start - 0.1).abs() < 1e-9);
        assert!((processed.adjusted_trim_end - 0.2).abs() < 1e-9);
        let expected = [
            (0usize, 0.0f32),
            (1, 0.0125296647),
            (2, 0.025010105),
            (6, 0.073465921),
            (100, -0.0028494208),
            (1000, -0.050105926),
            (2000, -0.056222223),
            (3000, -0.082906239),
            (4409, -0.012529665),
        ];
        for (index, value) in expected {
            assert!(
                (s[index] - value).abs() < 1e-6,
                "index {index}: {} != {value}",
                s[index]
            );
        }
    }

    #[test]
    fn robot_passes_through_outside_selection() {
        let samples: Vec<f32> = (0..44_100)
            .map(|i| ((i as f32) * 0.001).sin() * 0.2)
            .collect();
        let buffer = buffer(samples, 44_100);
        let processed = apply(Effect::Robot, &buffer, 0.25, 0.75).unwrap();
        let s = &processed.buffer.samples;
        for n in [0usize, 1, 100, 1000, 11_000] {
            assert!(
                (s[n] - buffer.samples[n]).abs() < 1e-9,
                "n={n} {} {}",
                s[n],
                buffer.samples[n]
            );
        }
        // 選択範囲内では入力と異なる（リングモジュレートされる）
        let changed = (22_050..33_000).any(|n| (s[n] - buffer.samples[n]).abs() > 1e-4);
        assert!(changed);
        assert!(s.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    }

    #[test]
    fn effect_on_tiny_buffer_is_rejected() {
        let buffer = buffer(vec![0.5], 44100);
        assert!(apply(Effect::Reverse, &buffer, 0.0, 1.0).is_none());
    }

    #[test]
    fn effect_ids_round_trip() {
        for effect in [
            Effect::Robot,
            Effect::Reverse,
            Effect::Louder,
            Effect::Softer,
            Effect::Faster,
            Effect::Slower,
            Effect::Echo,
            Effect::FadeIn,
            Effect::FadeOut,
            Effect::Mute,
        ] {
            assert_eq!(Effect::from_id(effect.id()), Some(effect));
        }
    }
}
