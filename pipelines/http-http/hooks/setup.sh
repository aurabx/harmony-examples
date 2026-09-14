#!/bin/bash
# Create backend data files served by the file server
set -e
mkdir -p "$TMP_DIR/backend/api"
cat > "$TMP_DIR/backend/api/data.json" << 'EOF'
{
  "message": "Hello from Backend",
  "status": "running"
}
EOF
