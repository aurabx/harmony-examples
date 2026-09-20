#!/usr/bin/env bash
# JMIX Backend integration tests.
#
# The pipeline forwards HTTP JMIX operations to an upstream JMIX server.
# The upstream here is htest's embedded jmix mock; the mock stores whichever
# ZIP was last POSTed and returns it on GET /api/jmix?studyInstanceUid=<UID>.
#
# Flow:
#   1. POST the seeded envelope ZIP through Harmony to the upstream mock.
#   2. Query by studyInstanceUid through Harmony and assert 200.
#   3. Unzip payload/metadata.json from the response and assert the seeded
#      study UID appears — that is the "body_contains study UID" check for
#      a ZIP-shaped response.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11985
MOCK_JMIX_PORT=11999

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

require_tools curl unzip jq

wait_for_http "http://127.0.0.1:${MOCK_JMIX_PORT}/api/jmix/stats" 30

STUDY_UID=$(study_uid)
echo "Study UID: $STUDY_UID"

[ -s "$TMP_DIR/test-envelope.zip" ] || fail "Seeded envelope ZIP missing: $TMP_DIR/test-envelope.zip. Did setup.sh run?"

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# Seed via POST through Harmony. The pipeline should forward this to the
# mock, which stores it and returns it on the next GET by study UID.
echo "Test 1: POST JMIX envelope through Harmony"
POST_STATUS=$(curl -sS -o "$TMP_DIR/post_response.json" -w "%{http_code}" \
    -X POST \
    -H "Content-Type: application/zip" \
    --data-binary "@$TMP_DIR/test-envelope.zip" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/jmix/api/jmix" \
    2>"$TMP_DIR/post_curl.err")
if [ "$POST_STATUS" != "200" ] && [ "$POST_STATUS" != "201" ]; then
    report_fail "POST returned HTTP $POST_STATUS (see tmp/post_response.json, tmp/post_curl.err)"
else
    pass "POST accepted with HTTP $POST_STATUS"
fi

# Query by study UID through Harmony. The mock returns the last uploaded
# ZIP regardless of the query value, so this exercises Harmony's forwarding
# path end-to-end. The response body is the ZIP we just POSTed, whose
# payload/metadata.json carries the study UID we seeded.
echo "Test 2: GET /jmix/api/jmix?studyInstanceUid=<seeded UID>"
GET_STATUS=$(curl -sS -o "$TMP_DIR/jmix_response.zip" -w "%{http_code}" \
    -H "Accept: application/zip" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/jmix/api/jmix?studyInstanceUid=${STUDY_UID}" \
    2>"$TMP_DIR/get_curl.err")
if [ "$GET_STATUS" != "200" ]; then
    report_fail "GET returned HTTP $GET_STATUS (see tmp/jmix_response.zip, tmp/get_curl.err)"
else
    if ! unzip -p "$TMP_DIR/jmix_response.zip" payload/metadata.json \
            > "$TMP_DIR/jmix_metadata.json" 2>"$TMP_DIR/jmix_unzip.err"; then
        report_fail "GET response is not a valid ZIP containing payload/metadata.json (see tmp/jmix_response.zip, tmp/jmix_unzip.err)"
    elif grep -q -F "$STUDY_UID" "$TMP_DIR/jmix_metadata.json"; then
        pass "GET returned 200 and metadata.json contains $STUDY_UID"
    else
        report_fail "GET metadata.json did not contain $STUDY_UID (see tmp/jmix_metadata.json)"
    fi
fi

exit "$FAILED"
