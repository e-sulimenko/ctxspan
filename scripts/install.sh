#!/bin/sh
# ctxspan installer for macOS and Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/e-sulimenko/ctxspan/main/scripts/install.sh | sh
#   sh install.sh --version v0.10.0
#
# POSIX sh only: this file runs under dash, busybox ash and the bash 3.2 that
# macOS ships as /bin/sh. It never elevates privileges and never edits your
# shell rc files.
#
# Exit codes:
#   0 ok
#   1 usage error
#   2 unsupported platform
#   3 could not resolve the version or download a file
#   4 checksum failed or SHA256SUMS is missing an entry
#   5 install directory is not writable
#   6 the downloaded binary failed its smoke test
set -eu
umask 022

PROGRAM=ctxspan
DEFAULT_RELEASES="https://github.com/e-sulimenko/ctxspan/releases"

say() { printf '%s\n' "$*"; }
note() { printf 'ctxspan install: %s\n' "$*" >&2; }
die() {
  code=$1
  shift
  note "$*"
  exit "$code"
}

usage() {
  cat <<'EOF'
Usage: install.sh [OPTIONS]

  --version VERSION     Install a specific release (0.10.0 or v0.10.0). Default: latest.
  --prefix DIR          Install into DIR/bin (default: $HOME/.local).
  --install-dir DIR     Install directly into DIR (overrides --prefix).
  --releases-url URL    Release base URL (default: $CTXSPAN_RELEASES_URL or GitHub).
  --dry-run             Resolve the version and print the plan; write nothing.
  --uninstall           Remove the installed binary (same path rules); exit 0 if absent.
  --keep-prev           Keep the previous binary as ctxspan.prev.
  --force               Reinstall even when the installed version matches.
  -h, --help            This help.

Env: CTXSPAN_INSTALL_DIR   exact install directory (wins over flags)
     CTXSPAN_RELEASES_URL  mirror, e.g. https://example.com/ctxspan/releases
     CTXSPAN_OS / CTXSPAN_ARCH  test hooks only
     NO_COLOR, CI          suppress progress output

Exit: 0 ok · 1 usage · 2 unsupported platform · 3 resolve/download failed
      4 checksum failed/missing · 5 install dir not writable · 6 smoke test failed
EOF
}

want_version=""
prefix=""
install_dir=""
releases_url="${CTXSPAN_RELEASES_URL:-$DEFAULT_RELEASES}"
dry_run=0
uninstall=0
keep_prev=0
force=0

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      [ $# -ge 2 ] || die 1 "--version needs a value"
      want_version=$2
      shift 2
      ;;
    --version=*)
      want_version=${1#--version=}
      shift
      ;;
    --prefix)
      [ $# -ge 2 ] || die 1 "--prefix needs a value"
      prefix=$2
      shift 2
      ;;
    --prefix=*)
      prefix=${1#--prefix=}
      shift
      ;;
    --install-dir)
      [ $# -ge 2 ] || die 1 "--install-dir needs a value"
      install_dir=$2
      shift 2
      ;;
    --install-dir=*)
      install_dir=${1#--install-dir=}
      shift
      ;;
    --releases-url)
      [ $# -ge 2 ] || die 1 "--releases-url needs a value"
      releases_url=$2
      shift 2
      ;;
    --releases-url=*)
      releases_url=${1#--releases-url=}
      shift
      ;;
    --dry-run) dry_run=1; shift ;;
    --uninstall) uninstall=1; shift ;;
    --keep-prev) keep_prev=1; shift ;;
    --force | -f) force=1; shift ;;
    -h | --help) usage; exit 0 ;;
    -*) die 1 "unknown option: $1 (try --help)" ;;
    *) die 1 "unexpected argument: $1 (try --help)" ;;
  esac
done

if [ "$releases_url" = "" ]; then
  die 1 "--releases-url is empty"
fi
case "$releases_url" in
  */) releases_url=${releases_url%/} ;;
esac

if [ "$dry_run" -eq 1 ] && [ "$uninstall" -eq 1 ]; then
  die 1 "--dry-run and --uninstall cannot be combined"
fi

# --- install directory ----------------------------------------------------

if [ -n "${CTXSPAN_INSTALL_DIR:-}" ]; then
  dir=$CTXSPAN_INSTALL_DIR
elif [ -n "$install_dir" ]; then
  dir=$install_dir
elif [ -n "$prefix" ]; then
  dir=$prefix/bin
else
  [ -n "${HOME:-}" ] || die 5 "HOME is not set; pass --prefix or --install-dir"
  dir=$HOME/.local/bin
fi
[ -n "$dir" ] || die 1 "install directory is empty"

# --- uninstall (offline: no platform, version or network lookup) ----------

