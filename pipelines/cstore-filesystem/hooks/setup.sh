#!/bin/bash
set -e

# Create test DICOM file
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
PYEOF
