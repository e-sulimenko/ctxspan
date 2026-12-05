#!/bin/sh
# Offline acceptance tests for scripts/install.sh.
#
# No external network: assets come from a file:// mirror and from a local
# HTTP server that answers /releases/latest with a 302, like GitHub does.
#
#   sh scripts/tests/install_test.sh
#   CTXSPAN_TEST_BINARY=target/debug/ctxspan sh scripts/tests/install_test.sh
#
# The default fixture is a small POSIX script that reports `ctxspan 0.0.0`, so
# the checksum, atomic-replace and smoke paths run without a Rust build. When
# CTXSPAN_TEST_BINARY points at a real binary, one extra case installs it.
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
INSTALL="$ROOT/scripts/install.sh"
SERVER="$ROOT/scripts/tests/fake_release_server.py"
tmp=${TMPDIR:-/tmp}/ctxspan-install-test.$$
mkdir -p "$tmp" || exit 1

server_pid=""
cleanup() {
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
  rm -rf "$tmp"
}
trap cleanup 0 HUP INT TERM

REL="$tmp/releases"
FIX=""
VERSION=""

stub="$tmp/stub"
cat >"$stub" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  echo "ctxspan 0.0.0"
fi
exit 0
EOF
chmod 755 "$stub"

if [ -n "${CTXSPAN_TEST_BINARY:-}" ]; then
  [ -x "$CTXSPAN_TEST_BINARY" ] || { echo "CTXSPAN_TEST_BINARY is not executable: $CTXSPAN_TEST_BINARY"; exit 1; }
  source_bin=$CTXSPAN_TEST_BINARY
  VERSION=$("$source_bin" --version | awk 'NR == 1 { print $2 }')
  [ -n "$VERSION" ] || { echo "CTXSPAN_TEST_BINARY did not print a version"; exit 1; }
else
  source_bin=$stub
  VERSION=0.0.0
fi
FIX="$REL/download/v$VERSION"
mkdir -p "$FIX"

make_assets() {
  for a in ctxspan-linux-x86_64 ctxspan-linux-aarch64 ctxspan-ubuntu-x86_64 \
    ctxspan-ubuntu-aarch64 ctxspan-macos-aarch64 ctxspan-macos-x86_64; do
    cp "$source_bin" "$FIX/$a"
    chmod 755 "$FIX/$a"
  done
}

make_sums() {
  (
    cd "$FIX" || exit 1
    if command -v sha256sum >/dev/null 2>&1; then
      sha256sum ctxspan-* >SHA256SUMS
    else
      shasum -a 256 ctxspan-* >SHA256SUMS
    fi
  )
}

sha_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  else
    shasum -a 256 "$1" | awk '{ print $1 }'
  fi
}

make_assets
make_sums

total=0
failed=0
ok() {
  total=$((total + 1))
  printf 'ok   %s\n' "$1"
}
bad() {
  total=$((total + 1))
  failed=$((failed + 1))
  printf 'FAIL %s\n' "$1"
  [ -n "${output:-}" ] && printf '     %s\n' "$(printf '%s' "$output" | tr '\n' '|')"
}

run_install() {
  output=$(sh "$INSTALL" "$@" 2>&1)
  rc=$?
}

# 1. pinned install over file://
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p1"
if [ "$rc" -eq 0 ] && [ -x "$tmp/p1/bin/ctxspan" ] &&
  [ "$("$tmp/p1/bin/ctxspan" --version)" = "ctxspan $VERSION" ]; then
  ok "pinned install from file:// ($rc)"
else
  bad "pinned install from file:// (rc=$rc)"
fi

# 2. latest through the local 302 server
python3 "$SERVER" "$tmp" "v$VERSION" >"$tmp/server.log" 2>&1 &
server_pid=$!
i=0
while [ ! -s "$tmp/server.log" ] && [ "$i" -lt 50 ]; do
  sleep 0.1
  i=$((i + 1))
done
port=$(awk 'NR == 1 { print $1 }' "$tmp/server.log")
if [ -n "$port" ]; then
  run_install --releases-url "http://127.0.0.1:$port/releases" --prefix "$tmp/p2"
  if [ "$rc" -eq 0 ] && [ "$("$tmp/p2/bin/ctxspan" --version)" = "ctxspan $VERSION" ]; then
    ok "latest resolves through a 302 redirect ($rc)"
  else
    bad "latest resolves through a 302 redirect (rc=$rc)"
  fi
