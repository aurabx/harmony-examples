# Shared settings for the streaming-dicom hooks. Sourced by setup.sh and tests.sh.

# NightOwl runs on the host, outside htest. These must match config-b/pipelines/receiver.toml.
NIGHTOWL_HOST=127.0.0.1
NIGHTOWL_PORT=11112
NIGHTOWL_AET=NIGHTOWL2

# These must match config-a/pipelines/sender.toml.
HARMONY_A_HOST=127.0.0.1
HARMONY_A_PORT=11114
HARMONY_A_AET=HARMONY_A

CALLING_AET=TEST_SCU
STUDY_DIR="${STUDY_DIR:-$PIPELINE_DIR/../../samples/dicom/study_1}"

# study_uid FILE: print the StudyInstanceUID of a DICOM file.
study_uid() {
    dcmdump -M +P StudyInstanceUID "$1" | sed -E 's/.*\[([^]]*)\].*/\1/'
}

# first_study_file: print the first .dcm file in STUDY_DIR.
first_study_file() {
    find "$STUDY_DIR" -type f -iname '*.dcm' | sort | head -1
}
