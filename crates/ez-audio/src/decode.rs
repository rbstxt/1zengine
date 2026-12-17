use crate::{AudioClip, AudioError, MAX_AUDIO_FRAMES};

/// WAVとMP3をチャンネル別のPCMへ復号する。`format_hint` は拡張子。
pub fn decode_audio(bytes: &[u8], format_hint: Option<&str>) -> Result<AudioClip, AudioError> {
    if bytes.is_empty() {
        return Err(AudioError::EmptyInput);
    }
    if is_riff_wave(bytes) {
        return decode_wav(bytes);
    }
    decode_with_symphonia(bytes, format_hint)
}

fn is_riff_wave(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

fn find_wav_chunk<'a>(bytes: &'a [u8], target: &[u8; 4]) -> Option<&'a [u8]> {
    if !is_riff_wave(bytes) {
        return None;
    }
    let mut pos = 12usize;
    while pos.checked_add(8)? <= bytes.len() {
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
        pos = pos.saturating_add(size).saturating_add(size & 1);
    }
    None
}

fn decode_wav(bytes: &[u8]) -> Result<AudioClip, AudioError> {
    let fmt = find_wav_chunk(bytes, b"fmt ")
        .ok_or_else(|| AudioError::UnsupportedFormat("The WAV has no fmt chunk".to_owned()))?;
    if fmt.len() < 16 {
        return Err(AudioError::DecodeFailed(
            "The WAV fmt chunk is too short".to_owned(),
        ));
    }

    let mut format = u16::from_le_bytes([fmt[0], fmt[1]]);
    let channels = usize::from(u16::from_le_bytes([fmt[2], fmt[3]]));
    let sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
    let block_align = usize::from(u16::from_le_bytes([fmt[12], fmt[13]]));
    let bits = usize::from(u16::from_le_bytes([fmt[14], fmt[15]]));

    if format == 0xfffe {
        if fmt.len() < 40 {
            return Err(AudioError::DecodeFailed(
                "The extended WAV fmt chunk is too short".to_owned(),
            ));
        }
        format = u16::from_le_bytes([fmt[24], fmt[25]]);
    }
    if channels == 0 || channels > 2 {
        return Err(AudioError::UnsupportedFormat(
            "WAV must be mono or stereo".to_owned(),
        ));
    }
    if sample_rate == 0 {
        return Err(AudioError::DecodeFailed(
            "The WAV sample rate is zero".to_owned(),
        ));
    }

    let bytes_per_sample = match (format, bits) {
        (1, 8) | (1, 16) | (1, 24) | (1, 32) | (3, 32) => bits / 8,
        (1, _) => {
            return Err(AudioError::UnsupportedFormat(format!(
                "{bits}-bit integer WAV"
            )));
        }
        (3, _) => {
            return Err(AudioError::UnsupportedFormat(format!(
                "{bits}-bit float WAV"
            )));
        }
        _ => {
            return Err(AudioError::UnsupportedFormat(format!(
                "WAV format {format}"
            )));
        }
    };
    let frame_align = channels * bytes_per_sample;
    if block_align < frame_align {
        return Err(AudioError::DecodeFailed(
            "The WAV block width is invalid".to_owned(),
        ));
    }

    let data = find_wav_chunk(bytes, b"data")
        .ok_or_else(|| AudioError::UnsupportedFormat("The WAV has no data chunk".to_owned()))?;
    let frames = data.len() / block_align;
    if frames > MAX_AUDIO_FRAMES {
        return Err(AudioError::DecodeFailed("The WAV is too long".to_owned()));
    }
    let mut out = vec![Vec::with_capacity(frames); channels];
    for frame in 0..frames {
        let frame_start = frame * block_align;
        for (channel, out_channel) in out.iter_mut().enumerate() {
            let at = frame_start + channel * bytes_per_sample;
            let sample = match (format, bits) {
                (1, 8) => (f32::from(data[at]) - 128.0) / 128.0,
                (1, 16) => f32::from(i16::from_le_bytes([data[at], data[at + 1]])) / 32768.0,
                (1, 24) => {
                    let sign = if data[at + 2] & 0x80 == 0 { 0 } else { 0xff };
                    let value = i32::from_le_bytes([data[at], data[at + 1], data[at + 2], sign]);
                    value as f32 / 8_388_608.0
                }
                (1, 32) => {
                    let value =
                        i32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
                    value as f32 / 2_147_483_648.0
                }
                (3, 32) => f32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]),
                _ => unreachable!(),
            };
            out_channel.push(sample);
        }
    }
    AudioClip::new(sample_rate, out)
}

fn checked_decoded_len(current: usize, additional: usize) -> Result<usize, AudioError> {
    let Some(total) = current.checked_add(additional) else {
        return Err(AudioError::DecodeFailed(
            "The decoded sound is too long".to_owned(),
        ));
    };
    if total > MAX_AUDIO_FRAMES {
        Err(AudioError::DecodeFailed(
            "The decoded sound is too long".to_owned(),
        ))
    } else {
        Ok(total)
    }
}

fn append_silence(out: &mut [Vec<f32>], frames: usize) {
    for channel in out {
        let len = channel.len();
        channel.resize(len + frames, 0.0);
    }
}

