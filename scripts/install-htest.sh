#!/bin/bash
# Build htest and install it to a directory on PATH.
#
# Usage:
#   ./scripts/install-htest.sh            # installs to /usr/local/bin
#   ./scripts/install-htest.sh ~/.local/bin
#
# The install directory is created if it doesn't exist.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
CRATE_DIR="$REPO_ROOT/htest"

INSTALL_DIR="${1:-/usr/local/bin}"

# Verify the crate exists
if [ ! -f "$CRATE_DIR/Cargo.toml" ]; then
    echo "error: htest crate not found at $CRATE_DIR" >&2
    exit 1
fi

# Build release binary
echo "Building htest..."
cargo build --release --manifest-path "$CRATE_DIR/Cargo.toml"

BINARY="$CRATE_DIR/target/release/htest"

if [ ! -f "$BINARY" ]; then
    echo "error: build succeeded but binary not found at $BINARY" >&2
    exit 1
fi

# Install
mkdir -p "$INSTALL_DIR"
cp "$BINARY" "$INSTALL_DIR/htest"
chmod +x "$INSTALL_DIR/htest"

echo "Installed: $INSTALL_DIR/htest"
echo "Version:   $("$INSTALL_DIR/htest" --version)"

# Warn if the install dir is not on PATH
case ":$PATH:" in
    *":$INSTALL_DIR:"*) ;;
    *) echo ""
       echo "Note: $INSTALL_DIR is not on your PATH."
       echo "Add this to your shell profile:"
       echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
       ;;
esac
