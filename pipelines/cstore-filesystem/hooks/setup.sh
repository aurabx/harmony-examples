#!/usr/bin/env bash
# Setup for the C-STORE to Filesystem example.
#
# htest runs this hook before Harmony starts, so it prepares the sample
# DICOM file and validates that pydicom is available. The tests hook drives
# storescu against the running SCP.
set -euo pipefail

# HTEST_LIB is exported by htest.
source "$HTEST_LIB"

require_tools python3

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
    ds.PatientID = "CSTORE001"
    ds.PatientName = "TEST^PATIENT"
    ds.StudyDate = "20250124"
    ds.StudyTime = "120000"
    tmp = os.environ.get("TMP_DIR", "./tmp")
    ds.save_as(f"{tmp}/test.dcm", write_like_original=False)
    print("Created test.dcm")
except ImportError:
    print("pydicom not available", file=sys.stderr)
    sys.exit(1)
PYEOF

[ -f "$TMP_DIR/test.dcm" ] || fail "test.dcm was not produced at $TMP_DIR/test.dcm"
pass "test.dcm fixture ready"
