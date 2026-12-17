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
            Self::EmptyInput => write!(f, "音声データが空です"),
            Self::UnsupportedFormat(message) => write!(f, "対応していない形式です: {message}"),
            Self::DecodeFailed(message) => write!(f, "音声を復号できませんでした: {message}"),
            Self::InvalidClip(message) => write!(f, "音声データが不正です: {message}"),
            Self::InvalidOperation(message) => write!(f, "編集操作が不正です: {message}"),
            Self::EncodeFailed(message) => write!(f, "音声を書き出せませんでした: {message}"),
            Self::UnfinishedRender => write!(f, "描画の途中です"),
        }
    }
}

impl std::error::Error for AudioError {}
