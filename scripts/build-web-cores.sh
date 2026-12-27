#!/usr/bin/env sh
# Builds Nostyra's own cores (scripts/own-cores.txt) as WebAssembly for the web edition's
# player into apps/launcher/src/player/cores/ (generated, git-ignored). SIMD is in every
# browser the web edition supports. Separate target dir: the flags would otherwise
# invalidate the other wasm builds. A core that draws with WebGPU also gets a .js
# (scripts/web-core-glue.mjs). Prints the raw and gzip sizes.
set -eu
cd "$(dirname "$0")/.."
out="apps/launcher/src/player/cores"
target="target/web-cores"
cores=$(tr -d '\r' < scripts/own-cores.txt | grep -Ev '^[[:space:]]*(#|$)|[[:space:]]desktop[[:space:]]*$')
packages=$(echo "$cores" | awk '{ printf "-p %s ", $1 }')
# shellcheck disable=SC2086 # word splitting of the package list is intended
RUSTFLAGS="-C target-feature=+simd128 -C strip=symbols" cargo build --locked --release --lib $packages \
    --target wasm32-unknown-unknown --target-dir "$target"
mkdir -p "$out"
echo "$cores" | while read -r _ stem needs; do
    built="$target/wasm32-unknown-unknown/release/$stem.wasm"
    if [ "$needs" = jit ]; then
        node scripts/web-core-glue.mjs "$built" "$out"
    else
        cp "$built" "$out/$stem.wasm"
    fi
    echo "$stem.wasm: $(wc -c < "$out/$stem.wasm") bytes, $(gzip -9c "$out/$stem.wasm" | wc -c) gzip"
done
