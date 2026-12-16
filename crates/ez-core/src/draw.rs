//! Render Queue の描画命令。
//!
//! 並び順がそのまま重ね順になる。座標は Scratch のステージ座標（中央が原点、上が +y、480x360）、
//! 角度は度。カメラは VM が適用済みなので、レンダラーは座標をそのまま使う。

use bytemuck::{Pod, Zeroable};

/// 描画命令の種類。`DrawCommand::kind` に入る値。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrawKind {
    /// コスチューム。Scratch のスタンプと同じ見た目にする。
    ///
    /// - `a` = x, y, size（100 が等倍）, direction（Scratch の向き。90 が回転なし、時計回り）
    /// - `b` = color, fisheye, whirl, pixelate（Scratch の効果の値）
    /// - `c` = mosaic, brightness, ghost, 0
    Costume = 0,
    /// 線。両端を直角に切った長方形。1 個で描き切るので、半透明でも濃さが均一になる。
    ///
    /// - `a` = x1, y1, x2, y2
    /// - `b` = width, 0, 0, 0
    /// - `c` = 乗算前の r, g, b, a（0..1、sRGB のまま合成する）
    Line = 1,
    /// 扇形または輪。
    ///
    /// 格子の周期はステージ座標の長さで、0 なら格子なし。格子は斜め 45 度の縞で、図形の中心を
    /// 基準に、図形の向きと一緒に回る（`docs/engine.md` の「格子」）。
    ///
    /// - `a` = x, y, 内側の半径, 外側の半径
    /// - `b` = 開始角, 終了角（度。0 が上、時計回り。差が 360 以上なら輪）, 格子の周期, 格子の向き
    /// - `c` = r, g, b, a
    Arc = 2,
    /// 中を抜いた正多角形、星、矢印。
    ///
    /// - `a` = x, y, 内側の倍率, 外側の倍率（[`ShapeKind::points`] に掛けるステージ座標の長さ）
    /// - `b` = 向き（Scratch の direction）, [`ShapeKind`] の番号, 格子の周期, 内側だけを回す角度（時計回り）
    /// - `c` = r, g, b, a
    Shape = 3,
    /// 線の影。`Line` と同じ引数で、`b.y` にぼかしの半径を持つ。
    /// `c.a` は線の不透明度で、描画時に影の中心をその 0.06 倍にする。
    SoftLine = 4,
    /// コスチュームの形を 1 色で塗る。`a` は `Costume` と同じ、`c` = r, g, b, a。
    Tint = 5,
}

/// `DrawKind::Shape` の形。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShapeKind {
    Rect = 0,
    Hex = 1,
    StarA = 2,
    StarB = 3,
    Arrow = 4,
}

impl ShapeKind {
    /// 輪郭の頂点。x は右、y は下が正で、向きが 90 のときの形。
    // 0.707… は元のコスチュームの座標で、45 度の頂点がたまたま定数と同じになる
    #[allow(clippy::approx_constant)]
    pub const fn points(self) -> &'static [[f32; 2]] {
        match self {
            Self::Rect => &[[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
            Self::Hex => &[
                [0.0, -1.0],
                [0.866_025_4, -0.5],
                [0.866_025_4, 0.5],
                [0.0, 1.0],
                [-0.866_025_4, 0.5],
                [-0.866_025_4, -0.5],
            ],
            Self::StarA => &[
                [0.0, -1.0],
                [0.255_122_28, -0.615_919_7],
                [0.707_106_8, -0.707_106_8],
                [0.615_919_7, -0.255_122_28],
                [1.0, 0.0],
                [0.615_919_7, 0.255_122_28],
                [0.707_106_8, 0.707_106_8],
                [0.255_122_28, 0.615_919_7],
                [0.0, 1.0],
                [-0.255_122_28, 0.615_919_7],
                [-0.707_106_8, 0.707_106_8],
                [-0.615_919_7, 0.255_122_28],
                [-1.0, 0.0],
                [-0.615_919_7, -0.255_122_28],
                [-0.707_106_8, -0.707_106_8],
                [-0.255_122_28, -0.615_919_7],
            ],
            Self::StarB => &[
                [0.0, -1.0],
                [0.25, -0.433_012_7],
                [0.866_025_4, -0.5],
                [0.5, 0.0],
                [0.866_025_4, 0.5],
                [0.25, 0.433_012_7],
                [0.0, 1.0],
                [-0.25, 0.433_012_7],
                [-0.866_025_4, 0.5],
                [-0.5, 0.0],
                [-0.866_025_4, -0.5],
                [-0.25, -0.433_012_7],
            ],
            Self::Arrow => &[
                [0.0, 0.0],
                [1.668_178_6, -0.331_821_36],
                [2.0, 0.0],
                [1.668_178_6, 0.331_821_36],
            ],
        }
    }
}

/// GPU のインスタンスバッファへそのまま送る 64 バイトの命令。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct DrawCommand {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    /// [`DrawKind`] の番号。
    pub kind: u32,
    /// `Project::costumes` の添字。`DrawKind::Costume` 以外では 0。
    pub costume: u32,
    /// この命令を出したブロック。ステージの絵からブロックを探すために使う。
    pub block: u32,
    pub reserved: u32,
}

const _: () = assert!(std::mem::size_of::<DrawCommand>() == 64);

impl DrawCommand {
    pub fn costume(costume: u32, x: f32, y: f32, size: f32, direction: f32) -> Self {
        Self {
            a: [x, y, size, direction],
            kind: DrawKind::Costume as u32,
            costume,
            ..Self::default()
        }
    }

    /// 何も見えない命令か。大きさや画面外の判定はコスチュームの寸法が要るのでレンダラーが行う。
    pub fn is_transparent(&self) -> bool {
        if self.kind == DrawKind::Costume as u32 {
            self.c[2] >= 100.0
        } else {
            self.c[3] <= 0.0
        }
    }
}
