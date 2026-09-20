# Shared hook library for htest.
#
# htest exports HTEST_LIB pointing at this file, so hooks source it as:
#   source "$HTEST_LIB"
# or
#   . "$HTEST_LIB"
#
# HTEST_HOOKS_DIR is the parent directory, useful for calling helpers like
# verify_retrieval.py:
#   python3 "$HTEST_HOOKS_DIR/verify_retrieval.py" ...
#
# This library does not set shell options (set -euo pipefail) — hooks decide
# their own shell behaviour. Each function is defensive on its own: quoted
# expansions, explicit return-code checks, no mutation of global shell state
# (no trap, no altering of IFS or `set` flags).

# _htest_stable_study_uid: source of a stable StudyInstanceUID used by DICOM
# tests. Value taken from samples/dicom/study_1 (extracted with dcmdump on
# 2026-09-20). If new fixtures are added, this constant stays anchored to
# study_1 unless callers pass a different UID explicitly.
_htest_stable_study_uid='1.2.826.0.1.3680043.9.7133.3280065491876470'

# pass MESSAGE: print a formatted success line to stdout and return 0.
pass() {
    printf 'PASS: %s\n' "$*"
    return 0
}

# fail MESSAGE: print a formatted failure line to stderr and exit 1.
# Exits the current shell (or subshell); callers that need to keep running
# after a failed check should not use this function.
fail() {
    printf 'FAIL: %s\n' "$*" >&2
    exit 1
}

# require_tools TOOL...: verify every named tool is on PATH via command -v.
# Calls fail on the first missing tool.
require_tools() {
    if [ "$#" -eq 0 ]; then
        fail "require_tools called with no arguments"
    fi
    local tool
    for tool in "$@"; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            fail "Required tool not found on PATH: $tool"
        fi
    done
    return 0
}

# study_uid: echo the stable DICOM Study Instance UID used by the sample
# study at samples/dicom/study_1. No arguments.
study_uid() {
    printf '%s\n' "$_htest_stable_study_uid"
}

# wait_for_http URL [TIMEOUT_SECONDS]: poll URL at 200ms intervals until curl
# reports a 2xx response, or the timeout elapses. Default timeout is 30s.
# On success, returns 0. On timeout, calls fail with the URL and elapsed
# seconds. Requires curl.
wait_for_http() {
    if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
        fail "wait_for_http usage: wait_for_http URL [TIMEOUT_SECONDS]"
    fi
    local url="$1"
    local timeout="${2:-30}"

    if ! command -v curl >/dev/null 2>&1; then
        fail "wait_for_http needs curl on PATH"
    fi

    local start_epoch
    start_epoch=$(date +%s)
    local deadline=$(( start_epoch + timeout ))

    while :; do
        if curl -sf -o /dev/null "$url"; then
            return 0
        fi
        local now
        now=$(date +%s)
        if [ "$now" -ge "$deadline" ]; then
            local elapsed=$(( now - start_epoch ))
            fail "wait_for_http timed out after ${elapsed}s waiting for ${url}"
        fi
        # 200ms poll interval. sleep supports fractional seconds on macOS/Linux
        # with the coreutils/BSD implementations shipped in every supported env.
        sleep 0.2
    done
}

# orthanc_count BASE_URL: GET ${BASE_URL}/instances and echo the length of
# the returned JSON array. On non-2xx or malformed JSON, calls fail.
# Requires curl and jq.
orthanc_count() {
    if [ "$#" -ne 1 ]; then
        fail "orthanc_count usage: orthanc_count BASE_URL"
    fi
    local base="$1"

    if ! command -v curl >/dev/null 2>&1; then
        fail "orthanc_count needs curl on PATH"
    fi
    if ! command -v jq >/dev/null 2>&1; then
        fail "orthanc_count needs jq on PATH"
    fi

    local url="${base%/}/instances"
    local body
    if ! body=$(curl -sf "$url"); then
        fail "orthanc_count: HTTP request to ${url} did not return 2xx"
    fi

    local count
    if ! count=$(printf '%s' "$body" | jq 'length' 2>/dev/null); then
        fail "orthanc_count: response from ${url} is not a JSON array"
    fi

    # jq 'length' on a non-array produces a number or errors. Guard the "number
    # from a non-array" case by also asserting the top-level type is array.
    local kind
    if ! kind=$(printf '%s' "$body" | jq -r 'type' 2>/dev/null); then
        fail "orthanc_count: response from ${url} is not JSON"
    fi
    if [ "$kind" != "array" ]; then
        fail "orthanc_count: response from ${url} is JSON ${kind}, expected array"
    fi

    printf '%s\n' "$count"
}
