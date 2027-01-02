#!/bin/bash
# Builds the signed Android release of Nostyra on this machine:
#   dist/Nostyra-<version>-android-arm64.aab  (upload to Google Play Console)
#   dist/Nostyra-<version>-android-arm64.apk  (same build, to install on a test phone with adb)
#   dist/Nostyra-<version>-android-arm64-native-debug-symbols.zip  (Play Console → App bundle
#     explorer → the version → Downloads → Native debug symbols; names native crash frames)
#   plus a .sha256 file for the AAB and the APK.
#
# Signing material lives outside the repository in $NOSTYRA_ANDROID_SECRETS_DIR
# (default /Volumes/Obsidian/Android/Nostyra, in the encrypted vault: mount it first):
#   upload-keystore.jks       Google Play upload key (PKCS12)
#   signing.env               keystore password and key alias (chmod 600)
#   upload-certificate.pem    public certificate of the upload key
#   fingerprints.txt          SHA-1 / SHA-256 of the upload key
# The first run creates all four. Back up the folder: losing the upload key means asking
# Google to reset it. Drive sign-in on Play installs needs the SHA-1 of the Play *app signing*
# key (Play Console → Test and release → App integrity), not the one in fingerprints.txt.
#
# Requires: Node.js, rustup (pinned toolchain + aarch64-linux-android), cargo-about 0.9.2, JDK 21,
# ANDROID_HOME with platform 37 and NDK 28.2.13676358. Env overrides: NOSTYRA_ANDROID_SECRETS_DIR, NDK_HOME.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)
source "$ROOT/scripts/licence-checks.sh"

SECRETS="${NOSTYRA_ANDROID_SECRETS_DIR:-/Volumes/Obsidian/Android/Nostyra}"
KEYSTORE="$SECRETS/upload-keystore.jks"
SIGNING_ENV="$SECRETS/signing.env"
VERSION=$(node -p "require('./apps/launcher/src-tauri/tauri.conf.json').version")
DIST="$ROOT/dist"
OUT="$ROOT/apps/launcher/src-tauri/gen/android/app/build/outputs"
NAME="Nostyra-$VERSION-android-arm64"

