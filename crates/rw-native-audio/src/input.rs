//! Default-device microphone shared by sensing and the editor recorder.

use std::sync::{Arc, Mutex, mpsc};

use crate::{LoudnessEstimator, LoudnessSource};

// Web Audio AnalyserNode's default fftSize and scratch-gui AudioRecorder's
// frequencyBinCount, ScriptProcessor bufferLength and waveform chunk size.
const ANALYSER_FRAMES: usize = 2048;
const LEVEL_FRAMES: usize = 1024;
const RECORD_CHUNK: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputStatus {
    Closed,
    Opening,
    Ready(u32),
    Failed(String),
}

pub struct Recording {
    pub samples: Vec<f32>,
    pub levels: Vec<f32>,
    pub sample_rate: u32,
    pub trim_start: f64,
    pub trim_end: f64,
}

impl Recording {
    fn new(mut samples: Vec<f32>, sample_rate: u32) -> Self {
        // AudioRecorder only receives completed 8192-frame callbacks.
        let buffers = samples.len() / RECORD_CHUNK;
        samples.truncate(buffers * RECORD_CHUNK);
        let levels: Vec<_> = samples.chunks(LEVEL_FRAMES).map(record_level).collect();

        // scratch-gui src/lib/audio/audio-recorder.js::stop
        let threshold = levels.iter().copied().fold(0.0_f32, f32::max) / 8.0;
        let first = levels.iter().position(|level| *level > threshold);
        let last = levels.iter().rposition(|level| *level > threshold);
        let (mut trim_start, mut trim_end) = (0.0, 1.0);
        if let (Some(first), Some(last)) = (first, last) {
            let start = 2.max((first + 1).saturating_sub(2));
            let end = buffers.saturating_sub(2).min(last + 1 + 2);
            if start < end {
                trim_start = start as f64 / buffers as f64;
                trim_end = end as f64 / buffers as f64;
            }
        }
        Self {
            samples,
            levels,
            sample_rate,
            trim_start,
            trim_end,
        }
    }

    pub fn selection(&self, start: f64, end: f64) -> Option<&[f32]> {
        if !start.is_finite() || !end.is_finite() {
            return None;
        }
        let len = self.samples.len() as f64;
        let start = (start.clamp(0.0, 1.0) * len) as usize;
        let end = (end.clamp(0.0, 1.0) * len) as usize;
        (start < end).then(|| &self.samples[start..end])
    }
}

fn record_level(samples: &[f32]) -> f32 {
    // scratch-gui src/lib/audio/audio-util.js::_computeRMS
    let rms =
        (samples.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt();
    (rms / 0.55).sqrt() as f32
}

struct Capture {
    status: InputStatus,
    generation: u64,
    worker: Option<mpsc::Sender<()>>,
    sensing: bool,
    listening: bool,
    ring: [f32; ANALYSER_FRAMES],
    cursor: usize,
    estimator: LoudnessEstimator,
    recording: Option<Vec<f32>>,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            status: InputStatus::Closed,
            generation: 0,
            worker: None,
            sensing: false,
            listening: false,
            ring: [0.0; ANALYSER_FRAMES],
            cursor: 0,
            estimator: LoudnessEstimator::default(),
            recording: None,
        }
    }
}

impl Capture {
    fn close(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.worker = None;
        self.status = InputStatus::Closed;
        self.ring.fill(0.0);
        self.cursor = 0;
        self.estimator = LoudnessEstimator::default();
    }

    fn ingest(&mut self, samples: impl Iterator<Item = f32>) {
        for sample in samples {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            self.ring[self.cursor] = sample;
            self.cursor = (self.cursor + 1) % self.ring.len();
            if let Some(recording) = &mut self.recording {
                recording.push(sample);
            }
        }
    }

    fn current_loudness(&mut self) -> f32 {
        if matches!(self.status, InputStatus::Ready(_)) {
            self.estimator.process_samples(&self.ring)
        } else {
            -1.0
        }
    }
}

type CaptureWorker = fn(Arc<Mutex<Capture>>, u64, mpsc::Receiver<()>);

/// Connects lazily on a reporter read or when the recorder opens.
/// Scratch's microphone fallback is -1 until an input stream is running.
pub struct Microphone {
    state: Arc<Mutex<Capture>>,
    run_worker: CaptureWorker,
}

