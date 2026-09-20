#!/usr/bin/env bash
# Setup for the DICOM Backend example.
#
# htest runs this hook BEFORE any service is started (including Orthanc), so
# it only validates tools. htest owns the Orthanc container lifecycle via
# [[service]] in test.toml; tests.sh seeds Orthanc after both the container
# and Harmony are up.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11285
HARMONY_MGMT_PORT=11290
HARMONY_SCU_STORE_PORT=11212

require_tools curl python3 storescu

# Refuse to run when any Harmony listener port is already held. The port block
# guard already covers host collisions between examples, but a stray process
# on the host (e.g. an earlier crashed run) would silently steal traffic and
# tests would exercise the wrong process.
for port in "$HARMONY_HTTP_PORT" "$HARMONY_MGMT_PORT" "$HARMONY_SCU_STORE_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Harmony cannot bind it. Stop or reconfigure the holder, then re-run."
    fi
done

pass "Prerequisite tools present and Harmony ports free"
