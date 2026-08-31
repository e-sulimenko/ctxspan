# ctxspan

> **Repo:** `graph-ai` · **Product:** ctxspan (working name) · **v0.7:** production-ready CLI + MCP stdio on 9 live OSS layers

Code and system knowledge graph for AI agents. Index a repository, query callers/callees and impact (`blast_radius`), follow HTTP/GraphQL routes to data (`route_to_data`), expose the graph via MCP in Cursor.

Scope: [docs/V0.7.md](docs/V0.7.md) (closed: [docs/V0.6.md](docs/V0.6.md) … [docs/V0.1.md](docs/V0.1.md)).

## Requirements

- Rust toolchain (stable, edition 2021)

## Install

From a clone of this repository:

```bash
cargo install --path crates/ctxspan
```

Or build locally:

```bash
cargo build --release -p ctxspan
# binary: target/release/ctxspan
```

## Quick start

```bash
cd your-repo
ctxspan init
ctxspan index
ctxspan stats
ctxspan blast-radius column:public.users.user_id
ctxspan route-to-data "POST /api/users"
ctxspan env-usage JWT_SECRET
```

`.ctxspan/` holds `graph.db` (created by `init`; yaml lives in `~/.ctxspan/ctxspan.yaml`). `init` appends `.ctxspan/` to `.gitignore`.

Full rebuild: `ctxspan index --force`.

### Try the fixtures in this repo

Rust (v0.1 regression):

```bash
cargo run -p ctxspan -- init fixtures/rust-mini --force
cargo run -p ctxspan -- --config fixtures/rust-mini/.ctxspan/ctxspan.yaml index
cargo run -p ctxspan -- --config fixtures/rust-mini/.ctxspan/ctxspan.yaml check fixtures/golden/v0.1-rust.json
```

Vertical slice (TS + SQL + Mongo + env + Axum):

```bash
cargo run -p ctxspan -- init fixtures/data-slice --force
cargo run -p ctxspan -- --config fixtures/data-slice/.ctxspan/ctxspan.yaml index
cargo run -p ctxspan -- --config fixtures/data-slice/.ctxspan/ctxspan.yaml check fixtures/golden/v0.2-blast-radius.json
cargo run -p ctxspan -- --config fixtures/data-slice/.ctxspan/ctxspan.yaml blast-radius column:public.users.user_id
cargo run -p ctxspan -- --config fixtures/data-slice/.ctxspan/ctxspan.yaml env-usage JWT_SECRET
```

Full-stack (Express + NestJS + GraphQL + React + fetch):

```bash
cargo run -p ctxspan -- init fixtures/fullstack-slice --force
cargo run -p ctxspan -- --config fixtures/fullstack-slice/.ctxspan/ctxspan.yaml index
cargo run -p ctxspan -- --config fixtures/fullstack-slice/.ctxspan/ctxspan.yaml check fixtures/golden/v0.3-fullstack.json
cargo run -p ctxspan -- --config fixtures/fullstack-slice/.ctxspan/ctxspan.yaml route-to-data "POST /api/users"
cargo run -p ctxspan -- --config fixtures/fullstack-slice/.ctxspan/ctxspan.yaml route-to-data "gql:Query.users"
```

`blast_radius` is **advisory only** — it never reports that a change is safe. Summary is `possibly_affected: N nodes`.

## MCP in Cursor

