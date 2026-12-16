//! # RustWarp サウンドエディタ
//!
//! TurboWarp (scratch-gui) の「音」タブ右側のサウンドエディタを再現する。
//! サウンド一覧（asset panel）は `rw-gui::asset_list` の担当で、このクレートは詳細ペインだけを描く。
//!
//! ## ランタイムとの契約
//!
//! JS ブリッジ（`rw-bridge` / `web/`）は `Command::Raw` の `method` と `args_json` を解釈する。
//! `args_json` は scratch-vm のメソッド引数に対応した JSON。
//!
//! | method | args_json | 意味 |
//! |---|---|---|
//! | `getSoundBuffer` | `[soundIndex, targetId]` | 選択サウンドの PCM を要求。応答は `Event::SoundData` |
//! | `updateSoundBuffer` | `[soundIndex, {"channels":[[f32...]],"sampleRate":r}, targetId]` | 編集後の PCM を反映（JS 側で AudioBuffer と WAV を作る） |
//! | `renameSound` | `[soundIndex, name, targetId]` | 名前変更 |
//! | `addSound` | `[{"name":"...","samples":[f32...],"sampleRate":r}, targetId]` | Copy to New。新しいサウンドを追加 |
//! | `duplicateSound` | `[soundIndex, targetId]` | （一覧側が使う。参考） |
//! | `deleteSound` | `[soundIndex, targetId]` | （一覧側が使う。参考） |
//!
//! ブリッジは次のイベントを返す:
//!
//! - `Event::SoundData { target, index, name, samples, rate, channels, size }`
//!   サウンドの PCM（AudioBuffer の 0 番目のチャンネル）。`channels` は AudioBuffer の
//!   チャンネル数、`size` は WAV アセットのバイト数。
//! - `Event::TargetsUpdate` — 名前・サンプル数・レートの更新に使う。
//!
//! JS 側は `updateSoundBuffer` で従来どおり `wav-encoder` を使って WAV を作ること
//! （[`audio::AudioBuffer::encode_wav`] と同じバイト列になる）。編集の結果として
//! `SoundData` を送り返す必要はない（ローカルのバッファが正であり、送ると再生が止まる）。
//!
//! ## 使い方
//!
//! `rw-app` は Sounds タブが選択されている間、毎フレーム [`Editor::show`] を呼ぶ。
//! サウンド一覧で選択が変わったら [`Editor::set_selected_index`] を呼ぶ。
//! ランタイムから届いたイベントは [`Editor::on_event`] に渡す。

pub mod audio;
pub mod demo;
pub mod effects;
pub mod player;
pub mod waveform;

mod editor;

pub use editor::Editor;
