#!/usr/bin/env bash
# Unit tests for scripts/action/lib.sh, install.sh and comment.sh.
# No network, no gh, no jq required (python3 is optional but present on
# GitHub-hosted runners and most dev machines).
set -uo pipefail

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ACTION_DIR=$(CDPATH= cd -- "$HERE/.." && pwd)
# shellcheck source=../lib.sh
. "$ACTION_DIR/lib.sh"
# shellcheck source=../comment.sh
. "$ACTION_DIR/comment.sh"
# shellcheck source=../install.sh
. "$ACTION_DIR/install.sh"

TMP=$(mktemp -d "${TMPDIR:-/tmp}/ctxspan-lib-test.XXXXXX")
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

FAILS=0
ok() { printf 'ok   %s\n' "$1"; }
fail() {
  printf 'FAIL %s\n' "$1"
  FAILS=$((FAILS + 1))
}
assert_eq() { # actual expected name
  if [ "$1" = "$2" ]; then ok "$3"; else fail "$3 (expected [$2], got [$1])"; fi
}
assert_contains() { # haystack needle name
  case "$1" in
    *"$2"*) ok "$3" ;;
    *) fail "$3 (missing [$2] in [$1])" ;;
  esac
}

# --- release assets --------------------------------------------------------

assert_eq "$(ctxspan_asset_name linux x86_64)" "ctxspan-linux-x86_64" "asset linux/x86_64"
assert_eq "$(ctxspan_asset_name linux aarch64)" "ctxspan-linux-aarch64" "asset linux/aarch64"
assert_eq "$(ctxspan_asset_name macos arm64)" "ctxspan-macos-aarch64" "asset macos/arm64"
assert_eq "$(ctxspan_asset_name macos aarch64)" "ctxspan-macos-aarch64" "asset macos/aarch64"
assert_eq "$(ctxspan_asset_name macos x86_64)" "ctxspan-macos-x86_64" "asset macos/x86_64"
assert_eq "$(ctxspan_asset_name windows x86_64)" "ctxspan-windows-x86_64.exe" "asset windows/x86_64"
if ctxspan_asset_name windows arm64 >/dev/null; then
  fail "asset windows/arm64 must be rejected"
else
  ok "asset windows/arm64 is rejected"
fi

# --- checksum verification (offline) --------------------------------------

mkdir -p "$TMP/sha"
printf 'payload\n' >"$TMP/sha/asset"
if command -v sha256sum >/dev/null 2>&1; then
  digest=$(sha256sum "$TMP/sha/asset" | awk '{print $1}')
else
  digest=$(shasum -a 256 "$TMP/sha/asset" | awk '{print $1}')
fi
printf '%s  asset\n' "$digest" >"$TMP/sha/SHA256SUMS"
if verify_sha256 "$TMP/sha" asset; then
  ok "verify_sha256 accepts a matching asset"
else
  fail "verify_sha256 rejected a matching asset"
fi
printf 'tampered\n' >"$TMP/sha/asset"
if verify_sha256 "$TMP/sha" asset >/dev/null 2>&1; then
  fail "verify_sha256 accepted a tampered asset"
else
  ok "verify_sha256 rejects a tampered asset"
fi
printf '%s  another\n' "$digest" >"$TMP/sha/SHA256SUMS"
if verify_sha256 "$TMP/sha" asset >/dev/null 2>&1; then
  fail "verify_sha256 accepted a missing manifest entry"
else
  ok "verify_sha256 rejects a missing manifest entry"
fi

# --- marker ----------------------------------------------------------------

assert_eq "$(marker_for_suffix '')" "<!-- ctxspan-impact -->" "marker default"
assert_eq "$(marker_for_suffix api)" "<!-- ctxspan-impact:api -->" "marker api"
assert_eq "$(marker_for_suffix ':api')" "<!-- ctxspan-impact::api -->" "marker :api"
for bad in 'a b' '-->' '"'; do
  if marker_for_suffix "$bad" >/dev/null; then
    fail "marker must reject [$bad]"
  else
    ok "marker rejects [$bad]"
  fi
done

# --- exit mapping ----------------------------------------------------------

assert_eq "$(classify_impact_exit 0)" "pass" "exit 0 -> pass"
assert_eq "$(classify_impact_exit 3)" "matched" "exit 3 -> matched"
assert_eq "$(classify_impact_exit 2)" "misuse" "exit 2 -> misuse"
assert_eq "$(classify_impact_exit 1)" "error" "exit 1 -> error"
assert_eq "$(classify_impact_exit 127)" "error" "exit 127 -> error"

