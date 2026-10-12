#!/usr/bin/env bash
# Validate required tools and confirm the sample study is on disk. htest runs
# this hook BEFORE any service is started, so Orthanc is not yet up here —
# tests.sh handles the runtime checks against it.
set -euo pipefail

# HTEST_LIB is exported by htest.
source "$HTEST_LIB"
source "$(dirname "$0")/common.sh"

require_tools echoscu findscu storescu getscu dcmdump python3 curl jq docker

python3 -c 'import pydicom' 2>/dev/null || fail "python3 module pydicom not found (pip install pydicom)"

[[ -d "$STUDY_DIR" ]] || fail "Study directory not found: $STUDY_DIR"
first_file=$(first_study_file)
[[ -n "$first_file" ]] || fail "No .dcm files found in $STUDY_DIR"
STUDY_UID=$(study_uid_from_file "$first_file")
[[ -n "$STUDY_UID" ]] || fail "Could not read StudyInstanceUID from $first_file"
echo "Sample StudyInstanceUID: $STUDY_UID"
echo "Sample instance count:   $(count_study_files)"
