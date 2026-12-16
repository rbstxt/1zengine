//! Pure-Rust audio decoding for WAV (PCM + Scratch IMA ADPCM) and MP3.
//!
//! On native targets, decoding uses `symphonia` (pure Rust, zero C/system codec dependencies)
//! with a built-in fallback port of Scratch's `ADPCMSoundDecoder.js` for legacy Scratch 1.4/2.0
//! IMA ADPCM WAV files whose RIFF headers may be non-standard.
//!
//! Portions of the IMA ADPCM decoder are ported from Scratch's `scratch-audio`
//! (`src/ADPCMSoundDecoder.js`), copyright MIT / Scratch Foundation, licensed GPL-3.0-only
//! in RustWarp.

use std::fmt;
use std::sync::Arc;

/// Default fallback sample rate when creating an empty sound buffer.
pub const DEFAULT_SAMPLE_RATE: u32 = 44_100;

/// Immutable decoded PCM audio buffer shared across voices via `Arc`.
#[derive(Clone, Debug)]
pub struct DecodedSound {
    /// Sample rate in Hz (e.g., 22050, 44100, 48000).
    pub sample_rate: u32,
    /// Number of audio channels (`1` for mono, `2` for stereo).
    pub channels: u16,
    /// Interleaved normalized `f32` PCM samples in `[-1.0, 1.0]`.
    pub samples: Arc<[f32]>,
}

impl DecodedSound {
    /// Create a decoded sound from interleaved samples.
    pub fn new(sample_rate: u32, channels: u16, samples: Vec<f32>) -> Self {
        let channels = channels.max(1);
        Self {
            sample_rate: sample_rate.max(1),
            channels,
            samples: Arc::from(samples.into_boxed_slice()),
        }
    }

    /// Create a mono decoded sound.
    pub fn from_mono(sample_rate: u32, samples: Vec<f32>) -> Self {
        Self::new(sample_rate, 1, samples)
    }

    /// Create a stereo interleaved decoded sound.
    pub fn from_stereo(sample_rate: u32, interleaved_samples: Vec<f32>) -> Self {
        Self::new(sample_rate, 2, interleaved_samples)
    }

    /// Create a 1-sample silent buffer matching `scratch-audio`'s `_emptySound()`.
    // scratch-audio src/AudioEngine.js:196-198
    pub fn empty(sample_rate: u32) -> Self {
        Self::from_mono(sample_rate.max(1), vec![0.0])
    }

    /// Number of sample frames (`samples.len() / channels`).
    #[inline]
    pub fn frame_count(&self) -> usize {
        let ch = usize::from(self.channels.max(1));
        self.samples.len() / ch
    }

    /// Duration of this sound in seconds at playback rate `1.0`.
    #[inline]
    pub fn duration_secs(&self) -> f64 {
        self.frame_count() as f64 / self.sample_rate as f64
    }
}

