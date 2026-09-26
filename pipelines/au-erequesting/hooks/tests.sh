#!/usr/bin/env bash
# AU eRequesting integration tests.
#
# The [[test]] cases in test.toml cover the forward flow's response shape.
# This hook adds two shell-level assertions that would be awkward to spell
# out in TOML:
#
#   1. The forward response body is valid JSON. Any string containing
#      "tasks" would satisfy body_contains, so we parse the response
#      through python3 -m json.tool to prove the fhir_to_http_transform
#      actually produced JSON.
#   2. fhir-server.py logged that it served the forwarded FHIR query,
#      which proves the request round-tripped through Harmony's fhir_server
#      target rather than being short-circuited by the router.
#
# The reverse flow (POST /fhir-bundle) that demo-bidirectional.sh
# exercises is intentionally not tested here: fhir-to-http.toml references
# fhir-to-http.json and http-response-to-fhir.json transforms that do not
# exist in ./transforms/, so with `fail_on_error = false` Harmony forwards
# the raw FHIR bundle to /fhir-bundle on http-server.py, which only
# accepts /orders and returns 404. The reverse assertion is called out
# here rather than papered over.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=13180
FHIR_SERVER_PORT=13188

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."

require_tools curl python3

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# ------------------------------------------------------------------------
# Forward flow: response is valid JSON.
# ------------------------------------------------------------------------
echo "Test 1: GET /service-requests returns valid JSON"
FORWARD_STATUS=$(curl -sS -o "$TMP_DIR/forward_response.json" -w "%{http_code}" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/service-requests?type=Task&owner=kioma-pathology" \
    2>"$TMP_DIR/forward_curl.err")
if [ "$FORWARD_STATUS" != "200" ]; then
    report_fail "Forward GET returned HTTP $FORWARD_STATUS (see tmp/forward_response.json, tmp/forward_curl.err)"
elif ! python3 -m json.tool "$TMP_DIR/forward_response.json" > "$TMP_DIR/forward_response.pretty" 2>"$TMP_DIR/forward_response.err"; then
    report_fail "Forward response is not valid JSON (see tmp/forward_response.json, tmp/forward_response.err)"
else
    pass "Forward response is valid JSON (HTTP 200)"
fi

# ------------------------------------------------------------------------
# fhir-server.py received the FHIR query that http-request-to-fhir.json
# built, with no body. The service prints
# "Received GET <path?query> query with <n> body bytes" for every
# non-health GET. /Task?owner=kioma-pathology only exists after the
# transform: the client asked for /service-requests?type=Task&owner=...
# A non-zero body size means the spec leaked its output into the GET body.
# ------------------------------------------------------------------------
echo "Test 2: fhir-server.py received the transformed FHIR query with no body"
FHIR_LOG="$TMP_DIR/fhir-server.log"
EXPECTED_QUERY="Received GET /Task?owner=kioma-pathology query with 0 body bytes"
if [ ! -s "$FHIR_LOG" ]; then
    report_fail "fhir-server.py log is missing or empty: $FHIR_LOG"
elif ! grep -q "Received GET" "$FHIR_LOG"; then
    report_fail "fhir-server.py never logged a forwarded query (see $FHIR_LOG)"
elif grep "Received GET" "$FHIR_LOG" | grep -v -q -F "$EXPECTED_QUERY"; then
    report_fail "fhir-server.py logged a GET other than '${EXPECTED_QUERY}' (see $FHIR_LOG)"
else
    pass "fhir-server.py received only '${EXPECTED_QUERY}'"
fi

exit "$FAILED"
