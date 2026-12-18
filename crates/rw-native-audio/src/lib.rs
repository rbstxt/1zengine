//! Pure-Rust real-time audio engine implementing Scratch / TurboWarp `scratch-audio`
//! semantics for Native RustWarp.
//!
//! # Architecture
//! - [`decode`]: Pure-Rust WAV (PCM + Scratch IMA ADPCM) and MP3 decoding via `symphonia`
//!   (with built-in Scratch `ADPCMSoundDecoder` fallback).
//! - [`effects`]: Exact Scratch / TurboWarp volume, pitch (`2^(pitch / 120)`), and
//!   equal-power stereo panning (`cos`/`sin`) formulas.
//! - [`mixer`]: Zero-allocation real-time stereo mixer with linear resampling,
//!   wait-free voice completion tracking, and deterministic [`NativeAudioEngine::render_frames`]
//!   for offline/headless testing.
//! - [`AudioBackend`]: Thin platform trait implemented by [`NativeAudioEngine`].

#![forbid(unsafe_code)]

pub mod decode;
pub mod effects;
#[cfg(not(target_arch = "wasm32"))]
pub mod input;
pub mod mixer;
mod output;

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub use decode::{
    DEFAULT_SAMPLE_RATE, DecodeError, DecodedSound, decode_audio, decode_audio_or_empty,
};
pub use effects::{
    DECAY_DURATION_SECS, DECAY_WAIT_SECS, DEFAULT_EFFECT_VALUE, DEFAULT_VOLUME, LoudnessEstimator,
    MAX_PAN, MAX_PITCH, MAX_PITCH_UNLIMITED, MAX_VOLUME, MIN_PAN, MIN_PITCH, MIN_PITCH_UNLIMITED,
    MIN_VOLUME, SoundEffect, TargetAudioState, clamp_pan, clamp_pitch, clamp_volume, pan_to_gains,
    pitch_to_playback_rate, pitch_to_playback_rate_with_limits, volume_to_gain,
};
pub use mixer::{AudioMixer, MAX_VOICES, VoiceId};

use mixer::{CommandQueue, MixerCommand, TargetKey};
use output::AudioOutput;

/// Metadata returned when loading or registering a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundMetadata {
    /// Decoded sample rate in Hz.
    pub sample_rate: u32,
    /// Decoded channel count (`1` or `2`).
    pub channels: u16,
    /// Number of sample frames.
    pub frame_count: usize,
    /// Duration in seconds at `1.0x` playback rate.
    pub duration_secs: f64,
}

impl From<&DecodedSound> for SoundMetadata {
    fn from(sound: &DecodedSound) -> Self {
        Self {
            sample_rate: sound.sample_rate,
            channels: sound.channels,
            frame_count: sound.frame_count(),
            duration_secs: sound.duration_secs(),
        }
    }
}

/// Errors returned by [`AudioBackend`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// Failed to decode audio asset bytes.
    Decode(DecodeError),
    /// Referenced `sound_id` has not been loaded into the sound bank.
    UnknownSound(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode(err) => write!(f, "audio decode error: {err}"),
            Self::UnknownSound(id) => write!(f, "unknown sound id: '{id}'"),
        }
    }
}

impl std::error::Error for AudioError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Decode(err) => Some(err),
            Self::UnknownSound(_) => None,
        }
    }
}

impl From<DecodeError> for AudioError {
    fn from(err: DecodeError) -> Self {
        Self::Decode(err)
    }
}

/// Extensible microphone loudness provider hook for [`AudioBackend::get_loudness`].
pub trait LoudnessSource: Send + Sync {
    /// Return current loudness in `0.0..=100.0`, or `-1.0` when input is unavailable.
    fn loudness(&self) -> f32;
}

/// Default headless loudness source returning `0.0`.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadlessLoudness;

impl LoudnessSource for HeadlessLoudness {
    fn loudness(&self) -> f32 {
        0.0
    }
}

/// Platform-agnostic Scratch audio engine contract.
pub trait AudioBackend {
    /// Decode raw audio bytes (`.wav` PCM/IMA-ADPCM or `.mp3`) and store under `sound_id`.
    fn load_sound(
        &mut self,
        sound_id: &str,
        bytes: &[u8],
        format_hint: Option<&str>,
    ) -> Result<SoundMetadata, AudioError>;