After `ctxspan init` and `ctxspan index` in the repo, add to Cursor MCP settings (`mcp.json`). No `--config`. If Cursor uses another cwd, set `"cwd": "${workspaceFolder}"`.

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/absolute/path/to/ctxspan",
      "args": ["serve"],
      "cwd": "${workspaceFolder}"
    }
  }
}
```

- Run `ctxspan index` before `serve`. After re-indexing, MCP reloads petgraph without Restart. A **new binary** still needs process restart (**Cmd+Q**).
- Tools (10): `find`, `callers`, `callees`, `references`, `neighbors`, `blast_radius`, `env_usage`, `route_to_data`, `coverage`, `stats`.
- `blast_radius` is **advisory only** — it never reports that a change is safe.
- More detail: [docs/CONFIG.md](docs/CONFIG.md).

## CLI commands

| Command | Purpose |
|---------|---------|
| `init [PATH]` | Create repo `.ctxspan/` and `~/.ctxspan/ctxspan.yaml` if missing |
| `index [PATH]` | Scan repo and build graph (`--force` = full rebuild) |
| `find NAME` | Find symbol by name |
| `callers NAME` | Who calls this function |
| `callees NAME` | What this function calls |
| `references NAME` | Incident edges (except DEFINES) |
| `neighbors NAME` | BFS around symbol (`--depth`, `--edge-kind`) |
| `blast-radius NODE` | Incoming impact subgraph (advisory) |
| `env-usage NAME` | Code that READS an env var (names only) |
| `route-to-data ROUTE` | HTTP/GraphQL origin → handler → READS/WRITES (Axum, Express, NestJS, `gql:*`) |
| `stats` | Node/edge counts plus `indexed_at` / `index_age_seconds` |
| `serve` | MCP server (stdio) |
| `check FILE.json` | Compare graph to golden JSON |

Global flag: `--config path/to/ctxspan.yaml` (CLI / fixtures / tests). Default: walk-up to repo `.ctxspan/` + home yaml. Not used in mcp.json.

## Claimed stack (v0.7)

Nine layers on live public OSS (not a complete graph of every table/route): Rust/Axum, NestJS, Express, Postgres (TypeORM READS/WRITES), React, GraphQL RESOLVES, Apollo `useQuery`/`useMutation`, Mongo/mongoose, ClickHouse. Skip: ident / `${}` paths, anonymous Express handlers, `blast_radius` never says “safe”.

## Extractors

| Extractor | What it adds |
|-----------|----------------|
| rust-core | Rust `mod` / `fn` / `struct`, IMPORTS, CALLS |
| axum-routes | `route:METHOD path` → HANDLES → fn |
| typescript-core | TS/JS `mod` / `fn` / `class` / `pkg`, relative + `tsconfig` `paths` + bare IMPORTS, CALLS, EXTENDS/IMPLEMENTS |
| sql-migrations | `migration` / `table` / `column` from `CREATE TABLE` / `ALTER TABLE ADD COLUMN` |
| pg-queries | fn → READS/WRITES from SQL string literals (`query("…")` / `.query("…")` in TS/JS and `.rs`) |
| mongodb-queries | `collection:*`, READS/WRITES |
| env-vars | `env:NAME` from `process.env` / `env::var`; `.env.example` → DOCUMENTS (names only) |
| express-routes | Express `app.get/post` / `router.get` → `route` + HANDLES; `app.use`/`router.use` mount prefix |
| nestjs-routes | `@Controller` + `@Get/@Post/…` → `route` + HANDLES |
| graphql | Nest `@Query/@Mutation/@Subscription`; Apollo `resolvers` map; `.graphql` schema → `gql` / `gql_type` + RESOLVES |
| react-components | `component`, `hook`; RENDERS (`<Cmp />`, `component={Cmp}`, `React.lazy`), USES_HOOK |
| http-client | `fetch` / `axios` literal URL → CALLS seed `route` / `gql` |

## Limitations

- **CALLS** — Rust: free fn, import/path, unique method/`Type::method` → `Type.method`; macros skipped. TS: free/import (relative + `tsconfig` `paths` + bare `pkg:name`) + unique `obj.foo()` / `obj?.foo()` / `User.save()` → `Class.method`; ambiguous skipped.
- **EXTENDS / IMPLEMENTS** — TS `class A extends B` / `implements B` → unique seed `class:` (same file, else exactly one `#B`); `interface` is not a kind; `React.Component` / qualified names skipped.
- **Express** — `app.use('/prefix', router)` / `router.use` склеивает литеральный prefix с `router.get` (default export + relative import). Anonymous last handler, `use(fn)` без path, named re-export Router — skipped.
- **Nest** — `setGlobalPrefix('api')` or same-file `const p = 'api'; setGlobalPrefix(p)`. Import from another file, `config.api`, `process.env` — skipped.
- **http-client** — string literal URL only; template strings and OpenAPI-generated clients are skipped.
- **sqlx macros** (`sqlx::query!`) — v0.4+; SQL **literals** in `.rs` / `.ts` are indexed.
- **Env** — names only, never values; `.env` is not indexed. Module-level `process.env` → `mod:`/`file:`; class method → `fn:file#Class.method`.
- **React** — RENDERS from JSX `<UserCard />`, `component={PascalCase}`, and `React.lazy(() => import('./X'))` / `lazy` from `'react'` when the binding is used as a tag or `component={Card}`. HOC without JSX/`component={}`, lowercase/`component="…"`, html tags, missing lazy module — skipped.
- **blast_radius** — static analysis; dynamic SQL and ORM magic may be missing.

## License

Licensed under **MIT OR Apache-2.0** at your option.

See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

## Documentation

| Document | Description |
|----------|-------------|
| [AGENTS.md](AGENTS.md) | Entry point for AI agents |
| [docs/STATUS.md](docs/STATUS.md) | Current status and roadmap |
| [docs/CONFIG.md](docs/CONFIG.md) | `ctxspan.yaml` and MCP setup |
| [docs/V0.7.md](docs/V0.7.md) | Production contract (9 live layers) |
| [docs/V0.6.md](docs/V0.6.md) | Closed v0.6 |
| [docs/V0.2.md](docs/V0.2.md) | Closed v0.2 system graph |
| [docs/V0.1.md](docs/V0.1.md) | Closed v0.1 baseline |
| [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md) | Vision, architecture, full roadmap |
