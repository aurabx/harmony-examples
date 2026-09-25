#!/usr/bin/env bash
# UCP checkout: run the session flow and check what the backend received.
#
# The [[test]] cases check single responses. This hook:
#
#   1. Runs the UCP session flow through Harmony: create, get, update
#      (PATCH), complete, then get again. The session id comes from the
#      create response and is used for every later call. Each response
#      must be UCP-shaped: the expected UCP fields are present and no
#      backend-only key (cart_id, items, pricing, gateway_token, ...) or
#      transform staging key (consts, route, context) is anywhere in it.
#   2. Reads the REQUEST lines commerce-server.py wrote to
#      tmp/commerce-server.log and checks the stand-in received exactly the
#      expected backend requests, in order: backend paths (/api/...), and
#      backend-shaped bodies (items, customer, gateway_token, billing_addr).
#      Exact equality also proves no UCP key reached the backend and that
#      the three requests refused with 405 were never forwarded.
#   3. Checks the Harmony log names the method policy rule for each 405.
#   4. Checks Harmony logged no JOLT transform failure.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."
require_tools python3

COMMERCE_LOG="$TMP_DIR/commerce-server.log"
HARMONY_LOG="$TMP_DIR/harmony.log"
[ -s "$COMMERCE_LOG" ] || fail "commerce-server.py log is missing or empty: $COMMERCE_LOG"
[ -s "$HARMONY_LOG" ] || fail "Harmony log is missing or empty: $HARMONY_LOG"

FAILED=0

python3 - "$PIPELINE_DIR" "$COMMERCE_LOG" "$HARMONY_LOG" <<'PY' || FAILED=1
import json
import re
import sys
import urllib.error
import urllib.request

try:
    import tomllib
except ModuleNotFoundError:
    print("FAIL: python3 3.11 or newer is required (tomllib)", file=sys.stderr)
    sys.exit(1)

pipeline_dir, commerce_log, harmony_log = sys.argv[1:4]
HARMONY = "http://127.0.0.1:13900"
SESSIONS = "/v1/checkout/sessions"

# Keys that exist only in the commerce backend's API, and keys the
# transforms use for staging. None may reach a UCP client.
BACKEND_KEYS = {
    "cart_id", "state", "currency_code", "customer", "items", "pricing",
    "payment_providers", "merchant_ref", "warehouse_id", "revision",
    "updated_at", "line_ref", "sku", "unit_price", "qty", "line_total",
    "fname", "lname", "order_id", "order_number", "order_status",
    "payment_status", "gateway_token", "billing_addr", "placed_at",
    "display_name", "api_version", "region", "error",
}
STAGING_KEYS = {"consts", "route", "context", "data"}
PAYMENT_TOKEN = "tok_visa_4242"

failures: list[str] = []


def call(method: str, path: str, body: object = None) -> tuple[int, object]:
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(HARMONY + path, data=data, method=method)
    if data is not None:
        request.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            status, raw = response.status, response.read()
    except urllib.error.HTTPError as error:
        status, raw = error.code, error.read()
    try:
        return status, json.loads(raw)
    except json.JSONDecodeError:
        return status, raw.decode("utf-8", errors="replace")


def all_keys(value: object) -> set[str]:
    keys: set[str] = set()
    if isinstance(value, dict):
        for key, child in value.items():
            keys.add(key)
            keys |= all_keys(child)
    elif isinstance(value, list):
        for child in value:
            keys |= all_keys(child)
    return keys


def check(label: str, status: int, body: object, want_status: int, want: dict) -> bool:
    """Check status, UCP shape and the expected top-level values."""
    ok = True
    if status != want_status:
        failures.append(f"{label}: got HTTP {status}, expected {want_status}; body {body}")
        return False
    if not isinstance(body, dict):
        failures.append(f"{label}: body is not a JSON object: {body!r}")
        return False
    leaked = sorted(all_keys(body) & (BACKEND_KEYS | STAGING_KEYS))
    if leaked:
        failures.append(f"{label}: backend or staging keys reached the client: {leaked}")
        ok = False
    if PAYMENT_TOKEN in json.dumps(body):
        failures.append(f"{label}: the payment token was echoed to the client")
        ok = False
    if body.get("ucp") != {"version": "2026-01-11"}:
        failures.append(f"{label}: ucp is {body.get('ucp')!r}, expected version 2026-01-11")
        ok = False
    for key, expected in want.items():
        if body.get(key) != expected:
            failures.append(f"{label}: {key} is {body.get(key)!r}, expected {expected!r}")
            ok = False
    if ok:
        print(f"PASS: {label}")
    return ok


