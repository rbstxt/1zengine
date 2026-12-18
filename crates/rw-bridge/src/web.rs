//! `window.rustwarpHost` との接続。JS 側の契約は docs/bridge.md を参照。

use rw_core::{Command, Event};
use serde_json::value::RawValue;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

const TAG_WORKSPACE_BINARY: u8 = 1;
const TAG_COSTUME_THUMBNAIL: u8 = 2;
const TAG_SOUND_SAMPLES: u8 = 3;
const TAG_SOUND_DATA: u8 = 4;
const TAG_PROJECT_SAVED: u8 = 5;

pub struct WebRuntime {
    host: js_sys::Object,
    send_fn: Option<js_sys::Function>,
    poll_fn: Option<js_sys::Function>,
    poll_binary_fn: Option<js_sys::Function>,
    set_stage_rect_fn: Option<js_sys::Function>,
    get_extension_menu_fn: Option<js_sys::Function>,
    set_stage_input_blocked_fn: Option<js_sys::Function>,
    last_stage_rect: Option<Option<[f32; 4]>>,
    last_input_blocked: Option<(bool, bool, Vec<[i32; 4]>)>,
}

impl WebRuntime {
    pub fn connect() -> Option<Self> {
        let window = web_sys::window()?;
        let host = js_sys::Reflect::get(&window, &JsValue::from_str("rustwarpHost")).ok()?;
        if host.is_undefined() {
            return None;
        }
        let host: js_sys::Object = host.dyn_into().ok()?;
        let get_fn = |name: &str| {
            js_sys::Reflect::get(&host, &JsValue::from_str(name))
                .ok()
                .and_then(|v| v.dyn_into::<js_sys::Function>().ok())
        };
        Some(Self {
            send_fn: get_fn("send"),
            poll_fn: get_fn("poll"),
            poll_binary_fn: get_fn("pollBinary"),
            set_stage_rect_fn: get_fn("setStageRect"),
            get_extension_menu_fn: get_fn("getExtensionMenu"),
            set_stage_input_blocked_fn: get_fn("setStageInputBlocked"),
            last_stage_rect: None,
            last_input_blocked: None,
            host,
        })
    }

    fn call_fn(&self, func: Option<&js_sys::Function>, name: &str, arg: &JsValue) -> Option<JsValue> {
        let f = func?;
        match f.call1(&self.host, arg) {
            Ok(value) => Some(value),
            Err(error) => {
                log::error!("rustwarpHost.{name} failed: {error:?}");
                None
            }
        }
    }

    fn call(&self, name: &str, arg: &JsValue) -> Option<JsValue> {
        let f = js_sys::Reflect::get(&self.host, &JsValue::from_str(name)).ok()?;
        let f: js_sys::Function = f.dyn_into().ok()?;
        self.call_fn(Some(&f), name, arg)
    }
}

