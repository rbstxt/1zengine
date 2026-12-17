//! Web版の曲再生。復号は `decodeAudioData` に任せ、位置は `AudioContext.currentTime` から読む。

use std::{cell::RefCell, rc::Rc, sync::Arc};

use ez_core::{Project, Timeline};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::{
    archive::Assets,
    audio::{WaveformPeaks, sound_position_at},
    transport::Transport,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct MusicKey {
    generation: u64,
    index: usize,
    file: String,
}

#[derive(Clone)]
struct DecodeSuccess {
    buffer: web_sys::AudioBuffer,
    waveform: Arc<WaveformPeaks>,
    duration: f64,
}

struct PendingDecode {
    outcome: Rc<RefCell<Option<Result<DecodeSuccess, String>>>>,
}

struct WebPlayback {
    source: web_sys::AudioBufferSourceNode,
    start_context_time: f64,
    start_project: f64,
    end_project: f64,
}

pub struct AppAudio {
    repaint: egui::Context,
    key: Option<MusicKey>,
    pending: Option<PendingDecode>,
    decoded: Option<DecodeSuccess>,
    context: Option<web_sys::AudioContext>,
    gain: Option<web_sys::GainNode>,
    playback: Option<WebPlayback>,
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
            gain: None,
            playback: None,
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
        let file = project
            .sounds
            .get(index)
            .map(|sound| sound.file.clone())
            .unwrap_or_default();
        let key = MusicKey {
            generation,
            index,
            file,
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.clear_project();
        self.key = Some(key);
        let Some(sound) = project.sounds.get(index) else {
            self.error = Some("タイムラインの曲の番号が範囲外です".into());
            return;
        };
        let Some(bytes) = assets.get(&sound.file).cloned() else {
            self.error = Some(format!("曲の素材がありません: {}", sound.file));
            return;
        };
        let Some(context) = self.context() else {
            return;
        };
        let array = js_sys::Uint8Array::from(&bytes[..]);
        let promise = match context.decode_audio_data(&array.buffer()) {
            Ok(promise) => promise,
            Err(error) => {
                self.error = Some(format!("曲の復号を始められませんでした: {error:?}"));
                return;
            }
        };
        let outcome = Rc::new(RefCell::new(None));
        let pending_outcome = Rc::clone(&outcome);
        let repaint = self.repaint.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let decoded = match JsFuture::from(promise).await {
                Ok(value) => value
                    .dyn_into::<web_sys::AudioBuffer>()
                    .map_err(|value| format!("曲の復号結果が不正です: {value:?}"))
                    .and_then(|buffer| make_decoded(buffer)),
                Err(error) => Err(format!("曲を復号できませんでした: {error:?}")),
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
                self.error = Some(format!("音を出す環境を作れませんでした: {error:?}"));
                return None;
            }
        };
        let gain = match context.create_gain() {
            Ok(gain) => gain,
            Err(error) => {
                self.error = Some(format!("音量の調整を作れませんでした: {error:?}"));
                return None;
            }
        };
        if let Err(error) = gain.connect_with_audio_node(&context.destination()) {
            self.error = Some(format!("音の出力へつなげませんでした: {error:?}"));
            return None;
        }
        gain.gain()
            .set_value(if self.muted { 0.0 } else { self.volume / 100.0 });
        self.gain = Some(gain);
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
            Ok(decoded) => self.decoded = Some(decoded),
            Err(error) => self.error = Some(error),
        }
    }

    pub fn waveform(&mut self) -> Option<Arc<WaveformPeaks>> {
        self.poll_decode();
        self.decoded
            .as_ref()
            .map(|decoded| decoded.waveform.clone())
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

    /// 音の出力から見た作品時間。曲が鳴っていないときは `None`。
    pub fn project_position(&self) -> Option<f64> {
        let playback = self.playback.as_ref()?;
        let context = self.context.as_ref()?;
        match context.state() {
            web_sys::AudioContextState::Suspended => return Some(playback.start_project),
            web_sys::AudioContextState::Closed => return None,
            web_sys::AudioContextState::Running => {}
            _ => return None,
        }
        let rendered = (context.current_time() - playback.start_context_time).max(0.0);
        let audible = (rendered - output_latency(context)).max(0.0);
        let position = playback.start_project + audible;
        (position < playback.end_project).then_some(position)
    }

    /// 再生状態とシークに合わせて曲を動かす。
    pub fn sync(&mut self, transport: &mut Transport, timeline: &Timeline, scrubbing: bool) {
        self.poll_decode();
        let seek = transport.take_seek_request();
        let playing = transport.is_playing();

        let explicit_start = !self.was_playing || seek.is_some() || self.scrub_stopped;
        let decode_retry = self.playback.is_none() && !self.start_blocked;
        if scrubbing && self.playback.is_some() {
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
        let Some(decoded) = self.decoded.clone() else {
            return;
        };
        let project_end = timeline.beat_to_seconds(timeline.end);
        let Some(offset) = sound_position_at(seconds, decoded.duration) else {
            self.start_blocked = true;
            return;
        };
        let remaining_sound = decoded.duration - offset;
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

        let buffer = decoded.buffer.clone();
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
                });
            }
            Err(error) => {
                self.start_blocked = true;
                self.error = Some(format!("曲を再生できませんでした: {error:?}"));
            }
        }
    }

    fn stop(&mut self) {
        if let Some(playback) = self.playback.take() {
            let _ = web_sys::AudioScheduledSourceNode::stop(&playback.source);
            let _ = playback.source.disconnect();
        }
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}

impl Drop for AppAudio {
    fn drop(&mut self) {
        self.stop();
    }
}

fn make_decoded(buffer: web_sys::AudioBuffer) -> Result<DecodeSuccess, String> {
    let channel_count = buffer.number_of_channels().clamp(1, 2);
    let mut channels = Vec::with_capacity(channel_count as usize);
    for channel in 0..channel_count {
        let data = buffer
            .get_channel_data(channel)
            .map_err(|error| format!("波形を読めませんでした: {error:?}"))?;
        channels.push(data);
    }
    let channel_refs: Vec<&[f32]> = channels.iter().map(Vec::as_slice).collect();
    let waveform = WaveformPeaks::from_channels(buffer.sample_rate() as u32, &channel_refs);
    let frames = buffer.length() as f64;
    let duration = frames / f64::from(buffer.sample_rate().max(1.0));
    Ok(DecodeSuccess {
        buffer,
        waveform,
        duration,
    })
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
