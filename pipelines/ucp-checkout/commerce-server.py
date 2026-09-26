#!/usr/bin/env python3
"""Local commerce backend stand-in for the UCP checkout example.

It plays the merchant's own commerce system. It knows nothing about UCP.
Harmony translates UCP requests into this API and translates the answers
back into UCP. The API is small and in memory:

  GET   /api/merchant                merchant record
  POST  /api/carts                   create a cart; returns 201
  GET   /api/carts/{id}              read a cart
  PATCH /api/carts/{id}              replace items and/or customer
  POST  /api/carts/{id}/checkout     place the order; returns the closed cart
  GET   /health                      readiness probe (not logged)

Cart and order ids are sequential (cart_1, cart_2, ... and ord_1, ...), so
a test run always produces the same ids. Prices are integer cents. Tax is
10% of the subtotal and shipping is a flat 995 cents.

Errors use the backend's own shape:
  {"error": {"code": "...", "message": "..."}}

Every API request is printed to stdout as one line:
  REQUEST {"method": ..., "path": ..., "query": ..., "authorization": ...,
           "content_type": ..., "body": <parsed JSON, raw text, or null>}
The htest hook reads these lines to prove what Harmony forwarded.

Usage: commerce-server.py PORT
"""

from __future__ import annotations

import json
import re
import sys
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import urlparse

TAX_RATE_PERCENT = 10
SHIPPING_CENTS = 995

MERCHANT = {
    "merchant_id": "harmony-demo-merchant",
    "display_name": "Harmony Demo Store",
    "website": "https://example.com",
    "api_version": "3.2",
    "region": "ap-southeast-2",
}

# The payment providers this merchant has contracts with. The gateway maps
# them to UCP payment handlers.
PAYMENT_PROVIDERS = [
    {"code": "google_pay", "merchant_ref": "demo-merchant-123"},
    {"code": "shop_pay", "merchant_ref": "demo-merchant-123"},
]

CART_PATH = re.compile(r"^/api/carts/([^/]+)$")
CHECKOUT_PATH = re.compile(r"^/api/carts/([^/]+)/checkout$")


class ApiError(Exception):
    """A request the backend refuses, with the status and error code to send."""

    def __init__(self, status: int, code: str, message: str) -> None:
        super().__init__(message)
        self.status = status
        self.code = code
        self.message = message


def now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_items(raw: object) -> list[dict]:
    """Validate backend line items. A UCP-shaped item (item.id, quantity)
    fails here, so an untranslated request is refused, not stored."""
    if not isinstance(raw, list) or not raw:
        raise ApiError(400, "invalid_items", "items must be a non-empty list")
    items = []
    for index, entry in enumerate(raw):
        if not isinstance(entry, dict):
            raise ApiError(400, "invalid_items", f"items[{index}] is not an object")
        sku, price, qty = entry.get("sku"), entry.get("unit_price"), entry.get("qty")
        if not isinstance(sku, str) or not sku:
            raise ApiError(400, "invalid_items", f"items[{index}].sku is required")
        if not isinstance(price, int) or price < 0:
            raise ApiError(400, "invalid_items", f"items[{index}].unit_price must be integer cents")
        if not isinstance(qty, int) or qty < 1:
            raise ApiError(400, "invalid_items", f"items[{index}].qty must be a positive integer")
        items.append({
            "line_ref": entry.get("line_ref") or f"line_{index + 1}",
            "sku": sku,
            "title": entry.get("title", ""),
            "unit_price": price,
            "qty": qty,
            "line_total": price * qty,
        })
    return items


def parse_customer(raw: object) -> dict:
    if not isinstance(raw, dict):
        raise ApiError(400, "invalid_customer", "customer must be an object")
    allowed = {"email", "fname", "lname"}
    unknown = sorted(set(raw) - allowed)
    if unknown:
        raise ApiError(400, "invalid_customer", f"unknown customer fields {unknown}")
    return dict(raw)


def price(cart: dict) -> None:
    subtotal = sum(item["line_total"] for item in cart["items"])
    tax = subtotal * TAX_RATE_PERCENT // 100
    cart["pricing"] = {
        "subtotal_cents": subtotal,
        "tax_cents": tax,
        "shipping_cents": SHIPPING_CENTS,
        "total_cents": subtotal + tax + SHIPPING_CENTS,
    }


