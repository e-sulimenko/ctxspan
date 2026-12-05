#!/usr/bin/env bash
# Release binaries of ctxspan for the macOS, Ubuntu and Windows versions people still run.
# Run this on macOS. Linux and Windows files are cross-compiled with cargo-zigbuild.
#
#   ./scripts/build-binaries.sh
#   ./scripts/build-binaries.sh macos-aarch64 linux-x86_64
#
# Needs: rustup and cargo-zigbuild (`cargo install --locked cargo-zigbuild`).
# Zig 0.14, 0.15 or 0.16 on PATH is used as-is. Anything else, including a missing
# zig, is replaced by the pinned 0.15.2 tarball under dist/zig.
# Files land in dist/. That directory is gitignored.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
DIST="$ROOT/dist"

# Ubuntu 22.04 is glibc 2.35. The same file also runs on 24.04 and 26.04.
GLIBC="2.35"
# rustc's floor for Apple Silicon. Covers the macOS versions still in use (13, 14, 15, 26).
MACOS_MIN="11.0"

die() { echo "FAIL: $*" >&2; exit 1; }

[[ "$(uname -s)" == "Darwin" ]] || die "macOS binaries are built on macOS; run this script there"

command -v cargo >/dev/null || die "cargo is not installed"
command -v rustup >/dev/null || die "rustup is not installed"
command -v curl >/dev/null || die "curl is not installed"
command -v python3 >/dev/null || die "python3 is not installed"
command -v cargo-zigbuild >/dev/null || die "cargo-zigbuild is not installed (cargo install --locked cargo-zigbuild)"

# Respects CARGO_TARGET_DIR and .cargo/config, so the copy step looks where cargo wrote.
TARGET_ROOT="$(cargo metadata --format-version 1 --no-deps --color never | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"

# cargo-zigbuild 0.24 is tested with Zig 0.15. 0.17 (current Homebrew) is not.
ZIG_PIN="0.15.2"

zig_supported() {
  local v="$1"
  [[ "$v" == 0.14.* || "$v" == 0.15.* || "$v" == 0.16.* ]]
}

ensure_zig() {
  local current=""
  if command -v zig >/dev/null; then
    current="$(zig version 2>/dev/null || true)"
  fi
  if zig_supported "$current"; then
    export CARGO_ZIGBUILD_ZIG_PATH="$(command -v zig)"
    echo "zig $current"
    return
  fi
  if [[ -n "$current" ]]; then
    echo "zig $current is outside 0.14–0.16; using $ZIG_PIN"
  else
    echo "zig is not installed; downloading $ZIG_PIN"
  fi
  local arch
  case "$(uname -m)" in
    arm64|aarch64) arch="aarch64" ;;
    x86_64) arch="x86_64" ;;
    *) die "no pinned zig build for $(uname -m)" ;;
  esac
  local dir="$DIST/zig"
  local bin="$dir/zig"
  if [[ ! -x "$bin" ]] || ! zig_supported "$("$bin" version 2>/dev/null || true)"; then
    local url="https://ziglang.org/download/${ZIG_PIN}/zig-${arch}-macos-${ZIG_PIN}.tar.xz"
    local tar="$DIST/zig.tar.xz"
    mkdir -p "$DIST"
    curl -fL --retry 3 -o "$tar" "$url"
    rm -rf "$DIST/zig-${arch}-macos-${ZIG_PIN}" "$dir"
    tar -xJf "$tar" -C "$DIST"
    mv "$DIST/zig-${arch}-macos-${ZIG_PIN}" "$dir"
    rm -f "$tar"
  fi
  [[ -x "$bin" ]] || die "zig tarball did not contain $bin"
  export CARGO_ZIGBUILD_ZIG_PATH="$bin"
  echo "zig $($bin version)"
}

