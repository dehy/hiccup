#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The C# bindings prototype (ADR 0008): generates them with uniffi-bindgen-cs
# and runs windows/Smoke against the core, as the Windows app will use it.
#
#   scripts/test-csharp.sh
#
# Needs the .NET 8 SDK or later. Runs on Windows, macOS and Linux. Installs
# uniffi-bindgen-cs, pinned, under target/tools. Writes windows/Generated/
# (generated, not committed).

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# v0.12.0+v0.32.0. Its UniFFI version must match the workspace's `uniffi`.
BINDGEN_REV=fc32e9bbf91ee66b0b92241f575cbce1bf5e3151
TOOLS="$ROOT/target/tools"

cd "$ROOT"
if [[ "$("$TOOLS/bin/uniffi-bindgen-cs" --version 2>/dev/null)" != *"0.12.0+v0.32.0"* ]]; then
  cargo install --locked uniffi-bindgen-cs --git https://github.com/NordSecurity/uniffi-bindgen-cs \
    --rev "$BINDGEN_REV" --root "$TOOLS"
fi
cargo build -p hiccup-ffi --lib
case "$(uname -s)" in
  Darwin) LIB=target/debug/libhiccup_ffi.dylib ;;
  MINGW* | MSYS* | CYGWIN*) LIB=target/debug/hiccup_ffi.dll ;;
  *) LIB=target/debug/libhiccup_ffi.so ;;
esac
rm -rf windows/Generated
"$TOOLS/bin/uniffi-bindgen-cs" --library "$LIB" --no-format -o windows/Generated
dotnet run --project windows/Smoke -p:HiccupLib="$ROOT/$LIB"
