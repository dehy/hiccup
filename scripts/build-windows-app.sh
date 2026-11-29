#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the Windows app (WinUI 3), unpackaged and self-contained, into
# windows/build/app/<rid>/Hiccup.exe, for each architecture given:
#
#   scripts/build-windows-app.sh [--debug] [x64] [arm64]
#
# Defaults to this machine's architecture. Runs on Windows, in Git Bash.
# Runs scripts/build-csharp.sh first. MSIX packaging and signing come with
# the release packages (M8).

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONFIG=Release
DEBUG=()
if [[ "${1:-}" == "--debug" ]]; then CONFIG=Debug DEBUG=(--debug); shift; fi
ARCHS=("$@")
if [[ ${#ARCHS[@]} -eq 0 ]]; then
  case "$(rustc -vV | sed -n 's/^host: //p')" in
    aarch64-*) ARCHS=(arm64) ;;
    *) ARCHS=(x64) ;;
  esac
fi

targets=()
for arch in "${ARCHS[@]}"; do
  case "$arch" in
    x64) targets+=(x86_64-pc-windows-msvc) ;;
    arm64) targets+=(aarch64-pc-windows-msvc) ;;
    *) echo "unknown architecture $arch: x64 or arm64" >&2; exit 1 ;;
  esac
done
"$ROOT/scripts/build-csharp.sh" "${DEBUG[@]}" "${targets[@]}"

for arch in "${ARCHS[@]}"; do
  platform=$([[ $arch == arm64 ]] && echo ARM64 || echo x64)
  rm -rf "$ROOT/windows/build/app/win-$arch"
  dotnet publish "$ROOT/windows/HiccupApp" -c "$CONFIG" -r "win-$arch" -p:Platform="$platform" \
    -o "$ROOT/windows/build/app/win-$arch" --nologo -v quiet
  echo "Built windows/build/app/win-$arch/Hiccup.exe"
done