    /// Register a pre-decoded sound buffer under `sound_id`.
    fn register_decoded_sound(&mut self, sound_id: &str, sound: DecodedSound) -> SoundMetadata;

    /// Remove a sound from the bank. Active voices keep their `Arc` until finished.
    fn unload_sound(&mut self, sound_id: &str) -> bool;

    /// Start playing `sound_id` for `target_id` and return its [`VoiceId`].
    fn play_sound(&mut self, sound_id: &str, target_id: &str) -> Result<VoiceId, AudioError>;

    /// Stop a single voice immediately.
    fn stop_voice(&mut self, voice_id: VoiceId);

    /// Stop all voices currently playing for `target_id`.
    fn stop_target_sounds(&mut self, target_id: &str);

    /// Stop all playing voices across all targets.
    fn stop_all_sounds(&mut self);

    /// Returns `true` if `voice_id` is still playing.
    fn is_voice_playing(&self, voice_id: VoiceId) -> bool;

    /// Drain IDs of voices that have completed (or been stopped) since the last poll.
    fn drain_completed_voices(&mut self) -> Vec<VoiceId>;

    /// Set a target's volume (`0.0..=100.0`, clamped).
    fn set_target_volume(&mut self, target_id: &str, volume: f32);

    /// Read a target's current clamped volume (`0.0..=100.0`).
    fn target_volume(&self, target_id: &str) -> f32;

    /// Set a target's sound effect (`Pitch` or `Pan`), clamped to Scratch ranges.
    fn set_target_effect(&mut self, target_id: &str, effect: SoundEffect, value: f32);

    /// Reset all sound effects (`Pitch`, `Pan`) on `target_id` to `0.0`.
    fn clear_target_effects(&mut self, target_id: &str);

    /// Set global mute state.
    fn set_muted(&mut self, muted: bool);

    /// Returns `true` when global output is muted.
    fn is_muted(&self) -> bool;

    /// Current microphone loudness in `0.0..=100.0` (`0.0` in headless mode).
    fn get_loudness(&self) -> f32;

    /// Output sample rate in Hz.
    fn sample_rate(&self) -> u32;
}

/// Real-time native Scratch/TurboWarp audio engine backed by `symphonia` + `cpal`.
///
/// Automatically falls back to silent headless mode if no audio output hardware exists.
pub struct NativeAudioEngine {
    output: AudioOutput,
    commands: Arc<CommandQueue>,
    mixer: Arc<Mutex<AudioMixer>>,
    sounds: HashMap<String, Arc<DecodedSound>>,
    target_keys: HashMap<String, TargetKey>,
    target_states: HashMap<TargetKey, TargetAudioState>,
    active_voices: HashMap<VoiceId, Arc<AtomicBool>>,
    voice_positions: HashMap<VoiceId, (Arc<AtomicU64>, u32)>,
    completion_callbacks: HashMap<VoiceId, Box<dyn FnOnce(VoiceId) + Send>>,
    next_voice_id: u64,
    muted: bool,
    misc_limits: bool,
    loudness: Arc<dyn LoudnessSource>,
}

impl NativeAudioEngine {
    /// Create a native audio engine using the default OS audio output device.
    ///
    /// Never panics if no audio device is available; transparently falls back to
    /// headless mode (e.g., on CI runners).
    pub fn new() -> Self {
        let commands = Arc::new(CommandQueue::new());
        let (output, mixer) = AudioOutput::open_default(commands.clone());
        Self::from_parts(output, commands, mixer)
    }

