#!/usr/bin/env bash
# shellcheck shell=bash
# Shared body of the per-host release scripts. Not run directly.
#
#   scripts/build-binaries-macos.sh     host: macOS          -> all five files
#   scripts/build-binaries-ubuntu.sh    host: Ubuntu / Linux -> Linux and Windows files
#   scripts/build-binaries-windows.ps1  host: Windows        -> the Windows file (PowerShell)
#
# A host script sets HERE, HOST_OS, HOST_LABEL, HOST_SCRIPT and HOST_TARGETS,
# then calls `bb_main "$@"` with the raw arguments.
#
# Portability: bash 3.2 (macOS /bin/bash). No mapfile, no declare -A, no ${var,,}.

# Ubuntu 22.04 is glibc 2.35. The same file also runs on 24.04 and 26.04.
GLIBC="2.35"
# rustc's floor for Apple Silicon. Covers the macOS versions still in use (13, 14, 15, 26).
MACOS_MIN="11.0"
# cargo-zigbuild 0.24 is tested with Zig 0.15. 0.17 (current Homebrew) is not.
ZIG_PIN="0.15.2"

die() { echo "FAIL: $*" >&2; exit 1; }

bb_init() {
  : "${HERE:?the host script must set HERE}"
  : "${HOST_OS:?the host script must set HOST_OS}"
  : "${HOST_LABEL:?the host script must set HOST_LABEL}"
  : "${HOST_SCRIPT:?the host script must set HOST_SCRIPT}"
  : "${HOST_TARGETS:?the host script must set HOST_TARGETS}"
  ROOT="$(cd "$HERE/.." && pwd)"
  cd "$ROOT"
  DIST="$ROOT/dist"
  BB_BUILT=""
  # name, kind, triple. Kind is macos (native + Xcode SDK) or zig (cargo-zigbuild).
  BB_TARGETS="ctxspan-macos-aarch64|macos|aarch64-apple-darwin
ctxspan-macos-x86_64|macos|x86_64-apple-darwin
ctxspan-linux-x86_64|zig|x86_64-unknown-linux-gnu.${GLIBC}
ctxspan-linux-aarch64|zig|aarch64-unknown-linux-gnu.${GLIBC}
ctxspan-windows-x86_64.exe|zig|x86_64-pc-windows-gnu"
}

# --- arguments -------------------------------------------------------------

bb_short() { # ctxspan-windows-x86_64.exe -> windows-x86_64
  local name="$1"
  name="${name%.exe}"
  echo "${name#ctxspan-}"
}

# Is this target built by the current host?
bb_allowed() {
  local name="$1" short="$2" want
  for want in $HOST_TARGETS; do
    [[ "$short" == "$want" ]] && return 0
    [[ "$name" == "ctxspan-$want" ]] && return 0
    [[ "$name" == "ctxspan-$want.exe" ]] && return 0
  done
  return 1
}

# Does the user's argument select this target?
bb_wanted() {
  local name="$1" short="$2" arg
  [[ "$BB_WANT_ALL" -eq 1 ]] && return 0
  for arg in "${BB_ARGS[@]}"; do
    [[ "$arg" == "$short" || "$arg" == "$name" ]] && return 0
  done
  return 1
}

# --- host and tools --------------------------------------------------------

bb_require_host() {
  local actual
  actual="$(uname -s)"
  case "$HOST_OS" in
    macos)
      [[ "$actual" == "Darwin" ]] ||
        die "$HOST_SCRIPT runs on $HOST_LABEL only (uname -s is $actual); see scripts/ for the other hosts"
      ;;
    linux)
      [[ "$actual" == "Linux" ]] ||
        die "$HOST_SCRIPT runs on $HOST_LABEL only (uname -s is $actual); see scripts/ for the other hosts"
      ;;
    *)
      die "build-binaries: unknown host kind '$HOST_OS'"
      ;;
  esac
}

bb_require_base() {
  command -v cargo >/dev/null || die "cargo is not installed"
  command -v rustup >/dev/null || die "rustup is not installed"
  command -v curl >/dev/null || die "curl is not installed"
  command -v python3 >/dev/null || die "python3 is not installed"
  # Respects CARGO_TARGET_DIR and .cargo/config, so the copy step looks where cargo wrote.
  TARGET_ROOT="$(cargo metadata --format-version 1 --no-deps --color never |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
}

bb_require_kind() {
  local kind
  for kind in $HOST_KINDS; do
    case "$kind" in
      macos) command -v otool >/dev/null || die "otool is not installed (Xcode command line tools)" ;;
      zig) command -v cargo-zigbuild >/dev/null || die "cargo-zigbuild is not installed (cargo install --locked cargo-zigbuild)" ;;
    esac
  done
}

