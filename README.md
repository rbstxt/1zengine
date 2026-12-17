# 1zengine

1zengineはイントロ制作専用のエディターです。タイムラインと名前付き変数で動きを作り、`.1z` プロジェクトを編集します。完成した作品は、ScratchとTurboWarpで動く `.sb3` として書き出せます。

Web版は <https://engine.1zworks.com> で公開します。

## 対応する環境

- WebGPUが有効な最新のPCブラウザー
- HTTPSで開いたWeb版、またはデスクトップ版
- 画面の狭いスマートフォンやタブレットには対応していません

## できること

- `File` メニューからの `.1z` プロジェクトの読み込み（`Load from your computer`）と保存（`Save to your computer`）
- 名前付き変数、関数、標準ブロックによる毎フレームの描画
- Easingの曲線、タイムラインのキーフレーム、カメラの編集
- SVG、PNG、JPEGのコスチュームの利用
- エディター内での再生と、`Export as .sb3` による最適化した `.sb3` の書き出し

## v1.0 BETAでまだできないこと

- `.sb3` の読み込み。`.sb3` は出力専用です
- クローン、当たり判定、吹き出し、ペン以外の拡張機能
- 音声素材や歌詞の編集
- 作品の自動保存、共有、履歴の保存
- 画面や出力の細部は開発中で、今後変わります

## 計測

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
