#!/bin/bash
set -e

ORTHANC_DICOM_PORT=4242
ORTHANC_HTTP_PORT=8042
ORTHANC_AET="ORTHANC"

# Pre-flight: check ports not already in use
for PORT in $ORTHANC_DICOM_PORT $ORTHANC_HTTP_PORT; do
    if lsof -i ":$PORT" -sTCP:LISTEN > /dev/null 2>&1; then
        echo "Port $PORT is already in use. Stop the conflicting service first."
        exit 1
    fi
done

docker rm -f harmony-dicom-backend-orthanc 2>/dev/null || true

docker run -d \
  --name harmony-dicom-backend-orthanc \
  -p $ORTHANC_DICOM_PORT:4242 \
  -p $ORTHANC_HTTP_PORT:8042 \
  -e ORTHANC__DICOM_AET="$ORTHANC_AET" \
  -e ORTHANC__OVERWRITE_INSTANCES=true \
  -e ORTHANC__AUTHENTICATION_ENABLED=false \
  orthancteam/orthanc:latest > "$TMP_DIR/orthanc.log" 2>&1

for i in {1..30}; do
    if curl -s http://127.0.0.1:$ORTHANC_HTTP_PORT/system > /dev/null 2>&1; then
        echo "Orthanc ready"
        break
    fi
    [ $i -eq 30 ] && { echo "Orthanc did not start"; exit 1; }
    sleep 1
done

# Load sample DICOM files if available
SAMPLE_DIR="$PIPELINE_DIR/../../samples/dicom"
if [ -d "$SAMPLE_DIR" ]; then
    find "$SAMPLE_DIR" -name "*.dcm" -type f | head -5 | while read f; do
        storescu -aec $ORTHANC_AET 127.0.0.1 $ORTHANC_DICOM_PORT "$f" > /dev/null 2>&1 || true
    done
fi
