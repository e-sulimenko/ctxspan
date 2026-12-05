#!/usr/bin/env bash
# End-to-end dry run of scripts/action/impact.sh against a temporary git repo.
#
# Uses the locally built binary (CTXSPAN_BIN or target/debug/ctxspan), a fake
# GH token-free environment and CTXSPAN_ACTION_DRY_RUN=1 for the comment path.
# No network: the binary is never downloaded.
set -uo pipefail

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ACTION_DIR=$(CDPATH= cd -- "$HERE/.." && pwd)
REPO_ROOT=$(CDPATH= cd -- "$ACTION_DIR/../.." && pwd)
BIN=${CTXSPAN_BIN:-$REPO_ROOT/target/debug/ctxspan}

# shellcheck source=../lib.sh
. "$ACTION_DIR/lib.sh"

FAILS=0
ok() { printf 'ok   %s\n' "$1"; }
fail() {
  printf 'FAIL %s\n' "$1"
  FAILS=$((FAILS + 1))
}
expect_eq() { # actual expected name
  if [ "$1" = "$2" ]; then ok "$3"; else fail "$3 (expected [$2], got [$1])"; fi
}
expect_contains() { # haystack needle name
  case "$1" in
    *"$2"*) ok "$3" ;;
    *) fail "$3 (missing [$2])" ;;
  esac
}

if [ ! -x "$BIN" ]; then
  printf 'error: %s is missing; run `cargo build -p ctxspan` or set CTXSPAN_BIN\n' "$BIN" >&2
  exit 1
fi
BIN=$(CDPATH= cd -- "$(dirname -- "$BIN")" && pwd)/$(basename "$BIN")

TMP=$(mktemp -d "${TMPDIR:-/tmp}/ctxspan-e2e.XXXXXX")
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

REPO="$TMP/repo"
mkdir -p "$REPO"
cp -R "$REPO_ROOT/fixtures/fullstack-slice/." "$REPO/"
mkdir -p "$REPO/.ctxspan"
printf 'version: 1\nroot: ..\n' >"$REPO/.ctxspan/ctxspan.yaml"
(
  cd "$REPO" || exit 1
  git init -q
  git config user.email test@example.com
  git config user.name test
  git add -A
  git commit -qm one
  printf '\n// p05 dry-run change\n' >>src/users.ts
  git add -A
  git commit -qm two
)
BASE_SHA=$(cd "$REPO" && git rev-parse HEAD~1)
HEAD_SHA=$(cd "$REPO" && git rev-parse HEAD)
printf '{"pull_request":{"number":7,"base":{"sha":"%s"}},"repository":{"default_branch":"main"}}\n' \
  "$BASE_SHA" >"$TMP/event.json"

OUT=""
SUMMARY=""
RUNNER=""

run_action() { # name base failon comment binary maxcomment on_error
  local name="$1" base="$2" failon="$3" comment="$4" binary="$5" maxcomment="$6"
  local on_error="${7:-fail}"
  RUNNER="$TMP/runner-$name"
  mkdir -p "$RUNNER"
  OUT="$TMP/out-$name.txt"
  SUMMARY="$TMP/summary-$name.md"
  : >"$OUT"
  : >"$SUMMARY"

  set +e
  env \
    PATH="$PATH" \
    CTXSPAN_HOME="$TMP/home" \
    GITHUB_ACTIONS=false \
    CI=true \
    NO_COLOR=1 \
    GITHUB_WORKSPACE="$REPO" \
    GITHUB_EVENT_PATH="$TMP/event.json" \
    GITHUB_REPOSITORY="owner/repo" \
    GITHUB_RUN_ID="1" \
    GITHUB_SERVER_URL="https://github.com" \
    GITHUB_STEP_SUMMARY="$SUMMARY" \
    GITHUB_OUTPUT="$OUT" \
    RUNNER_TEMP="$RUNNER" \
    CTXSPAN_ACTION_DRY_RUN=1 \
    INPUT_BASE="$base" \
    INPUT_HEAD="" \
    INPUT_VERSION=latest \
    INPUT_BINARY_PATH="$binary" \
    INPUT_CONFIG="" \
    INPUT_WORKING_DIRECTORY="." \
    INPUT_COMMENT="$comment" \
    INPUT_PR_NUMBER="" \
    INPUT_FAIL_ON="$failon" \
    INPUT_DEPTH=3 \
    INPUT_LIMIT=200 \
    INPUT_MAX_FILES=0 \
    INPUT_INCLUDE_TESTS=false \
    INPUT_INDEX_FORCE=false \
    INPUT_MAX_COMMENT_BYTES="$maxcomment" \
    INPUT_MAX_SUMMARY_BYTES=900000 \
    INPUT_MARKER_SUFFIX="" \
    INPUT_ON_ERROR="$on_error" \
    INPUT_COMMENT_ON_EMPTY=true \
    INPUT_VERIFY_CHECKSUM=true \
    INPUT_ARTIFACT_NAME=ctxspan-impact \
    INPUT_RETENTION_DAYS=14 \
    bash "$ACTION_DIR/impact.sh"
  CODE=$?
}

