#!/usr/bin/env bash
# Legacy to FHIR: check what the FHIR stand-in received.
#
# The [[test]] cases prove the client got legacy JSON back. This hook
# proves what Harmony sent upstream, by reading the REQUEST lines
# fhir-server.py wrote to tmp/fhir-server.log. It asserts:
#
#   1. The stand-in received exactly the four POSTs to /baseR4/Patient, in
#      order. The refused GET (and the readiness probe) never reached it.
#   2. Each body is exactly the expected FHIR Patient. Exact equality also
#      proves that no raw legacy key (patient_id, first_name, dob, mrn,
#      gender_code, ...) and no transform context leaked upstream.
#   3. No request carried an Authorization header or a non-JSON body.
#   4. Harmony logged no JOLT transform failure. With fail_on_error = false
#      a failure only shows up as a warning in the log.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
require_tools python3

FHIR_LOG="$TMP_DIR/fhir-server.log"
HARMONY_LOG="$TMP_DIR/harmony.log"
[ -s "$FHIR_LOG" ] || fail "fhir-server.py log is missing or empty: $FHIR_LOG"
[ -s "$HARMONY_LOG" ] || fail "Harmony log is missing or empty: $HARMONY_LOG"

FAILED=0

python3 - "$FHIR_LOG" <<'PY' || FAILED=1
import json
import sys

PROFILE = {"profile": ["http://hl7.org/fhir/StructureDefinition/Patient"]}
V2_0203 = "http://terminology.hl7.org/CodeSystem/v2-0203"


def identifier(system: str, code: str, value: str) -> dict:
    return {"system": system, "value": value,
            "type": {"coding": [{"system": V2_0203, "code": code}]}}


MRN_SYSTEM = "http://hospital.org/mrn"
SSN_SYSTEM = "http://hl7.org/fhir/sid/us-ssn"

expected_bodies = [
    {
        "resourceType": "Patient",
        "id": "12345",
        "meta": PROFILE,
        "identifier": [
            identifier(MRN_SYSTEM, "MR", "MRN-001234"),
            identifier(SSN_SYSTEM, "SS", "123-45-6789"),
        ],
        "name": [{"use": "official", "family": "Smith", "given": ["John", "William"]}],
        "telecom": [
            {"system": "phone", "use": "home", "value": "+1-555-123-4567"},
            {"system": "email", "use": "home", "value": "john.smith@email.com"},
        ],
        "gender": "male",
        "birthDate": "1990-01-15",
        "address": [{
            "use": "home", "type": "physical",
            "line": ["123 Main Street", "Apt 4B"],
            "city": "Boston", "state": "MA", "postalCode": "02101", "country": "USA",
        }],
    },
    {
        "resourceType": "Patient",
        "id": "P-MIN",
        "meta": PROFILE,
        "name": [{"use": "official", "family": "Doe", "given": ["Jane"]}],
    },
    {
        "resourceType": "Patient",
        "id": "P-FEMALE",
        "meta": PROFILE,
        "identifier": [identifier(MRN_SYSTEM, "MR", "MRN-9")],
        "name": [{"use": "official", "family": "Lee", "given": ["Ann"]}],
        "telecom": [{"system": "email", "use": "home", "value": "ann@example.org"}],
        "gender": "female",
    },
    {
        "resourceType": "Patient",
        "id": "P-OTHER",
        "meta": PROFILE,
        "name": [{"use": "official", "family": "Roe"}],
        "gender": "X",
    },
]

requests = []
with open(sys.argv[1], encoding="utf-8") as handle:
    for line in handle:
        if line.startswith("REQUEST "):
            requests.append(json.loads(line[len("REQUEST "):]))

failures = []

received = [(r["method"], r["path"]) for r in requests]
expected_routes = [("POST", "/baseR4/Patient")] * len(expected_bodies)
if received != expected_routes:
    failures.append(f"stand-in received {received}, expected {expected_routes}")
else:
    print(f"PASS: stand-in received exactly {len(expected_bodies)} POST /baseR4/Patient requests")

for index, (request, expected) in enumerate(zip(requests, expected_bodies), start=1):
    label = f"request {index} ({expected['id']})"
    if request["body"] != expected:
        failures.append(
            f"{label} body differs.\n  got:      {json.dumps(request['body'], sort_keys=True)}"
            f"\n  expected: {json.dumps(expected, sort_keys=True)}")
    else:
        print(f"PASS: {label} carried the expected FHIR Patient")
    if "json" not in (request["content_type"] or ""):
        failures.append(f"{label} Content-Type was {request['content_type']!r}, expected JSON")
    if request["authorization"]:
        failures.append(f"{label} carried Authorization {request['authorization']}, expected none")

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
