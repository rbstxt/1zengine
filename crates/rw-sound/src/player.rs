//! `lib/audio/audio-buffer-player.js` 相当の再生。
//!
//! wasm32 では WebAudio の AudioContext で鳴らす（可能なら VM の共有 AudioContext を使う）。
//! `AudioContext` が `suspended` のままでも壁時計フォールバックと `onended` で
//! 必ず終端停止し、未処理 Promise 拒否や無限再描画を起こさない。

#[cfg(target_arch = "wasm32")]
use std::{cell::Cell, rc::Rc};

use crate::audio::AudioBuffer;

#[cfg(not(target_arch = "wasm32"))]
type NativePreview = dyn Fn(&[f32], u32) -> Option<Box<dyn FnOnce()>>;

struct Playback {
    wall_started_at: f64,
    buffer_duration: f64,
    trim_start: f64,
    trim_end: f64,
    #[cfg(not(target_arch = "wasm32"))]
    stop_native: Option<Box<dyn FnOnce()>>,
    #[cfg(target_arch = "wasm32")]
    source: web_sys::AudioBufferSourceNode,
    #[cfg(target_arch = "wasm32")]
    ended: Rc<Cell<bool>>,
    #[cfg(target_arch = "wasm32")]
    _onended: Option<wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>>,
}

#[derive(Default)]
pub struct Player {
    playback: Option<Playback>,
    #[cfg(not(target_arch = "wasm32"))]
    native_preview: Option<Box<NativePreview>>,
    #[cfg(target_arch = "wasm32")]
    context: Option<web_sys::AudioContext>,
    #[cfg(target_arch = "wasm32")]
    owns_context: bool,
}

impl Player {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_native_preview(
        &mut self,
        play: impl Fn(&[f32], u32) -> Option<Box<dyn FnOnce()>> + 'static,
    ) {
        self.stop();
        self.native_preview = Some(Box::new(play));
    }

