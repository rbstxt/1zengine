//! 「Load from your computer」のファイル選択。
//!
//! - native: `rfd` のネイティブダイアログで `.sb3` / `.sb2` / `.sb` を選び、`Command::LoadProject` を送る
//! - wasm32: ホストの `loadProjectFile` を呼ぶ（`.sb,.sb2,.sb3` とタイトル自動設定をホスト側で処理する）。

use rw_bridge::Runtime;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pick_and_load(rt: &mut dyn Runtime) {
    let picked = rfd::FileDialog::new()
        .add_filter("Scratch project", &["sb3", "sb2", "sb"])
        .add_filter("All files", &["*"])
        .pick_file();
    let Some(path) = picked else { return };
    match std::fs::read(&path) {
        Ok(bytes) => rt.send(rw_core::Command::LoadProject { bytes }),
        Err(error) => log::warn!("failed to read {}: {error}", path.display()),
    }
}

/// 選択されたファイルのバイト列。互換性のためのスタブ（wasm32 はホスト側で直接ロードする）。
pub(crate) fn take_pending() -> Vec<Vec<u8>> {
    Vec::new()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn pick_and_load(rt: &mut dyn Runtime) {
    rt.send(rw_core::Command::Raw {
        method: "loadProjectFile".into(),
        args_json: "[]".into(),
    });
}
