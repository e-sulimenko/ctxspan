#!/usr/bin/env bash
# shellcheck shell=bash
# Installs (or locates) the ctxspan binary used by the action.
#
# Inputs (env): INPUT_BINARY_PATH, INPUT_VERSION, INPUT_VERIFY_CHECKSUM
# Outputs:      BIN, CTXSPAN_VERSION
# Network:      only github.com release downloads; never executes PR code.

verify_sha256() { # dir asset
  local dir="$1" asset="$2" sums="$1/SHA256SUMS" entry
  entry=$(awk -v a="$asset" '$2 == a { print; exit }' "$sums" 2>/dev/null || true)
  if [ -z "$entry" ]; then
    error_annotation "checksum entry for $asset is missing from SHA256SUMS"
    return 1
  fi
  (
    cd "$dir" || exit 1
    printf '%s\n' "$entry" >sums.tmp
    if command -v sha256sum >/dev/null 2>&1; then
      sha256sum -c sums.tmp >/dev/null 2>&1
    elif command -v shasum >/dev/null 2>&1; then
      shasum -a 256 -c sums.tmp >/dev/null 2>&1
    else
      exit 1
    fi
  ) || {
    rm -f "$dir/sums.tmp"
    error_annotation "checksum mismatch for $asset (release tampered or truncated)"
    return 1
  }
  rm -f "$dir/sums.tmp"
  return 0
}

# Sets BIN. Dies (returns non-zero) with an annotation on an unsupported
# platform, a missing asset, or a checksum failure.
install_ctxspan() {
  local configured="${INPUT_BINARY_PATH:-}"
  if [ -n "$configured" ]; then
    if [ -x "$configured" ]; then
      BIN="$configured"
    elif command -v "$configured" >/dev/null 2>&1; then
      BIN=$(command -v "$configured")
    else
      error_annotation "binary-path is not executable: $configured"
      return 1
    fi
    CTXSPAN_VERSION=$("$BIN" --version 2>/dev/null | head -n 1 || true)
    return 0
  fi

  local os arch asset version base dir
  os=$(uname -s 2>/dev/null || echo unknown)
  arch=$(uname -m 2>/dev/null || echo unknown)
  case "$os" in
    Linux) os=linux ;;
    Darwin) os=macos ;;
    MINGW* | MSYS* | CYGWIN*) os=windows ;;
    *)
      error_annotation "unsupported OS for the prebuilt release: $os (use binary-path)"
      return 1
      ;;
  esac
  case "$arch" in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
  esac

  asset=$(ctxspan_asset_name "$os" "$arch") || {
    error_annotation "no prebuilt release asset for $os/$arch (use binary-path)"
    return 1
  }

  # Releases before the linux-* rename published ubuntu-* names; try the old
  # name when the canonical one is absent.
  local legacy=""
  case "$os:$arch" in
    linux:x86_64) legacy="ctxspan-ubuntu-x86_64" ;;
    linux:aarch64) legacy="ctxspan-ubuntu-aarch64" ;;
  esac

  version="${INPUT_VERSION:-latest}"
  if [ "$version" = "latest" ]; then
    base="https://github.com/e-sulimenko/ctxspan/releases/latest/download"
  else
    case "$version" in
      v*) : ;;
      *) version="v$version" ;;
    esac
    base="https://github.com/e-sulimenko/ctxspan/releases/download/$version"
  fi

  dir="${RUNNER_TEMP:-/tmp}/ctxspan-bin"
  mkdir -p "$dir" || {
    error_annotation "cannot create $dir"
    return 1
  }

  log "Downloading $asset from $base"
  if ! curl -fsSL --retry 3 --retry-delay 2 -o "$dir/$asset" "$base/$asset"; then
    if [ -n "$legacy" ] && curl -fsSL --retry 3 --retry-delay 2 -o "$dir/$legacy" "$base/$legacy" 2>/dev/null; then
      warn "this release has no $asset; using the legacy name $legacy"
      asset="$legacy"
    else
      error_annotation "cannot download $base/$asset (check version; set binary-path for self-hosted runners)"
      return 1
    fi
  fi

  if is_true "${INPUT_VERIFY_CHECKSUM:-true}"; then
    if curl -fsSL --retry 2 --retry-delay 1 -o "$dir/SHA256SUMS" "$base/SHA256SUMS" 2>/dev/null; then
      verify_sha256 "$dir" "$asset" || return 1
    else
      warn "release $version publishes no SHA256SUMS; skipping checksum (pin a version that publishes one)"
    fi
  else
    debug "checksum verification is disabled (verify-checksum=false)"
  fi

  local final="ctxspan"
  [ "$os" = "windows" ] && final="ctxspan.exe"
  mv "$dir/$asset" "$dir/$final" || return 1
  chmod +x "$dir/$final" 2>/dev/null || true
  BIN="$dir/$final"

  if [ -n "${GITHUB_PATH:-}" ]; then
    if command -v cygpath >/dev/null 2>&1; then
      cygpath -w "$dir" >>"$GITHUB_PATH"
    else
      printf '%s\n' "$dir" >>"$GITHUB_PATH"
    fi
  fi

  CTXSPAN_VERSION=$("$BIN" --version 2>/dev/null | head -n 1 || true)
  return 0
}
