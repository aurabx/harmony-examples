#!/usr/bin/env bash
# FHIR ImagingStudy pipeline test. Seeds Orthanc with the sample study, then
# queries the FHIR endpoint by patient identifier and asserts the FHIR
# Bundle response carries the seeded PatientID.
#
# Orthanc is a [[service]] in test.toml, so it is up before this hook runs;
# htest owns its lifecycle. Seeding lives here (not in setup.sh) because
# htest runs setup before services start.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11781
ORTHANC_DICOM_PORT=11742
ORTHANC_HTTP_PORT=11780
ORTHANC_AET="ORTHANC"
PATIENT_ID="PID156695"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

wait_for_http "http://127.0.0.1:${ORTHANC_HTTP_PORT}/system" 30

# Seed Orthanc with the sample study. The dicom_scu backend issues C-FIND
# for the given PatientID; without a study in Orthanc the pipeline returns
# an empty Bundle at best and hides real regressions.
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

# Let Orthanc index the studies before C-FIND runs through the pipeline.
sleep 2

# FHIR ImagingStudy query — expect 200 and a FHIR Bundle containing the
# seeded PatientID. resourceType=Bundle is present in the JSON envelope even
# when a query returns zero entries, so the PatientID check is the
# load-bearing assertion.
echo "Test: GET /fhir/ImagingStudy?patient=${PATIENT_ID}"
FHIR_STATUS=$(curl -sS -o "$TMP_DIR/fhir_response.json" -w "%{http_code}" \
    -H "Accept: application/fhir+json" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/fhir/ImagingStudy?patient=${PATIENT_ID}" \
    2>"$TMP_DIR/fhir_curl.err")
if [ "$FHIR_STATUS" != "200" ]; then
    report_fail "FHIR query returned HTTP $FHIR_STATUS (see tmp/fhir_response.json, tmp/fhir_curl.err)"
elif grep -q -F "$PATIENT_ID" "$TMP_DIR/fhir_response.json"; then
    pass "FHIR ImagingStudy query returned 200 and body contains $PATIENT_ID"
else
    report_fail "FHIR ImagingStudy query returned 200 but body did not contain $PATIENT_ID (see tmp/fhir_response.json)"
fi

exit "$FAILED"
