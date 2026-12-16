//! 1zengine のエディター本体。

pub mod app;
pub mod archive;
pub mod document;
pub mod files;
pub mod layout;
pub mod panels;
pub mod text;
pub mod transport;

#[cfg(target_arch = "wasm32")]
mod web_runner;

pub use app::EditorApp;
pub use panels::{Panel, PanelContext};

#[cfg(target_arch = "wasm32")]
pub use web_runner::start;
