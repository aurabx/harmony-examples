#!/usr/bin/env bash
# Check the tools, check that NightOwl answers, and store the sample study in
# NightOwl if it is not there yet. The study stays in NightOwl afterwards.
set -euo pipefail

source "$(dirname "$0")/common.sh"

for tool in echoscu findscu storescu getscu dcmdump python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "Required tool not found: $tool"; exit 1; }
done
python3 -c 'import pydicom' 2>/dev/null || { echo "python3 module pydicom not found (pip install pydicom)"; exit 1; }

[[ -d "$STUDY_DIR" ]] || { echo "Study directory not found: $STUDY_DIR"; exit 1; }
first_file=$(first_study_file)
[[ -n "$first_file" ]] || { echo "No .dcm files found in $STUDY_DIR"; exit 1; }
STUDY_UID=$(study_uid "$first_file")
[[ -n "$STUDY_UID" ]] || { echo "Could not read StudyInstanceUID from $first_file"; exit 1; }
echo "StudyInstanceUID: $STUDY_UID"

if ! echoscu -aec "$NIGHTOWL_AET" -aet "$CALLING_AET" "$NIGHTOWL_HOST" "$NIGHTOWL_PORT" >/dev/null 2>&1; then
    echo "NightOwl did not answer C-ECHO at $NIGHTOWL_AET@$NIGHTOWL_HOST:$NIGHTOWL_PORT. Start NightOwl first."
    exit 1
fi
echo "NightOwl answers C-ECHO"

found=$(findscu -v -S -aec "$NIGHTOWL_AET" -aet "$CALLING_AET" "$NIGHTOWL_HOST" "$NIGHTOWL_PORT" \
    -k QueryRetrieveLevel=STUDY -k "StudyInstanceUID=$STUDY_UID" 2>&1 | grep -c 'Find Response.*Pending' || true)

if [[ "${found:-0}" -eq 0 ]]; then
    echo "Storing the sample study in NightOwl"
    storescu +sd +r -aec "$NIGHTOWL_AET" -aet "$CALLING_AET" "$NIGHTOWL_HOST" "$NIGHTOWL_PORT" "$STUDY_DIR" \
        >"$TMP_DIR/cstore.log" 2>&1 || { echo "C-STORE to NightOwl failed (see tmp/cstore.log)"; exit 1; }
else
    echo "Sample study already in NightOwl"
fi
