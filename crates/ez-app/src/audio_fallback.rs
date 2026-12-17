//! ブラウザーや ez-audio が読めない古いScratchのWAVを、Rust側の復号で補う。

use ez_audio::AudioClip;

/// インターリーブPCMを ez-audio の平面PCMへ写す。
pub fn clip_from_interleaved(
    sample_rate: u32,
    channels: u16,
    samples: &[f32],
) -> Result<AudioClip, String> {
    let channels = usize::from(channels.max(1)).min(2);
    let frames = samples.len() / channels;
    let mut planar = vec![Vec::with_capacity(frames); channels];
    for frame in samples.chunks_exact(channels).take(frames) {
        for (target, sample) in planar.iter_mut().zip(frame.iter()) {
            target.push(*sample);
        }
    }
    AudioClip::new(sample_rate, planar).map_err(|error| error.to_string())
}

/// Scratchの古いIMA ADPCMなどを rw-native-audio の復号器で読む。
pub fn decode_legacy_clip(bytes: &[u8], extension: Option<&str>) -> Result<AudioClip, String> {
    let decoded = rw_native_audio::decode_audio(bytes, extension)
        .map_err(|error| format!("Could not decode the Scratch sound: {error}"))?;
    clip_from_interleaved(
        decoded.sample_rate,
        decoded.channels,
        decoded.samples.as_ref(),
    )
}

/// まず ez-audio で読み、対応していないWAVだけ rw-native-audio へ退避する。
#[cfg(not(target_arch = "wasm32"))]
pub fn decode_clip(bytes: &[u8], extension: Option<&str>) -> Result<AudioClip, String> {
    match ez_audio::decode_audio(bytes, extension) {
        Ok(clip) => Ok(clip),
        Err(error) => {
            decode_legacy_clip(bytes, extension).map_err(|fallback| format!("{error}. {fallback}"))
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn buffer_from_clip(
    context: &web_sys::AudioContext,
    clip: &AudioClip,
) -> Result<web_sys::AudioBuffer, String> {
    let frames = clip.frame_count().max(1).min(u32::MAX as usize) as u32;
    let buffer = context
        .create_buffer(
            clip.channel_count() as u32,
            frames,
            clip.sample_rate().max(1) as f32,
        )
        .map_err(|error| format!("Could not prepare the decoded sound: {error:?}"))?;
    for channel in 0..clip.channel_count() {
        if let Some(samples) = clip.channel(channel) {
            buffer
                .copy_to_channel(samples, channel as i32)
                .map_err(|error| format!("Could not copy the decoded sound: {error:?}"))?;
        }
    }
    Ok(buffer)
}

#[cfg(target_arch = "wasm32")]
pub fn decode_legacy_buffer(
    context: &web_sys::AudioContext,
    bytes: &[u8],
    extension: Option<&str>,
) -> Result<web_sys::AudioBuffer, String> {
    let clip = decode_legacy_clip(bytes, extension)?;
    buffer_from_clip(context, &clip)
}
