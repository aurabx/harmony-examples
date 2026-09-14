#!/bin/bash
set -e
mkdir -p "$TMP_DIR/backend/api"
cat > "$TMP_DIR/backend/api/data.json" << 'EOF'
{
  "backend": "simple-http-server",
  "status": "running",
  "timestamp": "2024-01-01T12:00:00Z"
}
EOF
