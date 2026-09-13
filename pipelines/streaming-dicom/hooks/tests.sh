#!/usr/bin/env bash
# Retrieve the sample study directly from NightOwl as a baseline, then through
# Harmony A. Each retrieval must match the source files. If the baseline fails,
# the fault is in NightOwl, not Harmony.
#
# Output files are under tmp/: retrieved-direct/, retrieved-harmony/ and *.log.
set -uo pipefail

source "$(dirname "$0")/common.sh"
[[ -n "${TMP_DIR:-}" ]] || { echo "TMP_DIR is not set. Run this hook through htest."; exit 1; }

FAILED=0
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; FAILED=1; }

STUDY_UID=$(study_uid "$(first_study_file)")
echo "StudyInstanceUID: $STUDY_UID"

# retrieve NAME HOST PORT AET: C-GET the study into tmp/retrieved-NAME.
# getscu can exit 0 when the C-GET fails, so the DIMSE status line is checked too.
retrieve() {
    local name="$1" host="$2" port="$3" aet="$4"
    local dir="$TMP_DIR/retrieved-$name" log="$TMP_DIR/cget-$name.log"
    rm -rf "$dir"
    mkdir -p "$dir"
    if ! getscu -v -S -aec "$aet" -aet "$CALLING_AET" "$host" "$port" \
        -k QueryRetrieveLevel=STUDY -k "StudyInstanceUID=$STUDY_UID" \
        -od "$dir" >"$log" 2>&1; then
        echo "getscu ($name) exited non-zero (see tmp/cget-$name.log)"
        return 1
    fi
    if grep -q "DIMSE status is: Failed" "$log"; then
        echo "getscu ($name) reported a failed DIMSE status (see tmp/cget-$name.log)"
        return 1
    fi
    return 0
}

verify() {
    python3 "$(dirname "$0")/verify_retrieval.py" "$STUDY_DIR" "$1"
}

echo "== Baseline: retrieve directly from NightOwl"
if retrieve direct "$NIGHTOWL_HOST" "$NIGHTOWL_PORT" "$NIGHTOWL_AET" && verify "$TMP_DIR/retrieved-direct"; then
    pass "NightOwl returns the study unchanged"
else
    fail "NightOwl does not return the study correctly, so the Harmony result would not be meaningful"
    exit 1
fi

echo "== C-FIND through Harmony A (informational)"
if findscu -v -S -aec "$HARMONY_A_AET" -aet "$CALLING_AET" "$HARMONY_A_HOST" "$HARMONY_A_PORT" \
    -k QueryRetrieveLevel=STUDY -k "StudyInstanceUID=$STUDY_UID" >"$TMP_DIR/cfind-harmony.log" 2>&1; then
    echo "C-FIND completed with $(grep -c 'Find Response.*Pending' "$TMP_DIR/cfind-harmony.log") match(es)"
else
    echo "C-FIND exited non-zero (see tmp/cfind-harmony.log). Not part of the pass criteria."
fi

echo "== Retrieve through Harmony A"
if retrieve harmony "$HARMONY_A_HOST" "$HARMONY_A_PORT" "$HARMONY_A_AET" && verify "$TMP_DIR/retrieved-harmony"; then
    pass "Harmony A returns every instance with matching UIDs and pixel data"
else
    fail "Instances retrieved through Harmony A do not match the source study"
fi

exit "$FAILED"
