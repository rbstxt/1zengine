use ez_core::BlockId;

/// 変換時に見つかった問題。1 件ずつ返し、実行は始めない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub block: Option<BlockId>,
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(block: Option<BlockId>, message: impl Into<String>) -> Self {
        Self {
            block,
            message: message.into(),
        }
    }
}

/// 実行を止めた理由。無限ループの上限が主。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    pub block: Option<BlockId>,
    pub message: String,
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RuntimeError {}
