//! Zero-allocation real-time stereo audio mixer with linear resampling,
//! per-target volume/pitch/pan effects, voice lifecycle tracking, and
//! deterministic offline rendering (`render_frames`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::decode::DecodedSound;
use crate::effects::{
    SoundEffect, TargetAudioState, clamp_pan, clamp_pitch, clamp_volume, pan_to_gains,
    pitch_to_playback_rate_with_limits, volume_to_gain,
};

/// Maximum simultaneous voices mixed on the audio thread (pre-allocated).
pub const MAX_VOICES: usize = 64;

/// Initial pre-allocated target slot capacity (no allocations for the first 256 sprites/clones).
pub const INITIAL_TARGET_SLOTS: usize = 256;

/// Pre-allocated command queue capacity between control thread and audio thread.
pub const COMMAND_QUEUE_CAPACITY: usize = 512;

/// Unique identifier for a playing sound voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u64);

/// Compact integer key identifying a Scratch target/sprite inside the real-time mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TargetKey(pub usize);

/// Commands sent from the control thread to the real-time audio mixer.
#[derive(Debug)]
pub(crate) enum MixerCommand {
    Play {
        voice_id: VoiceId,
        target: TargetKey,
        sound: Arc<DecodedSound>,
        active: Arc<AtomicBool>,
        /// 再生を始める位置（ソースのフレーム）。
        start_position: f64,
        /// 最後に出力した位置。UI 側の時計が読む。
        position: Arc<AtomicU64>,
        /// 再生を終える位置（ソースのフレーム）。
        end_position: f64,
    },
    StopVoice(VoiceId),
    StopTarget(TargetKey),
    StopAll,
    SetTargetVolume {
        target: TargetKey,
        volume: f32,
    },
    SetTargetEffect {
        target: TargetKey,
        effect: SoundEffect,
        value: f32,
    },
    ClearTargetEffects(TargetKey),
    SetMuted(bool),
    SetMasterVolume(f32),
    SetMiscLimits(bool),
}

/// Bounded command queue bridging the control thread and real-time audio callback.
pub(crate) struct CommandQueue {
    queue: Mutex<VecDeque<MixerCommand>>,
}

impl CommandQueue {
    pub(crate) fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::with_capacity(COMMAND_QUEUE_CAPACITY)),
        }
    }

    /// Push a command from the control thread.
    pub(crate) fn push(&self, cmd: MixerCommand) {
        if let Ok(mut q) = self.queue.lock() {
            q.push_back(cmd);
        }
    }

    /// Non-blocking drain for the real-time audio thread (`try_lock`, zero allocation).
    #[cfg(all(not(target_arch = "wasm32"), feature = "hardware-output"))]
    pub(crate) fn try_drain_into(&self, mixer: &mut AudioMixer) {
        if let Ok(mut q) = self.queue.try_lock() {
            while let Some(cmd) = q.pop_front() {
                mixer.apply_command(cmd);
            }
        }
    }

    /// Blocking drain for deterministic offline `render_frames` calls.
    pub(crate) fn drain_blocking_into(&self, mixer: &mut AudioMixer) {
        if let Ok(mut q) = self.queue.lock() {
            while let Some(cmd) = q.pop_front() {
                mixer.apply_command(cmd);
            }
        }
    }
}

#[derive(Debug)]
struct Voice {
    id: VoiceId,
    target: TargetKey,
    sound: Arc<DecodedSound>,
    /// Current playback frame position in source sample space.
    position: f64,
    /// Wait-free active flag shared with the control thread (`true` while playing).
    active: Arc<AtomicBool>,
    /// `position` を UI スレッドへ伝えるためのビット列。
    position_shared: Arc<AtomicU64>,
    /// この位置に着いたら終わる（ソースのフレーム）。
    end_position: f64,
    /// Monotonic sequence number for oldest-voice stealing when `MAX_VOICES` is full.
    seq: u64,
}

/// Real-time stereo mixer state.
///
/// All voice slots and target state slots are pre-allocated up front so
/// [`AudioMixer::render_frames`] performs **zero heap allocations**.
pub struct AudioMixer {
    output_sample_rate: u32,
    voices: Vec<Option<Voice>>,
    targets: Vec<TargetAudioState>,
    muted: bool,
    master_volume: f32,
    misc_limits: bool,
    next_seq: u64,
}

