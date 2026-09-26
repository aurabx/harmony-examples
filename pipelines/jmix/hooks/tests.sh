#!/usr/bin/env bash
# JMIX pipeline tests. Seeds Orthanc with the sample study, then issues a
# JMIX package query for the seeded StudyInstanceUID via the Harmony HTTP
# endpoint. Orthanc is a [[service]] in test.toml, so it is up before this
# hook runs; htest owns its lifecycle.
#
# Seeding lives here (not in setup.sh) because htest runs setup before any
# service is started.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11684
ORTHANC_DICOM_PORT=11642
ORTHANC_HTTP_PORT=11680
ORTHANC_AET="ORTHANC"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# Orthanc's docker readiness probe already gated htest; probing again through
# the shared helper leaves a clear trail if Orthanc restarts mid-run.
wait_for_http "http://127.0.0.1:${ORTHANC_HTTP_PORT}/system" 30

# Seed Orthanc with the sample study. jmix_builder issues C-FIND against
# Orthanc when the JMIX endpoint is queried; without a study present the
# query returns an empty result, not the 200-with-body assertion below.
SAMPLE_DIR="$PIPELINE_DIR/../../samples/dicom/study_1"
[ -d "$SAMPLE_DIR" ] || fail "Sample DICOM directory missing: $SAMPLE_DIR"

SEEDED=0
while IFS= read -r dcm; do
    if storescu -aec "$ORTHANC_AET" 127.0.0.1 "$ORTHANC_DICOM_PORT" "$dcm" \
            > "$TMP_DIR/seed.log" 2>&1; then
        SEEDED=$((SEEDED + 1))
    fi
done < <(find "$SAMPLE_DIR" -name '*.dcm' -type f)

if [ "$SEEDED" -eq 0 ]; then
    fail "No sample instances seeded to Orthanc (see $TMP_DIR/seed.log). Cannot proceed."
fi
pass "Seeded Orthanc with $SEEDED sample instance(s)"

# Give Orthanc a moment to index the study before C-FIND. C-STORE returns
# once Orthanc acknowledges receipt, but query visibility can lag briefly.
sleep 2

STUDY_UID=$(study_uid)
echo "Study UID: $STUDY_UID"

# JMIX query — expect 200 and a JMIX ZIP whose payload/metadata.json carries
# the seeded study UID. The response body is a ZIP so a raw grep would miss
# the UID inside compressed entries; unzip -p extracts metadata.json which is
# plain JSON keyed by StudyInstanceUID.
echo "Test: GET /jmix/api/jmix?studyInstanceUid=<seeded UID>"
JMIX_STATUS=$(curl -sS -o "$TMP_DIR/jmix_response.zip" -w "%{http_code}" \
    -H "Accept: application/zip" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/jmix/api/jmix?studyInstanceUid=${STUDY_UID}" \
    2>"$TMP_DIR/jmix_curl.err")
if [ "$JMIX_STATUS" != "200" ]; then
    report_fail "JMIX query returned HTTP $JMIX_STATUS (see tmp/jmix_response.zip, tmp/jmix_curl.err)"
else
    require_tools unzip
    if ! unzip -p "$TMP_DIR/jmix_response.zip" payload/metadata.json \
            > "$TMP_DIR/jmix_metadata.json" 2>"$TMP_DIR/jmix_unzip.err"; then
        report_fail "JMIX response is not a valid ZIP containing payload/metadata.json (see tmp/jmix_response.zip, tmp/jmix_unzip.err)"
    elif grep -q -F "$STUDY_UID" "$TMP_DIR/jmix_metadata.json"; then
        pass "JMIX query returned 200 and metadata.json contains $STUDY_UID"
    else
        report_fail "JMIX metadata.json did not contain $STUDY_UID (see tmp/jmix_metadata.json)"
    fi
fi

exit "$FAILED"
