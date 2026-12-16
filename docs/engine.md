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

## 色

- `Effect` と `Cbg` は、以後の `Queue` が使う効果を決めます。`Cbg` は色、明るさ、透明度だけを変え、残りはそのままです。毎フレームの初めにすべて 0 に戻ります。
- 色の効果の値は `((color + hue) * 2) % 200` です。`no_color` の `Queue` だけは 0 になります。
- HSVA の色は、`H = (h + hue) * 3.6` 度、`S = s / 100`、`V = v / 100` を RGB に変えたもの、不透明度は `(100 - a) / 100` です。`no_hue` なら `hue` を足しません。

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
- `Arc` の角度は、上が 0、時計回りです。`inner` と `outer` は直径なので、半径はその半分です。開始角と終了角、内側と外側は、逆に渡されたら入れ替えます。差が 360 以上なら輪になります。
- `Shape` の `inner` と `outer` は、`ShapeKind::points` に掛ける倍率の 2 倍です。内側と外側の入れ替え、負の値を 0 にする扱いは `Arc` と同じです。
- 大きさが 0 の図形と、`inner == outer` の図形は描きません。
