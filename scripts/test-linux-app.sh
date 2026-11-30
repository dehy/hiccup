#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Launches the Linux app on a new project and drives it from the CLI: it
# registers, starts its proxy on request, and stops on request.
#
#   scripts/test-linux-app.sh [path/to/hiccup-gtk] [path/to/hiccup]
#
# Needs a display and a D-Bus session. Without them (CI, a container), run:
#
#   xvfb-run -a dbus-run-session -- scripts/test-linux-app.sh
#
# Both binaries default to target/debug (cargo build -p hiccup-gtk -p hiccup-cli).

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_BIN="${1:-$ROOT/target/debug/hiccup-gtk}"
HICCUP="${2:-$ROOT/target/debug/hiccup}"
WORK="$(mktemp -d)"
export HICCUP_DATA_DIR="$WORK/data" HICCUP_RUNTIME_DIR="$WORK/run"
"$APP_BIN" "$WORK/Smoke.hiccup" >"$WORK/app.log" 2>&1 &
APP=$!
trap 'kill "$APP" 2>/dev/null || true; sleep 1; rm -rf "$WORK"' EXIT

ready=false
for _ in $(seq 1 120); do
  if "$HICCUP" --instance smoke proxy status >/dev/null 2>&1; then ready=true; break; fi
  kill -0 "$APP" 2>/dev/null || break
  sleep 0.5
done
if [[ $ready != true ]]; then
  echo "The app did not register. Its output, and its files:" >&2
  cat "$WORK/app.log" >&2
  ls -laR "$WORK" >&2
  exit 1
fi
"$HICCUP" --instance smoke proxy start --listen 127.0.0.1:0
"$HICCUP" --instance smoke --json proxy status | grep -q '"running": true'
"$HICCUP" --instance smoke instance stop
sleep 1
kill -0 "$APP" # still open, showing that the CLI stopped it
echo "The app launched, and the CLI drove it."
