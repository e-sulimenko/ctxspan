# ctxspan

> **Repo:** `graph-ai` · **Product:** ctxspan (working name) · **v0.1:** Rust code graph + CLI + MCP

Code knowledge graph for AI agents. Index a Rust repository, query callers/callees, expose the graph via MCP in Cursor.

Scope and release criteria: [docs/V0.1.md](docs/V0.1.md).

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

In your Rust project:

```bash
cd your-rust-repo
ctxspan init
ctxspan index
ctxspan stats
ctxspan find run
ctxspan callers run
```

`.ctxspan/` holds config and `graph.db`. Add `.ctxspan/` to your project's `.gitignore` (or let `ctxspan init` remind you).

### Try the fixture in this repo

```bash
cargo run -p ctxspan -- init fixtures/rust-mini --force
cargo run -p ctxspan -- --config fixtures/rust-mini/.ctxspan/ctxspan.yaml index
cargo run -p ctxspan -- --config fixtures/rust-mini/.ctxspan/ctxspan.yaml stats
cargo run -p ctxspan -- --config fixtures/rust-mini/.ctxspan/ctxspan.yaml check fixtures/golden/v0.1-rust.json
```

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

- Run `ctxspan index` before `serve`; **Reload** MCP in Cursor after re-indexing.
- Tools: `find`, `callers`, `callees`, `references`, `neighbors`, `stats` (JSON, same as CLI).
- More detail: [docs/CONFIG.md](docs/CONFIG.md) (MCP section).

## CLI commands

| Command | Purpose |
|---------|---------|
| `init [PATH]` | Create `.ctxspan/ctxspan.yaml` |
| `index [PATH]` | Scan repo and build graph |
| `find NAME` | Find symbol by name |
| `callers NAME` | Who calls this function |
| `callees NAME` | What this function calls |
| `references NAME` | Incident edges (except DEFINES) |
| `neighbors NAME` | BFS around symbol (`--depth`, `--edge-kind`) |
| `stats` | Node/edge counts |
| `serve` | MCP server (stdio) |
| `check FILE.json` | Compare graph to golden JSON |

Global flag: `--config path/to/ctxspan.yaml` (default: `.ctxspan/ctxspan.yaml`).

## v0.1 limitations

- **Rust only** — no TypeScript, SQL, or system graph yet.
- **CALLS** — free functions and import paths; method calls and macros are skipped.
- Known issue: `drop()` may resolve to `Drop::drop` — see [N-10](docs/OPEN_QUESTIONS.md#n-10-calls--drop-ложно-матчится-на-dropdrop--v011).

## License

Licensed under **MIT OR Apache-2.0** at your option.

See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

## Documentation

| Document | Description |
|----------|-------------|
| [AGENTS.md](AGENTS.md) | Entry point for AI agents |
| [docs/STATUS.md](docs/STATUS.md) | Current status and roadmap |
| [docs/CONFIG.md](docs/CONFIG.md) | `ctxspan.yaml` and MCP setup |
| [docs/V0.1.md](docs/V0.1.md) | v0.1 scope and done criteria |
| [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md) | Vision, architecture, full roadmap |
