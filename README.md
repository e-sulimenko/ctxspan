# ctxspan

> **Repo:** `graph-ai` · **Product:** ctxspan (working name) · **v0.7:** production-ready CLI + MCP stdio on 9 live OSS layers

Code and system knowledge graph for AI agents. Index a repository, query callers/callees and impact (`blast_radius`), follow HTTP/GraphQL routes to data (`route_to_data`), expose the graph via MCP in Cursor.

Scope: [docs/V0.7.md](docs/V0.7.md) (closed: [docs/V0.6.md](docs/V0.6.md) … [docs/V0.1.md](docs/V0.1.md)).

## Install

Download a finished binary. Rust is not part of this.

The files are on the GitHub release: <https://github.com/e-sulimenko/ctxspan/releases>

| System | File |
|--------|------|
| macOS, Apple Silicon | `ctxspan-macos-aarch64` |
| Ubuntu, x86_64 | `ctxspan-linux-x86_64` |
| Windows 10 or 11, 64-bit | `ctxspan-windows-x86_64.exe` |

An Intel Mac or Ubuntu on arm64 is not in that release. Those two files are built with the script in [Build the binary yourself](#build-the-binary-yourself).

On macOS and Ubuntu, rename the download to `ctxspan` and mark it executable:

```bash
mv ctxspan-macos-aarch64 ctxspan   # or ctxspan-linux-x86_64
chmod +x ctxspan
```

A browser download on macOS is often blocked until quarantine is cleared:

```bash
xattr -d com.apple.quarantine ctxspan
```

On Windows, keep the name `ctxspan.exe`.

From the directory that contains the file:

```bash
./ctxspan setup
```

```powershell
.\ctxspan.exe setup
```

`setup` copies that file onto `PATH` (`~/.local/bin` on macOS and Ubuntu, `%USERPROFILE%\bin` on Windows), writes the OpenCode plugin to `~/.config/opencode/plugins/ctxspan.ts`, and adds the `ctxspan` MCP server to the global OpenCode config. That file is `opencode.jsonc` when it already exists, and `opencode.json` otherwise. The directory is `$XDG_CONFIG_HOME/opencode` when that variable is set. The plugin calls `ctxspan span` before the model.

Open a new terminal and restart OpenCode. Check with `ctxspan --version`.

Later, replace this binary with the newest GitHub release for the same machine:

```bash
ctxspan upgrade
```

That looks up the latest release, downloads the file for this OS, and puts it in place of the binary you just ran. Intel Mac and Ubuntu arm64 are upgraded only when that file is in the release. There is no release to download until one is published.

In each repository:

```bash
ctxspan index
```

`index` creates `.ctxspan/` when the repository does not have one yet. Run it again after the code changes.

If `setup` could not edit `PATH`, the manual steps are in [docs/CONFIG.md](docs/CONFIG.md).

## Build the binary yourself

Skip this when the release file above is the one you need.

On macOS, this writes five files into `dist/`:

```bash
./scripts/build-binaries.sh
```

| File | Runs on |
|------|---------|
| `dist/ctxspan-macos-aarch64` | macOS 11 and newer, Apple Silicon |
| `dist/ctxspan-macos-x86_64` | macOS 11 and newer, Intel |
| `dist/ctxspan-ubuntu-x86_64` | Ubuntu 22.04 and newer, x86_64 |
| `dist/ctxspan-ubuntu-aarch64` | Ubuntu 22.04 and newer, arm64 |
| `dist/ctxspan-windows-x86_64.exe` | Windows 10 and 11, 64-bit |

Needs `cargo install --locked cargo-zigbuild`. Zig 0.14–0.16 is taken from `PATH`; otherwise the script downloads 0.15.2 into `dist/zig`. Then run `setup` on the file for your machine, for example `./dist/ctxspan-macos-aarch64 setup`.

One binary for the machine you are compiling on, without the other four:

```bash
cargo install --path crates/ctxspan
ctxspan setup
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

These commands compile ctxspan from this checkout. They are not the install path.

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

After `ctxspan index` in the repo, add the binary from `setup` to Cursor MCP settings (`mcp.json`): `~/.local/bin/ctxspan` on macOS and Ubuntu, `%USERPROFILE%\bin\ctxspan.exe` on Windows. No `--config`. If Cursor uses another cwd, set `"cwd": "${workspaceFolder}"`.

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
| `setup` | Copy this binary onto PATH and install the OpenCode plugin and MCP server |
| `init [PATH]` | Create repo `.ctxspan/` and `~/.ctxspan/ctxspan.yaml` if missing |
| `index [PATH]` | Scan repo and build graph (`--force` = full rebuild). Creates `.ctxspan/` when it is missing |
| `watch [PATH]` | Incremental index when files change. Skips `.ctxspan/`, `.git`, `target`, `node_modules` |
| `visualize [PATH]` | Open the indexed graph in a browser on `127.0.0.1` (`--no-open` skips the browser) |
| `find NAME` | Find symbol by name |
| `shared NAME` | Same `topic`, `route`, or `env` id across `--config` graphs. Does not merge them |
| `boundaries NAME` | IMPORTS that cross a `pkg`, `crate`, or `mod` |
| `callers NAME` | Who calls this function |
| `callees NAME` | What this function calls |
| `references NAME` | Incident edges (except DEFINES) |
| `neighbors NAME` | BFS around symbol (`--depth`, `--edge-kind`) |
| `blast-radius NODE` | Incoming impact subgraph (advisory) |
| `env-usage NAME` | Code that READS an env var (names only) |
| `route-to-data ROUTE` | HTTP/GraphQL origin → handler → READS/WRITES (Axum, Express, NestJS, `gql:*`) |
| `span --text TEXT` | Anchors in the text → one graph package; empty stdout if none resolve |
| `stats` | Node/edge counts plus `indexed_at` / `index_age_seconds` |
| `serve` | MCP server (stdio) |
| `check FILE.json` | Compare graph to golden JSON |

OpenCode, after `ctxspan setup`, loads `~/.config/opencode/plugins/ctxspan.ts` and runs `ctxspan span` on the user message before the model. Empty span stdout adds nothing. A failed span adds one system line. See [docs/CONFIG.md](docs/CONFIG.md).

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