# --- zero sha --------------------------------------------------------------

if zero_sha "0000000000000000000000000000000000000000"; then
  ok "zero_sha accepts 40 zeros"
else
  fail "zero_sha must accept 40 zeros"
fi
if zero_sha "abc"; then fail "zero_sha must reject abc"; else ok "zero_sha rejects abc"; fi
if zero_sha ""; then fail "zero_sha must reject an empty value"; else ok "zero_sha rejects empty"; fi

# --- truncate --------------------------------------------------------------

printf 'a\nb\nc\n' >"$TMP/three.txt"
if truncate_bytes "$TMP/three.txt" 100 "$TMP/whole.txt"; then
  fail "truncate_bytes must report a whole copy"
else
  ok "truncate_bytes reports a whole copy"
fi
assert_eq "$(cat "$TMP/whole.txt")" "$(printf 'a\nb\nc')" "truncate copies the whole file"

if truncate_bytes "$TMP/three.txt" 4 "$TMP/cut.txt"; then
  ok "truncate_bytes reports a cut"
else
  fail "truncate_bytes must report a cut"
fi
assert_eq "$(wc -c <"$TMP/cut.txt" | tr -d ' ')" "4" "truncate respects the byte cap"
assert_eq "$(cat "$TMP/cut.txt")" "$(printf 'a\nb')" "truncate cuts on a line boundary"

printf 'путь\nok\n' >"$TMP/utf8.txt"
if truncate_bytes "$TMP/utf8.txt" 9 "$TMP/utf8cut.txt"; then
  ok "truncate_bytes cuts multibyte input"
else
  fail "truncate_bytes should cut multibyte input"
fi
assert_eq "$(cat "$TMP/utf8cut.txt")" "путь" "truncate keeps UTF-8 whole"
if command -v python3 >/dev/null 2>&1; then
  if python3 -c 'import sys; open(sys.argv[1], encoding="utf-8").read()' "$TMP/utf8cut.txt" 2>/dev/null; then
    ok "truncated output is valid UTF-8"
  else
    fail "truncated output is not valid UTF-8"
  fi
fi

# --- config list / workspace boundary -------------------------------------

INPUT_CONFIG=' services/api/ctxspan.yaml , services/web/ctxspan.yaml
extra/ctxspan.yaml '
assert_eq "$(configs_list | tr '\n' '|')" "services/api/ctxspan.yaml|services/web/ctxspan.yaml|extra/ctxspan.yaml|" "configs_list splits commas and newlines"
unset INPUT_CONFIG

mkdir -p "$TMP/ws/svc/sub" "$TMP/outside"
ln -s "$TMP/outside" "$TMP/ws/link" 2>/dev/null || true

root_case() { # label expected(accept|reject) yaml
  printf 'version: 1\n%s\n' "$3" >"$TMP/ws/svc/ctxspan.yaml"
  if assert_config_inside_workspace "$TMP/ws/svc/ctxspan.yaml" "$TMP/ws"; then
    actual=accept
  else
    actual=reject
  fi
  assert_eq "$actual" "$2" "$1"
}

root_case "root: .. is accepted" accept 'root: ..'
root_case "root: . is accepted" accept 'root: .'
root_case "root: sub/../sub is accepted" accept 'root: sub/../sub'
root_case "absolute root is rejected" reject 'root: /'
root_case "a YAML tag is stripped, then rejected" reject 'root: !!str /'
root_case "a YAML anchor is stripped, then rejected" reject 'root: &a /'
root_case "a YAML alias is rejected" reject 'root: *a'
root_case "a quoted absolute root is rejected" reject 'root: "/"'
root_case "a quoted root key is rejected" reject '"root": /'
root_case "a single-quoted root key is rejected" reject "'root': /"
root_case "a space before the colon is rejected" reject 'root : /'
root_case "a block scalar root is rejected" reject 'root: |
  /'
root_case "an empty root is rejected" reject 'root:'
root_case "a missing root directory is rejected" reject 'root: nope'
root_case "a parent traversal outside is rejected" reject 'root: ../..'
root_case "a symlink escaping the workspace is rejected" reject 'root: ../link'
root_case "a duplicate root key is rejected" reject 'root: .
root: /'

printf 'version: 1\n' >"$TMP/ws/svc/ctxspan.yaml"
if assert_config_inside_workspace "$TMP/ws/svc/ctxspan.yaml" "$TMP/ws"; then
  ok "a missing root key uses the default .. (inside)"
