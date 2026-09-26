#!/usr/bin/env bash
# HTTP/3 assertions for the HTTP/3 Listener example.
#
# htest's own HTTP client cannot speak HTTP/3, so these cases use curl.
# --http3-only stops curl from falling back to TCP. A pass therefore means
# the request travelled over QUIC to Harmony's HTTP/3 listener on UDP 12801.
#
# -k skips certificate verification. setup.sh may keep a certificate the
# user created by hand, and these cases test transport and routing, not PKI.
set -euo pipefail

source "$HTEST_LIB"

require_tools curl
if ! curl --version | grep -q 'HTTP3'; then
    fail "curl on PATH ($(command -v curl)) was built without HTTP/3 support. Install a curl with HTTP3 in its Features line (for example Homebrew curl) and put it first on PATH."
fi

H3_BASE="https://127.0.0.1:12801"

# h3_get PATH: GET over HTTP/3 only. Prints "<http_version> <status>" on the
# first line and the body after it.
h3_get() {
    curl --http3-only -k -sS --max-time 10 \
        -w '%{http_version} %{http_code}\n' -o "$TMP_DIR/h3-body" \
        "$H3_BASE$1" || fail "curl --http3-only $H3_BASE$1 failed"
    cat "$TMP_DIR/h3-body"
}

# Case 1: a routed request reaches the backend through the pipeline.
out=$(h3_get /api/data.json)
meta=$(printf '%s\n' "$out" | head -n 1)
body=$(printf '%s\n' "$out" | tail -n +2)
[ "$meta" = "3 200" ] || fail "GET /api/data.json over HTTP/3: expected '3 200', got '$meta'. Body: $body"
printf '%s' "$body" | grep -q '"source":"http3-listener-backend"' \
    || fail "GET /api/data.json over HTTP/3: body did not come from the backend: $body"
# The passthru middleware adds mw_right to JSON bodies, so its presence shows
# the request ran through the pipeline and was not answered by the adapter.
printf '%s' "$body" | grep -q '"mw_right":true' \
    || fail "GET /api/data.json over HTTP/3: passthru middleware marker missing: $body"
pass "GET /api/data.json over HTTP/3 returned the backend body through the pipeline"

# Case 2: a path outside the /api endpoint is not routed over HTTP/3.
out=$(h3_get /not-routed)
meta=$(printf '%s\n' "$out" | head -n 1)
[ "$meta" = "3 404" ] || fail "GET /not-routed over HTTP/3: expected '3 404', got '$meta'"
pass "GET /not-routed over HTTP/3 returned 404"
