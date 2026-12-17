# 標準ブロックの計算

`crates/ez-core/src/builtin.rs` の各ブロックが行う計算です。VM と sb3 の書き出しは、この文書に合わせます。

`beat` は区間の fps で切り捨てたあとの拍、角度は度、`toNumber` は Scratch の数値変換（空文字と NaN は 0）です。

## Easing

出力 `result` への代入のしかた（`Assign`）は出力側が持ちます。

```text
t   = clamp((beat - offset - start) / length, 0, 1)
pow(a, b) = exp(ln(a) * b)        // a = 0 のとき、b > 0 なら 0、b = 0 なら toNumber(NaN) = 0

In      : e = pow(t, power)
Out     : e = 1 - pow(1 - t, power)
CircIn  : e = 1 - sqrt(1 - pow(t, power))
CircOut : e = sqrt(1 - pow(1 - t, power))
結果    : e * (to - from) + from

InOut   : 前半 In (start,            length / 2, from, (from + to) / 2)
        + 後半 Out(start + length/2, length / 2, 0,    (from + to) / 2 - from)

Elastic : k = Out を 1 から 0 へ（同じ start, length, offset, power）
          p = max(0, (beat - offset - start) * 360 * speed)
          結果 = cos(p) * (from - to) * k + to
```

- `length` が 0 のときは、`start` で値が切り替わります。分子が負なら `t = 0`、0 以上なら `t = 1` です。0 / 0 は NaN ですが、Scratch の比較では `1 < NaN` が真になるため 1 に丸められます。
- `InOut` を `Mul` で代入するときは、元のエンジンと同じく前半を掛けて後半を足します。

## Batch Easing

`count` 個の要素へ、`offset` を変えながら `Easing` を行います。`n` は 0 から始まる要素の番号、`N = count` です。

| order | n 番目の offset |
|---|---|
| `forward` | `offset + n * offset_step` |
| `backward` | `offset + (N - 1 - n) * offset_step` |
| `curve_in` | `offset + pow(n / (N - 1), offset_power) * (offset_step - offset)` |
| `curve_out` | `offset + (1 - pow(1 - n / (N - 1), offset_power)) * (offset_step - offset)` |

## 文字列

文字列の長さと `letter of` の番号は UTF-16 です。VM は、サロゲートペアの片側を取ったときだけ置換文字にします。Scratch とはここだけ違います。

## 色

- `Effect` と `Cbg` は、以後の `Queue` が使う効果を決めます。`Cbg` は色、明るさ、透明度だけを変え、残りはそのままです。毎フレームの初めにすべて 0 に戻ります。
- 色の効果の値は `((color + hue) * 2) % 200` です。`no_color` の `Queue` だけは 0 になります。
- HSVA の色は、`H = (h + hue) * 3.6` 度、`S = s / 100`、`V = v / 100` を RGB に変えたもの、不透明度は `(100 - a) / 100` です。`no_hue` なら `hue` を足しません。
- Scratch では、HSVA の色相を色の効果で作ります。色相 0 がそのまま赤になるように、`HSVA Queue` だけで使う SVG は書き出すときに赤（`#ff0000`）へ直します。ほかの `Queue` でも使う絵と、PNG や JPEG は直せないので、書き出しの画面で知らせます。

## カメラ

`no_camera` でなければ、位置、大きさ、向きに次の変換を掛けます。

```text
(x, y) = rotate(x, y, camera.direction, camera.zoom) + (camera.x, camera.y)
(x, y) = rotate(x, y, shake.direction,  shake.zoom)  + (shake.x,  shake.y)
size      = size * camera.zoom * shake.zoom
direction = direction + camera.direction + shake.direction
```

線、Arc、Shape では、太さと半径にも同じ倍率を掛けます。

## 座標の計算

```text
Rotate    : x' = scale * (x cos(angle) + y sin(angle)),  y' = scale * (y cos(angle) - x sin(angle))
Distance  : sqrt((x2 - x1)^2 + (y2 - y1)^2)
Direction : atan((x2 - x1) / (y2 - y1)) + (y1 > y2 ? 180 : 0)
Clamp     : value < min なら min、max < value なら max、それ以外は value
```

## 図形