else
  fail "a missing root key was rejected"
fi

# --- JSON body escaping ----------------------------------------------------

printf 'He said "hi" \\ path\nстрока\n' >"$TMP/body.md"
json_body_from_file "$TMP/body.md" "$TMP/body.json"
if command -v python3 >/dev/null 2>&1; then
  if python3 - "$TMP/body.md" "$TMP/body.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    expected = handle.read()
with open(sys.argv[2], encoding="utf-8") as handle:
    actual = json.load(handle)["body"]
sys.exit(0 if expected == actual else 1)
PY
  then
    ok "json_body_from_file round-trips quotes, backslashes and UTF-8"
  else
    fail "json_body_from_file does not round-trip"
  fi
else
  assert_contains "$(cat "$TMP/body.json")" '\"hi\"' "json_body_from_file escapes quotes"
fi

# --- base resolution -------------------------------------------------------

REPO="$TMP/repo"
mkdir -p "$REPO"
(
  cd "$REPO" || exit 1
  git init -q
  git config user.email test@example.com
  git config user.name test
  printf 'one\n' >a.txt
  git add a.txt
  git commit -qm one
  printf 'two\n' >b.txt
  git add b.txt
  git commit -qm two
)
C1=$(cd "$REPO" && git rev-parse HEAD~1)
C2=$(cd "$REPO" && git rev-parse HEAD)

run_resolve() { # event-json
  printf '%s\n' "$1" >"$TMP/event.json"
  (
    cd "$REPO" || exit 1
    unset INPUT_BASE INPUT_HEAD
    GITHUB_EVENT_PATH="$TMP/event.json"
    resolve_base || exit 1
    ensure_base_commit || exit 1
    printf '%s|%s|%s\n' "$BASE" "$HEAD" "$BASE_SOURCE"
  )
}

if command -v jq >/dev/null 2>&1 || command -v python3 >/dev/null 2>&1; then
  out=$(run_resolve "{\"pull_request\":{\"base\":{\"sha\":\"$C1\"}}}")
  assert_eq "$out" "$C1|$C2|pull_request.base.sha" "base from pull_request.base.sha"

  out=$(run_resolve "{\"before\":\"$C1\"}")
  assert_eq "$out" "$C1|$C2|push before" "base from push before"

  out=$(run_resolve "{\"merge_group\":{\"base_sha\":\"$C1\"}}")
  assert_eq "$out" "$C1|$C2|merge_group.base_sha" "base from merge_group.base_sha"

  out=$(run_resolve "{\"before\":\"0000000000000000000000000000000000000000\"}")
  assert_eq "$out" "$C1|$C2|HEAD~1 fallback" "zero before falls back to HEAD~1"

  out=$(run_resolve "{}")
  assert_eq "$out" "$C1|$C2|HEAD~1 fallback" "empty event falls back to HEAD~1"

  out=$(
    cd "$REPO" || exit 1
    INPUT_BASE="$C1" GITHUB_EVENT_PATH="$TMP/event.json" resolve_base || exit 1
    printf '%s|%s|%s\n' "$BASE" "$HEAD" "$BASE_SOURCE"
  )
  assert_eq "$out" "$C1|$C2|input base" "input base wins over the event"

  out=$(
    cd "$REPO" || exit 1
    printf 'three\n' >c.txt
    git add c.txt
    git commit -qm three
  )
  out=$(
    cd "$REPO" || exit 1
    unset INPUT_BASE
    INPUT_HEAD="$C2" GITHUB_EVENT_PATH="$TMP/event.json" resolve_base || exit 1
    ensure_base_commit || exit 1
    printf '%s|%s|%s\n' "$BASE" "$HEAD" "$BASE_SOURCE"
  )
  assert_eq "$out" "$C1|$C2|HEAD~1 fallback" "head input overrides git HEAD"
else
  printf 'skip base-resolution tests (no jq/python3)\n'
fi

# --- comment upsert with a fake gh ----------------------------------------

mkdir -p "$TMP/bin" "$TMP/work"
cp "$HERE/fake-gh" "$TMP/bin/gh"
chmod +x "$TMP/bin/gh"
PATH="$TMP/bin:$PATH"
export PATH

WORK="$TMP/work"
GITHUB_REPOSITORY="owner/repo"
GH_TOKEN="test-token"
MARKER="<!-- ctxspan-impact -->"
CTXSPAN_ACTION_DRY_RUN=0
COMMENT_ID=""
COMMENT_URL=""
COMMENT_ACTION=""
COMMENT_OK=0
GH_LOGIN=""

