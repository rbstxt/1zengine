//! Web版の曲再生。復号は `decodeAudioData` に任せ、位置は `AudioContext.currentTime` から読む。

use std::{cell::RefCell, rc::Rc, sync::Arc};

use ez_core::{EditList, Project, Timeline};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

use crate::{
    archive::Assets,
    audio::{AudioClock, WaveformPeaks, WaveformPeaksBuilder, sound_position_at},
    transport::Transport,
};

#[derive(Clone, Debug, PartialEq)]
struct MusicKey {
    generation: u64,
    index: usize,
    file: String,
    edits: EditList,
}

struct BufferSnapshot {
    edits: EditList,
    buffer: web_sys::AudioBuffer,
    waveform: Arc<WaveformPeaks>,
    duration: f64,
}

struct DecodeSuccess {
    source_buffer: web_sys::AudioBuffer,
    source_duration: f64,
    source_waveform: Option<Arc<WaveformPeaks>>,
    source_waveform_builder: Option<WebWaveformBuilder>,
    buffer: web_sys::AudioBuffer,
    waveform: Option<Arc<WaveformPeaks>>,
    duration: f64,
    rendered_edits: EditList,
    target_edits: EditList,
    snapshots: Vec<BufferSnapshot>,
    edit_work: Option<EditWork>,
}

fn edit_prefix_len(prefix: &EditList, target: &EditList) -> Option<usize> {
    (prefix.ops.len() <= target.ops.len()
        && prefix.ops.iter().zip(&target.ops).all(|(a, b)| a == b))
    .then_some(prefix.ops.len())
}

const WAVEFORM_COPY_FRAMES: usize = 8192;
const EDIT_COPY_FRAMES: usize = 1_048_576;
const EDIT_RENDER_FRAMES: usize = 32_768;
const WAVEFORM_MAX_CHUNKS_PER_FRAME: usize = 8;
const WAVEFORM_BUDGET_MS: f64 = 3.0;

struct WebWaveformBuilder {
    inner: WaveformPeaksBuilder,
    scratch: Vec<f32>,
}

impl WebWaveformBuilder {
    fn new(sample_rate: u32, channels: usize, frames: usize) -> Self {
        Self {
            inner: WaveformPeaksBuilder::new(sample_rate, channels, frames),
            scratch: vec![0.0; WAVEFORM_COPY_FRAMES],
        }
    }

    /// 時間を決めて少しずつ作る。完了したときだけ `true`。
    fn poll(&mut self, buffer: &web_sys::AudioBuffer, started_ms: f64) -> Result<bool, JsValue> {
        let mut chunks = 0;
        loop {
            if self.inner.is_complete() {
                return Ok(true);
            }
            let start = self.inner.next_frame();
            let len = (self.inner.frames() - start).min(WAVEFORM_COPY_FRAMES);
            if len == 0 {
                return Ok(self.inner.is_complete());
            }
            for channel in 0..self.inner.channel_count() {
                buffer.copy_from_channel_with_start_in_channel(
                    &mut self.scratch[..len],
                    channel as i32,
                    start as u32,
                )?;
                self.inner.push_frames(channel, &self.scratch[..len]);
            }
            self.inner.advance_frames(len);
            chunks += 1;
            if self.inner.is_complete() {
                return Ok(true);
            }
            if chunks >= WAVEFORM_MAX_CHUNKS_PER_FRAME
                || performance_now() - started_ms >= WAVEFORM_BUDGET_MS
            {
                return Ok(false);
            }
        }
    }
}

/// 元の `AudioBuffer` から平面PCMを少しずつ取り出す。
struct EditExtract {
    planar: Vec<Vec<f32>>,
    frames: usize,
    next_frame: usize,
}

impl EditExtract {
    fn new(buffer: &web_sys::AudioBuffer) -> Self {
        let frames = buffer.length() as usize;
        let channels = buffer.number_of_channels().clamp(1, 2) as usize;
        Self {
            planar: (0..channels).map(|_| Vec::with_capacity(frames)).collect(),
            frames,
            next_frame: 0,
        }
    }

