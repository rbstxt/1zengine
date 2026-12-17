//! `.1z` の `project.json`。
//!
//! ブロックは入れ子の木で持つ。文には変わらない [`BlockId`] があり、UI の選択、診断、描画命令から
//! 元のブロックを探すために使う。

use serde::{Deserialize, Serialize};

use crate::builtin::Builtin;
use crate::sound::EditList;

/// 書き出す `format` の値。互換性のない変更をしたら増やす。
pub const FORMAT: u32 = 1;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct BlockId(pub u32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format: u32,
    pub name: String,
    pub stage: Stage,
    pub timeline: Timeline,
    pub vars: Vec<Var>,
    pub functions: Vec<Function>,
    /// 開始時に 1 回だけ実行する。
    pub init: Vec<Block>,
    /// 毎フレーム実行し、Render Queue を作る。前のフレームの変数は読めない。
    pub frame: Vec<Block>,
    pub costumes: Vec<Costume>,
    pub sounds: Vec<Sound>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub width: u32,
    pub height: u32,
    /// 再生のフレームレート。演出ごとの間引きは [`Section::fps`]。
    pub fps: f64,
}

/// 時刻はすべて拍で持つ。秒 = `offset + 拍 * 60 / bpm`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub bpm: f64,
    /// 0 拍目までの秒数。
    pub offset: f64,
    /// 再生を終える拍。
    pub end: f64,
    /// 再生する曲。`Project::sounds` の添字。
    pub music: Option<usize>,
    /// 音に合わせて画面を揺らす拍。昇順。
    pub sync: Vec<f64>,
    pub sections: Vec<Section>,
    pub lyrics: Vec<Lyric>,
}

/// タイムラインの区間。`start <= 拍 < end`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// 値があれば、この区間の時刻をこのフレームレートに切り捨てる。
    pub fps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lyric {
    pub beat: f64,
    pub costume: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Var {
    /// `camera.x` のような名前。プロジェクト内で一意。
    pub name: String,
    #[serde(flatten)]
    pub kind: VarKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VarKind {
    /// 1 個の値。
    Scalar,
    /// 長さが固定の配列。添字は 1 から始まる。
    Array { len: usize },
    /// 伸び縮みする配列。添字は 1 から始まる。
    List,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub params: Vec<String>,
    /// 引数を名前の途中へ置く表示の型。`%s` / `%b` が引数の位置。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// 呼び出し側の変数へ書く値の名前。`body` の中では普通の変数として読み書きする。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    /// 関数の中だけで使う変数。呼び出すたびに 0 から始まる。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locals: Vec<String>,
    pub body: Vec<Block>,
    #[serde(default)]
    pub role: FunctionRole,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionRole {
    #[default]
    User,
    /// エンジン付属の演出。呼び出しは見せるが、中身は編集できない。
    Library,
    /// 再生の制御など、UI に出さない関数。
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: BlockId,
    #[serde(flatten)]
    pub stmt: Stmt,
}

/// 代入先、または読み出し元。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// 関数の中では、ローカル変数、出力、`Project::vars` の順に探す。
    pub var: String,
    /// 配列なら添字（1 から始まる）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<Box<Expr>>,
}

/// 代入のしかた。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assign {
    #[default]
    Set,
    Add,
    Mul,
    /// 文字列としてつなぐ。
    Join,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Stmt {
    Assign {
        to: Place,
        how: Assign,
        value: Expr,
    },
    Push {
        list: String,
        value: Expr,
    },
    Clear {
        list: String,
    },
    If {
        cond: Expr,
        then: Vec<Block>,
        #[serde(default, rename = "else")]
        otherwise: Vec<Block>,
    },
    Repeat {
        times: Expr,
        body: Vec<Block>,
    },
    RepeatUntil {
        cond: Expr,
        body: Vec<Block>,
    },
    /// 関数を呼ぶ。再帰はできない。
    Call {
        function: String,
        args: Vec<Expr>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        outputs: Vec<Output>,
    },
    /// 標準ブロック。引数と出力先は [`Builtin::params`] と [`Builtin::outputs`] の順。
    /// 省略した引数は `None`。
    Builtin {
        builtin: Builtin,
        args: Vec<Option<Expr>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        outputs: Vec<Output>,
    },
    /// 今の関数を抜ける。
    Return,
    Comment {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub to: Place,
    #[serde(default)]
    pub how: Assign,
}

/// 式。値の変換と比較は Scratch の規則（`scratch-vm` の `util/cast.js`）に従う。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Expr {
    Num {
        value: f64,
    },
    Text {
        value: String,
    },
    Bool {
        value: bool,
    },
    Read {
        place: Place,
    },
    /// 関数の引数。
    Arg {
        name: String,
    },
    /// 時計の値。
    Clock {
        clock: Clock,
    },
    Binary {
        kind: BinaryOp,
        a: Box<Expr>,
        b: Box<Expr>,
    },
    Not {
        a: Box<Expr>,
    },
    Math {
        kind: MathOp,
        a: Box<Expr>,
    },
    Length {
        a: Box<Expr>,
    },
    ListLength {
        list: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clock {
    /// 区間の fps で切り捨てたあとの拍。
    Beat,
    /// 区間の fps で切り捨てたあとの秒。`Timeline::offset` を引く前の値。
    Seconds,
    /// 今いる [`Section`] の番号（1 から）。どこにもいなければ 0。
    Section,
    /// 今表示する歌詞の番号（1 から）。なければ 0。
    Lyric,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    /// Scratch の剰余。結果の符号は `b` に合わせる。
    Mod,
    Lt,
    Gt,
    Eq,
    And,
    Or,
    Join,
    /// `a` が `b` を含むか。大文字と小文字は区別しない。
    Contains,
    /// `b` の `a` 文字目（1 から）。
    LetterOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MathOp {
    Abs,
    Floor,
    Ceiling,
    Round,
    Sqrt,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Ln,
    Log,
    Exp,
    Exp10,
}

/// 素材の原本は ZIP の `assets/<file>`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Costume {
    pub name: String,
    pub file: String,
    /// 回転の中心。ステージ座標の長さで、左上から測る。
    pub center: [f64; 2],
    /// 等倍での大きさ。ステージ座標の長さ。
    pub size: [f64; 2],
    /// 一覧だけで使うグループ名。再生と `.sb3` へは影響しない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub name: String,
    pub file: String,
    /// 原本へ適用する編集。空なら保存へ書かず、原本をそのまま使う。
    #[serde(default, skip_serializing_if = "EditList::is_empty")]
    pub edits: EditList,
}

impl Project {
    pub fn from_json(json: &str) -> Result<Self, ProjectError> {
        let project: Self = serde_json::from_str(json).map_err(ProjectError::Json)?;
        if project.format != FORMAT {
            return Err(ProjectError::Format(project.format));
        }
        Ok(project)
    }

    pub fn to_json(&self) -> Result<String, ProjectError> {
        serde_json::to_string(self).map_err(ProjectError::Json)
    }
}

impl Timeline {
    pub fn seconds_to_beat(&self, seconds: f64) -> f64 {
        (seconds - self.offset) * self.bpm / 60.0
    }

    pub fn beat_to_seconds(&self, beat: f64) -> f64 {
        self.offset + beat * 60.0 / self.bpm
    }
}

#[derive(Debug)]
pub enum ProjectError {
    Json(serde_json::Error),
    /// 対応していない `format`。
    Format(u32),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => write!(f, "Could not read project.json: {error}"),
            Self::Format(format) => write!(f, "Unsupported project format: {format}"),
        }
    }
}

impl std::error::Error for ProjectError {}