echo "▸ Checking prerequisites (version $VERSION)"
[ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME" ] || { echo "  ✗ ANDROID_HOME is not set"; exit 1; }
export NDK_HOME="${NDK_HOME:-$ANDROID_HOME/ndk/28.2.13676358}"
[ -d "$NDK_HOME" ] || { echo "  ✗ NDK not found at $NDK_HOME"; exit 1; }
export CMAKE_TOOLCHAIN_FILE="$NDK_HOME/build/cmake/android.toolchain.cmake"
command -v keytool >/dev/null || { echo "  ✗ keytool not found (install JDK 21, set JAVA_HOME)"; exit 1; }
# The Tauri CLI runs `cargo metadata`, so cargo must be on PATH even when only rustup is installed.
command -v cargo >/dev/null || export PATH="$(dirname "$(rustup which cargo)"):$PATH"
BUILD_TOOLS=$(ls -d "$ANDROID_HOME"/build-tools/*/ 2>/dev/null | sort -V | tail -1)
[ -n "$BUILD_TOOLS" ] || { echo "  ✗ no Android build-tools in $ANDROID_HOME"; exit 1; }

if [ ! -f "$KEYSTORE" ]; then
    [ ! -f "$SIGNING_ENV" ] || { echo "  ✗ $SIGNING_ENV exists without its keystore"; exit 1; }
    echo "▸ Creating the upload key in $SECRETS"
    mkdir -p "$SECRETS"
    chmod 700 "$SECRETS"
    export PASSWORD
    PASSWORD=$(openssl rand -base64 48 | tr -dc 'A-Za-z0-9' | head -c 32)
    ALIAS=nostyra-upload
    (umask 077 && printf 'KEYSTORE_PASSWORD=%s\nKEY_ALIAS=%s\n' "$PASSWORD" "$ALIAS" > "$SIGNING_ENV")
    # PKCS12 uses one password for the store and the key.
    keytool -genkeypair -storetype PKCS12 -keystore "$KEYSTORE" -alias "$ALIAS" \
        -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Nostyra, O=Nostyra" \
        -storepass:env PASSWORD -keypass:env PASSWORD >/dev/null
    chmod 600 "$KEYSTORE"
    keytool -exportcert -rfc -keystore "$KEYSTORE" -alias "$ALIAS" -storepass:env PASSWORD \
        > "$SECRETS/upload-certificate.pem"
    keytool -list -v -keystore "$KEYSTORE" -alias "$ALIAS" -storepass:env PASSWORD \
        | grep -E 'SHA1:|SHA256:' > "$SECRETS/fingerprints.txt"
    unset PASSWORD
    echo "  created; back up $SECRETS now"
fi

[ -f "$SIGNING_ENV" ] || { echo "  ✗ $SIGNING_ENV is missing"; exit 1; }
# shellcheck disable=SC1090
source "$SIGNING_ENV"
export KEYSTORE_PASSWORD
export NOSTYRA_ANDROID_KEYSTORE="$KEYSTORE"
export NOSTYRA_ANDROID_KEYSTORE_PASSWORD="$KEYSTORE_PASSWORD"
export NOSTYRA_ANDROID_KEY_ALIAS="$KEY_ALIAS"
export NOSTYRA_ANDROID_KEY_PASSWORD="$KEYSTORE_PASSWORD"
EXPECTED_SHA256=$(keytool -list -v -keystore "$KEYSTORE" -alias "$KEY_ALIAS" -storepass:env KEYSTORE_PASSWORD \
    | awk '/SHA256:/ {print $2}')
echo "  upload key SHA-256: $EXPECTED_SHA256"

echo "▸ Generating licence notices"
(cd apps/launcher && npm ci)
bash "$ROOT/scripts/generate-mobile-notices.sh" android

echo "▸ Building AAB + APK"
(cd apps/launcher && npm run tauri -- android build --aab --apk --target aarch64)

echo "▸ Verifying signatures"
AAB="$OUT/bundle/universalRelease/app-universal-release.aab"
APK=$(ls "$OUT"/apk/universal/release/app-universal-release*.apk | grep -v unsigned | head -1 || true)
[ -f "$AAB" ] && [ -n "$APK" ] || { echo "  ✗ signed AAB or APK not found in $OUT"; exit 1; }
keytool -printcert -jarfile "$AAB" | grep -q "SHA256: $EXPECTED_SHA256" \
    || { echo "  ✗ AAB is not signed with the upload key"; exit 1; }
"$BUILD_TOOLS/apksigner" verify --print-certs "$APK" | tr -d ':' | tr '[:lower:]' '[:upper:]' \
    | grep -q "$(echo "$EXPECTED_SHA256" | tr -d ':')" \
    || { echo "  ✗ APK is not signed with the upload key"; exit 1; }
check_android_licences "$APK"
check_android_licences "$AAB" base/assets
echo "  ✓ licence notices complete"

mkdir -p "$DIST"
cp "$AAB" "$DIST/$NAME.aab"
cp "$APK" "$DIST/$NAME.apk"
(cd "$DIST" && shasum -a 256 "$NAME.aab" > "$NAME.aab.sha256" && shasum -a 256 "$NAME.apk" > "$NAME.apk.sha256")
echo "✓ $DIST/$NAME.aab"
echo "✓ $DIST/$NAME.apk   (adb install -r to test on a phone)"

# AGP 9 reports every library as "already stripped" and puts no symbols in the AAB, so the
# unstripped libraries (before packaging strips them) are zipped for a manual upload.
LIBS="$OUT/../intermediates/merged_native_libs/universalRelease/mergeUniversalReleaseNativeLibs/out/lib"
SYMBOLS="$DIST/$NAME-native-debug-symbols.zip"
[ -d "$LIBS/arm64-v8a" ] || { echo "  ✗ native libraries not found in $LIBS"; exit 1; }
rm -f "$SYMBOLS"
(cd "$LIBS" && zip -qr "$SYMBOLS" arm64-v8a -i '*.so')
echo "✓ $SYMBOLS   (upload to Play Console as native debug symbols)"
