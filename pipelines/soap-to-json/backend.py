#!/usr/bin/env python3
"""Local JSON backend for the soap-to-json example.

Stands in for the REST service that receives the converted order. Every
request is answered with a JSON echo, so a client can tell a proxied
response from one Harmony produced itself:

  {"server": "soap-to-json-backend", "method": ..., "path": ...,
   "received": <parsed JSON body, or the raw text if it is not JSON>}

GET /health is the readiness probe. It is answered but not logged.

Every other request is appended to REQUEST_LOG as one line:
  REQUEST {"method": ..., "path": ..., "content_type": ...,
           "has_authorization": <bool>, "body": <text or null>}
Only the presence of an Authorization header is recorded, never its value,
so a token that leaks through Harmony is detected without being written to
disk. The log is truncated at startup so it only holds requests from this
run. The htest hook reads it to prove what Harmony forwarded.

Usage: backend.py PORT REQUEST_LOG
"""

from __future__ import annotations

import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SERVER_NAME = "soap-to-json-backend"


class OrderBackendHandler(BaseHTTPRequestHandler):
    # Set once at startup, before the server accepts connections.
    request_log_path: str = ""
    request_log_lock = threading.Lock()

    def _read_body(self) -> str | None:
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0:
            return None
        return self.rfile.read(length).decode("utf-8", errors="replace")

    def _record(self, body: str | None) -> None:
        entry = {
            "method": self.command,
            "path": self.path,
            "content_type": self.headers.get("Content-Type"),
            "has_authorization": self.headers.get("Authorization") is not None,
            "body": body,
        }
        with self.request_log_lock:
            with open(self.request_log_path, "a", encoding="utf-8") as log:
                log.write("REQUEST " + json.dumps(entry) + "\n")

    def _send_json(self, status: int, payload: dict) -> None:
        data = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _handle(self) -> None:
        if self.command == "GET" and self.path == "/health":
            self._send_json(200, {"status": "healthy"})
            return
        body = self._read_body()
        self._record(body)
        received: object = None
        if body is not None:
            try:
                received = json.loads(body)
            except json.JSONDecodeError:
                received = body
        self._send_json(
            200,
            {"server": SERVER_NAME, "method": self.command, "path": self.path, "received": received},
        )

    # Every method is handled and logged, so an unexpected forward shows up
    # in the log instead of as a silent 501.
    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = _handle

    def log_message(self, format: str, *args: object) -> None:
        print(f"{self.address_string()} {format % args}")


def parse_args(argv: list[str]) -> tuple[int, str]:
    if len(argv) != 3:
        sys.exit(f"usage: {argv[0]} PORT REQUEST_LOG")
    try:
        port = int(argv[1])
    except ValueError:
        sys.exit(f"PORT must be an integer, got {argv[1]!r}")
    if not 1 <= port <= 65535:
        sys.exit(f"PORT must be between 1 and 65535, got {port}")
    return port, argv[2]


if __name__ == "__main__":
    port, request_log_path = parse_args(sys.argv)
    open(request_log_path, "w", encoding="utf-8").close()
    OrderBackendHandler.request_log_path = request_log_path
    server = ThreadingHTTPServer(("127.0.0.1", port), OrderBackendHandler)
    print(f"{SERVER_NAME} listening on 127.0.0.1:{port}, logging to {request_log_path}")
    server.serve_forever()
