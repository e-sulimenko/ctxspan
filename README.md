# ctxspan

> **Repo:** `graph-ai` · **Product:** ctxspan (working name) · **v0.2:** system graph (Rust + TS/JS + PostgreSQL + MongoDB + env + Axum) + `blast_radius`

Code and system knowledge graph for AI agents. Index a repository, query callers/callees and impact (`blast_radius`), expose the graph via MCP in Cursor.

Scope and release criteria: [docs/V0.2.md](docs/V0.2.md) (v0.1 baseline: [docs/V0.1.md](docs/V0.1.md)).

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
ctxspan env-usage JWT_SECRET
```

`.ctxspan/` holds config and `graph.db`. Add `.ctxspan/` to your project's `.gitignore` (or let `ctxspan init` remind you).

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

`blast_radius` is **advisory only** — it never reports that a change is safe. Summary is `possibly_affected: N nodes`.

## MCP in Cursor

After `ctxspan init` and `ctxspan index`, add to Cursor MCP settings (`mcp.json`). Use **absolute** paths for the binary and config (Cursor may ignore `cwd`):

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/absolute/path/to/ctxspan",
      "args": [
        "serve",
        "--config",
        "/absolute/path/to/repo/.ctxspan/ctxspan.yaml"
      ]
    }
  }
}
```

- Run `ctxspan index` before `serve`. After re-indexing or adding tools, reload MCP. If the tool list is stale, fully quit Cursor (**Cmd+Q**) and reopen.
- Tools (9): `find`, `callers`, `callees`, `references`, `neighbors`, `blast_radius`, `env_usage`, `route_to_data`, `stats` (JSON, same as CLI).
- Edges include `confidence` and `provenance.extractor`. `blast_radius` also returns `advisory` and `partial` when truncated.
- More detail: [docs/CONFIG.md](docs/CONFIG.md) (MCP section).

## CLI commands

| Command | Purpose |
|---------|---------|
| `init [PATH]` | Create `.ctxspan/ctxspan.yaml` |
| `index [PATH]` | Scan repo and build graph (`--force` = full rebuild) |
| `find NAME` | Find symbol by name |
| `callers NAME` | Who calls this function |
| `callees NAME` | What this function calls |
| `references NAME` | Incident edges (except DEFINES) |
| `neighbors NAME` | BFS around symbol (`--depth`, `--edge-kind`) |
| `blast-radius NODE` | Incoming impact subgraph (advisory) |
| `env-usage NAME` | Code that READS an env var (names only) |
| `route-to-data ROUTE` | HTTP route → handler → READS/WRITES (Axum) |
| `stats` | Node/edge counts |
| `serve` | MCP server (stdio) |
| `check FILE.json` | Compare graph to golden JSON |

Global flag: `--config path/to/ctxspan.yaml` (default: `.ctxspan/ctxspan.yaml`).

## Extractors (v0.2)

| Extractor | What it adds |
|-----------|----------------|
| rust-core | Rust `mod` / `fn` / `struct`, IMPORTS, CALLS |
| axum-routes | `route:METHOD path` → HANDLES → fn |
| typescript-core | TS/JS `mod` / `fn` / `class`, relative IMPORTS, CALLS |
| sql-migrations | `migration` / `table` / `column` from `CREATE TABLE` / `ALTER TABLE ADD COLUMN` |
| pg-queries | fn → READS/WRITES from SQL string literals (`query("…")` / `.query("…")` in TS/JS and `.rs`) |
| mongodb-queries | `collection:*`, READS/WRITES |
| env-vars | `env:NAME` from `process.env` / `env::var`; `.env.example` → DOCUMENTS (names only) |

## v0.2 limitations

- **CALLS** — free functions and import paths; method calls and macros are skipped (Rust and TS).
- **Express / NestJS / GraphQL / React** — v0.3 (`route_to_data` is Axum-only in v0.2).
- **sqlx macros** (`sqlx::query!`) — v0.4+; SQL **literals** in `.rs` are indexed.
- **Env** — names only, never values; `.env` is not indexed.
- **blast_radius** — static analysis; dynamic SQL and ORM magic may be missing.
- Known Rust CALLS issue: `drop()` may resolve to `Drop::drop` — [N-10](docs/OPEN_QUESTIONS.md#n-10-calls--drop-ложно-матчится-на-dropdrop--v011).

## License

Licensed under **MIT OR Apache-2.0** at your option.

See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

## Documentation

| Document | Description |
|----------|-------------|
| [AGENTS.md](AGENTS.md) | Entry point for AI agents |
| [docs/STATUS.md](docs/STATUS.md) | Current status and roadmap |
| [docs/CONFIG.md](docs/CONFIG.md) | `ctxspan.yaml` and MCP setup |
| [docs/V0.2.md](docs/V0.2.md) | v0.2 scope and done criteria |
| [docs/V0.1.md](docs/V0.1.md) | Closed v0.1 baseline |
| [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md) | Vision, architecture, full roadmap |
