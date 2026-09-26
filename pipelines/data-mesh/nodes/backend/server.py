#!/usr/bin/env python3
"""
Simple HTTP server for testing mesh networking.
Returns JSON responses with request details for verification.

Usage: server.py PORT REQUEST_LOG

PORT         TCP port to listen on (127.0.0.1 only).
REQUEST_LOG  File that receives one "METHOD PATH authorization_headers=N"
             line per request, where N counts the Authorization headers
             the backend received. It is
             truncated at startup so each run starts from an empty log. The
             htest hook reads it to prove which requests reached the backend.
"""

import json
import http.server
import socketserver
import sys
import threading
from datetime import datetime
from urllib.parse import urlparse, parse_qs


class MeshTestHandler(http.server.BaseHTTPRequestHandler):
    """Handle HTTP requests and return JSON with request details."""

    # Set once at startup, before the server accepts connections.
    request_log_path: str = ""
    request_log_lock = threading.Lock()

    def _record_request(self):
        """Append one line per request so tests can see what reached the backend."""
        with self.request_log_lock:
            with open(self.request_log_path, "a", encoding="utf-8") as log:
                auth_count = len(self.headers.get_all("Authorization") or [])
                log.write(f"{self.command} {self.path} authorization_headers={auth_count}\n")

    def _send_json_response(self, status: int, data: dict):
        """Send a JSON response."""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(data, indent=2).encode())

    def _build_response(self) -> dict:
        """Build response with request details."""
        parsed = urlparse(self.path)
        return {
            "status": "ok",
            "server": "python-backend",
            "timestamp": datetime.utcnow().isoformat() + "Z",
            "request": {
                "method": self.command,
                "path": parsed.path,
                "query": parse_qs(parsed.query),
                "headers": dict(self.headers),
            },
            "message": "Request successfully routed through mesh!",
        }

    def do_GET(self):
        """Handle GET requests."""
        if self.path == "/health":
            # Readiness probes hit /health directly. They are not mesh traffic,
            # so they stay out of the request log.
            self._send_json_response(200, {"status": "healthy"})
            return

        self._record_request()
        response = self._build_response()
        self._send_json_response(200, response)

    def do_POST(self):
        """Handle POST requests."""
        self._record_request()
        content_length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(content_length).decode("utf-8") if content_length > 0 else ""

        response = self._build_response()

        # Try to parse body as JSON
        try:
            response["request"]["body"] = json.loads(body) if body else None
        except json.JSONDecodeError:
            response["request"]["body"] = body if body else None

        self._send_json_response(200, response)

    def do_PUT(self):
        """Handle PUT requests."""
        self.do_POST()

    def do_DELETE(self):
        """Handle DELETE requests."""
        self._record_request()
        response = self._build_response()
        self._send_json_response(200, response)

    def log_message(self, format, *args):
        """Override to add timestamp to logs."""
        print(f"[{datetime.utcnow().isoformat()}] {args[0]}")


def parse_args(argv: list) -> tuple:
    """Return (port, request_log_path) or exit with a usage error."""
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

    # Truncate so the log only holds requests from this run.
    open(request_log_path, "w", encoding="utf-8").close()
    MeshTestHandler.request_log_path = request_log_path

    socketserver.TCPServer.allow_reuse_address = True
    with socketserver.TCPServer(("127.0.0.1", port), MeshTestHandler) as httpd:
        print(f"Python backend server running on port {port}")
        print(f"Request log: {request_log_path}")
        print("Endpoints:")
        print("  GET  /health     - Health check")
        print("  GET  /api/*      - Echo request details")
        print("  POST /api/*      - Echo request details with body")
        httpd.serve_forever()
