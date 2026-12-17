#!/usr/bin/env bash
# TurboWarp が使っている Scratch Blocks のビルド済みファイルを取る。版は固定する。
set -euo pipefail
out=${1:?出力先}
commit=a07fa8f7e65ff4c54a15034c4cea1e53935898a1
base=https://raw.githubusercontent.com/TurboWarp/scratch-blocks/$commit
mkdir -p "$out/media"
for file in blockly_compressed_vertical.js blocks_compressed.js blocks_compressed_vertical.js \
  msg/messages.js msg/scratch_msgs.js media/dropdown-arrow.svg; do
  curl --fail --silent --show-error --location --retry 3 --create-dirs \
    --output "$out/$file" "$base/$file"
done
