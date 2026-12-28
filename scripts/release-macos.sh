#!/bin/bash
# Builds a distributable macOS release of Nostyra that runs on any Mac:
#   universal (Apple Silicon + Intel) Nostyra.app with nostyra-runner and Nostyra's own
#   emulator cores (scripts/own-cores.txt, in Contents/Frameworks) and the licence texts
#   (Contents/Resources/licenses) inside,
#   signed with Developer ID + hardened runtime, notarized by Apple, stapled,
#   packed as dist/Nostyra-<version>-macos-universal.dmg (+ .sha256).
#   The app holds no local symbols (about 30 MB); for reading crash reports they are in
#   dist/Nostyra-<version>-macos-symbols.zip: keep it with the release, do not publish it.
#
# One-time setup:
#   - "Developer ID Application" certificate of $NOSTYRA_TEAM_ID in the login keychain
#     (Xcode → Settings → Accounts → Manage Certificates → + → Developer ID Application).
#   - notarytool credentials: xcrun notarytool store-credentials "<profile>" \
#       --apple-id <email> --team-id <team> --password <app-specific password>
#   - cargo install cargo-about --version 0.9.2 --locked --features cli (licence texts).
#   - Optional: NOSTYRA_GOOGLE_CLIENT_ID / NOSTYRA_GOOGLE_CLIENT_SECRET in the environment
#     to embed Google Drive cloud saves (never commit them).
#
# Env overrides: NOSTYRA_TEAM_ID, NOSTYRA_NOTARY_PROFILE, SKIP_NOTARIZE=1 (sign only),
# SKIP_SIGN=1 (local try-out: stops at the unsigned Nostyra.app in target/, needs no
# certificate, writes nothing to dist/).
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)
source "$ROOT/scripts/macos-release-checks.sh"

TEAM="${NOSTYRA_TEAM_ID:-LVJ9374KGW}"
PROFILE="${NOSTYRA_NOTARY_PROFILE:-mac-mini-m4-pro-apps}"
RUNNER_ENTITLEMENTS="apps/launcher/src-tauri/entitlements/nostyra-runner-macos.entitlements"
VERSION=$(node -p "require('./apps/launcher/src-tauri/tauri.conf.json').version")
DIST="$ROOT/dist"
APP="$ROOT/target/universal-apple-darwin/release/bundle/macos/Nostyra.app"
DMG="$DIST/Nostyra-$VERSION-macos-universal.dmg"

echo "▸ Checking prerequisites (version $VERSION)"
CORE_PACKAGES=()
CORE_LIBS=()
while read -r package stem _; do
    [ -n "$stem" ] || { echo "  ✗ scripts/own-cores.txt: no library stem for '$package'"; exit 1; }
    CORE_PACKAGES+=(-p "$package")
    CORE_LIBS+=("lib$stem.dylib")
done < <(tr -d '\r' < scripts/own-cores.txt | grep -Ev '^[[:space:]]*(#|$)')
[ "${#CORE_LIBS[@]}" -gt 0 ] || { echo "  ✗ scripts/own-cores.txt lists no core"; exit 1; }
echo "  own cores: ${#CORE_LIBS[@]}"
export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"
command -v cargo-about >/dev/null \
    || { echo "  ✗ cargo-about not found: cargo install cargo-about --version 0.9.2 --locked --features cli"; exit 1; }
if [ "${SKIP_SIGN:-0}" = "1" ]; then
    echo "  ⚠ SKIP_SIGN=1: unsigned app for this Mac only, no DMG"
else
    # Pick the Developer ID of exactly this team: a machine may hold several.
    DEV_ID=$(security find-identity -v -p codesigning | grep "Developer ID Application" \
             | grep -F "($TEAM)" | awk '{print $2}' | head -1 || true)
    [ -n "$DEV_ID" ] || { echo "  ✗ no 'Developer ID Application' certificate of team $TEAM"; exit 1; }
    echo "  certificate: $(security find-identity -v -p codesigning | grep "$DEV_ID" | head -1 | cut -d'"' -f2)"
