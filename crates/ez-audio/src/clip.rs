use crate::AudioError;

/// チャンネルごとに分かれたPCM。値は `f32` で、モノラルかステレオ。
#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    sample_rate: u32,
    channels: Vec<Vec<f32>>,
}

impl AudioClip {
    pub fn new(sample_rate: u32, mut channels: Vec<Vec<f32>>) -> Result<Self, AudioError> {
        if sample_rate == 0 {
            return Err(AudioError::InvalidClip("Sample rate is zero".to_owned()));
        }
        if channels.is_empty() || channels.len() > 2 {
            return Err(AudioError::InvalidClip(
                "The channel count must be 1 or 2".to_owned(),
            ));
        }
        let frames = channels[0].len();
        if channels.iter().any(|channel| channel.len() != frames) {
            return Err(AudioError::InvalidClip(
                "The channel lengths differ".to_owned(),
            ));
        }
        for channel in &mut channels {
            for sample in channel {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
        }
        Ok(Self {
            sample_rate,
            channels,
        })
    }

    /// すでに有限値だけを持つPCMから作る。コピー時の再走査を避ける内部向けの入口。
    pub fn new_presuming_finite(
        sample_rate: u32,
        channels: Vec<Vec<f32>>,
    ) -> Result<Self, AudioError> {
        if sample_rate == 0 {
            return Err(AudioError::InvalidClip("Sample rate is zero".to_owned()));
        }
        if channels.is_empty() || channels.len() > 2 {
            return Err(AudioError::InvalidClip(
                "The channel count must be 1 or 2".to_owned(),
            ));
        }
        let frames = channels[0].len();
        if channels.iter().any(|channel| channel.len() != frames) {
            return Err(AudioError::InvalidClip(
                "The channel lengths differ".to_owned(),
            ));
        }
        Ok(Self {
            sample_rate,
            channels,
        })
    }

    pub fn empty(sample_rate: u32, channels: usize) -> Result<Self, AudioError> {
        Self::with_len(sample_rate, channels, 0)
    }

    pub fn with_len(sample_rate: u32, channels: usize, frames: usize) -> Result<Self, AudioError> {
        if channels == 0 || channels > 2 {
            return Err(AudioError::InvalidClip(
                "The channel count must be 1 or 2".to_owned(),
            ));
        }
        Self::new(sample_rate, vec![vec![0.0; frames]; channels])
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn frame_count(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.frame_count() == 0
    }

    pub fn duration_seconds(&self) -> f64 {
        self.frame_count() as f64 / f64::from(self.sample_rate)
    }

    pub fn channels(&self) -> &[Vec<f32>] {
        &self.channels
    }

    pub fn channel(&self, index: usize) -> Option<&[f32]> {
        self.channels.get(index).map(Vec::as_slice)
    }

    pub(crate) fn channels_mut(&mut self) -> &mut [Vec<f32>] {
        &mut self.channels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_samples_become_silence() {
        let clip = AudioClip::new(48_000, vec![vec![0.5, f32::NAN, f32::INFINITY]]).unwrap();
        assert_eq!(clip.channel(0), Some(&[0.5, 0.0, 0.0][..]));
    }

    #[test]
    fn uneven_channels_are_rejected() {
        assert!(AudioClip::new(48_000, vec![vec![0.0], vec![0.0, 1.0]]).is_err());
    }
}