/// Errors produced during audio decoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// Input byte slice was empty.
    EmptyInput,
    /// Container or codec format is unsupported or unrecognized.
    UnsupportedFormat(String),
    /// Decoding failed due to malformed or corrupt audio data.
    DecodeFailed(String),
    /// Codec requires native `symphonia` support which is omitted on `wasm32`.
    UnsupportedOnWasm,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "audio input is empty"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported audio format: {msg}"),
            Self::DecodeFailed(msg) => write!(f, "audio decode failed: {msg}"),
            Self::UnsupportedOnWasm => {
                write!(f, "codec decoding is not enabled on wasm32 targets")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

/// Decode raw audio bytes (WAV PCM, WAV IMA ADPCM, or MP3) into a [`DecodedSound`].
///
/// `format_hint` is an optional file extension hint such as `"wav"` or `"mp3"`.
pub fn decode_audio(bytes: &[u8], format_hint: Option<&str>) -> Result<DecodedSound, DecodeError> {
    if bytes.is_empty() {
        return Err(DecodeError::EmptyInput);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        match decode_with_symphonia(bytes, format_hint) {
            Ok(sound) => Ok(sound),
            Err(symphonia_err) => {
                // Scratch fallback: if primary decoder fails on a RIFF/WAVE buffer,
                // try Scratch's legacy mono IMA ADPCM decoder (and simple PCM fallback).
                // scratch-audio src/AudioEngine.js:166-181
                if is_riff_wave(bytes) {
                    if let Ok(sound) = decode_scratch_adpcm_wav(bytes) {
                        return Ok(sound);
                    }
                    if let Ok(sound) = decode_pcm_wav_fallback(bytes) {
                        return Ok(sound);
                    }
                }
                Err(symphonia_err)
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = format_hint;
        if is_riff_wave(bytes) {
            if let Ok(sound) = decode_pcm_wav_fallback(bytes) {
                return Ok(sound);
            }
            if let Ok(sound) = decode_scratch_adpcm_wav(bytes) {
                return Ok(sound);
            }
        }
        Err(DecodeError::UnsupportedOnWasm)
    }
}

/// Decode audio bytes, returning Scratch's 1-sample silent sound if input is empty or corrupt,
/// matching `scratch-audio`'s `_decodeSound` graceful fallback behavior.
// scratch-audio src/AudioEngine.js:168-181
pub fn decode_audio_or_empty(
    bytes: &[u8],
    format_hint: Option<&str>,
    fallback_sample_rate: u32,
) -> DecodedSound {
    match decode_audio(bytes, format_hint) {
        Ok(sound) if sound.frame_count() > 0 => sound,
        Ok(_) => DecodedSound::empty(fallback_sample_rate),
        Err(err) => {
            log::warn!("[rw-native-audio] audio decode fallback to empty buffer: {err}");
            DecodedSound::empty(fallback_sample_rate)
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_with_symphonia(
    bytes: &[u8],
    format_hint: Option<&str>,
) -> Result<DecodedSound, DecodeError> {
    use std::io::Cursor;
    use symphonia::core::audio::sample::Sample;
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let cursor = Cursor::new(bytes.to_vec());
    let mss = MediaSourceStream::new(Box::new(cursor), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = format_hint {
        let cleaned = ext.trim_start_matches('.');
        if !cleaned.is_empty() {
            hint.with_extension(cleaned);
        }
    }

    let fmt_opts = FormatOptions::default();
    let meta_opts = MetadataOptions::default();

    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, fmt_opts, meta_opts)
        .map_err(|e| DecodeError::UnsupportedFormat(e.to_string()))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| DecodeError::UnsupportedFormat("no audio track found".to_string()))?;

    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| DecodeError::UnsupportedFormat("missing audio codec params".to_string()))?;

    let mut sample_rate = audio_params.sample_rate.unwrap_or(DEFAULT_SAMPLE_RATE);
    let mut source_channels = audio_params
        .channels
        .as_ref()
        .map(|c| c.count())
        .unwrap_or(1)
        .max(1);

    let dec_opts = AudioDecoderOptions::default();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(audio_params, &dec_opts)
        .map_err(|e| DecodeError::UnsupportedFormat(e.to_string()))?;

    let mut out_samples: Vec<f32> = Vec::new();
    let mut packet_buf: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(err) => return Err(DecodeError::DecodeFailed(err.to_string())),
        };

        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(audio_buf) => {
                let spec = audio_buf.spec();
                sample_rate = spec.rate();
                source_channels = spec.channels().count().max(1);

                let count = audio_buf.samples_interleaved();
                if count == 0 {
                    continue;
                }

                packet_buf.resize(count, f32::MID);
                audio_buf.copy_to_slice_interleaved(&mut packet_buf);

                if source_channels <= 2 {
                    out_samples.extend_from_slice(&packet_buf);
                } else {
                    // Fold >2 channels down to stereo (first two channels) so the mixer
                    // always operates on mono (1) or stereo (2) buffers.
                    for frame in packet_buf.chunks_exact(source_channels) {
                        out_samples.push(frame[0]);
                        out_samples.push(frame[1]);
                    }
                }
            }
            Err(SymphoniaError::DecodeError(msg)) => {
                log::debug!("[rw-native-audio] skipping corrupt audio packet: {msg}");
            }
            Err(SymphoniaError::IoError(_)) => break,
            Err(err) => return Err(DecodeError::DecodeFailed(err.to_string())),
        }
    }

    if out_samples.is_empty() {
        return Err(DecodeError::DecodeFailed(
            "decoded stream produced zero audio samples".to_string(),
        ));
    }

    let out_channels = source_channels.min(2) as u16;
    Ok(DecodedSound::new(sample_rate, out_channels, out_samples))
}

#[inline]
fn is_riff_wave(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

fn find_wav_chunk<'a>(bytes: &'a [u8], target: &[u8; 4]) -> Option<&'a [u8]> {
    if !is_riff_wave(bytes) {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = pos.saturating_add(size).min(bytes.len());
        if id == target {
            return Some(&bytes[pos..end]);
        }
        // WAV chunks are padded to even byte boundaries.
        pos = pos.saturating_add(size + (size & 1));
    }
    None
}

