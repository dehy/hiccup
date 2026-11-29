#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds apple/build/Hiccup.app, universal (arm64 + x86_64), unsigned:
#
#   scripts/build-mac-app.sh [--debug]
#
# Runs scripts/build-apple.sh first. Signing and notarization come with the
# release packages (M8).

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONFIG=release
if [[ "${1:-}" == "--debug" ]]; then CONFIG=debug; fi
APP="$ROOT/apple/build/Hiccup.app"

"$ROOT/scripts/build-apple.sh" ${1:+"$1"}
# One build per architecture, joined by lipo: SwiftPM's own multi-arch build
# (`--arch arm64 --arch x86_64`) does not link the XCFramework on every Xcode.
bins=()
for triple in arm64-apple-macosx13.0 x86_64-apple-macosx13.0; do
  # A scratch path each: some SwiftPM versions share one products folder.
  args=(--package-path "$ROOT/apple" -c "$CONFIG" --triple "$triple"
    --scratch-path "$ROOT/apple/.build/$triple")
  swift build "${args[@]}" --product HiccupApp
  bins+=("$(swift build "${args[@]}" --show-bin-path)/HiccupApp")
done

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/HiccupApp" "${bins[@]}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)"
sed "s/VERSION/$VERSION/g" "$ROOT/apple/App/Info.plist" > "$APP/Contents/Info.plist"
ICONSET="$ROOT/apple/build/AppIcon.iconset"
swift "$ROOT/apple/App/make-icon.swift" "$ICONSET"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
echo "Built $APP"
