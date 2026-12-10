#!/usr/bin/env bash
# End-to-end tests for the streaming-dicom bridge.
#
# 1. Seed Orthanc directly with the sample study over storescu. Setup runs
#    before Orthanc starts, so seeding lives here.
# 2. Baseline: C-GET the study directly from Orthanc, verify byte-level.
# 3. C-FIND through Harmony A (informational — DIMSE status is reported).
# 4. C-GET the study through Harmony A and verify byte-level.
# 5. POST /find, /get and /store to Harmony B without the bridge credential,
#    and with a wrong password. Assert each gets 401 and nothing reaches
#    Orthanc.
# 6. POST a file path to Harmony B's /store and assert it is rejected and
#    nothing reaches Orthanc. Then POST the same file's bytes and assert it
#    is stored.
# 7. C-STORE the study through Harmony A, assert Orthanc's instance count
#    grew by the expected amount, then fetch the stored files from Orthanc
#    and verify them byte-level against the source.
# 8. Stop Orthanc, C-STORE one instance through Harmony A and assert the
#    sender is told the store failed. This step is last because Orthanc stays
#    stopped.
#
# All output files land under $TMP_DIR (tmp/): retrieved-direct/,
# retrieved-harmony/, stored-harmony/, seed.log, and *.log.
set -uo pipefail

source "$HTEST_LIB"
source "$(dirname "$0")/common.sh"
[[ -n "${TMP_DIR:-}" ]] || fail "TMP_DIR is not set. Run this hook through htest."

FAILED=0
report_fail() { printf 'FAIL: %s\n' "$*" >&2; FAILED=1; }

STUDY_UID=$(study_uid_from_file "$(first_study_file)")
EXPECTED_INSTANCES=$(count_study_files)
# Empty for an uncompressed study. Left unquoted where it is used so that an
# empty value adds no argument.
# storescu_proposal runs in a subshell, so its fail does not stop this script.
STORESCU_PROPOSAL=$(storescu_proposal) || exit 1
echo "StudyInstanceUID: $STUDY_UID"
echo "Sample instance count: $EXPECTED_INSTANCES"

# ---------------------------------------------------------------------------
# 0. Preflight: Orthanc must answer C-ECHO and REST
# ---------------------------------------------------------------------------
if ! echoscu -aec "$ORTHANC_AET" -aet "$CALLING_AET" \
        "$ORTHANC_HOST" "$ORTHANC_DIMSE_PORT" \
        >"$TMP_DIR/echoscu-orthanc.log" 2>&1; then
    fail "Orthanc did not answer C-ECHO at $ORTHANC_AET@$ORTHANC_HOST:$ORTHANC_DIMSE_PORT (see tmp/echoscu-orthanc.log)"
fi

# ---------------------------------------------------------------------------
# 1. Seed Orthanc with the sample study via direct C-STORE (Harmony not in
#    the loop). setup.sh runs before Orthanc is up, so seeding happens here.
# ---------------------------------------------------------------------------
echo "== Seed Orthanc with the sample study"
if ! storescu $STORESCU_PROPOSAL +sd +r -aec "$ORTHANC_AET" -aet "$CALLING_AET" \
        "$ORTHANC_HOST" "$ORTHANC_DIMSE_PORT" "$STUDY_DIR" \
        >"$TMP_DIR/seed.log" 2>&1; then
    fail "Direct C-STORE to Orthanc failed (see tmp/seed.log). Cannot proceed."
fi
sleep 1
initial_count=$(orthanc_count "$ORTHANC_HTTP_BASE")
if [[ "$initial_count" -ne "$EXPECTED_INSTANCES" ]]; then
    fail "Orthanc holds $initial_count instances after seed, expected $EXPECTED_INSTANCES. Cannot proceed."
fi
pass "Orthanc seeded with $initial_count instances"

