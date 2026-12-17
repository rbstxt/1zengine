//! 音声素材の編集記録。原本の音声データは持たず、適用する操作だけを持つ。

use serde::{Deserialize, Serialize};

/// 音声へ順に適用する操作。範囲はフレーム番号で、終わりは含まない。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    /// 範囲だけを残す。
    Trim {
        start: usize,
        end: usize,
    },
    Delete {
        start: usize,
        end: usize,
    },
    Silence {
        start: usize,
        end: usize,
    },
    InsertSilence {
        at: usize,
        len: usize,
    },
    /// 現在の音声から範囲を複写し、`at` へ挿入する。
    InsertCopy {
        start: usize,
        end: usize,
        at: usize,
    },
    /// 現在の音声から範囲を複写し、あとに続く `Paste` で使う。出力は変えない。
    Copy {
        start: usize,
        end: usize,
    },
    /// 直前の `Copy` で複写した音声を `at` へ挿入する。
    Paste {
        at: usize,
    },
    /// `db` は-120から60の範囲に収める。
    Gain {
        start: usize,
        end: usize,
        db: f32,
    },
    FadeIn {
        start: usize,
        end: usize,
    },
    FadeOut {
        start: usize,
        end: usize,
    },
    /// 範囲内の最大値が1.0になるように、左右の比を保って持ち上げる。
    Normalize {
        start: usize,
        end: usize,
    },
    Reverse {
        start: usize,
        end: usize,
    },
    SwapChannels,
    /// モノラルでは `left_db` だけを使う。音量は-120から60dBの範囲に収める。
    ChannelGain {
        start: usize,
        end: usize,
        left_db: f32,
        right_db: f32,
    },
    /// 窓付きsincで速さだけを変える。音の高さも一緒に変わる。
    Speed {
        start: usize,
        end: usize,
        factor: f32,
    },
}

/// 元の音を変えない編集の記録。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct EditList {
    #[serde(default)]
    pub ops: Vec<EditOp>,
}

impl EditList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, op: EditOp) {
        self.ops.push(op);
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sound;

    #[test]
    fn empty_edits_are_not_written_and_old_sound_loads() {
        let sound = Sound {
            name: "音".to_owned(),
            file: "sound.wav".to_owned(),
            edits: EditList::new(),
        };
        let json = serde_json::to_string(&sound).unwrap();
        assert!(!json.contains("edits"));
        let old = r#"{"name":"音","file":"sound.wav"}"#;
        let decoded: Sound = serde_json::from_str(old).unwrap();
        assert!(decoded.edits.is_empty());
    }

    #[test]
    fn edit_list_roundtrip() {
        let mut edits = EditList::new();
        edits.push(EditOp::Trim { start: 12, end: 34 });
        edits.push(EditOp::Gain {
            start: 0,
            end: 10,
            db: -3.0,
        });
        let json = serde_json::to_string(&edits).unwrap();
        assert_eq!(serde_json::from_str::<EditList>(&json).unwrap(), edits);
    }
}