if [ "$uninstall" -eq 1 ]; then
  target="$dir/$PROGRAM"
  if [ -e "$target" ]; then
    installed=$("$target" --version 2>/dev/null | awk 'NR == 1 { print $2; exit }' || true)
    rm -f "$target" "$target.prev" || die 5 "cannot remove $target"
    if [ -n "$installed" ]; then
      say "removed ctxspan $installed -> $target"
    else
      say "removed $target"
    fi
  else
    say "nothing to remove: $target is absent"
  fi
  say "left in place: ~/.ctxspan/ (home config) and every repo .ctxspan/ graph; remove them by hand if you want a clean slate"
  exit 0
fi

# --- platform -------------------------------------------------------------

uname_s=${CTXSPAN_OS:-$(uname -s 2>/dev/null || echo unknown)}
uname_m=${CTXSPAN_ARCH:-$(uname -m 2>/dev/null || echo unknown)}

case "$uname_s" in
  Linux | linux) os=linux ;;
  Darwin | darwin | macos) os=macos ;;
  MINGW* | MSYS* | CYGWIN*)
    die 2 "Windows is not supported by install.sh; use Scoop (scoop install ctxspan) or scripts/install.ps1"
    ;;
  *) die 2 "unsupported OS: $uname_s (supported: linux, macos)" ;;
esac

case "$uname_m" in
  x86_64 | amd64) arch=x86_64 ;;
  arm64 | aarch64) arch=aarch64 ;;
  *) die 2 "unsupported architecture: $uname_m (supported: x86_64, aarch64)" ;;
esac

case "$os/$arch" in
  linux/x86_64) candidates="ctxspan-linux-x86_64 ctxspan-ubuntu-x86_64" ;;
  linux/aarch64) candidates="ctxspan-linux-aarch64 ctxspan-ubuntu-aarch64" ;;
  macos/aarch64) candidates="ctxspan-macos-aarch64" ;;
  macos/x86_64) candidates="ctxspan-macos-x86_64" ;;
  *) die 2 "no release asset for $os/$arch" ;;
esac

have() { command -v "$1" >/dev/null 2>&1; }

in_path() { # dir
  case ":${PATH:-}:" in
    *":$1:"*) return 0 ;;
    *) return 1 ;;
  esac
}

download() { # url dest
  if have curl; then
    curl -fsSL --retry 3 --retry-delay 2 --connect-timeout 20 -o "$2" "$1"
  elif have wget; then
    wget -q --tries=3 --timeout=20 -O "$2" "$1"
  else
    die 3 "curl or wget is required to download ctxspan"
  fi
}

# --- version --------------------------------------------------------------

resolve_latest() {
  case "$releases_url" in
    file://*)
      die 3 "latest needs an HTTP(S) releases URL; pass --version vX.Y.Z for a local mirror"
      ;;
  esac
  have curl || die 3 "installing the latest release needs curl (or pass --version)"
  effective=$(curl -fsSIL -o /dev/null -w '%{url_effective}' "$releases_url/latest") ||
    die 3 "cannot resolve the latest release at $releases_url/latest; pass --version vX.Y.Z"
  tag=${effective##*/}
  case "$tag" in
    v[0-9]*) ;;
    *) die 3 "latest resolved to '$tag', which is not a version tag; pass --version vX.Y.Z" ;;
  esac
  printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+([-.+][0-9A-Za-z.-]+)?$' ||
    die 3 "latest resolved to '$tag', which is not a version tag; pass --version vX.Y.Z"
}

if [ -n "$want_version" ]; then
  version=${want_version#v}
  printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-.+][0-9A-Za-z.-]+)?$' ||
    die 1 "not a version: $want_version (expected 0.10.0 or v0.10.0)"
  tag="v$version"
  url_base="$releases_url/download/$tag"
