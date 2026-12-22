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
