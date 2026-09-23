#!/usr/bin/env bash
# Webhook to FHIR assertions on what the FHIR target received.
#
# The [[test]] cases in test.toml POST one webhook fixture per route. The
# fhir_server target is htest's webhook mock, which records every forwarded
# JSON body. Harmony forwards to the target synchronously, so the recordings
# are complete by the time this hook runs.
#
# Each transform runs with fail_on_error = false. A broken spec would forward
# the raw webhook body and the client would still see 200. This hook proves
# each spec ran: it finds each forwarded resource by identifier and checks
# the mapped FHIR fields, and it checks that no raw webhook keys remain.
set -uo pipefail

source "$HTEST_LIB"

MOCK_URL="http://127.0.0.1:12101/_htest/received"

require_tools curl python3

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."

RECEIVED="$TMP_DIR/fhir_received.json"
if ! curl -sS -f -o "$RECEIVED" "$MOCK_URL" 2>"$TMP_DIR/fhir_received.err"; then
    fail "Could not read $MOCK_URL (see tmp/fhir_received.err)"
fi

python3 - "$RECEIVED" <<'PY'
import json
import sys

RAW_WEBHOOK_KEYS = {
    "event", "event_type", "data", "timestamp",
    "full_name", "first_name", "last_name", "email", "phone", "dob",
    "patient_id", "practitioner_id", "start_time", "end_time", "duration", "type",
    "test_code", "test_name", "value", "unit", "lab_id", "collected_at",
}

with open(sys.argv[1], encoding="utf-8") as handle:
    received = json.load(handle)

failures = []


def check(label, condition):
    if condition:
        print(f"PASS: {label}")
    else:
        print(f"FAIL: {label}", file=sys.stderr)
        failures.append(label)


def find_by_identifier(value):
    """Return the forwarded body whose identifier[0].value equals value, or None."""
    for body in received:
        if not isinstance(body, dict):
            continue
        identifiers = body.get("identifier")
        if isinstance(identifiers, list) and identifiers and isinstance(identifiers[0], dict):
            if identifiers[0].get("value") == value:
                return body
    return None


def dig(body, *path):
    """Follow dict keys and list indexes; return None if any step is missing."""
    current = body
    for step in path:
        if isinstance(step, int):
            if not isinstance(current, list) or len(current) <= step:
                return None
        elif not isinstance(current, dict) or step not in current:
            return None
        current = current[step]
    return current


def telecom_values(body, system):
    return [t.get("value") for t in body.get("telecom", []) if isinstance(t, dict) and t.get("system") == system]


check(f"FHIR target received 4 bodies (got {len(received)})", len(received) == 4)
for index, body in enumerate(received):
    leftover = sorted(RAW_WEBHOOK_KEYS & set(body)) if isinstance(body, dict) else ["<not an object>"]
    check(f"body {index} has no raw webhook keys (found {leftover})", not leftover)

patient = find_by_identifier("wp-test-42")
check("Patient wp-test-42 was forwarded", patient is not None)
if patient is not None:
    check("wp-test-42 resourceType is Patient", patient.get("resourceType") == "Patient")
    check("wp-test-42 identifier system is set",
          dig(patient, "identifier", 0, "system") == "http://webhook.source/patient-id")
    check("wp-test-42 full_name maps to name[0].text",
          dig(patient, "name", 0, "text") == "John Smith")
    check("wp-test-42 email maps to telecom",
          telecom_values(patient, "email") == ["john@example.com"])

patient = find_by_identifier("ext-12345")
check("Patient ext-12345 was forwarded", patient is not None)
if patient is not None:
    check("ext-12345 resourceType is Patient", patient.get("resourceType") == "Patient")
    check("ext-12345 first_name maps to name[0].given",
          dig(patient, "name", 0, "given") == ["Jane"])
    check("ext-12345 last_name maps to name[0].family",
          dig(patient, "name", 0, "family") == "Citizen")
    check("ext-12345 email maps to telecom",
          telecom_values(patient, "email") == ["jane.citizen@example.com"])
    check("ext-12345 phone maps to telecom",
          telecom_values(patient, "phone") == ["+1-555-123-4567"])
    check("ext-12345 dob maps to birthDate", patient.get("birthDate") == "1990-01-15")

appointment = find_by_identifier("apt-67890")
check("Appointment apt-67890 was forwarded", appointment is not None)
if appointment is not None:
    check("apt-67890 resourceType is Appointment", appointment.get("resourceType") == "Appointment")
    references = [dig(p, "actor", "reference") for p in appointment.get("participant", [])]
    check(f"apt-67890 participants reference the patient and practitioner (got {references})",
          references == ["Patient/12345", "Practitioner/dr-001"])
    check("apt-67890 start_time maps to start", appointment.get("start") == "2024-01-20T09:00:00Z")

observation = find_by_identifier("lab-99999")
check("Observation lab-99999 was forwarded", observation is not None)
if observation is not None:
    check("lab-99999 resourceType is Observation", observation.get("resourceType") == "Observation")
    check("lab-99999 test_code maps to code.coding[0].code",
          dig(observation, "code", "coding", 0, "code") == "2339-0")
    check("lab-99999 value maps to valueQuantity.value",
          dig(observation, "valueQuantity", "value") == 95)
    check("lab-99999 patient_id maps to subject.reference",
          dig(observation, "subject", "reference") == "Patient/12345")

sys.exit(1 if failures else 0)
PY
