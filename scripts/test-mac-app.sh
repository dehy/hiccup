#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Launches apple/build/Hiccup.app on a new project and drives it from the
# CLI: it registers, starts its proxy on request, and stops on request.
#
#   scripts/test-mac-app.sh [path/to/hiccup]   (default: target/debug/hiccup)

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HICCUP="${1:-$ROOT/target/debug/hiccup}"
WORK="$(mktemp -d)" # short: a socket path has to fit in 104 bytes
export HICCUP_DATA_DIR="$WORK/data" HICCUP_RUNTIME_DIR="$WORK/run"
"$ROOT/apple/build/Hiccup.app/Contents/MacOS/HiccupApp" "$WORK/Smoke.hiccup" &
APP=$!
trap 'kill "$APP" 2>/dev/null || true; rm -rf "$WORK"' EXIT

for _ in $(seq 1 60); do
  "$HICCUP" --instance smoke proxy status >/dev/null 2>&1 && break
  kill -0 "$APP" || { echo "the app exited" >&2; exit 1; }
  sleep 0.5
done
"$HICCUP" --instance smoke proxy start --listen 127.0.0.1:0
"$HICCUP" --instance smoke --json proxy status | grep -q '"running": true'
"$HICCUP" --instance smoke instance stop
kill -0 "$APP" # still open, showing that the CLI stopped it
echo "The app launched, and the CLI drove it."
