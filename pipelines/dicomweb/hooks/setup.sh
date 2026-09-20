#!/usr/bin/env bash
# Setup for the DICOMweb example.
#
# htest runs this hook BEFORE any service is started (including Orthanc), so
# it only validates tools. htest owns the Orthanc container lifecycle via
# [[service]] in test.toml; tests.sh composes the STOW-RS multipart body and
# exercises the DICOMweb bridge after both the container and Harmony are up.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11587

require_tools curl python3

# Refuse to run when the Harmony HTTP port is already held by another process.
# Otherwise curl in tests.sh silently talks to that listener instead of
# Harmony, and results reflect the wrong endpoint.
HOLDER=$(lsof -nP -iTCP:${HARMONY_HTTP_PORT} -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
if [ -n "$HOLDER" ]; then
    fail "Port ${HARMONY_HTTP_PORT} is already in use by ${HOLDER}. Harmony cannot bind it; DICOMweb calls in tests.sh would hit that process instead. Stop or reconfigure the holder, then re-run."
fi

pass "DICOMweb setup checks passed"
