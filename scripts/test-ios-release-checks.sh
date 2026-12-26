#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
source ios-release-checks.sh
source licence-checks.sh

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

pins=../apps/launcher/src-tauri/ios-cores/checksums.txt
bundle() {
    local dir
    dir=$(mktemp -d "$tmp/Frameworks.XXXXXX")
    for name in genesis_plus_gx handy mesen mgba pcsx-rearmed prosystem snes9x stella \
        nostyra_snes nostyra_nes nostyra_gb nostyra_gba nostyra_sega nostyra_atari nostyra_lynx \
        nostyra_psx nostyra_nds nostyra_n64 nostyra_dreamcast nostyra_psp; do
        [ "$name" = "${1:-}" ] || mkdir "$dir/${name}_libretro.framework"
    done
    echo "$dir"
}
frameworks=$(bundle)
check_ios_frameworks "$frameworks" "$pins" own-cores.txt
sed 's/$/\r/' own-cores.txt > "$tmp/own-cores-crlf.txt"
check_ios_frameworks "$frameworks" "$pins" "$tmp/own-cores-crlf.txt"
reject "missing: nostyra_gba_libretro.framework" \
    check_ios_frameworks "$(bundle nostyra_gba)" "$pins" own-cores.txt
reject "missing: mesen_libretro.framework" check_ios_frameworks "$(bundle mesen)" "$pins" own-cores.txt
for extra in nostyra_other_libretro.framework Foreign.framework foreign.dylib; do
    frameworks=$(bundle)
    mkdir "$frameworks/$extra"
    reject "extra:   $extra" check_ios_frameworks "$frameworks" "$pins" own-cores.txt
done
printf '# none\n' > "$tmp/no-cores.txt"
reject "lists no core" check_ios_frameworks "$(bundle)" "$pins" "$tmp/no-cores.txt"

# The licence texts of both phone apps: a complete folder passes, each missing or wrong text fails.
licences() {
    rm -rf "$tmp/assets"
    mkdir "$tmp/assets"
    while IFS='|' read -r file text; do
        [ -z "$file" ] || echo "$text" >> "$tmp/assets/$file"
    done <<< "$MOBILE_LICENCE_FILES"
}
licences
check_licence_files "$MOBILE_LICENCE_FILES" "$tmp/assets"
(cd "$tmp" && zip -qr app.apk assets && mkdir base && cp -R assets base && zip -qr app.aab base)
check_android_licences "$tmp/app.apk"
check_android_licences "$tmp/app.aab" base/assets
grep -v -- '- fontdue' "$tmp/assets/THIRD-PARTY-RUST.txt" > "$tmp/rust.txt"
mv "$tmp/rust.txt" "$tmp/assets/THIRD-PARTY-RUST.txt"
reject "THIRD-PARTY-RUST.txt does not contain '- fontdue'" \
    check_licence_files "$MOBILE_LICENCE_FILES" "$tmp/assets"
for name in $(cut -d'|' -f1 <<< "$MOBILE_LICENCE_FILES" | awk NF | LC_ALL=C sort -u); do
    licences
    rm "$tmp/assets/$name"
    reject "missing or empty: $name" check_licence_files "$MOBILE_LICENCE_FILES" "$tmp/assets"
done
rm "$tmp/app.apk"
(cd "$tmp" && zip -qr app.apk assets)
reject "missing or empty: $name" check_android_licences "$tmp/app.apk"

echo "iOS release metadata, binary, framework and licence checks passed"
