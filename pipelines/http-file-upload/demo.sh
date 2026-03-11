#!/bin/bash
# HTTP File Upload Demo Script
# Starts Harmony with a file upload endpoint and demonstrates uploading a file to local storage

set -e

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

# Configuration
HARMONY_PORT=8080
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP_DIR="$SCRIPT_DIR/tmp"
UPLOADS_DIR="$TMP_DIR/uploads"
export TMP_DIR

echo -e "${BLUE}=== HTTP File Upload Demo ===${NC}"
echo "This script demonstrates Harmony's HTTP file upload to local storage"
echo ""

# Check for required tools
echo -e "${YELLOW}Checking prerequisites...${NC}"
if ! command -v curl &> /dev/null; then
    echo -e "${RED}Error: curl not found. Please install curl.${NC}"
    exit 1
fi

if ! command -v harmony &> /dev/null; then
    echo -e "${RED}Error: harmony not found. Please install Harmony.${NC}"
    exit 1
fi

echo -e "${GREEN}✓ All prerequisites found${NC}"
echo ""

# Setup directories
echo -e "${YELLOW}Setting up test environment...${NC}"
rm -rf "$UPLOADS_DIR"
mkdir -p "$UPLOADS_DIR/files"
mkdir -p "$TMP_DIR"
echo -e "${GREEN}✓ Test environment ready${NC}"
echo ""

# Create a test file
TEST_FILE="$TMP_DIR/test_upload.txt"
echo "This is a test file content for upload demo." > "$TEST_FILE"
echo -e "${GREEN}✓ Created test file: $TEST_FILE${NC}"
echo ""

# Cleanup function
cleanup() {
    echo ""
    echo -e "${YELLOW}Cleaning up...${NC}"

    if [ ! -z "$HARMONY_PID" ] && kill -0 $HARMONY_PID 2>/dev/null; then
        echo "  Stopping Harmony (PID: $HARMONY_PID)..."
        kill $HARMONY_PID
        wait $HARMONY_PID 2>/dev/null || true
    fi

    rm -f "$TEST_FILE"

    echo -e "${GREEN}✓ Cleanup complete${NC}"
}

trap cleanup EXIT INT TERM

# Start Harmony in background (run from SCRIPT_DIR so relative paths in config resolve correctly)
echo -e "${YELLOW}Starting Harmony on port $HARMONY_PORT...${NC}"
cd "$SCRIPT_DIR"
harmony --config ./config.toml > "$TMP_DIR/harmony.log" 2>&1 &
HARMONY_PID=$!
echo -e "${GREEN}✓ Harmony started (PID: $HARMONY_PID)${NC}"

# Wait for Harmony to be ready
echo -e "${YELLOW}Waiting for Harmony to be ready...${NC}"
for i in {1..30}; do
    if nc -z 127.0.0.1 $HARMONY_PORT 2>/dev/null; then
        echo -e "${GREEN}✓ Harmony is ready${NC}"
        break
    fi
    if [ $i -eq 30 ]; then
        echo -e "${RED}Error: Harmony did not start in time${NC}"
        echo "Check logs: $TMP_DIR/harmony.log"
        cat "$TMP_DIR/harmony.log"
        exit 1
    fi
    echo -n "."
    sleep 1
done
echo ""

echo ""
echo -e "${BLUE}=== Running Tests ===${NC}"
echo ""

# Test 1: Upload a file
echo -e "${YELLOW}Test 1: Upload a file via POST /upload${NC}"
echo "  Command: curl -X POST http://127.0.0.1:$HARMONY_PORT/upload --data-binary @test_upload.txt"
RESPONSE=$(curl -s -X POST http://127.0.0.1:$HARMONY_PORT/upload --data-binary @"$TEST_FILE")

echo "  Response: $RESPONSE"

# Extract location from response
LOCATION=$(echo "$RESPONSE" | grep -o '"location":"[^"]*"' | cut -d'"' -f4)

if [ -z "$LOCATION" ]; then
    echo -e "${RED}  ✗ Upload failed: no location returned${NC}"
    echo "  Harmony logs:"
    cat "$TMP_DIR/harmony.log"
    exit 1
fi

echo -e "${GREEN}  ✓ File uploaded, location: $LOCATION${NC}"
echo ""

# Test 2: Verify file exists on disk
echo -e "${YELLOW}Test 2: Verify file exists on disk${NC}"
if ls "$UPLOADS_DIR/files/"*.bin 1>/dev/null 2>&1; then
    UPLOADED_FILE=$(ls "$UPLOADS_DIR/files/"*.bin | head -n 1)
    echo -e "${GREEN}  ✓ File found on disk: $UPLOADED_FILE${NC}"

    CONTENT=$(cat "$UPLOADED_FILE")
    EXPECTED="This is a test file content for upload demo."
    if [ "$CONTENT" = "$EXPECTED" ]; then
        echo -e "${GREEN}  ✓ File content matches${NC}"
    else
        echo -e "${RED}  ✗ Content mismatch${NC}"
        echo "  Expected: $EXPECTED"
        echo "  Got:      $CONTENT"
        exit 1
    fi
else
    echo -e "${RED}  ✗ No uploaded file found in $UPLOADS_DIR/files/${NC}"
    echo "  Directory contents:"
    ls -R "$UPLOADS_DIR" || true
    exit 1
fi
echo ""

echo -e "${BLUE}=== Summary ===${NC}"
echo ""
echo "HTTP File Upload Capabilities:"
echo "  ✅ POST /upload accepts binary file body"
echo "  ✅ File stored to local filesystem"
echo "  ✅ Response includes storage location"
echo "  ✅ File content preserved correctly"
echo ""
echo "Logs available at:"
echo "  Harmony: $TMP_DIR/harmony.log"
echo ""
echo -e "${GREEN}Demo complete!${NC}"
echo ""
echo "Press Enter to stop services and exit..."
read
