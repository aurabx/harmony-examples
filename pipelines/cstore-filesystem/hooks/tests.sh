#!/usr/bin/env bash
# C-STORE to filesystem test. Harmony is up before this hook runs.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_DICOM_PORT=11312
HARMONY_AET="HARMONY_SCP"

require_tools storescu

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -f "$TMP_DIR/test.dcm" ] || fail "test.dcm not found at $TMP_DIR/test.dcm (setup.sh should have created it)"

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
