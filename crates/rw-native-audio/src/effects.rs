//! Scratch / TurboWarp audio effects math and clamping rules.
//!
//! Every constant and formula in this module is copied from TurboWarp's
//! `reference/scratch-audio` and `reference/scratch-vm`.

use std::f64::consts::FRAC_PI_2;

/// Default target volume in Scratch (`100%`).
// scratch-audio src/effects/VolumeEffect.js:11-13
pub const DEFAULT_VOLUME: f32 = 100.0;

/// Minimum clamped volume in Scratch.
// scratch-vm src/blocks/scratch3_sound.js:345
pub const MIN_VOLUME: f32 = 0.0;

/// Maximum clamped volume in Scratch.
// scratch-vm src/blocks/scratch3_sound.js:345
pub const MAX_VOLUME: f32 = 100.0;

/// Default value for sound effects (`pitch` and `pan`).
// scratch-audio src/effects/Effect.js:38-40
// scratch-vm src/blocks/scratch3_sound.js:52-55
pub const DEFAULT_EFFECT_VALUE: f32 = 0.0;

/// Minimum pitch effect value with standard Scratch limits (-3 octaves).
// scratch-vm src/blocks/scratch3_sound.js:88
pub const MIN_PITCH: f32 = -360.0;

/// Maximum pitch effect value with standard Scratch limits (+3 octaves).
// scratch-vm src/blocks/scratch3_sound.js:88
pub const MAX_PITCH: f32 = 360.0;

/// Minimum pitch effect value when TurboWarp's "Remove Miscellaneous Limits" is enabled.
// scratch-vm src/blocks/scratch3_sound.js:97
pub const MIN_PITCH_UNLIMITED: f32 = -1000.0;

/// Maximum pitch effect value when TurboWarp's "Remove Miscellaneous Limits" is enabled.
// scratch-vm src/blocks/scratch3_sound.js:97
pub const MAX_PITCH_UNLIMITED: f32 = 1000.0;

/// Minimum pan effect value (100% left).
// scratch-vm src/blocks/scratch3_sound.js:89
pub const MIN_PAN: f32 = -100.0;

/// Maximum pan effect value (100% right).
// scratch-vm src/blocks/scratch3_sound.js:89
pub const MAX_PAN: f32 = 100.0;

/// Pitch effect units per semitone (10 units = 1 semitone, 120 units = 1 octave).
// scratch-audio src/effects/PitchEffect.js:97-99
pub const PITCH_UNITS_PER_SEMITONE: f64 = 10.0;

/// Semitones per octave.
// scratch-audio src/effects/PitchEffect.js:99
pub const SEMITONES_PER_OCTAVE: f64 = 12.0;

/// Pitch effect units per octave (`10 * 12 = 120`).
// scratch-audio src/effects/PitchEffect.js:97-99
pub const PITCH_UNITS_PER_OCTAVE: f64 = PITCH_UNITS_PER_SEMITONE * SEMITONES_PER_OCTAVE;

/// Parameter transition decay duration in seconds (25ms).
// scratch-audio src/AudioEngine.js:123-125
pub const DECAY_DURATION_SECS: f64 = 0.025;

/// Delay before parameter decay in seconds (50ms).
// scratch-audio src/AudioEngine.js:134-136
pub const DECAY_WAIT_SECS: f64 = 0.05;

/// Scratch sound effect types.
// scratch-audio src/AudioEngine.js:103-108
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundEffect {
    /// Pitch shift via playback rate (`-360..=360`, 10 units = 1 semitone, 120 = 1 octave).
    Pitch,
    /// Left/right equal-power stereo panning (`-100..=100`).
    Pan,
}

/// Clamp a volume percentage into Scratch's `[0.0, 100.0]` range.
/// Non-finite inputs (`NaN`) map to `0.0` (matching JS `MathUtil.clamp` / `Cast.toNumber`).
// scratch-vm src/blocks/scratch3_sound.js:345
#[inline]
pub fn clamp_volume(volume: f32) -> f32 {
    if !volume.is_finite() {
        return MIN_VOLUME;
    }
    volume.clamp(MIN_VOLUME, MAX_VOLUME)
}

/// Convert a Scratch volume (`0.0..=100.0`) to a linear gain factor (`0.0..=1.0`).
// scratch-audio src/effects/VolumeEffect.js:46
#[inline]
pub fn volume_to_gain(volume: f32) -> f32 {
    clamp_volume(volume) / 100.0
}

/// Clamp a pitch effect value to Scratch's standard `[-360.0, 360.0]` range
/// (or TurboWarp's `[-1000.0, 1000.0]` when `misc_limits` is `false`).
// scratch-vm src/blocks/scratch3_sound.js:86-102
#[inline]
pub fn clamp_pitch(pitch: f32, misc_limits: bool) -> f32 {
    if !pitch.is_finite() {
        return DEFAULT_EFFECT_VALUE;
    }
    if misc_limits {
        pitch.clamp(MIN_PITCH, MAX_PITCH)
    } else {
        pitch.clamp(MIN_PITCH_UNLIMITED, MAX_PITCH_UNLIMITED)
    }
}

