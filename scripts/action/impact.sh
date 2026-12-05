#!/usr/bin/env bash
# shellcheck shell=bash
# ctxspan impact — composite action entry point.
#
# Pipeline: base/head -> diff -> index -> impact (markdown + json) ->
#           comment upsert -> step summary -> outputs -> gate exit code.
#
# Portable bash 3.2 (macOS). No Rust/Node dependencies. Never executes code
# from the pull request: only git, curl, sha256sum/shasum, gh and the pinned
# ctxspan binary are called. The token lives only in GH_TOKEN.
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=lib.sh
. "$SCRIPT_DIR/lib.sh"
# shellcheck source=install.sh
. "$SCRIPT_DIR/install.sh"
# shellcheck source=comment.sh
. "$SCRIPT_DIR/comment.sh"

INPUT_BASE=${INPUT_BASE:-}
INPUT_HEAD=${INPUT_HEAD:-}
INPUT_VERSION=${INPUT_VERSION:-latest}
INPUT_BINARY_PATH=${INPUT_BINARY_PATH:-}
INPUT_CONFIG=${INPUT_CONFIG:-}
INPUT_WORKING_DIRECTORY=${INPUT_WORKING_DIRECTORY:-.}
INPUT_COMMENT=${INPUT_COMMENT:-true}
INPUT_PR_NUMBER=${INPUT_PR_NUMBER:-}
INPUT_FAIL_ON=${INPUT_FAIL_ON:-}
INPUT_DEPTH=${INPUT_DEPTH:-3}
INPUT_LIMIT=${INPUT_LIMIT:-200}
INPUT_MAX_FILES=${INPUT_MAX_FILES:-0}
INPUT_INCLUDE_TESTS=${INPUT_INCLUDE_TESTS:-false}
INPUT_INDEX_FORCE=${INPUT_INDEX_FORCE:-false}
INPUT_MAX_COMMENT_BYTES=${INPUT_MAX_COMMENT_BYTES:-60000}
INPUT_MAX_SUMMARY_BYTES=${INPUT_MAX_SUMMARY_BYTES:-900000}
INPUT_MARKER_SUFFIX=${INPUT_MARKER_SUFFIX:-}
INPUT_ON_ERROR=${INPUT_ON_ERROR:-fail}
INPUT_COMMENT_ON_EMPTY=${INPUT_COMMENT_ON_EMPTY:-true}
INPUT_VERIFY_CHECKSUM=${INPUT_VERIFY_CHECKSUM:-true}
INPUT_ARTIFACT_NAME=${INPUT_ARTIFACT_NAME:-ctxspan-impact}
INPUT_RETENTION_DAYS=${INPUT_RETENTION_DAYS:-14}

GATE="error"
FAIL_MSG=""
BASE=""
HEAD=""
BASE_SOURCE=""
MB=""
MARKER=""
BIN=""
CTXSPAN_VERSION=""
PARTIAL_FILES=""
PARTIAL_REPORT="false"
TRUNCATED="false"
COMMENT_ACTION="skipped"
COMMENT_ID=""
COMMENT_URL=""
COMMENT_OK=0
COMMENT_REQUIRED_FAILED=0
PR=""
SUMMARY_WRITTEN=0
OUTPUTS_WRITTEN=0
INDEX_SECONDS="0"
INDEX_MODE="incremental"
CACHE_NOTE="cold"

TEMP_ROOT=${RUNNER_TEMP:-/tmp}
if command -v cygpath >/dev/null 2>&1; then
  TEMP_ROOT=$(cygpath -u "$TEMP_ROOT")
fi
WORK=$(mktemp -d "$TEMP_ROOT/ctxspan-impact.XXXXXX")

trap on_exit EXIT

on_exit() {
  local code=$?
  trap - EXIT
  if [ "${SUMMARY_WRITTEN:-0}" = "0" ]; then
    write_error_summary || true
  fi
  write_outputs || true
  exit "$code"
}

