//! TurboWarp Extension Gallery metadata fetcher and localStorage favorite persistence.
//!
//! Mirrors `containers/extension-library.jsx` and `components/library/library.jsx`.

use std::{collections::HashMap, sync::Arc};

use rw_core::LibraryKind;
use serde::Deserialize;

use super::data::{Credit, Item};

#[allow(dead_code)]
pub const GALLERY_URL: &str =
    "https://extensions.turbowarp.org/generated-metadata/extensions-v0.json";
const GALLERY_BASE: &str = "https://extensions.turbowarp.org/";

/// `components/library/library.jsx`: `tw:library-favorites:${id}`.
#[allow(dead_code)]
pub fn favorites_storage_key(kind: LibraryKind) -> &'static str {
    match kind {
        LibraryKind::Sprite => "tw:library-favorites:spriteLibrary",
        LibraryKind::Costume => "tw:library-favorites:costumeLibrary",
        LibraryKind::Backdrop => "tw:library-favorites:backdropLibrary",
        LibraryKind::Sound => "tw:library-favorites:soundLibrary",
        LibraryKind::Extension => "tw:library-favorites:extensionLibrary",
    }
}

pub fn load_favorites(kind: LibraryKind) -> Option<Vec<String>> {
    #[cfg(target_arch = "wasm32")]
    {
        let storage = web_sys::window()?.local_storage().ok()??;
        let raw = storage.get_item(favorites_storage_key(kind)).ok()??;
        serde_json::from_str::<Vec<String>>(&raw).ok()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = kind;
        None
    }
}

pub fn save_favorites(kind: LibraryKind, favorites: &[String]) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten())
            && let Ok(json) = serde_json::to_string(favorites)
        {
            let _ = storage.set_item(favorites_storage_key(kind), &json);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (kind, favorites);
    }
}

