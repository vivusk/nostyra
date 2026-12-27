#!/bin/bash
# Builds Nostyra's own cores (scripts/own-cores.txt) from this repository as XCFrameworks
# with an arm64 device and an arm64 simulator slice, in the git-ignored gen/apple/cores-build.
# Like unpack-ios-cores.sh it runs before xcodebuild plans the build and again as an Xcode
# build phase. Cargo decides what to compile; an unchanged framework is left alone.
# A framework made during an Xcode build comes too late for it, see the end.
set -euo pipefail
cd "$(dirname "$0")/.."

out=apps/launcher/src-tauri/gen/apple/cores-build
# Xcode points SDKROOT at the platform it builds; rustc has to find the SDK of each target.
unset SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=16.0
# Leaves room for the install name. It also gives these builds a cargo fingerprint of their
# own: cargo does not see the variable above and would take the output of a plain
# `cargo build --target aarch64-apple-ios`, which is made for an older iOS.
export RUSTFLAGS="-C link-arg=-Wl,-headerpad_max_install_names"

packages=()
stems=()
while read -r package stem; do
  [[ -n $stem ]] || { echo "scripts/own-cores.txt: no library stem for '$package'" >&2; exit 1; }
  packages+=(-p "$package")
  stems+=("$stem")
done < <(tr -d '\r' <scripts/own-cores.txt | grep -Ev '^[[:space:]]*(#|$)|[[:space:]](jit|desktop)[[:space:]]*$')
[[ ${#stems[@]} -gt 0 ]] || { echo "scripts/own-cores.txt lists no core" >&2; exit 1; }

for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build --release "${packages[@]}" --target "$target"
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

require() {
  local what=$1 bin=$2 actual=$3 expected=$4
  if [[ $actual != "$expected" ]]; then
    echo "$bin: $what is '$actual', expected '$expected'" >&2
    exit 1
  fi
}

# The same framework layout as build_slice in build-ios-cores.sh.
package_slice() {
  local stem=$1 target=$2 platform=$3 kind=$4
  local dst=$work/$target/$stem.framework
  local bin=$dst/$stem install=@rpath/$stem.framework/$stem id=${stem%_libretro} build
  mkdir -p "$dst"
  cp "target/$target/release/lib$stem.dylib" "$bin"
  install_name_tool -id "$install" "$bin"
  strip -x "$bin"
  build=$(xcrun vtool -show-build "$bin")
  require "architecture" "$bin" "$(lipo -archs "$bin")" arm64
  require "install name" "$bin" "$(otool -D "$bin" | tail -1)" "$install"
  require "platform" "$bin" "$(awk '$1 == "platform" { print $2 }' <<<"$build")" "$kind"
  require "minimum iOS" "$bin" "$(awk '$1 == "minos" { print $2 }' <<<"$build")" "$IPHONEOS_DEPLOYMENT_TARGET"
  require "retro_run" "$bin" "$(nm -gU "$bin" | awk '$3 == "_retro_run" { print $3 }')" _retro_run
  cat >"$dst/Info.plist" <<PLIST
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.nostyra.launcher.core.${id//_/-}</string>
<key>CFBundleExecutable</key><string>$stem</string>
<key>CFBundleName</key><string>$stem</string>
<key>CFBundlePackageType</key><string>FMWK</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleSupportedPlatforms</key><array><string>$platform</string></array>
<key>MinimumOSVersion</key><string>$IPHONEOS_DEPLOYMENT_TARGET</string></dict></plist>
PLIST
}

# What a framework was made from and what came out: an edited or stale slice is made again.
fingerprint() {
  shasum -a 256 scripts/build-ios-own-cores.sh \
    "target/aarch64-apple-ios/release/lib$1.dylib" \
    "target/aarch64-apple-ios-sim/release/lib$1.dylib" \
    "$out/$1.xcframework/Info.plist" \
    "$out/$1.xcframework"/ios-arm64*/"$1.framework"/* 2>/dev/null
}

mkdir -p "$out"
remade=
for stem in "${stems[@]}"; do
  if made=$(fingerprint "$stem") && [[ $made == "$(cat "$out/$stem.sha256" 2>/dev/null)" ]]; then
    echo "$stem.xcframework: up to date"
    continue
  fi
  package_slice "$stem" aarch64-apple-ios iPhoneOS IOS
  package_slice "$stem" aarch64-apple-ios-sim iPhoneSimulator IOSSIMULATOR
  xcodebuild -create-xcframework -framework "$work/aarch64-apple-ios/$stem.framework" \
    -framework "$work/aarch64-apple-ios-sim/$stem.framework" -output "$work/$stem.xcframework"
  rm -rf "$out/$stem.xcframework"
  mv "$work/$stem.xcframework" "$out/"
  fingerprint "$stem" >"$out/$stem.sha256"
  remade+=" $stem"
done

# Xcode has planned its copy step before this phase runs: the app would keep the old core.
if [[ -n $remade && -n ${XCODE_VERSION_ACTUAL:-} ]]; then
  echo "error: cores were rebuilt during this build, build again to embed them:$remade" >&2
  exit 1
fi
