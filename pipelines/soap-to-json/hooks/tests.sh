#!/usr/bin/env bash
# soap-to-json: signed-token cases and what the backend received.
#
# The [[test]] cases cover requests without a usable bearer token. Tokens
# signed with this run's key only exist after hooks/setup.sh, so the signed
# cases run here. The hook mints RS256 tokens with openssl and asserts:
#
#   1. A valid token and a SOAP order get 200 and the backend's JSON reply.
#      The reply echoes the converted order, so the client sees the JOLT
#      output. One case sends one <item> as application/xml, the other sends
#      two <item> elements as application/soap+xml.
#   2. Tokens with a bad signature, an expired exp, the wrong audience, the
#      wrong issuer, or the HS256 algorithm get 401 and no backend body.
#   3. The backend received exactly the two valid orders, as JSON, with no
#      Authorization header, and each body is exactly the expected order.
#      Exact equality also proves no SOAP key or transform context leaked.
#   4. Harmony logged no JOLT transform failure.
#
# Tokens are never printed, so they do not reach the htest output.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."
require_tools python3 openssl

BACKEND_LOG="$TMP_DIR/backend-requests.log"
HARMONY_LOG="$TMP_DIR/harmony.log"
[ -f "$BACKEND_LOG" ] || fail "backend.py request log is missing: $BACKEND_LOG"
[ -s "$HARMONY_LOG" ] || fail "Harmony log is missing or empty: $HARMONY_LOG"
for key in jwt_private.pem jwt_public.pem jwt_other_private.pem; do
    [ -s "$TMP_DIR/$key" ] || fail "$TMP_DIR/$key is missing. hooks/setup.sh should have written it."
done

FAILED=0

python3 - "$PIPELINE_DIR" "$TMP_DIR" "$BACKEND_LOG" <<'PY' || FAILED=1
import base64
import hashlib
import hmac
import json
import subprocess
import sys
import time
import urllib.error
import urllib.request

pipeline_dir, tmp_dir, backend_log = sys.argv[1], sys.argv[2], sys.argv[3]
URL = "http://127.0.0.1:13800/soap"
BACKEND_MARKER = "soap-to-json-backend"
# Must match issuer and audience in pipelines/soap-to-json.toml.
ISSUER = "https://auth.example.com/"
AUDIENCE = "soap-api"

EXPECTED_ONE_ITEM = {
    "customer": {"id": "CUST-12345", "name": "John Doe", "type": "customer"},
    "order": {
        "id": "ORD-98765",
        "date": "2025-11-18",
        "items": [
            {"product_id": "PROD-001", "product_name": "Widget", "quantity": "5", "price": "29.99"},
        ],
        "total_amount": "149.95",
        "status": "pending",
        "currency": "USD",
    },
    "shipping": {
        "street": "123 Main St", "city": "Springfield", "state": "IL",
        "zip_code": "62701", "country": "USA", "method": "standard",
    },
}

EXPECTED_TWO_ITEMS = {
    "customer": {"id": "CUST-67890", "name": "Jane Roe", "type": "customer"},
    "order": {
        "id": "ORD-24680",
        "date": "2025-11-19",
        "items": [
            {"product_id": "PROD-001", "product_name": "Widget", "quantity": "2", "price": "29.99"},
            {"product_id": "PROD-002", "product_name": "Gadget", "quantity": "1", "price": "15.50"},
        ],
        "total_amount": "75.48",
        "status": "pending",
        "currency": "USD",
    },
    "shipping": {
        "street": "9 Harbour Rd", "city": "Portland", "state": "OR",
        "zip_code": "97201", "country": "USA", "method": "standard",
    },
}


