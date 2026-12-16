//! Startup profiling spans for widgets that run before `rw-app`'s per-frame
//! `?perf=1` marks.
//!
//! `rw-app` installs `window.__rustwarpPerfSpan` only when the page runs with
//! `?perf=1`; every call here is a no-op otherwise. Each span name is emitted
//! once per page, so a widget that runs on every frame reports its first
//! (cold) call, which is the one the startup benchmark measures.

use std::{cell::RefCell, collections::HashSet};

#[cfg(target_arch = "wasm32")]
fn profiling() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering};
    use wasm_bindgen::{JsCast as _, JsValue};
    static ENABLED: AtomicU8 = AtomicU8::new(0);
    match ENABLED.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let global = js_sys::global();
            let has = js_sys::Reflect::get(&global, &JsValue::from_str("__rustwarpPerfSpan"))
                .map(|value| value.dyn_into::<js_sys::Function>().is_ok())
                .unwrap_or(false);
            ENABLED.store(if has { 1 } else { 2 }, Ordering::Relaxed);
            has
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn profiling() -> bool {
    false
}

/// Start a span, or `None` when profiling is off.
pub(crate) fn start() -> Option<f64> {
    if !profiling() {
        return None;
    }
    #[cfg(target_arch = "wasm32")]
    {
        Some(js_sys::Date::now())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

thread_local! {
    static EMITTED: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

/// Report a span through `__rustwarpPerfSpan`, once per name per page.
pub(crate) fn span(name: &'static str, start: Option<f64>) {
    let Some(start) = start else {
        return;
    };
    let first = EMITTED.with_borrow_mut(|emitted| emitted.insert(name));
    if !first {
        return;
    }
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{JsCast as _, JsValue};
        let global = js_sys::global();
        let Ok(callback) = js_sys::Reflect::get(&global, &JsValue::from_str("__rustwarpPerfSpan"))
            .and_then(|value| value.dyn_into::<js_sys::Function>())
        else {
            return;
        };
        let _ = callback.call3(
            &global,
            &JsValue::from_str(name),
            &JsValue::from_f64(start),
            &JsValue::from_f64(js_sys::Date::now()),
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (name, start);
    }
}

/// Time one UI pass or section of a pass when the scroll benchmark is attached.
pub fn scroll_span(name: &'static str) -> ScrollSpan {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{JsCast as _, JsValue};

        thread_local! {
            static REPORT: Option<js_sys::Function> = js_sys::Reflect::get(
                &js_sys::global(), &JsValue::from_str("__rustwarpScrollPerf")
            ).ok().and_then(|value| value.dyn_into().ok());
            static CLOCK: Option<web_sys::Performance> =
                web_sys::window().and_then(|window| window.performance());
        }

        ScrollSpan(REPORT.with(|report| {
            let report = report.as_ref()?;
            let clock = CLOCK.with(Clone::clone)?;
            let start = clock.now();
            Some((name, report.clone(), clock, start))
        }))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = name;
        ScrollSpan()
    }
}

pub struct ScrollSpan(
    #[cfg(target_arch = "wasm32")]
    Option<(&'static str, js_sys::Function, web_sys::Performance, f64)>,
);

impl Drop for ScrollSpan {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some((name, report, clock, start)) = &self.0 {
            use wasm_bindgen::JsValue;
            let _ = report.call3(
                &JsValue::UNDEFINED,
                &JsValue::from_str(name),
                &JsValue::from_f64(*start),
                &JsValue::from_f64(clock.now()),
            );
        }
    }
}

/// Report the viewport's real position so the benchmark can verify that input scrolled it.
pub(crate) fn scroll_offset(view: &'static str, offset: f32) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{JsCast as _, JsValue};
        thread_local! {
            static REPORT: Option<js_sys::Function> = js_sys::Reflect::get(
                &js_sys::global(), &JsValue::from_str("__rustwarpScrollOffset")
            ).ok().and_then(|value| value.dyn_into().ok());
        }
        REPORT.with(|report| {
            if let Some(report) = report {
                let _ = report.call2(
                    &JsValue::UNDEFINED,
                    &JsValue::from_str(view),
                    &JsValue::from_f64(f64::from(offset)),
                );
            }
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (view, offset);
}
