#!/bin/bash
# Tests check_macos_licences with made-up files. Runs on any system with bash.
set -euo pipefail
cd "$(dirname "$0")"
source macos-release-checks.sh

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

names() { cut -d'|' -f1 <<< "$MACOS_LICENCE_FILES" | awk NF | LC_ALL=C sort -u; }

complete() {
    rm -rf "$tmp/licenses"
    mkdir "$tmp/licenses"
    while IFS='|' read -r file text; do
        [ -z "$file" ] || echo "$text" >> "$tmp/licenses/$file"
    done <<< "$MACOS_LICENCE_FILES"
}

reject() {
    local output
    if output=$(check_macos_licences "$tmp/licenses" 2>&1) || [[ "$output" != *"$1"* ]]; then
        echo "Expected rejection for: $1" >&2
        exit 1
    fi
}

complete
check_macos_licences "$tmp/licenses"
for name in $(names); do
    complete
    rm "$tmp/licenses/$name"
    reject "missing or empty: $name"
    : > "$tmp/licenses/$name"
    reject "missing or empty: $name"
    echo "something else" > "$tmp/licenses/$name"
    reject "$name does not contain"
done
rm -r "$tmp/licenses"
reject "missing or empty: Nostyra-GPL-3.0.txt"

# The Windows zip and the macOS app carry the same files and the same native libraries.
windows=$(tr -d '\r' < build-portable.ps1 | grep -o "Join-Path \$licenses '[^']*'" | cut -d"'" -f2 | LC_ALL=C sort -u)
diff <(echo "$windows") <(names) || { echo "build-portable.ps1 ships other licence files" >&2; exit 1; }
windows=$(tr -d '\r' < generate-native-notices.ps1 | sed -n "s/.*Crate = '\([^']*\)'.*/\1/p" | LC_ALL=C sort)
[ -n "$windows" ] || { echo "no libraries found in generate-native-notices.ps1" >&2; exit 1; }
for crate in $windows; do
    grep -Eq "^ +$crate https://" generate-macos-notices.sh \
        || { echo "generate-macos-notices.sh lacks $crate" >&2; exit 1; }
done

echo "macOS licence checks passed"
