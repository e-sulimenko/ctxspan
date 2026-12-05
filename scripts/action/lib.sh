#!/usr/bin/env bash
# shellcheck shell=bash
# Pure helpers for the ctxspan composite action.
#
# Portability: bash 3.2 (macOS /bin/bash). No mapfile, no `declare -A`,
# no `${var,,}`, no `local -n`, no `wait -n`.
# Every function here is side-effect free unless its name says otherwise.

# --- annotations ----------------------------------------------------------

log() { printf '%s\n' "$*"; }

debug() {
  if [ "${RUNNER_DEBUG:-0}" = "1" ]; then
    printf '::debug::%s\n' "$*"
  fi
}

warn() {
  if [ "${GITHUB_ACTIONS:-}" = "true" ]; then
    printf '::warning::%s\n' "$*"
  else
    printf 'warning: %s\n' "$*" >&2
  fi
}

error_annotation() {
  if [ "${GITHUB_ACTIONS:-}" = "true" ]; then
    printf '::error::%s\n' "$*"
  else
    printf 'error: %s\n' "$*" >&2
  fi
}

notice() {
  if [ "${GITHUB_ACTIONS:-}" = "true" ]; then
    printf '::notice::%s\n' "$*"
  else
    printf '%s\n' "$*"
  fi
}

is_true() {
  case "${1:-}" in
    true | True | TRUE | 1 | yes | on) return 0 ;;
    *) return 1 ;;
  esac
}

# Converts a POSIX path to the runner-native form for values handed back to
# GitHub (artifact paths on Windows). No-op elsewhere.
native_path() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w "$1"
  else
    printf '%s\n' "$1"
  fi
}

# --- release assets -------------------------------------------------------

# Maps OS/arch to a published release asset name (without the release URL).
ctxspan_asset_name() { # os arch -> asset | non-zero
  case "$1:$2" in
    linux:x86_64) printf '%s\n' 'ctxspan-linux-x86_64' ;;
    linux:aarch64) printf '%s\n' 'ctxspan-linux-aarch64' ;;
    macos:arm64 | macos:aarch64) printf '%s\n' 'ctxspan-macos-aarch64' ;;
    macos:x86_64) printf '%s\n' 'ctxspan-macos-x86_64' ;;
    windows:x86_64) printf '%s\n' 'ctxspan-windows-x86_64.exe' ;;
    *) return 1 ;;
  esac
}

# --- comment marker -------------------------------------------------------

# Empty suffix -> the default marker; otherwise `<!-- ctxspan-impact:<suffix> -->`.
# The suffix is restricted to characters that are safe inside a jq string.
marker_for_suffix() { # suffix -> marker | non-zero
  case "$1" in
    "") printf '%s\n' '<!-- ctxspan-impact -->' ;;
    *[!A-Za-z0-9:_-]*) return 1 ;;
    *) printf '<!-- ctxspan-impact:%s -->\n' "$1" ;;
  esac
}

# --- exit codes -----------------------------------------------------------

# ctxspan impact: 0 report, 1 runtime error, 2 CLI misuse, 3 gate matched.
classify_impact_exit() { # code -> pass|error|misuse|matched
  case "$1" in
    0) printf '%s\n' 'pass' ;;
    3) printf '%s\n' 'matched' ;;
    2) printf '%s\n' 'misuse' ;;
    *) printf '%s\n' 'error' ;;
  esac
}

# --- byte-safe truncation -------------------------------------------------

# Copies `file` to `out`, cutting whole lines so `out` is at most `max` bytes.
# Returns 0 when truncated, 1 when copied whole. LC_ALL=C makes awk count bytes,
# so a cut never splits a UTF-8 sequence.
truncate_bytes() { # file max out
  local file="$1" max="$2" out="$3" size
  size=$(wc -c <"$file" | tr -d ' ')
  if [ "$size" -le "$max" ]; then
    cp "$file" "$out"
    return 1
  fi
  LC_ALL=C awk -v max="$max" 'BEGIN { n = 0 }
    { l = length($0) + 1; if (n + l > max) exit; print; n += l }' "$file" >"$out"
  return 0
}

# --- git helpers ----------------------------------------------------------

# A 40-zero SHA is git's "no such object" sentinel (new branch push).
zero_sha() {
  case "$1" in
    "" | *[!0]*) return 1 ;;
    *) return 0 ;;
  esac
}

