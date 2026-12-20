# Validate the top-level dictionary from macOS codesign --entitlements -.
# An app identifier is required because codesign also succeeds for empty input.
function reject(reason) {
    print "Invalid release entitlements: " reason > "/dev/stderr"
    failed = 1
    exit 1
}
NR == 1 {
    if ($0 != "[Dict]") reject("expected a dictionary")
    next
}
state == "marker" {
    if ($0 != "\t[Value]") reject("missing value marker")
    state = "value"
    next
}
state == "value" {
    if (!/^\t\t\[[[:alpha:]]+\]/) reject("missing typed value")
    if (key == "application-identifier") {
        if (!/^\t\t\[String\] .+/) reject("invalid application identifier")
        if (expected_app_id != "" && $0 != "\t\t[String] " expected_app_id)
            reject("application identifier does not match the release team and bundle")
        identified = 1
    }
    if (key ~ /(^|\.)get-task-allow$/ && $0 != "\t\t[Bool] false")
        reject("get-task-allow must be false")
    state = ""
    next
}
/^\t\t/ { next } # Nested array/dictionary members.
{
    if (!/^\t\[Key\] [^[:space:]]+$/) reject("unexpected dictionary entry")
    key = $2
    if (key ~ /(^|\.)dynamic-codesigning$/) reject("dynamic-codesigning is forbidden")
    state = "marker"
}
END {
    if (!failed && (state || !identified)) reject("incomplete or missing dictionary")
}
