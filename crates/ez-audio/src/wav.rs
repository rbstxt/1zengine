use crate::resample::{SincResampler, resampled_len};
use crate::{AudioClip, AudioError};

/// 窓付きsincで1チャンネルを別のサンプルレートへ変換する。
pub fn resample_channel(
    samples: &[f32],
    source_rate: u32,
    target_rate: u32,
) -> Result<Vec<f32>, AudioError> {
    if source_rate == 0 || target_rate == 0 {
        return Err(AudioError::InvalidOperation(
            "サンプルレートが0です".to_owned(),
        ));
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    if source_rate == target_rate {
        return Ok(samples.to_vec());
    }
    let len = resampled_len(samples.len(), source_rate, target_rate)?;
    let resampler = SincResampler::new(f64::from(source_rate) / f64::from(target_rate), len)?;
    Ok(resampler.resample(samples))
}

fn encode_pcm16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    (sample.clamp(-1.0, 1.0) * 32768.0)
        .round()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// 16bit PCMのWAVへする。チャンネル数は入力のまま、`target_sample_rate` を付けると変換する。
pub fn encode_wav16(
    clip: &AudioClip,
    target_sample_rate: Option<u32>,
) -> Result<Vec<u8>, AudioError> {
    let source_rate = clip.sample_rate();
    let sample_rate = target_sample_rate.unwrap_or(source_rate);
    if sample_rate == 0 {
        return Err(AudioError::EncodeFailed("サンプルレートが0です".to_owned()));
    }
    let source_frames = clip.frame_count();
    let frames = if sample_rate == source_rate {
        source_frames
    } else {
        resampled_len(source_frames, source_rate, sample_rate)
            .map_err(|error| AudioError::EncodeFailed(error.to_string()))?
    };
    let channels = clip.channel_count();
    let data_len = frames
        .checked_mul(channels)
        .and_then(|len| len.checked_mul(2))
        .ok_or_else(|| AudioError::EncodeFailed("WAVが大きすぎます".to_owned()))?;
    if data_len > u32::MAX as usize - 36 || data_len > usize::MAX - 44 {
        return Err(AudioError::EncodeFailed("WAVが大きすぎます".to_owned()));
    }

    let converted_channels = if sample_rate == source_rate {
        None
    } else {
        let resampler = SincResampler::new(f64::from(source_rate) / f64::from(sample_rate), frames)
            .map_err(|error| AudioError::EncodeFailed(error.to_string()))?;
        Some(
            clip.channels()
                .iter()
                .map(|channel| resampler.resample(channel))
                .collect::<Vec<_>>(),
        )
    };
    let channels_data = converted_channels.as_deref().unwrap_or(clip.channels());

    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    let byte_rate = sample_rate
        .checked_mul(channels as u32 * 2)
        .ok_or_else(|| AudioError::EncodeFailed("サンプルレートが大きすぎます".to_owned()))?;
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&(channels as u16 * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());

    for frame in 0..frames {
        for channel in channels_data {
            let sample = channel.get(frame).copied().unwrap_or(0.0);
            out.extend_from_slice(&encode_pcm16(sample).to_le_bytes());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode_audio;

    #[test]
    fn wav16_roundtrip_keeps_every_sample() {
        let left = [-32768, -12345, -1, 0, 1, 12345, 32767];
        let right = [32767, 1, 0, -1, -12345, -32768, 1000];
        let channels = vec![
            left.iter().map(|v| *v as f32 / 32768.0).collect(),
            right.iter().map(|v| *v as f32 / 32768.0).collect(),
        ];
        let clip = AudioClip::new(48_000, channels).unwrap();
        let wav = encode_wav16(&clip, None).unwrap();
        let decoded = decode_audio(&wav, Some("wav")).unwrap();
        for (channel, expected) in [left, right].iter().enumerate() {
            for (frame, expected) in expected.iter().enumerate() {
                let actual = decoded.channel(channel).unwrap()[frame];
                assert_eq!(actual, *expected as f32 / 32768.0);
            }
        }
    }

    fn sine(frames: usize, cycles_per_frame: f64) -> Vec<f32> {
        (0..frames)
            .map(|frame| {
                (2.0 * std::f64::consts::PI * cycles_per_frame * frame as f64).sin() as f32
            })
            .collect()
    }

    fn fitted_amplitude(samples: &[f32], cycles_per_frame: f64) -> f64 {
        let start = samples.len() / 4;
        let end = samples.len() * 3 / 4;
        let mut ss = 0.0f64;
        let mut sc = 0.0f64;
        let mut cc = 0.0f64;
        let mut ys = 0.0f64;
        let mut yc = 0.0f64;
        for (frame, &sample) in samples.iter().enumerate().take(end).skip(start) {
            let phase = 2.0 * std::f64::consts::PI * cycles_per_frame * frame as f64;
            let s = phase.sin();
            let c = phase.cos();
            let y = f64::from(sample);
            ss += s * s;
            sc += s * c;
            cc += c * c;
            ys += y * s;
            yc += y * c;
        }
        let det = ss * cc - sc * sc;
        let a = (ys * cc - yc * sc) / det;
        let b = (yc * ss - ys * sc) / det;
        a.hypot(b)
    }

    fn central_rms(samples: &[f32]) -> f64 {
        let start = samples.len() / 4;
        let end = samples.len() * 3 / 4;
        let power = samples[start..end]
            .iter()
            .map(|sample| f64::from(*sample) * f64::from(*sample))
            .sum::<f64>()
            / (end - start) as f64;
        power.sqrt()
    }

    #[test]
    fn sinc_resampling_keeps_low_frequency_and_blocks_alias() {
        let input = sine(8_192, 0.1);
        let output = resample_channel(&input, 48_000, 24_000).unwrap();
        let amplitude = fitted_amplitude(&output, 0.2);
        let db_error = (20.0 * amplitude.log10()).abs();
        assert!(db_error < 0.1, "低い音の誤差が{db_error}dBあります");

        let input = sine(8_192, 0.4);
        let output = resample_channel(&input, 48_000, 24_000).unwrap();
        let aliased = fitted_amplitude(&output, 0.2);
        assert!(aliased < 0.001, "折り返しの振幅が{aliased}あります");
        assert!(
            central_rms(&output) < 0.001,
            "折り返しを含む出力が大きすぎます"
        );
    }

    #[test]
    fn sinc_resampling_does_not_move_impulses() {
        let mut input = vec![0.0; 1_024];
        input[512] = 1.0;
        let output = resample_channel(&input, 48_000, 24_000).unwrap();
        let mut peak = 0;
        for (index, sample) in output.iter().enumerate() {
            if *sample > output[peak] {
                peak = index;
            }
        }
        assert_eq!(peak, 256);
    }

    #[test]
    fn ratio_one_resampling_is_exact() {
        let input = [0.0, 0.25, -0.5, 1.0, f32::EPSILON];
        assert_eq!(
            resample_channel(&input, 48_000, 48_000).unwrap().as_slice(),
            input.as_slice()
        );
    }

    #[test]
    fn resampled_length_has_a_limit() {
        assert!(resampled_len(crate::MAX_AUDIO_FRAMES, 48_000, 96_000).is_err());
    }

    #[test]
    fn encode_resamples_without_mixing_channels() {
        let clip = AudioClip::new(48_000, vec![vec![0.25; 16], vec![-0.5; 16]]).unwrap();
        let wav = encode_wav16(&clip, Some(24_000)).unwrap();
        let decoded = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(decoded.frame_count(), 8);
        assert!(
            decoded
                .channel(0)
                .unwrap()
                .iter()
                .all(|sample| *sample == 0.25)
        );
        assert!(
            decoded
                .channel(1)
                .unwrap()
                .iter()
                .all(|sample| *sample == -0.5)
        );
    }
}