else
  bad "fake release server did not print a port"
fi

# 3. checksum mismatch: old binary stays, temp files are gone
before=$(sha_of "$tmp/p1/bin/ctxspan")
cp "$stub" "$FIX/ctxspan-linux-x86_64"
printf 'corrupt' >>"$FIX/ctxspan-linux-x86_64"
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p1" --force
after=$(sha_of "$tmp/p1/bin/ctxspan")
leftover=$(find "$tmp/p1/bin" -name '.ctxspan.tmp.*' 2>/dev/null | head -n 1)
if [ "$rc" -eq 4 ] && [ "$before" = "$after" ] && [ -z "$leftover" ]; then
  ok "checksum mismatch exits 4, keeps the old binary, removes temp files"
else
  bad "checksum mismatch (rc=$rc, changed=$([ "$before" = "$after" ] && echo no || echo yes), temp='$leftover')"
fi
make_assets
make_sums

# 4. manifest without an entry for this asset
(
  cd "$FIX" || exit 1
  awk '$2 != "ctxspan-linux-x86_64"' SHA256SUMS >SHA256SUMS.new && mv SHA256SUMS.new SHA256SUMS
)
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p4"
if [ "$rc" -eq 4 ] && [ ! -e "$tmp/p4/bin/ctxspan" ]; then
  ok "missing SHA256SUMS entry exits 4"
else
  bad "missing SHA256SUMS entry (rc=$rc)"
fi
make_sums

# 5. no manifest at all: fail closed
mv "$FIX/SHA256SUMS" "$tmp/SHA256SUMS.bak"
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p5"
if [ "$rc" -eq 4 ] && [ ! -e "$tmp/p5/bin/ctxspan" ]; then
  ok "missing SHA256SUMS exits 4 (fail closed)"
else
  bad "missing SHA256SUMS (rc=$rc)"
fi
mv "$tmp/SHA256SUMS.bak" "$FIX/SHA256SUMS"

# 6. no asset for the pinned version
run_install --version v99.99.99 --releases-url "file://$REL" --prefix "$tmp/p6"
if [ "$rc" -eq 3 ] && [ ! -e "$tmp/p6/bin/ctxspan" ]; then
  ok "missing release asset exits 3"
else
  bad "missing release asset (rc=$rc)"
fi

# 7. unsupported OS
CTXSPAN_OS=freebsd sh "$INSTALL" --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p7" >/dev/null 2>&1
rc=$?
if [ "$rc" -eq 2 ] && [ ! -e "$tmp/p7" ]; then
  ok "unsupported OS exits 2 and writes nothing"
else
  bad "unsupported OS (rc=$rc)"
fi

# 8. unsupported architecture
CTXSPAN_ARCH=ppc64 sh "$INSTALL" --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p8" >/dev/null 2>&1
rc=$?
if [ "$rc" -eq 2 ] && [ ! -e "$tmp/p8" ]; then
  ok "unsupported architecture exits 2"
else
  bad "unsupported architecture (rc=$rc)"
fi

# 9. dry run writes nothing
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p9" --dry-run
if [ "$rc" -eq 0 ] && [ ! -e "$tmp/p9" ]; then
  ok "--dry-run exits 0 and creates nothing"
else
  bad "--dry-run (rc=$rc, exists=$([ -e "$tmp/p9" ] && echo yes || echo no))"
fi

# 10. unwritable prefix
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix /proc/ctxspan
if [ "$rc" -eq 5 ]; then
  ok "unwritable prefix exits 5"
else
  bad "unwritable prefix (rc=$rc)"
fi

# 11. PATH hint only when the directory is not on PATH
saved_path=$PATH
PATH=/usr/bin:/bin
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p11"
hint_missing="no"
case "$output" in *"PATH: add"*) hint_missing="yes" ;; esac
PATH="$tmp/p1/bin:$saved_path"
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p1" --force
hint_present="no"
case "$output" in *"PATH: add"*) hint_present="yes" ;; esac
PATH=$saved_path
if [ "$hint_missing" = "yes" ] && [ "$hint_present" = "no" ]; then
  ok "PATH hint appears only when the directory is missing from PATH"
else
  bad "PATH hint (missing=$hint_missing, present_when_on_path=$hint_present)"
fi

