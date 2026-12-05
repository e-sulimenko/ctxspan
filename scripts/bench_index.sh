#!/usr/bin/env bash
# Cold/warm index benchmark with a median over several runs.
#
# Usage:
#   scripts/bench_index.sh --repo <path> [--repo <path> ...] \
#     [--jobs 1,2,4,8] [--runs 5] [--mode cold,warm] [--bin target/release/ctxspan]
#
# Each repo is copied to a temp dir first, so the source tree never gets a
# `.ctxspan/`. Output is a markdown table: files, nodes, edges, wall p50/p95,
# user CPU, RSS and speedup vs the smallest --jobs value.
set -euo pipefail

JOBS="1,2,4,8"
RUNS=5
MODE="cold,warm"
BIN=""
REPOS=()

while [ $# -gt 0 ]; do
  case "$1" in
    --repo) REPOS+=("$2"); shift 2 ;;
    --jobs) JOBS="$2"; shift 2 ;;
    --runs) RUNS="$2"; shift 2 ;;
    --mode) MODE="$2"; shift 2 ;;
    --bin) BIN="$2"; shift 2 ;;
    -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ ${#REPOS[@]} -eq 0 ]; then
  echo "at least one --repo is required" >&2
  exit 2
fi

if [ -z "$BIN" ]; then
  BIN="$(git rev-parse --show-toplevel 2>/dev/null || echo .)/target/release/ctxspan"
fi
if [ ! -x "$BIN" ]; then
  echo "binary not found: $BIN (run: cargo build --release -p ctxspan)" >&2
  exit 2
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ctxspan-bench.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
export CTXSPAN_HOME="$WORK/home"
mkdir -p "$CTXSPAN_HOME"

median() { sort -n | awk '{a[NR]=$1} END {if (NR==0) print 0; else if (NR%2) print a[(NR+1)/2]; else print (a[NR/2]+a[NR/2+1])/2}'; }
p95() { sort -n | awk '{a[NR]=$1} END {i=int((NR*95+99)/100); if (i<1) i=1; if (i>NR) i=NR; print a[i]}'; }

printf '| repo | jobs | mode | files | nodes | edges | wall p50 | wall p95 | user | rss | speedup |\n'
printf '|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|\n'

for REPO in "${REPOS[@]}"; do
  NAME="$(basename "$REPO")"
  COPY="$WORK/$NAME"
  rm -rf "$COPY"
  mkdir -p "$COPY"
  if git -C "$REPO" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    (cd "$REPO" && git ls-files -z | tar --null -T - -cf - | tar -xf - -C "$COPY")
  else
    tar --exclude=.git --exclude=.ctxspan --exclude=node_modules --exclude=target -cf - -C "$REPO" . \
      | tar -xf - -C "$COPY"
  fi

  BASE_COLD=""
  BASE_WARM=""
  for JOB in ${JOBS//,/ }; do
    for CURRENT in ${MODE//,/ }; do
      WALLS=""
      USERS=""
      RSSES=""
      JSON=""
      for RUN in $(seq 1 "$RUNS"); do
        if [ "$CURRENT" = "cold" ]; then
          rm -rf "$COPY/.ctxspan"
        fi
        TMP_TIME="$WORK/time.$RUN"
        # shellcheck disable=SC2086
        ( cd "$COPY" && /usr/bin/time -f '%e %U %M' -o "$TMP_TIME" \
            "$BIN" index . --jobs "$JOB" --json > "$WORK/report.json" 2>/dev/null )
        read -r WALL USER RSS < "$TMP_TIME"
        WALLS="$WALLS$WALL\n"
        USERS="$USERS$USER\n"
        RSSES="$RSSES$RSS\n"
        JSON="$WORK/report.json"
      done
      FILES="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["files_indexed"])' "$JSON")"
      NODES="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["nodes"])' "$JSON")"
      EDGES="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["edges"])' "$JSON")"
      P50="$(printf "$WALLS" | median)"
      P95="$(printf "$WALLS" | p95)"
      USR="$(printf "$USERS" | median)"
      RSS="$(printf "$RSSES" | median | cut -d. -f1)"
      if [ "$CURRENT" = "cold" ] && [ -z "$BASE_COLD" ]; then
        BASE_COLD="$P50"
      fi
      if [ "$CURRENT" = "warm" ] && [ -z "$BASE_WARM" ]; then
        BASE_WARM="$P50"
      fi
      BASE_WALL="$BASE_COLD"
      [ "$CURRENT" = "warm" ] && BASE_WALL="$BASE_WARM"
      if [ -n "$BASE_WALL" ] && awk "BEGIN{exit !($P50>0)}"; then
        SPEED="$(awk "BEGIN{printf \"%.2fx\", $BASE_WALL/$P50}")"
      else
        SPEED="-"
      fi
      printf '| %s | %s | %s | %s | %s | %s | %ss | %ss | %ss | %s MB | %s |\n' \
        "$NAME" "$JOB" "$CURRENT" "$FILES" "$NODES" "$EDGES" "$P50" "$P95" "$USR" \
        "$(awk "BEGIN{printf \"%.0f\", $RSS/1024}")" "$SPEED"
    done
  done
done