printf '%s\nbody\n' "$MARKER" >"$TMP/comment.md"

FAKE_GH_LOG="$TMP/gh.log"
FAKE_GH_PAYLOAD="$TMP/payload.json"
export FAKE_GH_LOG FAKE_GH_PAYLOAD

: >"$FAKE_GH_LOG"
FAKE_GH_IDS="42"
FAKE_GH_NEW_ID="42"
export FAKE_GH_IDS FAKE_GH_NEW_ID
if upsert_comment 7 "$TMP/comment.md" 1; then
  assert_eq "$COMMENT_ACTION" "updated" "existing comment is PATCHed"
  assert_eq "$COMMENT_ID" "42" "comment id comes from the response"
  assert_contains "$(cat "$FAKE_GH_LOG")" "-X PATCH" "fake gh saw PATCH"
  assert_contains "$(cat "$FAKE_GH_LOG")" "repos/owner/repo/issues/comments/42" "PATCH targets the comment id"
  assert_contains "$(cat "$FAKE_GH_LOG")" "repos/owner/repo/issues/7/comments?per_page=100" "list uses the issues comments endpoint"
  assert_contains "$(cat "$FAKE_GH_LOG")" 'select(.user.login=="github-actions[bot]")' "list filters by the bot login"
  assert_contains "$(cat "$FAKE_GH_LOG")" 'select(.body|startswith("<!-- ctxspan-impact -->"))' "list filters by the marker"
  if command -v python3 >/dev/null 2>&1; then
    if python3 - "$FAKE_GH_PAYLOAD" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    body = json.load(handle)["body"]
sys.exit(0 if body.startswith("<!-- ctxspan-impact -->") else 1)
PY
    then
      ok "PATCH payload is valid JSON with the marker body"
    else
      fail "PATCH payload is not the expected JSON body"
    fi
  fi
else
  fail "upsert_comment failed for an existing comment"
fi

: >"$FAKE_GH_LOG"
FAKE_GH_IDS=""
FAKE_GH_NEW_ID="77"
if upsert_comment 7 "$TMP/comment.md" 1; then
  assert_eq "$COMMENT_ACTION" "created" "missing comment is POSTed"
  assert_eq "$COMMENT_ID" "77" "new comment id comes from the response"
  assert_contains "$(cat "$FAKE_GH_LOG")" "-X POST" "fake gh saw POST"
  assert_contains "$(cat "$FAKE_GH_LOG")" "issues/7/comments" "POST targets the PR"
else
  fail "upsert_comment failed for a new comment"
fi

: >"$FAKE_GH_LOG"
FAKE_GH_IDS=""
FAKE_GH_MODE=403
export FAKE_GH_MODE
if upsert_comment 7 "$TMP/comment.md" 1; then
  fail "a 403 must not be reported as a successful comment"
else
  assert_eq "$COMMENT_ACTION" "failed" "403 marks the comment as failed"
  assert_eq "$COMMENT_OK" "0" "403 leaves COMMENT_OK at 0"
fi
unset FAKE_GH_MODE

: >"$FAKE_GH_LOG"
CTXSPAN_ACTION_DRY_RUN=1
if upsert_comment 7 "$TMP/comment.md" 1; then
  assert_eq "$COMMENT_OK" "1" "dry-run simulates a successful comment"
  assert_eq "$(wc -c <"$FAKE_GH_LOG" | tr -d ' ')" "0" "dry-run never calls gh"
else
  fail "dry-run upsert_comment failed"
fi
CTXSPAN_ACTION_DRY_RUN=0

# The shim itself must reject a wrong endpoint / malformed payload, otherwise
# the assertions above could pass with a broken API call shape.
if gh api --paginate "repos/owner/repo/pulls/7/comments" --jq . >/dev/null 2>&1; then
  fail "fake gh accepted a pulls endpoint for the comment list"
else
  ok "fake gh rejects the wrong comment-list endpoint"
fi
printf 'not json\n' >"$TMP/bad-payload.json"
if gh api -X POST "repos/owner/repo/issues/7/comments" --input "$TMP/bad-payload.json" >/dev/null 2>&1; then
  fail "fake gh accepted a malformed payload"
else
  ok "fake gh rejects a malformed payload"
fi

# --- result ----------------------------------------------------------------

printf '\n%d failure(s)\n' "$FAILS"
[ "$FAILS" -eq 0 ]
