#!/bin/bash
HARMONY_PORT=8085
ORTHANC_HTTP_PORT=8042
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }

# Test 1: Harmony HTTP endpoint is reachable
echo "Test 1: Harmony HTTP endpoint responds"
HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null "http://127.0.0.1:$HARMONY_PORT/")
if [ "$HTTP_CODE" = "200" ] || [ "$HTTP_CODE" = "404" ]; then
    pass "Harmony responds (HTTP $HTTP_CODE)"
else
    fail "Harmony not responding ($HTTP_CODE)"
fi

# Test 2: Fetch studies from Orthanc and proxy through Harmony
echo "Test 2: Fetch studies via Harmony DICOM backend"
ORTHANC_STUDIES=$(curl -sf http://127.0.0.1:$ORTHANC_HTTP_PORT/studies 2>/dev/null || echo "[]")
STUDY_UID=$(echo "$ORTHANC_STUDIES" | python3 -c "import sys,json; studies=json.load(sys.stdin); print(studies[0] if studies else '')" 2>/dev/null || echo "")

if [ -n "$STUDY_UID" ]; then
    HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null \
        "http://127.0.0.1:$HARMONY_PORT/dicom/studies/$STUDY_UID")
    [ "$HTTP_CODE" = "200" ] && pass "GET study via proxy (200)" || fail "GET study via proxy ($HTTP_CODE)"
else
    echo "  ⚠ No studies in Orthanc, skipping proxy test"
fi

# Test 3: Management API
echo "Test 3: Management API"
HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null "http://127.0.0.1:9090/admin/info")
[ "$HTTP_CODE" = "200" ] && pass "Management API /admin/info (200)" || fail "Management API ($HTTP_CODE)"

echo ""
echo "Results: $PASS passed, $FAIL failed"

# Cleanup
docker stop harmony-dicom-backend-orthanc > /dev/null 2>&1 || true
docker rm harmony-dicom-backend-orthanc > /dev/null 2>&1 || true

[ $FAIL -eq 0 ]