impl Default for Microphone {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            run_worker,
        }
    }
}

impl Microphone {
    fn open(&self, state: &mut Capture) {
        state.close();
        let generation = state.generation;
        let (tx, rx) = mpsc::channel();
        let shared = self.state.clone();
        let worker = self.run_worker;
        match std::thread::Builder::new()
            .name("scratch-microphone".into())
            .spawn(move || worker(shared, generation, rx))
        {
            Ok(_) => {
                state.worker = Some(tx);
                state.status = InputStatus::Opening;
            }
            Err(err) => state.status = InputStatus::Failed(err.to_string()),
        }
    }

    pub fn listen(&self) {
        let mut state = self.state.lock().unwrap();
        state.recording = None;
        state.listening = true;
        if matches!(state.status, InputStatus::Closed | InputStatus::Failed(_)) {
            self.open(&mut state);
        }
    }

    pub fn status(&self) -> InputStatus {
        self.state.lock().unwrap().status.clone()
    }

    pub fn recording_level(&self) -> f32 {
        let state = self.state.lock().unwrap();
        let window: [f32; LEVEL_FRAMES] = std::array::from_fn(|i| {
            state.ring[(state.cursor + ANALYSER_FRAMES - LEVEL_FRAMES + i) % ANALYSER_FRAMES]
        });
        record_level(&window)
    }

    pub fn start_recording(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        if !state.listening || !matches!(state.status, InputStatus::Ready(_)) {
            return false;
        }
        state.recording = Some(Vec::new());
        true
    }

    pub fn stop_recording(&self) -> Option<Recording> {
        let mut state = self.state.lock().unwrap();
        let InputStatus::Ready(sample_rate) = state.status else {
            return None;
        };
        let samples = state.recording.take()?;
        if samples.len() >= RECORD_CHUNK {
            state.listening = false;
            if !state.sensing {
                state.close();
            }
        }
        drop(state);
        Some(Recording::new(samples, sample_rate))
    }

    pub fn cancel_recording(&self) {
        let mut state = self.state.lock().unwrap();
        state.listening = false;
        state.recording = None;
        if !state.sensing {
            state.close();
        }
    }

    pub fn reset(&self) {
        let mut state = self.state.lock().unwrap();
        state.sensing = false;
        state.listening = false;
        state.recording = None;
        state.close();
    }
}

impl LoudnessSource for Microphone {
    fn loudness(&self) -> f32 {
        let mut state = self.state.lock().unwrap();
        state.sensing = true;
        if state.status == InputStatus::Closed {
            self.open(&mut state);
        }
        state.current_loudness()
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(feature = "hardware-input")]
fn run_worker(state: Arc<Mutex<Capture>>, generation: u64, stop: mpsc::Receiver<()>) {
    use cpal::traits::StreamTrait;

    match open_stream(&state, generation) {
        Ok((stream, rate)) => {
            let result = stream
                .play()
                .map(|()| InputStatus::Ready(rate))
                .unwrap_or_else(|err| InputStatus::Failed(err.to_string()));
            let mut capture = state.lock().unwrap();
            if capture.generation != generation || capture.status != InputStatus::Opening {
                return;
            }
            let active = matches!(result, InputStatus::Ready(_));
            capture.status = result;
            drop(capture);
            if active {
                let _ = stop.recv();
            }
        }
        Err(error) => fail(&state, generation, error),
    }
}

#[cfg(not(feature = "hardware-input"))]
fn run_worker(state: Arc<Mutex<Capture>>, generation: u64, _stop: mpsc::Receiver<()>) {
    fail(
        &state,
        generation,
        "Microphone input is disabled in this build.".into(),
    );
}

fn fail(state: &Mutex<Capture>, generation: u64, error: String) {
    let mut state = state.lock().unwrap();
    if state.generation == generation {
        state.status = InputStatus::Failed(error);
        state.worker = None;
    }
}

#[cfg(feature = "hardware-input")]
fn open_stream(
    state: &Arc<Mutex<Capture>>,
    generation: u64,
) -> Result<(cpal::Stream, u32), String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    use cpal::{FromSample, Sample, SampleFormat, SizedSample};

