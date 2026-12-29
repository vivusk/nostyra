#!/usr/bin/env sh
# Checks that the crates the web edition compiles to WebAssembly build for
# wasm32-unknown-unknown without their native features (ipc-protocol `native`,
# config-layers `fs`). Target from rust-toolchain.toml; separate target dir so the
# desktop build cache is untouched. Exits non-zero on the first failure.
set -eu
cd "$(dirname "$0")/.."
common="--target wasm32-unknown-unknown --target-dir target/wasm-check"
for args in \
    "-p content-file-source -p system-catalog -p rom-patch -p disc-image -p rom-identity -p web-bindings -p web-disk -p web-cloud-sync -p netplay-wire" \
    "-p nostyra-snes -p nostyra-nes -p nostyra-gb -p nostyra-gba -p nostyra-sega -p nostyra-atari -p nostyra-lynx -p nostyra-psx -p nostyra-nds -p nostyra-n64 -p nostyra-dreamcast -p nostyra-psp -p nostyra-gamecube -p nostyra-ps2" \
    "-p ipc-protocol --no-default-features" \
    "-p config-layers --no-default-features"; do
    echo "cargo clippy $args"
    # shellcheck disable=SC2086 # word splitting of the argument lists is intended
    cargo clippy $args $common -- -D warnings
done
# std has no files and no clock there: it compiles, and then every call fails or panics. The
# sync goes through crates/web-disk instead. Checked: what cargo compiled of cloud-sync, up
# to the tests of each file.
sources=$(cat target/wasm-check/wasm32-unknown-unknown/debug/deps/cloud_sync-*.d | tr ' ' '\n' | grep 'cloud-sync/src/.*\.rs$' | sort -u)
[ -n "$sources" ] || { echo "error: no sources of cloud-sync found" >&2; exit 1; }
found=0
for file in $sources; do
    case $file in */lib.rs | */disk.rs) continue ;; esac
    awk -v file="$file" '
        /^#\[cfg\(test\)\]/ { exit bad }
        /^ *\/\// { next }
        /std::fs|std::thread|SystemTime::now|std::time::.*Instant|\.(exists|symlink_metadata|read_dir|canonicalize|try_exists)\(\)/ ||
        (/\.(is_file|is_dir)\(\)/ && !/(meta|kind|file_type|\|t\| t)/) { print file ":" FNR ": " $0; bad = 1 }
        END { exit bad }' "$file" || found=1
done
[ "$found" = 0 ] || { echo "error: use crate::disk, std has no files or clock in the browser" >&2; exit 1; }
echo "wasm32 crates OK"