# 12. uninstall works offline and removes ctxspan.prev; absent binary is fine
touch "$tmp/p1/bin/ctxspan.prev"
run_install --uninstall --prefix "$tmp/p1" --releases-url "http://127.0.0.1:1/releases"
if [ "$rc" -eq 0 ] && [ ! -e "$tmp/p1/bin/ctxspan" ] && [ ! -e "$tmp/p1/bin/ctxspan.prev" ]; then
  ok "--uninstall removes the binary and ctxspan.prev without network"
else
  bad "--uninstall offline (rc=$rc)"
fi
run_install --uninstall --prefix "$tmp/p1" --releases-url "http://127.0.0.1:1/releases"
if [ "$rc" -eq 0 ]; then
  ok "--uninstall on an absent binary exits 0"
else
  bad "second --uninstall (rc=$rc)"
fi

# 13. already installed
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p1"
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p1"
case "$output" in
  *"already installed"*) ok "reinstall of the same version reports already installed" ;;
  *) bad "already installed message missing (rc=$rc)" ;;
esac

# 14. --keep-prev keeps the previous binary
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p1" --force --keep-prev
if [ "$rc" -eq 0 ] && [ -x "$tmp/p1/bin/ctxspan.prev" ]; then
  ok "--keep-prev writes ctxspan.prev"
else
  bad "--keep-prev (rc=$rc)"
fi

# 15. the installer never invokes sudo
if grep -n 'sudo' "$INSTALL" >/dev/null 2>&1; then
  bad "install.sh mentions sudo"
else
  ok "install.sh contains no sudo"
fi

# 16. POSIX and bash syntax, shellcheck when present
syntax_ok=1
sh -n "$INSTALL" || syntax_ok=0
if command -v bash >/dev/null 2>&1; then bash -n "$INSTALL" || syntax_ok=0; fi
if command -v shellcheck >/dev/null 2>&1; then
  shellcheck -s sh "$INSTALL" >/dev/null 2>&1 || syntax_ok=0
fi
if [ "$syntax_ok" -eq 1 ]; then
  ok "sh -n, bash -n and shellcheck -s sh are clean (shellcheck when installed)"
else
  bad "shell syntax check"
fi

# 17. env overrides win over flags
CTXSPAN_INSTALL_DIR="$tmp/envdir" CTXSPAN_RELEASES_URL="file://$REL" \
  sh "$INSTALL" --version "v$VERSION" --prefix "$tmp/ignored" >/dev/null 2>&1
rc=$?
if [ "$rc" -eq 0 ] && [ -x "$tmp/envdir/ctxspan" ] && [ ! -e "$tmp/ignored" ]; then
  ok "CTXSPAN_INSTALL_DIR / CTXSPAN_RELEASES_URL win over flags"
else
  bad "env overrides (rc=$rc)"
fi

# 18. latest on a file:// mirror cannot be resolved
run_install --releases-url "file://$REL" --prefix "$tmp/p18"
if [ "$rc" -eq 3 ]; then
  ok "latest on file:// exits 3 with a pin hint"
else
  bad "latest on file:// (rc=$rc)"
fi

# 19. --install-dir wins over --prefix and accepts spaces
run_install --version "v$VERSION" --releases-url "file://$REL" --install-dir "$tmp/dir with space" --prefix "$tmp/ignored2"
if [ "$rc" -eq 0 ] && [ -x "$tmp/dir with space/ctxspan" ] && [ ! -e "$tmp/ignored2" ]; then
  ok "--install-dir installs directly and handles spaces"
else
  bad "--install-dir (rc=$rc)"
fi

# 20. a file that cannot run fails the smoke test (exit 6)
cp "$stub" "$FIX/ctxspan-linux-x86_64"
printf 'this is not an executable\n' >"$FIX/ctxspan-linux-x86_64"
chmod 755 "$FIX/ctxspan-linux-x86_64"
make_sums
run_install --version "v$VERSION" --releases-url "file://$REL" --prefix "$tmp/p20"
leftover=$(find "$tmp/p20/bin" -name '.ctxspan.tmp.*' 2>/dev/null | head -n 1)
if [ "$rc" -eq 6 ] && [ ! -e "$tmp/p20/bin/ctxspan" ] && [ -z "$leftover" ]; then
  ok "a non-runnable download exits 6 and installs nothing"
else
  bad "smoke test failure (rc=$rc, temp='$leftover')"
fi
make_assets
make_sums

printf '\n%d checks, %d failed\n' "$total" "$failed"
[ "$failed" -eq 0 ]
