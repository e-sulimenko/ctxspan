#!/usr/bin/env bash
# Demo: what a change touches, on two bundled fixtures.
# Temp copies only: no .ctxspan/ in the repository, no network.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FULLSTACK="$ROOT/fixtures/fullstack-slice"
DATA="$ROOT/fixtures/data-slice"

STRICT=0
KEEP=0

usage() {
  cat <<'TXT'
Usage: bash scripts/demo.sh [--strict] [--keep]

  --strict   treat skipped steps as failures (use in CI once `impact` exists)
  --keep     keep the temporary directory and print its path

Env:
  CTXSPAN_BIN   ctxspan binary (default: target/debug, target/release, then PATH)
TXT
}

for arg in "$@"; do
  case "$arg" in
    --strict) STRICT=1 ;;
    --keep) KEEP=1 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'demo: unknown argument: %s\n' "$arg" >&2; usage >&2; exit 2 ;;
  esac
done

step=0
skipped=0
fail() { printf '\ndemo: FAIL: %s\n' "$*" >&2; exit 1; }
note() { printf 'demo: %s\n' "$*"; }
banner() { step=$((step + 1)); printf '\n== %d. %s ==\n' "$step" "$*"; }

if [[ -n "${CTXSPAN_BIN:-}" ]]; then
  BIN="$CTXSPAN_BIN"
else
  BIN=""
  for candidate in \
    "$ROOT/target/debug/ctxspan" "$ROOT/target/debug/ctxspan.exe" \
    "$ROOT/target/release/ctxspan" "$ROOT/target/release/ctxspan.exe"; do
    if [[ -x "$candidate" ]]; then BIN="$candidate"; break; fi
  done
  if [[ -z "$BIN" ]]; then BIN="$(command -v ctxspan || true)"; fi
fi
if [[ -z "${BIN:-}" || ! -x "$BIN" ]]; then
  fail "no ctxspan binary. Build it with 'cargo build -p ctxspan' or set CTXSPAN_BIN=/path/to/ctxspan"