git_has_commit() { # rev
  git rev-parse --verify --quiet "$1^{commit}" >/dev/null 2>&1
}

# --- JSON ------------------------------------------------------------------

# Prints a JSON scalar at a dotted path. Prefers jq (present on GitHub-hosted
# runners), falls back to python3 (self-hosted / local dry-run), then to sed for
# the few compact ctxspan fields we need. Returns 0 with empty output when the
# key is absent; returns 1 only when the file cannot be read.
json_get() { # file dotted.path
  local file="$1" path="$2"
  [ -f "$file" ] || return 1

  if command -v jq >/dev/null 2>&1; then
    local out
    if out=$(jq -r --arg p "$path" 'getpath($p | split(".")) // empty' "$file" 2>/dev/null); then
      printf '%s\n' "$out"
      return 0
    fi
  fi

  if command -v python3 >/dev/null 2>&1; then
    python3 - "$file" "$path" <<'PY'
import json
import sys

try:
    with open(sys.argv[1], encoding="utf-8") as handle:
        value = json.load(handle)
except Exception:
    sys.exit(0)

for key in sys.argv[2].split("."):
    if not isinstance(value, dict):
        value = None
        break
    value = value.get(key)

if value is None:
    pass
elif isinstance(value, bool):
    print("true" if value else "false")
elif isinstance(value, (int, float, str)):
    print(value)
PY
    return 0
  fi

  # Last-resort compact-JSON parser for the fields used by impact.sh/comment.sh.
  case "$path" in
    summary.affected_nodes) sed -n 's/.*"affected_nodes":\([0-9][0-9]*\).*/\1/p' "$file" | head -n 1 ;;
    summary.worst_severity) sed -n 's/.*"worst_severity":"\([a-z]*\)".*/\1/p' "$file" | head -n 1 ;;
    summary.partial) sed -n 's/.*"partial":\(true\|false\).*/\1/p' "$file" | head -n 1 ;;
    summary.files) sed -n 's/.*"files":\([0-9][0-9]*\).*/\1/p' "$file" | head -n 1 ;;
    summary.files_unmatched) sed -n 's/.*"files_unmatched":\([0-9][0-9]*\).*/\1/p' "$file" | head -n 1 ;;
    summary.omitted_by_limit) sed -n 's/.*"omitted_by_limit":\([0-9][0-9]*\).*/\1/p' "$file" | head -n 1 ;;
    schema) sed -n 's/.*"schema":"\([^"]*\)".*/\1/p' "$file" | head -n 1 ;;
    id) sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p' "$file" | head -n 1 ;;
    html_url) sed -n 's/.*"html_url":"\([^"]*\)".*/\1/p' "$file" | head -n 1 ;;
    *) : ;;
  esac
  return 0
}

# Writes {"body":"..."} for a file without external jq/python. Handles
# backslashes, quotes, tabs, CR and newlines; other control bytes are dropped.
json_body_from_file() { # file out
  local file="$1" out="$2"
  LC_ALL=C awk '
    BEGIN { printf "{\"body\":\"" }
    {
      line = $0
      gsub(/[\001-\010\013\014\016-\037]/, "", line)
      esc = ""
      n = length(line)
      for (i = 1; i <= n; i++) {
        c = substr(line, i, 1)
        if (c == "\\") esc = esc "\\\\"
        else if (c == "\"") esc = esc "\\\""
        else if (c == "\t") esc = esc "\\t"
        else if (c == "\r") esc = esc "\\r"
        else esc = esc c
      }
      printf "%s\\n", esc
    }
    END { printf "\"}" }' "$file" >"$out"
}

# --- base resolution ------------------------------------------------------