    /// Create a deterministic headless audio engine at `sample_rate` Hz without
    /// opening any OS audio device.
    pub fn new_headless(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1);
        let commands = Arc::new(CommandQueue::new());
        let output = AudioOutput::headless(rate);
        let mixer = Arc::new(Mutex::new(AudioMixer::new(rate)));
        Self::from_parts(output, commands, mixer)
    }

    fn from_parts(
        output: AudioOutput,
        commands: Arc<CommandQueue>,
        mixer: Arc<Mutex<AudioMixer>>,
    ) -> Self {
        Self {
            output,
            commands,
            mixer,
            sounds: HashMap::new(),
            target_keys: HashMap::new(),
            target_states: HashMap::new(),
            active_voices: HashMap::new(),
            voice_positions: HashMap::new(),
            completion_callbacks: HashMap::new(),
            next_voice_id: 1,
            muted: false,
            misc_limits: true,
            loudness: Arc::new(HeadlessLoudness),
        }
    }

    /// Returns `true` if a live hardware `cpal` output stream is running.
    pub fn is_hardware_active(&self) -> bool {
        self.output.is_hardware_active()
    }

    /// PCM shared by the VM's sound player and the native sound editor.
    pub fn decoded_sound(&self, sound_id: &str) -> Option<&DecodedSound> {
        self.sounds.get(sound_id).map(Arc::as_ref)
    }

    /// Configure TurboWarp's "Remove Miscellaneous Limits" mode (`false` expands pitch range
    /// to `-1000..=1000`; default `true` clamps to `-360..=360`).
    pub fn set_misc_limits(&mut self, enabled: bool) {
        self.misc_limits = enabled;
        if enabled {
            for state in self.target_states.values_mut() {
                state.pitch = clamp_pitch(state.pitch, true);
            }
        }
        self.commands.push(MixerCommand::SetMiscLimits(enabled));
    }

    /// Set master output volume multiplier (`0.0..=1.0`).
    pub fn set_master_volume(&mut self, gain: f32) {
        self.commands.push(MixerCommand::SetMasterVolume(gain));
    }

    /// Attach a custom microphone loudness provider.
    pub fn set_loudness_source(&mut self, source: Arc<dyn LoudnessSource>) {
        self.loudness = source;
    }

    /// Register a one-shot completion callback invoked by [`Self::drain_completed_voices`]
    /// once `voice_id` finishes or is stopped (useful for Scratch's `play sound ... until done`).
    pub fn on_voice_complete<F>(&mut self, voice_id: VoiceId, callback: F)
    where
        F: FnOnce(VoiceId) + Send + 'static,
    {
        if !self.is_voice_playing(voice_id) {
            callback(voice_id);
        } else {
            self.completion_callbacks
                .insert(voice_id, Box::new(callback));
        }
    }

    /// Deterministically drain pending commands and render interleaved stereo `f32` frames
    /// (`[L0, R0, L1, R1, ...]`).
    ///
    /// Intended for offline/headless rendering and deterministic unit tests.
    pub fn render_frames(&mut self, out_interleaved_stereo: &mut [f32]) {
        if let Ok(mut mixer) = self.mixer.lock() {
            self.commands.drain_blocking_into(&mut mixer);
            mixer.render_frames(out_interleaved_stereo);
        } else {
            out_interleaved_stereo.fill(0.0);
        }
    }

    /// 再生している音声の位置（秒）。終わった voice では `None`。
    pub fn voice_position_secs(&self, voice_id: VoiceId) -> Option<f64> {
        if !self.is_voice_playing(voice_id) {
            return None;
        }
        let (position, sample_rate) = self.voice_positions.get(&voice_id)?;
        let frames = f64::from_bits(position.load(Ordering::Acquire));
        Some(frames / f64::from((*sample_rate).max(1)))
    }

    /// 出力側の遅れ（秒）。取れない環境では 0。
    pub fn output_latency_secs(&self) -> f64 {
        self.output.latency_secs()
    }

    /// 曲の途中から再生する。`start_secs` はソースの先頭からの秒数。
    pub fn play_sound_from(
        &mut self,
        sound_id: &str,
        target_id: &str,
        start_secs: f64,
    ) -> Result<VoiceId, AudioError> {
        self.play_sound_inner(sound_id, target_id, start_secs, None)
    }

    /// 曲の途中から、長さを決めて再生する。
    pub fn play_sound_span(
        &mut self,
        sound_id: &str,
        target_id: &str,
        start_secs: f64,
        duration_secs: f64,
    ) -> Result<VoiceId, AudioError> {
        self.play_sound_inner(sound_id, target_id, start_secs, Some(duration_secs))
    }

    /// Get a copy of the cached target audio state (volume, pitch, pan).
    pub fn target_state(&self, target_id: &str) -> TargetAudioState {
        self.target_keys
            .get(target_id)
            .and_then(|k| self.target_states.get(k))
            .copied()
            .unwrap_or_default()
    }

    fn intern_target(&mut self, target_id: &str) -> TargetKey {
        if let Some(&key) = self.target_keys.get(target_id) {
            return key;
        }
        let key = TargetKey(self.target_keys.len());
        self.target_keys.insert(target_id.to_string(), key);
        self.target_states.insert(key, TargetAudioState::default());
        key
    }

    fn play_sound_inner(
        &mut self,
        sound_id: &str,
        target_id: &str,
        start_secs: f64,
        duration_secs: Option<f64>,
    ) -> Result<VoiceId, AudioError> {
        let sound = self
            .sounds
            .get(sound_id)
            .cloned()
            .ok_or_else(|| AudioError::UnknownSound(sound_id.to_string()))?;

        let target = self.intern_target(target_id);
        let voice_id = VoiceId(self.next_voice_id);
        self.next_voice_id = self.next_voice_id.wrapping_add(1).max(1);

        let active = Arc::new(AtomicBool::new(sound.frame_count() > 0));
        self.active_voices.insert(voice_id, active.clone());
        let sample_rate = sound.sample_rate;
        let start_position = if start_secs.is_finite() {
            start_secs.max(0.0) * f64::from(sample_rate)
        } else {
            0.0
        };
        let frames = sound.frame_count() as f64;
        let end_position = duration_secs
            .filter(|duration| duration.is_finite())
            .map_or(frames, |duration| {
                (start_position + duration * f64::from(sample_rate)).min(frames)
            });
        let position = Arc::new(AtomicU64::new(start_position.to_bits()));
        self.voice_positions
            .insert(voice_id, (position.clone(), sample_rate));

        self.commands.push(MixerCommand::Play {
            voice_id,
            target,
            sound,
            active,
            start_position,
            position,
            end_position,
        });

        Ok(voice_id)
    }
}

