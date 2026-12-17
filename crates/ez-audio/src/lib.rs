//! 画面を持たない音声編集の計算部。入力はモノラルかステレオのまま扱う。

mod clip;
mod decode;
mod edit;
mod error;
mod wav;
mod waveform;

pub use clip::AudioClip;
pub use decode::decode_audio;
pub use edit::{EditHistory, EditList, EditOp, RenderJob, render};
pub use error::AudioError;
pub use wav::{encode_wav16, resample_channel};
pub use waveform::{MinMax, WaveformPeaks, WaveformPeaksBuilder, WaveformWindow};