    fn poll(&mut self, buffer: &web_sys::AudioBuffer, started_ms: f64) -> Result<bool, JsValue> {
        loop {
            if self.next_frame >= self.frames {
                return Ok(true);
            }
            let start = self.next_frame;
            let len = (self.frames - start).min(EDIT_COPY_FRAMES);
            let end = start + len;
            for (channel_index, channel) in self.planar.iter_mut().enumerate() {
                if channel.len() < end {
                    channel.resize(end, 0.0);
                }
                buffer.copy_from_channel_with_start_in_channel(
                    &mut channel[start..end],
                    channel_index as i32,
                    start as u32,
                )?;
            }
            self.next_frame += len;
            if self.next_frame >= self.frames || performance_now() - started_ms >= 3.0 {
                return Ok(self.next_frame >= self.frames);
            }
        }
    }
}

/// 編集後のPCMを `AudioBuffer` へ少しずつ書き、同じ断片で波形も作る。
struct EditWrite {
    clip: ez_audio::AudioClip,
    buffer: web_sys::AudioBuffer,
    next_frame: usize,
    waveform_builder: WebWaveformBuilder,
}

impl EditWrite {
    fn poll(&mut self, started_ms: f64) -> Result<bool, JsValue> {
        loop {
            let frames = self.clip.frame_count();
            if self.next_frame >= frames {
                return Ok(true);
            }
            let start = self.next_frame;
            let len = (frames - start).min(EDIT_COPY_FRAMES);
            for channel in 0..self.clip.channel_count() {
                let Some(samples) = self.clip.channel(channel) else {
                    continue;
                };
                let samples = &samples[start..start + len];
                self.buffer.copy_to_channel_with_start_in_channel(
                    samples,
                    channel as i32,
                    start as u32,
                )?;
                self.waveform_builder.inner.push_frames(channel, samples);
            }
            self.waveform_builder.inner.advance_frames(len);
            self.next_frame += len;
            if self.next_frame >= frames || performance_now() - started_ms >= 3.0 {
                return Ok(self.next_frame >= frames);
            }
        }
    }
}

enum EditWork {
    Extracting {
        source: web_sys::AudioBuffer,
        extract: EditExtract,
        edits: EditList,
        context: web_sys::AudioContext,
    },
    Rendering {
        job: ez_audio::RenderJob,
        context: web_sys::AudioContext,
    },
    Writing(EditWrite),
}

enum EditProgress {
    Working(EditWork),
    Done {
        buffer: web_sys::AudioBuffer,
        duration: f64,
        waveform: Arc<WaveformPeaks>,
    },
}

impl EditWork {
    fn start(
        buffer: web_sys::AudioBuffer,
        edits: EditList,
        context: web_sys::AudioContext,
    ) -> Self {
        Self::Extracting {
            extract: EditExtract::new(&buffer),
            source: buffer,
            edits,
            context,
        }
    }