else
  resolve_latest
  version=${tag#v}
  url_base="$releases_url/download/$tag"
fi

# --- dry run --------------------------------------------------------------

if [ "$dry_run" -eq 1 ]; then
  say "version:     $version"
  say "platform:    $os/$arch"
  say "asset:       $candidates"
  say "url:         $url_base/<asset>"
  say "destination: $dir/$PROGRAM"
  if in_path "$dir"; then
    say "PATH:        $dir is already on PATH"
  else
    say "PATH:        $dir is not on PATH (add it after installing)"
  fi
  if [ -x "$dir/$PROGRAM" ]; then
    say "installed:   $("$dir/$PROGRAM" --version 2>/dev/null || echo unknown)"
  else
    say "installed:   none"
  fi
  say "dry run: nothing was written"
  exit 0
fi

# --- already installed ----------------------------------------------------

binary_version() { # path -> version or empty
  "$1" --version 2>/dev/null | awk 'NR == 1 { print $2; exit }'
}

if [ "$force" -eq 0 ] && [ -x "$dir/$PROGRAM" ]; then
  current=$(binary_version "$dir/$PROGRAM" || true)
  if [ "$current" = "$version" ]; then
    say "ctxspan $version is already installed at $dir/$PROGRAM (use --force to reinstall)"
    exit 0
  fi
fi

# --- install directory checks --------------------------------------------

if [ "$dir" = "/" ]; then
  die 5 "refusing to install into /"
fi
mkdir -p "$dir" 2>/dev/null || die 5 "cannot create $dir; run with a writable prefix (--prefix \"\$HOME/.local\") or create it as root yourself"
[ -d "$dir" ] || die 5 "$dir is not a directory"
[ -w "$dir" ] || die 5 "$dir is not writable; run with a writable prefix (--prefix \"\$HOME/.local\") or make it writable as root yourself"

# --- download -------------------------------------------------------------

tmp="$dir/.$PROGRAM.tmp.$$"
manifest="$tmp.SHA256SUMS"
cleanup() {
  rm -f "${tmp:-}" "${manifest:-}" 2>/dev/null || true
}
trap cleanup 0 HUP INT TERM

asset=""
for name in $candidates; do
  rm -f "$tmp"
  if download "$url_base/$name" "$tmp"; then
    asset=$name
    break
  fi
done
[ -n "$asset" ] || die 3 "cannot download $url_base/<asset> for $os/$arch (no such release file; check --version $version)"

download "$url_base/SHA256SUMS" "$manifest" ||
  die 4 "release $tag publishes no SHA256SUMS; refusing to install an unverified binary"

# --- checksum (fail closed) ----------------------------------------------

expected=$(awk -v a="$asset" '$2 == a { print $1; exit }' "$manifest")
[ -n "$expected" ] || die 4 "no entry for $asset in SHA256SUMS ($url_base/SHA256SUMS)"
[ ${#expected} -eq 64 ] || die 4 "malformed checksum for $asset in SHA256SUMS: $expected"
case "$expected" in
  *[!0-9a-fA-F]*) die 4 "malformed checksum for $asset in SHA256SUMS: $expected" ;;
esac

actual=""
if have sha256sum; then
  actual=$(sha256sum "$tmp" | awk '{ print $1 }')
elif have shasum; then
  actual=$(shasum -a 256 "$tmp" | awk '{ print $1 }')
elif have openssl; then
  actual=$(openssl dgst -sha256 "$tmp" | sed 's/^.*= //')
fi
[ -n "$actual" ] || die 4 "no sha256sum, shasum or openssl found to verify $asset"

if [ "$(printf '%s' "$actual" | tr 'A-F' 'a-f')" != "$(printf '%s' "$expected" | tr 'A-F' 'a-f')" ]; then
  die 4 "checksum mismatch for $asset
  expected: $expected
  actual:   $actual
  the download is truncated, corrupt, or from a different release; nothing was installed"
fi

# --- smoke test -----------------------------------------------------------

chmod 755 "$tmp" || die 5 "cannot mark $tmp executable"
smoke=$("$tmp" --version 2>/dev/null || true)
case "$smoke" in
  "$PROGRAM "*) ;;
  *) die 6 "the downloaded binary did not run ($url_base/$asset); wrong architecture or a corrupted file. Nothing was installed." ;;
esac
smoke_version=${smoke#ctxspan }
if [ "$smoke_version" != "$version" ]; then
  note "warning: release tag $tag, binary reports $smoke_version"
fi

# --- replace --------------------------------------------------------------

if [ "$keep_prev" -eq 1 ] && [ -x "$dir/$PROGRAM" ]; then
  cp -p "$dir/$PROGRAM" "$dir/$PROGRAM.prev" 2>/dev/null ||
    die 5 "cannot keep the previous binary at $dir/$PROGRAM.prev"
fi

mv -f "$tmp" "$dir/$PROGRAM" || die 5 "cannot move the binary into $dir"
chmod 755 "$dir/$PROGRAM" || die 5 "cannot mark $dir/$PROGRAM executable"

say "installed ctxspan $version -> $dir/$PROGRAM"
say "next: $PROGRAM setup (then restart your editor)"

if ! in_path "$dir"; then
  shell_name=$(basename "${SHELL:-sh}")
  case "$shell_name" in
    zsh) say "PATH: add this line to ~/.zshrc, then open a new terminal:
  export PATH=\"$dir:\$PATH\"" ;;
    fish) say "PATH: run once, then open a new terminal:
  fish_add_path \"$dir\"" ;;
    bash)
      case "$os" in
        macos) rc="~/.bash_profile" ;;
        *) rc="~/.bashrc" ;;
      esac
      say "PATH: add this line to $rc, then open a new terminal:
  export PATH=\"$dir:\$PATH\"" ;;
    *) say "PATH: add this line to your shell profile, then open a new terminal:
  export PATH=\"$dir:\$PATH\"" ;;
  esac
fi

exit 0