# Resolves BASE/HEAD/BASE_SOURCE from inputs and the GitHub event payload.
# Priority: inputs.base, pull_request.base.sha, merge_group.base_sha,
# push.before (non-zero), origin/<default>, HEAD~1.
resolve_base() {
  BASE=""
  BASE_SOURCE=""

  if [ -n "${INPUT_HEAD:-}" ]; then
    git_has_commit "${INPUT_HEAD}" || return 1
    HEAD=$(git rev-parse "${INPUT_HEAD}^{commit}") || return 1
  else
    HEAD=$(git rev-parse --verify --quiet 'HEAD^{commit}') || return 1
  fi

  if [ -n "${INPUT_BASE:-}" ]; then
    BASE="$INPUT_BASE"
    BASE_SOURCE="input base"
    return 0
  fi

  local event="${GITHUB_EVENT_PATH:-}" value default
  if [ -n "$event" ] && [ -f "$event" ]; then
    value=$(json_get "$event" pull_request.base.sha || true)
    if [ -n "$value" ]; then
      BASE="$value"
      BASE_SOURCE="pull_request.base.sha"
      return 0
    fi

    value=$(json_get "$event" merge_group.base_sha || true)
    if [ -n "$value" ]; then
      BASE="$value"
      BASE_SOURCE="merge_group.base_sha"
      return 0
    fi

    value=$(json_get "$event" before || true)
    if [ -n "$value" ]; then
      if zero_sha "$value"; then
        debug "event before is the zero sha (new branch); ignoring"
      else
        BASE="$value"
        BASE_SOURCE="push before"
        return 0
      fi
    fi

    default=$(json_get "$event" repository.default_branch || true)
    if [ -n "$default" ]; then
      if git_has_commit "origin/$default"; then
        BASE="origin/$default"
        BASE_SOURCE="origin default branch"
        return 0
      fi
    fi
  fi

  # origin/HEAD -> origin/main is set by actions/checkout; keep it as a hint.
  if git rev-parse --verify --quiet refs/remotes/origin/HEAD >/dev/null 2>&1; then
    BASE=$(git symbolic-ref --short refs/remotes/origin/HEAD 2>/dev/null || true)
    if [ -n "$BASE" ] && git_has_commit "$BASE"; then
      BASE_SOURCE="origin/HEAD"
      return 0
    fi
  fi
  if git_has_commit "origin/main"; then
    BASE="origin/main"
    BASE_SOURCE="origin default branch"
    return 0
  fi
  if git_has_commit "origin/master"; then
    BASE="origin/master"
    BASE_SOURCE="origin default branch"
    return 0
  fi

  if git_has_commit "${HEAD}~1"; then
    BASE=$(git rev-parse "${HEAD}~1")
    BASE_SOURCE="HEAD~1 fallback"
    return 0
  fi

  return 1
}

# Makes sure BASE is a commit we can diff against. Fetches a branch or a SHA
# from origin when the shallow checkout does not contain it.
ensure_base_commit() {
  if git_has_commit "$BASE"; then
    BASE=$(git rev-parse "$BASE^{commit}")
    return 0
  fi

  if git_has_commit "origin/$BASE"; then
    BASE=$(git rev-parse "origin/$BASE^{commit}")
    return 0
  fi

  debug "fetching base $BASE from origin"
  git fetch --no-tags --depth=1 origin "$BASE" >/dev/null 2>&1 ||
    git fetch --no-tags origin "$BASE" >/dev/null 2>&1 ||
    git fetch --no-tags origin "+refs/heads/$BASE:refs/remotes/origin/$BASE" >/dev/null 2>&1 ||
    return 1

  if git_has_commit "origin/$BASE"; then
    BASE=$(git rev-parse "origin/$BASE^{commit}")
    return 0
  fi
  git_has_commit "$BASE" && BASE=$(git rev-parse "$BASE^{commit}")
}

# Sets MB to the merge base of BASE and HEAD. Deepens a shallow clone once.
# Falls back to the base tip with a warning when no common ancestor is present.
compute_merge_base() {
  MB=$(git merge-base "$BASE" "$HEAD" 2>/dev/null) || MB=""

  local gitdir
  gitdir=$(git rev-parse --git-dir 2>/dev/null || true)
  if [ -z "$MB" ] && [ -n "$gitdir" ] && [ -f "$gitdir/shallow" ]; then
    debug "shallow clone: deepening to find a merge base"
    git fetch --no-tags --deepen=100 origin "$BASE" >/dev/null 2>&1 || true
    MB=$(git merge-base "$BASE" "$HEAD" 2>/dev/null) || MB=""
    if [ -z "$MB" ]; then
      git fetch --no-tags --unshallow origin >/dev/null 2>&1 || true
      MB=$(git merge-base "$BASE" "$HEAD" 2>/dev/null) || MB=""
    fi
  fi

  if [ -z "$MB" ]; then
    MB="$BASE"
    warn "no merge base with $BASE; using the base tip — the diff may include base-branch commits (set fetch-depth: 0 for exactness)"
  fi
}

# --- config ---------------------------------------------------------------