die() { # message [exit_code]
  FAIL_MSG="$1"
  GATE="error"
  if [ "${INPUT_ON_ERROR:-fail}" = "warn" ]; then
    warn "ctxspan failed: $1 (on-error=warn; job stays green)"
    exit 0
  fi
  error_annotation "ctxspan failed: $1"
  exit "${2:-1}"
}

validate_int() { # name value min max
  local name="$1" value="$2" min="$3" max="$4"
  case "$value" in
    '' | *[!0-9]*) die "invalid $name: '$value' (expected an integer)" 2 ;;
  esac
  if [ "$value" -lt "$min" ] || [ "$value" -gt "$max" ]; then
    die "invalid $name: $value (expected $min..$max)" 2
  fi
}

short_sha() { # sha
  if [ "${#1}" -ge 7 ]; then
    printf '%s\n' "$1" | cut -c1-7
  else
    printf '%s\n' "$1"
  fi
}

run_url() {
  if [ -n "${GITHUB_REPOSITORY:-}" ] && [ -n "${GITHUB_RUN_ID:-}" ]; then
    printf '%s/%s/actions/runs/%s\n' "${GITHUB_SERVER_URL:-https://github.com}" "$GITHUB_REPOSITORY" "$GITHUB_RUN_ID"
  fi
}

comment_mode() {
  case "$INPUT_COMMENT" in
    false | False | FALSE | 0 | no | off) printf '%s\n' off ;;
    required) printf '%s\n' required ;;
    *) printf '%s\n' on ;;
  esac
}

resolve_pr() {
  PR="$INPUT_PR_NUMBER"
  [ -n "$PR" ] && return 0
  if [ -n "${GITHUB_EVENT_PATH:-}" ] && [ -f "$GITHUB_EVENT_PATH" ]; then
    PR=$(json_get "$GITHUB_EVENT_PATH" pull_request.number || true)
    [ -n "$PR" ] && return 0
    PR=$(json_get "$GITHUB_EVENT_PATH" number || true)
  fi
  [ -n "$PR" ] || return 0
  case "$PR" in
    *[!0-9]*) PR="" ;;
  esac
}

# --- diff ------------------------------------------------------------------

compute_diff() {
  if ! git diff --name-only -z --diff-filter=ACMRD "$MB" "$HEAD" >"$WORK/changed.z" 2>"$WORK/diff.err"; then
    die "git diff failed between $MB and $HEAD: $(tail -n 3 "$WORK/diff.err" | tr '\n' ' ')" 1
  fi
  tr '\0' '\n' <"$WORK/changed.z" | sed '/^$/d' >"$WORK/changed-files.txt"
  CHANGED_COUNT=$(awk 'END { print NR }' "$WORK/changed-files.txt")

  if [ "$INPUT_MAX_FILES" -gt 0 ] && [ "$CHANGED_COUNT" -gt "$INPUT_MAX_FILES" ]; then
    head -n "$INPUT_MAX_FILES" "$WORK/changed-files.txt" >"$WORK/changed.head"
    mv "$WORK/changed.head" "$WORK/changed-files.txt"
    PARTIAL_FILES="analyzed $INPUT_MAX_FILES of $CHANGED_COUNT changed files"
    warn "partial file set: $PARTIAL_FILES (raise max-files to analyze everything)"
  fi
  ANALYZED_COUNT=$(awk 'END { print NR }' "$WORK/changed-files.txt")
}

# --- index -----------------------------------------------------------------

index_once() { # force(0|1)
  local force="$1" cfg
  if [ -z "$CONFIGS" ]; then
    if [ "$force" = "1" ]; then
      "$BIN" index --force .
    else
      "$BIN" index .
    fi
    return $?
  fi

  while IFS= read -r cfg; do
    if [ -z "$cfg" ]; then
      continue
    fi
    if [ ! -f "$cfg" ]; then
      return 1
    fi
    if ! assert_config_inside_workspace "$cfg" "$GITHUB_WORKSPACE"; then
      return 2
    fi
    if [ "$force" = "1" ]; then
      "$BIN" --config "$cfg" index --force . || return 1
    else
      "$BIN" --config "$cfg" index . || return 1
    fi
  done <<EOF
$CONFIGS
EOF
}

