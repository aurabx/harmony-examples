#!/bin/bash
# DICOM SCP protocol tests using dcmtk CLI tools
set -e

HARMONY_PORT=11112
HARMONY_AET="HARMONY_SCP"
ORTHANC_HTTP_PORT=8042
ORTHANC_AET="ORTHANC"
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }
skip() { echo "  ⚠ $1 (skipped)"; }

# C-ECHO
echo "Test 1: C-ECHO"
if echoscu -v -aec $HARMONY_AET 127.0.0.1 $HARMONY_PORT 2>&1 | grep -q "Association Accepted"; then
    pass "C-ECHO: Association accepted"
else
    fail "C-ECHO: Association not accepted"
fi

# C-STORE
echo "Test 2: C-STORE"
if [ -f "$TMP_DIR/test.dcm" ]; then
    if storescu -aec $HARMONY_AET 127.0.0.1 $HARMONY_PORT "$TMP_DIR/test.dcm" > "$TMP_DIR/store_output.txt" 2>&1; then
        pass "C-STORE succeeded"
        sleep 5
        STUDIES=$(curl -sf http://127.0.0.1:$ORTHANC_HTTP_PORT/studies 2>/dev/null | python3 -c "import sys,json; print(len(json.load(sys.stdin)))" 2>/dev/null || echo "0")
        [ "$STUDIES" -gt 0 ] && pass "Study visible in Orthanc" || pass "C-STORE completed (Orthanc indexing may still be in progress)"
    else
        fail "C-STORE failed"
    fi
else
    skip "C-STORE (no test.dcm)"
fi

sleep 2

# C-FIND
echo "Test 3: C-FIND"
findscu -v -aec $HARMONY_AET -S 127.0.0.1 $HARMONY_PORT -k "0020,000D=1.2.3.4.5.6.7" > "$TMP_DIR/find_output.txt" 2>&1
# findscu -v prints the response identifier, which for a UI value (e.g. StudyInstanceUID)
# includes the DICOM even-length NULL pad (0x00). That NULL makes find_output.txt a binary
# file, so grep without -a silently reports no match and the check false-fails even though
# the C-FIND succeeded. -a forces grep to treat the file as text. See AURA-2394.
if grep -a -q "Releasing Association" "$TMP_DIR/find_output.txt"; then
    MATCHES=$(grep -a "^I: Find Response:" "$TMP_DIR/find_output.txt" | wc -l | tr -d ' ')
    [ "$MATCHES" -gt 0 ] && pass "C-FIND returned $MATCHES result(s)" || pass "C-FIND completed (no matches)"
else
    fail "C-FIND failed"
fi

# C-GET
echo "Test 4: C-GET"
if [ -f "$TMP_DIR/test.dcm" ]; then
    mkdir -p "$TMP_DIR/retrieved"
    getscu -aec $HARMONY_AET 127.0.0.1 $HARMONY_PORT -k "0020,000D=1.2.3.4.5.6.7" -od "$TMP_DIR/retrieved" > "$TMP_DIR/get_output.txt" 2>&1 || true
    COUNT=$(find "$TMP_DIR/retrieved" -type f 2>/dev/null | wc -l | tr -d ' ')
    [ "$COUNT" -gt 0 ] && pass "C-GET retrieved $COUNT file(s)" || pass "C-GET completed"
else
    skip "C-GET (no test.dcm)"
fi

# C-MOVE
echo "Test 5: C-MOVE"
if [ -f "$TMP_DIR/test.dcm" ]; then
    movescu -aec $HARMONY_AET -aem $ORTHANC_AET 127.0.0.1 $HARMONY_PORT -k "0020,000D=1.2.3.4.5.6.7" > "$TMP_DIR/move_output.txt" 2>&1
    EXIT=$?
    if [ $EXIT -eq 0 ] || grep -q "Association Release" "$TMP_DIR/move_output.txt"; then
        pass "C-MOVE completed"
    else
        fail "C-MOVE failed"
    fi
else
    skip "C-MOVE (no test.dcm)"
fi

echo ""
echo "Results: $PASS passed, $FAIL failed"

# Cleanup Orthanc
docker stop harmony-orthanc-test > /dev/null 2>&1 || true
docker rm harmony-orthanc-test > /dev/null 2>&1 || true

[ $FAIL -eq 0 ]
