#!/usr/bin/env sh
# Builds the web edition's WebAssembly modules into apps/launcher/src/backend/web/
# (generated, git-ignored): wasm-pkg/ from crates/web-bindings with wasm-pack
# (0.15.0: cargo install wasm-pack --version 0.15.0 --locked), release build, wasm-opt
# by wasm-pack; wasm-cloud/ (cloud saves) from crates/web-cloud-sync with cargo alone, as
# it has no generated JavaScript. Prints the raw and gzip sizes of each .wasm.
set -eu
cd "$(dirname "$0")/.."
out="$(pwd)/apps/launcher/src/backend/web/wasm-pkg"
command -v wasm-pack >/dev/null || {
    echo "wasm-pack not found: cargo install wasm-pack --version 0.15.0 --locked" >&2
    exit 1
}
wasm-pack build crates/web-bindings --target web --release --no-pack \
    --out-dir "$out" --out-name nostyra_web
wasm="$out/nostyra_web_bg.wasm"
echo "nostyra_web_bg.wasm: $(wc -c < "$wasm") bytes, $(gzip -9c "$wasm" | wc -c) gzip"

cargo build --release --target wasm32-unknown-unknown -p web-cloud-sync
cloud="$(pwd)/apps/launcher/src/backend/web/wasm-cloud/nostyra_cloud.wasm"
mkdir -p "$(dirname "$cloud")"
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/web_cloud_sync.wasm" "$cloud"
echo "nostyra_cloud.wasm: $(wc -c < "$cloud") bytes, $(gzip -9c "$cloud" | wc -c) gzip"
