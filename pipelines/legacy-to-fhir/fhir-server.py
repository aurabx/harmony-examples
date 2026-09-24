#!/usr/bin/env python3
"""Local FHIR R4 stand-in for the Legacy HTTP to FHIR example.

Copied from pipelines/fhir/fhir-server.py. This copy also rejects a Patient
whose gender is not a FHIR AdministrativeGender code, the way a real FHIR
server does, so the example can show an OperationOutcome mapped back to
the legacy error format.

Serves a small in-memory subset of the FHIR REST API so the example can run
and be tested without a public FHIR server:

  GET  {base}/metadata         CapabilityStatement
  GET  {base}/{type}           searchset Bundle of stored resources
  GET  {base}/{type}/{id}      one resource, or 404 OperationOutcome
  POST {base}/{type}           create; assigns id and meta, returns 201
  GET  /health                 readiness probe (not logged)

The store starts with one Patient (id "seed-patient") so reads and searches
have a known result regardless of test order.

Every FHIR request is printed to stdout as one line:
  REQUEST {"method": ..., "path": ..., "query": ..., "authorization": ...,
           "content_type": ..., "body": <parsed JSON, raw text, or null>}
The htest hook reads these lines to prove what Harmony forwarded.

Usage: fhir-server.py PORT [BASE_PATH]   (BASE_PATH defaults to /baseR4)
"""

from __future__ import annotations

import json
import sys
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import urlparse

FHIR_JSON = "application/fhir+json"
ADMINISTRATIVE_GENDER = {"male", "female", "other", "unknown"}

SEED_PATIENT = {
    "resourceType": "Patient",
    "id": "seed-patient",
    "meta": {"versionId": "1", "lastUpdated": "2026-01-01T00:00:00Z"},
    "name": [{"use": "official", "family": "Chalmers", "given": ["Peter", "James"]}],
    "gender": "male",
    "birthDate": "1974-12-25",
}


def operation_outcome(code: str, diagnostics: str) -> dict:
    return {
        "resourceType": "OperationOutcome",
        "issue": [{"severity": "error", "code": code, "diagnostics": diagnostics}],
    }


class FhirStore:
    """In-memory resources keyed by (resourceType, id). Ids are sequential so
    a test run always produces the same ids."""

    def __init__(self) -> None:
        self._resources: dict[tuple[str, str], dict] = {}
        self._next_id = 1
        self.put(dict(SEED_PATIENT))

    def put(self, resource: dict) -> None:
        self._resources[(resource["resourceType"], resource["id"])] = resource

    def create(self, resource: dict) -> dict:
        created = dict(resource)
        created["id"] = f"standin-{self._next_id}"
        self._next_id += 1
        created["meta"] = {
            "versionId": "1",
            "lastUpdated": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        }
        self.put(created)
        return created

    def read(self, resource_type: str, resource_id: str) -> dict | None:
        return self._resources.get((resource_type, resource_id))

    def search(self, resource_type: str) -> list[dict]:
        return [r for (t, _), r in self._resources.items() if t == resource_type]


class FhirHandler(BaseHTTPRequestHandler):
    store: FhirStore
    base_path: str

    # --- helpers -----------------------------------------------------------

    def _read_body(self) -> bytes:
        length = int(self.headers.get("Content-Length", 0) or 0)
        return self.rfile.read(length) if length else b""

    def _log_request(self, raw_body: bytes) -> None:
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
            # Every Authorization header, in arrival order, so a hook can
            # tell a replaced credential from an added one.
            "authorization": self.headers.get_all("Authorization") or [],
            "content_type": self.headers.get("Content-Type"),
            "body": body,
        }
        print("REQUEST " + json.dumps(entry, sort_keys=True), flush=True)

    def _send(self, status: int, payload: dict, headers: dict | None = None) -> None:
        data = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", FHIR_JSON)
        self.send_header("Content-Length", str(len(data)))
        for name, value in (headers or {}).items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(data)

    def _fhir_segments(self) -> list[str] | None:
        """Path segments after the base path, or None when the request is
        outside the base path."""
        path = urlparse(self.path).path
        if path != self.base_path and not path.startswith(self.base_path + "/"):
            return None
        rest = path[len(self.base_path):].strip("/")
        return [s for s in rest.split("/") if s]

    # --- verbs -------------------------------------------------------------

    def do_GET(self) -> None:
        if urlparse(self.path).path == "/health":
            self._send(200, {"status": "ok"})
            return

        self._log_request(self._read_body())
        segments = self._fhir_segments()
        if segments is None or not segments:
            self._send(404, operation_outcome("not-found", f"No FHIR route for {self.path}"))
        elif segments == ["metadata"]:
            self._send(200, {
                "resourceType": "CapabilityStatement",
                "status": "active",
                "kind": "instance",
                "fhirVersion": "4.0.1",
                "format": ["json"],
            })
        elif len(segments) == 1:
            matches = self.store.search(segments[0])
            self._send(200, {
                "resourceType": "Bundle",
                "type": "searchset",
                "total": len(matches),
                "entry": [
                    {"fullUrl": f"{self.base_path}/{r['resourceType']}/{r['id']}", "resource": r}
                    for r in matches
                ],
            })
        elif len(segments) == 2:
            resource = self.store.read(segments[0], segments[1])
            if resource is None:
                self._send(404, operation_outcome(
                    "not-found", f"{segments[0]}/{segments[1]} is not known"))
            else:
                self._send(200, resource)
        else:
            self._send(404, operation_outcome("not-found", f"No FHIR route for {self.path}"))

    def do_POST(self) -> None:
        raw_body = self._read_body()
        self._log_request(raw_body)
        segments = self._fhir_segments()
        if segments is None or len(segments) != 1:
            self._send(404, operation_outcome("not-found", f"No FHIR create route for {self.path}"))
            return

        resource_type = segments[0]
        try:
            resource = json.loads(raw_body)
        except json.JSONDecodeError as exc:
            self._send(400, operation_outcome("structure", f"Body is not JSON: {exc}"))
            return
        if not isinstance(resource, dict) or resource.get("resourceType") != resource_type:
            found = resource.get("resourceType") if isinstance(resource, dict) else type(resource).__name__
            self._send(400, operation_outcome(
                "invalid", f"Expected a {resource_type} resource, got {found!r}"))
            return

        gender = resource.get("gender")
        if resource_type == "Patient" and gender is not None and gender not in ADMINISTRATIVE_GENDER:
            self._send(400, operation_outcome(
                "code-invalid",
                f"Patient.gender {gender!r} is not one of {sorted(ADMINISTRATIVE_GENDER)}"))
            return

        created = self.store.create(resource)
        location = f"{self.base_path}/{resource_type}/{created['id']}/_history/1"
        self._send(201, created, {"Location": location})

    def log_message(self, format: str, *args: object) -> None:
        # The REQUEST lines above carry the useful detail; keep the default
        # access log too so failed routes are visible in the service log.
        print(f"[ACCESS] {format % args}", flush=True)


def main() -> None:
    if len(sys.argv) not in (2, 3):
        sys.exit("usage: fhir-server.py PORT [BASE_PATH]")
    port = int(sys.argv[1])
    base_path = "/" + (sys.argv[2] if len(sys.argv) == 3 else "/baseR4").strip("/")

    FhirHandler.store = FhirStore()
    FhirHandler.base_path = base_path
    server = HTTPServer(("127.0.0.1", port), FhirHandler)
    print(f"FHIR stand-in listening on http://127.0.0.1:{port}{base_path}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