/// Compute playback rate multiplier from a Scratch pitch effect value.
///
/// A change of `10` corresponds to 1 semitone and `120` corresponds to 1 octave:
/// `ratio = 2^((pitch / 10) / 12) = 2^(pitch / 120)`.
// scratch-audio src/effects/PitchEffect.js:96-100
#[inline]
pub fn pitch_to_playback_rate(pitch: f32) -> f64 {
    let clamped = clamp_pitch(pitch, true) as f64;
    let interval = clamped / PITCH_UNITS_PER_SEMITONE;
    2.0_f64.powf(interval / SEMITONES_PER_OCTAVE)
}

/// Compute playback rate multiplier with configurable TurboWarp `misc_limits`.
// scratch-audio src/effects/PitchEffect.js:96-100
// scratch-vm src/blocks/scratch3_sound.js:88,97
#[inline]
pub fn pitch_to_playback_rate_with_limits(pitch: f32, misc_limits: bool) -> f64 {
    let clamped = clamp_pitch(pitch, misc_limits) as f64;
    let interval = clamped / PITCH_UNITS_PER_SEMITONE;
    2.0_f64.powf(interval / SEMITONES_PER_OCTAVE)
}

/// Clamp a pan effect value into Scratch's `[-100.0, 100.0]` range.
// scratch-vm src/blocks/scratch3_sound.js:89,100
#[inline]
pub fn clamp_pan(pan: f32) -> f32 {
    if !pan.is_finite() {
        return DEFAULT_EFFECT_VALUE;
    }
    pan.clamp(MIN_PAN, MAX_PAN)
}

/// Compute equal-power stereo panning gains `(left_gain, right_gain)` for a Scratch pan value.
///
/// Maps `pan` in `[-100, 100]` to `p = (pan + 100) / 200` in `[0, 1]`, then:
/// - `left_gain  = cos(p * PI / 2)`
/// - `right_gain = sin(p * PI / 2)`
///
/// Boundary values `-100` and `+100` snap cleanly to `(1.0, 0.0)` and `(0.0, 1.0)`
/// to avoid IEEE-754 `cos(PI / 2) ≈ 6.12e-17` leakage.
// scratch-audio src/effects/PanEffect.js:61-67
#[inline]
pub fn pan_to_gains(pan: f32) -> (f32, f32) {
    let clamped = clamp_pan(pan) as f64;
    let p = (clamped + 100.0) / 200.0;
    if p <= 0.0 {
        return (1.0, 0.0);
    }
    if p >= 1.0 {
        return (0.0, 1.0);
    }
    let angle = p * FRAC_PI_2;
    (angle.cos() as f32, angle.sin() as f32)
}

/// Per-target sound state (volume and sound effects).
#[derive(Clone, Copy, Debug)]
pub struct TargetAudioState {
    /// Target volume in `0.0..=100.0`.
    pub volume: f32,
    /// Pitch effect in `-360.0..=360.0` (or `-1000.0..=1000.0` without misc limits).
    pub pitch: f32,
    /// Pan effect in `-100.0..=100.0`.
    pub pan: f32,
}

impl Default for TargetAudioState {
    fn default() -> Self {
        Self {
            volume: DEFAULT_VOLUME,
            pitch: DEFAULT_EFFECT_VALUE,
            pan: DEFAULT_EFFECT_VALUE,
        }
    }
}

/// Loudness estimator matching Scratch's microphone RMS + decay smoothing + scaling.
// scratch-audio src/Loudness.js:55-74
#[derive(Clone, Debug, Default)]
pub struct LoudnessEstimator {
    last_rms: f64,
}

impl LoudnessEstimator {
    /// Create a new loudness estimator initialized to silence.
    pub fn new() -> Self {
        Self { last_rms: 0.0 }
    }

    /// Update the estimator with a window of normalized `[-1.0, 1.0]` samples and
    /// return the Scratch loudness value in `0.0..=100.0`.
    // scratch-audio src/Loudness.js:55-74
    pub fn process_samples(&mut self, samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum_sq: f64 = samples
            .iter()
            .map(|&s| {
                let v = s as f64;
                v * v
            })
            .sum();
        let mut rms = (sum_sq / samples.len() as f64).sqrt();
        // Smooth descending values (scratch-audio src/Loudness.js:62-65)
        if self.last_rms > 0.0 {
            rms = rms.max(self.last_rms * 0.6);
        }
        self.last_rms = rms;

        // Scale sensitivity for quieter sounds (scratch-audio src/Loudness.js:68-74)
        rms *= 1.63;
        rms = rms.sqrt();
        rms = (rms * 100.0).round();
        rms.min(100.0) as f32
    }
}
