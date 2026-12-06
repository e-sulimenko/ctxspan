# Development — ctxspan

> How to work on the repository so that **any** AI (Cursor, OpenCode, Claude, GLM…) understands the context without chat history.

See also: [AGENTS.md](../AGENTS.md), [STATUS.md](STATUS.md).

---

## Source of truth

| What | Where |
|-----|-----|
| Current status | [STATUS.md](STATUS.md) |
| Version scope | [V0.8.md](V0.8.md) (large-stack live; also: [V0.7.md](V0.7.md) … [V0.1.md](V0.1.md)) |
| Product and roadmap | [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md) |
| Architecture | [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) |
| Code change history | git log / PR |

**Do not use** as status: chat history, model memory, only `.cursor/rules` without markdown in git.

---

## Session workflow

```
1. Read AGENTS.md → STATUS.md → V0.8.md
2. Take a task from STATUS "Next" / V0.8.md.
3. Implement the minimal diff
4. cargo test / ctxspan check (once available)
5. If the graph changed: **`cargo run -p ctxspan -- index .`** + reload MCP in Cursor; check `find`/`stats`
6. Update STATUS.md (including **Dogfooding ctxspan**)
7. Commit — only at the user's request
```

### Dogfooding ctxspan (MCP)

During development, the graph-ai agent **must** record whether it used the product on itself (the **ctxspan** MCP server). This is not a merge blocker, but it is mandatory feedback for improving the tools and the graph.

**Plan:** if a task changes the graph (extractor / ids / index / edges), the plan **always** has a separate todo: `index .` → reload MCP → `find`/`stats` for the new node/edge. Do not close a task with "the MCP graph is stale" if index can be run in this session.

**When to try MCP:** navigating the repository's Rust code (who calls `indexer::run`, the `Extractor` → `GraphStore` chain), impact before refactoring, checking `stats` after `index`.

**When you may skip it:** MCP is not connected / `needsAuth`; the task is outside the graph (docs only, no code). "The graph is stale" is not an excuse: index first.

In **[STATUS.md](STATUS.md)**, after every session — a **"Dogfooding ctxspan"** subsection (template in the file). In chat with the user — the same brief report if they ask about the plan or the progress.

| Field | Content |
|------|------------|
| **Used** | yes / no |
| **Stage** | plan · code · both · — |
| **Tools** | list of MCP calls or "—" |
| **Rating** | satisfactory / partial / not applicable |
| **Improve** | 1–3 items: what was missing **in this task** (graph stale, the tool did not find the symbol, had to grep) |
| **Recommendations** | 1–3 wishes for the MCP/graph **as a product user** (a new tool, a field in the response, index freshness). Do not duplicate a bug of the current task. |

### Starter prompt (copy into any IDE)

```
Read AGENTS.md and docs/STATUS.md. 
Do the next unfinished task from docs/V0.8.md / STATUS "Next".
Do not start embeddings / HTTP MCP / tsc / OQ-22 without an explicit request.
When done, update docs/STATUS.md (including the Dogfooding ctxspan block: Improve + Recommendations).
```

---

## Branches and commits

| Rule | Details |
|---------|--------|
| Main branch | `main` |
| Features | `feat/short-description` or work in main until the first release |
| Commits | Only on an explicit user request |
| Messages | Imperative, in English or Russian — as accepted in the repo; 1–2 sentences, focus on "why" |
| Pre-commit | Do not bypass hooks without a request |

---

## Definition of Done

### v0.8 (current)

Checklist [V0.8.md](V0.8.md). A task was done if:

1. It matches an item of V0.8; do not close a layer with a v0.7 clone or a fixture.
2. `cargo build` and `cargo test` pass; golden v0.1–v0.7 without regressions.
3. New extractors: unit in the crate **+** E2E in `crates/ctxspan/tests/`.
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated: "Last session" and **Dogfooding ctxspan**.

### v0.7 (closed 2026-08-31)

