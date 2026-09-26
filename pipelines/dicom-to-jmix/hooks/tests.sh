#!/usr/bin/env bash
# DICOM to JMIX bridge tests. C-STORE a sample study into Harmony's DIMSE
# port; the pipeline builds a JMIX envelope and forwards it to the embedded
# mock upstream. Assert that (a) the mock received the envelope and (b) a
# GET on the Harmony JMIX HTTP endpoint returns 200 and carries the seeded
# StudyInstanceUID.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_DIMSE_PORT=11813
HARMONY_HTTP_PORT=11886
MOCK_JMIX_PORT=11897

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# C-ECHO to prove the DIMSE listener is up before pushing files.
echo "Test 1: C-ECHO to Harmony DIMSE"
if echoscu -aec JMIX_RECEIVER -aet TEST_SCU 127.0.0.1 "$HARMONY_DIMSE_PORT" \
        > "$TMP_DIR/echo.log" 2>&1; then
    pass "C-ECHO accepted"
else
    fail "C-ECHO to Harmony failed (see tmp/echo.log). Cannot proceed."
fi

STUDY_UID=$(study_uid)
echo "Study UID: $STUDY_UID"

# Seed via C-STORE against Harmony's DIMSE port. The dicom_to_jmix pipeline
# runs jmix_builder over the received instances and forwards to the mock.
SAMPLE_DIR="$PIPELINE_DIR/../../samples/dicom/study_1"
[ -d "$SAMPLE_DIR" ] || fail "Sample DICOM directory missing: $SAMPLE_DIR"

STORED=0
while IFS= read -r dcm; do
    if storescu -aec JMIX_RECEIVER -aet TEST_SCU 127.0.0.1 "$HARMONY_DIMSE_PORT" "$dcm" \
            > "$TMP_DIR/store.log" 2>&1; then
        STORED=$((STORED + 1))
    fi
done < <(find "$SAMPLE_DIR" -name '*.dcm' -type f)

if [ "$STORED" -eq 0 ]; then
    fail "No sample instances stored via C-STORE (see $TMP_DIR/store.log). Cannot proceed."
fi
pass "C-STORE succeeded for $STORED instance(s)"

# Give the pipeline time to run jmix_builder and forward. jmix_builder does
# file hashing and manifest generation before the HTTP POST to the mock.
sleep 8

# Mock stats prove the envelope traversed the pipeline end-to-end.
echo "Test 2: mock upstream received the envelope"
STATS_STATUS=$(curl -sS -o "$TMP_DIR/mock_stats.json" -w "%{http_code}" \
    "http://127.0.0.1:${MOCK_JMIX_PORT}/api/jmix/stats" \
    2>"$TMP_DIR/mock_curl.err")
if [ "$STATS_STATUS" != "200" ]; then
    report_fail "Mock stats returned HTTP $STATS_STATUS (see tmp/mock_stats.json, tmp/mock_curl.err)"
else
    COUNT=$(jq -r '.envelope_count // 0' < "$TMP_DIR/mock_stats.json" 2>/dev/null || echo 0)
    if [ "$COUNT" -gt 0 ]; then
        pass "Mock upstream received $COUNT envelope(s)"
    else
        report_fail "Mock upstream received 0 envelopes (see tmp/mock_stats.json)"
    fi
fi

# Harmony local JMIX query — the jmix_query pipeline serves from the local
# store where jmix_builder wrote the envelope. Expect 200 and the seeded
# StudyInstanceUID to appear in the JMIX package's metadata.json.
echo "Test 3: GET /jmix/api/jmix?studyInstanceUid=<seeded UID>"
JMIX_STATUS=$(curl -sS -o "$TMP_DIR/jmix_response.zip" -w "%{http_code}" \
    -H "Accept: application/zip" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/jmix/api/jmix?studyInstanceUid=${STUDY_UID}" \
    2>"$TMP_DIR/jmix_curl.err")
if [ "$JMIX_STATUS" != "200" ]; then
    report_fail "Harmony JMIX query returned HTTP $JMIX_STATUS (see tmp/jmix_response.zip, tmp/jmix_curl.err)"
else
    if unzip -p "$TMP_DIR/jmix_response.zip" payload/metadata.json \
            > "$TMP_DIR/jmix_metadata.json" 2>"$TMP_DIR/jmix_unzip.err" \
       && grep -q -F "$STUDY_UID" "$TMP_DIR/jmix_metadata.json"; then
        pass "Harmony JMIX query returned 200 and metadata.json contains $STUDY_UID"
    else
        report_fail "Harmony JMIX response did not contain $STUDY_UID (see tmp/jmix_response.zip, tmp/jmix_metadata.json, tmp/jmix_unzip.err)"
    fi
fi

exit "$FAILED"