def line(line_id: str, sku: str, title: str, price: int, quantity: int) -> dict:
    return {"id": line_id, "item": {"id": sku, "title": title, "price": price},
            "quantity": quantity, "totals": [{"amount": price * quantity, "type": "subtotal"}]}


def totals(subtotal: int) -> list[dict]:
    tax = subtotal // 10
    return [
        {"amount": subtotal, "type": "subtotal"},
        {"amount": tax, "type": "tax"},
        {"amount": 995, "type": "fulfillment"},
        {"amount": subtotal + tax + 995, "type": "total"},
    ]


HANDLERS = {"handlers": [
    {"id": "google_pay", "version": "2026-01-11", "name": "com.google.pay",
     "config": {"merchant_id": "demo-merchant-123"}},
    {"id": "shop_pay", "version": "2026-01-11", "name": "dev.shopify.shop_pay",
     "config": {"merchant_id": "demo-merchant-123"}},
]}

# ---------------------------------------------------------------------------
# 1. Session flow through Harmony.
# ---------------------------------------------------------------------------
create_body = {
    "line_items": [
        {"id": "li_1", "item": {"id": "item_backpack", "title": "Daypack", "price": 12000,
                                "image_url": "https://example.com/daypack.jpg"}, "quantity": 1},
        {"id": "li_2", "item": {"id": "item_tag", "title": "Luggage tag", "price": 1500}, "quantity": 2},
    ],
    "buyer": {"email": "sam@example.com", "first_name": "Sam", "last_name": "Lee"},
}
status, created = call("POST", SESSIONS, create_body)
session_id = created.get("id") if isinstance(created, dict) else None
if not isinstance(session_id, str) or not session_id:
    failures.append(f"create: no session id in response {created!r}")
    session_id = "missing"
session_path = f"{SESSIONS}/{session_id}"
buyer = {"email": "sam@example.com", "first_name": "Sam", "last_name": "Lee"}
open_links = [
    {"url": session_path, "type": "self"},
    {"url": f"{session_path}/complete", "type": "complete"},
]
check("create returns an open UCP session", status, created, 201, {
    "status": "ready_for_complete", "currency": "USD", "buyer": buyer,
    "line_items": [line("li_1", "item_backpack", "Daypack", 12000, 1),
                   line("li_2", "item_tag", "Luggage tag", 1500, 2)],
    "totals": totals(15000), "payment": HANDLERS, "links": open_links,
})

status, fetched = call("GET", session_path)
if check(f"get {session_id} returns the same session", status, fetched, 200, {"id": session_id}) \
        and fetched != created:
    failures.append(f"get {session_id}: session differs from the create response:\n  {fetched}\n  {created}")

update_body = {
    "line_items": [{"id": "li_1", "item": {"id": "item_backpack", "title": "Daypack", "price": 12000},
                    "quantity": 3}],
    "buyer": {"email": "sam.lee@example.com"},
}
status, updated = call("PATCH", session_path, update_body)
check(f"PATCH {session_id} replaces line items and updates the buyer", status, updated, 200, {
    "id": session_id, "status": "ready_for_complete",
    "buyer": {**buyer, "email": "sam.lee@example.com"},
    "line_items": [line("li_1", "item_backpack", "Daypack", 12000, 3)],
    "totals": totals(36000), "links": open_links,
})

complete_body = {
    "payment_token": PAYMENT_TOKEN,
    "payment_method": "google_pay",
    "billing_address": {"street_address": "1 George St", "address_locality": "Sydney",
                        "address_region": "NSW", "postal_code": "2000", "address_country": "AU"},
}
status, completed = call("POST", f"{session_path}/complete", complete_body)
if check(f"complete {session_id} returns a completed session with its order", status, completed, 200, {
    "id": session_id, "status": "completed", "totals": totals(36000),
    "links": [{"url": session_path, "type": "self"}],
}):
    order = completed.get("order", {})
    if order.get("id") != "ord_1" or order.get("confirmation_number") != "ORD-1001" \
            or order.get("status") != "PROCESSING" or not order.get("created_at"):
        failures.append(f"complete {session_id}: unexpected order {order!r}")