run_index() {
  local started code
  if [ -f .ctxspan/graph.db ]; then
    CACHE_NOTE="reused existing .ctxspan"
  fi
  started=$(date +%s)
  INDEX_MODE="incremental"
  is_true "$INPUT_INDEX_FORCE" && INDEX_MODE="force"

  set +e
  index_once "$(is_true "$INPUT_INDEX_FORCE" && echo 1 || echo 0)" >"$WORK/index.log" 2>&1
  code=$?
  set -e
  if [ "$code" -eq 0 ]; then
    INDEX_SECONDS=$(( $(date +%s) - started ))
    return 0
  fi

  if [ "$code" -eq 2 ]; then
    die "config root is outside GITHUB_WORKSPACE or unreadable (refusing to index outside the checkout)" 1
  fi

  # A stale cache is repaired by one clean rebuild; only for the auto root.
  # Never remove `.ctxspan` as a directory: it may hold a committed
  # `.ctxspan/ctxspan.yaml`. Drop only the generated database files.
  if [ -z "$CONFIGS" ]; then
    warn "ctxspan index failed; removing the generated graph.db and retrying with --force"
    rm -f .ctxspan/graph.db .ctxspan/graph.db-shm .ctxspan/graph.db-wal
    INDEX_MODE="force (after a failed incremental run)"
    rm -f "$WORK/index.log"
    if index_once 1 >"$WORK/index.log" 2>&1; then
      INDEX_SECONDS=$(( $(date +%s) - started ))
      CACHE_NOTE="rebuilt"
      return 0
    fi
  fi

  INDEX_SECONDS=$(( $(date +%s) - started ))
  die "ctxspan index failed: $(tail -n 5 "$WORK/index.log" 2>/dev/null | tr '\n' ' ' | sed 's/[[:space:]]*$//')" 1
}

# --- impact ----------------------------------------------------------------

build_impact_args() {
  ARGS=(impact --stdin --depth "$INPUT_DEPTH" --limit "$INPUT_LIMIT")
  is_true "$INPUT_INCLUDE_TESTS" && ARGS+=(--include-tests)
  if [ -n "$CONFIGS" ]; then
    while IFS= read -r cfg; do
      if [ -n "$cfg" ]; then
        ARGS+=(--config "$cfg")
      fi
    done <<EOF
$CONFIGS
EOF
  fi
}

run_impact() {
  local md_code json_code
  build_impact_args

  MD_ARGS=("${ARGS[@]}" --format markdown)
  JSON_ARGS=("${ARGS[@]}" --format json)
  if [ -n "$INPUT_FAIL_ON" ]; then
    JSON_ARGS+=(--fail-on "$INPUT_FAIL_ON")
  fi

  set +e
  "$BIN" "${MD_ARGS[@]}" <"$WORK/changed-files.txt" >"$WORK/impact.md" 2>"$WORK/md.err"
  md_code=$?
  "$BIN" "${JSON_ARGS[@]}" <"$WORK/changed-files.txt" >"$WORK/impact.json" 2>"$WORK/json.err"
  json_code=$?
  set -e

  PARTIAL_REPORT=$(json_get "$WORK/impact.json" summary.partial || true)
  [ "$PARTIAL_REPORT" = "True" ] && PARTIAL_REPORT="true"
  [ "$PARTIAL_REPORT" = "true" ] || PARTIAL_REPORT="false"
  if [ "$PARTIAL_REPORT" = "true" ]; then
    warn "the impact report is partial (omitted_by_limit=$(json_get "$WORK/impact.json" summary.omitted_by_limit || true), files_unmatched=$(json_get "$WORK/impact.json" summary.files_unmatched || true)); --fail-on checks the returned page only"
  fi

  if [ "$json_code" -eq 3 ]; then
    if [ "$md_code" -ne 0 ]; then
      die "ctxspan impact matched ${INPUT_FAIL_ON} but --format markdown failed (exit $md_code): $(tail -n 5 "$WORK/md.err" | tr '\n' ' ' | sed 's/[[:space:]]*$//')" "$md_code"
    fi
    GATE="matched"
    return 0
  fi
  if [ "$json_code" -ne 0 ]; then
    if [ "$json_code" -eq 2 ]; then
      die "ctxspan impact rejected an input (exit 2): $(tail -n 3 "$WORK/json.err" | tr '\n' ' '). Valid gates: critical,high,medium,low,api,data,infra,route,gql,table,column,collection,ch_table,ch_column,env,topic,queue,exchange,component,hook" 2
    fi
    die "ctxspan impact failed (exit $json_code): $(tail -n 5 "$WORK/json.err" | tr '\n' ' ' | sed 's/[[:space:]]*$//')" "$json_code"
  fi
  if [ "$md_code" -ne 0 ]; then
    die "ctxspan impact --format markdown failed (exit $md_code): $(tail -n 5 "$WORK/md.err" | tr '\n' ' ' | sed 's/[[:space:]]*$//')" "$md_code"
  fi
  GATE="pass"
}

