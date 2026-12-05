# `impact` — contract and details

`ctxspan impact` answers one question from a change set: **what may be affected?**
It walks incoming edges (who depends on the change) and outgoing effects (what the
changed code touches), then ranks targets by severity. This page is the full
contract behind the 60-second summary in
[README.md](../README.md#impact-in-60-seconds). Commands: [CLI.md](CLI.md);
worked examples: [QUICKSTART.md](QUICKSTART.md); CI: [CI.md](CI.md).

Two passes start from the nodes of the changed files. Data, env and topic nodes are
reported, never expanded. Answers are **advisory only**: an empty `affected` list is
not proof that nothing is affected.

## Severity

Each target carries a `severity` (`critical` → `low`). Base severity comes from the
target's kind class, the direction of the edge and the distance from the nearest seed:

| Target class | Dependent (incoming) | Effect (outgoing) |
|---|---|---|
| entry points: `route`, `gql` | `critical` ≤2 hops, `high` 3, `medium` beyond | `critical` 1 hop, `high` 2, `medium` 3, `low` beyond |
| data/infra: `table`, `column`, `collection`, `ch_table`, `ch_column`, `ch_mv`, `mongo_field`, `env`, `topic`, `queue`, `exchange`, `binding`, `http_call` | `critical` ≤2 hops, `high` 3, `medium` beyond | `critical` 1 hop, `high` 2, `medium` 3, `low` beyond |
| UI: `component`, `hook`, `ui_route` | `high` ≤2 hops, `medium` 3, `low` beyond | `medium` 1 hop, `low` beyond |
| structural: `fn`, `class`, `mod`, `struct`, `impl`, `trait`, `enum`, `const` | `medium` ≤2 hops, `low` beyond | `medium` ≤2 hops, `low` beyond |

Steps afterwards only ever lower the level:

- read effects (`READS` / `CONSUMES`) are one level quieter than write effects;
- import-only chains are `low` — "who imports the file" is not critical;
- test paths are `low` (reachable only with `--include-tests`);
- a chain whose weakest edge has confidence `< 0.8` loses one level (`<`, not `<=`).

Traversal has an internal candidate cap (10 000 per pass) independent of `--limit`,
so severity-first ranking decides the page: `--limit 1` keeps the loudest target, not
the nearest one. Page order is severity desc → distance asc → kind priority →
confidence desc → id. A single changed file with more than 200 symbols is truncated
and sets `partial: true`.

Defaults: depth 3, limit 50, test files excluded (`--include-tests` keeps them).
Files without nodes are listed in `unmatched_files`; the response always carries
`advisory` and never calls a list complete.

## Output contract

The JSON schema tag is `ctxspan.impact.v1`. Top-level keys: `schema`, `query`,
`changed`, `files`, `unmatched_files`, `unlinked`, `summary`, `checklist`,
`affected`, `advisory`, `next_step` (when there is a safe follow-up) and
`workspace` (workspace mode only).

### `affected[]`

One row per target: `node`, `distance`, `via` (id chain `[seed, …, parent]`),
`relation` (kind of the last edge), `via_kinds` (one kind per hop), `severity`,
`confidence` (weakest edge along the chain), `direction` (`dependent` | `effect`),
`root`, and — cross-repo — `cross_repo`, `link_kind`, `link_confidence`,
`via_links`.

### `summary`

Counts (`files`, `files_matched`, `files_unmatched`, `changed_nodes`, `seeds`,
`affected_nodes`, per-kind counters) plus page-derived fields:

| Field | Meaning |
|---|---|
| `partial` | the page or the input is incomplete (limit, seed truncation, stale artifact, unmatched files, test files excluded by the default filter) |
| `omitted_by_limit` | targets dropped by `--limit` |
| `severity_counts` | `critical` / `high` / `medium` / `low` on the returned page |
| `worst_severity` | loudest severity on the page |
| `min_confidence`, `median_confidence` | weakest / median chain confidence on the page |
| `low_confidence_edges` | targets whose weakest chain confidence is below 0.8 |
| `confidence_samples` | how many targets on the page carry a confidence at all |
| `test_targets_excluded` | test targets hidden by the default filter (counted before `--limit`) |
| `cross_repo_targets`, `cross_repo_roots`, `http_calls` | workspace and client-call counters |
| `blind_spots` | plain-language limits of the seeds (module-only file, router config, middleware order) |

`worst_severity`, `min_confidence` and `median_confidence` are **omitted** (not
`null`) when the page is empty or no target has a confidence; consume them as
optional fields.

### `checklist`

Self-contained top-10 of the ranked page: `rank`, `node`, `severity`, `distance`,
`direction`, `relation`, `confidence`, `via`, `why` (one line, e.g. "route
dependent at distance 1 via HANDLES from fn:src/users.ts#createUser"), plus
`cross_repo` / `via_links`. `affected` is not truncated by `checklist`.

### `unlinked[]`

Every changed seed with no usable static edges, with `reason_kind` and a readable
`reason`: `no_edges`, `no_handler`, `no_resolver`, `no_reads_writes`, `no_reads`,
`no_publishes_consumes`, `no_data`. An empty result is not proof that the code has
no callers — a seed listed here has nothing to walk.

## Test filter

The default test filter covers `test/`, `tests/`, `e2e/`, `cypress/`, `testdata/`,
`__tests__/`, `__mocks__/`, `__snapshots__/`, `.spec.`, `.test.`, `.e2e-spec.`,
`_test.go`, `_test.rs`. `--include-tests` (MCP `include_tests`) keeps them, and
`summary.test_targets_excluded` still reports how many were hidden.

## `--fail-on` and exit codes

`--fail-on critical,high` exits **3** when a returned target matches. Levels match
`severity >= level`; kinds and families are accepted too:

```
api, data, infra, route, gql, table, column, collection, ch_table, ch_column,
env, topic, queue, exchange, binding, component, hook
```

The report is printed first, the reason goes to stderr, and a `partial` page warns
there as well. `--fail-on` checks the **returned page** only: when the log says the
report is `partial`, raise `--limit` or narrow the change set.

| Exit | Meaning |
|---|---|
| `0` | report produced, gate not matched |
| `1` | runtime error |
| `2` | CLI misuse (bad `--fail-on`, depth/limit out of range) |
| `3` | gate matched |

Distinguish "gate matched" (3) from "ctxspan failed" (1) in scripts:

```bash
set +e
ctxspan impact --working-tree --format json --fail-on critical > impact.json
code=$?
set -e
case "$code" in
  0) echo "no critical impact" ;;
  3) echo "critical impact found"; exit 1 ;;
  *) echo "ctxspan failed (code $code)"; exit "$code" ;;
esac
```

## Workspace and cross-repo impact

```bash
ctxspan workspace init --repo api=./services/api --repo worker=./services/worker
ctxspan workspace link
ctxspan impact --workspace ctxspan.workspace.yaml --repo api --files src/users.ts
ctxspan serve --workspace ctxspan.workspace.yaml
```

- Links are static (`topic`, `env`, `http`, `data`, `package`, explicit `links:`),
  not runtime traffic. `graph.db` files are never merged and ids are not prefixed.
  A missing link is not proof another service is unaffected.
- `affected[]` gains `cross_repo`, `link_kind`, `link_confidence` and `via_links`;
  `workspace` carries `source`, `stale`, `repos` and the link counters.
- `--no-refresh` keeps a stale artifact and marks the report `partial`;
  `--no-cross-repo` turns traversal off without unloading the workspace.
  `serve --workspace` follows cross-repo links by default.

## Formats

- `--format text` (default) — aligned columns for a terminal.
- `--format markdown` — a table ready for a PR comment.
- `--format json` — the stable `ctxspan.impact.v1` contract above.

The impact overlay of `visualize` consumes the JSON report:

```bash
ctxspan impact --since origin/main --format json > /tmp/impact.json
ctxspan visualize --impact /tmp/impact.json --from "POST /api/users" \
  --to column:public.users.email --no-open
```

## GitHub Actions

The composite action indexes, comments on the PR, writes the job summary and
uploads the report. Pin the binary version and keep history for a correct merge
base:

```yaml
permissions:
  contents: read
  pull-requests: write
steps:
  - uses: actions/checkout@v4
    with:
      fetch-depth: 0
  - uses: e-sulimenko/ctxspan@v1
    with:
      version: v0.10.0
      fail-on: critical,high
```

Full inputs, fork-PR behavior, monorepo setups and troubleshooting: [CI.md](CI.md).

Without the action (gate on critical/high, keep the full report):

```yaml
- name: ctxspan impact gate
  run: |
    ctxspan index .
    ctxspan impact --since "${{ github.event.pull_request.base.sha }}" \
      --format markdown --fail-on critical,high
```