# --- zig -------------------------------------------------------------------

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
  local arch os
  case "$(uname -m)" in
    arm64 | aarch64) arch="aarch64" ;;
    x86_64) arch="x86_64" ;;
    *) die "no pinned zig build for $(uname -m)" ;;
  esac
  case "$(uname -s)" in
    Darwin) os="macos" ;;
    Linux) os="linux" ;;
    *) die "no pinned zig build for $(uname -s)" ;;
  esac
  local dir="$DIST/zig"
  local bin="$dir/zig"
  local folder="zig-${arch}-${os}-${ZIG_PIN}"
  if [[ ! -x "$bin" ]] || ! zig_supported "$("$bin" version 2>/dev/null || true)"; then
    local url="https://ziglang.org/download/${ZIG_PIN}/${folder}.tar.xz"
    local tar="$DIST/zig.tar.xz"
    mkdir -p "$DIST"
    curl -fL --retry 3 -o "$tar" "$url"
    rm -rf "$DIST/$folder" "$dir"
    tar -xJf "$tar" -C "$DIST"
    mv "$DIST/$folder" "$dir"
    rm -f "$tar"
  fi
  [[ -x "$bin" ]] || die "zig tarball did not contain $bin"
  export CARGO_ZIGBUILD_ZIG_PATH="$bin"
  echo "zig $($bin version)"
}

# --- build and copy --------------------------------------------------------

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

# --- notes -----------------------------------------------------------------

bb_describe() {
  case "$1" in
    macos-aarch64) echo "macOS 11 and newer on Apple Silicon (13, 14, 15 and 26)." ;;
    macos-x86_64) echo "macOS 11 and newer on Intel." ;;
    linux-x86_64) echo "Ubuntu 22.04, 24.04 and 26.04 on x86_64. Linked to glibc ${GLIBC}, so 22.04 is the oldest." ;;
    linux-aarch64) echo "The same Ubuntu versions on arm64 (Graviton and other AArch64)." ;;
    windows-x86_64) echo "Windows 10 and 11, 64-bit. No separate installer. mingw build; the release workflow uses MSVC." ;;
    *) echo "no description" ;;
  esac
}

bb_write_notes() {
  local notes="$DIST/README.txt"
  local name
  {
    echo "ctxspan release binaries. One file per machine, not per point release."
    echo
    echo "Built by $HOST_SCRIPT on $HOST_LABEL."
    for name in $BB_BUILT; do
      echo
      echo "$name"
      echo "  $(bb_describe "$(bb_short "$name")")"
    done
    echo
    echo "Each host builds its own files: scripts/build-binaries-macos.sh on macOS,"
    echo "scripts/build-binaries-ubuntu.sh on Ubuntu/Linux, and"
    echo "scripts/build-binaries-windows.ps1 on Windows. The GitHub workflow on a v* tag"
    echo "publishes all five names plus SHA256SUMS; its Windows file is built with MSVC"
    echo "instead of mingw, and its Linux files are linked to glibc ${GLIBC}."
  } >"$notes"
  echo "which system each file runs on: $notes"
}

# --- main ------------------------------------------------------------------

bb_main() {
  bb_init
  bb_require_host

  BB_ARGS=("$@")
  BB_WANT_ALL=0
  [[ $# -eq 0 ]] && BB_WANT_ALL=1

  local arg
  if [[ $# -gt 0 ]]; then
    for arg in "$@"; do
      bb_allowed "$arg" "$(bb_short "$arg")" ||
        die "$HOST_SCRIPT does not build '$arg'; on $HOST_LABEL it builds: $HOST_TARGETS"
    done
  fi

  local selected="" kinds="" row name kind triple short
  while IFS= read -r row; do
    [[ -z "$row" ]] && continue
    IFS='|' read -r name kind triple <<<"$row"
    short="$(bb_short "$name")"
    bb_allowed "$name" "$short" || continue
    bb_wanted "$name" "$short" || continue
    selected="${selected}${row}"$'\n'
    case " $kinds " in
      *" $kind "*) ;;
      *) kinds="$kinds $kind" ;;
    esac
  done <<EOF
$BB_TARGETS
EOF
  [[ -n "$selected" ]] || die "nothing matched: $*"

  HOST_KINDS="$kinds"
  bb_require_base
  bb_require_kind
  mkdir -p "$DIST"

  local any=0
  while IFS= read -r row; do
    [[ -z "$row" ]] && continue
    IFS='|' read -r name kind triple <<<"$row"
    any=1
    case "$kind" in
      macos) build_macos "$triple" "$name" ;;
      zig) build_zig "$triple" "$name" ;;
      *) die "unknown build kind '$kind' for $name" ;;
    esac
    BB_BUILT="$BB_BUILT $name"
  done <<EOF
$selected
EOF
  [[ "$any" -eq 1 ]] || die "nothing matched: $*"

  bb_write_notes
  echo
  echo "done. files are in $DIST"
}
