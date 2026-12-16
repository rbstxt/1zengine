# 1zengine

イントロ制作専用のエディターです。`.1z` を編集し、ScratchとTurboWarpで動く `.sb3` をビルドします。

ブロック、ステージ、イージングの曲線、タイムラインを1つの画面に並べます。描画はRustとwgpuで行い、Web版とデスクトップ版が同じコードから作られます。

開発中で、まだ実用できません。

- [仕様](docs/spec.md)
- [標準ブロックの計算](docs/engine.md)

## 開発

ビルドとテストはGitHub Actionsで行います。決まりは [AGENTS.md](AGENTS.md) にあります。

## ライセンス

GPL-3.0-onlyです。[RustWarp](https://github.com/rbstxt/rustwarp) をもとにしていて、TurboWarpの scratch-gui、scratch-blocks、scratch-paint と Scratch Addons に由来するコードと素材を含みます。