fn decode_with_symphonia(bytes: &[u8], format_hint: Option<&str>) -> Result<AudioClip, AudioError> {
    use std::io::Cursor;

    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let cursor = Cursor::new(bytes.to_vec());
    let stream = MediaSourceStream::new(Box::new(cursor), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = format_hint {
        let extension = extension.trim_start_matches('.');
        if !extension.is_empty() {
            hint.with_extension(extension);
        }
    }

    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| AudioError::UnsupportedFormat(error.to_string()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| AudioError::UnsupportedFormat("There is no audio track".to_owned()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| AudioError::UnsupportedFormat("Audio information is missing".to_owned()))?;
    let fallback_packet_frames = params
        .max_frames_per_packet
        .or(params.frames_per_block)
        .unwrap_or(0);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|error| AudioError::UnsupportedFormat(error.to_string()))?;

    let initial_rate = params.sample_rate.unwrap_or(44_100);
    let initial_channels = params
        .channels
        .as_ref()
        .map(|channels| channels.count())
        .unwrap_or(1);
    let mut stream_format: Option<(u32, usize)> = None;
    let mut out = vec![Vec::new(); initial_channels.clamp(1, 2)];
    let mut packet_channels: Vec<Vec<f32>> = Vec::new();
    let mut decoded_frames = 0usize;
    let mut pending_silence = 0usize;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(error) => return Err(AudioError::DecodeFailed(error.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(audio) => {
                let spec = audio.spec();
                let rate = spec.rate();
                let channels = spec.channels().count();
                if channels == 0 || channels > 2 {
                    return Err(AudioError::UnsupportedFormat(
                        "Audio must be mono or stereo".to_owned(),
                    ));
                }
                if let Some((old_rate, old_channels)) = stream_format {
                    if old_rate != rate || old_channels != channels {
                        return Err(AudioError::UnsupportedFormat(
                            "The audio format changes partway through".to_owned(),
                        ));
                    }
                } else {
                    stream_format = Some((rate, channels));
                    out = vec![Vec::new(); channels];
                }

                let frames = audio.frames();
                let additional = pending_silence.checked_add(frames).ok_or_else(|| {
                    AudioError::DecodeFailed("The decoded sound is too long".to_owned())
                })?;
                checked_decoded_len(out.first().map_or(0, Vec::len), additional)?;
                if pending_silence > 0 {
                    append_silence(&mut out, pending_silence);
                    pending_silence = 0;
                }
                audio.copy_to_vecs_planar(&mut packet_channels);
                for channel in 0..channels {
                    out[channel].extend_from_slice(&packet_channels[channel]);
                }
                decoded_frames += frames;
            }
            Err(SymphoniaError::DecodeError(_)) => {
                // 壊れたパケットの長さだけ無音にし、後ろの音声の時刻を保つ。
                let duration = if packet.dur.get() == 0 {
                    fallback_packet_frames
                } else {
                    packet.dur.get()
                };
                let missing = usize::try_from(duration).unwrap_or(MAX_AUDIO_FRAMES + 1);
                if missing > 0 {
                    pending_silence = checked_decoded_len(pending_silence, missing)?;
                }
            }
            Err(SymphoniaError::IoError(_)) => break,
            Err(error) => return Err(AudioError::DecodeFailed(error.to_string())),
        }
    }

    if pending_silence > 0 && stream_format.is_some() {
        checked_decoded_len(out.first().map_or(0, Vec::len), pending_silence)?;
        append_silence(&mut out, pending_silence);
    }
    if decoded_frames == 0 {
        return Err(AudioError::DecodeFailed(
            "Could not read audio samples".to_owned(),
        ));
    }
    let (sample_rate, _) = stream_format.unwrap_or((initial_rate, initial_channels));
    AudioClip::new(sample_rate, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav16(samples: &[i16], channels: u16, sample_rate: u32) -> Vec<u8> {
        let data_len = samples.len() * 2;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        for sample in samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }

    #[test]
    fn wav16_decodes_with_exact_scale() {
        let wav = wav16(&[-32768, -1, 0, 32767], 1, 48_000);
        let clip = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(clip.frame_count(), 4);
        assert_eq!(
            clip.channel(0),
            Some(&[-1.0, -1.0 / 32768.0, 0.0, 32767.0 / 32768.0][..])
        );
    }

    fn wav_pcm(format: u16, bits: u16, channels: u16, sample_rate: u32, data: &[u8]) -> Vec<u8> {
        let block_align = channels * (bits / 8);
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&(sample_rate * u32::from(block_align)).to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn wav_bit_depths_decode() {
        let wav = wav_pcm(1, 8, 1, 48_000, &[0, 128, 255]);
        let clip = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(clip.channel(0), Some(&[-1.0, 0.0, 127.0 / 128.0][..]));

        let wav = wav_pcm(1, 24, 1, 48_000, &[0, 0, 128, 0, 0, 0, 255, 255, 127]);
        let clip = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(
            clip.channel(0),
            Some(&[-1.0, 0.0, 8_388_607.0 / 8_388_608.0][..])
        );

        let mut data = Vec::new();
        for value in [i32::MIN, 0, i32::MAX] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        let wav = wav_pcm(1, 32, 1, 48_000, &data);
        let clip = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(
            clip.channel(0),
            Some(&[-1.0, 0.0, i32::MAX as f32 / 2_147_483_648.0][..])
        );

        let mut data = Vec::new();
        for value in [-1.0f32, 0.0, 0.5] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        let wav = wav_pcm(3, 32, 1, 48_000, &data);
        let clip = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(clip.channel(0), Some(&[-1.0, 0.0, 0.5][..]));
    }

    #[test]
    fn zero_length_wav_is_an_empty_clip() {
        let wav = wav_pcm(1, 16, 2, 48_000, &[]);
        let clip = decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(clip.frame_count(), 0);
        assert_eq!(clip.channel_count(), 2);
    }

    #[test]
    fn broken_and_empty_inputs_are_errors() {
        assert!(decode_audio(&[], Some("wav")).is_err());
        assert!(decode_audio(b"broken", Some("mp3")).is_err());
        assert!(decode_audio(b"RIFF\0\0\0\0WAVE", Some("wav")).is_err());
    }
}
