#!/usr/bin/env bash
# Webhook middleware assertion.
#
# The prior [[test]] block POSTs through Harmony and confirms the client sees
# a 200. The webhook middleware in harmony-proxy fires its POST from a
# tokio::spawn task, so the mock recording can lag the client response.
#
# This hook polls the mock's /_htest/received endpoint until it contains the
# distinctive id "abc-123" carried in the metadata_transform spec
# (transforms/set_webhook_metadata.json). That id lands in the webhook
# payload's `extra` field, which the middleware always emits. It proves the
# mock received the POST end-to-end, not merely that Harmony returned 200.
set -uo pipefail

source "$HTEST_LIB"

MOCK_URL="http://127.0.0.1:12001/_htest/received"
NEEDLE="abc-123"
TIMEOUT_SECS=10

require_tools curl

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

start_epoch=$(date +%s)
deadline=$(( start_epoch + TIMEOUT_SECS ))

while :; do
    if curl -sS -o "$TMP_DIR/webhook_received.json" "$MOCK_URL" \
            2>"$TMP_DIR/webhook_received.err"; then
        if grep -q -F "$NEEDLE" "$TMP_DIR/webhook_received.json"; then
            pass "Mock recorded webhook POST containing ${NEEDLE}"
            break
        fi
    fi
    now=$(date +%s)
    if [ "$now" -ge "$deadline" ]; then
        elapsed=$(( now - start_epoch ))
        report_fail "Mock did not record webhook containing ${NEEDLE} within ${elapsed}s (see tmp/webhook_received.json, tmp/webhook_received.err)"
        break
    fi
    sleep 0.2
done

exit "$FAILED"
