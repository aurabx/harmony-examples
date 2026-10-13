#!/usr/bin/env bash
# Setup for the DICOM SCP example.
#
# htest runs this hook BEFORE any service is started (including Orthanc), so
# it only validates tools and creates the sample DICOM file. htest owns the
# Orthanc container lifecycle via [[service]] in test.toml; tests.sh seeds
# Orthanc after both the container and Harmony are up.
set -euo pipefail

# HTEST_LIB is exported by htest.
source "$HTEST_LIB"

HARMONY_DIMSE_PORT=11112

require_tools echoscu findscu storescu getscu movescu python3 curl

# Refuse to run when the Harmony DIMSE port is already held by another process.
# Otherwise the SCU tools in tests.sh silently connect to that listener instead
# of Harmony, and results reflect the wrong SCP. See AURA-2394.
#
# lsof exits 1 when nothing matches; under `set -e -o pipefail` that would kill
# the hook. `|| true` at the tail keeps the pipeline's success status while
# preserving the check's meaning (empty HOLDER means the port is free).
HOLDER=$(lsof -nP -iTCP:${HARMONY_DIMSE_PORT} -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
if [ -n "$HOLDER" ]; then
    fail "Port ${HARMONY_DIMSE_PORT} is already in use by ${HOLDER}. Harmony cannot bind it; SCU calls in tests.sh would hit that process instead. Stop or reconfigure the holder, then re-run."
fi

# Create two small OT test objects. test.dcm is seeded into Orthanc for the
# C-FIND / C-GET / C-MOVE cases. store.dcm is for the C-STORE case. pydicom is
# a lightweight prerequisite already documented in the example README.
python3 - << 'PYEOF'
import os, sys
try:
    import pydicom
    from pydicom.dataset import FileDataset, FileMetaDataset
    from pydicom.uid import ImplicitVRLittleEndian
    ds = FileDataset("test.dcm", {}, file_meta=FileMetaDataset(), preamble=b"\0"*128)
    ds.file_meta.TransferSyntaxUID = ImplicitVRLittleEndian
    ds.file_meta.MediaStorageSOPClassUID = "1.2.840.10008.5.1.4.1.1.7"
    ds.file_meta.MediaStorageSOPInstanceUID = "1.2.3.4.5.6.7.8.9"
    ds.file_meta.ImplementationClassUID = "1.2.3.4.5.6.7.8"
    ds.SOPClassUID = "1.2.840.10008.5.1.4.1.1.7"
    ds.SOPInstanceUID = "1.2.3.4.5.6.7.8.9"
    ds.StudyInstanceUID = "1.2.3.4.5.6.7"
    ds.SeriesInstanceUID = "1.2.3.4.5.6.8"
    ds.Modality = "OT"
    ds.PatientID = "DEMO123"
    ds.PatientName = "DEMO^PATIENT"
    ds.StudyDate = "20250124"
    ds.StudyTime = "120000"
    tmp = os.environ.get("TMP_DIR", "./tmp")
    ds.save_as(f"{tmp}/test.dcm", write_like_original=False)
    print("Created test.dcm")

    # A second instance of the same series. tests.sh never seeds it into
    # Orthanc. It sends it through Harmony, so Orthanc can only hold it if
    # Harmony forwarded the C-STORE.
    ds.SOPInstanceUID = "1.2.3.4.5.6.7.8.10"
    ds.file_meta.MediaStorageSOPInstanceUID = ds.SOPInstanceUID
    ds.save_as(f"{tmp}/store.dcm", write_like_original=False)
    print("Created store.dcm")
except ImportError:
    print("pydicom not available, skipping DICOM file creation", file=sys.stderr)
    sys.exit(1)
PYEOF

[ -f "$TMP_DIR/test.dcm" ] || fail "test.dcm was not produced at $TMP_DIR/test.dcm"
[ -f "$TMP_DIR/store.dcm" ] || fail "store.dcm was not produced at $TMP_DIR/store.dcm"
pass "test.dcm and store.dcm fixtures ready"
