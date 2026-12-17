//! 中身を固定した標準ブロック。
//!
//! 引数名、種類、既定値をここだけで定義し、UI、VM、sb3 の書き出しが同じ表を見る。
//! 計算式の仕様は `docs/engine.md`。

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Builtin {
    Easing,
    BatchEasing,
    Queue,
    HsvaQueue,
    Effect,
    Cbg,
    Line,
    Arc,
    Shape,
    Shockwave,
    Rotate,
    Distance,
    Direction,
    Clamp,
    Bezier,
}

/// 引数の値が表すもの。入力欄の見た目と、タイムラインでの扱いを決める。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Number,
    /// 拍。次の引数が [`ParamKind::Duration`] なら、2 つで 1 つの範囲になる。
    Beat,
    /// 拍で数えた長さ。
    Duration,
    Angle,
    /// 百分率。100 が等倍。
    Percent,
    /// 色相。0..100 で 1 周する。続く彩度、明度、透明度と合わせて 1 つの色になる。
    Hue,
    Saturation,
    Value,
    /// 幽霊の効果。0 が不透明、100 が透明。
    Ghost,
    /// コスチューム名。
    Costume,
    Flag,
    /// 決まった文字列のどれか。
    Choice(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultValue {
    Num(f64),
    Text(&'static str),
    Flag(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub name: &'static str,
    /// UI に出す名前。
    pub label: &'static str,
    pub kind: ParamKind,
    pub default: DefaultValue,
}

pub const EASING_KINDS: &[&str] = &["In", "Out", "InOut", "CircIn", "CircOut", "Elastic"];
pub const SHAPE_KINDS: &[&str] = &["Rect", "Hex", "StarA", "StarB", "Arrow"];
/// 衝撃波の形。円、半円、四分円、八分円、多角形と星、内側が回る四角。
pub const SHOCKWAVE_KINDS: &[&str] = &[
    "Circle", "Half", "Quarter", "Eighth", "Rect", "Hex", "StarA", "StarB", "RB",
];
/// `BatchEasing` の順番。前から、後ろから、`offset_power` で間隔を変える、その逆向き。
pub const BATCH_ORDERS: &[&str] = &["forward", "backward", "curve_in", "curve_out"];

const fn num(name: &'static str, label: &'static str, kind: ParamKind, default: f64) -> Param {
    Param {
        name,
        label,
        kind,
        default: DefaultValue::Num(default),
    }
}

const fn text(
    name: &'static str,
    label: &'static str,
    kind: ParamKind,
    default: &'static str,
) -> Param {
    Param {
        name,
        label,
        kind,
        default: DefaultValue::Text(default),
    }
}

const fn flag(name: &'static str, label: &'static str) -> Param {
    Param {
        name,
        label,
        kind: ParamKind::Flag,
        default: DefaultValue::Flag(false),
    }
}

const X: Param = num("x", "x", ParamKind::Number, 0.0);
const Y: Param = num("y", "y", ParamKind::Number, 0.0);
const X1: Param = num("x1", "x1", ParamKind::Number, 0.0);
const Y1: Param = num("y1", "y1", ParamKind::Number, 0.0);
const X2: Param = num("x2", "x2", ParamKind::Number, 0.0);
const Y2: Param = num("y2", "y2", ParamKind::Number, 0.0);
const DIRECTION: Param = num("direction", "dir", ParamKind::Angle, 90.0);
const SIZE: Param = num("size", "size", ParamKind::Percent, 100.0);
const COSTUME: Param = text("costume", "costume", ParamKind::Costume, "");
const INNER: Param = num("inner", "inner", ParamKind::Number, 0.0);
const OUTER: Param = num("outer", "outer", ParamKind::Number, 100.0);
const H: Param = num("h", "H", ParamKind::Hue, 0.0);
const S: Param = num("s", "S", ParamKind::Saturation, 0.0);
const V: Param = num("v", "V", ParamKind::Value, 100.0);
const A: Param = num("a", "A", ParamKind::Ghost, 0.0);
const NO_CAMERA: Param = flag("no_camera", "NoCam");
const KIND: Param = text("kind", "type", ParamKind::Choice(EASING_KINDS), "InOut");
const START: Param = num("start", "st", ParamKind::Beat, 0.0);
const LENGTH: Param = num("length", "lt", ParamKind::Duration, 1.0);
const FROM: Param = num("from", "sv", ParamKind::Number, 0.0);
const TO: Param = num("to", "ev", ParamKind::Number, 1.0);
const OFFSET: Param = num("offset", "Offset", ParamKind::Number, 0.0);
const POWER: Param = num("power", "Power", ParamKind::Number, 3.0);
const SPEED: Param = num("speed", "Speed", ParamKind::Number, 1.0);

/// 省略した Shockwave の長さ（秒）。
pub const SHOCKWAVE_DEFAULT_SECONDS: f64 = 1.2;

/// 省略した Shockwave の長さを拍へ直す。
pub fn shockwave_default_length(bpm: f64) -> f64 {
    SHOCKWAVE_DEFAULT_SECONDS * bpm / 60.0
}

/// `const fn` の呼び出しを含む配列を静的な参照にする。
macro_rules! list {
    ($($param:expr),* $(,)?) => {
        const { &[$($param),*] }
    };
}

impl Builtin {
    pub const ALL: [Self; 15] = [
        Self::Easing,
        Self::BatchEasing,
        Self::Queue,
        Self::HsvaQueue,
        Self::Effect,
        Self::Cbg,
        Self::Line,
        Self::Arc,
        Self::Shape,
        Self::Shockwave,
        Self::Rotate,
        Self::Distance,
        Self::Direction,
        Self::Clamp,
        Self::Bezier,
    ];

    /// ブロックに出す名前。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Easing => "Easing",
            Self::BatchEasing => "Batch Easing",
            Self::Queue => "Queue",
            Self::HsvaQueue => "HSVA Queue",
            Self::Effect => "Effect",
            Self::Cbg => "CBG",
            Self::Line => "Line",
            Self::Arc => "Arc",
            Self::Shape => "Shape",
            Self::Shockwave => "SW",
            Self::Rotate => "Rotate2D",
            Self::Distance => "Distance2D",
            Self::Direction => "Direction2D",
            Self::Clamp => "Clamp",
            Self::Bezier => "Bezier",
        }
    }

    pub const fn params(self) -> &'static [Param] {
        const EFFECT_COLOR: Param = num("color", "Color", ParamKind::Hue, 0.0);
        const BRIGHTNESS: Param = num("brightness", "Brightness", ParamKind::Number, 0.0);
        const GHOST: Param = num("ghost", "Ghost", ParamKind::Ghost, 0.0);
        match self {
            Self::Easing => list![KIND, START, LENGTH, FROM, TO, OFFSET, POWER, SPEED],
            Self::BatchEasing => list![
                num("count", "count", ParamKind::Number, 1.0),
                KIND,
                START,
                LENGTH,
                FROM,
                TO,
                OFFSET,
                num("offset_step", "Step", ParamKind::Number, 0.0),
                POWER,
                SPEED,
                text("order", "order", ParamKind::Choice(BATCH_ORDERS), "forward"),
                num("offset_power", "curve strength", ParamKind::Number, 1.0),
            ],
            Self::Queue => list![
                X,
                Y,
                DIRECTION,
                SIZE,
                COSTUME,
                NO_CAMERA,
                flag("no_color", "NoColor"),
            ],
            Self::HsvaQueue => list![
                X,
                Y,
                DIRECTION,
                SIZE,
                COSTUME,
                NO_CAMERA,
                flag("no_hue", "NoHue"),
                H,
                S,
                V,
                A,
            ],
            Self::Effect => list![
                EFFECT_COLOR,
                BRIGHTNESS,
                GHOST,
                num("fisheye", "Fisheye", ParamKind::Number, 0.0),
                num("whirl", "Swirl", ParamKind::Number, 0.0),
                num("pixelate", "Pixel", ParamKind::Number, 0.0),
                num("mosaic", "Mosaic", ParamKind::Number, 0.0),
            ],
            Self::Cbg => list![EFFECT_COLOR, BRIGHTNESS, GHOST],
            Self::Line => list![
                X1,
                Y1,
                X2,
                Y2,
                num("width", "Width", ParamKind::Number, 1.0),
                H,
                S,
                V,
                A,
                flag("weighted", "Weighted"),
                flag("shadow", "Shadow"),
                NO_CAMERA,
            ],
            Self::Arc => list![
                X,
                Y,
                num("start_angle", "start", ParamKind::Angle, 0.0),
                num("end_angle", "end", ParamKind::Angle, 360.0),
                INNER,
                OUTER,
                H,
                S,
                V,
                A,
                NO_CAMERA,
            ],
            Self::Shape => list![
                text("shape", "type", ParamKind::Choice(SHAPE_KINDS), "Rect"),
                X,
                Y,
                INNER,
                OUTER,
                DIRECTION,
                H,
                S,
                V,
                A,
                NO_CAMERA,
            ],
            Self::Shockwave => list![
                text(
                    "shape",
                    "type",
                    ParamKind::Choice(SHOCKWAVE_KINDS),
                    "Circle"
                ),
                num("start", "start", ParamKind::Number, 0.0),
                LENGTH,
                X,
                Y,
                DIRECTION,
                SIZE,
                num("grid", "grid", ParamKind::Percent, 0.0),
                H,
                S,
                V,
                A,
                flag("no_shadow", "NoShadow"),
                num("stroke_width", "Stroke Width", ParamKind::Number, 0.0),
                num("stroke_h", "stroke H", ParamKind::Hue, 0.0),
                num("stroke_s", "stroke S", ParamKind::Saturation, 0.0),
                num("stroke_v", "stroke V", ParamKind::Value, 100.0),
                num("stroke_a", "stroke A", ParamKind::Ghost, 0.0),
                NO_CAMERA,
            ],
            Self::Rotate => list![
                X,
                Y,
                num("angle", "angle", ParamKind::Angle, 0.0),
                num("scale", "x scale", ParamKind::Number, 1.0),
            ],
            Self::Distance | Self::Direction => list![X1, Y1, X2, Y2],
            Self::Clamp => list![
                num("value", "value", ParamKind::Number, 0.0),
                num("min", "min", ParamKind::Number, 0.0),
                num("max", "max", ParamKind::Number, 1.0),
            ],
            Self::Bezier => list![
                text("points", "points", ParamKind::Number, ""),
                num("t", "t", ParamKind::Number, 0.0),
            ],
        }
    }

    /// 出力先の名前。`Stmt::Builtin::outputs` の順。
    pub const fn outputs(self) -> &'static [&'static str] {
        match self {
            Self::Easing | Self::Distance | Self::Direction | Self::Clamp => &["result"],
            // 配列の先頭の要素。ここから `count` 個へ順に書く。
            Self::BatchEasing => &["first"],
            Self::Rotate | Self::Bezier => &["x", "y"],
            _ => &[],
        }
    }

    pub fn param_index(self, name: &str) -> Option<usize> {
        self.params().iter().position(|param| param.name == name)
    }
}

/// 標準ブロックが直接読む変数。名前を変えたり消したりできない。値は毎フレームの初めに戻る。
pub const CAMERA_VARS: &[(&str, f64)] = &[
    ("camera.x", 0.0),
    ("camera.y", 0.0),
    ("camera.zoom", 1.0),
    ("camera.direction", 0.0),
    ("shake.x", 0.0),
    ("shake.y", 0.0),
    ("shake.zoom", 1.0),
    ("shake.direction", 0.0),
    // すべての色に足す色相。0..100 で 1 周する。
    ("hue", 0.0),
];