/// Wake the application when a host event arrives between egui frames.
pub fn wake_on_events(repaint: impl Fn() + 'static) {
    if let Some(runtime) = WebRuntime::connect() {
        let active = std::cell::Cell::new(false);
        let callback: Closure<dyn Fn()> = Closure::wrap(Box::new(move || {
            if active.replace(true) {
                return;
            }
            repaint();
            active.set(false);
        }));
        runtime.call("setEventCallback", callback.as_ref().unchecked_ref());
        callback.forget();
    }
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        let end = self.pos.checked_add(4)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(u32::from_le_bytes(slice.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.u32()? as usize;
        let end = self.pos.checked_add(len)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn string(&mut self) -> Option<String> {
        let raw = self.bytes()?;
        Some(String::from_utf8_lossy(raw).into_owned())
    }

    fn f32_vec(&mut self) -> Option<Vec<f32>> {
        let count = self.u32()? as usize;
        let byte_len = count.checked_mul(4)?;
        let end = self.pos.checked_add(byte_len)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        let mut out = Vec::with_capacity(count);
        for chunk in slice.chunks_exact(4) {
            out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        Some(out)
    }
}

fn decode_binary_batch(bytes: &[u8], out: &mut Vec<Event>) {
    let mut r = BinReader::new(bytes);
    while r.remaining() > 0 {
        let Some(tag) = r.u8() else { break };
        let event = match tag {
            TAG_WORKSPACE_BINARY => {
                let (Some(target), Some(data)) = (r.string(), r.bytes()) else {
                    break;
                };
                Event::WorkspaceBinary {
                    target,
                    data: data.to_vec(),
                }
            }
            TAG_COSTUME_THUMBNAIL => {
                // `target`, `index`, `asset_id`, `width`, `height`, then `width * height * 4`
                // straight-alpha RGBA bytes (empty and `0 x 0` for a failure reply). Sending
                // pixels instead of a PNG removes the host's `canvas.toBlob` encode and the
                // decoder's `createImageBitmap` step from the frame path.
                let (
                    Some(target),
                    Some(index),
                    Some(asset_id),
                    Some(width),
                    Some(height),
                    Some(rgba),
                ) = (
                    r.string(),
                    r.u32(),
                    r.string(),
                    r.u32(),
                    r.u32(),
                    r.bytes(),
                )
                else {
                    break;
                };
                // An inconsistent raster is a failure, not a satisfied raster: storing it would
                // latch the tile blank and stop it from ever requesting the asset again.
                let image = (width > 0 && height > 0)
                    .then(|| (width as usize).checked_mul(height as usize))
                    .flatten()
                    .and_then(|pixels| pixels.checked_mul(4))
                    .filter(|expected| *expected == rgba.len())
                    .map(|_| rw_core::ThumbnailImage {
                        width,
                        height,
                        rgba: rgba.into(),
                    });
                Event::CostumeThumbnail {
                    target,
                    index: index as usize,
                    asset_id,
                    image: image.map(std::sync::Arc::new),
                }
            }
            TAG_SOUND_SAMPLES => {
                let (Some(target), Some(index), Some(asset_id), Some(sample_rate), Some(n_ch)) =
                    (r.string(), r.u32(), r.string(), r.u32(), r.u32())
                else {
                    break;
                };
                if n_ch > 64 {
                    break;
                }
                let mut channels = Vec::with_capacity(n_ch as usize);
                let mut ok = true;
                for _ in 0..n_ch {
                    if let Some(ch) = r.f32_vec() {
                        channels.push(ch);
                    } else {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    break;
                }
                Event::SoundSamples {
                    target,
                    index: index as usize,
                    asset_id,
                    sample_rate,
                    channels,
                }
            }
            TAG_SOUND_DATA => {
                let (
                    Some(target),
                    Some(index),
                    Some(name),
                    Some(rate),
                    Some(channels),
                    Some(size),
                    Some(samples),
                ) = (
                    r.string(),
                    r.u32(),
                    r.string(),
                    r.u32(),
                    r.u32(),
                    r.u32(),
                    r.f32_vec(),
                )
                else {
                    break;
                };
                Event::SoundData {
                    target,
                    index: index as usize,
                    name,
                    samples,
                    rate,
                    channels,
                    size: size as usize,
                }
            }
            TAG_PROJECT_SAVED => {
                let Some(data) = r.bytes() else { break };
                Event::ProjectSaved {
                    bytes: data.to_vec(),
                }
            }
            _ => {
                log::warn!("Unknown binary event tag: {tag}");
                break;
            }
        };
        out.push(event);
    }
}

impl super::Runtime for WebRuntime {
    fn send(&mut self, cmd: Command) {
        if let Ok(json) = serde_json::to_string(&cmd) {
            self.call_fn(self.send_fn.as_ref(), "send", &JsValue::from_str(&json));
        }
    }

    fn stage_recording_status(&self) -> Option<String> {
        self.call("stageRecordingStatus", &JsValue::UNDEFINED)
            .and_then(|value| value.as_string())
    }

    fn take_stage_question_focus(&self) -> bool {
        self.call("takeStageQuestionFocus", &JsValue::UNDEFINED)
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    }

    fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();

        // 1. JSON event queue (fast-path skip serde_json when empty "[]").
        if let Some(json) = self
            .call_fn(self.poll_fn.as_ref(), "poll", &JsValue::UNDEFINED)
            .and_then(|v| v.as_string())
            && json.len() > 2
        {
            match serde_json::from_str::<Vec<&RawValue>>(&json) {
                Ok(pending) => {
                    events.reserve(pending.len());
                    for raw in pending {
                        match serde_json::from_str(raw.get()) {
                            Ok(event) => events.push(event),
                            Err(error) => log::warn!("Skipping runtime event: {error}"),
                        }
                    }
                }
                Err(error) => log::error!("Invalid runtime event batch: {error}"),
            }
        }

        // 2. Binary event queue (workspaces, sound PCM, saved .sb3).
        if let Some(val) = self.call_fn(
            self.poll_binary_fn.as_ref(),
            "pollBinary",
            &JsValue::UNDEFINED,
        ) && !val.is_null()
            && !val.is_undefined()
            && let Ok(u8_arr) = val.dyn_into::<js_sys::Uint8Array>()
            && u8_arr.length() > 0
        {
            let bytes = u8_arr.to_vec();
            decode_binary_batch(&bytes, &mut events);
        }

        events
    }

    fn set_stage_rect(&mut self, rect: Option<[f32; 4]>) {
        if self.last_stage_rect == Some(rect) {
            return;
        }
        self.last_stage_rect = Some(rect);
        let json = serde_json::to_string(&rect).unwrap_or_default();
        self.call_fn(
            self.set_stage_rect_fn.as_ref(),
            "setStageRect",
            &JsValue::from_str(&json),
        );
    }

    fn extension_menu_options(&self, opcode: &str, field: &str) -> Option<Vec<(String, String)>> {
        let f = self.get_extension_menu_fn.as_ref()?;
        let val = f
            .call2(
                &self.host,
                &JsValue::from_str(opcode),
                &JsValue::from_str(field),
            )
            .ok()?;
        let json = val.as_string()?;
        serde_json::from_str::<Vec<(String, String)>>(&json).ok()
    }

    fn set_stage_input_blocked(
        &mut self,
        modal_open: bool,
        popup_open: bool,
        popup_rects: &[[f32; 4]],
    ) {
        let rounded: Vec<[i32; 4]> = popup_rects
            .iter()
            .map(|r| {
                [
                    r[0].round() as i32,
                    r[1].round() as i32,
                    r[2].round() as i32,
                    r[3].round() as i32,
                ]
            })
            .collect();
        let next = (modal_open, popup_open, rounded);
        if self.last_input_blocked.as_ref() == Some(&next) {
            return;
        }
        let rects_json = serde_json::to_string(&next.2).unwrap_or_else(|_| "[]".into());
        self.last_input_blocked = Some(next);
        if let Some(f) = self.set_stage_input_blocked_fn.as_ref()
            && let Err(error) = f.call3(
                &self.host,
                &JsValue::from_bool(modal_open),
                &JsValue::from_bool(popup_open),
                &JsValue::from_str(&rects_json),
            )
        {
            log::error!("rustwarpHost.setStageInputBlocked failed: {error:?}");
        }
    }
}
