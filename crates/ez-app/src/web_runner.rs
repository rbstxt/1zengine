//! ブラウザーでの起動。WebGPUだけを使い、使えない場合はHTML側が理由を示す。

use std::sync::atomic::{AtomicBool, Ordering};

use wasm_bindgen::{JsCast, JsValue};

static UNSAVED_CHANGES: AtomicBool = AtomicBool::new(false);
static CODE_FIND_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_code_find_active(active: bool) {
    CODE_FIND_ACTIVE.store(active, Ordering::Relaxed);
}

pub(crate) fn set_unsaved_changes(dirty: bool) {
    UNSAVED_CHANGES.store(dirty, Ordering::Relaxed);
}

fn show_runtime_error(message: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if let Some(loading) = document.get_element_by_id("loading") {
        let _ = loading.set_attribute("hidden", "");
    }
    if let Some(error) = document.get_element_by_id("error") {
        error.set_text_content(Some(message));
        let _ = error.remove_attribute("hidden");
    }
}

pub(crate) fn web_options() -> eframe::WebOptions {
    let mut options = eframe::WebOptions::default();
    options.wgpu_options.surface = eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY;
    options
}

/// 最初のegui passと並行してGPU deviceの実体を作らせ、初回表示の待ちを減らす。
fn prime_gpu_pipeline(cc: &eframe::CreationContext<'_>) {
    use eframe::egui_wgpu::wgpu;
    let Some(render) = cc.wgpu_render_state.as_ref() else {
        return;
    };
    let device = &render.device;
    device.set_device_lost_callback(|reason, message| {
        if reason == wgpu::DeviceLostReason::Destroyed {
            return;
        }
        web_sys::console::error_1(&JsValue::from_str(&message));
        show_runtime_error(
            "The GPU device was lost. Reload the page. If this keeps happening, close other GPU applications.",
        );
    });
    let queue = &render.queue;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("1zengine GPU warm-up"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("1zengine GPU warm-up"),
    });
    {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("1zengine GPU warm-up"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
    }
    queue.submit(std::iter::once(encoder.finish()));
}

fn register_pagehide_destroy(runner: &eframe::WebRunner) {
    use wasm_bindgen::closure::Closure;
    let Some(window) = web_sys::window() else {
        return;
    };
    let runner = runner.clone();
    let on_pagehide = Closure::wrap(Box::new(move |event: web_sys::Event| {
        let persisted = js_sys::Reflect::get(&event, &JsValue::from_str("persisted"))
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if !persisted {
            runner.destroy();
        }
    }) as Box<dyn FnMut(web_sys::Event)>);
    let _ =
        window.add_event_listener_with_callback("pagehide", on_pagehide.as_ref().unchecked_ref());
    on_pagehide.forget();
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&info.to_string()));
    }));
}

/// eframe が止めない Home などを、canvas に focus があるときだけ止める。
fn install_shortcut_default_guard(window: &web_sys::Window) {
    use wasm_bindgen::closure::Closure;

    let on_keydown = Closure::wrap(Box::new(move |event: web_sys::KeyboardEvent| {
        let on_canvas = event
            .target()
            .is_some_and(|target| target.dyn_into::<web_sys::HtmlCanvasElement>().is_ok());
        if !on_canvas {
            return;
        }
        let key = event.key();
        let lower = key.to_ascii_lowercase();
        let command = event.ctrl_key() || event.meta_key();
        let find_bar = command
            && lower == "f"
            && !event.shift_key()
            && !event.alt_key()
            && CODE_FIND_ACTIVE.load(Ordering::Relaxed);
        let overlaps_browser = matches!(
            key.as_str(),
            " " | "Spacebar" | "Home" | "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"
        ) || command && matches!(lower.as_str(), "o" | "s" | "y" | "z")
            || find_bar;
        if overlaps_browser {
            event.prevent_default();
        }
    }) as Box<dyn FnMut(web_sys::KeyboardEvent)>);
    let _ = window.add_event_listener_with_callback_and_bool(
        "keydown",
        on_keydown.as_ref().unchecked_ref(),
        true,
    );
    on_keydown.forget();
}

fn install_beforeunload_guard(window: &web_sys::Window) {
    use wasm_bindgen::closure::Closure;

    let on_beforeunload = Closure::wrap(Box::new(move |event: web_sys::Event| {
        if !UNSAVED_CHANGES.load(Ordering::Relaxed) {
            return;
        }
        event.prevent_default();
        let target: &JsValue = event.as_ref();
        let _ = js_sys::Reflect::set(
            target,
            &JsValue::from_str("returnValue"),
            &JsValue::from_str(""),
        );
    }) as Box<dyn FnMut(web_sys::Event)>);
    let _ = window
        .add_event_listener_with_callback("beforeunload", on_beforeunload.as_ref().unchecked_ref());
    on_beforeunload.forget();
}

/// web/index.html から `start("ez-canvas")` で呼ぶ。
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn start(canvas_id: String) -> Result<(), JsValue> {
    rw_i18n::force_english();
    install_panic_hook();
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window is unavailable"))?;
    let canvas = window
        .document()
        .and_then(|document| document.get_element_by_id(&canvas_id))
        .ok_or_else(|| JsValue::from_str("canvas is unavailable"))?
        .dyn_into::<web_sys::HtmlCanvasElement>()?;
    install_shortcut_default_guard(&window);
    install_beforeunload_guard(&window);
    let runner = eframe::WebRunner::new();
    register_pagehide_destroy(&runner);
    runner
        .start(
            canvas,
            web_options(),
            Box::new(move |cc| {
                prime_gpu_pipeline(cc);
                cc.egui_ctx.request_repaint();
                Ok(Box::new(crate::EditorApp::new(cc)))
            }),
        )
        .await?;
    Ok(())
}
