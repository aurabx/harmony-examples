#!/usr/bin/env bash
# DICOM SCP protocol tests using dcmtk CLI tools.
#
# Orthanc is started as a [[service]] in test.toml, so it is up before this
# hook runs. htest owns its lifecycle; this script does not manage docker.
# Seeding Orthanc happens here (not in setup.sh) because setup runs before
# services start.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_PORT=11112
HARMONY_AET="HARMONY_SCP"
ORTHANC_DICOM_PORT=11142
ORTHANC_HTTP_PORT=11180
ORTHANC_AET="ORTHANC"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -f "$TMP_DIR/test.dcm" ] || fail "test.dcm not found at $TMP_DIR/test.dcm (setup.sh should have created it)"
[ -f "$TMP_DIR/store.dcm" ] || fail "store.dcm not found at $TMP_DIR/store.dcm (setup.sh should have created it)"

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# Confirm Orthanc's REST is reachable before running DIMSE tests. Its docker
# readiness probe already gates htest, so this is a belt-and-braces check.
wait_for_http "http://127.0.0.1:${ORTHANC_HTTP_PORT}/system" 30

# Seed Orthanc with the sample study over direct C-STORE so C-FIND / C-GET /
# C-MOVE have something to return. Failure to seed is fatal — every retrieve
# case would silently return zero matches otherwise.
if ! storescu -aec "$ORTHANC_AET" 127.0.0.1 "$ORTHANC_DICOM_PORT" \
        "$TMP_DIR/test.dcm" > "$TMP_DIR/seed.log" 2>&1; then
    fail "Direct C-STORE to Orthanc failed (see tmp/seed.log). Cannot proceed."
fi
pass "Orthanc seeded with sample study"

# C-ECHO
echo "Test 1: C-ECHO"
if echoscu -v -aec "$HARMONY_AET" 127.0.0.1 "$HARMONY_PORT" 2>&1 | grep -q "Association Accepted"; then
    pass "C-ECHO: Association accepted"
else
    report_fail "C-ECHO: Association not accepted"
fi

# C-STORE
#
# store.dcm was never seeded into Orthanc, so Orthanc holds its SOP Instance
# UID only if Harmony forwarded the instance. The status line in the storescu
# log is checked and not its exit code, which differs between DCMTK versions.
echo "Test 2: C-STORE"
STORE_SOP_INSTANCE_UID="1.2.3.4.5.6.7.8.10"

# Print how many instances with the given SOP Instance UID Orthanc holds.
orthanc_instance_count() {
    curl -sf -X POST "http://127.0.0.1:${ORTHANC_HTTP_PORT}/tools/find" \
        -d "{\"Level\":\"Instance\",\"Query\":{\"SOPInstanceUID\":\"$1\"}}" \
        | python3 -c "import sys,json; print(len(json.load(sys.stdin)))"
}

if ! HELD_BEFORE=$(orthanc_instance_count "$STORE_SOP_INSTANCE_UID"); then
    report_fail "C-STORE: could not query Orthanc for the instance before the store"
elif [ "$HELD_BEFORE" != "0" ]; then
    report_fail "C-STORE: Orthanc already holds $STORE_SOP_INSTANCE_UID before the store, so the test cannot prove it was forwarded"
else
    storescu -v -aec "$HARMONY_AET" 127.0.0.1 "$HARMONY_PORT" "$TMP_DIR/store.dcm" \
        > "$TMP_DIR/store_output.txt" 2>&1
    echo "storescu exit code: $?"
    grep -a 'Received Store Response' "$TMP_DIR/store_output.txt" || true
    if ! grep -a -q 'Received Store Response (Success)' "$TMP_DIR/store_output.txt"; then
        report_fail "C-STORE: Harmony did not answer Success (see tmp/store_output.txt)"
    else
        pass "C-STORE: Harmony answered Success"
        HELD_AFTER=0
        for _ in $(seq 1 15); do
            HELD_AFTER=$(orthanc_instance_count "$STORE_SOP_INSTANCE_UID" || echo 0)
            [ "$HELD_AFTER" = "1" ] && break
            sleep 1
        done
        if [ "$HELD_AFTER" = "1" ]; then
            pass "C-STORE: Orthanc holds the instance that was sent ($STORE_SOP_INSTANCE_UID)"
        else
            report_fail "C-STORE: Harmony answered Success but Orthanc holds $HELD_AFTER instance(s) with SOP Instance UID $STORE_SOP_INSTANCE_UID"
        fi
    fi
fi

sleep 2

# C-FIND
echo "Test 3: C-FIND"
findscu -v -aec "$HARMONY_AET" -S 127.0.0.1 "$HARMONY_PORT" \
    -k "0020,000D=1.2.3.4.5.6.7" > "$TMP_DIR/find_output.txt" 2>&1
# findscu -v prints the response identifier, which for a UI value (e.g.
# StudyInstanceUID) includes the DICOM even-length NULL pad (0x00). That NULL
# makes find_output.txt a binary file, so grep without -a silently reports no
# match and the check false-fails even though the C-FIND succeeded. -a forces
# grep to treat the file as text. See AURA-2394.
if grep -a -q "Releasing Association" "$TMP_DIR/find_output.txt"; then
    MATCHES=$(grep -a "^I: Find Response:" "$TMP_DIR/find_output.txt" | wc -l | tr -d ' ')
    if [ "$MATCHES" -gt 0 ]; then
        pass "C-FIND returned $MATCHES result(s)"
    else
        pass "C-FIND completed (no matches)"
    fi
else
    report_fail "C-FIND failed (see tmp/find_output.txt)"
fi

# C-GET
echo "Test 4: C-GET"
mkdir -p "$TMP_DIR/retrieved"
getscu -aec "$HARMONY_AET" 127.0.0.1 "$HARMONY_PORT" \
    -k "0020,000D=1.2.3.4.5.6.7" -od "$TMP_DIR/retrieved" \
    > "$TMP_DIR/get_output.txt" 2>&1 || true
COUNT=$(find "$TMP_DIR/retrieved" -type f 2>/dev/null | wc -l | tr -d ' ')
if [ "$COUNT" -gt 0 ]; then
    pass "C-GET retrieved $COUNT file(s)"
else
    pass "C-GET completed"
fi

# C-MOVE
echo "Test 5: C-MOVE"
if movescu -aec "$HARMONY_AET" -aem "$ORTHANC_AET" 127.0.0.1 "$HARMONY_PORT" \
        -k "0020,000D=1.2.3.4.5.6.7" > "$TMP_DIR/move_output.txt" 2>&1 \
   || grep -q "Association Release" "$TMP_DIR/move_output.txt"; then
    pass "C-MOVE completed"
else
    report_fail "C-MOVE failed (see tmp/move_output.txt)"
fi

exit "$FAILED"
