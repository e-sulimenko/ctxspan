#!/usr/bin/env bash
# Live production gates for ctxspan v0.7. No network. Requires indexed clones.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${CTXSPAN_BIN:-"$ROOT/target/debug/ctxspan"}"
OSS="${CTXSPAN_PROD_OSS:-/Users/erik/projects/ctxspan-prod-oss}"

die() { echo "FAIL: $*" >&2; exit 1; }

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

# --- Rust ---
RUST="$OSS/realworld-axum-sqlx"
DB="$(need_db "$RUST")"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
calls="$(sql_count "$DB" "SELECT COUNT(*) FROM edges WHERE kind='CALLS' AND src LIKE 'fn:%' AND dst LIKE 'fn:%'")"
[[ "$handles" -ge 1 || "$calls" -ge 3 ]] || die "rust gates: HANDLES_routes=$handles CALLS_fn=$calls"
callees_n="$(cli "$RUST" callees "fn:realworld-axum-sqlx::http::articles::article_by_id" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(len(d.get("callees") or []))')"
[[ "$callees_n" -ge 1 ]] || die "rust callees empty"

# --- Nest ---
NEST="$OSS/nestjs-boilerplate"
DB="$(need_db "$NEST")"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
[[ "$handles" -ge 3 ]] || die "nest HANDLES_routes=$handles"
origin="$(cli "$NEST" route-to-data "POST /auth/email/login" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d.get("origin") or "")')"
[[ "$origin" == *auth/email/login* ]] || die "nest route_to_data origin=$origin"
has_fn="$(cli "$NEST" route-to-data "POST /auth/email/login" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "nest route_to_data has no fn:"

# --- Postgres (same Nest repo) ---
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind IN ('table','column') LIMIT 1")"
[[ -n "$col" ]] || die "postgres no table/column READS|WRITES"
has_fn="$(cli "$NEST" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "postgres blast_radius has no fn: from $col"

# --- Express (hackathon-starter; swap from gothinkster anon handlers) ---
EXPRESS="$OSS/hackathon-starter"
DB="$(need_db "$EXPRESS")"
handles="$(sql_count "$DB" "SELECT COUNT(*) FROM edges e JOIN nodes n ON n.id=e.src WHERE e.kind='HANDLES' AND n.kind='route'")"
[[ "$handles" -ge 3 ]] || die "express HANDLES_routes=$handles"
has_fn="$(cli "$EXPRESS" route-to-data "GET /login" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "express route_to_data has no fn:"

# --- React ---
REACT="$OSS/bulletproof-react"
DB="$(need_db "$REACT")"
comps="$(sql_count "$DB" "SELECT COUNT(*) FROM nodes WHERE kind='component'")"
renders="$(sql_count "$DB" "SELECT COUNT(*) FROM edges WHERE kind='RENDERS'")"
[[ "$comps" -ge 5 && "$renders" -ge 1 ]] || die "react components=$comps RENDERS=$renders"
cmp="$(sql_count "$DB" "SELECT id FROM nodes WHERE kind='component' LIMIT 1")"
neigh="$(cli "$REACT" neighbors "$cmp" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(len(d.get("nodes") or [])+len(d.get("edges") or []))')"
[[ "$neigh" -ge 1 ]] || die "react neighbors empty"

# --- GraphQL ---
GQL="$OSS/nestjs-prisma-starter"
DB="$(need_db "$GQL")"
gql_id="$(sql_count "$DB" "SELECT src FROM edges WHERE kind='RESOLVES' AND src LIKE 'gql:%' LIMIT 1")"
[[ -n "$gql_id" ]] || die "graphql no RESOLVES"
in_holes="$(cli "$GQL" coverage | python3 -c 'import json,sys; d=json.load(sys.stdin); holes=[h.get("id") for h in (d.get("holes") or [])]; print("yes" if sys.argv[1] in holes else "no")' "$gql_id")"
[[ "$in_holes" == no ]] || die "graphql $gql_id is a coverage hole"

# --- Apollo ---
APOLLO="$OSS/fullstack-tutorial"
DB="$(need_db "$APOLLO")"
src="$(sql_count "$DB" "SELECT src FROM edges WHERE kind='CALLS' AND dst LIKE 'gql:%' LIMIT 1")"
[[ -n "$src" ]] || die "apollo no CALLS to gql:"
gql_callees="$(cli "$APOLLO" callees "$src" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(sum(1 for c in (d.get("callees") or []) if (c.get("id") or "").startswith("gql:")))')"
[[ "$gql_callees" -ge 1 ]] || die "apollo callees has no gql:"

# --- Mongo (same hackathon-starter) ---
DB="$(need_db "$EXPRESS")"
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind='collection' LIMIT 1")"
[[ -n "$col" ]] || die "mongo no collection READS|WRITES"
has_fn="$(cli "$EXPRESS" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "mongo blast_radius has no fn: from $col"

# --- ClickHouse ---
CH="$OSS/clickhouse-js"
DB="$(need_db "$CH")"
col="$(sql_count "$DB" "SELECT e.dst FROM edges e JOIN nodes n ON n.id=e.dst WHERE e.kind IN ('READS','WRITES') AND n.kind='ch_table' LIMIT 1")"
[[ -n "$col" ]] || die "clickhouse no ch_table READS|WRITES"
has_fn="$(cli "$CH" blast-radius "$col" | json_has_fn)"
[[ "$has_fn" == yes ]] || die "clickhouse blast_radius has no fn: from $col"

# --- serve without --config from a subfolder ---
python3 - "$BIN" "$EXPRESS/controllers" <<'PY'
import json, subprocess, sys, time
from pathlib import Path
bin_path, cwd = sys.argv[1], sys.argv[2]
proc = subprocess.Popen(
    [bin_path, "serve"],
    cwd=cwd,
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)
assert proc.stdin and proc.stdout

def send(obj):
    proc.stdin.write(json.dumps(obj) + "\n")
    proc.stdin.flush()

def wait_id(want):
    deadline = time.time() + 20
    while time.time() < deadline:
        line = proc.stdout.readline()
        if not line:
            raise SystemExit("serve stdout closed")
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("id") == want:
            return msg
    raise SystemExit("timeout waiting for MCP id")

send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
    "protocolVersion": "2024-11-05",
    "capabilities": {},
    "clientInfo": {"name": "prod-acceptance", "version": "0.0.0"},
}})
init = wait_id(1)
if "result" not in init:
    raise SystemExit(f"initialize failed: {init}")
send({"jsonrpc": "2.0", "method": "notifications/initialized"})
send({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "stats", "arguments": {}}})
resp = wait_id(2)
text = resp["result"]["content"][0]["text"]
stats = json.loads(text)
if int(stats.get("total_nodes") or 0) < 1:
    raise SystemExit(f"serve stats empty: {stats}")
proc.kill()
proc.wait(timeout=5)
print("serve_without_config_ok", Path(cwd).name, "nodes", stats["total_nodes"])
PY

echo "prod_acceptance OK"
