#!/bin/bash
HARMONY_DICOM_PORT=11112
HARMONY_AET="HARMONY_SCP"
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }
skip() { echo "  ⚠ $1 (skipped)"; }

if ! command -v storescu &>/dev/null; then
    skip "All DICOM tests (storescu not found)"
    echo "Results: $PASS passed, $FAIL failed"
    exit 0
fi

if [ ! -f "$TMP_DIR/test.dcm" ]; then
    skip "All DICOM tests (no test.dcm)"
    echo "Results: $PASS passed, $FAIL failed"
    exit 0
fi

# C-STORE
echo "Test 1: C-STORE to filesystem"
if storescu -aec $HARMONY_AET 127.0.0.1 $HARMONY_DICOM_PORT "$TMP_DIR/test.dcm" > "$TMP_DIR/store_output.txt" 2>&1; then
    pass "C-STORE command succeeded"
    sleep 1
    # Harmony writes to data/dimse/ relative to the pipeline directory (config: path = "data")
    COUNT=$(find "$PIPELINE_DIR/data/dimse" -name "*.dcm" -type f 2>/dev/null | wc -l | tr -d ' ')
    [ "$COUNT" -gt 0 ] && pass "DICOM file stored on filesystem ($COUNT files)" || fail "No DICOM files found in $PIPELINE_DIR/data/dimse"
else
    fail "C-STORE command failed"
fi

echo ""
echo "Results: $PASS passed, $FAIL failed"
[ $FAIL -eq 0 ]
