#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
source ios-release-checks.sh

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

reject() {
    local expected=$1 output
    shift
    if output=$("$@" 2>&1) || [[ "$output" != *"$expected"* ]]; then
        echo "Expected rejection for: $expected" >&2
        exit 1
    fi
}

plist="$tmp/Info.plist"
cat > "$plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleShortVersionString</key><string>0.7.0</string>
    <key>CFBundleVersion</key><string>4</string>
    <key>CFBundleIdentifier</key><string>com.nostyra.launcher</string>
</dict>
</plist>
EOF

check_ios_metadata "$plist" 0.7.0 4 com.nostyra.launcher
reject "App version does not match" check_ios_metadata "$plist" 0.8.0 4 com.nostyra.launcher
check_ios_metadata "$plist" 0.7.0 1 com.nostyra.launcher
reject "Build number 4 is not" check_ios_metadata "$plist" 0.7.0 5 com.nostyra.launcher
check_ios_build_number 10 9
reject "Build number 1.2 is not" check_ios_build_number 1.2 1
reject "Build number  is not" check_ios_build_number "" 1
reject "Bundle identifier does not match" check_ios_metadata "$plist" 0.7.0 4 com.nostyra.other
require_equal "Signing team" TEAM TEAM
reject "Signing team does not match" require_equal "Signing team" OLDTEAM TEAM

symbols="$tmp/symbols"
binary_strings="$tmp/strings"
client=fixture.apps.googleusercontent.com
: > "$symbols"
printf '%s\n' "$client" > "$binary_strings"
check_ios_binary_contents "$symbols" "$binary_strings" "$client"
reject "OAuth client ID is missing" check_ios_binary_contents "$symbols" "$binary_strings" "other.$client"
printf '%s\n' '_nostyra_test_achievement_run' > "$symbols"
reject "debug achievement test entry point" check_ios_binary_contents "$symbols" "$binary_strings" "$client"
: > "$symbols"
printf '%s\n' 'nostyra_test_achievement_run' > "$binary_strings"
reject "debug achievement test entry point" check_ios_binary_contents "$symbols" "$binary_strings" ""
printf '%s\n' 'nostyra-ios-bench-enabled' > "$binary_strings"
reject "ios-bench sentinel" check_ios_binary_contents "$symbols" "$binary_strings" ""
printf '%s\n' 'GOCSPX-fixture' > "$binary_strings"
reject "desktop OAuth client secret prefix" check_ios_binary_contents "$symbols" "$binary_strings" ""
: > "$binary_strings"
check_ios_binary_contents "$symbols" "$binary_strings" ""

echo "iOS release metadata and binary checks passed"