# --- comment body -----------------------------------------------------------

comment_footer() {
  local short_base short_head files label url target
  short_base=$(short_sha "$BASE")
  short_head=$(short_sha "$HEAD")
  files="${ANALYZED_COUNT:-0}"
  [ "$files" = "1" ] && label="file" || label="files"
  url=$(run_url)
  if [ -n "$url" ]; then
    target="[full report]($url)"
  else
    target="the workflow run"
  fi
  printf '<sub>%s · base `%s` → head `%s` · %s %s · %s · %s · advisory, not proof</sub>\n' \
    "${CTXSPAN_VERSION:-ctxspan}" "$short_base" "$short_head" "$files" "$label" \
    "$(date -u '+%Y-%m-%dT%H:%MZ')" "$target"
}

build_comment_body() { # report output
  local report="$1" out="$2" truncated="false"
  local max="$INPUT_MAX_COMMENT_BYTES" budget="$INPUT_MAX_COMMENT_BYTES" attempt=0 size over url
  rm -f "$WORK/impact.trunc.md"

  # The marker, partial notices and footer are added after truncation, so the
  # report budget must shrink until the *whole* body fits. GitHub counts
  # characters, we count bytes (bytes >= chars for UTF-8), which is stricter.
  while :; do
    if truncate_bytes "$report" "$budget" "$WORK/impact.trunc.md"; then
      truncated="true"
    else
      truncated="false"
    fi

    {
      printf '%s\n\n' "$MARKER"
      if [ -n "$PARTIAL_FILES" ]; then
        printf '> **partial file set**: %s — the gate verdict is incomplete.\n\n' "$PARTIAL_FILES"
      fi
      if [ "$PARTIAL_REPORT" = "true" ]; then
        printf '> **partial report**: some changed files or nodes were not represented; `--fail-on` checks the returned page only.\n\n'
      fi
      cat "$WORK/impact.trunc.md"
      if [ -n "$(tail -c 1 "$WORK/impact.trunc.md" 2>/dev/null)" ]; then
        printf '\n'
      fi
      if [ "$truncated" = "true" ]; then
        printf '\n> **Report truncated** at %s bytes.\n' "$max"
        url=$(run_url)
        [ -n "$url" ] || url="the workflow run"
        printf '> Full report: artifact `%s` on %s.\n' "$INPUT_ARTIFACT_NAME" "$url"
      fi
      printf '\n---\n'
      comment_footer
    } >"$out"

    size=$(wc -c <"$out" | tr -d ' ')
    [ "$size" -le "$max" ] && break
    attempt=$((attempt + 1))
    [ "$attempt" -lt 4 ] || break
    over=$((size - max))
    budget=$((budget - over - 1))
    [ "$budget" -ge 1 ] || budget=1
  done

  TRUNCATED="$truncated"
  if [ "$truncated" = "true" ]; then
    warn "the PR comment exceeded $max bytes and was truncated on a line boundary; the full report is in the artifact"
  fi
}

