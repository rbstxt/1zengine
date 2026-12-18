//! Hardware audio output stream wrapper (`cpal`) with automatic graceful
//! headless/silent fallback when no physical audio device is present.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::decode::DEFAULT_SAMPLE_RATE;
use crate::mixer::{AudioMixer, CommandQueue};

/// Abstraction over a live `cpal` audio output stream or a headless fallback.
pub(crate) struct AudioOutput {
    sample_rate: u32,
    hardware_active: bool,
    latency: Arc<AtomicU64>,
    #[cfg(all(not(target_arch = "wasm32"), feature = "hardware-output"))]
    _stream: Option<cpal::Stream>,
}

impl AudioOutput {
    /// Create a purely headless output backend without touching OS audio devices.
    pub(crate) fn headless(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            hardware_active: false,
            latency: Arc::new(AtomicU64::new(0.0f64.to_bits())),
            #[cfg(all(not(target_arch = "wasm32"), feature = "hardware-output"))]
            _stream: None,
        }
    }

    /// Attempt to open the default OS audio output device via `cpal`.
    ///
    /// If no output device exists or stream initialization fails (for example on
    /// headless CI runners), logs a warning and falls back to silent headless mode.
    #[cfg(all(not(target_arch = "wasm32"), feature = "hardware-output"))]
    pub(crate) fn open_default(
        commands: Arc<CommandQueue>,
    ) -> (Self, Arc<Mutex<AudioMixer>>) {
        match try_open_cpal_stream(commands) {
            Ok((stream, sample_rate, mixer, latency)) => (
                Self {
                    sample_rate,
                    hardware_active: true,
                    latency,
                    _stream: Some(stream),
                },
                mixer,
            ),
            Err(reason) => {
                log::warn!(
                    "[rw-native-audio] audio output unavailable ({reason}); running in headless mode"
                );
                let mixer = Arc::new(Mutex::new(AudioMixer::new(DEFAULT_SAMPLE_RATE)));
                (Self::headless(DEFAULT_SAMPLE_RATE), mixer)
            }
        }
    }

    /// Fallback when built for `wasm32` or without `hardware-output`.
    #[cfg(not(all(not(target_arch = "wasm32"), feature = "hardware-output")))]
    pub(crate) fn open_default(
        _commands: Arc<CommandQueue>,
    ) -> (Self, Arc<Mutex<AudioMixer>>) {
        let mixer = Arc::new(Mutex::new(AudioMixer::new(DEFAULT_SAMPLE_RATE)));
        (Self::headless(DEFAULT_SAMPLE_RATE), mixer)
    }

    /// Output sample rate in Hz.
    #[inline]
    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns `true` if a live hardware audio output stream is running.
    #[inline]
    pub(crate) fn is_hardware_active(&self) -> bool {
        self.hardware_active
    }

    /// 出力側の遅れ（秒）。タイムスタンプが取れない環境では 0。
    #[inline]
    pub(crate) fn latency_secs(&self) -> f64 {
        f64::from_bits(self.latency.load(Ordering::Acquire)).max(0.0)
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "hardware-output"))]
fn try_open_cpal_stream(
    commands: Arc<CommandQueue>,
) -> Result<(cpal::Stream, u32, Arc<Mutex<AudioMixer>>, Arc<AtomicU64>), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample};

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output audio device".to_string())?;

    let supported_config = device
        .default_output_config()
        .map_err(|e| format!("failed to query default output config: {e}"))?;

    let sample_format = supported_config.sample_format();
    let sample_rate = supported_config.sample_rate();
    let channels = usize::from(supported_config.channels().max(1));
    let stream_config: cpal::StreamConfig = supported_config.into();

    let mixer = Arc::new(Mutex::new(AudioMixer::new(sample_rate)));
    let latency = Arc::new(AtomicU64::new(0.0f64.to_bits()));

    fn build_typed<T>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        channels: usize,
        commands: Arc<CommandQueue>,
        mixer: Arc<Mutex<AudioMixer>>,
        latency: Arc<AtomicU64>,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample + FromSample<f32>,
    {
        // Pre-allocate stereo render scratch buffer ONCE outside the audio callback
        // so the real-time callback performs zero heap allocations.
        const CHUNK_FRAMES: usize = 1024;
        let mut stereo_scratch = vec![0.0_f32; CHUNK_FRAMES * 2];

        let output_sample_rate = config.sample_rate;
        let err_fn = |err| {
            log::error!("[rw-native-audio] cpal output stream error: {err}");
        };

        device
            .build_output_stream(
                config,
                move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                    let timestamp = info.timestamp();
                    let total_frames = out.len() / channels;
                    // voice の位置はバッファ末尾なので、先頭までの遅延にバッファ長を足す。
                    let output_latency = timestamp
                        .playback
                        .saturating_duration_since(timestamp.callback)
                        .as_secs_f64()
                        + total_frames as f64 / f64::from(output_sample_rate.max(1));
                    latency.store(output_latency.to_bits(), Ordering::Release);

                    let Ok(mut guard) = mixer.try_lock() else {
                        for sample in out.iter_mut() {
                            *sample = T::EQUILIBRIUM;
                        }
                        return;
                    };

                    commands.try_drain_into(&mut guard);

                    let mut rendered = 0usize;
                    while rendered < total_frames {
                        let frames_now = (total_frames - rendered).min(CHUNK_FRAMES);
                        let stereo_slice = &mut stereo_scratch[..frames_now * 2];
                        guard.render_frames(stereo_slice);

                        for f in 0..frames_now {
                            let l = stereo_slice[f * 2];
                            let r = stereo_slice[f * 2 + 1];
                            let dst_base = (rendered + f) * channels;
                            if channels == 1 {
                                out[dst_base] = T::from_sample(0.5 * (l + r));
                            } else {
                                out[dst_base] = T::from_sample(l);
                                out[dst_base + 1] = T::from_sample(r);
                                for extra in 2..channels {
                                    out[dst_base + extra] = T::EQUILIBRIUM;
                                }
                            }
                        }
                        rendered += frames_now;
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("failed to build cpal output stream: {e}"))
    }

    let stream = match sample_format {
        SampleFormat::F32 => build_typed::<f32>(
            &device,
            stream_config,
            channels,
            commands,
            mixer.clone(),
            latency.clone(),
        )?,
        SampleFormat::I16 => build_typed::<i16>(
            &device,
            stream_config,
            channels,
            commands,
            mixer.clone(),
            latency.clone(),
        )?,
        SampleFormat::U16 => build_typed::<u16>(
            &device,
            stream_config,
            channels,
            commands,
            mixer.clone(),
            latency.clone(),
        )?,
        other => {
            return Err(format!("unsupported cpal sample format: {other:?}"));
        }
    };

    stream
        .play()
        .map_err(|e| format!("failed to start cpal output stream: {e}"))?;

    Ok((stream, sample_rate, mixer, latency))
}
