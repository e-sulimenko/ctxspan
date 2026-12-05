#!/usr/bin/env bash
# shellcheck shell=bash
# Idempotent PR comment upsert through the GitHub CLI.
#
# Inputs (env): GH_TOKEN, GITHUB_REPOSITORY, CTXSPAN_ACTION_DRY_RUN
# Globals set:  COMMENT_ID, COMMENT_URL, COMMENT_ACTION, COMMENT_OK
#
# The token only ever lives in GH_TOKEN (read by gh). It is never put into
# argv, a git remote, the summary, or the comment body.

gh_permission_error() { # stderr file
  grep -qE 'HTTP (401|403|404)|Resource not accessible|Not Found|Bad credentials' "$1" 2>/dev/null
}

gh_error_line() { # stderr file
  sed -n '1,3p' "$1" 2>/dev/null | tr '\n' ' ' | sed 's/[[:space:]]*$//'
}

# Echoes the id of the newest comment by `login` whose body starts with
# `marker`, or nothing. Listing is paginated; --jq runs inside gh (gojq), so
# no external jq is needed.
find_comment_id() { # pr marker login
  local pr="$1" marker="$2" login="$3" filter ids
  filter=".[] | select(.user.login==\"$login\") | select(.body|startswith(\"$marker\")) | .id"
  if ! ids=$(gh api --paginate "repos/$GITHUB_REPOSITORY/issues/$pr/comments?per_page=100" \
    --jq "$filter" 2>"$WORK/gh-list.err"); then
    return 1
  fi
  printf '%s\n' "$ids" | sed '/^[[:space:]]*$/d' | tail -n 1
}

comment_request() { # method url
  if gh api -X "$1" "$2" --input "$WORK/payload.json" >"$WORK/resp.json" 2>"$WORK/gh-http.err"; then
    return 0
  fi
  if grep -q 'HTTP 5' "$WORK/gh-http.err" 2>/dev/null; then
    sleep 2
    gh api -X "$1" "$2" --input "$WORK/payload.json" >"$WORK/resp.json" 2>"$WORK/gh-http.err"
    return $?
  fi
  return 1
}

# Upserts one comment. create_if_missing=0 only updates an existing comment
# (used for the "no changes" case, so we do not spam a fresh PR).
# Returns 0 when the comment was posted/simulated, 1 otherwise.
upsert_comment() { # pr body_file create_if_missing
  local pr="$1" body="$2" create="$3" id

  COMMENT_ID=""
  COMMENT_URL=""
  COMMENT_ACTION="skipped"
  COMMENT_OK=0

  if [ "${CTXSPAN_ACTION_DRY_RUN:-0}" = "1" ]; then
    log "dry-run: comment body is at $body; gh was not called"
    COMMENT_OK=1
    return 0
  fi

  if [ -z "${GITHUB_REPOSITORY:-}" ] || [ -z "$pr" ]; then
    warn "no pull request in this event; the report is in the step summary only"
    COMMENT_ACTION="failed"
    return 1
  fi
  if [ -z "${GH_TOKEN:-}" ]; then
    warn "no github-token (fork PR or missing permissions); the report is in the step summary only"
    COMMENT_ACTION="failed"
    return 1
  fi
  if ! command -v gh >/dev/null 2>&1; then
    warn "gh is not installed; the report is in the step summary only"
    COMMENT_ACTION="failed"
    return 1
  fi

  GH_LOGIN=$(gh api user --jq .login 2>/dev/null || true)
  case "$GH_LOGIN" in
    '' | *[!A-Za-z0-9-]*) GH_LOGIN="github-actions[bot]" ;;
  esac

  if ! id=$(find_comment_id "$pr" "$MARKER" "$GH_LOGIN"); then
    if gh_permission_error "$WORK/gh-list.err"; then
      warn "read-only token (fork PR?) — cannot list comments; see the step summary"
    else
      warn "cannot list PR comments: $(gh_error_line "$WORK/gh-list.err")"
    fi
    COMMENT_ACTION="failed"
    return 1
  fi

  if [ -z "$id" ] && [ "$create" != "1" ]; then
    debug "no existing ctxspan comment to update"
    COMMENT_OK=1
    return 0
  fi

  json_body_from_file "$body" "$WORK/payload.json"

  if [ -n "$id" ]; then
    if comment_request PATCH "repos/$GITHUB_REPOSITORY/issues/comments/$id"; then
      COMMENT_ACTION="updated"
    fi
  else
    if comment_request POST "repos/$GITHUB_REPOSITORY/issues/$pr/comments"; then
      COMMENT_ACTION="created"
    fi
  fi

  if [ "$COMMENT_ACTION" = "skipped" ]; then
    if gh_permission_error "$WORK/gh-http.err"; then
      warn "read-only token (fork PR?) — the comment was not posted; see the step summary"
    else
      warn "comment API failed: $(gh_error_line "$WORK/gh-http.err")"
    fi
    COMMENT_ACTION="failed"
    return 1
  fi

  COMMENT_ID=$(json_get "$WORK/resp.json" id || true)
  COMMENT_URL=$(json_get "$WORK/resp.json" html_url || true)
  COMMENT_OK=1
  notice "ctxspan comment $COMMENT_ACTION${COMMENT_ID:+ #$COMMENT_ID}"
  return 0
}
