#!/usr/bin/env bash
# DICOM Backend tests. Exercises HTTP -> DICOM SCU translation via Harmony.
#
# Orthanc is started as a [[service]] in test.toml, so it is up before this
# hook runs. htest owns its lifecycle; this script does not manage docker.
# Seeding Orthanc happens here (not in setup.sh) because setup runs before
# services start.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11285
HARMONY_MGMT_PORT=11290
ORTHANC_DICOM_PORT=11242
ORTHANC_HTTP_PORT=11280
ORTHANC_AET="ORTHANC"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# Orthanc's docker readiness probe already gated htest, but a second probe
# via the shared helper leaves a clear trail if Orthanc restarts mid-run.
wait_for_http "http://127.0.0.1:${ORTHANC_HTTP_PORT}/system" 30

# Seed Orthanc with a few sample instances so the proxied HTTP -> DICOM read
# has real studies to return. Missing samples are not fatal — the pipeline
# still exercises the HTTP surface — but they are reported so the run does
# not silently regress.
# study_1 is uncompressed. storescu cannot send the compressed sample studies
# to a peer that does not accept their transfer syntax.
SAMPLE_DIR="$PIPELINE_DIR/../../samples/dicom/study_1"
SEEDED=0
if [ -d "$SAMPLE_DIR" ]; then
    while IFS= read -r dcm; do
        if storescu -aec "$ORTHANC_AET" 127.0.0.1 "$ORTHANC_DICOM_PORT" "$dcm" \
                > "$TMP_DIR/seed.log" 2>&1; then
            SEEDED=$((SEEDED + 1))
        fi
    done < <(find "$SAMPLE_DIR" -name '*.dcm' -type f | head -5)
fi
if [ "$SEEDED" -gt 0 ]; then
    pass "Seeded Orthanc with $SEEDED sample instance(s)"
else
    echo "WARN: no sample instances seeded (see $TMP_DIR/seed.log)"
fi

# The dicom_scu backend takes the DIMSE operation from the last path segment
# (/echo, /find, /get) and the query keys from a DICOM JSON identifier in the
# request body.

# Test 1: C-ECHO to Orthanc through Harmony.
echo "Test 1: C-ECHO via Harmony DICOM backend"
HTTP_CODE=$(curl -s -w "%{http_code}" -o "$TMP_DIR/echo_response.json" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/echo")
if [ "$HTTP_CODE" = "200" ] && grep -q '"success":true' "$TMP_DIR/echo_response.json"; then
    pass "C-ECHO via proxy (200)"
else
    report_fail "C-ECHO via proxy (HTTP $HTTP_CODE, see $TMP_DIR/echo_response.json)"
fi

# Test 2: C-GET a seeded study through Harmony, keyed by its StudyInstanceUID.
# Orthanc's REST API lists its own study IDs, so read the UID from the study.
echo "Test 2: Fetch a study via Harmony DICOM backend"
ORTHANC_STUDY_ID=$(curl -sf "http://127.0.0.1:${ORTHANC_HTTP_PORT}/studies" 2>/dev/null \
    | python3 -c "import sys,json; s=json.load(sys.stdin); print(s[0] if s else '')" 2>/dev/null)
STUDY_UID=""
if [ -n "$ORTHANC_STUDY_ID" ]; then
    STUDY_UID=$(curl -sf "http://127.0.0.1:${ORTHANC_HTTP_PORT}/studies/${ORTHANC_STUDY_ID}" \
        | python3 -c "import sys,json; print(json.load(sys.stdin)['MainDicomTags']['StudyInstanceUID'])" 2>/dev/null)
fi

if [ -n "$STUDY_UID" ]; then
    HTTP_CODE=$(curl -s -w "%{http_code}" -o "$TMP_DIR/get_response.json" \
        -X POST -H "Content-Type: application/json" \
        -d "{\"0020000D\":{\"vr\":\"UI\",\"Value\":[\"${STUDY_UID}\"]}}" \
        "http://127.0.0.1:${HARMONY_HTTP_PORT}/get")
    if [ "$HTTP_CODE" != "200" ]; then
        report_fail "C-GET study via proxy (HTTP $HTTP_CODE, see $TMP_DIR/get_response.json)"
    elif RETRIEVED=$(python3 - "$TMP_DIR/get_response.json" "$STUDY_UID" <<'PY'
import json
import sys

response = json.load(open(sys.argv[1], encoding="utf-8"))
instances = response.get("instances") or []
uids = {i.get("0020000D", {}).get("Value", [None])[0] for i in instances}
if not response.get("success") or not instances or uids != {sys.argv[2]}:
    sys.exit(1)
print(len(instances))
PY
    ); then
        pass "C-GET study via proxy returned $RETRIEVED instance(s) of the requested study"
    else
        report_fail "C-GET response holds no instances of study $STUDY_UID (see $TMP_DIR/get_response.json)"
    fi
else
    report_fail "No study found in Orthanc to fetch (see $TMP_DIR/seed.log)"
fi

# Test 3: Management API.
echo "Test 3: Management API"
HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null "http://127.0.0.1:${HARMONY_MGMT_PORT}/admin/info")
if [ "$HTTP_CODE" = "200" ]; then
    pass "Management API /admin/info (200)"
else
    report_fail "Management API (HTTP $HTTP_CODE)"
fi

exit "$FAILED"
