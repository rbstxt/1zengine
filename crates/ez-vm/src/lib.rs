//! `Project` を、時刻から [`DrawCommand`] の列を作るプログラムへ変換して実行する。
//!
//! `frame` は毎回 `init` の直後から始まる。前のフレームで書いた変数だけを戻し、配列は丸ごとコピーしない。

mod analyze;
mod easing;
mod emit;
mod error;
mod geom;
mod init_reuse;
mod machine;
mod op;
#[cfg(feature = "oracle")]
mod oracle;
mod program;
mod value;

pub use error::{Diagnostic, RuntimeError};
pub use machine::Machine;
#[cfg(feature = "oracle")]
pub use oracle::Oracle;
pub use program::Program;
pub use value::Value;

#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
pub use machine::wasm::WasmFrame;
