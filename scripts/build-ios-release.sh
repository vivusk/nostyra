#!/bin/bash
# Builds the signed App Store release of Nostyra for iOS on this machine:
#   dist/Nostyra-<version>-ios.ipa        (upload by hand via Transporter or Xcode Organizer)
#   dist/Nostyra-<version>-ios.ipa.sha256
#   dist/Nostyra-<version>-ios-dSYMs.zip  (symbolication archive from the xcarchive)
#
# Signing configuration lives outside the repository in $NOSTYRA_IOS_SECRETS_DIR
# (default ~/Shinra/importances/nostyra/ios):
#   signing.env   (chmod 600) containing:
#     APPLE_DEVELOPMENT_TEAM=<10-char Apple Team ID>
#     # Optional: Google Drive iOS OAuth client ID (public client, PKCE, no client secret)
#     NOSTYRA_GOOGLE_IOS_CLIENT_ID=<client-id>.apps.googleusercontent.com
#     # Optional: App Store Connect API key for non-interactive Xcode signing
#     APPLE_API_KEY=<key-id>
#     APPLE_API_ISSUER=<issuer-uuid>
#     APPLE_API_KEY_PATH=AuthKey_<key-id>.p8   (absolute path or relative to $NOSTYRA_IOS_SECRETS_DIR)
#
# This script only builds and verifies the IPA; it never uploads to App Store Connect.
# Requires: macOS, Xcode with iOS SDK, Node.js, rustup (aarch64-apple-ios), cargo-about 0.9.2.
# Env overrides: NOSTYRA_IOS_SECRETS_DIR.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)

# Never inherit desktop Google Drive OAuth credentials from a macOS release shell.
unset NOSTYRA_GOOGLE_CLIENT_ID NOSTYRA_GOOGLE_CLIENT_SECRET

SECRETS="${NOSTYRA_IOS_SECRETS_DIR:-$HOME/Shinra/importances/nostyra/ios}"
SIGNING_ENV="$SECRETS/signing.env"
VERSION=$(node -p "require('./apps/launcher/src-tauri/tauri.conf.json').version")
BUILD_NUMBER=$(node -p "require('./apps/launcher/src-tauri/tauri.ios.conf.json').bundle.iOS.bundleVersion || ''")
DIST="$ROOT/dist"
APPLE_GEN="$ROOT/apps/launcher/src-tauri/gen/apple"
BUILD_OUT="$APPLE_GEN/build"
CORES_DIR="$ROOT/apps/launcher/src-tauri/ios-cores"
NAME="Nostyra-$VERSION-ios"

echo "▸ Checking prerequisites (version $VERSION, build ${BUILD_NUMBER:-unset})"
command -v xcodebuild >/dev/null || { echo "  ✗ xcodebuild not found (install Xcode)"; exit 1; }
command -v node >/dev/null || { echo "  ✗ node not found"; exit 1; }
command -v npm >/dev/null || { echo "  ✗ npm not found"; exit 1; }
command -v cargo >/dev/null || export PATH="$(dirname "$(rustup which cargo)"):$PATH"
rustup target list --installed | grep -qx "aarch64-apple-ios" \
    || { echo "  ✗ Rust target aarch64-apple-ios not installed (run: rustup target add aarch64-apple-ios)"; exit 1; }

if [ ! -f "$SIGNING_ENV" ]; then
    echo "  ✗ $SIGNING_ENV is missing"
    echo "    Create $SIGNING_ENV (chmod 600) with at least:"
    echo "      APPLE_DEVELOPMENT_TEAM=<team-id>"
    echo "    and optionally NOSTYRA_GOOGLE_IOS_CLIENT_ID, APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_PATH."
    exit 1
fi

# shellcheck disable=SC1090
source "$SIGNING_ENV"
# Re-unset in case signing.env accidentally defines desktop OAuth variables.
unset NOSTYRA_GOOGLE_CLIENT_ID NOSTYRA_GOOGLE_CLIENT_SECRET

APPLE_DEVELOPMENT_TEAM="${APPLE_DEVELOPMENT_TEAM:-${NOSTYRA_TEAM_ID:-}}"
if [ -z "$APPLE_DEVELOPMENT_TEAM" ]; then
    echo "  ✗ APPLE_DEVELOPMENT_TEAM is not set in $SIGNING_ENV"
    exit 1
fi
export APPLE_DEVELOPMENT_TEAM
echo "  team: $APPLE_DEVELOPMENT_TEAM"