fi
if [ "${SKIP_SIGN:-0}" != "1" ] && [ "${SKIP_NOTARIZE:-0}" != "1" ]; then
    xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null 2>&1 \
        || { echo "  ✗ notarytool profile '$PROFILE' missing (see header)"; exit 1; }
    echo "  notary profile: $PROFILE"
fi
if [ -z "${NOSTYRA_GOOGLE_CLIENT_ID:-}" ] || [ -z "${NOSTYRA_GOOGLE_CLIENT_SECRET:-}" ]; then
    echo "  ⚠ NOSTYRA_GOOGLE_CLIENT_ID/SECRET not set: this build has no Google Drive cloud saves"
fi
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null

echo "▸ Building launcher UI"
(cd apps/launcher && npm ci --silent && npm run build >/dev/null)

echo "▸ Building universal nostyra-runner and Nostyra cores"
for t in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build -p nostyra-runner --release --target "$t"
    cargo build "${CORE_PACKAGES[@]}" --release --target "$t"
done
RUNNER="$ROOT/target/universal-apple-darwin/release/nostyra-runner"
mkdir -p "$(dirname "$RUNNER")"
lipo -create -output "$RUNNER" \
    target/aarch64-apple-darwin/release/nostyra-runner \
    target/x86_64-apple-darwin/release/nostyra-runner

echo "▸ Building universal Nostyra.app"
(cd apps/launcher && npx tauri build --target universal-apple-darwin --bundles app)
[ -d "$APP" ] || { echo "  ✗ $APP not found after build"; exit 1; }
# The launcher spawns nostyra-runner from beside its own executable.
cp "$RUNNER" "$APP/Contents/MacOS/nostyra-runner"
# Our own cores, where the launcher looks for them (bundled_core_path.rs).
FRAMEWORKS="$APP/Contents/Frameworks"
mkdir -p "$FRAMEWORKS"
for lib in "${CORE_LIBS[@]}"; do
    lipo -create -output "$FRAMEWORKS/$lib" \
        "target/aarch64-apple-darwin/release/$lib" "target/x86_64-apple-darwin/release/$lib"
    archs=$(lipo -archs "$FRAMEWORKS/$lib")
    [ "$archs" = "x86_64 arm64" ] || { echo "  ✗ $lib is not universal: $archs"; exit 1; }
    echo "  $lib: $archs, $(wc -c < "$FRAMEWORKS/$lib" | tr -d ' ') bytes"
done
found=$(find "$FRAMEWORKS" -name '*_libretro.dylib' | wc -l | tr -d ' ')
[ "$found" = "${#CORE_LIBS[@]}" ] \
    || { echo "  ✗ $found cores in Contents/Frameworks, expected ${#CORE_LIBS[@]}"; exit 1; }
# Licence texts, before signing: the signature seals everything in Contents/Resources.
LICENCES="$APP/Contents/Resources/licenses"
scripts/generate-macos-notices.sh "$LICENCES" | sed 's/^/  /'
check_macos_licences "$LICENCES"
echo "  ✓ licence texts complete: $(find "$LICENCES" -type f | wc -l | tr -d ' ') files"
# Newer Xcodes link the Intel slice to @rpath/libswiftCoreMedia.dylib without any rpath, so
# it dies at launch. Point it at the system Swift libraries (must happen before signing).
for bin in nostyra-launcher nostyra-runner; do
    install_name_tool -add_rpath /usr/lib/swift "$APP/Contents/MacOS/$bin"
done

echo "▸ Taking the symbols out"
BINARIES=("$APP/Contents/MacOS/nostyra-launcher" "$APP/Contents/MacOS/nostyra-runner")
for lib in "${CORE_LIBS[@]}"; do BINARIES+=("$FRAMEWORKS/$lib"); done
before=$(du -sm "$APP" | cut -f1)
if [ "${SKIP_SIGN:-0}" != "1" ]; then
    mkdir -p "$DIST"
    SYMBOLS="$DIST/Nostyra-$VERSION-macos-symbols.zip"
    rm -f "$SYMBOLS"
    zip -q -j "$SYMBOLS" "${BINARIES[@]}"
