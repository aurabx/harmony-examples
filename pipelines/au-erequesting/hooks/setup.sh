#!/usr/bin/env bash
# Setup for the AU eRequesting example.
#
# Generates tmp/test-config.toml pointing Harmony at the two local python
# servers on the assigned port_block (13100-13199). config.toml stays
# untouched so the informational demo scripts keep pointing at the online
# SMILE FHIR server as documented in README.md; only the test path uses
# this generated config.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=13180
FHIR_SERVER_PORT=13188
API_SERVER_PORT=13189

require_tools curl python3

for port in "$HARMONY_HTTP_PORT" "$FHIR_SERVER_PORT" "$API_SERVER_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Stop or reconfigure the holder, then re-run."
    fi
done

cat > "$TMP_DIR/test-config.toml" << EOF
[proxy]
name = "harmony-au-erequesting-test"
log_level = "debug"
pipelines_path = "$PIPELINE_DIR/pipelines"
transforms_path = "$PIPELINE_DIR/transforms"
primary_provider = "local"

[provider.runbeam]
api = "https://api.runbeam.cloud"
poll_interval_secs = 30

[network.http_net]
enable_wireguard = false
interface = "wg0"

[network.http_net.http]
bind_address = "127.0.0.1"
bind_port = $HARMONY_HTTP_PORT

[logging]
log_to_file = true
log_file_path = "$TMP_DIR/harmony.log"

[storage]
backend = "filesystem"

[storage.options]
path = "$TMP_DIR"

[services.http]
module = ""

[services.fhir]
module = ""

[middleware_types.transform]
module = ""

[middleware_types.log_dump]
module = ""

[targets.fhir_server]
connection.host = "127.0.0.1"
connection.port = $FHIR_SERVER_PORT
connection.protocol = "http"
timeout_secs = 60

[targets.api_server]
connection.host = "127.0.0.1"
connection.port = $API_SERVER_PORT
connection.protocol = "http"
timeout_secs = 60
EOF

[ -s "$TMP_DIR/test-config.toml" ] || fail "test-config.toml was not written"
pass "AU eRequesting setup wrote test-config.toml on ports $HARMONY_HTTP_PORT / $FHIR_SERVER_PORT / $API_SERVER_PORT"
