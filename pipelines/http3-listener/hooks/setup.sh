#!/usr/bin/env bash
# Setup for the HTTP/3 Listener example.
#
# 1. config.toml reads the QUIC certificate from certs/. That directory is
#    gitignored so no private key is committed. On a clean checkout it is
#    empty, so generate a throwaway self-signed pair for localhost. An
#    existing pair is left alone: it may be one the user created by hand.
# 2. Write the file the python backend serves. Harmony strips the /api
#    endpoint prefix, so GET /api/data.json reaches the backend as
#    /data.json. The marker lets the tests prove the body came from this
#    backend and not from a stale file or another process.
set -euo pipefail

source "$HTEST_LIB"

CERT_DIR="$PIPELINE_DIR/certs"
if [ ! -f "$CERT_DIR/server.crt" ] || [ ! -f "$CERT_DIR/server.key" ]; then
    require_tools openssl
    mkdir -p "$CERT_DIR"
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
        -subj "/CN=localhost" \
        -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
        -keyout "$CERT_DIR/server.key" -out "$CERT_DIR/server.crt" \
        >/dev/null 2>&1 || fail "openssl could not generate a self-signed certificate in $CERT_DIR"
    echo "Generated self-signed certificate in $CERT_DIR"
fi

mkdir -p "$TMP_DIR/backend"
cat > "$TMP_DIR/backend/data.json" << 'EOF'
{"message": "backend response", "source": "http3-listener-backend"}
EOF
