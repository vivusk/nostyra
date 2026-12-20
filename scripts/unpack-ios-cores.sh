#!/bin/bash
# Xcode needs the XCFramework manifests before planning the build. Tauri runs
# this before xcodebuild, and the Xcode build phase verifies the pins again.
set -euo pipefail
cd "$(dirname "$0")/../apps/launcher/src-tauri/ios-cores"
shasum -a 256 -c checksums.txt
out=../gen/apple/cores-build
mkdir -p "$out"
# Never sign a stale cached slice after a pin change or a local edit.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
while read -r _ archive; do
  name=${archive%.zip}_libretro.xcframework
  ditto -x -k "$archive" "$tmp"
  if ! diff -qr "$tmp/$name" "$out/$name" >/dev/null 2>&1; then
    ditto "$tmp/$name" "$out/$name"
    diff -qr "$tmp/$name" "$out/$name"
  fi
done <checksums.txt
