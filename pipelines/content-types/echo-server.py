#!/usr/bin/env python3
"""
Minimal HTTP echo backend for the content-types test suite.

Accepts any GET or POST at any path. Responds with a JSON body echoing the
request's Content-Type header, method, and path. The response includes
distinctive markers ("echo": "content-types") the test.toml asserts against.

/health returns 200 with a simple readiness payload so htest can wait on
the service before Harmony starts.

GET paths ending in /xml-report, /text-report, /html-report or /bad-json-report
return a real application/xml, text/plain, text/html or JSON-labelled HTML body. They let the tests assert that
non-JSON response bodies reach the client intact.

Usage: echo-server.py <port>
"""

import json
import sys
from http.server import HTTPServer, BaseHTTPRequestHandler


# Non-JSON responses keyed by the final path segment.
NON_JSON_REPORTS = {
    "xml-report": (
        "application/xml",
        "<report><kind>content-types-xml</kind></report>",
    ),
    "text-report": ("text/plain", "content-types-text-report"),
    # Claims to be JSON but is an HTML error page, as a failing upstream gateway sends.
    "bad-json-report": ("application/json", "<html>502 Bad Gateway</html>"),
    "html-report": (
        "text/html",
        "<html><body>content-types-html-report</body></html>",
    ),
}


class EchoHandler(BaseHTTPRequestHandler):
    def _send_non_json_report(self, content_type: str, body: str) -> None:
        payload = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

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
        report = NON_JSON_REPORTS.get(self.path.split("?")[0].rstrip("/").rsplit("/", 1)[-1])
        if report is not None:
            self._send_non_json_report(*report)
            return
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