    /// `AudioBufferPlayer.play(trimStart, trimEnd, ...)`。
    /// `trim_start`/`trim_end` は 0..1、`trim_end > trim_start` を前提とする。
    pub fn play(&mut self, buffer: &AudioBuffer, trim_start: f64, trim_end: f64) {
        self.stop();
        let buffer_duration = buffer.duration();
        if buffer_duration <= 0.0 || buffer.samples.is_empty() {
            return;
        }
        let trim_start = trim_start.clamp(0.0, 1.0);
        let trim_end = trim_end.clamp(0.0, 1.0);
        if trim_end <= trim_start {
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        let stop_native = self.native_preview.as_ref().and_then(|play| {
            let frames = buffer.samples.len() as f64;
            let start = (trim_start * frames).floor() as usize;
            let end = (trim_end * frames).ceil() as usize;
            play(&buffer.samples[start..end], buffer.sample_rate)
        });

        #[cfg(target_arch = "wasm32")]
        let (source, ended, onended) = {
            if self.context.is_none() {
                if let Some(shared) = shared_editor_audio_context() {
                    self.context = Some(shared);
                    self.owns_context = false;
                } else if let Ok(created) = web_sys::AudioContext::new() {
                    self.context = Some(created);
                    self.owns_context = true;
                }
            }
            let Some(context) = &self.context else { return };
            let Some(started) = start_webaudio(context, buffer, trim_start, trim_end) else {
                return;
            };
            started
        };

        self.playback = Some(Playback {
            wall_started_at: wall_time(),
            buffer_duration,
            trim_start,
            trim_end,
            #[cfg(not(target_arch = "wasm32"))]
            stop_native,
            #[cfg(target_arch = "wasm32")]
            source,
            #[cfg(target_arch = "wasm32")]
            ended,
            #[cfg(target_arch = "wasm32")]
            _onended: onended,
        });
    }

    /// 再生を止める。`AudioBufferPlayer.stop()` は onended を呼ばない。
    pub fn stop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(stop) = self
            .playback
            .take()
            .and_then(|playback| playback.stop_native)
        {
            stop();
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(playback) = self.playback.take() {
            web_sys::AudioScheduledSourceNode::set_onended(&playback.source, None);
            let _ = web_sys::AudioScheduledSourceNode::stop(&playback.source);
            let _ = playback.source.disconnect();
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playback.is_some()
    }

    /// 現在の再生位置（サウンド全体に対する 0..1）。終端に達したら `None`。
    ///
    /// `AudioBufferPlayer.update`（scratch-gui lib/audio/audio-buffer-player.js:42-52）は
    /// `Date.now() - startTime` から位置を求める。AudioContext の時計ではなく壁時計を
    /// 使うことで、context が suspended でも音声デバイスが止まっていても TurboWarp と
    /// 同じ速度・位置・終端になる。
    pub fn poll(&mut self) -> Option<f64> {
        let playback = self.playback.as_ref()?;
        #[cfg(target_arch = "wasm32")]
        if playback.ended.get() {
            self.stop();
            return None;
        }
        let elapsed = (wall_time() - playback.wall_started_at).max(0.0);
        let play_duration = playback.buffer_duration * (playback.trim_end - playback.trim_start);
        if elapsed > play_duration + 0.25 {
            self.stop();
            return None;
        }
        let percentage = elapsed / playback.buffer_duration;
        let playhead = percentage + playback.trim_start;
        if playhead < playback.trim_end {
            Some(playhead)
        } else {
            self.stop();
            None
        }
    }
}

fn wall_time() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() / 1000.0
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        #[cfg(target_arch = "wasm32")]
        if let Some(context) = self.context.take()
            && self.owns_context
        {
            let _ = context.close();
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn shared_editor_audio_context() -> Option<web_sys::AudioContext> {
    use wasm_bindgen::{JsCast, JsValue};
    let window = web_sys::window()?;
    let host = js_sys::Reflect::get(&window, &JsValue::from_str("rustwarpHost")).ok()?;
    let getter = js_sys::Reflect::get(&host, &JsValue::from_str("getEditorAudioContext")).ok()?;
    let func = getter.dyn_ref::<js_sys::Function>()?;
    let ctx = func.call0(&host).ok()?;
    ctx.dyn_into::<web_sys::AudioContext>().ok()
}

#[cfg(target_arch = "wasm32")]
fn start_webaudio(
    context: &web_sys::AudioContext,
    buffer: &AudioBuffer,
    trim_start: f64,
    trim_end: f64,
) -> Option<(
    web_sys::AudioBufferSourceNode,
    Rc<Cell<bool>>,
    Option<wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>>,
)> {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};

    // Safely swallow NotAllowedError rejections when autoplay policy suspends AudioContext.
    if let Ok(promise) = context.resume()
        && let Ok(catch_val) = js_sys::Reflect::get(&promise, &JsValue::from_str("catch"))
        && let Ok(catch_fn) = catch_val.dyn_into::<js_sys::Function>()
    {
        let noop = js_sys::Function::new_no_args("");
        let _ = catch_fn.call1(&promise, &noop);
    }
    let audio_buffer = context
        .create_buffer(1, buffer.samples.len() as u32, buffer.sample_rate as f32)
        .ok()?;
    audio_buffer.copy_to_channel(&buffer.samples, 0).ok()?;
    let source: web_sys::AudioBufferSourceNode = context.create_buffer_source().ok()?;
    source.set_buffer(Some(&audio_buffer));
    source
        .connect_with_audio_node(&context.destination())
        .ok()?;
    let ended = Rc::new(Cell::new(false));
    let ended_flag = Rc::clone(&ended);
    let onended = Closure::wrap(Box::new(move |_event: web_sys::Event| {
        ended_flag.set(true);
    }) as Box<dyn FnMut(web_sys::Event)>);
    web_sys::AudioScheduledSourceNode::set_onended(&source, Some(onended.as_ref().unchecked_ref()));
    let duration = buffer.duration();
    let offset = duration * trim_start;
    let play_duration = duration * (trim_end - trim_start);
    source
        .start_with_when_and_grain_offset_and_grain_duration(0.0, offset, play_duration)
        .ok()?;
    Some((source, ended, Some(onended)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playhead_follows_wall_clock_and_stops_at_trim_end() {
        // scratch-gui lib/audio/audio-buffer-player.js:42-52 uses
        // `(Date.now() - startTime) / buffer.duration + trimStart`.
        let long = AudioBuffer::new(vec![0.0; 10_000], 1000);
        let mut player = Player::default();
        player.play(&long, 0.0, 1.0);
        let first = player.poll().expect("playback should start");
        std::thread::sleep(std::time::Duration::from_millis(100));
        let second = player.poll().expect("playback should still be running");
        assert!(first < 0.05, "first playhead {first}");
        assert!(second > first, "playhead must advance: {first} -> {second}");
        assert!(second < 0.3, "playhead must follow wall time: {second}");
        player.stop();

        let short = AudioBuffer::new(vec![0.0; 50], 1000); // 50 ms
        player.play(&short, 0.0, 1.0);
        assert!(player.poll().is_some());
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(player.poll().is_none(), "playhead must stop at trimEnd");
        assert!(!player.is_playing());
    }
}