gate_of() { sed -n 's/^gate=//p' "$OUT" | tail -n 1; }
output_of() { sed -n "s/^$1=//p" "$OUT" | tail -n 1; }

# --- 1. clean gate: markdown + json, no comment ---------------------------

run_action pass "$BASE_SHA" "" "false" "$BIN" "60000"
expect_eq "$CODE" "0" "case 1 exits 0"
expect_eq "$(gate_of)" "pass" "case 1 gate=pass"
JSON=$(output_of impact-json)
MD=$(output_of impact-markdown)
FILES=$(output_of changed-files)
expect_eq "$(json_get "$JSON" schema)" "ctxspan.impact.v1" "case 1 schema is ctxspan.impact.v1"
files_count=$(json_get "$JSON" summary.files)
if [ "${files_count:-0}" -ge 1 ] 2>/dev/null; then ok "case 1 summary.files >= 1"; else fail "case 1 summary.files is [$files_count]"; fi
expect_contains "$(cat "$MD" 2>/dev/null)" "What to check first" "case 1 markdown has the checklist"
expect_contains "$(cat "$SUMMARY")" "## ctxspan impact" "case 1 wrote the step summary"
expect_eq "$(wc -l <"$FILES" | tr -d ' ')" "1" "case 1 changed-files.txt has one path"
expect_eq "$(output_of truncated)" "false" "case 1 not truncated"

# --- 2. gate matched (exit 3), dry-run comment ----------------------------

run_action gate "$BASE_SHA" "low" "true" "$BIN" "60000"
expect_eq "$CODE" "3" "case 2 exits 3 on a matched gate"
expect_eq "$(gate_of)" "matched" "case 2 gate=matched"
COMMENT=$(find "$RUNNER" -name comment.md -print 2>/dev/null | head -n 1)
if [ -n "$COMMENT" ] && [ -f "$COMMENT" ]; then
  ok "case 2 produced comment.md"
  expect_eq "$(head -n 1 "$COMMENT")" "<!-- ctxspan-impact -->" "case 2 comment starts with the marker"
  expect_contains "$(cat "$COMMENT")" "ctxspan impact" "case 2 comment carries the report"
else
  fail "case 2 did not produce comment.md"
fi

# --- 3. empty diff: no index, no impact -----------------------------------

run_action empty "$HEAD_SHA" "" "false" "$BIN" "60000"
expect_eq "$CODE" "0" "case 3 exits 0 on an empty diff"
expect_eq "$(gate_of)" "no-changes" "case 3 gate=no-changes"
expect_contains "$(cat "$SUMMARY")" "did not run" "case 3 summary says impact did not run"

# --- 4. forced error (missing binary): exit 1 -----------------------------

run_action error "$BASE_SHA" "" "false" "/nonexistent/ctxspan" "60000"
expect_eq "$CODE" "1" "case 4 exits 1 on a forced error"
expect_eq "$(gate_of)" "error" "case 4 gate=error"
expect_contains "$(cat "$SUMMARY")" "ctxspan failed" "case 4 summary reports the failure"