/// Pure-Rust PCM WAV fallback decoder (supports 8-bit unsigned, 16-bit signed LE,
/// and 32-bit IEEE float PCM in mono/stereo).
pub fn decode_pcm_wav_fallback(bytes: &[u8]) -> Result<DecodedSound, DecodeError> {
    let fmt = find_wav_chunk(bytes, b"fmt ")
        .ok_or_else(|| DecodeError::UnsupportedFormat("missing WAV fmt chunk".to_string()))?;
    if fmt.len() < 16 {
        return Err(DecodeError::DecodeFailed(
            "WAV fmt chunk too short".to_string(),
        ));
    }

    let audio_format = u16::from_le_bytes([fmt[0], fmt[1]]);
    let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
    let sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
    let bits_per_sample = u16::from_le_bytes([fmt[14], fmt[15]]);

    if channels == 0 || sample_rate == 0 {
        return Err(DecodeError::DecodeFailed(
            "invalid WAV channel count or sample rate".to_string(),
        ));
    }

    let data = find_wav_chunk(bytes, b"data")
        .ok_or_else(|| DecodeError::UnsupportedFormat("missing WAV data chunk".to_string()))?;

    let mut samples = Vec::new();
    match (audio_format, bits_per_sample) {
        // PCM 8-bit unsigned
        (1, 8) => {
            samples.reserve(data.len());
            for &b in data {
                samples.push((b as f32 - 128.0) / 128.0);
            }
        }
        // PCM 16-bit signed little-endian
        (1, 16) => {
            samples.reserve(data.len() / 2);
            for &chunk in data.as_chunks::<2>().0 {
                let s = i16::from_le_bytes(chunk);
                samples.push(s as f32 / 32768.0);
            }
        }
        // IEEE Float 32-bit little-endian
        (3, 32) => {
            samples.reserve(data.len() / 4);
            for &chunk in data.as_chunks::<4>().0 {
                samples.push(f32::from_le_bytes(chunk));
            }
        }
        _ => {
            return Err(DecodeError::UnsupportedFormat(format!(
                "unsupported WAV format={audio_format}, bits={bits_per_sample}"
            )));
        }
    }

    if samples.is_empty() {
        return Err(DecodeError::DecodeFailed("empty WAV data".to_string()));
    }

    let out_channels = if channels <= 2 {
        channels
    } else {
        let ch = usize::from(channels);
        let mut stereo = Vec::with_capacity((samples.len() / ch) * 2);
        for frame in samples.chunks_exact(ch) {
            stereo.push(frame[0]);
            stereo.push(frame[1]);
        }
        samples = stereo;
        2
    };

    Ok(DecodedSound::new(sample_rate, out_channels, samples))
}

// scratch-audio src/ADPCMSoundDecoder.js:8-15
const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

// scratch-audio src/ADPCMSoundDecoder.js:21-24
const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// Pure-Rust port of Scratch's mono 4-bit IMA ADPCM WAV decoder (`ADPCMSoundDecoder.js`).
// scratch-audio src/ADPCMSoundDecoder.js:94-245
pub fn decode_scratch_adpcm_wav(bytes: &[u8]) -> Result<DecodedSound, DecodeError> {
    let fmt = find_wav_chunk(bytes, b"fmt ")
        .ok_or_else(|| DecodeError::UnsupportedFormat("missing ADPCM fmt chunk".to_string()))?;
    if fmt.len() < 20 {
        return Err(DecodeError::DecodeFailed(
            "ADPCM fmt chunk too short".to_string(),
        ));
    }

    let encoding = u16::from_le_bytes([fmt[0], fmt[1]]);
    let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
    let sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
    let block_align = u16::from_le_bytes([fmt[12], fmt[13]]) as usize;
    let samples_per_block = u16::from_le_bytes([fmt[18], fmt[19]]) as usize;

    // 0x0011 = Microsoft/Intel IMA ADPCM
    if encoding != 0x0011 || channels != 1 || sample_rate == 0 {
        return Err(DecodeError::UnsupportedFormat(format!(
            "not mono IMA ADPCM (encoding=0x{encoding:04x}, channels={channels})"
        )));
    }

    let block_size = if samples_per_block >= 1 {
        ((samples_per_block - 1) / 2) + 4
    } else {
        block_align
    };
    if block_size <= 4 {
        return Err(DecodeError::DecodeFailed(
            "invalid ADPCM block size".to_string(),
        ));
    }

    let data = find_wav_chunk(bytes, b"data")
        .ok_or_else(|| DecodeError::UnsupportedFormat("missing ADPCM data chunk".to_string()))?;
    if data.len() < 4 {
        return Err(DecodeError::DecodeFailed(
            "ADPCM data chunk too short".to_string(),
        ));
    }

    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= data.len() {
        let block_end = (pos + block_size).min(data.len());
        let mut sample = i16::from_le_bytes([data[pos], data[pos + 1]]) as i32;
        let mut index = (data[pos + 2] as i32).min(88);
        pos += 4; // header: i16 predictor, u8 step index, u8 reserved

        out.push(sample as f32 / 32768.0);

        while pos < block_end {
            let byte = data[pos];
            pos += 1;

            for nibble in [byte & 0x0F, (byte >> 4) & 0x0F] {
                let code = nibble as usize;
                let step = IMA_STEP_TABLE[index as usize];
                let mut delta = step >> 3;
                if (code & 4) != 0 {
                    delta += step;
                }
                if (code & 2) != 0 {
                    delta += step >> 1;
                }
                if (code & 1) != 0 {
                    delta += step >> 2;
                }
                if (code & 8) != 0 {
                    delta = -delta;
                }
                sample = (sample + delta).clamp(-32768, 32767);
                index = (index + IMA_INDEX_TABLE[code]).clamp(0, 88);
                out.push(sample as f32 / 32768.0);
            }
        }
    }

    if out.is_empty() {
        return Err(DecodeError::DecodeFailed(
            "ADPCM stream produced zero samples".to_string(),
        ));
    }

    Ok(DecodedSound::from_mono(sample_rate, out))
}
