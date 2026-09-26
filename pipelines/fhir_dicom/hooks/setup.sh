#!/usr/bin/env bash
# Setup for the FHIR + DICOM example.
#
# htest runs this hook BEFORE any service is started (including Orthanc), so
# it only validates tools and refuses to run if the Harmony listener ports
# are already held. htest owns the Orthanc container lifecycle via
# [[service]] in test.toml; tests.sh seeds Orthanc and exercises the FHIR
# ImagingStudy endpoint after both the container and Harmony are up.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11781
HARMONY_MGMT_PORT=11791

require_tools curl python3 storescu

for port in "$HARMONY_HTTP_PORT" "$HARMONY_MGMT_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Harmony cannot bind it. Stop or reconfigure the holder, then re-run."
    fi
done

pass "FHIR + DICOM setup checks passed"