// ---------------------------------------------------------------------------
// Extension gallery JSON schema & parser
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryResponse {
    #[serde(default)]
    pub extensions: Vec<GalleryExtension>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryCredit {
    pub name: String,
    #[serde(default)]
    pub link: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryExtension {
    pub slug: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub name_translations: HashMap<String, String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub description_translations: HashMap<String, String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub original: Vec<GalleryCredit>,
    #[serde(default)]
    pub by: Vec<GalleryCredit>,
    #[serde(default)]
    pub docs: bool,
    #[serde(default)]
    pub samples: Vec<String>,
    #[serde(default)]
    pub scratch_compatible: bool,
}

impl GalleryExtension {
    /// Convert a gallery metadata entry into a library `Item` translated for `locale`.
    pub fn to_item(&self, locale: &str) -> Item {
        let name = self
            .name_translations
            .get(locale)
            .cloned()
            .unwrap_or_else(|| self.name.clone());
        let description = self
            .description_translations
            .get(locale)
            .cloned()
            .unwrap_or_else(|| self.description.clone());
        let image_path = self.image.as_deref().unwrap_or("images/unknown.svg");
        let icon_url = format!("{GALLERY_BASE}{image_path}");
        let credits: Vec<Credit> = self
            .original
            .iter()
            .chain(self.by.iter())
            .map(|c| Credit {
                name: c.name.clone(),
                link: c.link.clone(),
            })
            .collect();
        let docs_uri = self.docs.then(|| format!("{GALLERY_BASE}{}", self.slug));
        let samples: Vec<(String, String)> = self
            .samples
            .iter()
            .map(|sample| {
                let encoded = encode_uri_component(sample);
                // Sample projects live on the TurboWarp extension gallery, and only
                // its editor knows how to load them (`?project_url=`).
                let href = format!(
                    "https://turbowarp.org/editor?project_url={GALLERY_BASE}samples/{encoded}.sb3"
                );
                (href, sample.clone())
            })
            .collect();

        Item {
            name,
            description,
            tags: vec!["tw".into()],
            icon_url: Some(icon_url),
            featured: true,
            incompatible_with_scratch: !self.scratch_compatible,
            credits,
            docs_uri,
            samples,
            extension_id: Some(self.id.clone()),
            extension_url: Some(format!("{GALLERY_BASE}{}.js", self.slug)),
            ..Default::default()
        }
    }
}

#[allow(dead_code)]
pub fn parse_gallery_json(json: &str) -> Result<Vec<GalleryExtension>, serde_json::Error> {
    let parsed: GalleryResponse = serde_json::from_str(json)?;
    Ok(parsed
        .extensions
        .into_iter()
        .filter(|ext| ext.id != "faceSensing")
        .collect())
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if unreserved {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Async fetch state machine (wasm32 uses browser fetch; native uses offline fallback)
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum GalleryStatus {
    /// Still within the 750ms grace window (`containers/extension-library.jsx:105`); library shows a loading spinner.
    Waiting,
    /// Still loading past 750ms (`containers/extension-library.jsx:105`); show built-in extensions + "Loading extension gallery..." card.
    TimedOutLoading,
    /// Loaded and cached; show built-in extensions + galleryMore + gallery items.
    Loaded(Arc<[GalleryExtension]>),
    /// Offline or HTTP/parse error; show built-in extensions + galleryError card.
    Error,
}

#[cfg(target_arch = "wasm32")]
mod fetch_impl {
    use std::{cell::RefCell, sync::Arc};

    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    use super::{GALLERY_URL, GalleryExtension, GalleryStatus, parse_gallery_json};

    #[derive(Default)]
    struct State {
        cached: Option<Arc<[GalleryExtension]>>,
        in_flight: bool,
        failed: bool,
        started_at: f64,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::new(State::default());
    }

    pub fn poll(ctx: &egui::Context) -> GalleryStatus {
        let now = ctx.input(|i| i.time);
        let mut need_start = false;
        let mut remaining = 0.0;
        let status = STATE.with(|cell| {
            let mut st = cell.borrow_mut();
            if let Some(items) = &st.cached {
                return GalleryStatus::Loaded(items.clone());
            }
            if st.failed {
                return GalleryStatus::Error;
            }
            if !st.in_flight {
                st.in_flight = true;
                st.started_at = now;
                need_start = true;
            }
            remaining = 0.75 - (now - st.started_at);
            if remaining <= 0.0 {
                GalleryStatus::TimedOutLoading
            } else {
                GalleryStatus::Waiting
            }
        });

        if need_start {
            let ctx = ctx.clone();
            spawn_local(async move {
                let result = fetch_gallery().await;
                STATE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    st.in_flight = false;
                    match result {
                        Ok(items) => {
                            st.cached = Some(items.into());
                            st.failed = false;
                        }
                        Err(err) => {
                            log::warn!("Extension gallery fetch failed: {err}");
                            st.failed = true;
                        }
                    }
                });
                ctx.request_repaint();
            });
        }
        if matches!(status, GalleryStatus::Waiting) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        }

        status
    }

    /// Reset transient failure state when closing the extension library so reopening retries.
    pub fn on_closed() {
        STATE.with(|cell| {
            let mut st = cell.borrow_mut();
            if !st.in_flight {
                st.failed = false;
            }
        });
    }

    async fn fetch_gallery() -> Result<Vec<GalleryExtension>, String> {
        let window = web_sys::window().ok_or_else(|| "no window".to_owned())?;
        let resp_val = JsFuture::from(window.fetch_with_str(GALLERY_URL))
            .await
            .map_err(|e| format!("{e:?}"))?;
        let resp: web_sys::Response = resp_val
            .dyn_into()
            .map_err(|_| "invalid response".to_owned())?;
        if !resp.ok() {
            return Err(format!("HTTP status {}", resp.status()));
        }
        let text_promise = resp.text().map_err(|e| format!("{e:?}"))?;
        let text_val = JsFuture::from(text_promise)
            .await
            .map_err(|e| format!("{e:?}"))?;
        let text = text_val
            .as_string()
            .ok_or_else(|| "non-string body".to_owned())?;
        parse_gallery_json(&text).map_err(|e| e.to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod fetch_impl {
    use super::GalleryStatus;

    pub fn poll(_ctx: &egui::Context) -> GalleryStatus {
        GalleryStatus::Error
    }

    pub fn on_closed() {}
}

pub fn poll_gallery(ctx: &egui::Context) -> GalleryStatus {
    fetch_impl::poll(ctx)
}

pub fn on_extension_library_closed() {
    fetch_impl::on_closed();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_keys_match_turbowarp() {
        assert_eq!(
            favorites_storage_key(LibraryKind::Sprite),
            "tw:library-favorites:spriteLibrary"
        );
        assert_eq!(
            favorites_storage_key(LibraryKind::Costume),
            "tw:library-favorites:costumeLibrary"
        );
        assert_eq!(
            favorites_storage_key(LibraryKind::Backdrop),
            "tw:library-favorites:backdropLibrary"
        );
        assert_eq!(
            favorites_storage_key(LibraryKind::Sound),
            "tw:library-favorites:soundLibrary"
        );
        assert_eq!(
            favorites_storage_key(LibraryKind::Extension),
            "tw:library-favorites:extensionLibrary"
        );
    }

    #[test]
    fn parses_gallery_metadata_and_filters_face_sensing() {
        let raw = r#"{
            "extensions": [
                {
                    "slug": "lab/face-sensing",
                    "id": "faceSensing",
                    "name": "Face Sensing",
                    "description": "Built-in"
                },
                {
                    "slug": "fetch",
                    "id": "fetch",
                    "name": "Fetch",
                    "nameTranslations": { "ja": "フェッチ" },
                    "description": "Make requests.",
                    "descriptionTranslations": { "ja": "リクエストを送る。" },
                    "image": "images/fetch.svg",
                    "by": [{ "name": "GarboMuffin", "link": "https://example.com" }],
                    "docs": true,
                    "samples": ["Hello World"],
                    "scratchCompatible": false
                }
            ]
        }"#;
        let exts = parse_gallery_json(raw).expect("valid gallery JSON");
        assert_eq!(exts.len(), 1);
        let item = exts[0].to_item("ja");
        assert_eq!(item.name, "フェッチ");
        assert_eq!(item.description, "リクエストを送る。");
        assert_eq!(
            item.extension_url.as_deref(),
            Some("https://extensions.turbowarp.org/fetch.js")
        );
        assert_eq!(
            item.icon_url.as_deref(),
            Some("https://extensions.turbowarp.org/images/fetch.svg")
        );
        assert_eq!(
            item.docs_uri.as_deref(),
            Some("https://extensions.turbowarp.org/fetch")
        );
        assert_eq!(item.credits.len(), 1);
        assert_eq!(item.credits[0].name, "GarboMuffin");
        assert_eq!(item.credits[0].link.as_deref(), Some("https://example.com"));
        assert_eq!(item.samples.len(), 1);
        assert!(item.samples[0].0.contains("Hello%20World.sb3"));
        assert!(item.incompatible_with_scratch);
    }
}
