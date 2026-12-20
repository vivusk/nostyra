#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"

# codesign's default display handles DER-only distribution signatures.
header=$'[Dict]\n\t[Key] application-identifier\n\t[Value]\n\t\t[String] TEAM.com.nostyra.launcher'
entry() { printf '\t[Key] %s\n\t[Value]\n\t\t%s' "$1" "$2"; }
check() { printf '%s\n' "$1" | awk -v expected_app_id="${2:-}" -f check-ios-entitlements.awk; }
reject() {
    if check "$@" 2>/dev/null; then
        echo "Unexpectedly accepted invalid entitlements" >&2
        exit 1
    fi
}

check "$header"
check "$header" TEAM.com.nostyra.launcher
reject "$header" OTHERTEAM.com.nostyra.launcher
reject "$header" TEAM.com.nostyra.other
check "$header"$'\n'"$(entry get-task-allow '[Bool] false')"
reject ""
reject "[Dict]"
reject "$header"$'\n\t[Key] get-task-allow'
reject "$header"$'\n'"$(entry get-task-allow '[Bool] true')"
reject "$header"$'\n'"$(entry com.apple.security.get-task-allow '[Bool] true')"
reject "$header"$'\n'"$(entry get-task-allow '[String] false')"
reject "$header"$'\n'"$(entry dynamic-codesigning '[Bool] false')"
echo "iOS entitlement checks passed"