- `Line` は両端を直角に切った長方形です。`weighted` は、両端から中央へ向かって広がる 2 つの扇形です。中心は両端、向きは相手の端、開きは `±atan(width / 長さ)`、半径は `hypot(width, 長さ) / 2` です。`shadow` は半径 `(width + 5) / 2` のぼけた線で、`width` が 5 未満のときは透明度が `(5 - width) * 20` になります。
- `SoftLine` の `c.a` は線の不透明度です。影の中心は描画時にその 0.06 倍にします。
- `Arc` の角度は、上が 0、時計回りです。`inner` と `outer` は直径なので、半径はその半分です。開始角と終了角、内側と外側は、逆に渡されたら入れ替えます。差が 360 以上なら輪になります。
- `Shape` の `inner` と `outer` は、`ShapeKind::points` に掛ける倍率の 2 倍です。内側と外側の入れ替え、負の値を 0 にする扱いは `Arc` と同じです。
- 大きさが 0 の図形と、`inner == outer` の図形は描きません。

## 格子

図形の中を、斜め 45 度の縞で塗ります。図形を回す前の座標（中心が原点、x は右、y は下）で、次を満たす点だけを塗ります。

```text
fract((x + y) / sqrt(2) / 周期) < 0.5
```

縞の幅は図形が大きくなっても変わりません。`Arc` は、渡された格子の向き（90 が回転なし、時計回り）で縞を回します。

## Shockwave

`start < beat < start + length` のときだけ描きます。`length` を省いたときは 1.2 秒、拍では `1.2 * bpm / 60` です。`size` は広がりきったときの直径です。`T` は 0 から 1 へ進む割合で、`Out(p)` は `Easing` の `Out` です。

```text
T      = (beat - start) / length
outer  = size * Out(5)
格子の周期 = size * grid / 100          // 大きさの変化に関係なく一定。grid = 0 なら格子なし

inner  = size * Out(3.6) * Out(5)       // RB 以外
inner  = outer * (1 - (1 - sqrt(T))^2)  // RB
内側の角度 = -30 * (1 - sqrt(T))         // RB。ほかは 0
```

| shape | 描くもの |
|---|---|
| `Circle`、`Half`、`Quarter`、`Eighth` | `Arc`。開始角は `direction - 90`、開きは 360、180、90、45 度。格子の向きは `direction` |
| `Rect`、`Hex`、`StarA`、`StarB` | 同じ名前の `Shape` |
| `RB` | 内側だけが回る `Shape` の `Rect` |

`(x, y)`、回転、格子の縞は、どの形でも元の円の中心を基準にします。`Half`、`Quarter`、`Eighth` でも、扇形だけの中心にはしません。sb3用に作る連番の回転の中心も同じです。

1. `no_shadow` でなければ、`(x + 5, y - 5)` に黒、透明度 90 の影を、縁なしで先に描きます。
2. `stroke_width` が 0 より大きければ、`inner` から `outer` までを縁の色で描きます。
3. `inner + stroke_width` から `outer - stroke_width` までを本体の色で描きます。内側が外側以上なら描きません。

カメラ、色、`inner` と `outer` の扱いは `Arc`、`Shape` と同じです。格子の周期にもカメラの倍率を掛けます。

## 実行上限

無限ループを止めるため、`init` は 2 億回、`frame` は 1 億回を超える命令実行をエラーにします。

## 描画

- ピクセル化の分割数は、コスチュームの公称の幅と高さをそれぞれ「効果の絶対値 / 10」で割った値です。素材の解像度やアトラスの倍率を変えても同じ位置で区切ります。
- 再生前に `plan` へフレームを順に渡し、`prepare_pending` で絵を用意します。命令列は保存しません。再生時はそのフレームの命令を `prepare_frame` に渡し、`paint` の結果を送信してから次のフレームに進みます。
- 同じ位置と向きの魚眼が重なるときは、手前の不透明な単色部分に隠れる範囲を奥の絵から除きます。内周は単色部分に内接させ、外周は補間で色が付く範囲まで残します。
- 再生計画ではアトラスの各画像の外側に端の画素を1画素分複製します。通常画像は補間した座標で直接読みます。余白を含めて16層に収まらないときは、画像ごとに読み取り位置を制限します。