build_empty_comment_body() { # output
  {
    printf '%s\n\n' "$MARKER"
    printf 'No changed files between `%s` and `%s`; ctxspan impact did not run.\n\n' \
      "$(short_sha "$BASE")" "$(short_sha "$HEAD")"
    printf '%s\n' '---'
    comment_footer
  } >"$1"
}

# --- summary ---------------------------------------------------------------

gate_label() {
  local label
  case "$GATE" in
    pass) label="**pass**" ;;
    matched) label="**matched**" ;;
    no-changes) label="**no-changes**" ;;
    *) label="**error**" ;;
  esac
  if [ -n "$INPUT_FAIL_ON" ]; then
    label="$label — \`$INPUT_FAIL_ON\`"
  fi
  if [ "$PARTIAL_REPORT" = "true" ] || [ -n "$PARTIAL_FILES" ]; then
    label="$label (partial)"
  fi
  printf '%s\n' "$label"
}

comment_label() {
  case "$COMMENT_ACTION" in
    created) printf 'created #%s\n' "$COMMENT_ID" ;;
    updated) printf 'updated #%s\n' "$COMMENT_ID" ;;
    failed) printf 'not posted (see warnings)\n' ;;
    skipped) printf 'skipped\n' ;;
    *) printf '—\n' ;;
  esac
}

summary_dest() {
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '%s\n' "$GITHUB_STEP_SUMMARY"
  else
    printf '%s\n' "$WORK/summary.md"
  fi
}

write_summary() {
  [ "${SUMMARY_WRITTEN:-0}" = "1" ] && return 0
  SUMMARY_WRITTEN=1
  local dest
  dest=$(summary_dest)

  {
    printf '## ctxspan impact\n\n'
    printf '| | |\n|---|---|\n'
    printf '| Base | `%s` (%s) |\n' "$(short_sha "$BASE")" "${BASE_SOURCE:-unknown}"
    printf '| Head | `%s` |\n' "$(short_sha "$HEAD")"
    if [ "${CHANGED_COUNT:-0}" = "${ANALYZED_COUNT:-0}" ]; then
      printf '| Changed files | %s |\n' "${ANALYZED_COUNT:-0}"
    else
      printf '| Changed files | %s (analyzed %s) |\n' "${CHANGED_COUNT:-0}" "${ANALYZED_COUNT:-0}"
    fi
    printf '| Index | %ss, %s, %s |\n' "$INDEX_SECONDS" "$INDEX_MODE" "$CACHE_NOTE"
    printf '| Gate | %s |\n' "$(gate_label)"
    printf '| Comment | %s |\n' "$(comment_label)"
    printf '| Artifact | `%s` (retention %s days) |\n' "$INPUT_ARTIFACT_NAME" "$INPUT_RETENTION_DAYS"
    if [ -n "$PARTIAL_FILES" ]; then
      printf '| Partial | %s |\n' "$PARTIAL_FILES"
    fi
    printf '\n'

    if [ "$GATE" = "no-changes" ]; then
      printf 'No changed files between `%s` and `%s`; ctxspan impact did not run.\n' \
        "$(short_sha "$BASE")" "$(short_sha "$HEAD")"
    elif [ -f "$WORK/impact.md" ]; then
      if truncate_bytes "$WORK/impact.md" "$INPUT_MAX_SUMMARY_BYTES" "$WORK/summary.trunc.md"; then
        printf '> Report truncated in the summary at %s bytes; the full markdown is in the artifact.\n\n' "$INPUT_MAX_SUMMARY_BYTES"
      fi
      cat "$WORK/summary.trunc.md"
      if [ -n "$(tail -c 1 "$WORK/summary.trunc.md" 2>/dev/null)" ]; then
        printf '\n'
      fi
    fi
  } >>"$dest" 2>/dev/null || warn "cannot write the step summary to $dest"
}

