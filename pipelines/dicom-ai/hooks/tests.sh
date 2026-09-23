#!/usr/bin/env bash
# DICOM to AI Gateway tests. C-STORE one sample CT instance into Harmony's
# DIMSE listener. The pipeline flattens the dataset, reshapes it with the JOLT
# spec and POSTs the result to htest's webhook mock (the stand-in AI service).
# Assert that the mock received exactly one clean AI request built from the
# instance's tags, and none of the raw DIMSE request wrapper.
#
# The webhook mock records bodies only, not request paths, so the backend's
# path_prefix is not asserted here.
set -uo pipefail

source "$HTEST_LIB"

HARMONY_DIMSE_PORT=13500
HARMONY_AET="AI_GATEWAY"
MOCK_PORT=13510
RECEIVED_URL="http://127.0.0.1:${MOCK_PORT}/_htest/received"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."

require_tools storescu curl python3

SAMPLE="$PIPELINE_DIR/../../samples/dicom/study_1/series_1/CT.1.1.dcm"
[ -f "$SAMPLE" ] || fail "Sample DICOM file missing: $SAMPLE"

echo "Test 1: C-STORE CT.1.1.dcm to Harmony"
if storescu -aec "$HARMONY_AET" -aet TEST_SCU 127.0.0.1 "$HARMONY_DIMSE_PORT" "$SAMPLE" \
        > "$TMP_DIR/store.log" 2>&1; then
    pass "C-STORE succeeded"
else
    fail "C-STORE to Harmony failed (see tmp/store.log). Cannot proceed."
fi

# The backend POST normally completes before the C-STORE response. Poll
# briefly in case it does not, then wait one more second so a duplicate
# delivery would show up in the count.
echo "Test 2: AI service mock received the transformed request"
DEADLINE=$((SECONDS + 10))
COUNT=0
while [ "$SECONDS" -lt "$DEADLINE" ]; do
    if curl -sSf "$RECEIVED_URL" -o "$TMP_DIR/received.json" 2>"$TMP_DIR/received_curl.err"; then
        COUNT=$(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1]))))' \
            "$TMP_DIR/received.json" 2>/dev/null || echo 0)
        [ "$COUNT" -gt 0 ] && break
    fi
    sleep 0.2
done
[ "$COUNT" -gt 0 ] || fail "Mock received no payload within 10s (see tmp/harmony_dicom_ai.log)."
sleep 1
curl -sSf "$RECEIVED_URL" -o "$TMP_DIR/received.json" 2>"$TMP_DIR/received_curl.err" \
    || fail "GET $RECEIVED_URL failed (see tmp/received_curl.err)."

echo "Received payloads:"
cat "$TMP_DIR/received.json"
echo

EXPECTED_STUDY_UID=$(study_uid)
python3 - "$TMP_DIR/received.json" "$EXPECTED_STUDY_UID" <<'PYEOF'
import json
import sys

path, expected_study_uid = sys.argv[1], sys.argv[2]
with open(path) as fh:
    payloads = json.load(fh)

errors = []

def check(label, actual, expected):
    if actual != expected:
        errors.append(f"{label}: expected {expected!r}, got {actual!r}")

if not isinstance(payloads, list):
    print(f"FAIL: /_htest/received did not return a list: {payloads!r}", file=sys.stderr)
    sys.exit(1)
if len(payloads) != 1:
    print(f"FAIL: expected exactly 1 payload, got {len(payloads)}", file=sys.stderr)
    sys.exit(1)

body = payloads[0]
if not isinstance(body, dict):
    print(f"FAIL: payload is not a JSON object (non-JSON bodies record as null): {body!r}", file=sys.stderr)
    sys.exit(1)

for key in ("command", "dataset", "file", "data", "context"):
    if key in body:
        errors.append(f"raw request key {key!r} is present in the body")

check("patient.id", body.get("patient", {}).get("id"), "PID156695")
check("patient.name", body.get("patient", {}).get("name"), "Brown^Jane")
check("study.instanceUid", body.get("study", {}).get("instanceUid"), expected_study_uid)
check("study.accessionNumber", body.get("study", {}).get("accessionNumber"), "ACC6736409")
check("imaging.modality", body.get("imaging", {}).get("modality"), "CT")
check("processing.requestType", body.get("processing", {}).get("requestType"), "DICOM_ANALYSIS")

if errors:
    for err in errors:
        print(f"FAIL: {err}", file=sys.stderr)
    sys.exit(1)
PYEOF
[ $? -eq 0 ] || fail "Recorded AI request does not match the expected shape (see tmp/received.json)."
pass "Mock received one AI request with patient, study and imaging fields mapped"
