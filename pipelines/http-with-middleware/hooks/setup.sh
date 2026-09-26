#!/usr/bin/env bash
# Seed tmp/backend with the JSON file the Python http.server backend serves.
# htest already creates the workdir for `command` services, so this hook only
# writes the fixture content.
set -euo pipefail

source "$HTEST_LIB"

mkdir -p "$TMP_DIR/backend/api"
cat > "$TMP_DIR/backend/api/data.json" << 'EOF'
{
  "backend": "simple-http-server",
  "status": "running",
  "timestamp": "2024-01-01T12:00:00Z"
}
EOF

[ -f "$TMP_DIR/backend/api/data.json" ] || fail "data.json fixture not written"
pass "backend data.json fixture ready"