status, after = call("GET", session_path)
if check(f"get {session_id} after complete shows it completed", status, after, 200,
         {"id": session_id, "status": "completed"}) and after != completed:
    failures.append(f"get {session_id} after complete differs from the complete response")

# ---------------------------------------------------------------------------
# 2. Exact backend requests.
# ---------------------------------------------------------------------------
expected = [
    ("GET", "/api/merchant", None),
    ("POST", "/api/carts", {
        "items": [{"line_ref": "li_1", "sku": "item_monos_carryon",
                   "title": "Monos Carry-On Pro suitcase", "unit_price": 26550, "qty": 1}],
        "customer": {"email": "e.beckett@example.com", "fname": "Elisa", "lname": "Beckett"},
    }),
    ("GET", "/api/carts/cart_404", None),
    ("POST", "/api/carts", {
        "items": [{"line_ref": "li_1", "sku": "item_backpack", "title": "Daypack", "unit_price": 12000, "qty": 1},
                  {"line_ref": "li_2", "sku": "item_tag", "title": "Luggage tag", "unit_price": 1500, "qty": 2}],
        "customer": {"email": "sam@example.com", "fname": "Sam", "lname": "Lee"},
    }),
    ("GET", f"/api/carts/{session_id}", None),
    ("PATCH", f"/api/carts/{session_id}", {
        "items": [{"line_ref": "li_1", "sku": "item_backpack", "title": "Daypack", "unit_price": 12000, "qty": 3}],
        "customer": {"email": "sam.lee@example.com"},
    }),
    ("POST", f"/api/carts/{session_id}/checkout", {
        "gateway_token": PAYMENT_TOKEN, "payment_method": "google_pay",
        "billing_addr": {"line1": "1 George St", "city": "Sydney", "state": "NSW",
                         "zip": "2000", "country": "AU"},
    }),
    ("GET", f"/api/carts/{session_id}", None),
]

requests = []
with open(commerce_log, encoding="utf-8") as handle:
    for text in handle:
        if text.startswith("REQUEST "):
            requests.append(json.loads(text[len("REQUEST "):]))

received = [(r["method"], r["path"], r["body"]) for r in requests]
if received != expected:
    failures.append("stand-in requests differ from expected:\n"
                    + "\n".join(f"  got:      {row}" for row in received) + "\n"
                    + "\n".join(f"  expected: {row}" for row in expected))
else:
    print(f"PASS: stand-in received exactly the {len(expected)} expected backend requests; "
          "the three 405 requests were not forwarded")
for request in requests:
    label = f"{request['method']} {request['path']}"
    if request["authorization"]:
        failures.append(f"{label} carried Authorization {request['authorization']}, expected none")
    if request["body"] is not None and "json" not in (request["content_type"] or ""):
        failures.append(f"{label} Content-Type was {request['content_type']!r}, expected JSON")

# ---------------------------------------------------------------------------
# 3. Method policy denials.
# ---------------------------------------------------------------------------
ANSI = re.compile(r"\x1b\[[0-9;]*m")
with open(harmony_log, encoding="utf-8", errors="replace") as handle:
    log_text = ANSI.sub("", handle.read())


def rule_name(pipeline_file: str, rule_id: str) -> str:
    with open(f"{pipeline_dir}/pipelines/{pipeline_file}", "rb") as handle:
        return tomllib.load(handle)["rules"][rule_id]["name"]


denials = {
    rule_name("checkout-session.toml", "checkout_session_allow_get_patch"): 2,
    rule_name("checkout-complete.toml", "checkout_complete_allow_post"): 1,
}
for name, count in denials.items():
    found = log_text.count(f"Request DENIED by rule '{name}' (type: method)")
    if found != count:
        failures.append(f"Harmony log shows {found} denial(s) by method rule '{name}', expected {count}")
    else:
        print(f"PASS: method rule '{name}' denied {count} request(s)")

for message in failures:
    print(f"FAIL: {message}", file=sys.stderr)
sys.exit(1 if failures else 0)
PY

JOLT_FAILURES=$(grep -c -E "JOLT transform failed|Key not found" "$HARMONY_LOG" || true)
if [ "$JOLT_FAILURES" != "0" ]; then
    printf 'FAIL: Harmony logged %s JOLT transform failure line(s) in %s\n' "$JOLT_FAILURES" "$HARMONY_LOG" >&2
    FAILED=1
else
    pass "Harmony logged no JOLT transform failures"
fi

exit "$FAILED"
