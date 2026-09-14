#!/bin/bash
# Create test config pointing at the embedded mock, and a test JMIX envelope ZIP
set -e

cat > "$TMP_DIR/test-config.toml" << EOF
[proxy]
name = "harmony-jmix-backend-test"
log_level = "debug"
pipelines_path = "$PIPELINE_DIR/pipelines"
primary_provider = "local"

[provider.runbeam]
api = "https://api.runbeam.cloud"
poll_interval_secs = 30

[network.http_net]
enable_wireguard = false
interface = "wg0"

[network.http_net.http]
bind_address = "127.0.0.1"
bind_port = 8085

[logging]
log_to_file = true
log_file_path = "$TMP_DIR/harmony.log"

[storage]
backend = "filesystem"

[storage.options]
path = "$TMP_DIR"

[services.http]
module = ""

[services.jmix]
module = ""

[services.jmix_backend]
module = ""

[middleware_types.passthru]
module = ""

[middleware_types.policies]
module = ""

[targets.upstream_jmix]
connection.host = "127.0.0.1"
connection.port = 9999
connection.protocol = "http"
timeout_secs = 60
EOF

ENVELOPE_DIR="$TMP_DIR/test-envelope"
mkdir -p "$ENVELOPE_DIR/payload"

cat > "$ENVELOPE_DIR/manifest.json" << 'EOF'
{"id": "test-envelope", "type": "envelope", "version": 1}
EOF

cat > "$ENVELOPE_DIR/payload/metadata.json" << 'EOF'
{"study_uid": "1.2.3.4.5.test", "patient_name": "TEST^PATIENT"}
EOF

cd "$ENVELOPE_DIR"
zip -r "$TMP_DIR/test-envelope.zip" manifest.json payload/ > /dev/null 2>&1