    fn step(self) -> Result<EditProgress, String> {
        match self {
            Self::Extracting {
                source,
                mut extract,
                edits,
                context,
            } => {
                let complete = extract
                    .poll(&source, performance_now())
                    .map_err(|error| format!("Could not read the music audio: {error:?}"))?;
                if complete {
                    let clip = ez_audio::AudioClip::new_presuming_finite(
                        source.sample_rate().max(1.0) as u32,
                        extract.planar,
                    )
                    .map_err(|error| error.to_string())?;
                    return Ok(EditProgress::Working(Self::Rendering {
                        job: ez_audio::RenderJob::new_owned(clip, edits),
                        context,
                    }));
                }
                Ok(EditProgress::Working(Self::Extracting {
                    source,
                    extract,
                    edits,
                    context,
                }))
            }
            Self::Rendering { mut job, context } => {
                let started_ms = performance_now();
                let complete = loop {
                    if job
                        .step(EDIT_RENDER_FRAMES)
                        .map_err(|error| format!("Could not apply the music edits: {error}"))?
                    {
                        break true;
                    }
                    if performance_now() - started_ms >= 3.0 {
                        break false;
                    }
                };
                if !complete {
                    return Ok(EditProgress::Working(Self::Rendering { job, context }));
                }
                let clip = job
                    .finish()
                    .map_err(|error| format!("Could not apply the music edits: {error}"))?;
                let output_frames = clip.frame_count().max(1).min(u32::MAX as usize) as u32;
                let buffer = context
                    .create_buffer(
                        clip.channel_count() as u32,
                        output_frames,
                        clip.sample_rate().max(1) as f32,
                    )
                    .map_err(|error| format!("Could not prepare the edited music: {error:?}"))?;
                let waveform_builder = WebWaveformBuilder::new(
                    clip.sample_rate(),
                    clip.channel_count(),
                    clip.frame_count(),
                );
                Ok(EditProgress::Working(Self::Writing(EditWrite {
                    clip,
                    buffer,
                    next_frame: 0,
                    waveform_builder,
                })))
            }
            Self::Writing(mut write) => {
                let complete = write
                    .poll(performance_now())
                    .map_err(|error| format!("Could not copy the edited music: {error:?}"))?;
                if !complete {
                    return Ok(EditProgress::Working(Self::Writing(write)));
                }
                let frames = write.clip.frame_count();
                let duration = frames as f64 / f64::from(write.clip.sample_rate().max(1));
                Ok(EditProgress::Done {
                    buffer: write.buffer,
                    duration,
                    waveform: write.waveform_builder.inner.finish(),
                })
            }
        }
    }
}

impl DecodeSuccess {
    fn remember_snapshot(
        &mut self,
        edits: EditList,
        buffer: web_sys::AudioBuffer,
        waveform: Arc<WaveformPeaks>,
        duration: f64,
    ) {
        if edits.is_empty() {
            return;
        }
        if let Some(snapshot) = self
            .snapshots
            .iter_mut()
            .find(|snapshot| snapshot.edits == edits)
        {
            snapshot.buffer = buffer;
            snapshot.waveform = waveform;
            snapshot.duration = duration;
        } else {
            self.snapshots.push(BufferSnapshot {
                edits,
                buffer,
                waveform,
                duration,
            });
        }
        while self.snapshots.len() > 2 {
            self.snapshots.remove(0);
        }
    }

    /// 同じ元の音のまま、編集後の状態だけを切り替える。
    fn retarget(&mut self, target: EditList, context: &web_sys::AudioContext) {
        self.edit_work = None;
        if target == self.rendered_edits {
            self.target_edits = target;
            return;
        }
        if target.is_empty() {
            self.buffer = self.source_buffer.clone();
            self.duration = self.source_duration;
            self.waveform = self.source_waveform.clone();
            self.rendered_edits = EditList::new();
            self.target_edits = target;
            return;
        }
        if let Some(index) = self
            .snapshots
            .iter()
            .position(|snapshot| snapshot.edits == target)
        {
            let snapshot = self.snapshots.remove(index);
            self.buffer = snapshot.buffer.clone();
            self.duration = snapshot.duration;
            self.waveform = Some(snapshot.waveform.clone());
            self.rendered_edits = snapshot.edits.clone();
            self.target_edits = target;
            self.snapshots.push(snapshot);
            return;
        }

        let mut base_buffer = self.source_buffer.clone();
        let mut base_edit_count = 0;
        for snapshot in &self.snapshots {
            let Some(len) = edit_prefix_len(&snapshot.edits, &target) else {
                continue;
            };
            if len >= base_edit_count {
                base_buffer = snapshot.buffer.clone();
                base_edit_count = len;
            }
        }
        let suffix = EditList {
            ops: target.ops[base_edit_count..].to_vec(),
        };
        self.target_edits = target;
        self.waveform = None;
        self.edit_work = Some(EditWork::start(base_buffer, suffix, context.clone()));
    }

