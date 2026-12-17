//! 1zengine の共通の型。UI、GPU、ファイル入出力には依存しない。
//!
//! - [`project`] … `.1z` の中身（ブロックの木、変数、タイムライン、素材の一覧）
//! - [`builtin`] … 中身を固定した標準ブロックの一覧と引数
//! - [`draw`] … Render Queue に積む 64 バイトの描画命令
//! - [`cast`] … VMと書き出しでそろえる値の変換

pub mod builtin;
pub mod cast;
pub mod draw;
pub mod project;
pub mod sound;

pub use builtin::{Builtin, Param, ParamKind};
pub use draw::{DrawCommand, DrawKind};
pub use project::*;
pub use sound::{EditList, EditOp};
