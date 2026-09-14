#!/bin/bash
# DICOM to DICOMweb bridge tests (DCMTK optional)
HARMONY_DICOM_PORT=11112
MOCK_PORT=8042
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }
skip() { echo "  ⚠ $1 (skipped)"; }

# Check DICOM SCP is listening
if nc -z 127.0.0.1 $HARMONY_DICOM_PORT 2>/dev/null; then
    pass "DICOM SCP port $HARMONY_DICOM_PORT is listening"
else
    fail "DICOM SCP port $HARMONY_DICOM_PORT is not listening"
fi

# Check DICOMweb backend is accessible
HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null "http://127.0.0.1:$MOCK_PORT/dicom-web/studies")
if [ "$HTTP_CODE" = "200" ] || [ "$HTTP_CODE" = "204" ]; then
    pass "DICOMweb backend accessible (HTTP $HTTP_CODE)"
else
    fail "DICOMweb backend not accessible (HTTP $HTTP_CODE)"
fi

if command -v echoscu &>/dev/null; then
    # Record log count before
    LOG_BEFORE=$(wc -l < "$TMP_DIR/_htest_log.txt" 2>/dev/null || echo 0)

    echo "Test: C-FIND (DICOM → DICOMweb bridge)"
    findscu -v -aec HARMONY_SCP -S 127.0.0.1 $HARMONY_DICOM_PORT -k "0020,000D=1.2.3.4.5.6.7" > /dev/null 2>&1 || true
    sleep 1

    # Check mock received a DICOMweb GET
    LOG=$(curl -s "http://127.0.0.1:$MOCK_PORT/_htest/log")
    if echo "$LOG" | grep -q "DICOMweb GET"; then
        pass "DICOM C-FIND bridged to DICOMweb GET"
    else
        fail "No DICOMweb GET recorded (C-FIND may not have been bridged)"
    fi
else
    skip "C-FIND bridge test (echoscu/findscu not available)"
fi

if command -v storescu &>/dev/null; then
    DICOM_FILE=$(find "$PIPELINE_DIR/../../samples" -name "*.dcm" -type f 2>/dev/null | head -1)
    if [ -n "$DICOM_FILE" ]; then
        echo "Test: C-STORE (DICOM → DICOMweb STOW-RS bridge)"
        storescu -aec HARMONY_SCP 127.0.0.1 $HARMONY_DICOM_PORT "$DICOM_FILE" > /dev/null 2>&1 || true
        sleep 1
        LOG=$(curl -s "http://127.0.0.1:$MOCK_PORT/_htest/log")
        if echo "$LOG" | grep -q "DICOMweb POST"; then
            pass "DICOM C-STORE bridged to DICOMweb STOW-RS"
        else
            fail "No DICOMweb POST recorded"
        fi
    else
        skip "C-STORE bridge test (no sample DICOM files)"
    fi
fi

echo ""
echo "Results: $PASS passed, $FAIL failed"
[ $FAIL -eq 0 ]
