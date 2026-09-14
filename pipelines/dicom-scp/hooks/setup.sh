#!/bin/bash
# Start Orthanc (DICOM backend) and create a test DICOM file
set -e

ORTHANC_DICOM_PORT=4242
ORTHANC_HTTP_PORT=8042
ORTHANC_AET="ORTHANC"
HARMONY_DIMSE_PORT=11112

# Refuse to run when the DIMSE port is already held by another process.
# Otherwise the SCU tools in tests.sh silently connect to that listener
# instead of Harmony, and results reflect the wrong SCP. See AURA-2394.
HOLDER=$(lsof -nP -iTCP:${HARMONY_DIMSE_PORT} -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}')
if [ -n "$HOLDER" ]; then
    echo "Port ${HARMONY_DIMSE_PORT} is already in use by ${HOLDER}." >&2
    echo "Harmony cannot bind it; SCU calls in tests.sh would hit that process instead." >&2
    echo "Stop or reconfigure the holder, then re-run." >&2
    exit 1
fi

# Remove stale container
docker rm -f harmony-orthanc-test 2>/dev/null || true

# Start Orthanc
docker run -d \
  --name harmony-orthanc-test \
  -p $ORTHANC_DICOM_PORT:4242 \
  -p $ORTHANC_HTTP_PORT:8042 \
  -e ORTHANC__DICOM_AET="$ORTHANC_AET" \
  -e ORTHANC__OVERWRITE_INSTANCES=true \
  -e ORTHANC__AUTHENTICATION_ENABLED=false \
  -e "ORTHANC__DICOM_MODALITIES={\"HARMONY\":[\"HARMONY_SCU\",\"host.docker.internal\",11112]}" \
  orthancteam/orthanc:latest > "$TMP_DIR/orthanc.log" 2>&1

# Wait for Orthanc
for i in {1..30}; do
    if curl -s http://127.0.0.1:$ORTHANC_HTTP_PORT/system > /dev/null 2>&1; then
        echo "Orthanc ready"
        break
    fi
    [ $i -eq 30 ] && { echo "Orthanc did not start"; exit 1; }
    sleep 1
done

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
    ds.PatientID = "DEMO123"
    ds.PatientName = "DEMO^PATIENT"
    ds.StudyDate = "20250124"
    ds.StudyTime = "120000"
    tmp = os.environ.get("TMP_DIR", "./tmp")
    ds.save_as(f"{tmp}/test.dcm", write_like_original=False)
    print("Created test.dcm")
except ImportError:
    print("pydicom not available, skipping DICOM file creation", file=sys.stderr)
PYEOF

# Pre-load test data to Orthanc if file was created
if [ -f "$TMP_DIR/test.dcm" ]; then
    storescu -aec $ORTHANC_AET 127.0.0.1 $ORTHANC_DICOM_PORT "$TMP_DIR/test.dcm" > /dev/null 2>&1 || true
fi