    /// 元の音の波形作成を進める。まだ残っているとき `true`。
    fn poll_waveform(&mut self) -> Result<bool, String> {
        if !self.rendered_edits.is_empty() || self.edit_work.is_some() || self.waveform.is_some() {
            return Ok(false);
        }
        let Some(mut builder) = self.source_waveform_builder.take() else {
            return Ok(false);
        };
        let complete = builder
            .poll(&self.source_buffer, performance_now())
            .map_err(|error| format!("Could not read the waveform: {error:?}"))?;
        if complete {
            let waveform = builder.inner.finish();
            self.source_waveform = Some(waveform.clone());
            self.waveform = Some(waveform);
        } else {
            self.source_waveform_builder = Some(builder);
        }
        Ok(!complete)
    }

    /// 編集の適用を進める。まだ残っているとき `true`。
    fn poll_edit(&mut self) -> Result<bool, String> {
        let Some(work) = self.edit_work.take() else {
            return Ok(false);
        };
        match work.step()? {
            EditProgress::Working(work) => {
                self.edit_work = Some(work);
                Ok(true)
            }
            EditProgress::Done {
                buffer,
                duration,
                waveform,
            } => {
                let edits = self.target_edits.clone();
                self.buffer = buffer.clone();
                self.duration = duration;
                self.waveform = Some(waveform.clone());
                self.rendered_edits = edits.clone();
                self.remember_snapshot(edits, buffer, waveform, duration);
                Ok(false)
            }
        }
    }
}

struct PendingDecode {
    outcome: Rc<RefCell<Option<Result<DecodeSuccess, String>>>>,
}

struct WebPlayback {
    source: web_sys::AudioBufferSourceNode,
    start_context_time: f64,
    start_project: f64,
    end_project: f64,
    clock: AudioClock,
}

pub struct AppAudio {
    repaint: egui::Context,
    key: Option<MusicKey>,
    pending: Option<PendingDecode>,
    decoded: Option<DecodeSuccess>,
    context: Option<web_sys::AudioContext>,
    context_interrupted: Rc<RefCell<bool>>,
    state_callback: Option<Closure<dyn FnMut(web_sys::Event)>>,
    gain: Option<web_sys::GainNode>,
    playback: Option<WebPlayback>,
    wall_now: f64,
    restart_audio: bool,
    restart_when_running: bool,
    was_playing: bool,
    scrub_stopped: bool,
    start_blocked: bool,
    volume: f32,
    muted: bool,
    error: Option<String>,
}

impl AppAudio {
    pub fn new(repaint: egui::Context) -> Self {
        Self {
            repaint,
            key: None,
            pending: None,
            decoded: None,
            context: None,
            context_interrupted: Rc::new(RefCell::new(false)),
            state_callback: None,
            gain: None,
            playback: None,
            wall_now: 0.0,
            restart_audio: false,
            restart_when_running: false,
            was_playing: false,
            scrub_stopped: false,
            start_blocked: false,
            volume: 100.0,
            muted: false,
            error: None,
        }
    }

