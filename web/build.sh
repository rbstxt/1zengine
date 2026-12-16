#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
mode=debug
for arg in "$@"; do
    case "$arg" in
        --release) mode=release ;;
        --debug) mode=debug ;;
        *) echo "Usage: $0 [--release | --debug]" >&2; exit 2 ;;
    esac
done

bindgen=${WASM_BINDGEN:-wasm-bindgen}
wasm_opt=${WASM_OPT:-$(command -v wasm-opt 2>/dev/null || true)}
out=web/dist
rm -rf "$out"
mkdir -p "$out/pkg"

if [ "$mode" = release ]; then
    CARGO_PROFILE_RELEASE_OPT_LEVEL=s \
    RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+simd128,+bulk-memory,+nontrapping-fptoint,+sign-ext" \
        cargo rustc --locked --target wasm32-unknown-unknown -p ez-app --lib --release -- -C strip=debuginfo
    profile=release
else
    cargo rustc --locked --target wasm32-unknown-unknown -p ez-app --lib -- -C strip=debuginfo
    profile=debug
fi

"$bindgen" --target web --out-dir "$out/pkg" \
    "target/wasm32-unknown-unknown/$profile/ez_app.wasm"
wasm_file="$out/pkg/ez_app_bg.wasm"
if [ "$mode" = release ] && [ -n "$wasm_opt" ]; then
    "$wasm_opt" -O3 \
        --enable-simd \
        --enable-bulk-memory \
        --enable-nontrapping-float-to-int \
        --enable-sign-ext \
        -o "$wasm_file.opt" "$wasm_file"
    mv "$wasm_file.opt" "$wasm_file"
fi

gzip -9 -c "$wasm_file" > "$wasm_file.gz"
cp web/index.html "$out/index.html"
printf 'wasm gzip bytes: %s\n' "$(wc -c < "$wasm_file.gz" | tr -d ' ')"
