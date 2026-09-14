#!/bin/bash
# JMIX backend integration tests
# Tests the POST → GET manifest → GET envelope → query-by-study-uid flow
set -e

HARMONY_PORT=8085
MOCK_PORT=9999
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }

# Test 1: POST envelope
echo "Test 1: POST JMIX envelope"
RESPONSE=$(curl -s -w "\n%{http_code}" -X POST \
    -H "Content-Type: application/zip" \
    --data-binary "@$TMP_DIR/test-envelope.zip" \
    "http://127.0.0.1:$HARMONY_PORT/jmix/api/jmix")
HTTP_CODE=$(echo "$RESPONSE" | tail -n1)
BODY=$(echo "$RESPONSE" | sed '$d')

if [ "$HTTP_CODE" = "201" ] || [ "$HTTP_CODE" = "200" ]; then
    pass "POST returned HTTP $HTTP_CODE"
    UPLOADED_ID=$(echo "$BODY" | python3 -c "import sys,json; print(json.load(sys.stdin).get('id',''))" 2>/dev/null || echo "")
else
    fail "POST returned HTTP $HTTP_CODE (expected 201)"
fi

# Test 2: GET manifest
if [ -n "$UPLOADED_ID" ]; then
    echo "Test 2: GET envelope manifest"
    HTTP_CODE=$(curl -s -w "%{http_code}" -o /dev/null \
        "http://127.0.0.1:$HARMONY_PORT/jmix/api/jmix/$UPLOADED_ID/manifest")
    [ "$HTTP_CODE" = "200" ] && pass "GET manifest returned 200" || fail "GET manifest returned $HTTP_CODE"
fi

# Test 3: GET full envelope (ZIP)
if [ -n "$UPLOADED_ID" ]; then
    echo "Test 3: GET full envelope as ZIP"
    DOWNLOAD="$TMP_DIR/downloaded.zip"
    HTTP_CODE=$(curl -s -w "%{http_code}" -o "$DOWNLOAD" \
        -H "Accept: application/zip" \
        "http://127.0.0.1:$HARMONY_PORT/jmix/api/jmix/$UPLOADED_ID")
    if [ "$HTTP_CODE" = "200" ] && [ -s "$DOWNLOAD" ]; then
        pass "GET envelope returned 200 with non-empty body"
    else
        fail "GET envelope returned $HTTP_CODE or empty body"
    fi
fi

# Test 4: Query by study UID
echo "Test 4: GET by studyInstanceUid"
QUERY="$TMP_DIR/query-result.zip"
HTTP_CODE=$(curl -s -w "%{http_code}" -o "$QUERY" \
    "http://127.0.0.1:$HARMONY_PORT/jmix/api/jmix?studyInstanceUid=1.2.3.4.5.test")
[ "$HTTP_CODE" = "200" ] && pass "Query by studyInstanceUid returned 200" || fail "Query returned $HTTP_CODE"

echo ""
echo "Results: $PASS passed, $FAIL failed"
[ $FAIL -eq 0 ]