write_error_summary() {
  [ "${SUMMARY_WRITTEN:-0}" = "1" ] && return 0
  SUMMARY_WRITTEN=1
  local dest
  dest=$(summary_dest)
  {
    printf '## ctxspan impact\n\n'
    printf '### ctxspan failed\n\n'
    if [ -n "$FAIL_MSG" ]; then
      printf '%s\n\n' "$FAIL_MSG"
    else
      printf 'The action stopped before a report was produced.\n\n'
    fi
    if [ -n "${BASE:-}" ]; then
      printf 'Base `%s` (%s) → head `%s`.\n\n' "$(short_sha "$BASE")" "${BASE_SOURCE:-unknown}" "$(short_sha "${HEAD:-}")"
    fi
    local file
    for file in "$WORK/json.err" "$WORK/md.err" "$WORK/index.log"; do
      if [ -s "$file" ]; then
        printf '```\n'
        tail -n 20 "$file"
        printf '```\n\n'
      fi
    done
  } >>"$dest" 2>/dev/null || warn "cannot write the step summary to $dest"
}

# --- outputs ---------------------------------------------------------------

write_outputs() {
  [ "${OUTPUTS_WRITTEN:-0}" = "1" ] && return 0
  OUTPUTS_WRITTEN=1

  local affected="" worst=""
  if [ -f "$WORK/impact.json" ]; then
    affected=$(json_get "$WORK/impact.json" summary.affected_nodes || true)
    worst=$(json_get "$WORK/impact.json" summary.worst_severity || true)
  fi

  {
    printf 'gate=%s\n' "$GATE"
    printf 'affected=%s\n' "${affected:-0}"
    printf 'worst-severity=%s\n' "$worst"
    printf 'comment-id=%s\n' "$COMMENT_ID"
    printf 'comment-url=%s\n' "$COMMENT_URL"
    printf 'impact-json=%s\n' "$(native_path "$WORK/impact.json")"
    printf 'impact-markdown=%s\n' "$(native_path "$WORK/impact.md")"
    printf 'changed-files=%s\n' "$(native_path "$WORK/changed-files.txt")"
    printf 'truncated=%s\n' "$TRUNCATED"
  } >"$WORK/outputs.txt"

  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    cat "$WORK/outputs.txt" >>"$GITHUB_OUTPUT" 2>/dev/null || warn "cannot append outputs to GITHUB_OUTPUT"
  fi
}

# --- main ------------------------------------------------------------------

