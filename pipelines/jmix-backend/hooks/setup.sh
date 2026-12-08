#!/usr/bin/env bash
# Setup for the JMIX Backend example.
#
# Generates tmp/test-config.toml pointing Harmony at the embedded JMIX mock
# on the assigned port_block (11900-11999). Also prepares a JMIX envelope
# ZIP that hooks/tests.sh uploads, which seeds the mock's last-uploaded
# store so the query-by-study-uid assertion has data to return.
set -euo pipefail

source "$HTEST_LIB"

HARMONY_HTTP_PORT=11985
MOCK_JMIX_PORT=11999

require_tools curl zip unzip

for port in "$HARMONY_HTTP_PORT"; do
    HOLDER=$(lsof -nP -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | awk 'NR>1 {printf "%s (pid %s)", $1, $2; exit}' || true)
    if [ -n "$HOLDER" ]; then
        fail "Port ${port} is already in use by ${HOLDER}. Harmony cannot bind it. Stop or reconfigure the holder, then re-run."
    fi
done

cat > "$TMP_DIR/test-config.toml" << EOF
[proxy]
name = "harmony-jmix-backend-test"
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
bind_port = $HARMONY_HTTP_PORT

[logging]
log_level = "debug"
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
connection.port = $MOCK_JMIX_PORT
connection.protocol = "http"
timeout_secs = 60
EOF

# Build a JMIX envelope ZIP whose payload/metadata.json carries the stable
# study UID from htest's shared library. hooks/tests.sh POSTs this envelope
# so the mock's "last uploaded" store is populated with something whose
# metadata.json we can assert against on the GET-by-study-uid path.
STUDY_UID=$(study_uid)
ENVELOPE_DIR="$TMP_DIR/test-envelope"
rm -rf "$ENVELOPE_DIR"
mkdir -p "$ENVELOPE_DIR/payload"

cat > "$ENVELOPE_DIR/manifest.json" <<EOF
{"id": "test-envelope", "type": "envelope", "version": 1}
EOF

cat > "$ENVELOPE_DIR/payload/metadata.json" <<EOF
{"study_uid": "$STUDY_UID", "patient_name": "TEST^PATIENT"}
EOF

(cd "$ENVELOPE_DIR" && zip -r "$TMP_DIR/test-envelope.zip" manifest.json payload/ > /dev/null)

pass "JMIX backend setup wrote test-config.toml and seeded envelope ZIP with study UID $STUDY_UID"
