# 1zengine

1zengineはイントロ制作専用のエディターです。タイムラインと名前付き変数で動きを作り、`.1z` プロジェクトを編集します。完成した作品は、ScratchとTurboWarpで動く `.sb3` として書き出せます。

Web版は <https://engine.1zworks.com> で公開します。

## 対応する環境

- WebGPUが有効な最新のPCブラウザー
- HTTPSで開いたWeb版、またはデスクトップ版
- 画面の狭いスマートフォンやタブレットには対応していません

## できること

- 起動するとSampleの作品が最初から開いています。`File` メニューの `Open sample` からいつでも開き直せます
- `File` メニューからの `.1z` プロジェクトの読み込み（`Load from your computer`）と保存（`Save to your computer`）
- 名前付き変数、関数、標準ブロックによる毎フレームの描画
- Easingの曲線、タイムラインのキーフレーム、カメラの編集
- SVG、PNG、JPEGのコスチュームの利用。複数選択、並び替え、グループ分け、一括の名前変更ができます
- WAVとMP3の読み込みと、音の編集（切り取り、フェード、逆再生、音量、速さ）。1つを曲として設定できます
- プレビューの画質の選択（`Auto` と、480×360から1920×1440の枠）
- エディター内での再生と、`Export as .sb3` による最適化した `.sb3` の書き出し

## v1.0 BETAでまだできないこと

- `.sb3` の読み込み。`.sb3` は出力専用です
- クローン、当たり判定、吹き出し、ペン以外の拡張機能
- 歌詞の編集欄。歌詞のデータは表示できますが、編集する画面はありません
- 作品の自動保存、共有、履歴の保存
- 画面や出力の細部は開発中で、今後変わります

## 計測

1920×1440で、1フレームの計算と描画にかかる時間の平均です（ミリ秒、3回の平均）。倍率は題材によって大きく違います。小さな絵をたくさん並べる作品で差が開き、画面全体に大きな絵を重ねる作品ではほとんど変わりません。

| 題材 | TurboWarp | 1zengine | 倍率 |
|---|---|---|---|
| 小さな絵を多数並べる（many_small） | 9.35 | 0.81 | 11.6倍 |
| 連番の絵を切り替える（image_sequence） | 1.07 | 0.15 | 約7倍 |
| コスチュームを切り替える（changing_costumes） | 1.05 | 0.16 | 約6.5倍 |
| 描画をほとんどせず計算だけする（compute） | 0.50 | 0.20 | 2.6倍 |
| 図形を描く（shapes） | 6.90 | 2.80 | 2.5倍 |
| 実際のイントロ作品 | 2.14 | 1.54 | 1.4倍 |
| 全画面の半透明を重ねる（full_screen_alpha） | 1.78 | 1.58 | 1.1倍 |

同じMacの同じChromeで、TurboWarpと1zengineを順番に測りました。TurboWarpでは、1zengineから書き出した `.sb3` を既定の設定で動かしています。題材は `crates/ez-workloads` にあります。実際のイントロ作品は公開していません。

## ビルド

Rust 1.100.0を使います。

Web版には `wasm32-unknown-unknown` ターゲット、`wasm-bindgen-cli` 0.2.130、`wasm-opt` が要ります。

```sh
rustup target add wasm32-unknown-unknown
web/build.sh --release
```

結果は `web/dist` に出ます。

デスクトップ版は次でビルドします。

```sh
cargo build --release -p ez-app --bin 1zengine
```

## 開発資料

- [仕様](docs/spec.md)
- [標準ブロックの計算](docs/engine.md)
- [開発の決まり](AGENTS.md)

## ライセンス

GPL-3.0-onlyです。[RustWarp](https://github.com/rbstxt/rustwarp) をもとにしていて、TurboWarpの scratch-gui、scratch-blocks、scratch-paint と Scratch Addons に由来するコードと素材を含みます。サンプルの題字は Geist Black（SIL Open Font License 1.1）の輪郭です。書体ファイルは同梱していません。
