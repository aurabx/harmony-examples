#!/bin/bash
set -e
mkdir -p "$TMP_DIR/backend/api"
cat > "$TMP_DIR/backend/api/data.json" << 'EOF'
{"message": "backend response", "protocol": "HTTP"}
EOF