# --- 5. CLI misuse (bad gate): exit 2, not 3 ------------------------------

run_action misuse "$BASE_SHA" "bogus-gate" "false" "$BIN" "60000"
expect_eq "$CODE" "2" "case 5 exits 2 on CLI misuse"
expect_eq "$(gate_of)" "error" "case 5 gate=error (not matched)"
expect_contains "$(cat "$SUMMARY")" "rejected an input" "case 5 summary mentions the rejected input"

# --- 6. comment truncation on a line boundary -----------------------------

run_action trunc "$BASE_SHA" "" "true" "$BIN" "1000"
expect_eq "$CODE" "0" "case 6 exits 0"
expect_eq "$(output_of truncated)" "true" "case 6 outputs truncated=true"
COMMENT=$(find "$RUNNER" -name comment.md -print 2>/dev/null | head -n 1)
expect_contains "$(cat "$COMMENT" 2>/dev/null)" "Report truncated" "case 6 comment has the truncation note"
expect_eq "$(head -n 1 "$COMMENT" 2>/dev/null)" "<!-- ctxspan-impact -->" "case 6 marker is still first"
size=$(wc -c <"$COMMENT" | tr -d ' ')
if [ "$size" -le 1000 ]; then ok "case 6 whole comment fits max-comment-bytes ($size bytes)"; else fail "case 6 comment is $size bytes (>1000)"; fi
expect_contains "$(cat "$COMMENT" 2>/dev/null)" "advisory, not proof" "case 6 footer survived truncation"

# --- 7. on-error=warn keeps the job green, gate=error ---------------------

run_action warn "$BASE_SHA" "" "false" "/nonexistent/ctxspan" "60000" "warn"
expect_eq "$CODE" "0" "case 7 exits 0 with on-error=warn"
expect_eq "$(gate_of)" "error" "case 7 still reports gate=error"
expect_contains "$(cat "$SUMMARY")" "ctxspan failed" "case 7 summary keeps the failure"

# --- 8. retry drops only graph.db, not a committed .ctxspan/ctxspan.yaml --

cat >"$TMP/fail-once-ctxspan" <<EOF
#!/usr/bin/env bash
if [ "\${1:-}" = "index" ] && [ ! -f "$TMP/fail-once.state" ]; then
  : >"$TMP/fail-once.state"
  echo "simulated index failure" >&2
  exit 1
fi
exec "$BIN" "\$@"
EOF
chmod +x "$TMP/fail-once-ctxspan"
run_action retry "$BASE_SHA" "" "false" "$TMP/fail-once-ctxspan" "60000"
expect_eq "$CODE" "0" "case 8 exits 0 after the forced retry"
expect_eq "$(gate_of)" "pass" "case 8 gate=pass after the retry"
if [ -f "$REPO/.ctxspan/ctxspan.yaml" ]; then
  ok "case 8 kept the committed .ctxspan/ctxspan.yaml"
else
  fail "case 8 deleted the committed .ctxspan/ctxspan.yaml"
fi
expect_contains "$(cat "$REPO/.ctxspan/ctxspan.yaml" 2>/dev/null)" "root: .." "case 8 yaml content is intact"
if [ -f "$REPO/.ctxspan/graph.db" ]; then
  ok "case 8 rebuilt graph.db"
else
  fail "case 8 did not rebuild graph.db"
fi

# --- 9. hostile config root is rejected before indexing -------------------

printf 'version: 1\nroot: /\n' >"$REPO/.ctxspan/ctxspan.yaml"
run_action hostile "$BASE_SHA" "" "false" "$BIN" "60000"
expect_eq "$CODE" "1" "case 9 exits 1 on a hostile config root"
expect_eq "$(gate_of)" "error" "case 9 gate=error"
expect_contains "$(cat "$SUMMARY")" "outside GITHUB_WORKSPACE" "case 9 summary explains the root guard"

# --- result ----------------------------------------------------------------

printf '\n%d failure(s)\n' "$FAILS"
[ "$FAILS" -eq 0 ]
