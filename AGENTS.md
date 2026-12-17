# 1zengineで作業するときの決まり

## 手元でビルドしない

このリポジトリの持ち主のPCはメモリが8GBで、負荷をかけられません。次のものは手元で動かさず、pushしてGitHub Actionsの結果を見てください。

- `cargo build`、`check`、`test`、`clippy`、`run`、`rustc`、`rust-analyzer`、wasmのビルド
- `npm install`、webpack、Playwright、ブラウザーを使う検証

手元で使ってよいのは、編集、検索、`git`、`gh`、`cargo fmt`、`cargo metadata`、数秒で終わるNodeとPythonです。`target/` を作らないでください。

## 進め方

- 1つの作業を1つのブランチとPRにします。`main` へ直接pushしません。
- 担当外のcrateは変更しません。共通の型（`crates/ez-core`）を変える必要があるときは、PR本文に理由を書きます。
- UIは純正TurboWarpの雰囲気に合わせます。`rw-theme` と `rw-gui` の値を使います。
- 本家と同じ挙動にするときは、想像で作らず、先に本家と `rw-*` のソースを読みます。
- CIが落ちたら `gh run view --log-failed` で原因を読み、直してpushします。`gh run watch` や繰り返しの `sleep` で待たず、数分おきに1回確かめます。
- 楽曲、歌詞、秘密情報、個人情報をコミットしません。公開リポジトリです。

## 書き方

- コメントと文書は日本語、UIの文字は英語です。呼称は元の1zエンジンに合わせます。短く具体的に書き、絵文字とemダッシュは使いません。
- コメントは、コードを読んでもわからない理由や制約だけにします。
- 依存するcrateは、本当に必要なときだけ増やします。ルートの `Cargo.lock` も更新します（`cargo metadata` で更新されます）。
- テストは、壊れたら困る計算や変換に絞ります。

## 構成

| crate | 役割 |
|---|---|
| `ez-core` | `.1z` の型、標準ブロックの表、描画命令。UIにもGPUにも依存しない |
| `ez-vm` | `Project` を実行し、時刻から描画命令の列を作る |
| `ez-render` | 描画命令の列をwgpuで描く |
| `ez-file` | `.1z`（ZIP）の読み書きと素材 |
| `ez-build` | `.1z` から最適化した `.sb3` を作る |
| `ez-app` | エディター本体。ネイティブとwasm |
| `rw-*` | RustWarpから取り込んだ部品 |

仕様は `docs/spec.md`、計算は `docs/engine.md`、型は `crates/ez-core` を正とします。
