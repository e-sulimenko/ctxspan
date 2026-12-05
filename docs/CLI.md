# CLI reference

Every `ctxspan` command, grouped by task. The README keeps a short list; this page
keeps the flags. MCP tools carry the same names in snake_case (`blast-radius` →
`blast_radius`, `route-to-data` → `route_to_data`, `env-usage` → `env_usage`);
`span` (CLI) is exposed as `context` (MCP). Full `impact` contract:
[IMPACT.md](IMPACT.md); per-command help: `ctxspan <command> --help`.

## Build the graph

| Command | What it does |
|---|---|
| `init [PATH]` | Create repo `.ctxspan/` and `~/.ctxspan/ctxspan.yaml` when missing |
| `index [PATH]` | Scan the repo and build the graph. `--force` = full rebuild; `--jobs N` = parallel parse; `--timings` = per-extractor timings on stderr; `--json` = `ctxspan.index.v1`; `--quiet` / `--progress`. Creates `.ctxspan/` when it is missing |
| `watch [PATH]` | Incremental index when files change (`--jobs`, `--timings`). Skips `.ctxspan/`, `.git`, `target`, `node_modules` |
| `visualize [PATH]` | Open the indexed graph in a browser on `127.0.0.1` (`--no-open` skips the browser); `--since/--files/--impact` add the change overlay, `--from/--to/--kinds/--direction/--path-hops` a node path, `--callers/--callers-depth` callers |
| `extractors [list]` | Extractor registry: what runs, in what order, and `--extractors/--no-extractor` overrides |

## Query the graph

| Command | What it does |
|---|---|
| `find NAME` | Find a symbol by name (`--contains` for substring, `--workspace FILE` for every repo) |
| `callers NAME` | Who calls this function |
| `callees NAME` | What this function calls |
| `references NAME` | Incident edges (except DEFINES) |
| `explain NAME` | One node's static edges with `extractor`, `path:line`, `confidence`, a fixed `why`, and the documented blind spots of those extractors. Human by default; `--json` is the stable contract |
| `neighbors NAME` | BFS around a symbol (`--depth`, `--edge-kind`) |
| `route-to-data ROUTE` | HTTP/GraphQL origin → handler → `READS`/`WRITES` (Axum, Express, NestJS, `gql:*`); the `HANDLES`/`RESOLVES` hop does not consume `--depth`. `unlinked_kind` separates `no_handler`, `no_resolver`, `no_data` from `external` (the chain ends at an external client or ClickHouse) and `test_fixture` (a route from a spec file) |
| `env-usage NAME` | Code that `READS` an env var (names only) |
| `coverage` | Holes: route without `HANDLES`, table/collection without `READS`/`WRITES`, gql without `RESOLVES`. Test files/specs are excluded by default (`--include-tests` restores them, `test_holes_excluded` counts them); a client-only repo reports `client_operations` instead of gql holes |
| `blast-radius NODE` | Incoming impact subgraph (advisory); test files/specs are hidden by default and counted in `summary` |
| `span --text TEXT` | Anchors in the text → one graph package; empty stdout when none resolve |
| `shared NAME` | Same `topic`, `route` or `env` id across `--config` graphs or a `--workspace FILE`. Does not merge them |
| `boundaries NAME` | `IMPORTS` that cross a `pkg`, `crate` or `mod`; `--offset` pages the two lists by 50 |
| `stats` | Node/edge counts plus `indexed_at` / `index_age_seconds` |

## Review a change

| Command | What it does |
|---|---|
| `impact [PATH...]` | Change set → possibly affected nodes: `--files`, `--since REF`, `--staged`, `--working-tree`, `--stdin`; `--depth`, `--limit`, `--include-tests`, `--format text\|json\|markdown`, `--fail-on GATE` (exit 3); `--workspace`, `--repo`, `--no-cross-repo`, `--no-refresh` for cross-repo impact |
| `workspace <cmd>` | Cross-repo links: `init --repo name=path`, `link [--json] [--no-write] [--kind K]`, `list`, `validate`, `remove --kind K --id ID` |

## MCP and maintenance

| Command | What it does |
|---|---|
| `serve` | MCP server (stdio); `--workspace FILE` loads every repo and enables cross-repo `impact` by default |
| `setup` | Put this binary on `PATH` and wire the MCP server into OpenCode, Cursor, Claude Code, VS Code/Copilot, Windsurf or Devin (`--host`, `--project`, `--dry-run`, `--force`, `--print`) |
| `doctor` | Read-only diagnostics for the binary, `PATH`, home yaml, repo graph, coverage and host configs (`--json`; exit `0` ok, `2` warn, `1` error) |
| `check FILE.json` | Compare the graph to golden JSON |
| `upgrade` | Replace this binary with a newer verified release (`--check`, `--force`) |

## Global flag

`--config path/to/ctxspan.yaml` — CLI, fixtures and tests only; the default is a
walk-up to the repo `.ctxspan/` plus the home yaml. It is not used in `mcp.json`;
`index` / `init` / `check` accept at most one and `doctor` rejects it. See
[CONFIG.md](CONFIG.md).
