use serde_json::Value;

use crate::settings::SettingsStore;

#[cfg(target_arch = "wasm32")]
pub use web::Platform;

#[cfg(not(target_arch = "wasm32"))]
pub struct Platform {
    search: String,
    /// Native has no `window.confirm()`, so `None` keeps the caller's in-page dialog. Tests
    /// script the answer here.
    confirm_answer: Option<bool>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Platform {
    pub fn new() -> Self {
        Self {
            search: String::new(),
            confirm_answer: None,
        }
    }

    pub fn load(&mut self) -> SettingsStore {
        SettingsStore::new(crate::settings::Capabilities {
            touch: false,
            clipboard_write: false,
            media_recorder: false,
            scratch_desktop: false,
        })
    }

    pub fn set_search(&mut self, search: String) {
        self.search = search;
    }

    pub fn settings_search(&self) -> Option<String> {
        Some(self.search.clone()).filter(|search| !search.is_empty())
    }

    pub fn take_hash_search(&self) -> Option<String> {
        None
    }

    pub fn clear_search(&self) {}
    pub fn bind_context(&self, _: &egui::Context) {}

    pub fn stored(&self) -> Option<SettingsStore> {
        None
    }
    pub fn receive(&self) -> Vec<Value> {
        Vec::new()
    }
    pub fn publish(&self, _: &SettingsStore, _: &SettingsStore, _: bool) {}
    pub fn invoke(&self, _: &str, _: &Value) -> Option<Value> {
        None
    }
    pub fn runtime_state(&self) -> Option<crate::runtime::RuntimeState> {
        None
    }
    pub fn reload(&self) -> bool {
        false
    }
    pub fn import_file(&self) -> bool {
        false
    }
    pub fn receive_import(&self) -> Option<Result<String, String>> {
        None
    }
    pub fn export_file(&self, _: &str) -> bool {
        false
    }
    pub fn copy_png(&self, _: &[u8]) -> bool {
        false
    }
    pub fn copy_text(&self, _: &str) -> bool {
        false
    }

    /// The native window has no browser `confirm()`, so this reports `None` and the caller keeps
    /// its in-page dialog. Tests script an answer to exercise the web branch.
    pub fn confirm(&self, _: &str) -> Option<bool> {
        self.confirm_answer
    }

    #[cfg(test)]
    pub(crate) fn set_confirm_answer(&mut self, answer: Option<bool>) {
        self.confirm_answer = answer;
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use std::rc::Rc;

    use js_sys::{Array, Function, Reflect};
    use serde_json::json;
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{
        BroadcastChannel, CustomEvent, CustomEventInit, HtmlAnchorElement, HtmlInputElement,
        MessageEvent,
    };

    use super::*;
    use crate::catalog::{CATALOG, STORAGE_KEY};
    use crate::settings::Capabilities;

    #[derive(Default)]
    pub struct Platform {
        change: Option<BroadcastChannel>,
        reload: Option<BroadcastChannel>,
        received: Rc<RefCell<Vec<Value>>>,
        capabilities: Capabilities,
        context: Rc<RefCell<Option<egui::Context>>>,
        imported: Rc<RefCell<Option<Result<String, String>>>>,
        pending_hash: Rc<RefCell<Option<String>>>,
        on_change: Option<Closure<dyn FnMut(MessageEvent)>>,
        on_storage: Option<Closure<dyn FnMut(web_sys::Event)>>,
        on_pagehide: Option<Closure<dyn FnMut(web_sys::Event)>>,
        on_hashchange: Option<Closure<dyn FnMut(web_sys::Event)>>,
        cached_poll: RefCell<Option<(JsValue, Function)>>,
    }

    impl Platform {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn load(&mut self) -> SettingsStore {
            let Some(window) = web_sys::window() else {
                return SettingsStore::default();
            };
            let browser = JsValue::from(window.clone());
            let has = |key| Reflect::has(&browser, &JsValue::from_str(key)).unwrap_or(false);
            let get = |value: &JsValue, key| {
                Reflect::get(value, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
            };
            let capabilities = Capabilities {
                touch: has("ontouchstart"),
                clipboard_write: get(&get(&get(&browser, "navigator"), "clipboard"), "write")
                    .is_function(),
                media_recorder: get(&browser, "MediaRecorder").is_function(),
                scratch_desktop: false,
            };
            self.capabilities = capabilities;
            self.reload = BroadcastChannel::new("addons-reload").ok();
            if let Some(query) = window
                .location()
                .search()
                .ok()
                .and_then(|query| web_sys::UrlSearchParams::new_with_str(&query).ok())
                .and_then(|params| params.get("addons"))
            {
                let mut store = SettingsStore::new(capabilities);
                store.force_enabled(&query);
                return store;
            }
            self.change = BroadcastChannel::new("addons-change").ok();
            if let Some(channel) = &self.change {
                let received = self.received.clone();
                let context = self.context.clone();
                let handler: Closure<dyn FnMut(MessageEvent)> =
                    Closure::new(move |event: MessageEvent| {
                        if let Some(data) = js_sys::JSON::stringify(&event.data())
                            .ok()
                            .and_then(|json| json.as_string())
                            .and_then(|json| serde_json::from_str::<Value>(&json).ok())
                            && data.get("version").and_then(Value::as_str)
                                == Some(CATALOG.revision.as_str())
                            && let Some(store) = data.get("store").filter(|value| value.is_object())
                        {
                            received.borrow_mut().push(store.clone());
                            if let Some(ctx) = context.borrow().as_ref() {
                                ctx.request_repaint();
                            }
                        }
                    });
                channel.set_onmessage(Some(handler.as_ref().unchecked_ref()));
                self.on_change = Some(handler);
            }
            {
                let change = self.change.clone();
                let reload = self.reload.clone();
                let context = self.context.clone();
                let pagehide: Closure<dyn FnMut(web_sys::Event)> =
                    Closure::new(move |event: web_sys::Event| {
                        let persisted = Reflect::get(&event, &JsValue::from_str("persisted"))
                            .ok()
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if !persisted {
                            if let Some(channel) = &change {
                                channel.set_onmessage(None);
                                channel.close();
                            }
                            if let Some(channel) = &reload {
                                channel.close();
                            }
                            *context.borrow_mut() = None;
                        }
                    });
                let _ = window.add_event_listener_with_callback(
                    "pagehide",
                    pagehide.as_ref().unchecked_ref(),
                );
                self.on_pagehide = Some(pagehide);
            }
            {
                let pending_hash = self.pending_hash.clone();
                let context = self.context.clone();
                let hashchange: Closure<dyn FnMut(web_sys::Event)> =
                    Closure::new(move |_event: web_sys::Event| {
                        let query = web_sys::window()
                            .and_then(|w| w.location().hash().ok())
                            .and_then(|hash| {
                                let raw = hash.strip_prefix('#').unwrap_or("");
                                js_sys::decode_uri_component(raw).ok()?.as_string()
                            })
                            .unwrap_or_default();
                        *pending_hash.borrow_mut() = Some(query);
                        if let Some(ctx) = context.borrow().as_ref() {
                            ctx.request_repaint();
                        }
                    });
                let _ = window.add_event_listener_with_callback(
                    "hashchange",
                    hashchange.as_ref().unchecked_ref(),
                );
                self.on_hashchange = Some(hashchange);
            }
            {
                let received = self.received.clone();
                let context = self.context.clone();
                let capabilities = self.capabilities;
                let storage_handler: Closure<dyn FnMut(web_sys::Event)> =
                    Closure::new(move |event: web_sys::Event| {
                        let key = Reflect::get(&event, &JsValue::from_str("key"))
                            .ok()
                            .and_then(|v| v.as_string());
                        if key.is_some() && key.as_deref() != Some(STORAGE_KEY) {
                            return;
                        }
                        if let Some(storage) = web_sys::window()
                            .and_then(|w| w.local_storage().ok())
                            .flatten()
                            && let Ok(raw) = storage.get_item(STORAGE_KEY)
                        {
                            let raw = raw.unwrap_or_default();
                            let store = SettingsStore::from_local_storage(&raw, capabilities);
                            received
                                .borrow_mut()
                                .push(Value::Object(store.channel_snapshot()));
                            if let Some(ctx) = context.borrow().as_ref() {
                                ctx.request_repaint();
                            }
                        }
                    });
                let _ = window.add_event_listener_with_callback(
                    "storage",
                    storage_handler.as_ref().unchecked_ref(),
                );
                self.on_storage = Some(storage_handler);
            }
            self.stored()
                .unwrap_or_else(|| SettingsStore::new(capabilities))
        }

        pub fn bind_context(&self, ctx: &egui::Context) {
            let mut context = self.context.borrow_mut();
            if context.is_none() {
                *context = Some(ctx.clone());
            }
        }

        pub fn stored(&self) -> Option<SettingsStore> {
            let storage = web_sys::window()?.local_storage().ok()??;
            let raw = storage.get_item(STORAGE_KEY).ok()?.unwrap_or_default();
            Some(SettingsStore::from_local_storage(&raw, self.capabilities))
        }

        pub fn is_settings_page(&self) -> bool {
            web_sys::window().is_some_and(|window| {
                window
                    .location()
                    .pathname()
                    .is_ok_and(|path| super::is_addons_settings_path(&path))
            })
        }

        pub fn settings_search(&self) -> Option<String> {
            let hash = web_sys::window()?.location().hash().ok()?;
            let raw = hash.strip_prefix('#')?;
            js_sys::decode_uri_component(raw).ok()?.as_string()
        }

        pub fn take_hash_search(&self) -> Option<String> {
            self.pending_hash.borrow_mut().take()
        }

        pub fn clear_search(&self) {
            if let Some(window) = web_sys::window()
                && window.location().hash().is_ok_and(|hash| !hash.is_empty())
                && let Ok(history) = window.history()
                && let (Ok(path), Ok(search)) =
                    (window.location().pathname(), window.location().search())
            {
                let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&(path + &search)));
            }
        }

        pub fn receive(&self) -> Vec<Value> {
            std::mem::take(&mut *self.received.borrow_mut())
        }

        pub fn publish(&self, desired: &SettingsStore, active: &SettingsStore, broadcast: bool) {
            let Some(window) = web_sys::window() else {
                return;
            };
            if !desired.is_forced()
                && let Ok(Some(storage)) = window.local_storage()
            {
                let _ = storage.set_item(STORAGE_KEY, &desired.local_storage_json());
            }
            let snapshot = active.runtime_snapshot();
            let init = CustomEventInit::new();
            init.set_detail(&JsValue::from_str(
                &Value::Object(snapshot.clone()).to_string(),
            ));
            if let Ok(event) =
                CustomEvent::new_with_event_init_dict("rustwarp:addon-settings", &init)
            {
                let _ = window.dispatch_event(&event);
            }
            if broadcast
                && let Some(channel) = &self.change
                && let Ok(message) = js_sys::JSON::parse(
                    &json!({
                        "version": CATALOG.revision,
                        "store": desired.channel_snapshot(),
                    })
                    .to_string(),
                )
            {
                let _ = channel.post_message(&message);
            }
        }

        fn controller(&self) -> Option<JsValue> {
            let window = web_sys::window()?;
            let host = Reflect::get(&window, &JsValue::from_str("rustwarpHost")).ok()?;
            Reflect::get(&host, &JsValue::from_str("addons"))
                .ok()
                .filter(JsValue::is_object)
        }

        pub fn invoke(&self, method: &str, args: &Value) -> Option<Value> {
            let controller = self.controller()?;
            let invoke = Reflect::get(&controller, &JsValue::from_str("invoke"))
                .ok()?
                .dyn_into::<Function>()
                .ok()?;
            let result = invoke
                .call2(
                    &controller,
                    &JsValue::from_str(method),
                    &JsValue::from_str(&args.to_string()),
                )
                .ok()?;
            let result = js_sys::JSON::stringify(&result).ok()?.as_string()?;
            serde_json::from_str(&result).ok()
        }

        pub fn runtime_state(&self) -> Option<crate::runtime::RuntimeState> {
            let (controller, func) = {
                let mut cached = self.cached_poll.borrow_mut();
                if cached.is_none()
                    && let Some(controller) = self.controller()
                {
                    let func = Reflect::get(&controller, &JsValue::from_str("pollState"))
                        .ok()
                        .and_then(|v| v.dyn_into::<Function>().ok())
                        .or_else(|| {
                            Reflect::get(&controller, &JsValue::from_str("state"))
                                .ok()
                                .and_then(|v| v.dyn_into::<Function>().ok())
                        });
                    if let Some(func) = func {
                        *cached = Some((controller, func));
                    }
                }
                cached.as_ref()?.clone()
            };
            let value = func.call0(&controller).ok()?;
            let text = value.as_string()?;
            serde_json::from_str(&text).ok()
        }

        pub fn reload(&self) -> bool {
            if let Some(channel) = &self.reload {
                let _ = channel.post_message(&JsValue::NULL);
            }
            if let Some(window) = web_sys::window() {
                if window
                    .location()
                    .pathname()
                    .is_ok_and(|path| super::is_addons_settings_path(&path))
                {
                    return self.reload.is_some();
                }
                return window.location().reload().is_ok();
            }
            false
        }

        pub fn import_file(&self) -> bool {
            let Some(document) = web_sys::window().and_then(|window| window.document()) else {
                return false;
            };
            let Some(input) = document
                .create_element("input")
                .ok()
                .and_then(|element| element.dyn_into::<HtmlInputElement>().ok())
            else {
                return false;
            };
            // scratch-gui addons/settings/settings.jsx:1016-1022
            input.set_type("file");
            input.set_accept(".json,application/json");
            let imported = self.imported.clone();
            let context = self.context.clone();
            let handler = Closure::once_into_js(move |event: web_sys::Event| {
                if let Some(input) = event
                    .target()
                    .and_then(|target| target.dyn_into::<HtmlInputElement>().ok())
                    && let Some(file) = input.files().and_then(|files| files.get(0))
                {
                    spawn_local(async move {
                        let result = JsFuture::from(file.text())
                            .await
                            .ok()
                            .and_then(|value| value.as_string())
                            .ok_or_else(|| "Could not read the addon settings file.".to_owned());
                        *imported.borrow_mut() = Some(result);
                        if let Some(ctx) = context.borrow().as_ref() {
                            ctx.request_repaint();
                        }
                    });
                }
            });
            input.set_onchange(Some(handler.unchecked_ref()));
            // Attach transiently around `.click()` matching upstream `settings.jsx:1019-1021`
            // without `display:none` so Chromium/Playwright always dispatches `filechooser`.
            let _ = input.set_attribute(
                "style",
                "position:fixed;left:-9999px;top:-9999px;opacity:0;pointer-events:none",
            );
            if let Some(body) = document.body() {
                let _ = body.append_child(&input);
                if input.show_picker().is_err() {
                    input.click();
                }
                let _ = body.remove_child(&input);
            } else {
                input.click();
            }
            true
        }

        pub fn receive_import(&self) -> Option<Result<String, String>> {
            self.imported.borrow_mut().take()
        }

        pub fn copy_png(&self, png: &[u8]) -> bool {
            let Some(window) = web_sys::window() else {
                return false;
            };
            let get =
                |value: &JsValue, key: &str| Reflect::get(value, &JsValue::from_str(key)).ok();
            let Some(navigator) = get(&window, "navigator") else {
                return false;
            };
            let Some(clipboard) = get(&navigator, "clipboard") else {
                return false;
            };
            let Some(write) =
                get(&clipboard, "write").and_then(|value| value.dyn_into::<Function>().ok())
            else {
                return false;
            };
            let Some(constructor) =
                get(&window, "ClipboardItem").and_then(|value| value.dyn_into::<Function>().ok())
            else {
                return false;
            };
            let options = web_sys::BlobPropertyBag::new();
            options.set_type("image/png");
            let parts = Array::of1(&js_sys::Uint8Array::from(png));
            let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
            else {
                return false;
            };
            let item = js_sys::Object::new();
            if Reflect::set(&item, &JsValue::from_str("image/png"), &blob).is_err() {
                return false;
            }
            let Ok(item) = Reflect::construct(&constructor, &Array::of1(&item)) else {
                return false;
            };
            if let Ok(promise) = write.call1(&clipboard, &Array::of1(&item))
                && let Ok(promise) = promise.dyn_into::<js_sys::Promise>()
            {
                spawn_local(async move {
                    let _ = JsFuture::from(promise).await;
                });
                return true;
            }
            false
        }

        pub fn copy_text(&self, text: &str) -> bool {
            let Some(window) = web_sys::window() else {
                return false;
            };
            let get =
                |value: &JsValue, key: &str| Reflect::get(value, &JsValue::from_str(key)).ok();
            let Some(navigator) = get(&window, "navigator") else {
                return false;
            };
            let Some(clipboard) = get(&navigator, "clipboard") else {
                return false;
            };
            let Some(write_text) =
                get(&clipboard, "writeText").and_then(|value| value.dyn_into::<Function>().ok())
            else {
                return false;
            };
            if let Ok(promise) = write_text.call1(&clipboard, &JsValue::from_str(text))
                && let Ok(promise) = promise.dyn_into::<js_sys::Promise>()
            {
                spawn_local(async move {
                    let _ = JsFuture::from(promise).await;
                });
                return true;
            }
            false
        }

        /// scratch-blocks asks with the browser's blocking `window.confirm()`
        /// (`scratch-blocks/core/blockly.js:383-385`), so the delete confirmation is that same
        /// native dialog; addon settings use it too (scratch-gui
        /// addons/settings/settings.jsx:566-574). `None` only when the browser has no `window`.
        pub fn confirm(&self, message: &str) -> Option<bool> {
            web_sys::window().and_then(|window| window.confirm_with_message(message).ok())
        }

        pub fn export_file(&self, data: &str) -> bool {
            let Some(anchor) = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.create_element("a").ok())
                .and_then(|anchor| anchor.dyn_into::<HtmlAnchorElement>().ok())
            else {
                return false;
            };
            let parts = Array::of1(&JsValue::from_str(data));
            let options = web_sys::BlobPropertyBag::new();
            options.set_type("application/json");
            let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options)
            else {
                return false;
            };
            let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
                return false;
            };
            anchor.set_href(&url);
            anchor.set_download("rustwarp-addon-settings.json");
            anchor.click();
            let revoke = Closure::once_into_js(move || {
                let _ = web_sys::Url::revoke_object_url(&url);
            });
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    revoke.unchecked_ref(),
                    1000,
                );
            }
            true
        }
    }

    impl Drop for Platform {
        fn drop(&mut self) {
            if let Some(channel) = self.change.take() {
                channel.set_onmessage(None);
                channel.close();
            }
            if let Some(channel) = self.reload.take() {
                channel.close();
            }
            if let Some(handler) = self.on_pagehide.take()
                && let Some(window) = web_sys::window()
            {
                let _ = window.remove_event_listener_with_callback(
                    "pagehide",
                    handler.as_ref().unchecked_ref(),
                );
            }
            if let Some(handler) = self.on_storage.take()
                && let Some(window) = web_sys::window()
            {
                let _ = window.remove_event_listener_with_callback(
                    "storage",
                    handler.as_ref().unchecked_ref(),
                );
            }
            *self.context.borrow_mut() = None;
        }
    }
}