# ---------------------------------------------------------------------------
# retrieve NAME HOST PORT AET: C-GET the study into tmp/retrieved-NAME.
# getscu can exit 0 even when the C-GET fails, so the DIMSE status line is
# also inspected.
# ---------------------------------------------------------------------------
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
    python3 "$HTEST_HOOKS_DIR/verify_retrieval.py" "$STUDY_DIR" "$1"
}

# ---------------------------------------------------------------------------
# 2. Baseline C-GET direct from Orthanc
# ---------------------------------------------------------------------------
echo "== Baseline: retrieve directly from Orthanc"
if retrieve direct "$ORTHANC_HOST" "$ORTHANC_DIMSE_PORT" "$ORTHANC_AET" \
        && verify "$TMP_DIR/retrieved-direct"; then
    pass "Orthanc returns the study unchanged"
else
    fail "Orthanc does not return the study correctly; downstream Harmony result would not be meaningful"
fi

# ---------------------------------------------------------------------------
# 3. C-FIND through Harmony A (informational)
# ---------------------------------------------------------------------------
# grep -a keeps GNU/BSD grep from bailing on the NULL padding dcmtk emits in
# some fields (AURA-2394).
echo "== C-FIND through Harmony A (informational)"
if findscu -v -S -aec "$HARMONY_A_AET" -aet "$CALLING_AET" \
        "$HARMONY_A_HOST" "$HARMONY_A_PORT" \
        -k QueryRetrieveLevel=STUDY -k "StudyInstanceUID=$STUDY_UID" \
        >"$TMP_DIR/cfind-harmony.log" 2>&1; then
    matches=$(grep -a -c 'Find Response.*Pending' "$TMP_DIR/cfind-harmony.log" || true)
    echo "C-FIND completed with $matches match(es)"
else
    echo "C-FIND exited non-zero (see tmp/cfind-harmony.log). Not part of the pass criteria."
fi

# ---------------------------------------------------------------------------
# 4. C-GET through Harmony A
# ---------------------------------------------------------------------------
echo "== Retrieve through Harmony A (C-GET)"
if retrieve harmony "$HARMONY_A_HOST" "$HARMONY_A_PORT" "$HARMONY_A_AET" \
        && verify "$TMP_DIR/retrieved-harmony"; then
    pass "Harmony A returns every instance with matching UIDs and pixel data"
else
    report_fail "Instances retrieved through Harmony A do not match the source study"
fi

# ---------------------------------------------------------------------------
# Empty Orthanc before the store checks
# ---------------------------------------------------------------------------
# A second store of an instance Orthanc already holds leaves the count
# unchanged, so a count can only show a store when Orthanc starts empty.
# empty_orthanc deletes every instance and sets pre_store to the count left.
empty_orthanc() {
    if ! curl -sf -X DELETE "$ORTHANC_HTTP_BASE/instances" -H 'accept: */*' >/dev/null; then
        # /instances DELETE is not universally supported; fall back to iterating.
        local ids id
        ids=$(curl -sf "$ORTHANC_HTTP_BASE/instances" | jq -r '.[]' 2>/dev/null || true)
        for id in $ids; do
            curl -sf -X DELETE "$ORTHANC_HTTP_BASE/instances/$id" >/dev/null || true
        done
    fi
    sleep 1
    pre_store=$(orthanc_count "$ORTHANC_HTTP_BASE")
    if [[ "$pre_store" -ne 0 ]]; then
        echo "WARNING: Orthanc still holds $pre_store instances after purge; using relative check."
    fi
}

echo "== Empty Orthanc"
empty_orthanc