impl AudioMixer {
    /// Create a new stereo mixer configured for `output_sample_rate` Hz.
    pub fn new(output_sample_rate: u32) -> Self {
        let mut voices = Vec::with_capacity(MAX_VOICES);
        voices.resize_with(MAX_VOICES, || None);

        let targets = vec![TargetAudioState::default(); INITIAL_TARGET_SLOTS];

        Self {
            output_sample_rate: output_sample_rate.max(1),
            voices,
            targets,
            muted: false,
            master_volume: 1.0,
            misc_limits: true,
            next_seq: 0,
        }
    }

    /// Output sample rate in Hz.
    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.output_sample_rate
    }

    /// Count of currently active voices.
    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.is_some()).count()
    }

    /// Ensure the target state table can index `target.0` (only grows if > `INITIAL_TARGET_SLOTS`).
    #[inline]
    fn target_state_mut(&mut self, target: TargetKey) -> &mut TargetAudioState {
        if target.0 >= self.targets.len() {
            self.targets.resize(target.0 + 1, TargetAudioState::default());
        }
        &mut self.targets[target.0]
    }

    #[inline]
    fn target_state(&self, target: TargetKey) -> TargetAudioState {
        self.targets
            .get(target.0)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn apply_command(&mut self, cmd: MixerCommand) {
        match cmd {
            MixerCommand::Play {
                voice_id,
                target,
                sound,
                active,
                start_position,
                position,
                end_position,
            } => {
                let frames = sound.frame_count() as f64;
                let start_position = if start_position.is_finite() {
                    start_position.clamp(0.0, frames)
                } else {
                    0.0
                };
                let end_position = if end_position.is_finite() {
                    end_position.clamp(0.0, frames)
                } else {
                    frames
                };
                if sound.frame_count() == 0 || start_position >= end_position {
                    active.store(false, Ordering::Release);
                    position.store(end_position.to_bits(), Ordering::Release);
                    return;
                }
                self.next_seq = self.next_seq.wrapping_add(1);
                position.store(start_position.to_bits(), Ordering::Release);
                let voice = Voice {
                    id: voice_id,
                    target,
                    sound,
                    position: start_position,
                    active,
                    position_shared: position,
                    end_position,
                    seq: self.next_seq,
                };
                self.insert_voice(voice);
            }
            MixerCommand::StopVoice(voice_id) => {
                for slot in &mut self.voices {
                    if let Some(voice) = slot
                        && voice.id == voice_id
                    {
                        voice.active.store(false, Ordering::Release);
                        *slot = None;
                        break;
                    }
                }
            }
            MixerCommand::StopTarget(target) => {
                for slot in &mut self.voices {
                    if let Some(voice) = slot
                        && voice.target == target
                    {
                        voice.active.store(false, Ordering::Release);
                        *slot = None;
                    }
                }
            }
            MixerCommand::StopAll => {
                for slot in &mut self.voices {
                    if let Some(voice) = slot.take() {
                        voice.active.store(false, Ordering::Release);
                    }
                }
            }
            MixerCommand::SetTargetVolume { target, volume } => {
                self.target_state_mut(target).volume = clamp_volume(volume);
            }
            MixerCommand::SetTargetEffect {
                target,
                effect,
                value,
            } => {
                let misc_limits = self.misc_limits;
                let state = self.target_state_mut(target);
                match effect {
                    SoundEffect::Pitch => state.pitch = clamp_pitch(value, misc_limits),
                    SoundEffect::Pan => state.pan = clamp_pan(value),
                }
            }
            MixerCommand::ClearTargetEffects(target) => {
                let state = self.target_state_mut(target);
                state.pitch = 0.0;
                state.pan = 0.0;
            }
            MixerCommand::SetMuted(muted) => {
                self.muted = muted;
            }
            MixerCommand::SetMasterVolume(gain) => {
                self.master_volume = if gain.is_finite() {
                    gain.clamp(0.0, 1.0)
                } else {
                    0.0
                };
            }
            MixerCommand::SetMiscLimits(enabled) => {
                self.misc_limits = enabled;
                if enabled {
                    for target in &mut self.targets {
                        target.pitch = clamp_pitch(target.pitch, true);
                    }
                }
            }
        }
    }

    fn insert_voice(&mut self, voice: Voice) {
        if let Some(empty_slot) = self.voices.iter_mut().find(|slot| slot.is_none()) {
            *empty_slot = Some(voice);
            return;
        }
        // Voice pool full: steal the oldest voice without allocating.
        let mut oldest_idx = 0usize;
        let mut oldest_seq = u64::MAX;
        for (idx, slot) in self.voices.iter().enumerate() {
            if let Some(v) = slot
                && v.seq < oldest_seq
            {
                oldest_seq = v.seq;
                oldest_idx = idx;
            }
        }
        if let Some(evicted) = self.voices[oldest_idx].replace(voice) {
            evicted.active.store(false, Ordering::Release);
        }
    }

    /// Deterministically render interleaved stereo `f32` frames (`[L0, R0, L1, R1, ...]`).
    ///
    /// Performs **zero heap allocations**. Safe to invoke directly from a real-time
    /// audio callback or from deterministic headless unit tests.
    pub fn render_frames(&mut self, out_interleaved_stereo: &mut [f32]) {
        out_interleaved_stereo.fill(0.0);

        let frame_count = out_interleaved_stereo.len() / 2;
        if frame_count == 0 {
            return;
        }

        let master_gain = if self.muted { 0.0 } else { self.master_volume };
        let out_rate = self.output_sample_rate as f64;
        let misc_limits = self.misc_limits;

        for slot in &mut self.voices {
            let Some(voice) = slot.as_mut() else {
                continue;
            };

            let src_frames = voice.sound.frame_count();
            if src_frames == 0 {
                voice.active.store(false, Ordering::Release);
                *slot = None;
                continue;
            }

            let target = self
                .targets
                .get(voice.target.0)
                .copied()
                .unwrap_or_default();

            let pitch_rate = pitch_to_playback_rate_with_limits(target.pitch, misc_limits);
            let step = (voice.sound.sample_rate as f64 / out_rate) * pitch_rate;
            let volume_gain = volume_to_gain(target.volume) * master_gain;
            let (pan_l, pan_r) = pan_to_gains(target.pan);
            let stereo_pan_mix = (target.pan.abs() / 100.0).clamp(0.0, 1.0);

            let samples = &voice.sound.samples;
            let channels = usize::from(voice.sound.channels.max(1));
            let last_frame = src_frames - 1;
            let end_frames = voice.end_position.min(src_frames as f64);

            let mut finished = false;
            for frame_i in 0..frame_count {
                if voice.position >= end_frames {
                    finished = true;
                    break;
                }

                let idx0 = voice.position as usize;
                let idx1 = (idx0 + 1).min(last_frame);
                let frac = (voice.position - idx0 as f64) as f32;

                let (sig_l, sig_r) = if channels == 1 {
                    let s0 = samples[idx0];
                    let s1 = samples[idx1];
                    let s = s0 + (s1 - s0) * frac;
                    (s, s)
                } else {
                    let base0 = idx0 * channels;
                    let base1 = idx1 * channels;
                    let l0 = samples[base0];
                    let r0 = samples[base0 + 1];
                    let l1 = samples[base1];
                    let r1 = samples[base1 + 1];
                    let in_l = l0 + (l1 - l0) * frac;
                    let in_r = r0 + (r1 - r0) * frac;

                    // Preserve full stereo image at pan == 0, and smoothly fold to mono
                    // as |pan| approaches 100 so neither channel is lost when hard-panned.
                    let mono = 0.5 * (in_l + in_r);
                    let sl = in_l + (mono - in_l) * stereo_pan_mix;
                    let sr = in_r + (mono - in_r) * stereo_pan_mix;
                    (sl, sr)
                };

                let out_idx = frame_i * 2;
                out_interleaved_stereo[out_idx] += sig_l * pan_l * volume_gain;
                out_interleaved_stereo[out_idx + 1] += sig_r * pan_r * volume_gain;

                voice.position += step;
                if voice.position >= end_frames {
                    finished = true;
                    break;
                }
            }

            voice
                .position_shared
                .store(voice.position.to_bits(), Ordering::Release);
            if finished {
                voice.active.store(false, Ordering::Release);
                *slot = None;
            }
        }

        // Clamp final mix to valid DAC range [-1.0, 1.0].
        for sample in out_interleaved_stereo.iter_mut() {
            *sample = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
    }

    /// Return the current target audio state (mainly for diagnostics/tests).
    #[allow(dead_code)]
    pub(crate) fn inspect_target(&self, target: TargetKey) -> TargetAudioState {
        self.target_state(target)
    }
}
