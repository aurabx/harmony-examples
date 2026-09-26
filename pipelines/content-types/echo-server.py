#!/usr/bin/env python3
"""
Minimal HTTP echo backend for the content-types test suite.

Accepts any GET or POST at any path. Responds with a JSON body echoing the
request's Content-Type header, method, and path. The response includes
distinctive markers ("echo": "content-types") the test.toml asserts against.

/health returns 200 with a simple readiness payload so htest can wait on
the service before Harmony starts.

Usage: echo-server.py <port>
"""

import json
import sys
from http.server import HTTPServer, BaseHTTPRequestHandler


class EchoHandler(BaseHTTPRequestHandler):
    def _echo(self, method: str) -> None:
        if self.path == "/health":
            body = json.dumps({"status": "healthy", "service": "content-types-echo"})
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body.encode())
            return

        content_length = int(self.headers.get("Content-Length", 0) or 0)
        raw_body = self.rfile.read(content_length) if content_length > 0 else b""

        payload = {
            "echo": "content-types",
            "method": method,
            "path": self.path,
            "content_type": self.headers.get("Content-Type", ""),
            "body_size": len(raw_body),
        }
        body = json.dumps(payload)
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("X-Echo-Content-Type", self.headers.get("Content-Type", ""))
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body.encode())

    def do_GET(self):
        self._echo("GET")

    def do_POST(self):
        self._echo("POST")

    def log_message(self, fmt, *args):
        # Prefix with [ECHO] so the log is easy to grep in tmp/harmony.log
        # tails alongside Harmony's own output.
        sys.stderr.write("[ECHO] " + (fmt % args) + "\n")


def main() -> None:
    if len(sys.argv) != 2:
        sys.stderr.write("Usage: echo-server.py <port>\n")
        sys.exit(2)
    port = int(sys.argv[1])
    httpd = HTTPServer(("127.0.0.1", port), EchoHandler)
    sys.stderr.write(f"[ECHO] Listening on 127.0.0.1:{port}\n")
    sys.stderr.flush()
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        httpd.server_close()


if __name__ == "__main__":
    main()
