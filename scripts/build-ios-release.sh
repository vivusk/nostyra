#!/bin/bash
# Builds the signed App Store release of Nostyra for iOS on this machine:
#   dist/Nostyra-<version>-ios.ipa        (upload by hand via Transporter)
#   dist/Nostyra-<version>-ios.ipa.sha256
#   dist/Nostyra-<version>-ios.build-info.txt
#   dist/Nostyra-<version>-ios-dSYMs.zip  (symbolication archive from the xcarchive)
#
# Signing configuration lives outside the repository in $NOSTYRA_IOS_SECRETS_DIR
# (default ~/Shinra/importances/nostyra/ios):
#   signing.env   (chmod 600) containing:
#     APPLE_DEVELOPMENT_TEAM=<10-char Apple Team ID>
#     # Google Drive iOS OAuth client ID (public client, PKCE, no client secret)
#     NOSTYRA_GOOGLE_IOS_CLIENT_ID=<client-id>.apps.googleusercontent.com
#     # Optional: App Store Connect API key for non-interactive Xcode signing
#     APPLE_API_KEY=<key-id>
#     APPLE_API_ISSUER=<issuer-uuid>
#     APPLE_API_KEY_PATH=AuthKey_<key-id>.p8   (absolute path or relative to $NOSTYRA_IOS_SECRETS_DIR)
#
# This script only builds and verifies the IPA; it never uploads to App Store Connect.
# Requires: macOS, Xcode with iOS SDK, Node.js, rustup (aarch64-apple-ios), cargo-about 0.9.2.
# Recreates the export and archive under gen/apple/build on each build.
# Env overrides: NOSTYRA_IOS_SECRETS_DIR, NOSTYRA_IOS_ALLOW_DIRTY=1,
# NOSTYRA_IOS_ALLOW_NO_DRIVE=1.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)

source "$ROOT/scripts/ios-release-checks.sh"

# Never inherit desktop Google Drive OAuth credentials from a macOS release shell.
unset NOSTYRA_GOOGLE_CLIENT_ID NOSTYRA_GOOGLE_CLIENT_SECRET

SECRETS="${NOSTYRA_IOS_SECRETS_DIR:-$HOME/Shinra/importances/nostyra/ios}"
SIGNING_ENV="$SECRETS/signing.env"
command -v node >/dev/null || { echo "  ✗ node not found"; exit 1; }
VERSION=$(node -p "require('./apps/launcher/src-tauri/tauri.conf.json').version")
MIN_BUILD_NUMBER=$(node -p "require('./apps/launcher/src-tauri/tauri.ios.conf.json').bundle.iOS.bundleVersion || ''")
DIST="$ROOT/dist"
APPLE_GEN="$ROOT/apps/launcher/src-tauri/gen/apple"
BUILD_OUT="$APPLE_GEN/build"
CORES_DIR="$ROOT/apps/launcher/src-tauri/ios-cores"
NAME="Nostyra-$VERSION-ios"
BUNDLE_ID=com.nostyra.launcher

echo "▸ Checking prerequisites (version $VERSION, build ${MIN_BUILD_NUMBER:-unset} or higher)"
bash "$ROOT/scripts/test-ios-entitlements.sh"
[[ "$MIN_BUILD_NUMBER" =~ ^[1-9][0-9]*$ ]] || { echo "  ✗ bundle.iOS.bundleVersion must be a positive integer"; exit 1; }
command -v xcodebuild >/dev/null || { echo "  ✗ xcodebuild not found (install Xcode)"; exit 1; }
command -v npm >/dev/null || { echo "  ✗ npm not found"; exit 1; }
command -v cargo >/dev/null || export PATH="$(dirname "$(rustup which cargo)"):$PATH"
rustup target list --installed | grep -qx "aarch64-apple-ios" \
    || { echo "  ✗ Rust target aarch64-apple-ios not installed (run: rustup target add aarch64-apple-ios)"; exit 1; }

if [ ! -f "$SIGNING_ENV" ]; then
    echo "  ✗ $SIGNING_ENV is missing"
    echo "    Create $SIGNING_ENV (chmod 600) with at least:"
    echo "      APPLE_DEVELOPMENT_TEAM=<team-id>"
    echo "      NOSTYRA_GOOGLE_IOS_CLIENT_ID=<iOS OAuth client ID>"
    echo "    Optionally set APPLE_API_KEY, APPLE_API_ISSUER and APPLE_API_KEY_PATH for Xcode signing."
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

