#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the Hiccup core for C# (ADR 0008): the native library for each Rust
# target, its bindings from uniffi-bindgen-cs, and a NuGet package with both.
#
#   scripts/build-csharp.sh [--debug] [TARGET...]
#
# TARGET defaults to this machine's. The Windows app ships with
# x86_64-pc-windows-msvc and aarch64-pc-windows-msvc. Needs the .NET 8 SDK or
# later. Installs uniffi-bindgen-cs, pinned, under target/tools. Writes
# windows/build/packages/Hiccup.0.0.0-dev.nupkg. Then:
# dotnet run --project windows/Smoke

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROFILE=release DIR=release
if [[ "${1:-}" == "--debug" ]]; then PROFILE=dev DIR=debug; shift; fi
TARGETS=("$@")
if [[ ${#TARGETS[@]} -eq 0 ]]; then TARGETS=("$(rustc -vV | sed -n 's/^host: //p')"); fi
# v0.12.0+v0.32.0. Its UniFFI version must match the workspace's `uniffi`.
BINDGEN_REV=fc32e9bbf91ee66b0b92241f575cbce1bf5e3151
TOOLS="$ROOT/target/tools"
OUT="$ROOT/windows/build"

cd "$ROOT"
if [[ "$("$TOOLS/bin/uniffi-bindgen-cs" --version 2>/dev/null)" != *"0.12.0+v0.32.0"* ]]; then
  cargo install --locked uniffi-bindgen-cs --git https://github.com/NordSecurity/uniffi-bindgen-cs \
    --rev "$BINDGEN_REV" --root "$TOOLS"
fi

# Keep the restore cache (windows/Directory.Build.props), but not its Hiccup:
# the version stays 0.0.0-dev.
rm -rf "$OUT/native" "$OUT/cs" "$OUT/packages" "$OUT/nuget/hiccup"
libs=()
for target in "${TARGETS[@]}"; do
  case "$target" in
    x86_64-pc-windows-msvc) rid=win-x64 lib=hiccup_ffi.dll ;;
    aarch64-pc-windows-msvc) rid=win-arm64 lib=hiccup_ffi.dll ;;
    x86_64-apple-darwin) rid=osx-x64 lib=libhiccup_ffi.dylib ;;
    aarch64-apple-darwin) rid=osx-arm64 lib=libhiccup_ffi.dylib ;;
    x86_64-unknown-linux-gnu) rid=linux-x64 lib=libhiccup_ffi.so ;;
    aarch64-unknown-linux-gnu) rid=linux-arm64 lib=libhiccup_ffi.so ;;
    *) echo "no .NET runtime identifier for $target" >&2; exit 1 ;;
  esac
  cargo build -p hiccup-ffi --lib --target "$target" --profile "$PROFILE"
  mkdir -p "$OUT/native/runtimes/$rid/native"
  cp "target/$target/$DIR/$lib" "$OUT/native/runtimes/$rid/native/"
  libs+=("target/$target/$DIR/$lib")
done

# The bindings come from the library's metadata, the same on every target.
"$TOOLS/bin/uniffi-bindgen-cs" --library "${libs[0]}" --config windows/Hiccup/uniffi.toml \
  --no-format -o "$OUT/cs"
dotnet pack windows/Hiccup -c Release -o "$OUT/packages" --nologo -v quiet
echo "Built $OUT/packages/Hiccup.0.0.0-dev.nupkg (${TARGETS[*]})"
