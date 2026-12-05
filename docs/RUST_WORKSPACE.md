# Rust workspace — repository structure

> **Decision:** a Cargo **workspace** with separate crates.  
> **ADR:** [KNOWLEDGE_BASE.md § ADR-016](KNOWLEDGE_BASE.md#adr-016-cargo-workspace).  
> **Status:** accepted; migration from the single-crate — before task 3 (config).

---

## Why a workspace and not a single crate

| Factor | One crate | Workspace |
|--------|------------|-----------|
| Roadmap v0.1 → v0.3 | 10+ extractors, MCP, CLI, storage | ✅ isolation per crate |
| [EXTRACTORS.md](EXTRACTORS.md), ADR | "language/framework = a separate crate" | ✅ directly |
| Build time | the whole monolith every time | ✅ incremental per crates |
| Tests | golden + unit all mixed together | ✅ `cargo test -p ctxspan-extract-rust` |
| v0.4+ plugins | feature flags hell | ✅ optional members / deps |
| v0.1 now | easier to start | ⚠️ 3–4 crates are enough, not 15 empty ones |

**Conclusion:** a single crate at the root is fine for 1–2 days; for the ctxspan roadmap a workspace **is needed**.  
Do not create all future crates at once — only the **v0.1 skeleton** + the names fixed for v0.2–v0.3.

---

## Principles

1. **Thin binary** — `crates/ctxspan/` is only CLI + orchestration (index, query, serve).
2. **Core without extractors** — `ctxspan-core`: IR, SQLite, the `Extractor` trait, graph traversal.
3. **One extractor = one crate** — `ctxspan-extract-rust`, later `-ts`, `-express`, …
4. **Dependencies point inward:** extractors → core; cli → core + config + extractors + mcp.
5. **No cycles:** `core` knows nothing about clap, rmcp, tree-sitter.
6. **Workspace root** — only `[workspace]`, no `[package]`.

---

## Repository tree (target)

```
graph-ai/
  Cargo.toml                 # [workspace]
  crates/
    ctxspan/                 # binary `ctxspan` — CLI entry
    ctxspan-core/            # IR, graph DB, indexer, Extractor trait
    ctxspan-config/          # ctxspan.yaml
    ctxspan-extract-rust/    # v0.1 rust-core + v0.2 axum-routes
    ctxspan-mcp/             # v0.1 (rmcp), connects to core
    ctxspan-extract-sql/     # v0.2 sql-migrations + pg-queries ✅
    ctxspan-extract-ts/      # v0.2 typescript-core ✅
    ctxspan-extract-mongo/   # v0.2 mongodb-queries ✅
    ctxspan-extract-env/     # v0.2 env-vars ✅
    ctxspan-extract-express/ # v0.3 express-routes ✅
    ctxspan-extract-nestjs/  # v0.3 nestjs-routes ✅
    ctxspan-extract-graphql/ # v0.3 graphql ✅
    ctxspan-extract-react/   # v0.3 react-components ✅
    ctxspan-extract-sequelize # v0.4 sequelize ✅
    ctxspan-extract-kafka    # v0.4 kafkajs ✅
    ctxspan-extract-prisma   # v0.5 prisma ✅
    ctxspan-extract-typeorm  # v0.5 typeorm ✅
    ctxspan-extract-nextjs   # v0.5 nextjs ✅
    ctxspan-extract-rabbitmq # v0.5 rabbitmq ✅
    ctxspan-extract-clickhouse # v0.5 clickhouse ✅; v0.8 .rs
    ctxspan-extract-fastify    # v0.5 fastify ✅
    ctxspan-extract-redux      # v0.8 redux / toolkit ✅
    # http-client lives in ctxspan-extract-ts (not a separate crate)
  fixtures/
  docs/
```

The v0.3 crates **must not be added to the workspace** until implementation has started — otherwise noise and empty `Cargo.toml`. `ctxspan-extract-express` ✅ (#1), `ctxspan-extract-nestjs` ✅ (#3), `ctxspan-extract-graphql` ✅ (#4), `ctxspan-extract-react` ✅ (#5).

---

## Crates v0.1 (minimal workspace)

| Crate | Type | Responsibility |
|-------|-----|-----------------|
| **ctxspan-core** | lib | `Node`, `Edge`, `NodeId`, kinds; `GraphStore` (SQLite); `Indexer`; the `Extractor` trait; query API (callers, …) |
| **ctxspan-config** | lib | Parse/load `ctxspan.yaml`, defaults ([CONFIG.md](CONFIG.md)) |
| **ctxspan-extract-rust** | lib | tree-sitter Rust, nodes + IMPORTS + CALLS; axum-routes: route → HANDLES |
| **ctxspan-extract-sql** | lib | sql-migrations + pg-queries: migration/table/column, fn→READS/WRITES |
| **ctxspan-extract-ts** | lib | typescript-core: TS/JS mod/fn/class, IMPORTS/CALLS; v0.3: http-client (fetch/axios → CALLS route/gql) |
| **ctxspan-extract-mongo** | lib | mongodb-queries: collection nodes, fn→READS/WRITES |
| **ctxspan-extract-env** | lib | env-vars: env nodes, fn→READS, file→DOCUMENTS |
| **ctxspan-extract-express** | lib | express-routes: `app.get/post` → `route` + HANDLES |
| **ctxspan-extract-nestjs** | lib | nestjs-routes: `@Controller` + `@Get/@Post` → `route` + HANDLES |
| **ctxspan-extract-graphql** | lib | graphql: Nest `@Query/@Mutation` → RESOLVES; `.graphql` types |
| **ctxspan-extract-react** | lib | react-components: PascalCase+JSX → component; useXxx → hook; RENDERS, USES_HOOK |
| **ctxspan-extract-sequelize** | lib | sequelize: `@Table` / `tableName` → `table:` + READS/WRITES |
| **ctxspan-extract-kafka** | lib | kafkajs: topic literal → PUBLISHES / CONSUMES |
| **ctxspan-extract-prisma** | lib | prisma: schema.prisma → table/column; client findMany/create → READS/WRITES |
| **ctxspan-extract-typeorm** | lib | typeorm: @Entity → table/column; getRepository / InjectRepository → READS/WRITES |
| **ctxspan-extract-nextjs** | lib | nextjs: App/Pages file path → route + HANDLES |
| **ctxspan-extract-rabbitmq** | lib | rabbitmq: amqplib exchange/queue/binding + PUBLISHES/CONSUMES/BINDS |
| **ctxspan-extract-clickhouse** | lib | clickhouse: MergeTree → ch_table/ch_column; MV; TS client + `.rs` clickhouse-rs query |
| **ctxspan-extract-fastify** | lib | fastify: get/post/route + register prefix → route HANDLES |
| **ctxspan-extract-redux** | lib | redux: `createSlice` / `combineReducers` / `useSelector` → `slice:` + READS |
| **ctxspan-mcp** | lib | rmcp server, tools → core query API |
| **ctxspan** | bin | clap, subcommands, calls core / mcp |

Crates **v0.3** (not members yet): none. The `http-client` extractor is a module in `ctxspan-extract-ts`.

### Dependency graph (v0.1)

```mermaid
flowchart BT
  CLI[ctxspan bin]
  MCP[ctxspan-mcp]
  RUST[ctxspan-extract-rust]
  CFG[ctxspan-config]
  CORE[ctxspan-core]

  CLI --> MCP
  CLI --> RUST
  CLI --> SQL[ctxspan-extract-sql]
  CLI --> TS[ctxspan-extract-ts]
  CLI --> MONGO[ctxspan-extract-mongo]
  CLI --> ENV[ctxspan-extract-env]
  CLI --> EXPRESS[ctxspan-extract-express]
  CLI --> NEST[ctxspan-extract-nestjs]
  CLI --> GQL[ctxspan-extract-graphql]
  CLI --> REACT[ctxspan-extract-react]
  CLI --> SEQ[ctxspan-extract-sequelize]
  CLI --> KAFKA[ctxspan-extract-kafka]
  CLI --> PRISMA[ctxspan-extract-prisma]
  CLI --> TYPEORM[ctxspan-extract-typeorm]
  CLI --> NEXT[ctxspan-extract-nextjs]
  CLI --> RMQ[ctxspan-extract-rabbitmq]
  CLI --> CH[ctxspan-extract-clickhouse]
  CLI --> FASTIFY[ctxspan-extract-fastify]
  CLI --> CFG
  CLI --> CORE
  MCP --> CORE
  RUST --> CORE
  SQL --> CORE
  TS --> CORE
  MONGO --> CORE
  ENV --> CORE
  EXPRESS --> CORE
  NEST --> CORE
  GQL --> CORE
  REACT --> CORE
  SEQ --> CORE
  KAFKA --> CORE
  PRISMA --> CORE
  TYPEORM --> CORE
  NEXT --> CORE
  RMQ --> CORE
  CH --> CORE
  FASTIFY --> CORE
  CFG --> CORE
```

---

## What goes in which crate (in detail)

### ctxspan-core

```rust
// Public contract — stable across versions
pub struct Node { pub id, pub kind, pub name, pub path, ... }
pub struct Edge { pub src, pub dst, pub kind, pub confidence, ... }

pub trait Extractor {
    fn name(&self) -> &str;
    fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult>;
}

pub struct Indexer { ... }   // register extractors, run pipeline, write GraphStore
pub struct GraphStore { ... } // rusqlite + load into petgraph for queries
```

- SQLite schema — only here.
- `petgraph` — only for the query path (`serve`, MCP).
- Unit tests for the IR and store without tree-sitter.

### ctxspan-config

- `Config::load(path) -> Config`
- Home yaml: `~/.ctxspan/ctxspan.yaml` (`version`, `ignore`, `index.incremental`). No `languages`. `graph.db` only in `<repo>/.ctxspan/`.
- No dependency on extractors.

### ctxspan-extract-rust

- The only place with `tree-sitter-rust`.
- `RustExtractor` (`rust-core`): nodes + IMPORTS + CALLS.
- `AxumRoutesExtractor` (`axum-routes`): `.route(path, method(handler))` → `route:*` + HANDLES (after rust-core, seed `fn:*`).
- Returns `ExtractResult { nodes, edges }`, does not write to SQLite directly.

### ctxspan-extract-sql

- Heuristic parsing of `.sql` migration files (`CREATE TABLE`, `ALTER TABLE ADD COLUMN`).
- The `sql-migrations` extractor; pg-queries — task #5 in the same crate.

### ctxspan-mcp

- The only place with `rmcp`.
- Tools: find, callers, … → delegates to `ctxspan-core::query`.

### ctxspan (binary)

```rust
// main.rs — 5 lines
fn main() -> anyhow::Result<()> { ctxspan::run() }

// lib.rs in the same crate or mod cli
// match Command::Index => indexer.run(&config, path)
// mod registry — a single &'static [ExtractorEntry] table; order = run order
```

The user still runs: `cargo install --path crates/ctxspan` or `cargo build` from the workspace root.

---

## When to add a new crate

| Event | Action |
|---------|----------|
| v0.1 start | 4–5 crates (see the table above) |
| A new extractor in the roadmap | A new `ctxspan-extract-*`, a member in the workspace, one entry in `crates/ctxspan/src/registry.rs` (the CLI does not change) |
| Shared logic of two extractors | Move it into `ctxspan-extract-common` (only if it is really duplicated) |
| v0.4+ Kafka and so on | A separate crate, do not pull it into core |

---

## Workspace `Cargo.toml` (root)

```toml
[workspace]
resolver = "2"
members = [
    "crates/ctxspan",
    "crates/ctxspan-core",
    "crates/ctxspan-config",
    "crates/ctxspan-extract-rust",
    "crates/ctxspan-extract-sql",
    "crates/ctxspan-extract-ts",
    "crates/ctxspan-extract-mongo",
    "crates/ctxspan-extract-env",
    "crates/ctxspan-mcp",
]

[workspace.package]
edition = "2021"
license = "MIT OR Apache-2.0"
version = "0.10.0"

[workspace.dependencies]
anyhow = "1"
clap = { version = "4", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_yaml = "0.9"
thiserror = "2"
```

Crates inherit via `workspace = true`.

---

## Build and development

```bash
# from the root — everything
cargo build
cargo test --workspace

# a single crate
cargo test -p ctxspan-core
cargo run -p ctxspan -- --help

# only the affected ones (cargo does this automatically)
cargo build -p ctxspan-extract-rust
```

### CI (later)

```yaml
- run: cargo test --workspace
- run: cargo clippy --workspace -- -D warnings
```

---

## Migration from the current single-crate

**Status:** ✅ done (2026-07-05). The root `src/` was removed, the code lives in `crates/`.

---

## What not to do

- ❌ 15 empty crates "for the future"
- ❌ A monorepo with the user's frontend/backend repos — the workspace is only **ctxspan code**
- ❌ `ctxspan-core` → depends on extractors (a cycle)
- ❌ Dynamic `.so` plugins in v0.1 — compile-time optional crates are enough

---

## Related documents

- [DEV.md](DEV.md) — workflow
- [EXTRACTORS.md](EXTRACTORS.md) — the list of extractors → crates
- [V0.1.md](V0.1.md) — implementation order
- [STATUS.md](STATUS.md) — the current migration step