if [ -n "${APPLE_API_KEY:-}" ] || [ -n "${APPLE_API_ISSUER:-}" ] || [ -n "${APPLE_API_KEY_PATH:-}" ]; then
    if [ -z "${APPLE_API_KEY:-}" ] || [ -z "${APPLE_API_ISSUER:-}" ] || [ -z "${APPLE_API_KEY_PATH:-}" ]; then
        echo "  ✗ APPLE_API_KEY, APPLE_API_ISSUER, and APPLE_API_KEY_PATH must all be set together"
        exit 1
    fi
    case "$APPLE_API_KEY_PATH" in
        /*) ;;
        *) APPLE_API_KEY_PATH="$SECRETS/$APPLE_API_KEY_PATH" ;;
    esac
    if [ ! -f "$APPLE_API_KEY_PATH" ]; then
        echo "  ✗ App Store Connect API key file not found"
        exit 1
    fi
    export APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH
    echo "  signing: App Store Connect API key configured"
else
    echo "  signing: Xcode automatic signing"
fi

if [ -z "${NOSTYRA_GOOGLE_IOS_CLIENT_ID:-}" ]; then
    echo "  ⚠ NOSTYRA_GOOGLE_IOS_CLIENT_ID not set: this build has no Google Drive cloud saves"
else
    export NOSTYRA_GOOGLE_IOS_CLIENT_ID
    echo "  Google Drive: iOS OAuth client ID configured"
fi

echo "▸ Verifying pinned iOS core checksums"
(cd "$CORES_DIR" && shasum -a 256 -c checksums.txt)

VERIFY_TMP=$(mktemp -d)
trap 'rm -rf "$VERIFY_TMP"' EXIT

notice_files=(
    THIRD-PARTY-RUST.txt THIRD-PARTY-NPM.txt LICENSE-rcheevos.txt
    LICENSE-libretro-database.txt LICENSE-slang-shaders.txt
)
NOTICES_CONFIG="$VERIFY_TMP/ios-notices.json"
node -e '
    const resources = Object.fromEntries(process.argv.slice(1).map(name => [
        `ios-notices/${name}`, `core-notices/${name}`,
    ]));
    console.log(JSON.stringify({ bundle: { resources } }));
' "${notice_files[@]}" > "$NOTICES_CONFIG"

echo "▸ Generating iOS release notices"
(cd apps/launcher && npm ci)
bash "$ROOT/scripts/generate-ios-notices.sh"

echo "▸ Building App Store IPA"
(cd apps/launcher && npm run tauri -- ios build --export-method app-store-connect --config "$NOTICES_CONFIG")

IPA="$BUILD_OUT/arm64/Nostyra.ipa"
[ -f "$IPA" ] || IPA=$(find "$BUILD_OUT" -maxdepth 3 -name "*.ipa" | head -1 || true)
[ -f "$IPA" ] || { echo "  ✗ IPA not found under $BUILD_OUT"; exit 1; }

ARCHIVE="$BUILD_OUT/nostyra-launcher_iOS.xcarchive"
[ -d "$ARCHIVE" ] || ARCHIVE=$(find "$BUILD_OUT" -maxdepth 2 -name "*.xcarchive" | head -1 || true)
[ -d "$ARCHIVE/dSYMs" ] || { echo "  ✗ dSYMs not found under $BUILD_OUT"; exit 1; }

echo "▸ Verifying IPA contents and signature"
unzip -q "$IPA" -d "$VERIFY_TMP"

APP_BUNDLE=$(find "$VERIFY_TMP/Payload" -maxdepth 1 -name "*.app" | head -1 || true)
[ -d "$APP_BUNDLE" ] || { echo "  ✗ Payload/*.app not found inside $IPA"; exit 1; }

codesign --verify --deep --strict "$APP_BUNDLE"
echo "  ✓ codesign --verify --deep --strict"

# Distribution signatures may have only DER entitlements. Let codesign decode
# the active representation and fail on either extraction or validation errors.
codesign -d --entitlements - "$APP_BUNDLE" | awk -f "$ROOT/scripts/check-ios-entitlements.awk"
echo "  ✓ entitlements clean (no get-task-allow, no dynamic-codesigning)"

if ! plutil -p "$APP_BUNDLE/Info.plist" | grep -Eq '"ITSAppUsesNonExemptEncryption" => (0|false)'; then
    echo "  ✗ Info.plist missing ITSAppUsesNonExemptEncryption = false"
    exit 1
fi
echo "  ✓ Info.plist ITSAppUsesNonExemptEncryption = false"

[ -f "$APP_BUNDLE/PrivacyInfo.xcprivacy" ] \
    || { echo "  ✗ PrivacyInfo.xcprivacy missing from app bundle"; exit 1; }
echo "  ✓ PrivacyInfo.xcprivacy present"

for notice in "${notice_files[@]}"; do
    [ -s "$APP_BUNDLE/assets/core-notices/$notice" ] \
        || { echo "  ✗ $notice missing or empty in app bundle"; exit 1; }
done
echo "  ✓ release licence notices present"

EXEC_NAME=$(/usr/libexec/PlistBuddy -c "Print :CFBundleExecutable" "$APP_BUNDLE/Info.plist")
BINARY="$APP_BUNDLE/$EXEC_NAME"
[ -f "$BINARY" ] || { echo "  ✗ app executable $EXEC_NAME not found in $APP_BUNDLE"; exit 1; }

BENCH_HITS=$(strings "$BINARY" | grep -c "nostyra-ios-bench-enabled" || true)
if [ "$BENCH_HITS" -ne 0 ]; then
    echo "  ✗ binary contains ios-bench sentinel ($BENCH_HITS hits)"
    exit 1
fi
echo "  ✓ no ios-bench feature compiled in"

OAUTH_SECRET_HITS=$(strings "$BINARY" | grep -c "GOCSPX-" || true)
if [ "$OAUTH_SECRET_HITS" -ne 0 ]; then
    echo "  ✗ binary contains desktop OAuth client secret prefix GOCSPX- ($OAUTH_SECRET_HITS hits)"
    exit 1
fi
echo "  ✓ no desktop OAuth secret embedded"

TEST_ROMS=$(find "$VERIFY_TMP/Payload" -name "nostyra-test*" || true)
if [ -n "$TEST_ROMS" ]; then
    echo "  ✗ test ROM files found in IPA:"
    echo "$TEST_ROMS"
    exit 1
fi
echo "  ✓ no test ROMs in bundle"

[ -d "$APP_BUNDLE/Frameworks" ] \
    || { echo "  ✗ Frameworks directory missing from app bundle"; exit 1; }
EXPECTED_CORES=$(awk '{sub(/\.zip$/, "_libretro.framework", $2); print $2}' "$CORES_DIR/checksums.txt" | sort)
EXPECTED_COUNT=$(echo "$EXPECTED_CORES" | wc -l | tr -d ' ')
ACTUAL_CORES=$(find "$APP_BUNDLE/Frameworks" -mindepth 1 -maxdepth 1 -exec basename {} \; | sort)
ACTUAL_COUNT=$(echo "$ACTUAL_CORES" | grep -c . || true)
if [ "$ACTUAL_CORES" != "$EXPECTED_CORES" ] || [ "$ACTUAL_COUNT" -ne "$EXPECTED_COUNT" ]; then
    echo "  ✗ bundled frameworks mismatch (expected $EXPECTED_COUNT pinned cores, found $ACTUAL_COUNT entries)"
    echo "    expected: $(echo "$EXPECTED_CORES" | tr '\n' ' ')"
    echo "    actual:   $(echo "$ACTUAL_CORES" | tr '\n' ' ')"
    exit 1
fi
echo "  ✓ $ACTUAL_COUNT pinned core frameworks bundled (no extra libraries)"

mkdir -p "$DIST"
cp "$IPA" "$DIST/$NAME.ipa"
(cd "$DIST" && shasum -a 256 "$NAME.ipa" > "$NAME.ipa.sha256")

DSYMS_ZIP="$DIST/$NAME-dSYMs.zip"
rm -f "$DSYMS_ZIP"
(cd "$ARCHIVE" && zip -qr "$DSYMS_ZIP" dSYMs)

echo ""
echo "✓ $DIST/$NAME.ipa"
echo "✓ $DIST/$NAME.ipa.sha256"
echo "✓ $DSYMS_ZIP"
echo ""
echo "Next (manual upload — never automated):"
echo "  1. Open Apple Transporter, drag $DIST/$NAME.ipa, and click Deliver."
echo "     (Or open Xcode → Window → Organizer and distribute $ARCHIVE.)"
echo "  2. Optional pre-upload check with an App Store Connect API key:"
echo "     xcrun altool --validate-app --type ios -f \"$DIST/$NAME.ipa\" --apiKey <KEY_ID> --apiIssuer <ISSUER_ID>"
