#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Launches apple/build/Hiccup.app on a new project and drives it from the
# CLI: it registers, starts its proxy on request, and stops on request.
#
#   scripts/test-mac-app.sh [--launch-only] [path/to/hiccup]
#
# --launch-only checks that the app starts and stays up, without driving it:
# GitHub's macOS runners start it but show no SwiftUI window, so its project
# never opens there. The CLI-to-app path is also tested in Rust (hiccup-ffi).

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LAUNCH_ONLY=false
if [[ "${1:-}" == "--launch-only" ]]; then LAUNCH_ONLY=true; shift; fi
HICCUP="${1:-$ROOT/target/debug/hiccup}"
WORK="$(mktemp -d)" # short: a socket path has to fit in 104 bytes
export HICCUP_DATA_DIR="$WORK/data" HICCUP_RUNTIME_DIR="$WORK/run"
# Through LaunchServices, as a user would: the app joins the GUI session.
# Without window restoration, which can leave a fresh runner with no window.
open -n --env "HICCUP_DATA_DIR=$HICCUP_DATA_DIR" --env "HICCUP_RUNTIME_DIR=$HICCUP_RUNTIME_DIR" \
  --stdout "$WORK/app.log" --stderr "$WORK/app.log" \
  "$ROOT/apple/build/Hiccup.app" --args -ApplePersistenceIgnoreState YES "$WORK/Smoke.hiccup"
APP=""
for _ in $(seq 1 20); do
  APP="$(pgrep -f "$WORK/Smoke.hiccup" || true)"
  [[ -n $APP ]] && break
  sleep 0.5
done
[[ -n $APP ]] || { echo "the app did not start" >&2; exit 1; }
trap 'kill "$APP" 2>/dev/null || true; rm -rf "$WORK"' EXIT

if [[ $LAUNCH_ONLY == true ]]; then
  sleep 5
  kill -0 "$APP" || { echo "the app exited" >&2; cat "$WORK/app.log" >&2; exit 1; }
  echo "The app launched and stayed up."
  exit 0
fi

ready=false
for _ in $(seq 1 120); do
  if "$HICCUP" --instance smoke proxy status >/dev/null 2>&1; then ready=true; break; fi
  kill -0 "$APP" || break
  sleep 0.5
done
if [[ $ready != true ]]; then
  echo "The app did not register. Its output, and its files:" >&2
  cat "$WORK/app.log" >&2
  ls -laR "$WORK" >&2
  ps -o pid,stat,etime,command -p "$APP" >&2 || true
  log show --last 2m --style compact --predicate 'process == "HiccupApp"' 2>/dev/null | tail -40 >&2 || true
  exit 1
fi
"$HICCUP" --instance smoke proxy start --listen 127.0.0.1:0
"$HICCUP" --instance smoke --json proxy status | grep -q '"running": true'
"$HICCUP" --instance smoke instance stop
kill -0 "$APP" # still open, showing that the CLI stopped it
echo "The app launched, and the CLI drove it."
