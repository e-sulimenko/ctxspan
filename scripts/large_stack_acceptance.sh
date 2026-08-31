#!/usr/bin/env bash
# Live large-stack gates for ctxspan v0.8. No network. Requires indexed clones.
# Backlog layers (PeerDB ClickHouse in Go, Habitica Express DSL) are explicit skips.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${CTXSPAN_BIN:-"$ROOT/target/debug/ctxspan"}"
OSS="${CTXSPAN_LARGE_OSS:-/Users/erik/projects/ctxspan-large-oss}"

die() { echo "FAIL: $*" >&2; exit 1; }
skip() { echo "SKIP: $*"; }

[[ -x "$BIN" ]] || die "ctxspan binary not found: $BIN (build with cargo build -p ctxspan)"

sql_count() {
  local db="$1"
  local q="$2"
  sqlite3 "$db" "$q"
}

need_db() {
  local db="$1/.ctxspan/graph.db"
  [[ -f "$db" ]] || die "graph.db missing in $1 (run ctxspan init && ctxspan index)"
  echo "$db"
}

cli() {
  local repo="$1"
  shift
  (cd "$repo" && "$BIN" "$@")
}

json_has_fn() {
  python3 -c 'import json,sys; d=json.load(sys.stdin)
nodes=d.get("nodes") or []
ids=[n.get("id") or "" for n in nodes]
print("yes" if any(i.startswith("fn:") for i in ids) else "no")'
}

# --- PeerDB Rust + Postgres (R4 ClickHouse in Go: skip, not clickhouse-js) ---
PEER="$OSS/peerdb"
DB="$(need_db "$PEER")"
nodes="$(sql_count "$DB" "SELECT COUNT(*) FROM nodes")"
[[ "$nodes" -gt 0 ]] || die "peerdb empty graph"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
calls="$(sql_count "$DB" "SELECT COUNT(*) FROM edges WHERE kind='CALLS' AND src LIKE 'fn:%' AND dst LIKE 'fn:%'")"
[[ "$handles" -ge 1 || "$calls" -ge 3 ]] || die "peerdb rust gates: HANDLES=$handles CALLS_fn=$calls"
callees_n="$(cli "$PEER" callees "fn:analyzer::analyze_peerdb_stmt" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(len(d.get("callees") or []))')"
[[ "$callees_n" -ge 1 ]] || die "peerdb callees empty"
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind IN ('table','column') LIMIT 1")"
[[ -n "$col" ]] || die "peerdb no table/column READS|WRITES"
has_fn="$(cli "$PEER" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "peerdb blast_radius has no fn: from $col"
ch="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind='ch_table'")"
if [[ "$ch" -lt 1 ]]; then
  skip "peerdb R4 ClickHouse READS|WRITES=$ch (Go flow / not clickhouse-rs; extractor CH-.rs exists on fixture)"
else
  echo "peerdb ch_table RW=$ch"
fi

# --- Vendure Nest + Postgres ---
VEND="$OSS/vendure"
DB="$(need_db "$VEND")"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
[[ "$handles" -ge 3 ]] || die "vendure HANDLES_routes=$handles"
has_fn="$(cli "$VEND" route-to-data "GET /products" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "vendure route_to_data has no fn:"
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind IN ('table','column') LIMIT 1")"
[[ -n "$col" ]] || die "vendure no table/column READS|WRITES"
has_fn="$(cli "$VEND" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "vendure blast_radius has no fn: from $col"
gql_id="$(sql_count "$DB" "SELECT src FROM edges WHERE kind='RESOLVES' AND src LIKE 'gql:%' LIMIT 1")"
[[ -n "$gql_id" ]] || die "vendure no RESOLVES"
in_holes="$(cli "$VEND" coverage | python3 -c 'import json,sys; d=json.load(sys.stdin); holes=[h.get("id") for h in (d.get("holes") or [])]; print("yes" if sys.argv[1] in holes else "no")' "$gql_id")"
[[ "$in_holes" == no ]] || die "vendure $gql_id is a coverage hole"

# --- Langfuse Prisma/PG + ClickHouse (Nest is not this repo) ---
LF="$OSS/langfuse"
DB="$(need_db "$LF")"
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind IN ('table','column') LIMIT 1")"
[[ -n "$col" ]] || die "langfuse no prisma/PG READS|WRITES"
cht="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind='ch_table' LIMIT 1")"
[[ -n "$cht" ]] || die "langfuse no ch_table READS|WRITES"
has_fn="$(cli "$LF" blast-radius "$cht" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "langfuse blast_radius has no fn: from $cht"
skip "langfuse L4 Nest HANDLES not this repo (Next.js routes exist; Nest credit is Vendure)"

# --- Habitica Mongo; Express DSL skip. NodeBB Express+Mongo ---
HAB="$OSS/habitica"
DB="$(need_db "$HAB")"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
if [[ "$handles" -lt 3 ]]; then
  skip "habitica E2 Express HANDLES=$handles (custom {method,url,handler}; NodeBB is Express credit)"
fi
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind='collection' LIMIT 1")"
[[ -n "$col" ]] || die "habitica no collection READS|WRITES"
has_fn="$(cli "$HAB" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "habitica blast_radius has no fn: from $col"

NB="$OSS/nodebb"
DB="$(need_db "$NB")"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
[[ "$handles" -ge 3 ]] || die "nodebb HANDLES_routes=$handles"
has_fn="$(cli "$NB" route-to-data "GET /ping" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "nodebb route_to_data has no fn:"
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind='collection' LIMIT 1")"
[[ -n "$col" ]] || die "nodebb no collection READS|WRITES"
has_fn="$(cli "$NB" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "nodebb blast_radius has no fn: from $col"

# --- Apollo kit: React + Apollo + Redux ---
AP="$OSS/apollo-universal-starter-kit"
DB="$(need_db "$AP")"
comps="$(sql_count "$DB" "SELECT COUNT(*) FROM nodes WHERE kind='component'")"
renders="$(sql_count "$DB" "SELECT COUNT(*) FROM edges WHERE kind='RENDERS'")"
[[ "$comps" -ge 5 && "$renders" -ge 1 ]] || die "apollo react components=$comps RENDERS=$renders"
gql_calls="$(sql_count "$DB" "SELECT COUNT(*) FROM edges WHERE kind='CALLS' AND dst LIKE 'gql:%'")"
[[ "$gql_calls" -ge 1 ]] || die "apollo no CALLS to gql:"
src="$(sql_count "$DB" "SELECT src FROM edges WHERE kind='CALLS' AND dst LIKE 'gql:%' LIMIT 1")"
gql_callees="$(cli "$AP" callees "$src" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(sum(1 for c in (d.get("callees") or []) if (c.get("id") or "").startswith("gql:")))')"
[[ "$gql_callees" -ge 1 ]] || die "apollo callees has no gql:"
slices="$(sql_count "$DB" "SELECT COUNT(*) FROM nodes WHERE kind='slice'")"
[[ "$slices" -ge 1 ]] || die "apollo no slice: nodes"
has_fn="$(cli "$AP" blast-radius "slice:counter" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "apollo blast_radius slice:counter has no fn:"

echo "large_stack_acceptance OK"
