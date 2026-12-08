#!/usr/bin/env bash
# DICOM to DICOMweb bridge tests.
#
# The embedded dicomweb mock records requests in an in-memory log accessible
# via GET /_htest/log. Harmony is up before this hook runs; the mock is
# started as a service in test.toml.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_DICOM_PORT=12212
MOCK_PORT=12242

require_tools nc curl

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# Harmony must be listening on the DIMSE port. htest already gates on
# readiness, so this is a belt-and-braces check.
if ! nc -z 127.0.0.1 "$HARMONY_DICOM_PORT" 2>/dev/null; then
    fail "DICOM SCP port $HARMONY_DICOM_PORT is not listening"
fi
pass "DICOM SCP port $HARMONY_DICOM_PORT is listening"

# DICOMweb backend must answer /dicom-web/studies. 200 or 204 are both OK for
# an empty backing store.
HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null "http://127.0.0.1:$MOCK_PORT/dicom-web/studies")
if [ "$HTTP_CODE" != "200" ] && [ "$HTTP_CODE" != "204" ]; then
    fail "DICOMweb backend not accessible (HTTP $HTTP_CODE)"
fi
pass "DICOMweb backend accessible (HTTP $HTTP_CODE)"

# C-FIND → DICOMweb GET bridge.
if command -v findscu >/dev/null 2>&1; then
    findscu -v -aec HARMONY_SCP -S 127.0.0.1 "$HARMONY_DICOM_PORT" \
        -k "0020,000D=1.2.3.4.5.6.7" > /dev/null 2>&1 || true
    sleep 1
    LOG=$(curl -s "http://127.0.0.1:$MOCK_PORT/_htest/log")
    if printf '%s' "$LOG" | grep -q "DICOMweb GET"; then
        pass "DICOM C-FIND bridged to DICOMweb GET"
    else
        report_fail "No DICOMweb GET recorded (C-FIND may not have been bridged)"
    fi
else
    printf 'SKIP: C-FIND bridge test (findscu not available)\n'
fi

# C-STORE → DICOMweb STOW-RS bridge.
if command -v storescu >/dev/null 2>&1; then
    # An uncompressed sample. Harmony's SCP does not accept the compressed
    # sample studies' transfer syntaxes, and storescu cannot convert them.
    DICOM_FILE="$PIPELINE_DIR/../../samples/dicom/study_1/series_1/CT.1.3.dcm"
    if [ -f "$DICOM_FILE" ]; then
        storescu -v -aec HARMONY_SCP 127.0.0.1 "$HARMONY_DICOM_PORT" "$DICOM_FILE" \
            > "$TMP_DIR/storescu.log" 2>&1 \
            || report_fail "storescu failed (see $TMP_DIR/storescu.log)"
        sleep 1
        LOG=$(curl -s "http://127.0.0.1:$MOCK_PORT/_htest/log")
        if printf '%s' "$LOG" | grep -q "DICOMweb POST"; then
            pass "DICOM C-STORE bridged to DICOMweb STOW-RS"
        else
            report_fail "No DICOMweb POST recorded"
        fi
    else
        report_fail "C-STORE sample not found: $DICOM_FILE"
    fi
else
    printf 'SKIP: C-STORE bridge test (storescu not available)\n'
fi

exit "$FAILED"