fi
# -x keeps what other files look up: the libretro functions of the cores.
strip -x "${BINARIES[@]}"
echo "  Nostyra.app: $before MB -> $(du -sm "$APP" | cut -f1) MB"

if [ "${SKIP_SIGN:-0}" != "1" ]; then
    echo "▸ Signing (Developer ID + hardened runtime, inside-out)"
    for lib in "${CORE_LIBS[@]}"; do
        codesign --force --timestamp --options runtime --sign "$DEV_ID" "$FRAMEWORKS/$lib"
        codesign --verify --strict "$FRAMEWORKS/$lib"
    done
    codesign --force --timestamp --options runtime --entitlements "$RUNNER_ENTITLEMENTS" \
        --sign "$DEV_ID" "$APP/Contents/MacOS/nostyra-runner"
    codesign --force --timestamp --options runtime --sign "$DEV_ID" "$APP"
    codesign --verify --strict --deep --verbose=2 "$APP" 2>&1 | sed 's/^/  /'
fi
lipo -info "$APP/Contents/MacOS/nostyra-launcher" "$APP/Contents/MacOS/nostyra-runner" | sed 's/^/  /'
# Start both slices and load every core in them: a missing library only shows at launch. An
# Apple Silicon Mac needs Rosetta for the Intel one; an Intel Mac cannot run the arm64 one.
for arch in x86_64 arm64; do
    if arch "-$arch" /usr/bin/true 2>/dev/null; then
        arch "-$arch" "$APP/Contents/MacOS/nostyra-runner" --version | sed "s/^/  $arch: /"
        for lib in "${CORE_LIBS[@]}"; do
            RUST_LOG=error arch "-$arch" "$APP/Contents/MacOS/nostyra-runner" --probe-core "$FRAMEWORKS/$lib" \
                >/dev/null || { echo "  ✗ $arch: the runner cannot load $lib"; exit 1; }
        done
        echo "  $arch: ${#CORE_LIBS[@]} Nostyra cores load"
    else
        echo "  ⚠ $arch slice not started: this Mac cannot run it"
    fi
done

if [ "${SKIP_SIGN:-0}" = "1" ]; then
    echo "✓ $APP (unsigned)"
    exit 0
fi

notarize() { # $1 = file to submit
    local log; log=$(mktemp)
    if ! xcrun notarytool submit "$1" --keychain-profile "$PROFILE" --wait 2>&1 | tee "$log" | sed 's/^/  /' \
       || ! grep -q "status: Accepted" "$log"; then
        local id; id=$(awk '/^  id:/{print $2; exit}' "$log")
        echo "  ✗ notarization failed. Details: xcrun notarytool log $id --keychain-profile $PROFILE"
        exit 1
    fi
}

mkdir -p "$DIST"
if [ "${SKIP_NOTARIZE:-0}" != "1" ]; then
    echo "▸ Notarizing the app"
    ZIP="$DIST/Nostyra-notarize.zip"
    ditto -c -k --keepParent "$APP" "$ZIP"   # ditto keeps the signature intact
    notarize "$ZIP"
    rm -f "$ZIP"
    xcrun stapler staple "$APP" | sed 's/^/  /'
fi

echo "▸ Packing DMG"
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -volname "Nostyra $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
codesign --force --timestamp --sign "$DEV_ID" "$DMG"

if [ "${SKIP_NOTARIZE:-0}" != "1" ]; then
    echo "▸ Notarizing the DMG"
    notarize "$DMG"
    xcrun stapler staple "$DMG" | sed 's/^/  /'
    spctl --assess --type open --context context:primary-signature -v "$DMG" 2>&1 | sed 's/^/  /'
fi
(cd "$DIST" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")
echo "✓ $DMG"
