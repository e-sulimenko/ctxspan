#!/usr/bin/env bash
# Host: Ubuntu (Linux). This file runs on Ubuntu 22.04+ on x86_64 or arm64 only.
# It builds both Linux files with cargo-zigbuild against glibc 2.35 and the
# Windows file with mingw. Apple files cannot be built here — they need macOS
# and Xcode, i.e. scripts/build-binaries-macos.sh. The Windows host has its own
# Windows-only script, scripts/build-binaries-windows.ps1.
#
# Release binaries of ctxspan for the Ubuntu and Windows versions people still run.
#
#   ./scripts/build-binaries-ubuntu.sh
#   ./scripts/build-binaries-ubuntu.sh linux-x86_64 windows-x86_64
#
# Needs: rustup and cargo-zigbuild (`cargo install --locked cargo-zigbuild`).
# Zig 0.14, 0.15 or 0.16 on PATH is used as-is. Anything else, including a missing
# zig, is replaced by the pinned 0.15.2 tarball under dist/zig.
# Files land in dist/. That directory is gitignored.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/lib/build-binaries.sh
. "$HERE/lib/build-binaries.sh"

HOST_OS="linux"
HOST_LABEL="Ubuntu/Linux"
HOST_SCRIPT="scripts/build-binaries-ubuntu.sh"
HOST_TARGETS="linux-x86_64 linux-aarch64 windows-x86_64"

bb_main "$@"
