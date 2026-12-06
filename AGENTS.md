# AGENTS.md — instructions for AI agents

> **Product:** ctxspan (working name). **Repository:** graph-ai.  
> This file is the entry point for **any** model and IDE (Cursor, OpenCode, Claude, GLM, etc.).

---

## What this project is

**ctxspan** is a Rust CLI + MCP server. It indexes the repository and builds a **knowledge graph** (code → API → DB → …) for AI agents.  
Current: **v0.10.3 + product-review fixes P-18…P-36, P-37 GraphQL root operations, ADR-035/P-38 field-level `gql` and the route-extraction quality pass (working tree)** — the impact vertical slice per [PRODUCT_BACKLOG.md](docs/PRODUCT_BACKLOG.md): `impact` (CLI + MCP), `explain`, `setup` multi-host + `doctor`, demo, severity/`--fail-on`, field-level Prisma/TypeORM, GitHub Action, visualize overlay, workspace/cross-repo, parallel index, distribution, extractor registry ([STATUS.md](docs/STATUS.md)). Before it, **v0.9.6** — `boundaries` pagination; **v0.9.5 closed** — usage reports v1–v6 for dmp-backend. **v0.8 closed** — large live stacks ([V0.8.md](docs/V0.8.md)). **v0.7 closed** — [V0.7.md](docs/V0.7.md), ready for production. Do not start embeddings / HTTP MCP / tsc / OQ-22 without an explicit request.

Brief overview: [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md).

---

## Before any work — read

