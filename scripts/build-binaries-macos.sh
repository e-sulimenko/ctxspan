#!/usr/bin/env bash
# Host: macOS. This file runs on macOS only — the Apple files need Xcode's SDK and
# otool, and the Linux/Windows files are cross-compiled here with cargo-zigbuild.
# Other hosts have their own file with the host in the name:
#   scripts/build-binaries-ubuntu.sh    — Ubuntu / Linux host (Linux + Windows files)
#   scripts/build-binaries-windows.ps1  — Windows host (the Windows file)
#
# Release binaries of ctxspan for the macOS, Ubuntu and Windows versions people still run.
#
#   ./scripts/build-binaries-macos.sh
#   ./scripts/build-binaries-macos.sh macos-aarch64 linux-x86_64
#
# Needs: rustup and cargo-zigbuild (`cargo install --locked cargo-zigbuild`).
# Zig 0.14, 0.15 or 0.16 on PATH is used as-is. Anything else, including a missing
# zig, is replaced by the pinned 0.15.2 tarball under dist/zig.
# Files land in dist/. That directory is gitignored.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/lib/build-binaries.sh
. "$HERE/lib/build-binaries.sh"

HOST_OS="macos"
HOST_LABEL="macOS"
HOST_SCRIPT="scripts/build-binaries-macos.sh"
HOST_TARGETS="macos-aarch64 macos-x86_64 linux-x86_64 linux-aarch64 windows-x86_64"

bb_main "$@"
