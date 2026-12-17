use crate::{AudioClip, AudioError};

/// 線形補間で1チャンネルを別のサンプルレートへ変換する。
pub fn resample_channel(samples: &[f32], source_rate: u32, target_rate: u32) -> Vec<f32> {
    if samples.is_empty() || source_rate == 0 || target_rate == 0 {
        return Vec::new();
    }
    if source_rate == target_rate {
        return samples.to_vec();
    }
    let len = (samples.len() as f64 * f64::from(target_rate) / f64::from(source_rate)).round();
    let len = if len.is_finite() { len as usize } else { 0 }.max(1);
    let step = f64::from(source_rate) / f64::from(target_rate);
    let mut out = Vec::with_capacity(len);
    for index in 0..len {
        out.push(interpolated_sample(samples, index as f64 * step));
    }
    out
}

fn interpolated_sample(samples: &[f32], position: f64) -> f32 {
    if samples.is_empty() || !position.is_finite() {
        return 0.0;
    }
    if position <= 0.0 {
        return samples[0];
    }
    let last = samples.len() - 1;
    if position >= last as f64 {
        return samples[last];
    }
    let index = position.floor() as usize;
    let fraction = (position - index as f64) as f32;
    samples[index] * (1.0 - fraction) + samples[index + 1] * fraction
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
    let frames = if source_frames == 0 || sample_rate == source_rate {
        source_frames
    } else {
        let len = source_frames as f64 * f64::from(sample_rate) / f64::from(source_rate);
        if !len.is_finite() || len > usize::MAX as f64 {
            return Err(AudioError::EncodeFailed(
                "変換後の長さが大きすぎます".to_owned(),
            ));
        }
        (len.round() as usize).max(1)
    };
    let channels = clip.channel_count();
    let data_len = frames
        .checked_mul(channels)
        .and_then(|len| len.checked_mul(2))
        .ok_or_else(|| AudioError::EncodeFailed("WAVが大きすぎます".to_owned()))?;
    if data_len > u32::MAX as usize - 36 || data_len > usize::MAX - 44 {
        return Err(AudioError::EncodeFailed("WAVが大きすぎます".to_owned()));
    }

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

    let step = f64::from(source_rate) / f64::from(sample_rate);
    for frame in 0..frames {
        for channel in clip.channels() {
            let sample = if sample_rate == source_rate {
                channel.get(frame).copied().unwrap_or(0.0)
            } else {
                interpolated_sample(channel, frame as f64 * step)
            };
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

    #[test]
    fn half_rate_resampling_is_linear() {
        assert_eq!(
            resample_channel(&[0.0, 0.5, 1.0, 0.25], 48_000, 24_000).as_slice(),
            &[0.0, 1.0]
        );
    }

    #[test]
    fn encode_resamples_without_mixing_channels() {
        let clip = AudioClip::new(48_000, vec![vec![0.0, 1.0], vec![1.0, 0.0]]).unwrap();
        let wav = encode_wav16(&clip, Some(24_000)).unwrap();
        let decoded = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(decoded.frame_count(), 1);
        assert_eq!(decoded.channel(0), Some(&[0.0][..]));
        assert_eq!(decoded.channel(1), Some(&[32767.0 / 32768.0][..]));
    }
}