# ---------------------------------------------------------------------------
# 5. Harmony B refuses a request without the bridge credential (AURA-2756)
# ---------------------------------------------------------------------------
# Each request is one Harmony B would act on if it carried the credential.
# A wrong password must be refused the same way as no credential.
echo "== POST to Harmony B without the bridge credential"
unauth_file=$(first_study_file)
for unauth_case in "find:" "get:" "store:" "store:harmony-a:wrong-password"; do
    unauth_path=${unauth_case%%:*}
    unauth_cred=${unauth_case#*:}
    unauth_args=()
    unauth_label="no credential"
    if [[ -n "$unauth_cred" ]]; then
        unauth_args=(-u "$unauth_cred")
        unauth_label="a wrong password"
    fi
    unauth_status=$(curl -s -o "$TMP_DIR/unauth-$unauth_path.log" -w '%{http_code}' \
        ${unauth_args[@]+"${unauth_args[@]}"} \
        -X POST "$HARMONY_B_HTTP_BASE/$unauth_path" \
        -H 'content-type: application/dicom' -H "x-dimse-op: $unauth_path" \
        --data-binary "@$unauth_file")
    if [[ "$unauth_status" == "401" ]]; then
        pass "Harmony B answers 401 to /$unauth_path with $unauth_label"
    else
        report_fail "Harmony B answered $unauth_status to /$unauth_path with $unauth_label, expected 401 (see tmp/unauth-$unauth_path.log)"
    fi
done
sleep 1
after_unauth=$(orthanc_count "$ORTHANC_HTTP_BASE")
if [[ "$after_unauth" -ne "$pre_store" ]]; then
    report_fail "Orthanc holds $after_unauth instances after requests without the bridge credential, expected $pre_store"
else
    pass "No instance reaches Orthanc without the bridge credential"
fi

# ---------------------------------------------------------------------------
# 6. Harmony B must not read a file that a request names (AURA-2408)
# ---------------------------------------------------------------------------
# The path is a valid instance that Harmony B can read. If Harmony B opened
# it, the request would succeed and the instance would appear in Orthanc.
echo "== POST a file path to Harmony B /store"
named_file=$(cd "$(dirname "$(first_study_file)")" && pwd)/$(basename "$(first_study_file)")
path_status=$(curl -s -o "$TMP_DIR/store-path.log" -w '%{http_code}' \
    -u "$HARMONY_B_CREDENTIAL" \
    -X POST "$HARMONY_B_HTTP_BASE/store" \
    -H 'content-type: application/json' -H 'x-dimse-op: store' \
    --data "$(jq -n --arg file "$named_file" '{file: $file}')")
sleep 1
after_path=$(orthanc_count "$ORTHANC_HTTP_BASE")
# Only a 4xx or 5xx answer shows that Harmony B saw the request and refused
# it. curl prints 000 when it could not connect.
if [[ ! "$path_status" =~ ^[45][0-9][0-9]$ ]]; then
    report_fail "Harmony B answered $path_status to a store request that names a file path, expected a 4xx or 5xx (see tmp/store-path.log)"
elif [[ "$after_path" -ne "$pre_store" ]]; then
    report_fail "Orthanc holds $after_path instances after a store request that names a file path, expected $pre_store"
else
    pass "Harmony B rejects a store request that names a file path (HTTP $path_status)"
fi

# Control: the same file sent as the request body is stored. This shows the
# request above was refused for naming a path and not because /store is down.
echo "== POST the file's bytes to Harmony B /store"
bytes_status=$(curl -s -o "$TMP_DIR/store-bytes.log" -w '%{http_code}' \
    -u "$HARMONY_B_CREDENTIAL" \
    -X POST "$HARMONY_B_HTTP_BASE/store" \
    -H 'content-type: application/dicom' -H 'x-dimse-op: store' \
    --data-binary "@$named_file")
sleep 1
after_bytes=$(orthanc_count "$ORTHANC_HTTP_BASE")
if [[ "$bytes_status" != 2* ]] || ! grep -q '"success":true' "$TMP_DIR/store-bytes.log"; then
    report_fail "Harmony B did not store a DICOM file sent as the request body (HTTP $bytes_status, see tmp/store-bytes.log)"
elif [[ "$after_bytes" -ne $(( pre_store + 1 )) ]]; then
    report_fail "Orthanc holds $after_bytes instances after one direct store, expected $(( pre_store + 1 ))"
else
    pass "Harmony B stores a DICOM file sent as the request body"
fi

# ---------------------------------------------------------------------------
# 7. C-STORE through Harmony A
# ---------------------------------------------------------------------------
# The control above left one instance of the study in Orthanc. Remove it so
# the count below covers every instance sent through Harmony A.
echo "== C-STORE through Harmony A"
empty_orthanc
if storescu -v $STORESCU_PROPOSAL +sd +r -aec "$HARMONY_A_AET" -aet "$CALLING_AET" \
        "$HARMONY_A_HOST" "$HARMONY_A_PORT" "$STUDY_DIR" \
        >"$TMP_DIR/cstore-harmony.log" 2>&1; then
    sleep 1
    actual_count=$(orthanc_count "$ORTHANC_HTTP_BASE")
    expected_total=$(( pre_store + EXPECTED_INSTANCES ))
    # A count alone cannot show a truncated instance: a store that loses
    # part of the pixel data still adds one instance (AURA-2496).
    if [[ "$actual_count" -ne "$expected_total" ]]; then
        report_fail "Orthanc reports $actual_count instances after C-STORE, expected $expected_total (see tmp/cstore-harmony.log)"
    elif ! fetch_orthanc_instances "$TMP_DIR/stored-harmony"; then
        report_fail "Could not fetch the stored instances from Orthanc over REST"
    elif verify "$TMP_DIR/stored-harmony"; then
        pass "Orthanc holds $actual_count instances after C-STORE through Harmony A, equal to the source"
    else
        report_fail "Instances stored through Harmony A differ from the source study"
    fi
else
    report_fail "storescu through Harmony A exited non-zero (see tmp/cstore-harmony.log)"
fi

# ---------------------------------------------------------------------------
# 8. A store the PACS cannot take must fail at the sender (AURA-2467)
# ---------------------------------------------------------------------------
# A modality deletes its copy of an image once the store is acknowledged, so
# Harmony A must not answer Success when Harmony B could not store it.
#
# The status in the storescu log is checked and not its exit code, so the
# result does not depend on how a DCMTK version turns a failed store into an
# exit code. Each answer is one line:
#   I: Received Store Response (<status>)
echo "== Stop Orthanc, then C-STORE one instance through Harmony A"
store_log="$TMP_DIR/cstore-pacs-down.log"
if ! docker stop "$ORTHANC_CONTAINER" >"$TMP_DIR/orthanc-stop.log" 2>&1; then
    report_fail "Could not stop the Orthanc container $ORTHANC_CONTAINER (see tmp/orthanc-stop.log)"
elif echoscu -aec "$ORTHANC_AET" -aet "$CALLING_AET" \
        "$ORTHANC_HOST" "$ORTHANC_DIMSE_PORT" >"$TMP_DIR/echoscu-orthanc-down.log" 2>&1; then
    report_fail "Orthanc still answers C-ECHO after docker stop, so a failed store cannot be tested"
else
    storescu -v $STORESCU_PROPOSAL -aec "$HARMONY_A_AET" -aet "$CALLING_AET" \
        "$HARMONY_A_HOST" "$HARMONY_A_PORT" "$(first_study_file)" \
        >"$store_log" 2>&1
    echo "storescu exit code: $?"
    grep -a 'Received Store Response' "$store_log" || true
    if ! grep -a -q 'Received Store Response' "$store_log"; then
        report_fail "Harmony A did not answer the C-STORE while Orthanc was down (see tmp/cstore-pacs-down.log)"
    elif grep -a -q 'Received Store Response (Success)' "$store_log"; then
        report_fail "Harmony A answered Success to a C-STORE that Orthanc never received (see tmp/cstore-pacs-down.log)"
    else
        pass "Harmony A reports a failed store when Orthanc is down"
    fi
fi

exit "$FAILED"
