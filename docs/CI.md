# CI — ctxspan impact as a GitHub Action

The composite action indexes the repository, diffs the pull request, and posts
**one** comment (plus a job summary and an artifact) with `ctxspan impact`.
It calls only `git`, `curl`, `sha256sum`/`shasum`, `gh` and the pinned
`ctxspan` binary — code from the pull request is never executed.

## 30-second start

```yaml
name: impact
on: pull_request

permissions:
  contents: read
  pull-requests: write      # issues: write on some enterprise setups

jobs:
  impact:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0          # merge-base needs history
      - uses: e-sulimenko/ctxspan@v1
        with:
          version: v0.10.0        # pin the binary; "latest" is convenient but moves
          fail-on: critical,high  # optional gate
```

The action writes:

- a comment that starts with `<!-- ctxspan-impact -->` and is updated in place
  on every push (newest comment by the same login is patched, never duplicated);
- the full report to `$GITHUB_STEP_SUMMARY`;
- `impact.json`, `impact.md` and `changed-files.txt` as an artifact;
- outputs `gate`, `affected`, `worst-severity`, `comment-id`, `comment-url`,
  `impact-json`, `impact-markdown`, `changed-files`, `truncated`.

## Inputs

| Input | Default | Notes |
|---|---|---|
| `base` | `""` | Empty derives it from the event: `pull_request.base.sha`, `merge_group.base_sha`, `push.before`, then `origin/<default>`, then `HEAD~1`. |
| `head` | `""` | Empty uses the checked-out `HEAD`. |
| `version` | `latest` | Release tag, e.g. `v0.10.0`; ignored with `binary-path`. |
| `binary-path` | `""` | Existing binary (self-hosted, local dogfood). Skips the download. |
| `config` | `""` | One `ctxspan.yaml`, or several separated by comma/newline. Empty auto-discovers. |
| `working-directory` | `.` | Directory the action runs in. `git diff` stays repository-wide, while `ctxspan index .` and path resolution are cwd-relative; see [Working directory](#working-directory). |
| `comment` | `true` | `true`, `false`, or `required` (fails the step when no comment is posted). |
| `pr-number` | `""` | Empty reads `pull_request.number` or `number` from the event. |
| `github-token` | `""` | Empty uses `github.token`; the token is passed only through `GH_TOKEN`. |
| `fail-on` | `""` | Comma-separated gates for `ctxspan impact --fail-on` (see below). |
| `depth` | `3` | Impact depth 1–5. |
| `limit` | `200` | Affected nodes on the returned page 1–500. |
| `max-files` | `0` | Analyze at most N changed files; `0` = no limit. Truncation is marked partial. |
| `include-tests` | `false` | Keep test files. |
| `index-force` | `false` | Full rebuild instead of incremental. |
| `index-cache` | `true` | Restore/save `.ctxspan` with `actions/cache`. |
| `max-comment-bytes` | `60000` | Line-boundary truncation (GitHub's hard limit is 65536). |
| `max-summary-bytes` | `900000` | Summary truncation (summary limit is ~1 MB). |
| `marker-suffix` | `""` | `api` produces `<!-- ctxspan-impact:api -->` — one comment per service. |
| `artifact` | `true` | Upload the three files. |
| `artifact-name` | `ctxspan-impact` | Suffix it per matrix service. |
| `retention-days` | `14` | Artifact retention 1–90. |
| `on-error` | `fail` | `warn` keeps the job green when ctxspan itself fails (exit 1/2, index failure). |
| `comment-on-empty` | `true` | Update an existing comment to "no changes" when the diff is empty. |
| `verify-checksum` | `true` | Verify the release asset against `SHA256SUMS` when the release publishes one. |

## Gate: exit codes

`ctxspan impact --fail-on` exits **3** when a returned target matches, prints the
report to stdout and the reason to stderr. The action maps it as follows:

| Exit | Meaning | Action result |
|---|---|---|
| `0` | report produced, gate not matched | green |
| `3` | gate matched | **red step** (`gate=matched`), comment/summary/artifact are still written |
| `1` | ctxspan runtime error | red step (`on-error: warn` keeps it green) |
| `2` | CLI misuse (bad `fail-on`, depth/limit) | red step (`gate=error`, not `matched`) |

Gate values: `critical`, `high`, `medium`, `low` (matched when
`severity >= level`) and kinds/families `api`, `data`, `infra`, `route`,
`gql`, `table`, `column`, `collection`, `ch_table`, `ch_column`, `env`,
`topic`, `queue`, `exchange`, `component`, `hook`.

`--fail-on` checks the **returned page** only. When the report is `partial`
(cut by `--limit`, truncated by `max-files`, or a changed file has no nodes in
one of several graphs), the action adds a warning to the log, a "partial" row to
the summary and a note to the comment; the gate still fires, but its verdict is
incomplete. Raise `limit` or narrow the change set when you see it.

Use `on-error: warn` while adopting the gate. Do not use it to silence a gate:
exit 3 is never converted to green.

## Fork pull requests

The default `GITHUB_TOKEN` of a `pull_request` from a fork is read-only. The
action still indexes, runs impact and writes the **step summary and artifact**;
the comment step emits `::warning::read-only token (fork PR?)` and does not fail
the job. Options:

1. **Summary only** (default, safest). Reviewers open the run.
2. **Repository setting**: Settings → Actions → General → "Send write tokens to
   workflows from pull requests". The comment then works.
3. **Two-workflow pattern** (`pull_request_target` is *not* used by default):
   the `pull_request` workflow runs impact with `comment: false` and uploads the
   artifact; a second `workflow_run` workflow on the default branch downloads
   the artifact and posts the comment with a write token. Do not check out and
   index the fork's code with a write token.

`comment: required` turns a read-only token into an explicit failure, with a
message about the token rather than "ctxspan failed".

## Monorepo

**One combined comment** — pass several configs:

```yaml
- uses: e-sulimenko/ctxspan@v1
  with:
    config: |
      services/api/ctxspan.yaml
      services/web/ctxspan.yaml
```

`index` runs once per config, then a single `impact` receives all of them. A
file that matches the same relative path in two services is reported as
`ambiguous` in `unmatched_files`; use the full path.

**One comment per service** (recommended when reviewers differ):

```yaml
strategy:
  fail-fast: false
  matrix:
    service: [api, web]
steps:
  - uses: actions/checkout@v4
    with: { fetch-depth: 0 }
  - uses: e-sulimenko/ctxspan@v1
    with:
      config: services/${{ matrix.service }}/ctxspan.yaml
      marker-suffix: ":${{ matrix.service }}"
      artifact-name: ctxspan-impact-${{ matrix.service }}
      fail-on: critical
```

Distinct markers mean the jobs never patch each other's comments. On the first
run each service creates its own comment.

## Working directory

`git diff` is computed against the repository even when `working-directory` is a
subdirectory, but `ctxspan index .` and the path resolution that follows are
relative to that directory. A subdirectory run therefore sees every changed file
outside it as `unmatched` (the graph does not contain those paths). Two safe
patterns:

- keep `working-directory: .` (the repository root) and let `config.root` (or
  several `config` entries) select the services;
- or set `working-directory` to the service and accept that only that service's
  files are in the graph — do not expect a repo-wide comment from that job.

For multi-service repositories prefer the monorepo `config`/matrix patterns
above instead of `working-directory`.

## Cache and time

`.ctxspan/` is restored with `actions/cache` (`index-cache: true`). The cache key
includes the commit, with prefix restore-keys, so a stale cache is common; that
is safe. `ctxspan index` is incremental, removes deleted files and re-indexes
changed ones. If indexing still fails, the action removes `.ctxspan` and retries
once with `--force`. Set `index-force: true` to skip the incremental path.

The graph database is not uploaded as an artifact (size). The three report files
are.

## Security

- The token is only in `GH_TOKEN`; it is never written to argv, a git remote,
  the summary or the comment.
- No `set -x`; debug output never prints environment values.
- The action does not run `npm`, `cargo`, `make` or scripts from the PR. Parsing
  happens inside the downloaded, checksum-verified `ctxspan` binary.
- A `ctxspan.yaml` from the PR is checked: a `root:` outside
  `GITHUB_WORKSPACE` is rejected before indexing.
- The comment marker is not trusted on its own: only a comment authored by the
  token's own login is patched, so a third party cannot hijack the marker on a
  public PR.
- Artifacts contain repository paths and node ids. Keep the default retention
  and do not publish artifacts outside the repository.
- Pin `version` and the action revision (`@v1` moves; `@<sha>` does not).

## Troubleshooting

| Symptom | Cause / fix |
|---|---|
| `cannot determine a base commit` | `workflow_dispatch` without `base` and without a parent commit. Pass `base` or use a real event. |
| `no merge base ... using the base tip` | Shallow clone. Set `fetch-depth: 0` (the action deepens once, then falls back with a warning). |
| `config root escapes GITHUB_WORKSPACE` | The config points outside the checkout. Move `root` inside, or pass a base-branch config. |
| `read-only token (fork PR?)` | Expected for forks. See [Fork pull requests](#fork-pull-requests). |
| `comment: required` failure | No token/write permission or no `gh`. Install `gh` on self-hosted runners or use `comment: true`. |
| 403 on an enterprise instance | Add `issues: write` next to `pull-requests: write`. On GHES also set `GH_HOST` so `gh` talks to the appliance. |
| `the impact report is partial` | `--limit` cut the page or `max-files` cut the diff. Raise the value; do not read the gate as complete. |
| Comment says "Report truncated" | The whole body (marker, footer and report) exceeded `max-comment-bytes`. The full report is in the artifact. |
| A changed path contains a newline | `git diff -z` is NUL-safe, but the action hands the list to `ctxspan impact --stdin` as one path per line, so such names cannot be represented. Run `ctxspan impact --since <base>` manually for that repository. Whitespace-only names are kept in the list (the shell no longer trims them), but the CLI trims input paths. |
| Windows | Git Bash is best-effort: `bash -n` is tested, paths go through `cygpath`; prefer `ubuntu-latest` or `macos-latest`. |
| No `jq` on a self-hosted runner | The action falls back to `python3` and then to a small parser; `jq` is only needed for exact JSON in unusual setups. |

## Release assets

`release.yml` builds and publishes five files plus `SHA256SUMS`:

| Asset | Runner | Minimum |
|-------|--------|---------|
| `ctxspan-linux-x86_64` | `macos-14` + cargo-zigbuild | glibc 2.35 (Ubuntu 22.04+) |
| `ctxspan-linux-aarch64` | `macos-14` + cargo-zigbuild | glibc 2.35 |
| `ctxspan-macos-aarch64` | `macos-14` (native) | macOS 11.0 |
| `ctxspan-macos-x86_64` | `macos-14` (cross) | macOS 11.0 |
| `ctxspan-windows-x86_64.exe` | `windows-latest` (msvc) | Windows 10/11 x64 |

A `guard` job fails the release when the tag does not match
`workspace.package.version` in `Cargo.toml` (and `Cargo.lock` is stale).
`smoke` runs `--version`, `index`, `impact` and `coverage` on linux-x86_64,
macos-aarch64 and windows-x86_64 before `publish` accepts exactly those five
names and writes `SHA256SUMS`. Re-running the workflow on the same tag
overwrites the assets (`overwrite_files`); the checksum file is deterministic.

The action still verifies the downloaded asset against `SHA256SUMS`; releases
without the manifest produce a warning, not a failure. The curl installer and
`ctxspan upgrade` differ deliberately: they fail closed (exit 4 / an error) when
the manifest is missing or the hash differs. For self-hosted runners without
network access, build the binary and pass `binary-path`.

`release-packaging.yml` runs after a successful release: it renders
`Formula/ctxspan.rb` and `bucket/ctxspan.json` from the published `SHA256SUMS`
and opens one bump PR, then builds and pushes the multi-arch image to
`ghcr.io/e-sulimenko/ctxspan` (`vX.Y.Z`, `X.Y`, `latest`). Prereleases skip the
formula/manifest bump and do not move `latest`. `packaging-selftest.yml` gates
PRs that touch the installer, renderer, manifests, formula or Dockerfile.

## Verification status

- Linux: `bash -n`, unit tests (77 assertions) and the local dry-run suite
  (9 cases, fake `gh`, `CTXSPAN_ACTION_DRY_RUN=1`, real `ctxspan` binary, temp
  git repo) pass.
- Not verified in this environment: a real GitHub-hosted pull request (comment
  creation/update against the live API, pagination, bot login, fork permissions),
  macOS/Windows runners, and the selftest workflow itself. These require network
  and a scratch PR; they are the outstanding external verification for P-05.
- `shellcheck`/`actionlint` are not installed locally; `selftest.yml` runs
  shellcheck when present. YAML was parsed with PyYAML.
- P-14 distribution: the installer suite (`scripts/tests/install_test.sh`, 21
  cases over `file://` and a local 302 server), the packaging renderer
  self-test, `sh -n`/`bash -n`, JSON and YAML parsing pass locally. Not verified
  here: a real `curl | sh` against GitHub, `brew install`/`test`/`audit`,
  `scoop install`, the multi-arch ghcr push, and the packaging/release
  workflows themselves (they need tags and registry rights).

## Release checklist (before tagging v1)

- [ ] Resolve `actions/cache` and `actions/upload-artifact` to full commit SHAs
  in `action.yml` (`TODO(release)` comments mark both `uses:` lines). Do not
  ship moving `@v4` tags on the public action.
- [ ] Run the scratch-PR E2E from [Verification status](#verification-status):
  two pushes must keep the same `comment-id`.
- [ ] Confirm every published asset in `release.yml` has a `SHA256SUMS` entry
  and that `install.sh` verifies it on Linux and macOS.
- [ ] Exercise macOS and Windows runners once; keep Windows documented as
  best-effort until then.

