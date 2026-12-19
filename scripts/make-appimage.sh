#!/usr/bin/env bash
# Preserve the original scripts/make-appimage.sh [output-dir] entry point.
set -euo pipefail
cd "$(dirname "$0")/.."
exec python3 scripts/build.py --out-dir "${1:-dist}"