impl Default for NativeAudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioBackend for NativeAudioEngine {
    fn load_sound(
        &mut self,
        sound_id: &str,
        bytes: &[u8],
        format_hint: Option<&str>,
    ) -> Result<SoundMetadata, AudioError> {
        let decoded = decode_audio(bytes, format_hint)?;
        Ok(self.register_decoded_sound(sound_id, decoded))
    }

    fn register_decoded_sound(&mut self, sound_id: &str, sound: DecodedSound) -> SoundMetadata {
        let meta = SoundMetadata::from(&sound);
        self.sounds.insert(sound_id.to_string(), Arc::new(sound));
        meta
    }

    fn unload_sound(&mut self, sound_id: &str) -> bool {
        self.sounds.remove(sound_id).is_some()
    }

    fn play_sound(&mut self, sound_id: &str, target_id: &str) -> Result<VoiceId, AudioError> {
        self.play_sound_inner(sound_id, target_id, 0.0, None)
    }

    fn stop_voice(&mut self, voice_id: VoiceId) {
        if let Some(active) = self.active_voices.get(&voice_id) {
            active.store(false, Ordering::Release);
        }
        self.commands.push(MixerCommand::StopVoice(voice_id));
    }

    fn stop_target_sounds(&mut self, target_id: &str) {
        if let Some(&target) = self.target_keys.get(target_id) {
            self.commands.push(MixerCommand::StopTarget(target));
        }
    }

    fn stop_all_sounds(&mut self) {
        for active in self.active_voices.values() {
            active.store(false, Ordering::Release);
        }
        self.commands.push(MixerCommand::StopAll);
    }

    fn is_voice_playing(&self, voice_id: VoiceId) -> bool {
        self.active_voices
            .get(&voice_id)
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    fn drain_completed_voices(&mut self) -> Vec<VoiceId> {
        let mut completed = Vec::new();
        self.active_voices.retain(|&id, flag| {
            if flag.load(Ordering::Acquire) {
                true
            } else {
                completed.push(id);
                false
            }
        });
        self.voice_positions
            .retain(|id, _| self.active_voices.contains_key(id));
        completed.sort_unstable_by_key(|v| v.0);
        for &id in &completed {
            if let Some(cb) = self.completion_callbacks.remove(&id) {
                cb(id);
            }
        }
        completed
    }

    fn set_target_volume(&mut self, target_id: &str, volume: f32) {
        let clamped = clamp_volume(volume);
        let target = self.intern_target(target_id);
        if let Some(state) = self.target_states.get_mut(&target) {
            state.volume = clamped;
        }
        self.commands.push(MixerCommand::SetTargetVolume {
            target,
            volume: clamped,
        });
    }

    fn target_volume(&self, target_id: &str) -> f32 {
        self.target_state(target_id).volume
    }

    fn set_target_effect(&mut self, target_id: &str, effect: SoundEffect, value: f32) {
        let clamped = match effect {
            SoundEffect::Pitch => clamp_pitch(value, self.misc_limits),
            SoundEffect::Pan => clamp_pan(value),
        };
        let target = self.intern_target(target_id);
        if let Some(state) = self.target_states.get_mut(&target) {
            match effect {
                SoundEffect::Pitch => state.pitch = clamped,
                SoundEffect::Pan => state.pan = clamped,
            }
        }
        self.commands.push(MixerCommand::SetTargetEffect {
            target,
            effect,
            value: clamped,
        });
    }

    fn clear_target_effects(&mut self, target_id: &str) {
        let target = self.intern_target(target_id);
        if let Some(state) = self.target_states.get_mut(&target) {
            state.pitch = DEFAULT_EFFECT_VALUE;
            state.pan = DEFAULT_EFFECT_VALUE;
        }
        self.commands.push(MixerCommand::ClearTargetEffects(target));
    }

    fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        self.commands.push(MixerCommand::SetMuted(muted));
    }

