#!/usr/bin/env bash
# Backend request-log assertion for the two-node data-mesh test.
#
# htest runs this hook after the [[test]] cases. Those cases send:
#   - GET  /api/test and POST /api/data through node B (expected to reach the backend)
#   - three GET /api/test requests straight to node A without a valid mesh
#     JWT (expected to get 401 and never reach the backend)
#
# A 401 alone does not prove the backend was spared: node A could call the
# backend first and reject afterwards. The backend appends
# "METHOD PATH authorization_headers=N" to tmp/backend-requests.log for every
# non-health request, so the log must hold exactly the two mesh requests and
# nothing else. N must be 0: the mesh JWT is for node-to-node authentication
# and node A does not forward it to the backend.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."

REQUEST_LOG="$TMP_DIR/backend-requests.log"
[ -f "$REQUEST_LOG" ] || fail "Backend request log not found: $REQUEST_LOG"

EXPECTED=$'GET /api/test authorization_headers=0\nPOST /api/data authorization_headers=0'
ACTUAL=$(cat "$REQUEST_LOG")

if [ "$ACTUAL" != "$EXPECTED" ]; then
    printf 'FAIL: backend request log does not match the two mesh requests.\n' >&2
    printf -- '--- expected\n%s\n--- actual (%s)\n%s\n' "$EXPECTED" "$REQUEST_LOG" "$ACTUAL" >&2
    exit 1
fi

pass "Backend received exactly GET /api/test and POST /api/data, neither with an Authorization header; the three rejected requests to node A never reached it"