want_all=1
if [[ $# -gt 0 ]]; then
  want_all=0
fi

wanted() {
  local name="$1"
  local arg
  [[ "$want_all" -eq 1 ]] && return 0
  for arg in "${ARGS[@]}"; do
    [[ "$arg" == "$name" ]] && return 0
  done
  return 1
}

ARGS=("$@")

rust_triple() {
  echo "$1" | sed -E 's/\.[0-9]+\.[0-9]+$//'
}

copy_bin() {
  local triple="$1"
  local dest="$2"
  local plain
  plain="$(rust_triple "$triple")"
  local exe=""
  [[ "$dest" == *.exe ]] && exe=".exe"
  local found="" dir path
  for dir in "$triple" "$plain"; do
    path="${TARGET_ROOT}/${dir}/release/ctxspan${exe}"
    if [[ -f "$path" ]]; then
      found="$path"
      break
    fi
  done
  [[ -n "$found" ]] || die "binary not found for ${triple} under ${TARGET_ROOT}"
  cp "$found" "$DIST/$dest"
  if [[ "$dest" != *.exe ]]; then
    chmod +x "$DIST/$dest"
  fi
  echo "    $DIST/$dest"
}

check_macos() {
  local file="$1"
  local minos
  minos="$(otool -l "$file" | awk '$1 == "minos" { print $2 }' | sort -t. -k1,1n -k2,2n | tail -1)"
  [[ -n "$minos" ]] || die "otool did not report a macOS deployment target for $file"
  local higher
  higher="$(printf '%s\n%s\n' "$MACOS_MIN" "$minos" | sort -t. -k1,1n -k2,2n | tail -1)"
  if [[ "$higher" != "$MACOS_MIN" ]]; then
    die "$file requires macOS $minos, expected $MACOS_MIN (sqlite was built for the host SDK; MACOSX_DEPLOYMENT_TARGET was ignored)"
  fi
}

build_macos() {
  local triple="$1"
  local name="$2"
  echo "== $name  ($triple, macOS $MACOS_MIN+)"
  rustup target add "$triple"
  MACOSX_DEPLOYMENT_TARGET="$MACOS_MIN" \
    cargo build --locked --release -p ctxspan --target "$triple"
  copy_bin "$triple" "$name"
  check_macos "$DIST/$name"
}

ZIG_READY=0

build_zig() {
  local triple="$1"
  local name="$2"
  local plain
  if [[ "$ZIG_READY" -eq 0 ]]; then
    ensure_zig
    ZIG_READY=1
  fi
  plain="$(rust_triple "$triple")"
  echo "== $name  ($triple)"
  rustup target add "$plain"
  cargo zigbuild --locked --release -p ctxspan --target "$triple"
  copy_bin "$triple" "$name"
}

mkdir -p "$DIST"

# name, kind, triple
# kind is macos or zig
targets=(
  "ctxspan-macos-aarch64|macos|aarch64-apple-darwin"
  "ctxspan-macos-x86_64|macos|x86_64-apple-darwin"
  "ctxspan-linux-x86_64|zig|x86_64-unknown-linux-gnu.${GLIBC}"
  "ctxspan-linux-aarch64|zig|aarch64-unknown-linux-gnu.${GLIBC}"
  "ctxspan-windows-x86_64.exe|zig|x86_64-pc-windows-gnu"
)

notes="$DIST/README.txt"
cat >"$notes" <<EOF
ctxspan release binaries. One file per machine, not per point release.

ctxspan-macos-aarch64
  macOS 11 and newer on Apple Silicon. That includes 13, 14, 15 and 26.

ctxspan-macos-x86_64
  macOS 11 and newer on Intel.

ctxspan-linux-x86_64
  Ubuntu 22.04, 24.04 and 26.04 on x86_64. Linked to glibc ${GLIBC}, so 22.04 is the oldest.

ctxspan-linux-aarch64
  Same Ubuntu versions on arm64 (Graviton and other AArch64).

ctxspan-windows-x86_64.exe
  Windows 10 and 11, 64-bit. No separate installer.

Built by scripts/build-binaries.sh. The GitHub workflow on a v* tag publishes
the same names (the Windows file there is built with MSVC instead of mingw)
plus SHA256SUMS, and its Linux files are linked to glibc ${GLIBC}.
EOF

any=0
for row in "${targets[@]}"; do
  IFS='|' read -r name kind triple <<<"$row"
  short="${name%.exe}"
  short="${short#ctxspan-}"
  if ! wanted "$short" && ! wanted "$name"; then
    continue
  fi
  any=1
  if [[ "$kind" == "macos" ]]; then
    build_macos "$triple" "$name"
  else
    build_zig "$triple" "$name"
  fi
done

[[ "$any" -eq 1 ]] || die "nothing matched: $*"

echo
echo "done. files are in $DIST"
echo "which system each file runs on: $notes"