Checklist [V0.7.md](V0.7.md) closed. New work — only on an explicit request. A task was done if:

1. It matches one item of [V0.7.md](V0.7.md); do not close a layer with a fixture.
2. `cargo build` and `cargo test` pass; golden v0.1–v0.6 without regressions.
3. **New tests — E2E black box only** (`crates/ctxspan/tests/`, CLI or JSON-RPC `serve`).
4. Node ids per [NODE_IDS.md](NODE_IDS.md). MCP/stats JSON — additive.
5. [STATUS.md](STATUS.md) updated: the task is checked off, "Last session" and **"Dogfooding ctxspan"** are filled in.

### v0.6 (closed)

Checklist [V0.6.md](V0.6.md) #1–#8 closed on 2026-08-30.

### v0.5 (closed)

The v0.5 release — checklist [V0.5.md](V0.5.md) #1–#9 closed (2026-08-30): Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify in code; OpenAPI spike without a crate; embeddings / HTTP MCP without code.

A task was considered done if:

1. It matches the scope of [V0.5.md](V0.5.md) (one checklist item; do not pull in Prisma+Next+RabbitMQ while at it).
2. `cargo build` and `cargo test` pass; `ctxspan check` v0.1, v0.2, v0.3-fullstack, v0.4-orm-kafka — without regressions.
3. For extractors / graph — **unit + E2E**; golden updated or added.
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated: the task is checked off, "Last session" and **"Dogfooding ctxspan"** are filled in.

### v0.4.1 (closed)

The v0.4.1 release — checklist [V0.4.1.md](V0.4.1.md) #1–#4 closed (2026-08-30): unique `KafkaTopics.x`, `@InjectModel`.

### v0.4 (closed)

A task was considered done if:

1. It matches the scope of [V0.4.md](V0.4.md) (it does not pull Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, embeddings without an explicit request).
2. `cargo build` and `cargo test` pass; `ctxspan check` v0.1, v0.2 and v0.3-fullstack goldens — without regressions.
3. For extractors / graph — **unit + E2E**; golden updated or added.
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated: the task is checked off, "Last session" and **"Dogfooding ctxspan"** are filled in.

The v0.4 release — checklist [V0.4.md](V0.4.md) #1–#9 closed (2026-08-30).

### v0.3.2 (closed)

A task was considered done if:

1. It matches the scope of [V0.3.2.md](V0.3.2.md) (it did not pull Kafka/Prisma/Next.js as a product line).
2. `cargo build` and `cargo test` pass; `ctxspan check` v0.1, v0.2 and v0.3-fullstack goldens — without regressions.
3. For extractors / graph — **unit + E2E**; golden updated or added.
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated: the task is checked off, "Last session" and **"Dogfooding ctxspan"** are filled in.

The v0.3.2 release — checklist [V0.3.2.md](V0.3.2.md) #1–#10 closed (2026-08-28).

### v0.3.1 (closed)

A task was considered done if:

1. It matches the scope of [V0.3.1.md](V0.3.1.md) (it does not pull v0.4+: Kafka, Prisma, Next.js, embeddings).
2. `cargo build` and `cargo test` pass; `ctxspan check` v0.1, v0.2 and v0.3-fullstack goldens — without regressions.
3. For extractors / graph — **unit + E2E** ([DEV.md § Testing](DEV.md#testing)); golden updated or added ([GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)).
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated: the task is checked off, "Last session" and **"Dogfooding ctxspan"** are filled in.

The v0.3.1 release — checklist [V0.3.1.md](V0.3.1.md) ✅ (2026-08-28).

### v0.3 (closed as a phase)

A task was considered done if:

1. It matches the scope of [V0.3.md](V0.3.md) (it does not pull v0.4+: Kafka, Prisma, Next.js, embeddings).
2. `cargo build` and `cargo test` pass; `ctxspan check` v0.1 and v0.2 goldens — without regressions.
3. For extractors / graph — **unit + E2E** ([DEV.md § Testing](DEV.md#testing)); golden updated or added ([GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)).
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated: the task is checked off, "Last session" and **"Dogfooding ctxspan"** are filled in.

The v0.3 release — checklist [V0.3.md § "v0.3 is ready"](V0.3.md#v03-is-done-criteria) ✅.

### v0.2 (closed as a phase)

1. It matches the scope of [V0.2.md](V0.2.md).
2. Regression: `ctxspan check fixtures/golden/v0.1-rust.json` and `v0.2-blast-radius.json`.
3. The US-1.2 tail (the second index < 5% wall-clock on tiny fixtures) does **not** block v0.3; closed by the v0.3.1 #16 measurement (5% is unreachable, the indexer was not touched).

### v0.1 (closed)

1. It matches the scope of [V0.1.md](V0.1.md).
2. `cargo build` and `cargo test` pass.
3. Reference / golden per [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).
4. Node ids per [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) updated.

The v0.1 release — checklist [V0.1.md § "v0.1 is ready"](V0.1.md#v01-is-done-criteria) ✅.

---

## When to update which document

| Event | Document |
|---------|----------|
| Finished a task / session | **STATUS.md** |
| Version scope changed | **V0.5.md** (or V0.4.1.md / V0.4.md / V0.x.md) |
| Architectural decision | **KNOWLEDGE_BASE.md** (ADR) or `docs/adr/NNN-title.md` |
| New extractor | **EXTRACTORS.md** + code |
| New node kind | **NODE_IDS.md** |
| Roadmap / target stack change | **PROJECT_OVERVIEW.md**, README |
| Closed product question | **OPEN_QUESTIONS.md** (rare) |

---

## Code structure

> **Decision:** Cargo workspace. Details: [RUST_WORKSPACE.md](RUST_WORKSPACE.md).

```
graph-ai/
  Cargo.toml                 # [workspace]
  crates/
    ctxspan/                   # binary — CLI
    ctxspan-core/              # IR, SQLite, Extractor trait, queries
    ctxspan-config/            # ctxspan.yaml
    ctxspan-extract-rust/      # v0.1 rust-core + v0.2 axum-routes
    ctxspan-mcp/               # v0.1 — rmcp
    ctxspan-extract-ts/          # v0.2 typescript-core; v0.3 http-client
    ctxspan-extract-sql/         # v0.2
    ctxspan-extract-mongo/       # v0.2
    ctxspan-extract-env/         # v0.2
    ctxspan-extract-express/     # v0.3 express-routes
    ctxspan-extract-nestjs/      # v0.3 nestjs-routes
    ctxspan-extract-graphql/     # v0.3 graphql
    ctxspan-extract-react/       # v0.3 react-components
  fixtures/
```

```bash
cargo build                  # the whole workspace
cargo test --workspace
cargo fmt --all              # 2 spaces (rustfmt.toml)
cargo run -p ctxspan -- --help
```

A new extractor = a new crate `ctxspan-extract-*`, a member of the workspace, a dep in the `ctxspan` CLI.

---

## Testing

Changes in **extractors**, **index/check**, **CLI** — not only unit: **E2E** is needed and, when necessary, **golden**. Details: [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).

| Level | Where | When to add |
|---------|-----|-----------------|
| **Unit** | `cargo test -p ctxspan-core`, `-p ctxspan-extract-*`, … | Parser logic, store, golden.check, ids |
| **E2E (CLI)** | `crates/ctxspan/tests/*.rs` | New subcommand, index pipeline, fixture regression |
| **OpenCode plugin** | `node --experimental-strip-types --test plugins/opencode/ctxspan.test.ts` | `.opencode/plugins/ctxspan.ts` |
| **Golden JSON** | `fixtures/golden/*.json` | New nodes/edges in the graph — update or add a new file |
| **Regression** | `regression.rs`, `golden*.rs` | Combined smoke v0.1 + v0.2 + v0.3 subset |
| **CI** | [.github/workflows/ci.yml](../.github/workflows/ci.yml) | `cargo test --workspace` (E2E already includes `ctxspan check` against golden) and the OpenCode plugin tests |

Incremental `index`: `dependent_paths` walks **transitively** over CALLS/IMPORTS (re-export, 2+ hops). Semantics (a signature without a rename) is not invalidation; [v0.3.1 #18](V0.3.1.md) closed without a compiler ([ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-postponed-v031-18)).

### E2E: isolated `.ctxspan`

Tests **do not** write to `graph-ai/.ctxspan/graph.db`. Use the helper [`crates/ctxspan/tests/common/mod.rs`](../crates/ctxspan/tests/common/mod.rs):

```rust
#[path = "common/mod.rs"]
mod common;

let work = common::isolated_work_dir("my-test");
// current_dir(&work) → init → index fixtures/... → check golden
common::cleanup_work_dir(&work);
```

A fixture is indexed by **absolute path**; `graph.db` lives only in the temp work dir.

### Checklist for a feature (extractor / index)

1. Unit tests in the extractor or core crate.
2. E2E: `golden*.rs` or extend `regression.rs` — `init` → `index` → `check`.
3. A new scenario → a new/updated JSON in `fixtures/golden/`.
4. `cargo test -p ctxspan` (parallel is fine) and `cargo test --workspace`.
5. Workspace: `cargo run -p ctxspan -- index .` + reload MCP; `find`/`stats` on the new thing.

**Extractor changes invalidate the graph automatically.** `crates/ctxspan-core/build.rs` hashes every `crates/ctxspan*/src/**/*.rs` file into `CTXSPAN_EXTRACTOR_FP`; the indexer stores it in `graph.db` (`meta.extractor_fingerprint`) and rebuilds from scratch when a binary with a different fingerprint runs, so an upgraded binary never silently reuses nodes/edges of unchanged files. No `--force` needed after editing an extractor; the run prints `note: extractor code changed since the last index`.

### Manual check

| Scenario | Command |
|----------|---------|
| v0.1 regression | `ctxspan index fixtures/rust-mini --force && ctxspan check fixtures/golden/v0.1-rust.json` |
| v0.2 sql subset | `ctxspan index fixtures/data-slice && ctxspan check fixtures/golden/v0.2-sql-migrations.json` |
| v0.3 express subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-express.json` |
| v0.3 nestjs subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-nestjs.json` |
| v0.3 graphql subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-graphql.json` |
| v0.3 react subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-react.json` |
| v0.3 http-client subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-http.json` |
| v0.3 fullstack | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-fullstack.json` |
| Full regression in CI | `cargo test -p ctxspan regression` |
| Demo (fixtures, temp dir) | `bash scripts/demo.sh` |
| Demo, strict | `bash scripts/demo.sh --strict` (a skipped step = exit 1) |
| v0.7 live gates | `scripts/prod_acceptance.sh` (clones `ctxspan-prod-oss`) |
| v0.8 large-stack | `scripts/large_stack_acceptance.sh` (clones `ctxspan-large-oss`) |
| Dogfooding | Index [mini-redis](https://github.com/tokio-rs/mini-redis) locally, `.ctxspan/` in gitignore |
| MCP | `ctxspan serve` + Cursor config ([CONFIG.md](CONFIG.md)) |

---

## Cursor (optional)

The `.cursor/rules/project.mdc` rule (`alwaysApply: true`) duplicates only a reference to `AGENTS.md` and `STATUS.md`.  
All the substance — in markdown in git, not in rules.

---

## Language

- Documentation for people and agents in this repo — **English**, unless stated otherwise.
- Identifiers in code, commits, node kinds — **English**.

## Rust formatting

- **2 spaces** — `rustfmt.toml` at the root (`tab_spaces = 2`).
- Before a commit: `cargo fmt --all`.
- IDE: `.editorconfig` for consistency with rustfmt.
