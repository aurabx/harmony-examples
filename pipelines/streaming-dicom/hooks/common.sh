# Pipeline-specific constants and helpers for streaming-dicom.
# Sourced by setup.sh and tests.sh after they source "$HTEST_LIB".
#
# HTEST_LIB provides pass, fail, require_tools, study_uid, wait_for_http and
# orthanc_count. Anything below is streaming-dicom-only.

# Orthanc runs as a docker service brought up by htest. Ports and the
# container name must match test.toml.
ORTHANC_CONTAINER=harmony-streaming-dicom-orthanc
ORTHANC_HOST=127.0.0.1
ORTHANC_DIMSE_PORT=18043
ORTHANC_HTTP_PORT=18042
ORTHANC_AET=ORTHANC
ORTHANC_HTTP_BASE="http://${ORTHANC_HOST}:${ORTHANC_HTTP_PORT}"

# These must match config-a/pipelines/*.toml.
HARMONY_A_HOST=127.0.0.1
HARMONY_A_PORT=18011
HARMONY_A_AET=HARMONY_A

# This must match config-b/harmony-config.toml.
HARMONY_B_HTTP_BASE=http://127.0.0.1:18020

# user:password for Harmony B's bridge_auth middleware. This must match
# [authentications.harmony_bridge] in both config-a and config-b.
HARMONY_B_CREDENTIAL="harmony-a:example-bridge-password"

CALLING_AET=TEST_SCU
STUDY_DIR="${STUDY_DIR:-$PIPELINE_DIR/../../samples/dicom/study_1}"

# study_uid_from_file FILE: print the StudyInstanceUID of a specific DICOM file.
# The shared library's study_uid() returns a stable fixture UID without
# reading disk; this one is used when a hook needs the UID that is actually
# on the sample.
study_uid_from_file() {
    dcmdump -M +P StudyInstanceUID "$1" | sed -E 's/.*\[([^]]*)\].*/\1/'
}

# first_study_file: print the first .dcm file in STUDY_DIR (sorted).
first_study_file() {
    find "$STUDY_DIR" -type f -iname '*.dcm' | sort | head -1
}

# count_study_files: number of .dcm files in STUDY_DIR.
count_study_files() {
    find "$STUDY_DIR" -type f -iname '*.dcm' | wc -l | tr -d ' '
}

# fetch_orthanc_instances DIR: write every instance Orthanc holds to DIR, one
# file each, as Orthanc stored it. The REST file route does not transcode,
# unlike a C-GET that proposes other transfer syntaxes.
fetch_orthanc_instances() {
    local dir="$1" ids id
    rm -rf "$dir"
    mkdir -p "$dir"
    ids=$(curl -sf "$ORTHANC_HTTP_BASE/instances" | jq -r '.[]') || return 1
    for id in $ids; do
        curl -sf "$ORTHANC_HTTP_BASE/instances/$id/file" -o "$dir/$id.dcm" || return 1
    done
}

# storescu_proposal: print the storescu option that proposes the transfer
# syntax of the sample study, or nothing for an uncompressed study. storescu
# proposes only uncompressed transfer syntaxes by default and cannot send a
# compressed file over them.
storescu_proposal() {
    local syntax
    syntax=$(dcmdump -M +P TransferSyntaxUID "$(first_study_file)" | sed -E 's/.*=([A-Za-z0-9_]+).*/\1/')
    case "$syntax" in
        JPEGLossless) echo "--propose-lossless" ;;
        JPEG2000LosslessOnly) echo "--propose-j2k-lossless" ;;
        RLELossless) echo "--propose-rle" ;;
        LittleEndianExplicit|LittleEndianImplicit) ;;
        *) fail "No storescu proposal is known for the sample transfer syntax '$syntax'" ;;
    esac
}
