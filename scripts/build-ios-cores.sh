#!/bin/bash
# Build both arm64 slices from the Android pins. Only --pin updates checked-in files.
set -euo pipefail
check_pin_notice() {
  local notice=$1 repo=$2 rev=$3 device_hash=$4 simulator_hash=$5
  local url="https://github.com/libretro/$repo/tree/$rev"
  if ! awk -v url="$url" -v device="ios-arm64 SHA-256 $device_hash" \
      -v simulator="ios-arm64-simulator SHA-256 $simulator_hash" '
    $NF == url { section = 1; next }
    /^$/ || /github[.]com\/libretro\/.*\/tree\// { section = 0 }
    section && $0 == device { found_device = 1 }
    section && $0 == simulator { found_simulator = 1 }
    END { exit !(found_device && found_simulator) }
  ' "$notice"; then
    printf 'Update %s with:\n%s\nios-arm64 SHA-256 %s\nios-arm64-simulator SHA-256 %s\n' \
      "$notice" "$url" "$device_hash" "$simulator_hash" >&2
    return 1
  fi
}

if [[ ${1:-} == --check-notice ]]; then
  if [[ $# -ne 6 ]]; then
    echo "Usage: $0 --check-notice <notice> <repo> <revision> <device-hash> <simulator-hash>" >&2
    exit 2
  fi
  check_pin_notice "$2" "$3" "$4" "$5" "$6"
  exit
fi

root=$(cd "$(dirname "$0")/../apps/launcher/src-tauri" && pwd)
pins=$root/ios-cores
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pin=no
out=
while [[ $# -gt 0 ]]; do
  case $1 in
    --out) out=$2; shift 2 ;;
    --pin) pin=yes; shift ;;
    *) break ;;
  esac
done
if [[ -z $out ]]; then out=$(mktemp -d); fi
mkdir -p "$out"
out=$(cd "$out" && pwd)
echo "Output: $out"
if [[ $out == "$pins" ]]; then echo "Use --pin instead" >&2; exit 1; fi

build_slice() {
  local sdk=$1 target=arm64-apple-ios16.0 platform=iPhoneOS kind=IOS
  if [[ $sdk == iphonesimulator ]]; then
    target+=-simulator
    platform=iPhoneSimulator
    kind=IOSSIMULATOR
  fi
  local sysroot dst=$work/$id/$sdk/$name.framework
  sysroot=$(xcrun --sdk "$sdk" --show-sdk-path)
  local bin=$dst/$name install=@rpath/$name.framework/$name
  mkdir -p "$dst" "$work/$id/$sdk/src"
  cd "$work/$id/$sdk/src"
  tar -xzf "$work/$id.tgz" --strip-components=1
  if [[ $id == mgba ]]; then
    cmake -S . -B build -DCMAKE_SYSTEM_NAME=iOS -DCMAKE_SYSTEM_VERSION=1 -DUSE_DISCORD_RPC=OFF -DCMAKE_OSX_SYSROOT="$sysroot" \
      -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=16.0 \
      -DCMAKE_BUILD_TYPE=Release -DBUILD_LIBRETRO=ON -DBUILD_SDL=OFF -DBUILD_QT=OFF \
      -DBUILD_TEST=OFF -DBUILD_CINEMA=OFF -DBUILD_SUITE=OFF -DCMAKE_SHARED_LINKER_FLAGS=-Wl,-headerpad_max_install_names
    cmake --build build --target mgba_libretro -j8
    cp build/mgba_libretro*.dylib "$bin"
  else
    cd "$(dirname "$file")"
    local flags="-target $target -isysroot $sysroot"
    # Apple's sys/param.h says 1024 and the core's own config.h 256. A file that saw only one
    # of them had other offsets in the core's settings: card 2 was never stored.
    # It also keeps its build time and the path it was linked to. With fixed ones every build
    # has the pinned hashes.
    local linked=$bin
    if [[ $id == pcsx-rearmed ]]; then
      flags+=" -DMAXPATHLEN=1024"
      local -x SOURCE_DATE_EPOCH=0
      linked=$name
    fi
    make -f "$(basename "$file")" -j8 platform=ios-arm64 IOSSDK="$sysroot" \
      MINVERSION= CC="clang $flags" CXX="clang++ $flags" TARGET="$linked" \
      SHARED="-dynamiclib -install_name $install" DYNAREC=0 USE_ASYNC_CDROM=0 \
      USE_ASYNC_GPU=0 USE_ASYNC_SPU=0 NDRC_THREAD=0
    if [[ $linked != "$bin" ]]; then mv "$linked" "$bin"; fi
  fi
  # PCSX and CMake may ignore the install name passed in SHARED.
  if [[ $(otool -D "$bin" | tail -1) != "$install" ]]; then
    install_name_tool -id "$install" "$bin"
  fi
  [[ $(otool -D "$bin" | tail -1) == "$install" ]]
  strip -x "$bin"
  [[ $(lipo -archs "$bin") == arm64 ]]
  nm -gU "$bin" | grep ' _retro_run$'
  xcrun vtool -show-build "$bin" | grep "platform $kind$"
  xcrun vtool -show-build "$bin" | grep "minos 16\.0$"
  otool -L "$bin"
  otool -l "$bin" | grep -c LC_ENCRYPTION || true
  local hash
  hash=$(shasum -a 256 "$bin")
  echo "$hash"
  if [[ $sdk == iphoneos ]]; then
    hash_iphoneos=${hash%% *}
  else
    hash_iphonesimulator=${hash%% *}
  fi
  cat >"$dst/Info.plist" <<PLIST
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.nostyra.launcher.core.${id//_/-}</string>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundlePackageType</key><string>FMWK</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleSupportedPlatforms</key><array><string>$platform</string></array>
<key>MinimumOSVersion</key><string>16.0</string></dict></plist>
PLIST
}

if [[ $# == 0 ]]; then set -- snes9x mesen mgba genesis_plus_gx stella prosystem handy pcsx-rearmed; fi
for id in "$@"; do
  file=Makefile
  case $id in
    snes9x) repo=snes9x; file=libretro/Makefile ;;
    mesen) repo=Mesen; file=Libretro/Makefile ;;
    mgba) repo=mgba ;;
    genesis_plus_gx) repo=Genesis-Plus-GX; file=Makefile.libretro ;;
    stella) repo=stella; file=src/os/libretro/Makefile ;;
    prosystem) repo=prosystem-libretro ;;
    handy) repo=libretro-handy ;;
    pcsx-rearmed) repo=pcsx_rearmed; file=Makefile.libretro ;;
    *) echo "Unknown core $id" >&2; exit 1 ;;
  esac
  rev=$(sed -n "s|.*/libretro/$repo/tree/||p" "$root/gen/android/app/cores/NOTICE.txt")
  [[ $rev =~ ^[a-f0-9]{40}$ ]]
  curl -fsSL --retry 3 "https://codeload.github.com/libretro/$repo/tar.gz/$rev" -o "$work/$id.tgz"
  name=${id}_libretro
  build_slice iphoneos
  build_slice iphonesimulator
  cd "$work/$id"
  xcodebuild -create-xcframework -framework "iphoneos/$name.framework" \
    -framework "iphonesimulator/$name.framework" -output "$name.xcframework"
  ditto -c -k --keepParent "$name.xcframework" "$out/$id.zip"
  cd "$out"
  shasum -a 256 "$id.zip"
  if [[ $pin == yes ]]; then
    check_pin_notice "$pins/NOTICE.txt" "$repo" "$rev" "$hash_iphoneos" "$hash_iphonesimulator" || exit 1
    cp "$id.zip" "$pins/"
    cd "$pins"
    {
      if [[ -f checksums.txt ]]; then awk -v file="$id.zip" '$2 != file' checksums.txt; fi
      shasum -a 256 "$id.zip"
    } | LC_ALL=C sort -k2 > "$work/checksums.txt"
    mv "$work/checksums.txt" checksums.txt
  fi
done