class CommerceStore:
    """Carts keyed by cart_id. Orders live on the cart they closed."""

    def __init__(self) -> None:
        self._carts: dict[str, dict] = {}
        self._next_cart = 1
        self._next_order = 1

    def create_cart(self, body: object) -> dict:
        if not isinstance(body, dict):
            raise ApiError(400, "invalid_cart", "body must be a JSON object")
        cart_id = f"cart_{self._next_cart}"
        self._next_cart += 1
        stamp = now()
        cart = {
            "cart_id": cart_id,
            "state": "OPEN",
            "currency_code": "USD",
            "customer": parse_customer(body.get("customer", {})),
            "items": parse_items(body.get("items")),
            "payment_providers": [dict(p) for p in PAYMENT_PROVIDERS],
            "warehouse_id": "wh-syd-01",
            "revision": 1,
            "created_at": stamp,
            "updated_at": stamp,
        }
        price(cart)
        self._carts[cart_id] = cart
        return cart

    def cart(self, cart_id: str) -> dict:
        cart = self._carts.get(cart_id)
        if cart is None:
            raise ApiError(404, "cart_not_found", f"cart {cart_id} does not exist")
        return cart

    def update_cart(self, cart_id: str, body: object) -> dict:
        cart = self.cart(cart_id)
        if cart["state"] != "OPEN":
            raise ApiError(409, "cart_closed", f"cart {cart_id} is {cart['state']}")
        if not isinstance(body, dict) or not ({"items", "customer"} & set(body)):
            raise ApiError(400, "invalid_cart", "body must set items and/or customer")
        if "items" in body:
            cart["items"] = parse_items(body["items"])
        if "customer" in body:
            cart["customer"] = {**cart["customer"], **parse_customer(body["customer"])}
        cart["revision"] += 1
        cart["updated_at"] = now()
        price(cart)
        return cart

    def checkout(self, cart_id: str, body: object) -> dict:
        cart = self.cart(cart_id)
        if cart["state"] != "OPEN":
            raise ApiError(409, "cart_closed", f"cart {cart_id} is {cart['state']}")
        if not isinstance(body, dict):
            raise ApiError(400, "invalid_checkout", "body must be a JSON object")
        token, method = body.get("gateway_token"), body.get("payment_method")
        if not isinstance(token, str) or not token:
            raise ApiError(400, "invalid_checkout", "gateway_token is required")
        codes = {p["code"] for p in cart["payment_providers"]}
        if method not in codes:
            raise ApiError(400, "invalid_checkout", f"payment_method must be one of {sorted(codes)}")
        order_id = f"ord_{self._next_order}"
        self._next_order += 1
        stamp = now()
        cart["state"] = "ORDERED"
        cart["revision"] += 1
        cart["updated_at"] = stamp
        cart["order"] = {
            "order_id": order_id,
            "order_number": f"ORD-{1000 + int(order_id.split('_')[1])}",
            "order_status": "PROCESSING",
            "payment_status": "AUTHORIZED",
            "payment_method": method,
            "gateway_token": token,
            "billing_addr": body.get("billing_addr"),
            "placed_at": stamp,
        }
        return cart


class CommerceHandler(BaseHTTPRequestHandler):
    store: CommerceStore

    def _read_body(self) -> bytes:
        length = int(self.headers.get("Content-Length", 0) or 0)
        return self.rfile.read(length) if length else b""

    def _log_request(self, raw_body: bytes) -> object:
        parsed = urlparse(self.path)
        body: object = None
        if raw_body:
            try:
                body = json.loads(raw_body)
            except json.JSONDecodeError:
                body = raw_body.decode("utf-8", errors="replace")
        entry = {
            "method": self.command,
            "path": parsed.path,
            "query": parsed.query,
            "authorization": self.headers.get_all("Authorization") or [],
            "content_type": self.headers.get("Content-Type"),
            "body": body,
        }
        print("REQUEST " + json.dumps(entry, sort_keys=True), flush=True)
        return body

    def _send(self, status: int, payload: dict) -> None:
        data = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _dispatch(self) -> None:
        path = urlparse(self.path).path
        if self.command == "GET" and path == "/health":
            self._send(200, {"status": "ok"})
            return
        body = self._log_request(self._read_body())
        try:
            status, payload = self._route(path, body)
        except ApiError as error:
            status, payload = error.status, {"error": {"code": error.code, "message": error.message}}
        self._send(status, payload)

    def _route(self, path: str, body: object) -> tuple[int, dict]:
        cart_match = CART_PATH.match(path)
        checkout_match = CHECKOUT_PATH.match(path)
        if path == "/api/merchant" and self.command == "GET":
            return 200, dict(MERCHANT)
        if path == "/api/carts" and self.command == "POST":
            return 201, self.store.create_cart(body)
        if cart_match and self.command == "GET":
            return 200, self.store.cart(cart_match.group(1))
        if cart_match and self.command == "PATCH":
            return 200, self.store.update_cart(cart_match.group(1), body)
        if checkout_match and self.command == "POST":
            return 200, self.store.checkout(checkout_match.group(1), body)
        raise ApiError(404, "no_route", f"no route for {self.command} {path}")

    do_GET = do_POST = do_PATCH = do_PUT = do_DELETE = _dispatch

    def log_message(self, format: str, *args: object) -> None:
        print(f"[ACCESS] {format % args}", flush=True)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: commerce-server.py PORT")
    port = int(sys.argv[1])
    CommerceHandler.store = CommerceStore()
    server = HTTPServer(("127.0.0.1", port), CommerceHandler)
    print(f"Commerce stand-in listening on http://127.0.0.1:{port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
