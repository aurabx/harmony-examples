#!/usr/bin/env bash
# FHIR passthrough: check what the stand-in received.
#
# The [[test]] cases prove what the client got back. This hook proves what
# Harmony forwarded, by reading the REQUEST lines fhir-server.py wrote to
# tmp/fhir-server.log. It asserts:
#
#   1. Exactly the four authenticated requests reached the stand-in, in
#      order, with the expected method and path. The unauthenticated and
#      wrong-credential requests (and the readiness probe) were stopped by
#      basic_auth and never forwarded.
#   2. Every forwarded request carried exactly one Authorization header,
#      "Bearer abc123" from the target's fhir_bearer authentication. The
#      client's Basic credential for Harmony was never sent upstream.
#   3. The create request carried the client's Patient body unchanged.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
require_tools python3

FHIR_LOG="$TMP_DIR/fhir-server.log"
[ -s "$FHIR_LOG" ] || fail "fhir-server.py log is missing or empty: $FHIR_LOG"

python3 - "$FHIR_LOG" <<'PY'
import json
import sys

log_path = sys.argv[1]
requests = []
with open(log_path, encoding="utf-8") as handle:
    for line in handle:
        if line.startswith("REQUEST "):
            requests.append(json.loads(line[len("REQUEST "):]))

failures = []

expected = [
    ("GET", "/r4/Patient"),
    ("GET", "/r4/Patient/seed-patient"),
    ("GET", "/r4/Patient/does-not-exist"),
    ("POST", "/r4/Patient"),
]
received = [(r["method"], r["path"]) for r in requests]
if received != expected:
    failures.append(f"stand-in received {received}, expected {expected}")
else:
    print(f"PASS: stand-in received exactly {len(expected)} authenticated requests in order")

for method, path, auth in ((r["method"], r["path"], r["authorization"]) for r in requests):
    if auth != ["Bearer abc123"]:
        failures.append(f"{method} {path} carried Authorization {auth}, expected ['Bearer abc123'] only")
if requests and not any(r["authorization"] != ["Bearer abc123"] for r in requests):
    print("PASS: every forwarded request carried only 'Authorization: Bearer abc123'")

creates = [r for r in requests if r["method"] == "POST"]
if creates:
    create = creates[0]
    body = create["body"]
    expected_body = {"resourceType": "Patient", "name": [{"family": "Smith", "given": ["John"]}]}
    if body != expected_body:
        failures.append(f"POST body was {body!r}, expected {expected_body!r}")
    elif "json" not in (create["content_type"] or ""):
        failures.append(f"POST Content-Type was {create['content_type']!r}, expected a JSON type")
    else:
        print(f"PASS: POST carried the client's Patient body with Content-Type {create['content_type']}")

for message in failures:
    print(f"FAIL: {message}", file=sys.stderr)
sys.exit(1 if failures else 0)
PY
