# Sourced by the release script and its unsigned verification tests.
require_equal() {
    if [ "$2" != "$3" ]; then
        echo "  ✗ $1 does not match the release configuration" >&2
        return 1
    fi
}

plist_value() {
    /usr/libexec/PlistBuddy -c "Print :$2" "$1"
}

# Xcode raises the build number during export when App Store Connect already has it,
# so the IPA may carry a higher number than bundle.iOS.bundleVersion.
check_ios_build_number() {
    if ! [[ "$1" =~ ^[1-9][0-9]*$ ]] || [ "$1" -lt "$2" ]; then
        echo "  ✗ Build number $1 is not a whole number of at least $2" >&2
        return 1
    fi
}

check_ios_metadata() {
    local plist=$1 actual
    actual=$(plist_value "$plist" CFBundleShortVersionString) || return 1
    require_equal "App version" "$actual" "$2" || return 1
    actual=$(plist_value "$plist" CFBundleVersion) || return 1
    check_ios_build_number "$actual" "$3" || return 1
    actual=$(plist_value "$plist" CFBundleIdentifier) || return 1
    require_equal "Bundle identifier" "$actual" "$4"
}

check_ios_binary_contents() {
    local symbols=$1 binary_strings=$2 drive_client_id=$3
    if grep -Fq "_nostyra_test_achievement_run" "$symbols" ||
        grep -Fq "nostyra_test_achievement_run" "$binary_strings"; then
        echo "  ✗ Binary contains the debug achievement test entry point" >&2
        return 1
    fi
    if [ -n "$drive_client_id" ] && ! grep -Fq -- "$drive_client_id" "$binary_strings"; then
        echo "  ✗ Configured iOS OAuth client ID is missing from the binary" >&2
        return 1
    fi
    if grep -Fq "nostyra-ios-bench-enabled" "$binary_strings"; then
        echo "  ✗ Binary contains the ios-bench sentinel" >&2
        return 1
    fi
    if grep -Fq "GOCSPX-" "$binary_strings"; then
        echo "  ✗ Binary contains the desktop OAuth client secret prefix" >&2
        return 1
    fi
}

# The app may hold the pinned cores (checksums.txt), Nostyra's own cores (own-cores.txt)
# and nothing else.
check_ios_frameworks() {
    local frameworks=$1 checksums=$2 own_cores=$3 pinned own expected actual
    pinned=$(awk 'NF { sub(/\.zip$/, "", $2); print $2 "_libretro.framework" }' "$checksums") || return 1
    own=$(tr -d '\r' < "$own_cores" | awk 'NF == 2 && $1 !~ /^#/ { print $2 ".framework" }') || return 1
    if [ -z "$pinned" ] || [ -z "$own" ]; then
        echo "  ✗ $checksums or $own_cores lists no core" >&2
        return 1
    fi
    expected=$(printf '%s\n' "$pinned" "$own" | LC_ALL=C sort)
    actual=$(find "$frameworks" -mindepth 1 -maxdepth 1 -exec basename {} \; | LC_ALL=C sort) || return 1
    if [ "$actual" != "$expected" ]; then
        echo "  ✗ bundled frameworks mismatch" >&2
        echo "    missing: $(comm -23 <(echo "$expected") <(echo "$actual") | tr '\n' ' ')" >&2
        echo "    extra:   $(comm -13 <(echo "$expected") <(echo "$actual") | tr '\n' ' ')" >&2
        return 1
    fi
}