# INPUT_CONFIG: comma or newline separated list, one path per line on stdout.
configs_list() {
  printf '%s\n' "${INPUT_CONFIG:-}" |
    tr ',' '\n' |
    while IFS= read -r line; do
      line=$(printf '%s' "$line" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')
      if [ -n "$line" ]; then
        printf '%s\n' "$line"
      fi
    done
}

# Canonicalizes an existing directory, following symlinks. Returns non-zero when
# the path is missing or is not a directory (fail closed for the root guard).
canonical_dir() { # path
  local path="$1" out
  if out=$(readlink -f "$path" 2>/dev/null) && [ -n "$out" ] && [ -d "$out" ]; then
    printf '%s\n' "$out"
    return 0
  fi
  if command -v realpath >/dev/null 2>&1; then
    if out=$(realpath "$path" 2>/dev/null) && [ -n "$out" ] && [ -d "$out" ]; then
      printf '%s\n' "$out"
      return 0
    fi
  fi
  out=$(cd "$path" 2>/dev/null && pwd -P) || return 1
  [ -d "$out" ] || return 1
  printf '%s\n' "$out"
}

# Reads a YAML scalar after tags/anchors/quotes; returns non-zero for anything
# that cannot be interpreted safely (aliases, block scalars, flow collections,
# empty/null). This is deliberately conservative: the config is untrusted.
strip_yaml_scalar() { # raw
  local value
  value=$(printf '%s' "$1" | sed 's/[[:space:]]#.*$//' | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')

  while :; do
    case "$value" in
      '|'* | '>'* | '['* | '{'* | '*'*) return 1 ;;
      '!!'* | '!'* | '&'*)
        case "$value" in
          *[[:space:]]*) value=$(printf '%s' "$value" | sed 's/^[^[:space:]]*[[:space:]]*//') ;;
          *) return 1 ;;
        esac
        ;;
      *) break ;;
    esac
  done

  case "$value" in
    \"*\")
      value=${value#\"}
      value=${value%\"}
      ;;
    \'*\')
      value=${value#\'}
      value=${value%\'}
      ;;
    \"* | \'*) return 1 ;;
  esac

  case "$value" in
    '' | '~' | 'null' | 'Null' | 'NULL') return 1 ;;
  esac
  printf '%s\n' "$value"
}

# Extracts the effective `root:` (default `..`, matching ctxspan-config).
# Rejects duplicate keys and values it cannot parse; a config without a root
# key is checked with the default instead of being trusted.
config_root_value() { # config
  local cfg="$1" line count
  # Reject key spellings we cannot parse with the same semantics as serde_yaml
  # (quoted keys, spaces before the colon). Fail closed rather than accept.
  if grep -qE "^[[:space:]]*[\"']root[\"'][[:space:]]*:" "$cfg" 2>/dev/null; then
    return 1
  fi
  if grep -qE "^[[:space:]]*root[[:space:]]+:" "$cfg" 2>/dev/null; then
    return 1
  fi

  count=$(grep -cE "^[[:space:]]*[\"']?root[\"']?[[:space:]]*:" "$cfg" 2>/dev/null || true)
  case "$count" in
    '' | *[!0-9]*) return 1 ;;
  esac
  [ "$count" -le 1 ] || return 1

  line=$(sed -n 's/^[[:space:]]*root:[[:space:]]*//p' "$cfg" | head -n 1)
  if [ -z "$line" ]; then
    if grep -qE '^[[:space:]]*root:[[:space:]]*$' "$cfg"; then
      return 1
    fi
    printf '%s\n' '..'
    return 0
  fi
  strip_yaml_scalar "$line"
}

# Rejects a config whose effective `root:` is outside the workspace (a hostile
# PR config could otherwise index the runner filesystem). Fails closed: an
# unparsable value, a symlink escaping the checkout, or a missing directory is
# rejected rather than accepted.
assert_config_inside_workspace() { # config workspace
  local cfg="$1" workspace="$2" raw target cfgdir
  [ -f "$cfg" ] || return 0

  raw=$(config_root_value "$cfg") || return 1
  cfgdir=$(dirname "$cfg")
  case "$raw" in
    /*) target="$raw" ;;
    *) target="$cfgdir/$raw" ;;
  esac

  target=$(canonical_dir "$target") || return 1
  workspace=$(canonical_dir "$workspace") || return 1

  case "$target" in
    "$workspace" | "$workspace"/*) return 0 ;;
  esac
  return 1
}
