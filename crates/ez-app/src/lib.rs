//! 1zengine のエディター本体。

pub mod app;
pub mod archive;
pub mod audio;
mod audio_fallback;
#[cfg(not(target_arch = "wasm32"))]
mod audio_native;
#[cfg(target_arch = "wasm32")]
mod audio_web;
pub mod blocks_panel;
pub mod chrome;
mod costume_list;
pub mod costumes_panel;
mod dialog;
pub mod document;
pub mod export;
pub mod files;
pub mod layout;
pub mod panels;
pub mod shortcuts;
pub mod sound_icons;
pub mod sound_panel;
pub mod stage;
pub mod stage_quality;
pub mod stage_vm;
pub mod text;
pub mod time_ranges;
pub mod transport;

#[cfg(target_arch = "wasm32")]
mod web_runner;

pub use app::EditorApp;
pub use panels::{Panel, PanelContext};

#[cfg(target_arch = "wasm32")]
pub use web_runner::start;
