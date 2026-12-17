//! 画面を持たない音声編集の計算部。入力はモノラルかステレオのまま扱う。

pub const MAX_AUDIO_FRAMES: usize = 32_000_000;

mod clip;
mod decode;
mod edit;
mod error;
mod resample;
mod wav;
mod waveform;

pub use clip::AudioClip;
pub use decode::decode_audio;
pub use edit::{EditHistory, RenderJob, render};
pub use error::AudioError;
pub use ez_core::{EditList, EditOp};
pub use wav::{WavEncoder, encode_wav16, resample_channel};
pub use waveform::{
    BASE_FRAMES_PER_COLUMN, MAX_WAVEFORM_COLUMNS, MinMax, WaveformPeaks, WaveformPeaksBuilder,
    WaveformPyramidBuilder, WaveformRangeUpdate, WaveformWindow,
};