    fn is_muted(&self) -> bool {
        self.muted
    }

    fn get_loudness(&self) -> f32 {
        let val = self.loudness.loudness();
        if val.is_finite() {
            val.clamp(-1.0, 100.0)
        } else {
            0.0
        }
    }

    fn sample_rate(&self) -> u32 {
        self.output.sample_rate()
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_1_SQRT_2;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Build a valid 16-bit PCM WAV byte buffer from normalized `f32` samples.
    fn make_pcm16_wav(sample_rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
        let data_bytes = (samples.len() * 2) as u32;
        let riff_size = 36 + data_bytes;
        let byte_rate = sample_rate * u32::from(channels) * 2;
        let block_align = channels * 2;

        let mut out = Vec::with_capacity((44 + data_bytes) as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// Build a minimal valid Scratch-style mono 4-bit IMA ADPCM WAV fixture.
    fn make_ima_adpcm_wav(
        sample_rate: u32,
        predictor: i16,
        step_index: u8,
        nibbles: &[u8],
    ) -> Vec<u8> {
        let block_size = 4 + nibbles.len();
        let samples_per_block = (1 + nibbles.len() * 2) as u16;
        let data_bytes = block_size as u32;
        let fmt_size = 20u32;
        let riff_size = 4 + (8 + fmt_size) + (8 + data_bytes);

        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&fmt_size.to_le_bytes());
        out.extend_from_slice(&0x0011u16.to_le_bytes()); // IMA ADPCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&(sample_rate / 2).to_le_bytes()); // avg bytes/sec
        out.extend_from_slice(&(block_size as u16).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes()); // bits per sample
        out.extend_from_slice(&2u16.to_le_bytes()); // extra size
        out.extend_from_slice(&samples_per_block.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        out.extend_from_slice(&predictor.to_le_bytes());
        out.push(step_index);
        out.push(0);
        out.extend_from_slice(nibbles);
        out
    }

    /// Build a valid minimal MPEG-1 Layer III (MP3) stream: 3 frames at 44.1kHz, 32kbps, mono.
    /// Each frame is 104 bytes (`floor(144 * 32000 / 44100)`) and decodes to 1152 PCM samples.
    fn make_valid_mp3_fixture(num_frames: usize) -> Vec<u8> {
        let mut frame = [0u8; 104];
        // Sync(11)=0x7FF, MPEG1(11), Layer3(01), no-CRC(1) => 0xFF, 0xFB
        // Bitrate 32kbps(0001), 44100Hz(00), pad(0), priv(0) => 0x10
        // Mono(11), mode_ext(00), copy(0), orig(1), emph(00) => 0xC4
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x10;
        frame[3] = 0xC4;

        let mut out = Vec::with_capacity(num_frames * frame.len());
        for _ in 0..num_frames {
            out.extend_from_slice(&frame);
        }
        out
    }

    #[test]
    fn decode_wav_pcm16_mono_and_stereo() {
        let mono_src = vec![0.0, 0.5, -0.5, 1.0, -1.0];
        let wav = make_pcm16_wav(22_050, 1, &mono_src);
        let decoded = decode_audio(&wav, Some("wav")).expect("PCM WAV should decode");
        assert_eq!(decoded.sample_rate, 22_050);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.frame_count(), 5);
        assert!((decoded.samples[1] - 0.5).abs() < 0.001);
        assert!((decoded.samples[2] + 0.5).abs() < 0.001);

        let stereo_src = vec![0.25, -0.25, 0.75, -0.75];
        let wav_st = make_pcm16_wav(44_100, 2, &stereo_src);
        let decoded_st = decode_audio(&wav_st, Some("wav")).expect("Stereo PCM WAV should decode");
        assert_eq!(decoded_st.sample_rate, 44_100);
        assert_eq!(decoded_st.channels, 2);
        assert_eq!(decoded_st.frame_count(), 2);
        assert!((decoded_st.samples[0] - 0.25).abs() < 0.001);
        assert!((decoded_st.samples[1] + 0.25).abs() < 0.001);
    }

    #[test]
    fn decode_wav_ima_adpcm() {
        let wav = make_ima_adpcm_wav(22_050, 16384, 10, &[0x00, 0x12, 0x34, 0x88]);
        let decoded = decode_audio(&wav, Some("wav")).expect("IMA ADPCM WAV should decode");
        assert_eq!(decoded.sample_rate, 22_050);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.frame_count(), 9);
        assert!((decoded.samples[0] - 0.5).abs() < 0.001);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn decode_mp3_valid_frames() {
        let mp3 = make_valid_mp3_fixture(3);
        let decoded = decode_audio(&mp3, Some("mp3")).expect("MP3 frames should decode");
        assert_eq!(decoded.sample_rate, 44_100);
        assert_eq!(decoded.channels, 1);
        // 3 MPEG-1 Layer III frames = 3 * 1152 samples (minus optional encoder delay).
        assert!(decoded.frame_count() >= 1152);
    }

    #[test]
    fn pitch_plus_120_is_double_speed_half_duration() {
        assert!((pitch_to_playback_rate(120.0) - 2.0).abs() < 1e-12);

        let mut engine = NativeAudioEngine::new_headless(44_100);
        // 1000-frame constant tone at 44100 Hz.
        engine.register_decoded_sound("beep", DecodedSound::from_mono(44_100, vec![1.0; 1000]));
        engine.set_target_effect("sprite1", SoundEffect::Pitch, 120.0);
        let voice = engine.play_sound("beep", "sprite1").unwrap();

        // After 499 frames, voice should still be playing.
        let mut buf = vec![0.0_f32; 499 * 2];
        engine.render_frames(&mut buf);
        assert!(engine.is_voice_playing(voice));
        assert!(buf[0].abs() > 0.5);

        // On frame 500, voice completes (exact half duration of 1000 frames).
        let mut one = vec![0.0_f32; 2];
        engine.render_frames(&mut one);
        assert!(!engine.is_voice_playing(voice));
        assert!(one[0].abs() > 0.5);

        // Next frame is silence.
        engine.render_frames(&mut one);
        assert_eq!(one, vec![0.0, 0.0]);
    }

    #[test]
    fn pitch_minus_120_is_half_speed_double_duration() {
        assert!((pitch_to_playback_rate(-120.0) - 0.5).abs() < 1e-12);

        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("beep", DecodedSound::from_mono(44_100, vec![1.0; 500]));
        engine.set_target_effect("sprite1", SoundEffect::Pitch, -120.0);
        let voice = engine.play_sound("beep", "sprite1").unwrap();

        // At 0.5x speed, 500 source frames last 1000 output frames.
        let mut buf = vec![0.0_f32; 999 * 2];
        engine.render_frames(&mut buf);
        assert!(engine.is_voice_playing(voice));

        let mut one = vec![0.0_f32; 2];
        engine.render_frames(&mut one);
        assert!(!engine.is_voice_playing(voice));
        assert!(one[0].abs() > 0.5);
    }

    #[test]
    fn pitch_and_volume_clamping_rules() {
        assert_eq!(clamp_pitch(999.0, true), 360.0);
        assert_eq!(clamp_pitch(-999.0, true), -360.0);
        assert_eq!(clamp_pitch(1500.0, false), 1000.0);
        assert_eq!(clamp_pitch(-1500.0, false), -1000.0);
        assert_eq!(clamp_volume(150.0), 100.0);
        assert_eq!(clamp_volume(-20.0), 0.0);
        assert_eq!(clamp_pan(200.0), 100.0);
        assert_eq!(clamp_pan(-200.0), -100.0);
    }

    #[test]
    fn pan_minus_100_is_pure_left() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("dc", DecodedSound::from_mono(44_100, vec![1.0; 64]));
        engine.set_target_effect("sprite1", SoundEffect::Pan, -100.0);
        engine.play_sound("dc", "sprite1").unwrap();

        let mut out = vec![0.0_f32; 16 * 2];
        engine.render_frames(&mut out);
        for &[left, right] in out.as_chunks::<2>().0 {
            assert!((left - 1.0).abs() < 1e-6, "left={left}");
            assert!(right.abs() < 1e-6, "right={right}");
        }
    }

    #[test]
    fn pan_plus_100_is_pure_right() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("dc", DecodedSound::from_mono(44_100, vec![1.0; 64]));
        engine.set_target_effect("sprite1", SoundEffect::Pan, 100.0);
        engine.play_sound("dc", "sprite1").unwrap();

        let mut out = vec![0.0_f32; 16 * 2];
        engine.render_frames(&mut out);
        for &[left, right] in out.as_chunks::<2>().0 {
            assert!(left.abs() < 1e-6, "left={left}");
            assert!((right - 1.0).abs() < 1e-6, "right={right}");
        }
    }