/// Whether `pathname` is the standalone addon settings page.
///
/// Cloudflare Pages serves `addons.html` at the pretty URL `/addons` (it answers
/// `/addons.html` with a 308 redirect to `/addons`), so both forms must match.
#[cfg(any(target_arch = "wasm32", test))]
pub fn is_addons_settings_path(pathname: &str) -> bool {
    let path = pathname.trim_end_matches('/').to_ascii_lowercase();
    path.ends_with("/addons") || path.ends_with("/addons.html")
}

#[cfg(test)]
mod addons_path_tests {
    use super::is_addons_settings_path;

    #[test]
    fn matches_html_and_pretty_urls() {
        assert!(is_addons_settings_path("/addons.html"));
        assert!(is_addons_settings_path("/addons"));
        assert!(is_addons_settings_path("/addons/"));
        assert!(is_addons_settings_path("/sub/Addons.html"));
        assert!(!is_addons_settings_path("/"));
        assert!(!is_addons_settings_path("/editor"));
        assert!(!is_addons_settings_path("/myaddons"));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod native_confirm_tests {
    use super::Platform;

    /// The native window has no browser `confirm()`, so callers must fall back to their own
    /// dialog instead of silently answering yes/no.
    #[test]
    fn native_confirm_reports_no_browser_dialog() {
        let mut platform = Platform::new();
        assert_eq!(platform.confirm("Delete all 3 blocks?"), None);
        platform.set_confirm_answer(Some(true));
        assert_eq!(platform.confirm("Delete all 3 blocks?"), Some(true));
        platform.set_confirm_answer(Some(false));
        assert_eq!(platform.confirm("Delete all 3 blocks?"), Some(false));
    }
}
