#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Launches the Windows app on a new project and drives it from the CLI: it
# registers, starts its proxy on request, and stops on request.
#
#   scripts/test-windows-app.sh [path/to/Hiccup.exe] [path/to/hiccup.exe]
#
# Runs on Windows, in Git Bash, in a desktop session. The app defaults to
# this machine's architecture in windows/build/app (scripts/build-windows-app.sh),
# the CLI to target/debug/hiccup.exe.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ -n "${1:-}" ]]; then
  APP_EXE="$1"
else
  case "$(rustc -vV | sed -n 's/^host: //p')" in
    aarch64-*) APP_EXE="$ROOT/windows/build/app/win-arm64/Hiccup.exe" ;;
    *) APP_EXE="$ROOT/windows/build/app/win-x64/Hiccup.exe" ;;
  esac
fi
HICCUP="${2:-$ROOT/target/debug/hiccup.exe}"
# A Windows path, which the app and the CLI both read.
WORK="$(cygpath -m "$(mktemp -d)")"
export HICCUP_DATA_DIR="$WORK/data" HICCUP_RUNTIME_DIR="$WORK/run"
"$APP_EXE" "$WORK/Smoke.hiccup" >"$WORK/app.log" 2>&1 &
APP=$!
# Windows releases the project's files a moment after the app ends: retry,
# and never fail the test over a leftover temporary directory.
trap 'kill "$APP" 2>/dev/null || true
      for _ in 1 2 3 4 5 6 7 8 9 10; do rm -rf "$WORK" 2>/dev/null && break; sleep 1; done
      true' EXIT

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