main() {
  if command -v cygpath >/dev/null 2>&1; then
    [ -n "${GITHUB_WORKSPACE:-}" ] && GITHUB_WORKSPACE=$(cygpath -u "$GITHUB_WORKSPACE")
    [ -n "${GITHUB_EVENT_PATH:-}" ] && GITHUB_EVENT_PATH=$(cygpath -u "$GITHUB_EVENT_PATH")
    [ -n "${GITHUB_OUTPUT:-}" ] && GITHUB_OUTPUT=$(cygpath -u "$GITHUB_OUTPUT")
    [ -n "${GITHUB_STEP_SUMMARY:-}" ] && GITHUB_STEP_SUMMARY=$(cygpath -u "$GITHUB_STEP_SUMMARY")
    [ -n "${GITHUB_PATH:-}" ] && GITHUB_PATH=$(cygpath -u "$GITHUB_PATH")
  fi

  validate_int depth "$INPUT_DEPTH" 1 5
  validate_int limit "$INPUT_LIMIT" 1 500
  validate_int max-files "$INPUT_MAX_FILES" 0 500000
  validate_int max-comment-bytes "$INPUT_MAX_COMMENT_BYTES" 1000 65536
  validate_int max-summary-bytes "$INPUT_MAX_SUMMARY_BYTES" 1000 1048576
  case "$INPUT_ON_ERROR" in
    fail | warn) : ;;
    *) die "invalid on-error: '$INPUT_ON_ERROR' (expected fail or warn)" 2 ;;
  esac

  MARKER=$(marker_for_suffix "$INPUT_MARKER_SUFFIX") || die "invalid marker-suffix: '$INPUT_MARKER_SUFFIX' (allowed: A-Z a-z 0-9 : _ -)" 2

  GITHUB_WORKSPACE=${GITHUB_WORKSPACE:-$(pwd)}
  local repo_workspace="$GITHUB_WORKSPACE"
  case "$INPUT_WORKING_DIRECTORY" in
    /*) cd "$INPUT_WORKING_DIRECTORY" || die "working-directory not found: $INPUT_WORKING_DIRECTORY" 1 ;;
    *) cd "$GITHUB_WORKSPACE/$INPUT_WORKING_DIRECTORY" || die "working-directory not found: $INPUT_WORKING_DIRECTORY" 1 ;;
  esac
  GITHUB_WORKSPACE=$(cd "$repo_workspace" && pwd -P)

  git rev-parse --git-dir >/dev/null 2>&1 || die "not a git repository: $(pwd) (actions/checkout is required)" 1

  if ! resolve_base; then
    die "cannot determine a base commit (event=$(basename "${GITHUB_EVENT_PATH:-none}") type; pass the base input or fetch-depth: 0)" 1
  fi
  if ! ensure_base_commit; then
    die "base $BASE is not present and could not be fetched (set fetch-depth: 0 or pass a reachable base)" 1
  fi
  compute_merge_base
  debug "base=$BASE head=$HEAD merge-base=$MB source=$BASE_SOURCE"

  if ! install_ctxspan; then
    die "ctxspan binary is unavailable" 1
  fi
  debug "ctxspan: ${CTXSPAN_VERSION:-unknown} at $BIN"

  if [ -n "$INPUT_FAIL_ON" ] && ! "$BIN" impact --help 2>&1 | grep -q -- '--fail-on'; then
    die "this ctxspan release does not support --fail-on; pin version: v0.10.0 or newer" 1
  fi

  CONFIGS=$(configs_list)
  if [ -n "$CONFIGS" ]; then
    while IFS= read -r cfg; do
      [ -n "$cfg" ] || continue
      [ -f "$cfg" ] || die "config not found: $cfg" 1
    done <<EOF
$CONFIGS
EOF
  else
    # Guard the auto-discovered workspace config against a hostile root:
    # (a committed .ctxspan/ctxspan.yaml must not index outside the checkout).
    probe=$(pwd -P)
    while :; do
      if [ -f "$probe/.ctxspan/ctxspan.yaml" ]; then
        if ! assert_config_inside_workspace "$probe/.ctxspan/ctxspan.yaml" "$repo_workspace"; then
          die "config $probe/.ctxspan/ctxspan.yaml root is outside GITHUB_WORKSPACE or unreadable (refusing to index)" 1
        fi
        break
      fi
      [ "$probe" = "/" ] && break
      probe=$(dirname "$probe")
    done
  fi
  compute_diff

  resolve_pr
  COMMENT_MODE=$(comment_mode)

  if [ "$ANALYZED_COUNT" -eq 0 ]; then
    GATE="no-changes"
    if [ "$COMMENT_MODE" != "off" ] && [ -n "$PR" ] && is_true "$INPUT_COMMENT_ON_EMPTY"; then
      build_empty_comment_body "$WORK/comment.md"
      upsert_comment "$PR" "$WORK/comment.md" 0 || true
    fi
  else
    run_index
    run_impact

    if [ "$COMMENT_MODE" != "off" ]; then
      build_comment_body "$WORK/impact.md" "$WORK/comment.md"
      upsert_comment "$PR" "$WORK/comment.md" 1 || true
    fi
  fi

  if [ "$COMMENT_MODE" = "required" ] && [ "$COMMENT_OK" != "1" ]; then
    COMMENT_REQUIRED_FAILED=1
  fi

  write_summary
  write_outputs

  if [ "$GATE" = "matched" ]; then
    error_annotation "ctxspan gate matched: ${INPUT_FAIL_ON} (exit 3); the comment and step summary have the report"
    exit 3
  fi
  if [ "$COMMENT_REQUIRED_FAILED" = "1" ]; then
    error_annotation "comment: required, but no comment was posted (read-only token, fork PR, or gh missing); the report is in the step summary"
    exit 1
  fi
  exit 0
}

main "$@"
