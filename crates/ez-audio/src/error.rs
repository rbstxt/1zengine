use std::fmt;

/// 音声の読み込み、編集、書き出しの失敗。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    EmptyInput,
    UnsupportedFormat(String),
    DecodeFailed(String),
    InvalidClip(String),
    InvalidOperation(String),
    EncodeFailed(String),
    UnfinishedRender,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "The audio data is empty"),
            Self::UnsupportedFormat(message) => write!(f, "Unsupported format: {message}"),
            Self::DecodeFailed(message) => write!(f, "Could not decode the audio: {message}"),
            Self::InvalidClip(message) => write!(f, "The audio data is invalid: {message}"),
            Self::InvalidOperation(message) => {
                write!(f, "The edit operation is invalid: {message}")
            }
            Self::EncodeFailed(message) => write!(f, "Could not encode the audio: {message}"),
            Self::UnfinishedRender => write!(f, "Rendering is unfinished"),
        }
    }
}

impl std::error::Error for AudioError {}
