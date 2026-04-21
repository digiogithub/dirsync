#!/usr/bin/env bash
# Quick build helper for dirsync
set -e

echo "=== dirsync build ==="
echo "Rust version: $(rustc --version)"
echo ""

# Debug build (fast)
if [[ "$1" == "--debug" ]]; then
    cargo build
    echo ""
    echo "Binary: target/debug/dirsync"
else
    # Release build (optimised, stripped)
    cargo build --release
    echo ""
    echo "Binary: target/release/dirsync"
    ls -lh target/release/dirsync
fi
