#!/usr/bin/env bash
# soap-to-json: create the RSA key pairs the JWT tests need.
#
# The committed pipeline validates RS256 tokens against ./tmp/jwt_public.pem,
# and jwt_auth panics on the first request if that file is missing. This
# hook runs before Harmony starts and writes:
#
#   tmp/jwt_private.pem        signs the valid test tokens
#   tmp/jwt_public.pem         the key Harmony verifies with
#   tmp/jwt_other_private.pem  a second key, for the bad-signature case
#
# Keys are generated fresh on every run, so no signing key is committed and
# every token hooks/tests.sh mints is only valid for this run. The files are
# replaced, not appended to, so re-running the hook is safe.
set -uo pipefail

source "$HTEST_LIB"

[ -n "${TMP_DIR:-}" ] || fail "TMP_DIR is not set. Run this hook through htest."
require_tools openssl

generate_key_pair() {
    local private_key="$1"
    rm -f "$private_key"
    if ! openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$private_key" 2>/dev/null; then
        fail "openssl could not generate an RSA key at $private_key"
    fi
}

generate_key_pair "$TMP_DIR/jwt_private.pem"
generate_key_pair "$TMP_DIR/jwt_other_private.pem"

rm -f "$TMP_DIR/jwt_public.pem"
if ! openssl pkey -in "$TMP_DIR/jwt_private.pem" -pubout -out "$TMP_DIR/jwt_public.pem" 2>/dev/null; then
    fail "openssl could not write the public key to $TMP_DIR/jwt_public.pem"
fi

pass "wrote RS256 key pairs to $TMP_DIR"