| Order | File | Why |
|---------|------|-------|
| 1 | **[docs/STATUS.md](docs/STATUS.md)** | What is done, what is next, blockers |
| 2 | **[docs/V0.8.md](docs/V0.8.md)** / **[docs/STATUS.md](docs/STATUS.md)** | large-stack live; v0.7 production closed |
| — | [docs/V0.7.md](docs/V0.7.md) | Closed phase (production contract) |
| — | [docs/V0.4.md](docs/V0.4.md) | Closed phase (Sequelize, kafkajs, multi-root) |
| — | [docs/V0.3.2.md](docs/V0.3.2.md) | Closed phase (Twenty / Lola tails) |
| — | [docs/V0.3.1.md](docs/V0.3.1.md) | Closed phase (stack debt #1–#22) |
| — | [docs/V0.3.md](docs/V0.3.md) | Closed phase (full-stack Express/Nest/GQL/React) |
| — | [docs/V0.2.md](docs/V0.2.md) | Closed phase (data-slice / blast_radius regressions) |
| — | [docs/V0.1.md](docs/V0.1.md) | Closed version (rust-mini regressions) |
| 3 | [docs/DEV.md](docs/DEV.md) | How to develop, commits, updating docs |

| By task (not always):

| Task | Document |
|--------|----------|
| Rust / crates structure | [docs/RUST_WORKSPACE.md](docs/RUST_WORKSPACE.md) |
| Parsers, extractors | [docs/EXTRACTORS.md](docs/EXTRACTORS.md) |
| Graph node ids | [docs/NODE_IDS.md](docs/NODE_IDS.md) |
| Config | [docs/CONFIG.md](docs/CONFIG.md) |
| Reference tests | [docs/GOLDEN_GRAPH.md](docs/GOLDEN_GRAPH.md) |
| Architecture, ADR | [docs/KNOWLEDGE_BASE.md](docs/KNOWLEDGE_BASE.md) |

If **STATUS** and the code disagree — fix both or ask the user. Do not guess.

---

## Repository structure (target)

```
graph-ai/
  AGENTS.md
  Cargo.toml              # [workspace]
  crates/
    ctxspan/              # binary CLI
    ctxspan-core/         # IR, graph, Extractor trait
    ctxspan-config/       # ctxspan.yaml
    ctxspan-extract-rust/ # v0.1
    ctxspan-mcp/          # v0.1
  docs/
    STATUS.md
    RUST_WORKSPACE.md     # crate layout
    …
  fixtures/
```

Details: [docs/RUST_WORKSPACE.md](docs/RUST_WORKSPACE.md).

---

## Stack

| Component | Choice |
|-----------|-------|
| Language | Rust |
| CLI | clap |
| Parsing | tree-sitter (Rust, TS/JS; SQL/Mongo heuristics) |
| Storage | rusqlite + petgraph |
| MCP | rmcp, stdio |
| License | MIT OR Apache-2.0 |

---

## Commands

```bash
cargo build --workspace
cargo test --workspace
cargo run -p ctxspan -- init      # ~/.ctxspan/ctxspan.yaml + repo .ctxspan/
cargo run -p ctxspan -- index .
cargo run -p ctxspan -- coverage  # holes: route without HANDLES, table without READS/WRITES, gql without RESOLVES
cargo run -p ctxspan -- impact --files src/users.ts   # change → affected route/table/column/env
cargo run -p ctxspan -- serve   # MCP stdio
```

MCP (when `ctxspan` is ready): `find` / `callers` / `callees` / `references` / `neighbors` / `blast_radius` / `env_usage` / `route_to_data` / **`coverage`** (holes in HANDLES/READS/RESOLVES — do not guess from an empty blast_radius) / `shared` (one `topic`/`route`/`env` across several graphs, does not merge databases) / `boundaries` (IMPORTS across a `pkg`/`crate`/`mod` boundary) / `stats`.

---

## Rules for the agent

1. **Scope** — only the current task from `STATUS.md` → "Next". [V0.8.md](docs/V0.8.md). No "while we are at it" refactoring. Do not add embeddings / HTTP MCP / tsc / OQ-22 without an explicit request.
2. **Minimal diff** — the simplest solution, the conventions of the existing code.
3. **Commits** — only if the user explicitly asked.
4. **Documentation** — after a session, **always** update [docs/STATUS.md](docs/STATUS.md).
5. **Decisions** — architectural changes → an ADR in [docs/KNOWLEDGE_BASE.md](docs/KNOWLEDGE_BASE.md) or `docs/adr/`.
6. **Node names** — strictly per [docs/NODE_IDS.md](docs/NODE_IDS.md) (`kind:qualifier`).
7. **Tests** — v0.8: unit in the crate **+** E2E in `crates/ctxspan/tests/` for new extractors. Golden JSON for new nodes/edges. See [docs/DEV.md § Testing](docs/DEV.md#testing).
8. **Language of communication with the user** — Russian if they write in Russian.
9. **Dogfooding ctxspan** — at the end of a session, report on MCP: [DEV.md § Dogfooding](docs/DEV.md#dogfooding-ctxspan-mcp). The fields **Improve** (this task) and **Recommendations** (what you would like from the product and what it does not have yet) are mandatory.
10. **MCP is current** — if a task changes the graph (extractor, ids, index, CALLS/IMPORTS): **always a separate item in the plan** — `cargo run -p ctxspan -- index .`, then reload MCP in Cursor, check `find`/`stats`. Do not leave "the graph is stale" as the session outcome if index can be run.

---

## Roadmap (brief)

| Version | Content |
|--------|------------|
| **v0.1** | Rust, code graph, MCP, CLI ✅ |
| **v0.2** | JS/TS, PostgreSQL, MongoDB, env, blast_radius ✅ |
| **v0.3** | React, Express, NestJS, GraphQL, UI → API ✅ |
| **v0.3.1** | Stack debt up to v0.4 | ✅ |
| **v0.3.2** | Live stack tails (Twenty, Lola) | ✅ |
| **v0.4** | Sequelize, kafkajs, MCP multi-root, `route_to_data` incoming | ✅ |
| **v0.4.1** | unique `KafkaTopics.x`, `@InjectModel` | ✅ |
| **v0.5** | Prisma, Next.js, TypeORM, RabbitMQ, ClickHouse, Fastify, OpenAPI spike | ✅ closed 2026-08-30 |
| **v0.6** | P0 freshness/coverage/measurement/route path; P1 CH/Mongo/Apollo | ✅ closed 2026-08-30 |
| **v0.7** | Production contract: home yaml, 9 live layers | ✅ closed 2026-08-31 |
| **v0.8** | Live test of large stacks (PeerDB, Vendure, Langfuse, Habitica/NodeBB, Apollo/Redux) | ✅ closed 2026-08-31 |
| **v0.9** | Usage report dmp-backend: `find` contains, CJS `require`, CALLS arrow/object/this/new, graphql-js, Mongo `this._model`, node-config env, no-op freshness | ✅ closed 2026-12-04 |
| **v0.9.1** | Usage report v2: named/namespace router mount, production handler above spec, test CALLS targets, nested/const GraphQL resolver, Mongo discriminator+alias, `find.total` | ✅ closed 2026-12-04 |
| **v0.9.2** | Usage report v3: Fastify ≠ Express, inline route handler, CALLS through inheritance | ✅ closed 2026-12-04 |
| **v0.9.3** | Usage report v4: CALLS from an inline handler, route-preference, GraphQL resolver factories, span by names | ✅ closed 2026-12-04 |
| **v0.9.4** | Usage report v5: `boundaries` totals, `RESOLVES` on `commonResolve` from a mixin | ✅ closed 2026-12-04 |
| **v0.9.5** | Usage report v6: `unlinked_kind` (`no_handler`/`no_resolver`/`no_data`) | ✅ closed 2026-12-04 |
| **v0.9.6** | `boundaries` pagination: `offset` (CLI/MCP), pages of 50, `next_step` | ✅ 2026-12-04 |
| **v0.10.0** | Impact vertical slice (P-01…P-11, P-13, P-14, P-16): `impact` CLI/MCP, `explain`, `setup` 7 hosts + `doctor`, demo, severity/`--fail-on` (exit 3), field-level, GitHub Action, visualize, workspace, parallel index, distribution, registry | ✅ 2026-12-05 |
| **v0.10.1** | Product-review fixes P-18…P-36 on dmp-frontend/dmp-backend plus P-37 (`gql` = root operation, nested resolvers via `RESOLVES`, 125 roots on dmp-backend): mod-seeds and middleware in `impact`, Apollo codegen, route config (`route:UI`), Next.js gate, client coverage, GraphQL mixins + Mongoose fields, `LinkKind::Gql`, test policy, span, `shared/find --workspace`, `doctor`, `blind_spots` | ✅ working tree 2026-12-05 |
| **v0.10.2** | ADR-035/P-38: field-level `gql:Type.root.field` nodes (404 on dmp-backend, leaf projection 325 = oracle), generated CRUD → `collection:<Model>` (`READS`/`WRITES`, 64/113 leaves), root ids/edges unchanged, root-only coverage, span/`/api/kinds` guards | ✅ working tree 2026-12-06 |
| **v0.10.3** | Route-extraction quality: NestJS decorator stacks with comments (pipeline-manager 14/14), Express routes emitted without a resolved handler (`no_handler`), `router.all`, import-based handler resolution, object shorthand methods → `fn`; dmp-backend routes 48 → 56; «Путь» lists all ids with counts | ✅ working tree 2026-12-06 |

Details: [docs/PROJECT_OVERVIEW.md §8](docs/PROJECT_OVERVIEW.md#8-roadmap).

---

## After every session

1. Update **docs/STATUS.md** (done / in progress / next / blockers / last session / **dogfooding ctxspan**).
2. If the scope changed — **docs/V0.8.md** (or V0.7.md / V0.6.md …) or the roadmap.
3. If the graph changed — `ctxspan index .` and remind the user to reload MCP (rule 10).
4. Do not rely on chat history — only git and markdown.
