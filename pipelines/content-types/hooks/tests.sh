#!/usr/bin/env bash
# content-types shell tests.
#
# The [[test]] cases in test.toml cover content-type accept and reject
# outcomes. This hook exercises the pipeline's rate_limit rule, which htest
# cannot loop over with plain [[test]] cases.
#
# The rate_limit rule in pipelines/multi-content.toml is:
#   max_requests = 200, window_seconds = 60
#
# Every request that reaches the pipeline (accepted or content-type-rejected)
# increments the counter for its client IP. The [[test]] cases fire three
# requests before this hook runs, so the counter starts at 3 here. We fire
# well beyond max_requests to guarantee the bucket is saturated, then assert
# the final request returns 429 Too Many Requests. Firing more than 200
# extra requests keeps the assertion stable against small changes in test
# ordering or repeated runs within the same 60s window.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=13280
BURST_TOTAL=220

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."

require_tools curl

TARGET="http://127.0.0.1:${HARMONY_HTTP_PORT}/api"
LOG_FILE="$TMP_DIR/rate-limit-burst.log"
: > "$LOG_FILE"

FAILED=0
LAST_STATUS=""
DENIED_COUNT=0

for i in $(seq 1 "$BURST_TOTAL"); do
    STATUS=$(curl -sS -o /dev/null -w "%{http_code}" \
        -X POST \
        -H "Content-Type: application/json" \
        -d '{"probe":"rate-limit"}' \
        "$TARGET" 2>>"$LOG_FILE" || echo "curl_error")
    printf '%d %s\n' "$i" "$STATUS" >> "$LOG_FILE"
    LAST_STATUS="$STATUS"
    if [ "$STATUS" = "429" ]; then
        DENIED_COUNT=$((DENIED_COUNT + 1))
    fi
done

if [ "$LAST_STATUS" != "429" ]; then
    printf 'FAIL: expected final request (%d of %d) to return 429, got %s (see %s)\n' \
        "$BURST_TOTAL" "$BURST_TOTAL" "$LAST_STATUS" "$LOG_FILE" >&2
    FAILED=1
elif [ "$DENIED_COUNT" -lt 1 ]; then
    printf 'FAIL: expected at least one 429 across %d requests, saw %d (see %s)\n' \
        "$BURST_TOTAL" "$DENIED_COUNT" "$LOG_FILE" >&2
    FAILED=1
else
    pass "rate_limit tripped after saturating the bucket (${DENIED_COUNT} of ${BURST_TOTAL} requests returned 429; last=${LAST_STATUS})"
fi

exit "$FAILED"