unset TAURI_NOSTYRA_GOOGLE_IOS_CLIENT_ID
DRIVE_CONFIGURED=yes
if [ -z "${NOSTYRA_GOOGLE_IOS_CLIENT_ID:-}" ]; then
    if [ "${NOSTYRA_IOS_ALLOW_NO_DRIVE:-0}" != 1 ]; then
        echo "  ✗ NOSTYRA_GOOGLE_IOS_CLIENT_ID is required (set NOSTYRA_IOS_ALLOW_NO_DRIVE=1 to build without Drive)"
        exit 1
    fi
    DRIVE_CONFIGURED=no
    echo "  ⚠ NOSTYRA_IOS_ALLOW_NO_DRIVE=1: this build has no Google Drive cloud saves"
else
    # Tauri forwards TAURI-prefixed variables to the Xcode Rust build.
    export TAURI_NOSTYRA_GOOGLE_IOS_CLIENT_ID="$NOSTYRA_GOOGLE_IOS_CLIENT_ID"
    echo "  Google Drive: iOS OAuth client ID configured"
fi

DIRTY=no
GIT_STATUS=$(git status --porcelain)
if [ -n "$GIT_STATUS" ]; then
    if [ "${NOSTYRA_IOS_ALLOW_DIRTY:-0}" != 1 ]; then
        echo "  ✗ Git working tree is dirty (set NOSTYRA_IOS_ALLOW_DIRTY=1 to build it deliberately)"
        exit 1
    fi
    DIRTY=yes
    echo "  ⚠ NOSTYRA_IOS_ALLOW_DIRTY=1: the working tree differs from the recorded commit"
fi
COMMIT=$(git rev-parse HEAD)
BRANCH=$(git rev-parse --abbrev-ref HEAD)
case "$BRANCH" in
    dev|main) ;;
    *) echo "  ⚠ Release branch is $BRANCH (expected dev or main)" ;;
esac

echo "▸ Verifying pinned iOS core checksums"
(cd "$CORES_DIR" && shasum -a 256 -c checksums.txt)

VERIFY_TMP=$(mktemp -d)
RELEASE_LOCK=
OUTPUT_TMP=
cleanup() {
    rm -rf "$VERIFY_TMP"
    if [ -n "$OUTPUT_TMP" ]; then rm -rf "$OUTPUT_TMP"; fi
    if [ -n "$RELEASE_LOCK" ]; then rmdir "$RELEASE_LOCK"; fi
}
trap cleanup EXIT

mkdir -p "$DIST"
LOCK_PATH="$DIST/.ios-release.lock"
if ! mkdir "$LOCK_PATH"; then
    echo "  ✗ iOS release output is locked. If no release build is running, remove $LOCK_PATH."
    exit 1
fi
RELEASE_LOCK=$LOCK_PATH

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
case "$BUILD_OUT" in
    "$ROOT"/apps/launcher/src-tauri/gen/apple/build) ;;
    *) echo "  ✗ Unexpected iOS build output path"; exit 1 ;;
esac
rm -rf "$BUILD_OUT"
(cd apps/launcher && npm run tauri -- ios build --export-method app-store-connect --config "$NOTICES_CONFIG")

IPA="$BUILD_OUT/arm64/Nostyra.ipa"
[ -f "$IPA" ] || { echo "  ✗ This build did not produce $IPA"; exit 1; }

ARCHIVE="$BUILD_OUT/nostyra-launcher_iOS.xcarchive"
[ -d "$ARCHIVE/dSYMs" ] || { echo "  ✗ This build did not produce dSYMs in $ARCHIVE"; exit 1; }

echo "▸ Verifying IPA contents and signature"
unzip -q "$IPA" -d "$VERIFY_TMP"