fi
[[ "$BIN" = /* ]] || BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"

for dir in "$FULLSTACK" "$DATA"; do
  [[ -d "$dir" ]] || fail "fixture not found: $dir (run from the ctxspan repository root)"
done
[[ -f "$FULLSTACK/src/users.ts" ]] || fail "fixture is incomplete: $FULLSTACK/src/users.ts missing"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ctxspan-demo.XXXXXX")" || fail "mktemp -d failed (TMPDIR=${TMPDIR:-})"
cleanup() {
  if [[ "$KEEP" -eq 1 ]]; then
    note "temp dir kept: $WORK"
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT
export CTXSPAN_HOME="$WORK/home"
mkdir -p "$CTXSPAN_HOME"

for pair in "fullstack:$FULLSTACK" "data:$DATA"; do
  name="${pair%%:*}"
  src="${pair#*:}"
  cp -R "$src" "$WORK/$name" || fail "cannot copy fixture $src"
  rm -rf "$WORK/$name/.ctxspan"
done

note "binary: $BIN"
note "work dir: $WORK (removed on exit)"

run() {
  local dir="$1"
  shift
  ( cd "$dir" && "$BIN" "$@" )
}

capture() {
  local dir="$1"
  shift
  local out err
  err="$WORK/stderr.txt"
  if ! out="$( cd "$dir" && "$BIN" "$@" 2>"$err" )"; then
    sed 's/^/demo:   /' "$err" >&2 || true
    fail "command failed: ctxspan $* (in ${dir#"$WORK"/})"
  fi
  printf '%s' "$out"
}

need() {
  local haystack="$1"
  local needle="$2"
  local what="$3"
  case "$haystack" in
    *"$needle"*) : ;;
    *) fail "$what: expected '$needle' in the answer. Got: $(printf '%s' "$haystack" | head -c 300)" ;;
  esac
}

show() {
  if command -v python3 >/dev/null 2>&1; then
    python3 -c '
import json, sys, collections
d = json.load(sys.stdin)
if "holes" in d:
    s = d.get("summary") or {}
    print("holes: %d (routes %d, tables %d, collections %d, gql %d)" % (
        s.get("total_holes", 0), s.get("route_without_handles", 0),
        s.get("table_without_reads_writes", 0),
        s.get("collection_without_reads_writes", 0),
        s.get("gql_without_resolves", 0)))
    for h in (d.get("holes") or [])[:10]:
        print("  %-24s missing %-14s %s" % (h.get("id"), h.get("missing"), h.get("path", "")))
elif "summary" in d and "edges" in d:
    print(d["summary"])
    groups = collections.OrderedDict()
    for n in d.get("nodes") or []:
        groups.setdefault(n.get("kind"), []).append(n)
    for kind, nodes in groups.items():
        label = lambda n: (n.get("id") if n.get("kind") in ("table", "column", "collection", "ch_table") else n.get("name")) or n.get("id") or ""
        names = ", ".join(label(n) for n in nodes[:4])
        more = "" if len(nodes) <= 4 else ", +%d" % (len(nodes) - 4)
        print("  %-10s %2d  %s%s" % (kind, len(nodes), names, more))
    print("  advisory: " + (d.get("advisory") or ""))
elif "origin" in d and "edges" in d:
    origin = d.get("origin")
    print("%s  [%s, partial=%s]" % (origin, d.get("status"), str(d.get("partial")).lower()))
    edges = d.get("edges") or []
    width = min(max([len(e.get("dst") or e.get("src") or "") for e in edges] + [14]) + 2, 34)

    def bucket(e):
        if e.get("src") == origin:
            return 0
        if e.get("dst") == origin:
            return 2
        return 1

    for e in sorted(edges, key=bucket):
        p = e.get("provenance") or {}
        where = ("%s:%s" % (p.get("file", ""), p.get("line", ""))) if p else ""
        b = bucket(e)
        if b == 2:
            print("  <- %-8s%-*s %s" % (e.get("kind"), width, e.get("src", ""), where))
        else:
            indent = "    " if b == 1 else "  "
            print("%s%-8s%-*s %s" % (indent, e.get("kind"), width, e.get("dst", ""), where))
else:
    print(json.dumps(d, indent=2, sort_keys=True))
'
  else
    note "python3 not found - printing raw JSON"
    cat
  fi
}

banner "index two fixture repos (temp copies)"
run "$WORK/fullstack" init . || fail "ctxspan init failed (fullstack)"
run "$WORK/fullstack" index . || fail "ctxspan index failed (fullstack)"
run "$WORK/data" init . || fail "ctxspan init failed (data)"
run "$WORK/data" index . || fail "ctxspan index failed (data)"

banner "route -> handler -> data"
out="$(capture "$WORK/fullstack" route-to-data "POST /api/users")"
need "$out" 'route:POST /api/users' "route-to-data"
need "$out" 'fn:src/users.ts#createUser' "route-to-data"
need "$out" 'column:public.users.user_id' "route-to-data"
printf '%s\n' "$out" | show
note "Handled by createUser; it writes the table and the column."
note "The caller is the React form in src/RegisterForm.tsx (http-client)."

banner "one column -> what may be affected"
out="$(capture "$WORK/fullstack" blast-radius column:public.users.user_id)"
need "$out" 'possibly_affected:' "blast-radius"
need "$out" 'route:POST /api/users' "blast-radius"
need "$out" 'component:src/RegisterForm.tsx#RegisterForm' "blast-radius"
printf '%s\n' "$out" | show
note "Ranked by distance. The advisory line lists what static analysis can miss."

banner "a changed file -> ranked impact"
if "$BIN" impact --help >/dev/null 2>&1; then
  json="$(capture "$WORK/fullstack" impact --files src/users.ts --format json)"
  need "$json" 'route:POST /api/users' "impact"
  need "$json" 'column:public.users.user_id' "impact"
  need "$json" 'advisory' "impact"
  markdown="$(capture "$WORK/fullstack" impact --files src/users.ts --format markdown)"
  printf '%s\n' "$markdown"
  note "impact starts from a file (or a diff), not from a node id."
else
  skipped=$((skipped + 1))
  note "SKIP: this build has no 'impact' subcommand (P-01 not merged)."
  note "      The node-level answer above is the same information for one node."
  note "      Run with --strict to make this fatal."
fi

banner "holes: what the graph knows it does not know"
out="$(capture "$WORK/data" coverage)"
need "$out" 'table:public.orders' "coverage"
need "$out" 'READS|WRITES' "coverage"
printf '%s\n' "$out" | show
note "orders exists in a migration and nothing in the fixture reads or writes it."
note "A hole means 'not found', not 'nothing to check'."

if [[ "$STRICT" -eq 1 && "$skipped" -gt 0 ]]; then
  fail "--strict: $skipped step(s) skipped"
fi
printf '\ndemo: OK - %d steps, %d skipped, %ss\n' "$step" "$skipped" "$SECONDS"