    /// 開いている作品の曲を用意する。同じ曲なら何もしない。
    pub fn ensure_project(&mut self, project: &Project, assets: &Assets, generation: u64) {
        let Some(index) = project.timeline.music else {
            if self.key.is_some() {
                self.clear_project();
            }
            return;
        };
        let (file, edits) = project
            .sounds
            .get(index)
            .map(|sound| (sound.file.clone(), sound.edits.clone()))
            .unwrap_or_default();
        let key = MusicKey {
            generation,
            index,
            file,
            edits: edits.clone(),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let same_sound = self.key.as_ref().is_some_and(|old| {
            old.generation == generation && old.index == index && old.file == key.file
        });
        if same_sound {
            self.stop();
            self.key = Some(key);
            let context = self.context().cloned();
            if let (Some(decoded), Some(context)) = (self.decoded.as_mut(), context) {
                decoded.retarget(edits, &context);
            }
            return;
        }
        self.clear_project();
        self.key = Some(key);
        let Some(sound) = project.sounds.get(index) else {
            self.error = Some("The timeline music index is out of range".into());
            return;
        };
        let extension = sound
            .file
            .rsplit('.')
            .next()
            .filter(|extension| *extension != sound.file)
            .map(str::to_owned);
        let Some(bytes) = assets.get(&sound.file).cloned() else {
            self.error = Some(format!("Missing music asset: {}", sound.file));
            return;
        };
        let Some(context) = self.context() else {
            return;
        };
        let context = context.clone();
        let array = js_sys::Uint8Array::from(&bytes[..]);
        let promise = match context.decode_audio_data(&array.buffer()) {
            Ok(promise) => promise,
            Err(error) => {
                self.error = Some(format!("Could not start music decoding: {error:?}"));
                return;
            }
        };
        let outcome = Rc::new(RefCell::new(None));
        let pending_outcome = Rc::clone(&outcome);
        let repaint = self.repaint.clone();
        let fallback_context = context.clone();
        let fallback_bytes = bytes.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let decoded = match JsFuture::from(promise).await {
                Ok(value) => match value.dyn_into::<web_sys::AudioBuffer>() {
                    Ok(buffer) => make_decoded(buffer),
                    Err(value) => Err(format!("The decoded music is invalid: {value:?}")),
                },
                Err(error) => match crate::audio_fallback::decode_legacy_buffer(
                    &fallback_context,
                    &fallback_bytes,
                    extension.as_deref(),
                ) {
                    Ok(buffer) => make_decoded(buffer),
                    Err(fallback) => {
                        Err(format!("Could not decode the music: {error:?}. {fallback}"))
                    }
                },
            };
            *pending_outcome.borrow_mut() = Some(decoded);
            repaint.request_repaint();
        });
        self.pending = Some(PendingDecode { outcome });
    }

    fn context(&mut self) -> Option<&web_sys::AudioContext> {
        if self.context.is_some() {
            return self.context.as_ref();
        }
        let context = match web_sys::AudioContext::new() {
            Ok(context) => context,
            Err(error) => {
                self.error = Some(format!("Could not create the audio output: {error:?}"));
                return None;
            }
        };
        let gain = match context.create_gain() {
            Ok(gain) => gain,
            Err(error) => {
                self.error = Some(format!("Could not create volume control: {error:?}"));
                return None;
            }
        };
        if let Err(error) = gain.connect_with_audio_node(&context.destination()) {
            self.error = Some(format!("Could not connect the audio output: {error:?}"));
            return None;
        }
        let interrupted = Rc::clone(&self.context_interrupted);
        let state_callback = Closure::wrap(Box::new(move |event: web_sys::Event| {
            let suspended = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::AudioContext>().ok())
                .is_some_and(|context| context.state() == web_sys::AudioContextState::Suspended);
            if suspended {
                *interrupted.borrow_mut() = true;
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        context.set_onstatechange(Some(state_callback.as_ref().unchecked_ref()));
        gain.gain()
            .set_value(if self.muted { 0.0 } else { self.volume / 100.0 });
        self.gain = Some(gain);
        self.state_callback = Some(state_callback);
        self.context = Some(context);
        self.context.as_ref()
    }

    fn clear_project(&mut self) {
        self.stop();
        self.key = None;
        self.pending = None;
        self.decoded = None;
        self.error = None;
        self.was_playing = false;
        self.scrub_stopped = false;
        self.start_blocked = false;
    }

    fn poll_decode(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let result = pending.outcome.borrow_mut().take();
        let Some(result) = result else {
            return;
        };
        self.pending = None;
        match result {
            Ok(mut decoded) => {
                if let (Some(key), Some(context)) = (self.key.clone(), self.context.clone()) {
                    decoded.retarget(key.edits, &context);
                }
                self.decoded = Some(decoded);
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn poll_edit_work(&mut self) {
        let mut working = false;
        let mut edit_error = None;
        if let Some(decoded) = self.decoded.as_mut() {
            match decoded.poll_edit() {
                Ok(rest) => working = rest,
                Err(error) => edit_error = Some(error),
            }
        }
        if let Some(error) = edit_error {
            self.error = Some(error);
        }
        if working {
            self.repaint.request_repaint();
        }
    }

    pub fn waveform(&mut self) -> Option<Arc<WaveformPeaks>> {
        self.poll_decode();
        self.poll_edit_work();
        let mut building = false;
        let mut build_error = None;
        if let Some(decoded) = self.decoded.as_mut() {
            match decoded.poll_waveform() {
                Ok(rest) => building = rest,
                Err(error) => build_error = Some(error),
            }
        }
        if let Some(error) = build_error {
            self.error = Some(error);
        }
        if building {
            self.repaint.request_repaint();
        }
        self.decoded
            .as_ref()
            .and_then(|decoded| decoded.waveform.clone())
    }

    pub fn set_output_volume(&mut self, volume: f32, muted: bool) {
        self.volume = volume.clamp(0.0, 100.0);
        self.muted = muted;
        if let Some(gain) = &self.gain {
            gain.gain()
                .set_value(if muted { 0.0 } else { self.volume / 100.0 });
        }
    }

    /// ブラウザーの自動再生制限を、操作に合わせて解除する。
    pub fn resume(&mut self) {
        if let Some(context) = &self.context
            && let Ok(promise) = context.resume()
        {
            wasm_bindgen_futures::spawn_local(async move {
                let _ = JsFuture::from(promise).await;
            });
        }
    }

    /// 音の出力から見た作品時間。音が止まっている間は壁時計で進める。
    pub fn project_position(&mut self, wall_now: f64) -> Option<f64> {
        self.wall_now = wall_now;
        let playback = self.playback.as_mut()?;
        let context = self.context.as_ref()?;
        let state = context.state();
        if state == web_sys::AudioContextState::Suspended {
            self.restart_when_running = true;
        }
        if state == web_sys::AudioContextState::Closed {
            return None;
        }
        let raw_position = if state == web_sys::AudioContextState::Running {
            let rendered = (context.current_time() - playback.start_context_time).max(0.0);
            let position = playback.start_project + rendered;
            (position < playback.end_project).then_some(position)
        } else {
            None
        };
        let latency = output_latency(context);
        let reading = playback.clock.update(wall_now, raw_position, latency);
        self.restart_audio |= reading.restart_audio;
        Some(reading.position)
    }

    /// 再生状態とシークに合わせて曲を動かす。
    pub fn sync(&mut self, transport: &mut Transport, timeline: &Timeline, scrubbing: bool) {
        self.poll_decode();
        self.poll_edit_work();
        let seek = transport.take_seek_request();
        let playing = transport.is_playing();

        let context_running = self
            .context
            .as_ref()
            .is_some_and(|context| context.state() == web_sys::AudioContextState::Running);
        let restart_audio = self.playback.is_some()
            && context_running
            && (self.restart_audio
                || self.restart_when_running
                || *self.context_interrupted.borrow());
        let explicit_start = !self.was_playing || seek.is_some() || self.scrub_stopped;
        let decode_retry = self.playback.is_none() && !self.start_blocked;
        if !scrubbing && playing && restart_audio {
            self.start_blocked = false;
            self.start(transport.seconds(), timeline);
        } else if scrubbing && self.playback.is_some() {
            self.stop();
            self.scrub_stopped = true;
        } else if !scrubbing && playing && (explicit_start || decode_retry) {
            if explicit_start {
                self.start_blocked = false;
            }
            self.start(transport.seconds(), timeline);
            self.scrub_stopped = false;
        } else if !scrubbing && !playing && self.playback.is_some() {
            self.stop();
        }
        self.was_playing = playing;
    }

    fn start(&mut self, seconds: f64, timeline: &Timeline) {
        self.poll_edit_work();
        if self
            .decoded
            .as_ref()
            .is_some_and(|decoded| decoded.edit_work.is_some())
        {
            return;
        }
        let Some((buffer, duration)) = self
            .decoded
            .as_ref()
            .map(|decoded| (decoded.buffer.clone(), decoded.duration))
        else {
            return;
        };
        let project_end = timeline.beat_to_seconds(timeline.end);
        let Some(offset) = sound_position_at(seconds, duration) else {
            self.start_blocked = true;
            return;
        };
        let remaining_sound = duration - offset;
        let remaining_project = project_end - seconds;
        let play_duration = remaining_sound.min(remaining_project);
        if play_duration <= 0.0 {
            self.start_blocked = true;
            return;
        }
        let Some(context) = self.context.clone() else {
            return;
        };
        let Some(gain) = self.gain.clone() else {
            return;
        };
        self.stop();
        self.resume();

        let start_context_time = context.current_time();
        let end_project = seconds + play_duration;
        let result = (|| -> Result<web_sys::AudioBufferSourceNode, JsValue> {
            let source = context.create_buffer_source()?;
            source.set_buffer(Some(&buffer));
            source.connect_with_audio_node(&gain)?;
            source.start_with_when_and_grain_offset_and_grain_duration(
                start_context_time,
                offset,
                play_duration,
            )?;
            Ok(source)
        })();
        match result {
            Ok(source) => {
                self.playback = Some(WebPlayback {
                    source,
                    start_context_time,
                    start_project: seconds,
                    end_project,
                    clock: AudioClock::new(seconds, self.wall_now),
                });
            }
            Err(error) => {
                self.start_blocked = true;
                self.error = Some(format!("Could not play the music: {error:?}"));
            }
        }
    }

    fn stop(&mut self) {
        if let Some(playback) = self.playback.take() {
            let _ = web_sys::AudioScheduledSourceNode::stop(&playback.source);
            let _ = playback.source.disconnect();
        }
        self.restart_audio = false;
        self.restart_when_running = false;
        *self.context_interrupted.borrow_mut() = false;
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}

impl Drop for AppAudio {
    fn drop(&mut self) {
        if let Some(context) = &self.context {
            context.set_onstatechange(None);
        }
        self.state_callback = None;
        self.stop();
    }
}

fn make_decoded(buffer: web_sys::AudioBuffer) -> Result<DecodeSuccess, String> {
    let channel_count = buffer.number_of_channels().clamp(1, 2) as usize;
    let frames = buffer.length() as usize;
    let duration = frames as f64 / f64::from(buffer.sample_rate().max(1.0));
    let source_waveform_builder = (frames > 0)
        .then(|| WebWaveformBuilder::new(buffer.sample_rate() as u32, channel_count, frames));
    Ok(DecodeSuccess {
        source_buffer: buffer.clone(),
        source_duration: duration,
        source_waveform: None,
        source_waveform_builder,
        buffer,
        waveform: None,
        duration,
        rendered_edits: EditList::new(),
        target_edits: EditList::new(),
        snapshots: Vec::new(),
        edit_work: None,
    })
}

fn performance_now() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or_else(js_sys::Date::now, |performance| performance.now())
}

fn output_latency(context: &web_sys::AudioContext) -> f64 {
    let object: &JsValue = context.as_ref();
    for name in ["outputLatency", "baseLatency"] {
        if let Ok(value) = js_sys::Reflect::get(object, &JsValue::from_str(name))
            && let Some(seconds) = value.as_f64()
            && seconds.is_finite()
            && seconds > 0.0
        {
            return seconds;
        }
    }
    0.0
}
