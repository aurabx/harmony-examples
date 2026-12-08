#!/usr/bin/env bash
# C-STORE to filesystem test. Harmony is up before this hook runs.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_DICOM_PORT=11312
HARMONY_AET="HARMONY_SCP"

require_tools storescu

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -f "$TMP_DIR/test.dcm" ] || fail "test.dcm not found at $TMP_DIR/test.dcm (setup.sh should have created it)"

# The storage backend files the instance by its UIDs, which setup.sh fixes in
# test.dcm. A copy from an earlier run is removed first: Harmony refuses to
# write different bytes over an archived instance, and the check below must
# see this run's write.
ARCHIVED="$PIPELINE_DIR/data/archive/1.2.3.4.5.6.7/1.2.3.4.5.6.8/1.2.3.4.5.6.7.8.9.dcm"
rm -f "$ARCHIVED"

# C-STORE to Harmony
if ! storescu -aec "$HARMONY_AET" 127.0.0.1 "$HARMONY_DICOM_PORT" "$TMP_DIR/test.dcm" \
        > "$TMP_DIR/store_output.txt" 2>&1; then
    fail "C-STORE command failed (see tmp/store_output.txt)"
fi
pass "C-STORE command succeeded"

# Harmony writes to data/dimse/ relative to the pipeline directory (config: path = "data").
sleep 1
COUNT=$(find "$PIPELINE_DIR/data/dimse" -name "*.dcm" -type f 2>/dev/null | wc -l | tr -d ' ')
if [ "$COUNT" -eq 0 ]; then
    fail "No DICOM files found in $PIPELINE_DIR/data/dimse after C-STORE"
fi
pass "DICOM file stored on filesystem ($COUNT file(s))"

[ -f "$ARCHIVED" ] || fail "Storage backend did not archive the instance at $ARCHIVED"
# Compare data elements, not bytes. The file meta header and transfer syntax
# can differ: storescu negotiates the transfer syntax, and Harmony writes its
# own meta header.
python3 - "$TMP_DIR/test.dcm" "$ARCHIVED" <<'PY' \
    || fail "Archived instance at $ARCHIVED differs from the test.dcm that was sent"
import sys
import pydicom

sent = pydicom.dcmread(sys.argv[1])
archived = pydicom.dcmread(sys.argv[2])
sys.exit(0 if [(e.tag, e.value) for e in sent] == [(e.tag, e.value) for e in archived] else 1)
PY
pass "Storage backend archived the instance at data/archive/<Study>/<Series>/<SOP>.dcm"
