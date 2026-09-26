#!/usr/bin/env bash
# Tests for htest/hooks/lib.sh.
#
# The library is sourced without setting global shell options; each function
# is checked with either a subshell (for functions that exit on failure) or
# a direct invocation (for functions that only return).
#
# Invoked from the Rust integration test at htest/tests/lib_shell.rs, which
# passes the library path as $1. Also runnable manually:
#   bash htest/hooks/tests/lib_test.sh path/to/lib.sh

set -u

LIB="${1:-}"
if [ -z "$LIB" ] || [ ! -f "$LIB" ]; then
    printf 'lib_test.sh: missing library path (arg 1). Got: %s\n' "$LIB" >&2
    exit 2
fi

# shellcheck disable=SC1090
. "$LIB"

FAILED=0
note() { printf '  - %s\n' "$*"; }
check() {
    local label="$1"
    local rc="$2"
    local want="$3"
    if [ "$rc" -eq "$want" ]; then
        note "PASS ${label} (rc=${rc})"
    else
        note "FAIL ${label} (rc=${rc}, want=${want})"
        FAILED=1
    fi
}

echo "== pass prints and exits 0"
out=$(pass "ok"; echo "rc=$?")
case "$out" in
    *"PASS: ok"*"rc=0"*) note "PASS pass prints and returns 0" ;;
    *) note "FAIL pass output: $out"; FAILED=1 ;;
esac

echo "== require_tools true"
( require_tools true ) >/dev/null 2>&1
check "require_tools true succeeds" "$?" 0

echo "== require_tools missing tool"
( require_tools this-does-not-exist-xyz ) >/dev/null 2>&1
check "require_tools on missing tool exits 1" "$?" 1

echo "== require_tools with no args"
( require_tools ) >/dev/null 2>&1
check "require_tools with no args exits 1" "$?" 1

echo "== fail exits 1"
( fail "boom" ) >/dev/null 2>&1
check "fail exits 1" "$?" 1

echo "== study_uid emits a non-empty stable value"
uid=$(study_uid)
if [ -n "$uid" ] && [ "$uid" = "1.2.826.0.1.3680043.9.7133.3280065491876470" ]; then
    note "PASS study_uid returned expected stable value"
else
    note "FAIL study_uid returned: '${uid}'"
    FAILED=1
fi

echo "== wait_for_http times out against an unreachable URL"
# 127.0.0.1:1 refuses connections immediately, so this exits on the timeout branch.
start=$(date +%s)
( wait_for_http "http://127.0.0.1:1" 1 ) >/dev/null 2>&1
rc=$?
end=$(date +%s)
elapsed=$(( end - start ))
if [ "$rc" -eq 1 ] && [ "$elapsed" -le 3 ]; then
    note "PASS wait_for_http timed out (rc=${rc}, elapsed=${elapsed}s)"
else
    note "FAIL wait_for_http (rc=${rc}, elapsed=${elapsed}s, want rc=1 and elapsed<=3)"
    FAILED=1
fi

# orthanc_count is not exercised here: it would need a stub HTTP server bound
# to a free port, which adds a dependency (python3 -m http.server) and a race
# on shutdown. The Rust builder test covers the happy path indirectly by
# proving lib.sh reaches hooks; behaviour of orthanc_count against a real
# Orthanc is covered by the streaming-dicom pipeline in Phase 2.

if [ "$FAILED" -eq 0 ]; then
    echo "OK"
    exit 0
fi
echo "FAILURES"
exit 1
