#!/usr/bin/env bash
# DICOMweb protocol tests — STOW-RS and QIDO-RS through the Harmony DICOMweb
# bridge. STOW is bridged to C-STORE; QIDO is bridged to C-FIND. Orthanc is
# started as a [[service]] in test.toml, so it is up before this hook runs.
# htest owns its lifecycle; this script does not manage docker.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11587
ORTHANC_HTTP_PORT=11580

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

# Orthanc's docker readiness probe already gated htest; probing again through
# the shared helper leaves a clear trail if Orthanc restarts mid-run.
wait_for_http "http://127.0.0.1:${ORTHANC_HTTP_PORT}/system" 30

SAMPLE_DCM="$PIPELINE_DIR/../../samples/dicom/study_1/series_1"
DCM_FILE=$(find "$SAMPLE_DCM" -name '*.dcm' -type f 2>/dev/null | head -1)
[ -n "$DCM_FILE" ] || fail "No sample DICOM instance found under $SAMPLE_DCM"

# Read StudyInstanceUID from the fixture so QIDO can assert on the exact value
# that STOW just pushed through the bridge.
STUDY_UID=$(python3 - "$DCM_FILE" << 'PYEOF'
import sys, pydicom
ds = pydicom.dcmread(sys.argv[1], stop_before_pixels=True)
print(ds.StudyInstanceUID)
PYEOF
)
[ -n "$STUDY_UID" ] || fail "Could not read StudyInstanceUID from $DCM_FILE"
echo "Study UID: $STUDY_UID"

# STOW-RS demands a multipart/related body with type="application/dicom". curl
# cannot compose that shape directly (it only knows multipart/form-data), so a
# small python helper writes the body and boundary to disk. tests.sh then
# streams the body to Harmony via curl.
BOUNDARY="harmonyDicomWebBoundary$$"
BODY_FILE="$TMP_DIR/stow_body.bin"

python3 - "$DCM_FILE" "$BODY_FILE" "$BOUNDARY" << 'PYEOF'
import sys
dcm_path, body_path, boundary = sys.argv[1], sys.argv[2], sys.argv[3]
with open(dcm_path, "rb") as f:
    dcm = f.read()
crlf = b"\r\n"
part = (
    ("--" + boundary + "\r\n").encode()
    + b"Content-Type: application/dicom\r\n"
    + b"Content-Length: " + str(len(dcm)).encode() + b"\r\n"
    + b"\r\n"
    + dcm
    + b"\r\n"
)
tail = ("--" + boundary + "--\r\n").encode()
with open(body_path, "wb") as f:
    f.write(part)
    f.write(tail)
PYEOF

# Test 1: STOW-RS POST — expect HTTP 200 from the bridged endpoint.
echo "Test 1: STOW-RS POST /dicomweb/studies"
STOW_STATUS=$(curl -sS -o "$TMP_DIR/stow_response.body" -w "%{http_code}" \
    -X POST \
    -H "Content-Type: multipart/related; type=\"application/dicom\"; boundary=${BOUNDARY}" \
    -H "Accept: application/dicom+xml" \
    --data-binary "@${BODY_FILE}" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/dicomweb/studies" 2>"$TMP_DIR/stow_curl.err")
if [ "$STOW_STATUS" = "200" ]; then
    pass "STOW-RS POST returned 200"
else
    report_fail "STOW-RS POST returned HTTP $STOW_STATUS (see tmp/stow_response.body, tmp/stow_curl.err)"
fi

# Give Orthanc a moment to index the study before QIDO. DIMSE C-STORE returns
# once Orthanc acknowledges, but index visibility for C-FIND can lag briefly.
sleep 2

# Test 2: QIDO-RS GET by StudyInstanceUID — expect HTTP 200 and the study UID
# to appear in the response body.
echo "Test 2: QIDO-RS GET /dicomweb/studies?StudyInstanceUID=..."
QIDO_STATUS=$(curl -sS -o "$TMP_DIR/qido_response.body" -w "%{http_code}" \
    -H "Accept: application/dicom+json" \
    "http://127.0.0.1:${HARMONY_HTTP_PORT}/dicomweb/studies?StudyInstanceUID=${STUDY_UID}" \
    2>"$TMP_DIR/qido_curl.err")
if [ "$QIDO_STATUS" != "200" ]; then
    report_fail "QIDO-RS GET returned HTTP $QIDO_STATUS (see tmp/qido_response.body, tmp/qido_curl.err)"
elif grep -q -F "$STUDY_UID" "$TMP_DIR/qido_response.body"; then
    pass "QIDO-RS GET returned 200 and body contains $STUDY_UID"
else
    report_fail "QIDO-RS GET returned 200 but body did not contain $STUDY_UID (see tmp/qido_response.body)"
fi

exit "$FAILED"
