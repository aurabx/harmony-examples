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
SAMPLE_DIR="$PIPELINE_DIR/../../samples/dicom"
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

# Test 1: Harmony HTTP endpoint responds. 200 or 404 both prove the listener
# is up — the router may reject an unmapped path with 404 while the process
# itself is healthy.
echo "Test 1: Harmony HTTP endpoint responds"
HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null "http://127.0.0.1:${HARMONY_HTTP_PORT}/")
if [ "$HTTP_CODE" = "200" ] || [ "$HTTP_CODE" = "404" ]; then
    pass "Harmony responds (HTTP $HTTP_CODE)"
else
    report_fail "Harmony not responding (HTTP $HTTP_CODE)"
fi

# Test 2: Fetch a seeded study through Harmony's DICOM backend proxy.
echo "Test 2: Fetch studies via Harmony DICOM backend"
ORTHANC_STUDIES=$(curl -sf "http://127.0.0.1:${ORTHANC_HTTP_PORT}/studies" 2>/dev/null || echo "[]")
STUDY_UID=$(printf '%s' "$ORTHANC_STUDIES" \
    | python3 -c "import sys,json; s=json.load(sys.stdin); print(s[0] if s else '')" \
    2>/dev/null || echo "")

if [ -n "$STUDY_UID" ]; then
    HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null \
        "http://127.0.0.1:${HARMONY_HTTP_PORT}/dicom/studies/${STUDY_UID}")
    if [ "$HTTP_CODE" = "200" ]; then
        pass "GET study via proxy (200)"
    else
        report_fail "GET study via proxy (HTTP $HTTP_CODE)"
    fi
else
    echo "WARN: no studies in Orthanc, skipping proxy test"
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
