#!/usr/bin/env bash
# Setup for the JMIX example.
#
# htest runs this hook BEFORE any service is started (including Orthanc), so
# it only validates tools and checks the Harmony ports are free. htest owns
# the Orthanc container lifecycle via [[service]] in test.toml; tests.sh
# seeds Orthanc and issues the JMIX query after both the container and
# Harmony are up.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11684
HARMONY_STORE_PORT=11612

require_tools curl python3 storescu jq unzip

# Refuse to run when any Harmony listener port is already held. A stray
# process on the host would silently intercept traffic and the query in
# tests.sh would exercise the wrong endpoint.
for port in "$HARMONY_HTTP_PORT" "$HARMONY_STORE_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Harmony cannot bind it. Stop or reconfigure the holder, then re-run."
    fi
done

pass "JMIX setup checks passed"