def b64url(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode("ascii")


def signing_input(alg: str, claims: dict) -> str:
    header = b64url(json.dumps({"alg": alg, "typ": "JWT"}).encode("utf-8"))
    payload = b64url(json.dumps(claims).encode("utf-8"))
    return f"{header}.{payload}"


def rs256_token(private_key: str, claims: dict) -> str:
    unsigned = signing_input("RS256", claims)
    result = subprocess.run(
        ["openssl", "dgst", "-sha256", "-sign", private_key],
        input=unsigned.encode("ascii"), capture_output=True, check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(f"openssl could not sign with {private_key}: {result.stderr.decode(errors='replace')}")
    return f"{unsigned}.{b64url(result.stdout)}"


def hs256_token(secret: bytes, claims: dict) -> str:
    unsigned = signing_input("HS256", claims)
    signature = hmac.new(secret, unsigned.encode("ascii"), hashlib.sha256).digest()
    return f"{unsigned}.{b64url(signature)}"


def claims(**overrides: object) -> dict:
    now = int(time.time())
    base = {"sub": "soap-client", "iss": ISSUER, "aud": AUDIENCE, "iat": now, "exp": now + 600}
    base.update(overrides)
    return base


def post(token: str, body: bytes, content_type: str) -> tuple[int, str]:
    request = urllib.request.Request(
        URL, data=body, method="POST",
        headers={"Authorization": f"Bearer {token}", "Content-Type": content_type},
    )
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            return response.status, response.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode("utf-8", errors="replace")


def read_fixture(name: str) -> bytes:
    with open(f"{pipeline_dir}/{name}", "rb") as handle:
        return handle.read()


private_key = f"{tmp_dir}/jwt_private.pem"
other_private_key = f"{tmp_dir}/jwt_other_private.pem"
with open(f"{tmp_dir}/jwt_public.pem", "rb") as handle:
    public_key_pem = handle.read()

one_item = read_fixture("test-request.xml")
two_items = read_fixture("test-request-two-items.xml")
failures: list[str] = []

# 1. Valid tokens reach the backend and the client gets its JSON reply.
valid_cases = [
    ("one item as application/xml", one_item, "application/xml", EXPECTED_ONE_ITEM),
    ("two items as application/soap+xml", two_items, "application/soap+xml", EXPECTED_TWO_ITEMS),
]
for label, body, content_type, expected in valid_cases:
    status, text = post(rs256_token(private_key, claims()), body, content_type)
    if status != 200:
        failures.append(f"valid token, {label}: got {status}, expected 200; body {text[:300]!r}")
        continue
    try:
        reply = json.loads(text)
    except json.JSONDecodeError:
        failures.append(f"valid token, {label}: response is not JSON: {text[:300]!r}")
        continue
    if reply.get("server") != BACKEND_MARKER:
        failures.append(f"valid token, {label}: response did not come from the backend: {reply}")
    elif reply.get("received") != expected:
        failures.append(f"valid token, {label}: client got order {reply.get('received')}, expected {expected}")
    else:
        print(f"PASS: valid token, {label}: 200 with the converted order in the backend's JSON reply")

# 2. Rejected tokens get 401 and never reach the backend.
now = int(time.time())
rejected_cases = [
    ("signed with a different key", rs256_token(other_private_key, claims())),
    ("expired an hour ago", rs256_token(private_key, claims(iat=now - 7200, exp=now - 3600))),
    ("wrong audience", rs256_token(private_key, claims(aud="another-api"))),
    ("wrong issuer", rs256_token(private_key, claims(iss="https://attacker.example.com/"))),
    # HS256 keyed with the public key: the classic algorithm confusion attack.
    ("HS256 signed with the public key", hs256_token(public_key_pem, claims())),
]
for label, token in rejected_cases:
    status, text = post(token, one_item, "application/xml")
    if status != 401:
        failures.append(f"token {label}: got {status}, expected 401; body {text[:300]!r}")
    elif BACKEND_MARKER in text:
        failures.append(f"token {label}: the 401 response carried the backend's body")
    else:
        print(f"PASS: token {label}: 401")

# 3. The backend received exactly the two valid orders.
received = []
with open(backend_log, encoding="utf-8") as handle:
    for line in handle:
        if line.startswith("REQUEST "):
            received.append(json.loads(line[len("REQUEST "):]))

expected_rows = [
    {"method": "POST", "path": "/", "content_type": "application/json", "has_authorization": False, "order": order}
    for order in (EXPECTED_ONE_ITEM, EXPECTED_TWO_ITEMS)
]
actual_rows = []
for row in received:
    try:
        order = json.loads(row["body"]) if row["body"] is not None else None
    except json.JSONDecodeError:
        order = row["body"]
    actual_rows.append({
        "method": row["method"], "path": row["path"], "content_type": row["content_type"],
        "has_authorization": row["has_authorization"], "order": order,
    })
if actual_rows != expected_rows:
    failures.append(f"backend received {actual_rows}, expected {expected_rows}")
else:
    print("PASS: backend received only the 2 valid orders, as JSON, without the Authorization header")

for message in failures:
    print(f"FAIL: {message}", file=sys.stderr)
sys.exit(1 if failures else 0)
PY

# 4. fail_on_error = true turns a broken spec into a 500, but check the log too.
JOLT_FAILURES=$(grep -c -E "JOLT transform failed|Key not found" "$HARMONY_LOG" || true)
if [ "$JOLT_FAILURES" != "0" ]; then
    printf 'FAIL: Harmony logged %s JOLT transform failure line(s) in %s\n' "$JOLT_FAILURES" "$HARMONY_LOG" >&2
    FAILED=1
else
    pass "Harmony logged no JOLT transform failures"
fi

exit "$FAILED"
