#!/usr/bin/env python3
"""Local HTTP backend for the http-internal example.

Answers every request with a JSON echo of what it received, so a client can
tell a proxied response from one Harmony produced itself:

  {"server": "http-internal-backend", "method": ..., "path": ..., "body": ...}

GET /health is the readiness probe. It is answered but not logged.

Every other request is appended to REQUEST_LOG as one line:
  REQUEST {"method": ..., "path": ..., "body": <text or null>}
The log is truncated at startup so it only holds requests from this run.
The htest hook reads it to prove which requests Harmony forwarded.

Usage: backend.py PORT REQUEST_LOG
"""

from __future__ import annotations

import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SERVER_NAME = "http-internal-backend"


class EchoHandler(BaseHTTPRequestHandler):
    # Set once at startup, before the server accepts connections.
    request_log_path: str = ""
    request_log_lock = threading.Lock()

    def _read_body(self) -> str | None:
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0:
            return None
        return self.rfile.read(length).decode("utf-8", errors="replace")

    def _record(self, body: str | None) -> None:
        entry = {"method": self.command, "path": self.path, "body": body}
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
        self._send_json(
            200,
            {"server": SERVER_NAME, "method": self.command, "path": self.path, "body": body},
        )

    # Every method is handled and logged. If Harmony ever forwarded a method
    # its policy should block, the log records it instead of a silent 501.
    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = do_OPTIONS = _handle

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
    EchoHandler.request_log_path = request_log_path
    server = ThreadingHTTPServer(("127.0.0.1", port), EchoHandler)
    print(f"{SERVER_NAME} listening on 127.0.0.1:{port}, logging to {request_log_path}")
    server.serve_forever()