    let device = cpal::default_host()
        .default_input_device()
        .ok_or_else(|| "No default microphone is available.".to_owned())?;
    let supported = device
        .default_input_config()
        .map_err(|err| err.to_string())?;
    let rate = supported.sample_rate();
    let config: cpal::StreamConfig = supported.clone().into();

    fn build<T>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        state: &Arc<Mutex<Capture>>,
        generation: u64,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels.max(1));
        let data_state = Arc::clone(state);
        let error_state = Arc::clone(state);
        device
            .build_input_stream(
                config,
                move |data: &[T], _| {
                    if let Ok(mut state) = data_state.try_lock()
                        && state.generation == generation
                    {
                        state.ingest(data.chunks_exact(channels).map(|frame| {
                            frame.iter().copied().map(f32::from_sample).sum::<f32>()
                                / channels as f32
                        }));
                    }
                },
                move |err| fail(&error_state, generation, err.to_string()),
                None,
            )
            .map_err(|err| err.to_string())
    }

    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, state, generation),
        SampleFormat::F64 => build::<f64>(&device, config, state, generation),
        SampleFormat::I8 => build::<i8>(&device, config, state, generation),
        SampleFormat::I16 => build::<i16>(&device, config, state, generation),
        SampleFormat::I24 => build::<cpal::I24>(&device, config, state, generation),
        SampleFormat::I32 => build::<i32>(&device, config, state, generation),
        SampleFormat::I64 => build::<i64>(&device, config, state, generation),
        SampleFormat::U8 => build::<u8>(&device, config, state, generation),
        SampleFormat::U16 => build::<u16>(&device, config, state, generation),
        SampleFormat::U24 => build::<cpal::U24>(&device, config, state, generation),
        SampleFormat::U32 => build::<u32>(&device, config, state, generation),
        SampleFormat::U64 => build::<u64>(&device, config, state, generation),
        other => Err(format!("Unsupported microphone format: {other:?}")),
    }?;
    Ok((stream, rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fake_mic() -> Microphone {
        Microphone {
            state: Arc::default(),
            run_worker: |state, generation, stop| {
                let mut capture = state.lock().unwrap();
                if capture.generation != generation {
                    return;
                }
                capture.status = InputStatus::Ready(48_000);
                capture.ingest(std::iter::repeat_n(0.25, ANALYSER_FRAMES));
                drop(capture);
                let _ = stop.recv();
            },
        }
    }

    #[test]
    fn scratch_loudness_starts_unavailable_and_smooths_descending_rms() {
        let mic = fake_mic();
        assert_eq!(mic.loudness(), -1.0);
        let deadline = Instant::now() + Duration::from_secs(2);
        while mic.status() == InputStatus::Opening && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(mic.loudness(), 64.0);
        mic.state
            .lock()
            .unwrap()
            .ingest(std::iter::repeat_n(0.0, ANALYSER_FRAMES));
        assert_eq!(mic.loudness(), 49.0);
        mic.reset();
        assert_eq!(mic.status(), InputStatus::Closed);
    }

    #[test]
    fn recordings_trim_completed_buffers_and_keep_the_native_sample_rate() {
        let mic = fake_mic();
        mic.listen();
        let deadline = Instant::now() + Duration::from_secs(2);
        while mic.status() == InputStatus::Opening && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(mic.start_recording());
        let mut state = mic.state.lock().unwrap();
        state.ingest(std::iter::repeat_n(0.0, RECORD_CHUNK * 2));
        state.ingest(std::iter::repeat_n(0.5, RECORD_CHUNK * 4));
        state.ingest(std::iter::repeat_n(0.0, RECORD_CHUNK * 2 + 1));
        drop(state);
        let recording = mic.stop_recording().unwrap();
        assert_eq!(mic.status(), InputStatus::Closed);
        assert_eq!(recording.sample_rate, 48_000);
        assert_eq!(recording.samples.len(), RECORD_CHUNK * 8);
        assert_eq!(recording.levels.len(), 64);
        // Upstream mixes waveform-chunk indices and capture-buffer counts.
        assert_eq!((recording.trim_start, recording.trim_end), (0.0, 1.0));
        assert_eq!(
            recording.selection(0.25, 0.75),
            Some(&vec![0.5; RECORD_CHUNK * 4][..])
        );
    }
}
