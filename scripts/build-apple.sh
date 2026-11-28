#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the Hiccup core for the Swift package in apple/: a universal static
# library (arm64 + x86_64) in an XCFramework, and its Swift bindings.
#
#   scripts/build-apple.sh [--debug]
#
# Needs Xcode and the Rust targets aarch64-apple-darwin and x86_64-apple-darwin.
# Writes apple/build/HiccupFFI.xcframework and apple/Sources/Hiccup/*.swift
# (generated, not committed). Then: swift test --package-path apple

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# cargo's profile, and the directory it builds into.
PROFILE=release DIR=release
if [[ "${1:-}" == "--debug" ]]; then PROFILE=dev DIR=debug; fi
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
OUT="$ROOT/apple/build"
export MACOSX_DEPLOYMENT_TARGET=13.0

cd "$ROOT"
for target in "${TARGETS[@]}"; do
  cargo build -p hiccup-ffi --lib --target "$target" --profile "$PROFILE"
done

rm -rf "$OUT"
mkdir -p "$OUT/headers" "$OUT/swift"
libs=()
for target in "${TARGETS[@]}"; do libs+=("target/$target/$DIR/libhiccup_ffi.a"); done
lipo -create -output "$OUT/libhiccup_ffi.a" "${libs[@]}"

# The bindings come from the library's metadata (UniFFI library mode).
cargo run -q -p hiccup-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "target/${TARGETS[0]}/$DIR/libhiccup_ffi.dylib" \
  --language swift --out-dir "$OUT/swift"

# One module map for every crate's C header, as the XCFramework wants.
cp "$OUT"/swift/*.h "$OUT/headers/"
cat "$OUT"/swift/*.modulemap > "$OUT/headers/module.modulemap"
xcodebuild -create-xcframework \
  -library "$OUT/libhiccup_ffi.a" -headers "$OUT/headers" \
  -output "$OUT/HiccupFFI.xcframework" >/dev/null

rm -f "$ROOT"/apple/Sources/Hiccup/*.swift
cp "$OUT"/swift/*.swift "$ROOT/apple/Sources/Hiccup/"
echo "Built $OUT/HiccupFFI.xcframework"
