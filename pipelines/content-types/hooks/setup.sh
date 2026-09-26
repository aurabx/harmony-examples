#!/usr/bin/env bash
# Setup for the content-types example.
#
# Generates tmp/test-config.toml pointing Harmony at the local echo-server.py
# on the assigned port_block (13200-13299). config.toml keeps the informational
# httpbin.org target so the README curl examples stay accurate; only the test
# path uses this generated config.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=13280
ECHO_SERVER_PORT=13288

require_tools curl python3

for port in "$HARMONY_HTTP_PORT" "$ECHO_SERVER_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Stop or reconfigure the holder, then re-run."
    fi
done

cat > "$TMP_DIR/test-config.toml" << EOF
# Test-only Harmony config for the content-types example. Retargets the
# httpbin backend at the local echo-server.py so tests do not depend on
# httpbin.org.
[proxy]
name = "harmony-content-types-test"
pipelines_path = "$PIPELINE_DIR/pipelines"
transforms_path = "$PIPELINE_DIR/transforms"
jwks_cache_duration_hours = 24
primary_provider = "local"

[proxy.content_limits]
max_body_size = 10485760
max_csv_rows = 10000
max_xml_depth = 100
max_multipart_files = 10
max_form_fields = 1000

[logging]
log_level = "info"
log_to_file = true
log_file_path = "$TMP_DIR/harmony.log"

[provider.runbeam]
api = "https://api.runbeam.cloud"
poll_interval_secs = 30

[management]
enabled = true
base_path = "admin"
network = "default"

[network.default]
enable_wireguard = false
interface = "wg0"

[network.default.http]
bind_address = "127.0.0.1"
bind_port = $HARMONY_HTTP_PORT

[services.http]
module = ""

[services.management]
module = ""

[middleware_types.policies]
module = ""

[targets.httpbin]
connection.host = "127.0.0.1"
connection.port = $ECHO_SERVER_PORT
connection.protocol = "http"
timeout_secs = 60
EOF

[ -s "$TMP_DIR/test-config.toml" ] || fail "test-config.toml was not written"
pass "content-types setup wrote test-config.toml on ports $HARMONY_HTTP_PORT / $ECHO_SERVER_PORT"
