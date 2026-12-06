# ctxspan

AI agents answer “what does this change touch?” by grepping and opening files: it burns
context, misses the route → handler → table → topic chain, and still sounds certain.
ctxspan indexes the repository once and answers with a short, sourced list. One binary;
at runtime nothing leaves your machine.

```bash
git diff --name-only origin/main | ctxspan impact --stdin
```

```text
IMPACT  1 file → 6 affected (depth 3, limit 50, tests excluded, worst critical, index 2s old)
changed (3)
  mod:src/users               src/users.ts
  fn:src/users.ts#createUser  src/users.ts:1
  fn:src/users.ts#getUser     src/users.ts:5

what to check first (6)
  CRITICAL
   1  route:GET /api/users/:id                     src/app.ts:8              d1    HANDLES  0.90
   2  route:POST /api/users                        src/app.ts:7              d1    HANDLES  0.90
   3  column:public.users.user_id                  migrations/001_users.sql  d1    WRITES   0.85
   4  table:public.users                           migrations/001_users.sql  d1    WRITES   0.85
  …
```

Bundled `fixtures/fullstack-slice`, condensed (`…` = trimmed). Answers are
**advisory only** — they show what the graph found and what it may have missed, so `impact` and `blast_radius` never report a change is safe.

[Install](#install) · [5-minute quickstart](docs/QUICKSTART.md) · [`impact` contract](docs/IMPACT.md) · [Status](docs/STATUS.md)

## Why it exists

- **Context, not a grep spree.** A bounded subgraph instead of 20 opened files and
  a guess.
- **Across layers.** HTTP/GraphQL → handler → table/column → env/queue, not just
  who calls whom.
- **Honest about gaps.** Every edge carries provenance; `blind_spots`, `unlinked`
  and `partial` instead of a confident "safe".

The longer story: [docs/BACKGROUND.md](docs/BACKGROUND.md).

## What it answers

- **`impact <change set>`** — from a diff (`--stdin`, `--since`, `--staged`, `--working-tree`,
  `--files`): dependents and effects — routes, tables, columns, collections, env, topics — ranked by severity.
- **`route-to-data "<METHOD /path>"`** — route or `gql:Query.name` → handler →
  `READS`/`WRITES`, plus the UI that calls it.
- **`coverage`** — holes the graph knows: route without `HANDLES`, table/collection without `READS`/`WRITES`, operation without `RESOLVES`.

`ctxspan visualize` opens the indexed graph in a browser: impact overlay, node paths, callers.

## Install

The installers below ship a prebuilt binary; none needs Rust.

| System | Install |
|--------|---------|
| macOS, Apple Silicon or Intel | `brew install e-sulimenko/tap/ctxspan` |
| Linux / macOS | curl installer (below) |
| Windows 10/11 x64 | Scoop (below) |

```bash
# curl installer: verifies the release SHA256SUMS and refuses a mismatch (exit 4)
curl -fsSL https://raw.githubusercontent.com/e-sulimenko/ctxspan/main/scripts/install.sh | sh
```

```powershell
scoop bucket add ctxspan https://github.com/e-sulimenko/scoop-bucket
scoop install ctxspan
```

Docker, no install — sources read-only, graph inside the mount:

```bash
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/repo" ghcr.io/e-sulimenko/ctxspan:0.10 index
```

Air-gapped: copy the binary from [Releases](https://github.com/e-sulimenko/ctxspan/releases),
`chmod +x`, put it on `PATH`; nothing is downloaded at runtime. Installer flags,
uninstall and troubleshooting: [docs/INSTALL.md](docs/INSTALL.md).

Update with `ctxspan upgrade` (verifies `SHA256SUMS`). Build from source: `cargo install
--path crates/ctxspan`; the release files, one script per host named after it:
`./scripts/build-binaries-macos.sh` on macOS (all five), `./scripts/build-binaries-ubuntu.sh`
on Ubuntu/Linux (Linux and Windows), `./scripts/build-binaries-windows.ps1` on Windows
(the Windows file).

## Wire it into your editor

```bash
ctxspan setup                          # OpenCode: MCP server + prompt plugin
ctxspan setup --host cursor            # ~/.cursor/mcp.json
ctxspan setup --host claude --project  # .mcp.json in this repo
ctxspan doctor                         # binary, PATH, graph, every host config
```

Hosts: OpenCode (default), Cursor, Claude Code, VS Code/Copilot, Windsurf, Devin.
`--project` writes the repo config and `--print` shows the entry without writing;
`setup` also puts the binary on `PATH`. In OpenCode the plugin runs `ctxspan span`
before the model. `doctor` exits `0` ok, `2` warnings, `1` errors (`--json` for CI).
Details: [docs/CONFIG.md](docs/CONFIG.md).

## Quickstart

```bash
ctxspan index                        # build .ctxspan/graph.db; re-run after changes
ctxspan impact --files src/users.ts  # change → routes, tables, columns, env
ctxspan route-to-data "POST /api/users"
ctxspan coverage                     # routes, operations, tables with no known data
```

Four commands with real output and the bundled demo: [docs/QUICKSTART.md](docs/QUICKSTART.md).
Indexing is parallel: **~1.3×** at 277 files (7.24 → 5.58 s), **2.1×** on a 401-file synthetic
repo, **2.0–2.1×** on a real 1684-file Node/TS service (17.3 → 14.6 s, cold, jobs 1 → 8) and
**21.3 s** for a 3647-file React app. The 4–5× target is **not met**; RSS grows ~2.0× (target
1.5×). `--jobs 8` for larger repos, and a cold/warm table comes from
`scripts/bench_index.sh --repo <path> --jobs 1,2,4,8 --runs 5`.

## `impact` in 60 seconds

```bash
git diff --name-only origin/main | ctxspan impact --stdin
ctxspan impact --since origin/main --format markdown
ctxspan impact --files src/users.ts --format json   # ctxspan.impact.v1
```

Both directions are walked: **dependents** (who handles or imports the change) and
**effects** (`READS`/`WRITES`: what it touches). Defaults: depth 3, limit 50, tests
excluded (`--include-tests` keeps them); `unmatched_files` is always listed and every
answer carries `advisory`.

| Severity | When |
|----------|------|
| `critical` | an API/data/infra node (`route`/`gql`, `table`/`column`, `env`, `topic`) within 2 incoming hops, or within 1 outgoing write hop |
| `high` | such a node at 3 incoming hops, a UI component/hook within 2, or an API/data/infra effect at 2 |
| `low` | everything further away — structural nodes, import-only chains, test paths and confidence-downgraded chains |

Between them is `medium`: structural nodes and deeper hops. Read effects
(`READS`/`CONSUMES`) are one level quieter than writes; import-only chains and test
paths are `low`; a chain with a weakest edge `< 0.8` confidence loses one level and
ranking is severity-first — `--limit 1` keeps the loudest target, not the nearest.

CI gate: `--fail-on critical,high` exits **3** when a returned target matches
(`severity >= level`, or a kind); the report prints first, the reason goes to
stderr, and a `partial` page also warns there.

| Exit | Meaning |
|------|---------|
| `0` | report produced, gate not matched |
| `1` | runtime error |
| `2` | CLI misuse |
| `3` | gate matched |

GitHub Action (indexes, comments on the PR, uploads the report):

```yaml
- uses: e-sulimenko/ctxspan@v1
  with:
    version: v0.10.0
    fail-on: critical,high
```

- **Cross-repo:** `ctxspan workspace init --repo api=./services/api --repo worker=./services/worker`
  and `workspace link` build links; `impact --workspace ctxspan.workspace.yaml --repo api --files
  src/users.ts` uses them.
- Links are static (`topic`, `env`, `http`, `data`, `package`, explicit `links:`),
  not runtime traffic; `graph.db` files are never merged and ids are not prefixed.
  `--no-cross-repo` answers locally, `--no-refresh` keeps a stale artifact (`partial`).
- A missing link is not proof another service is unaffected.

Every field of `summary`/`checklist`/`affected`, the kind list for `--fail-on`, the test filter, `omitted`/`partial` semantics and Action examples: [docs/IMPACT.md](docs/IMPACT.md).

## CLI commands

| Task | Commands |
|------|----------|
| Build | `init`, `index`, `watch` |
| Explore | `visualize`, `span` |
| Query | `find`, `explain`, `route-to-data`, `coverage` |
| Change review | `impact`, `workspace` |
| MCP / maintenance | `serve`, `setup`, `doctor` |

Also: `callers`, `callees`, `references`, `neighbors`, `blast-radius`, `shared`, `boundaries`, `env-usage`, `stats`, `check`, `upgrade`, `extractors` — see [docs/CLI.md](docs/CLI.md).

## MCP tools

`ctxspan serve` runs over stdio; run `ctxspan index` first. Re-indexing reloads the
graph without a restart, but a **new binary** needs one (**Cmd+Q** in Cursor).

| Tool | Answers |
|------|---------|
| `find` | a symbol by name or id (`contains`, `root`) |
| `callers` / `callees` | who calls a function / what it calls |
| `references` | every incident edge except `DEFINES` |
| `explain` | why a node has its edges: `why`, provenance, extractor blind spots |
| `neighbors` | a bounded BFS subgraph around a symbol |
| `boundaries` | `IMPORTS` across a `pkg`/`crate`/`mod` boundary |
| `shared` | one `topic`/`route`/`env` id across graphs (never merged) |
| `blast_radius` | what may be affected if this node changes (advisory) |
| `env_usage` | which code reads an env var (names only) |
| `route_to_data` | route or GraphQL operation → handler → `READS`/`WRITES` |
| `impact` | changed paths → possibly affected nodes (git is not run) |
| `context` | text → one bounded subgraph; `not_found` + `next_step` instead of empty output |
| `coverage` | holes — check before trusting an empty `blast_radius` |
| `stats` | graph size and index freshness |

Names are snake_case here; the CLI keeps kebab-case (`blast-radius`), and CLI `span` is the MCP `context` tool. Details: [docs/CONFIG.md](docs/CONFIG.md).

## What it understands

Routes (Axum, Express, NestJS, Fastify, Next.js), GraphQL (Nest decorators, Apollo
resolvers, `.graphql`, graphql-js), data (SQL migrations and literals, Prisma,
TypeORM, Sequelize, Mongo/Mongoose, ClickHouse), UI (React, Apollo hooks, HTTP
clients), infra (Kafka, RabbitMQ, env names).

| Layer | What it adds |
|-------|--------------|
| Routes | `route:METHOD path` + `HANDLES`, Express mount prefixes, Next.js App/Pages |
| GraphQL | `gql:` + `RESOLVES`; client hooks and codegen documents link to operations |
| Data | `table`/`column`, `collection`/`mongo_field`, `ch_table`/`ch_column`, `READS`/`WRITES` — column-level for Prisma and TypeORM |
| UI | `component`, `hook`, `RENDERS`, `USES_HOOK`, `CALLS` from `http-client` seeds |
| Infra | `topic`, `exchanges`/`queues`/`bindings`, `env:NAME` (names only) |

Live-tested on public OSS; not a complete graph of every table or route. Blind spots: [docs/EXTRACTORS.md](docs/EXTRACTORS.md).

## Limits and skipped patterns

- **CALLS** — Rust: free fn, import/path, unique method/`Type::method`; macros skipped. TS: free/import (relative, `tsconfig` `paths`, bare `pkg:name`) and unique `obj.foo()` / `obj?.foo()` / `User.save()`; ambiguous calls are skipped.
- **EXTENDS / IMPLEMENTS** — `class A extends B` / `implements B` resolve to a unique `class:` node (same file, else exactly one `#B`); `interface` is not a kind; `React.Component` and qualified names are skipped.
- **Express / Nest** — a literal `app.use('/prefix', router)` / `router.use` prefix is glued to `router.get` when the router is a default export or a relative import; `setGlobalPrefix('api')` or a same-file `const p = 'api'` works. Anonymous last handler, `use(fn)` without a path, a named re-export Router, a cross-file import, `config.api` and `process.env` are skipped.
- **http-client** — string literal URLs only; template strings and OpenAPI-generated clients are skipped.
- **Env** — names only, never values; `.env` is not indexed. Module-level `process.env` → `mod:`/`file:`; class method → `fn:file#Class.method`.
- **React** — `RENDERS` from JSX `<UserCard />`, `component={PascalCase}` and `React.lazy(() => import('./X'))` when the binding is used as a tag or `component={Card}`. HOCs without JSX, lowercase tags, `component="…"`, html tags and missing lazy modules are skipped.
- **Static analysis** — dynamic SQL and ORM magic may be missing; `sqlx::query!` macro bodies are not expanded (SQL literals in `.rs`/`.ts` are), `ident`/`${}` route paths and anonymous Express handlers are skipped, and `blast_radius` never reports "safe".

## Documentation

- [docs/QUICKSTART.md](docs/QUICKSTART.md) — four commands with real output, bundled demo.
- [docs/INSTALL.md](docs/INSTALL.md) — installers, Docker, Homebrew, Scoop, upgrade, troubleshooting.
- [docs/IMPACT.md](docs/IMPACT.md) — `impact` contract: severity, report fields, `--fail-on`, workspace, CI.
- [docs/CLI.md](docs/CLI.md) — every command and flag.
- [docs/CONFIG.md](docs/CONFIG.md) — `ctxspan.yaml`, MCP hosts, OpenCode plugin.
- [docs/CI.md](docs/CI.md) — GitHub Action inputs, forks, monorepos.
- [docs/EXTRACTORS.md](docs/EXTRACTORS.md) — what each extractor covers and its blind spots.
- [docs/STATUS.md](docs/STATUS.md) — current status and roadmap; closed phases in `docs/V0.1.md` … `docs/V0.8.md`.
- [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md) — vision, architecture, full roadmap.

## License

Licensed under **MIT OR Apache-2.0** at your option.
See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
