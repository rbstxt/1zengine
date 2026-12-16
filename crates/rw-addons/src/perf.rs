//! Browser-only User Timing spans for the Addon Settings startup.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(inline_js = r#"
const enabled = new URLSearchParams(location.search).get('perf') === '1';
let painted = false;

export function addonSpanStart(name) {
    return enabled && (!painted || name !== 'addons-icons') ? performance.now() : -1;
}

export function addonSpanEnd(name, start) {
    performance.measure('rustwarp:' + name, {start, end: performance.now()});
    if (name === 'addons-first-layout' && !painted) {
        painted = true;
        // The first pass returns to eframe before it submits the canvas.
        requestAnimationFrame(() => performance.mark('rustwarp:addons-first-frame'));
    }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = addonSpanStart)]
    fn start(name: &str) -> f64;
    #[wasm_bindgen(js_name = addonSpanEnd)]
    fn end(name: &str, time: f64);
}

pub(crate) struct Span {
    #[cfg(target_arch = "wasm32")]
    name: &'static str,
    #[cfg(target_arch = "wasm32")]
    time: f64,
}

pub(crate) fn span(_name: &'static str) -> Span {
    Span {
        #[cfg(target_arch = "wasm32")]
        name: _name,
        #[cfg(target_arch = "wasm32")]
        time: start(_name),
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for Span {
    fn drop(&mut self) {
        if self.time >= 0.0 {
            end(self.name, self.time);
        }
    }
}
