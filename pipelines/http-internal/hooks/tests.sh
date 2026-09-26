#!/usr/bin/env bash
# http-internal: prove what the backend received, then exercise the rate limit.
#
# The [[test]] cases prove what the client got back. This hook reads the
# REQUEST lines backend.py wrote to tmp/backend-requests.log and asserts:
#
#   1. Only the allowed [[test]] requests reached the backend, in order, with
#      the expected method, path and body. The blocked path and blocked
#      method requests never left Harmony.
#   2. The PATCH request was denied by the method_filter policy rule. The
#      http service routes PATCH, so the 405 must come from the policy and
#      the Harmony log must name that rule.
#   3. The rate limit admits exactly max_requests requests per client in the
#      window and answers the next one with 429. The limiter counts every
#      request the policy evaluates, including the denied [[test]] requests,
#      so the remaining budget is max_requests minus the [[test]] requests
#      that reach the policy. The http service routes every standard method,
#      so every [[test]] request, including the denied PATCH, reaches the
#      policy and uses one token. The Harmony readiness probe is a TCP
#      connect, so it sends no HTTP request and uses none of the budget.
#   4. The request answered with 429 never reached the backend.
#
# max_requests and window_seconds are read from the committed pipeline file,
# so this hook follows the example config if the limit changes.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
[ -n "${PIPELINE_DIR:-}" ] || fail "PIPELINE_DIR is not set. Run this hook through htest."
require_tools python3

BACKEND_LOG="$TMP_DIR/backend-requests.log"
HARMONY_LOG="$TMP_DIR/harmony.log"
[ -f "$BACKEND_LOG" ] || fail "backend.py request log is missing: $BACKEND_LOG"
[ -s "$HARMONY_LOG" ] || fail "Harmony log is missing or empty: $HARMONY_LOG"

python3 - "$PIPELINE_DIR" "$BACKEND_LOG" "$HARMONY_LOG" <<'PY'
import json
import re
import sys
import time
import urllib.error
import urllib.request

try:
    import tomllib
except ModuleNotFoundError:
    print("FAIL: python3 3.11 or newer is required (tomllib)", file=sys.stderr)
    sys.exit(1)

pipeline_dir, log_path, harmony_log_path = sys.argv[1], sys.argv[2], sys.argv[3]
HARMONY = "http://127.0.0.1:13700"
BACKEND_MARKER = "http-internal-backend"

# The allowed [[test]] cases in test.toml, in file order. JSON bodies are
# compared parsed, so a change in whitespace or key order is not a failure.
ALLOWED_TEST_REQUESTS = [
    ("GET", "/api/items", None),
    ("DELETE", "/api/items/1", None),
]


def parse_body(body: str | None) -> object:
    if body is None:
        return None
    try:
        return json.loads(body)
    except json.JSONDecodeError:
        return body


def received() -> list[tuple[str, str, object]]:
    rows = []
    with open(log_path, encoding="utf-8") as handle:
        for line in handle:
            if line.startswith("REQUEST "):
                entry = json.loads(line[len("REQUEST "):])
                rows.append((entry["method"], entry["path"], parse_body(entry["body"])))
    return rows


def get(path: str) -> tuple[int, str]:
    try:
        with urllib.request.urlopen(HARMONY + path, timeout=10) as response:
            return response.status, response.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode("utf-8", errors="replace")


failures: list[str] = []

# 1. Only the allowed [[test]] requests were forwarded.
before = received()
if before != ALLOWED_TEST_REQUESTS:
    failures.append(f"backend received {before}, expected {ALLOWED_TEST_REQUESTS}")
else:
    print(f"PASS: backend received only the {len(before)} allowed requests; "
          "blocked path and blocked method requests were not forwarded")

# 2. The method policy denied PATCH. The log is coloured, so strip ANSI
# escapes before matching.
ANSI = re.compile(r"\x1b\[[0-9;]*m")
with open(harmony_log_path, encoding="utf-8", errors="replace") as handle:
    harmony_log = ANSI.sub("", handle.read())
with open(f"{pipeline_dir}/pipelines/http-internal.toml", "rb") as handle:
    method_rule_name = tomllib.load(handle)["rules"]["method_filter"]["name"]
evaluated = "Method rule evaluation: method=PATCH, matches=false, mode=allow"
denied = f"Request DENIED by rule '{method_rule_name}' (type: method)"
if evaluated not in harmony_log or denied not in harmony_log:
    failures.append(
        f"Harmony log {harmony_log_path} does not show the method_filter rule "
        f"denying PATCH; expected lines containing {evaluated!r} and {denied!r}"
    )
else:
    print(f"PASS: the '{method_rule_name}' policy rule denied PATCH")

# 3. Rate limit.
# The http service routes every standard method, so each of these reaches
# the policy and uses one rate-limit token, whether it is allowed or denied.
# TRACE and CONNECT are not routed.
ROUTED_METHODS = {"GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"}
with open(f"{pipeline_dir}/test.toml", "rb") as handle:
    test_cases = tomllib.load(handle).get("test", [])
test_case_count = sum(
    1 for case in test_cases
    if case["request"].get("method", "GET").upper() in ROUTED_METHODS
)
with open(f"{pipeline_dir}/pipelines/http-internal.toml", "rb") as handle:
    limit = tomllib.load(handle)["rules"]["rate_limit"]["options"]
max_requests = int(limit["max_requests"])
window_seconds = int(limit["window_seconds"])

budget = max_requests - test_case_count
if budget < 1:
    failures.append(f"rate limit {max_requests} leaves no budget after {test_case_count} routed [[test]] requests")
else:
    started = time.monotonic()
    admitted: list[tuple[str, str, object]] = []
    for index in range(1, budget + 1):
        path = f"/api/rate-limit/{index}"
        status, body = get(path)
        if status != 200 or BACKEND_MARKER not in body:
            failures.append(f"request {index}/{budget} to {path} got {status}, expected 200 from the backend")
            break
        admitted.append(("GET", path, None))
    else:
        status, body = get("/api/rate-limit/over")
        elapsed = time.monotonic() - started
        if status != 429:
            failures.append(
                f"request {max_requests + 1} in the window got {status}, expected 429 "
                f"(hook took {elapsed:.1f}s of a {window_seconds}s window)"
            )
        elif BACKEND_MARKER in body:
            failures.append("the 429 response carried the backend's body")
        else:
            print(f"PASS: {max_requests} requests admitted in the window, request {max_requests + 1} got 429")

    # 4. The 429 request never reached the backend.
    after = received()
    expected = ALLOWED_TEST_REQUESTS + admitted
    if after != expected:
        unexpected = [row for row in after if row not in expected]
        missing = [row for row in expected if row not in after]
        failures.append(
            f"backend log after the rate-limit run differs from expected; "
            f"unexpected rows: {unexpected}; missing rows: {missing}"
        )
    elif not failures:
        print(f"PASS: backend received the {len(admitted)} admitted requests and not the rate-limited one")

for message in failures:
    print(f"FAIL: {message}", file=sys.stderr)
sys.exit(1 if failures else 0)
PY
