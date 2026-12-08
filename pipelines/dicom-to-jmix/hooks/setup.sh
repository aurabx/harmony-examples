#!/usr/bin/env bash
# Setup for the DICOM to JMIX example.
#
# Two responsibilities:
#   1. Validate tools and refuse to run if the Harmony listener ports are
#      already held by another process (htest starts services after this
#      hook, so port checks here catch stray processes early).
#   2. Generate tmp/test-config.toml — Harmony's runtime config that points
#      the pipeline at the embedded JMIX mock. Ports match the pipeline's
#      port_block (11800-11899 in pipelines.json).
set -euo pipefail

source "$HTEST_LIB"

HARMONY_DIMSE_PORT=11813
HARMONY_HTTP_PORT=11886
MOCK_JMIX_PORT=11897

require_tools curl python3 storescu echoscu

for port in "$HARMONY_DIMSE_PORT" "$HARMONY_HTTP_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Harmony cannot bind it. Stop or reconfigure the holder, then re-run."
    fi
done

cat > "$TMP_DIR/test-config.toml" << EOF
[proxy]
name = "harmony-dicom-to-jmix-test"
pipelines_path = "$PIPELINE_DIR/pipelines"
primary_provider = "local"

[provider.runbeam]
api = "https://api.runbeam.cloud"
poll_interval_secs = 30

[network.dicom_net]
enable_wireguard = false
interface = "wg0"

[network.dicom_net.tcp_config]
bind_address = "0.0.0.0"
bind_port = $HARMONY_DIMSE_PORT

[network.http_net]
enable_wireguard = false
interface = "wg0"

[network.http_net.http]
bind_address = "127.0.0.1"
bind_port = $HARMONY_HTTP_PORT

[logging]
log_level = "debug"
log_to_file = true
log_file_path = "$TMP_DIR/harmony.log"

[storage]
backend = "filesystem"

[storage.options]
path = "$TMP_DIR"

[services.dicom_scp]
module = ""

[services.jmix]
module = ""

[services.jmix_backend]
module = ""

[middleware_types.dimse_to_jmix]
module = ""

[middleware_types.passthru]
module = ""

[peers.dicom_listener]
connection.host = "0.0.0.0"
connection.port = $HARMONY_DIMSE_PORT
connection.protocol = "dicom"

[targets.upstream_jmix]
connection.host = "127.0.0.1"
connection.port = $MOCK_JMIX_PORT
connection.protocol = "http"
timeout_secs = 120
EOF

pass "DICOM to JMIX setup checks passed and test-config.toml written"
