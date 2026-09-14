#!/bin/bash
# Generate test-config.toml pointing Harmony at the embedded JMIX mock
set -e

cat > "$TMP_DIR/test-config.toml" << EOF
[proxy]
name = "harmony-dicom-to-jmix-test"
log_level = "debug"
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
bind_port = 11113

[network.http_net]
enable_wireguard = false
interface = "wg0"

[network.http_net.http]
bind_address = "127.0.0.1"
bind_port = 8086

[logging]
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

[middleware_types.jmix_builder]
module = ""

[middleware_types.passthru]
module = ""

[peers.dicom_listener]
connection.host = "0.0.0.0"
connection.port = 11113
connection.protocol = "dicom"

[targets.upstream_jmix]
connection.host = "127.0.0.1"
connection.port = 9998
connection.protocol = "http"
timeout_secs = 120
EOF
