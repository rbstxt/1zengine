//! ファイルを開く/保存する。ネイティブは `rfd`、Webは `<input type="file">` とダウンロード。

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// 読み込んだ `.1z`。
pub struct Loaded {
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: Vec<u8>,
}

pub enum FileEvent {
    Loaded(Loaded),
    /// 読めなかった。次に読み込みか保存が成功するまで知らせておく。
    Failed(String),
    /// `.1z` ではないので開かなかった。少しのあいだ知らせるだけでよい。
    Rejected(String),
}

/// ダイアログやブラウザーの結果を、次のフレームで受け取るための入れ物。
#[derive(Clone, Default)]
struct Inbox(Arc<Mutex<Vec<FileEvent>>>);

impl Inbox {
    fn push(&self, event: FileEvent) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }

    fn take(&self) -> Vec<FileEvent> {
        std::mem::take(
            &mut *self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

pub enum Saved {
    Path(PathBuf),
    /// Webでは、ダウンロードとして渡す。
    Downloaded,
    Cancelled,
}

#[derive(Default)]
pub struct Files {
    inbox: Inbox,
}

impl Files {
    pub fn take_events(&self) -> Vec<FileEvent> {
        self.inbox.take()
    }

    /// 選んだ結果は [`Files::take_events`] で受け取る。
    pub fn request_open(&self, ctx: &egui::Context) {
        platform::open(&self.inbox, ctx);
    }

    /// ウィンドウに落とされたファイルを読む。結果は [`Files::take_events`] で受け取る。
    pub fn drop_open(&self, dropped: Vec<egui::DroppedFileHandle>, ctx: &egui::Context) {
        let had_files = !dropped.is_empty();
        let file = dropped.into_iter().find(|file| {
            file.path()
                .file_name()
                .is_some_and(|name| is_project_name(&name.to_string_lossy()))
        });
        if let Some(file) = file {
            platform::drop_open(&self.inbox, file, ctx);
        } else if had_files {
            self.inbox
                .push(FileEvent::Rejected("Only .1z files can be opened".into()));
        }
    }

    /// `ask` が真か `path` がないときは、保存先を尋ねる（Webは常にダウンロード）。
    pub fn save(
        &self,
        name: &str,
        bytes: &[u8],
        path: Option<&Path>,
        ask: bool,
    ) -> Result<Saved, String> {
        platform::save(name, bytes, path, ask)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn download_bytes(name: &str, bytes: &[u8]) -> Result<(), String> {
    platform::download(name, bytes)
        .map_err(|error| format!("Could not start the download: {error:?}"))
}

/// 拡張子が `.1z` か。大文字小文字は区別しない。
pub fn is_project_name(name: &str) -> bool {
    name.len() > 3 && name.to_ascii_lowercase().ends_with(".1z")
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use super::*;

    const FILTER_NAME: &str = "1zengine project";

    pub(super) fn open(inbox: &Inbox, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(FILTER_NAME, &["1z"])
            .pick_file()
        else {
            return;
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read(&path) {
            Ok(bytes) => inbox.push(FileEvent::Loaded(Loaded {
                name,
                path: Some(path),
                bytes,
            })),
            Err(error) => inbox.push(FileEvent::Failed(format!(
                "Could not read the file: {error}"
            ))),
        }
        ctx.request_repaint();
    }

    pub(super) fn drop_open(inbox: &Inbox, file: egui::DroppedFileHandle, ctx: &egui::Context) {
        let path = file.path().to_path_buf();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match file.bytes() {
            Ok(bytes) => inbox.push(FileEvent::Loaded(Loaded {
                name,
                path: Some(path),
                bytes,
            })),
            Err(error) => inbox.push(FileEvent::Failed(format!(
                "Could not read the file: {error}"
            ))),
        }
        ctx.request_repaint();
    }

    pub(super) fn save(
        name: &str,
        bytes: &[u8],
        path: Option<&Path>,
        ask: bool,
    ) -> Result<Saved, String> {
        let target = match path {
            Some(path) if !ask => path.to_path_buf(),
            _ => {
                let Some(mut chosen) = rfd::FileDialog::new()
                    .add_filter(FILTER_NAME, &["1z"])
                    .set_file_name(name)
                    .save_file()
                else {
                    return Ok(Saved::Cancelled);
                };
                if !chosen
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("1z"))
                {
                    let mut with_ext = chosen.into_os_string();
                    with_ext.push(".1z");
                    chosen = PathBuf::from(with_ext);
                }
                chosen
            }
        };
        std::fs::write(&target, bytes)
            .map_err(|error| format!("Could not save the file: {error}"))?;
        Ok(Saved::Path(target))
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use super::*;
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::JsFuture;

    pub(super) fn open(inbox: &Inbox, ctx: &egui::Context) {
        if let Err(error) = try_open(inbox.clone(), ctx.clone()) {
            inbox.push(FileEvent::Failed(format!(
                "Could not open the file picker: {error:?}"
            )));
        }
    }

    fn try_open(inbox: Inbox, ctx: egui::Context) -> Result<(), JsValue> {
        let document = web_sys::window()
            .and_then(|window| window.document())
            .ok_or_else(|| JsValue::from_str("document is unavailable"))?;
        let body = document
            .body()
            .ok_or_else(|| JsValue::from_str("body is unavailable"))?;
        let input: web_sys::HtmlInputElement = document.create_element("input")?.dyn_into()?;
        input.set_type("file");
        input.set_accept(".1z");
        input.set_hidden(true);
        body.append_child(&input)?;

        let on_change = Closure::once(move |event: web_sys::Event| {
            let input = event
                .target()
                .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok());
            let Some(input) = input else {
                return;
            };
            let file = input.files().and_then(|files| files.item(0));
            input.remove();
            let Some(file) = file else {
                return;
            };
            wasm_bindgen_futures::spawn_local(async move {
                let name = file.name();
                match JsFuture::from(file.array_buffer()).await {
                    Ok(buffer) => inbox.push(FileEvent::Loaded(Loaded {
                        name,
                        path: None,
                        bytes: js_sys::Uint8Array::new(&buffer).to_vec(),
                    })),
                    Err(error) => inbox.push(FileEvent::Failed(format!(
                        "Could not read the file: {error:?}"
                    ))),
                }
                ctx.request_repaint();
            });
        });
        input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
        on_change.forget();
        input.click();
        Ok(())
    }

    pub(super) fn drop_open(inbox: &Inbox, file: egui::DroppedFileHandle, ctx: &egui::Context) {
        let name = file
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let inbox = inbox.clone();
        let ctx = ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match file.bytes_async().await {
                Ok(bytes) => inbox.push(FileEvent::Loaded(Loaded {
                    name,
                    path: None,
                    bytes,
                })),
                Err(error) => inbox.push(FileEvent::Failed(format!(
                    "Could not read the file: {error}"
                ))),
            }
            ctx.request_repaint();
        });
    }

    pub(super) fn save(
        name: &str,
        bytes: &[u8],
        _path: Option<&Path>,
        _ask: bool,
    ) -> Result<Saved, String> {
        download(name, bytes)
            .map(|()| Saved::Downloaded)
            .map_err(|error| format!("Could not start the download: {error:?}"))
    }

    pub(crate) fn download(name: &str, bytes: &[u8]) -> Result<(), JsValue> {
        let document = web_sys::window()
            .and_then(|window| window.document())
            .ok_or_else(|| JsValue::from_str("document is unavailable"))?;
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("application/octet-stream");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let anchor: web_sys::HtmlAnchorElement = document.create_element("a")?.dyn_into()?;
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.click();
        web_sys::Url::revoke_object_url(&url)
    }
}