app_bundles=("$VERIFY_TMP"/Payload/*.app)
if [ "${#app_bundles[@]}" -ne 1 ] || [ ! -d "${app_bundles[0]}" ]; then
    echo "  ✗ Expected one app in $IPA"
    exit 1
fi
APP_BUNDLE=${app_bundles[0]}

codesign --verify --deep --strict "$APP_BUNDLE"
echo "  ✓ codesign --verify --deep --strict"

TEAM=$(codesign -dv "$APP_BUNDLE" 2>&1 | sed -n 's/^TeamIdentifier=//p')
require_equal "Signing team" "$TEAM" "$APPLE_DEVELOPMENT_TEAM"

# Distribution signatures may have only DER entitlements. Let codesign decode
# the active representation and fail on either extraction or validation errors.
codesign -d --entitlements - "$APP_BUNDLE" |
    awk -v expected_app_id="$APPLE_DEVELOPMENT_TEAM.$BUNDLE_ID" -f "$ROOT/scripts/check-ios-entitlements.awk"
echo "  ✓ entitlements clean (no get-task-allow, no dynamic-codesigning)"

check_ios_metadata "$APP_BUNDLE/Info.plist" "$VERSION" "$MIN_BUILD_NUMBER" "$BUNDLE_ID"
BUILD_NUMBER=$(plist_value "$APP_BUNDLE/Info.plist" CFBundleVersion)
echo "  ✓ version, bundle identifier and signing team match"
echo "  ✓ build number $BUILD_NUMBER"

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

EXEC_NAME=$(plist_value "$APP_BUNDLE/Info.plist" CFBundleExecutable)
BINARY="$APP_BUNDLE/$EXEC_NAME"
[ -f "$BINARY" ] || { echo "  ✗ app executable $EXEC_NAME not found in $APP_BUNDLE"; exit 1; }

nm -gU "$BINARY" > "$VERIFY_TMP/symbols.txt"
strings "$BINARY" > "$VERIFY_TMP/strings.txt"
check_ios_binary_contents "$VERIFY_TMP/symbols.txt" "$VERIFY_TMP/strings.txt" "${NOSTYRA_GOOGLE_IOS_CLIENT_ID:-}"
echo "  ✓ no debug achievement test entry point, ios-bench sentinel or desktop OAuth secret"
if [ "$DRIVE_CONFIGURED" = yes ]; then
    echo "  ✓ configured iOS OAuth client ID is present"
fi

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

OUTPUT_TMP=$(mktemp -d "$DIST/.ios-release.XXXXXX")
cp "$IPA" "$OUTPUT_TMP/$NAME.ipa"
(cd "$OUTPUT_TMP" && shasum -a 256 "$NAME.ipa" > "$NAME.ipa.sha256")
IPA_SHA256=$(awk '{print $1}' "$OUTPUT_TMP/$NAME.ipa.sha256")

DSYMS_ZIP="$OUTPUT_TMP/$NAME-dSYMs.zip"
(cd "$ARCHIVE" && zip -qr "$DSYMS_ZIP" dSYMs)

BUILD_INFO="$OUTPUT_TMP/$NAME.build-info.txt"
cat > "$BUILD_INFO" <<EOF
version=$VERSION
build=$BUILD_NUMBER
commit=$COMMIT
branch=$BRANCH
dirty=$DIRTY
allow_dirty=${NOSTYRA_IOS_ALLOW_DIRTY:-0}
allow_no_drive=${NOSTYRA_IOS_ALLOW_NO_DRIVE:-0}
drive_configured=$DRIVE_CONFIGURED
built_at_utc=$(date -u +%Y-%m-%dT%H:%M:%SZ)
ipa_sha256=$IPA_SHA256
EOF
for file in "$NAME.ipa" "$NAME.ipa.sha256" "$NAME-dSYMs.zip" "$NAME.build-info.txt"; do
    [ ! -d "$DIST/$file" ] || { echo "  ✗ Release output is a directory: $DIST/$file" >&2; exit 1; }
done
# Remove the old IPA before replacing its metadata. The final rename is on the
# destination filesystem, so an interrupted publication cannot expose a partial IPA.
rm -f "$DIST/$NAME.ipa"
mv -f "$OUTPUT_TMP/$NAME.ipa.sha256" "$DSYMS_ZIP" "$BUILD_INFO" "$DIST/"
mv -f "$OUTPUT_TMP/$NAME.ipa" "$DIST/$NAME.ipa"

echo ""
echo "✓ $DIST/$NAME.ipa (version $VERSION, build $BUILD_NUMBER)"
echo "✓ $DIST/$NAME.ipa.sha256"
echo "✓ $DIST/$NAME.build-info.txt"
echo "✓ $DIST/$NAME-dSYMs.zip"
echo ""
echo "Next (manual upload — never automated):"
echo "  1. Optional pre-upload check with an App Store Connect API key:"
echo "     xcrun altool --validate-app --type ios -f \"$DIST/$NAME.ipa\" --apiKey <KEY_ID> --apiIssuer <ISSUER_ID>"
echo "  2. Open Apple Transporter, drag $DIST/$NAME.ipa, and click Deliver."
echo "     In Xcode Organizer, use only the archive from this run: $ARCHIVE."