    #[test]
    fn pan_zero_is_equal_power_sqrt_half() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("dc", DecodedSound::from_mono(44_100, vec![1.0; 64]));
        engine.set_target_effect("sprite1", SoundEffect::Pan, 0.0);
        engine.play_sound("dc", "sprite1").unwrap();

        let mut out = vec![0.0_f32; 16 * 2];
        engine.render_frames(&mut out);
        for &[left, right] in out.as_chunks::<2>().0 {
            assert!((left - FRAC_1_SQRT_2).abs() < 1e-6, "left={left}");
            assert!((right - FRAC_1_SQRT_2).abs() < 1e-6, "right={right}");
        }
    }

    #[test]
    fn volume_50_is_half_amplitude_and_mute_silences() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("dc", DecodedSound::from_mono(44_100, vec![1.0; 128]));
        engine.set_target_volume("sprite1", 50.0);
        assert_eq!(engine.target_volume("sprite1"), 50.0);
        engine.play_sound("dc", "sprite1").unwrap();

        let mut out = vec![0.0_f32; 8 * 2];
        engine.render_frames(&mut out);
        let expected = 0.5 * FRAC_1_SQRT_2;
        assert!((out[0] - expected).abs() < 1e-6);
        assert!((out[1] - expected).abs() < 1e-6);

        engine.set_muted(true);
        assert!(engine.is_muted());
        engine.render_frames(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn stop_target_sounds_isolates_targets() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("tone_a", DecodedSound::from_mono(44_100, vec![0.5; 256]));
        engine.register_decoded_sound("tone_b", DecodedSound::from_mono(44_100, vec![0.25; 256]));

        // Put target A on left, target B on right so we can verify both channels independently.
        engine.set_target_effect("target_a", SoundEffect::Pan, -100.0);
        engine.set_target_effect("target_b", SoundEffect::Pan, 100.0);

        let va = engine.play_sound("tone_a", "target_a").unwrap();
        let vb = engine.play_sound("tone_b", "target_b").unwrap();

        let mut out = vec![0.0_f32; 8 * 2];
        engine.render_frames(&mut out);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!((out[1] - 0.25).abs() < 1e-6);

        // Stop only target_a; target_b must continue playing on the right channel.
        engine.stop_target_sounds("target_a");
        engine.render_frames(&mut out);
        assert!(!engine.is_voice_playing(va));
        assert!(engine.is_voice_playing(vb));
        assert!(out[0].abs() < 1e-6);
        assert!((out[1] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn stop_all_sounds_stops_every_voice() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("dc", DecodedSound::from_mono(44_100, vec![1.0; 256]));

        let v1 = engine.play_sound("dc", "s1").unwrap();
        let v2 = engine.play_sound("dc", "s2").unwrap();

        let mut out = vec![0.0_f32; 4 * 2];
        engine.render_frames(&mut out);
        assert!(engine.is_voice_playing(v1));
        assert!(engine.is_voice_playing(v2));

        engine.stop_all_sounds();
        engine.render_frames(&mut out);
        assert!(!engine.is_voice_playing(v1));
        assert!(!engine.is_voice_playing(v2));
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn voice_completion_tracking_and_callback() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("short", DecodedSound::from_mono(44_100, vec![0.5; 10]));

        let voice = engine.play_sound("short", "stage").unwrap();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_clone = fired.clone();
        engine.on_voice_complete(voice, move |id| {
            assert_eq!(id, voice);
            fired_clone.fetch_add(1, Ordering::SeqCst);
        });

        let mut buf = vec![0.0_f32; 5 * 2];
        engine.render_frames(&mut buf);
        assert!(engine.is_voice_playing(voice));
        assert!(engine.drain_completed_voices().is_empty());
        assert_eq!(fired.load(Ordering::SeqCst), 0);

        engine.render_frames(&mut buf);
        assert!(!engine.is_voice_playing(voice));
        let done = engine.drain_completed_voices();
        assert_eq!(done, vec![voice]);
        assert_eq!(fired.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn clear_target_effects_resets_pitch_and_pan() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        engine.register_decoded_sound("dc", DecodedSound::from_mono(44_100, vec![1.0; 64]));
        engine.set_target_effect("sprite", SoundEffect::Pitch, 120.0);
        engine.set_target_effect("sprite", SoundEffect::Pan, -100.0);
        engine.clear_target_effects("sprite");

        let state = engine.target_state("sprite");
        assert_eq!(state.pitch, 0.0);
        assert_eq!(state.pan, 0.0);

        engine.play_sound("dc", "sprite").unwrap();
        let mut out = vec![0.0_f32; 4 * 2];
        engine.render_frames(&mut out);
        assert!((out[0] - FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((out[1] - FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn headless_engine_and_loudness_do_not_panic() {
        let mut engine = NativeAudioEngine::new_headless(48_000);
        assert!(!engine.is_hardware_active());
        assert_eq!(engine.sample_rate(), 48_000);
        assert_eq!(engine.get_loudness(), 0.0);

        // Unknown sound returns structured error rather than panicking.
        assert_eq!(
            engine.play_sound("missing", "stage"),
            Err(AudioError::UnknownSound("missing".to_string()))
        );

        // LoudnessEstimator formula sanity check.
        let mut est = LoudnessEstimator::new();
        assert_eq!(est.process_samples(&[0.0; 128]), 0.0);
        assert!(est.process_samples(&[0.5; 128]) > 50.0);

        // NativeAudioEngine::new() must also never panic even on headless runners.
        let default_engine = NativeAudioEngine::new();
        assert!(default_engine.sample_rate() > 0);
        assert_eq!(default_engine.get_loudness(), 0.0);
    }

    #[test]
    fn resampling_interpolates_across_sample_rates() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        // Linear ramp [0.0, 1.0] at half the mixer sample rate (22_050 Hz).
        // At 44_100 Hz output, sample 0 -> 0.0, sample 1 -> 0.5 (interpolated), sample 2 -> 1.0.
        engine.register_decoded_sound("ramp", DecodedSound::from_mono(22_050, vec![0.0, 1.0]));
        engine.set_target_effect("s", SoundEffect::Pan, -100.0);
        let voice = engine.play_sound("ramp", "s").unwrap();

        let mut out = vec![0.0_f32; 4 * 2];
        engine.render_frames(&mut out);
        assert!((out[0] - 0.0).abs() < 1e-6);
        assert!((out[2] - 0.5).abs() < 1e-6);
        assert!((out[4] - 1.0).abs() < 1e-6);
        assert!((out[6] - 1.0).abs() < 1e-6);
        assert!(!engine.is_voice_playing(voice));
    }

    #[test]
    fn load_sound_metadata_and_stop_single_voice() {
        let mut engine = NativeAudioEngine::new_headless(44_100);
        let wav = make_pcm16_wav(44_100, 1, &vec![0.5; 200]);
        let meta = engine
            .load_sound("meow", &wav, Some("wav"))
            .expect("WAV load should succeed");
        assert_eq!(meta.sample_rate, 44_100);
        assert_eq!(meta.channels, 1);
        assert_eq!(meta.frame_count, 200);

        let v1 = engine.play_sound("meow", "cat").unwrap();
        let v2 = engine.play_sound("meow", "cat").unwrap();

        let mut buf = vec![0.0_f32; 4 * 2];
        engine.render_frames(&mut buf);
        assert!(engine.is_voice_playing(v1));
        assert!(engine.is_voice_playing(v2));

        engine.stop_voice(v1);
        engine.render_frames(&mut buf);
        assert!(!engine.is_voice_playing(v1));
        assert!(engine.is_voice_playing(v2));
    }
}
