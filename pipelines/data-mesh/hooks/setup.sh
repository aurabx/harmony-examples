#!/usr/bin/env bash
# Setup for the two-node data-mesh test.
#
# Harmony opens its log file with File::create, which does not create parent
# directories. Each node logs to tmp/<node>/harmony.log, so the per-node
# directories must exist before either node starts.
#
# python3 runs the backend service (nodes/backend/server.py). Checking it
# here gives a clear error before htest tries to spawn it.
set -euo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."

require_tools python3

mkdir -p "$TMP_DIR/node-a" "$TMP_DIR/node-b"

pass "Created per-node directories under $TMP_DIR"
