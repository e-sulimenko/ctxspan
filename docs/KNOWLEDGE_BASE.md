# Knowledge base — graph-ai

> A knowledge graph for AI agents: not only "who calls whom", but also "what may break if I change X".

## What it is

**graph-ai** — a Rust CLI + MCP server. It scans the repository and builds a **knowledge graph**: code, API, databases, config, infrastructure.

The agent (Cursor, Claude, etc.) gets a short structured answer instead of the chain "grep → open 20 files → guess".

**GraphLens** — a reference and inspiration (the idea of MCP + a graph), **not** the goal of "making a clone".  
**Positioning:** not a replacement for Cursor, but a **layer of system relations on top of the code** (API ↔ DB ↔ queues ↔ env).  
Target coverage: Rust + JS/TS + React.

## Problem

| Approach | Pros | Cons |
|--------|-------|--------|
| grep / ripgrep | Fast, simple | No meaning, lots of noise, many tokens |
| Vector RAG (embeddings) | Search by meaning | Poor at seeing dependency chains |
| Code graph (GraphLens and others) | callers, references | Code only; does not see DB, queues, env |
| Manual documentation (C4, Backstage) | Rich semantics | Goes stale quickly |

**Gap:** few open source tools that automatically link  
`POST /users` → `create_user()` → table `users` → topic `user.created` → consumer.

## Target language and framework coverage

| Priority | What | When |
|-----------|-----|-------|
| P0 | **Rust** — modules, functions, traits, impl, calls (the core of the tool) | v0.1 |
| P1 | **JavaScript / TypeScript** — imports, functions, classes | v0.2 |
| P1 | **PostgreSQL** — migrations, tables/columns, SQL in code (`pg`, sqlx) | v0.2 |
| P1 | **MongoDB** — collections, queries in code (driver, mongoose) | v0.2 |
| P1 | **Express** — HTTP routes → handlers | v0.3 |
| P1 | **NestJS** — `@Controller` / decorators → handlers | v0.3 |
| P1 | **GraphQL** — schema, resolvers, `@Query` / `@Mutation` | v0.3 |
| P1 | **React** — components, imports, hooks, UI tree | v0.3 |
| P2 | `.env`, blast_radius, route_to_data | v0.2–v0.3 |
| **v0.4** | Sequelize, kafkajs, MCP multi-root | ✅ ([V0.4.md](V0.4.md)) |
| **v0.5** | Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify | ✅ closed; OpenAPI/embeddings without a crate |
| **v0.6** | P0 serve reload / coverage; P1 CH/Mongo/Apollo | ✅ ([V0.6.md](V0.6.md)) |
| **v0.7** | Production contract | ([V0.7.md](V0.7.md)) |

We start with Rust (v0.1); the target product stack is Node/TS full-stack (v0.2–v0.3). The rest — via plugins or v0.4+.

## Architecture layers

Each layer **adds** data on top of the previous one:

```
L0  Syntax          tree-sitter: symbols, imports, positions in a file
L1  Semantics       reference resolution, calls (best effort)
L2  Frameworks      Express, NestJS, GraphQL, React
L3  Platform        PostgreSQL, MongoDB migrations, .env
L4  Runtime         (future) traces, metrics — not for the MVP
```

## Node types (target set)

**Code:** File, Module, Function, Method, Class, Interface, Trait, Type, Const, Macro

**Frontend:** ReactComponent, Hook, Route (client-side)

**API:** HttpRoute, GrpcService, GraphQLOperation, OpenAPISpec

**Data:** SqlTable, SqlColumn, Migration, MongoCollection, MongoField

**Messages (v0.4):** KafkaTopic (`topic:`). RabbitMQ — v0.4+.

**Config:** EnvVar, FeatureFlag, ConfigKey

**Infra:** DockerService, K8sDeployment, TerraformResource

## Edge types (target set)

**Code:** IMPORTS, CALLS, REFERENCES, IMPLEMENTS, EXTENDS, DEFINES, …

**Between domains:** HANDLES (route → handler), READS, WRITES, PUBLISHES, CONSUMES, RENDERS (component → child), USES_HOOK

## Confidence and provenance

Every edge:

```json
{
  "confidence": 0.85,
  "provenance": {
    "extractor": "axum-routes",
    "file": "src/routes/users.rs",
    "line": 42,
    "rule_version": "1"
  }
}
```

- `confidence` — how sure we are (0.0–1.0).
- `provenance` — **where** the relation came from (important for debugging and for the agent).

## Principles

1. **One binary** — `cargo install`, no Python and no Neo4j.
2. **80–90% precision is enough** — an ideal compiler is not an MVP goal.
3. **SQLite + petgraph** — SQLite stores, petgraph speeds up queries (see ADR-004).
4. **Plugins** — a language or framework = a separate crate.
5. **MCP-first** — the main interface for agents; the CLI is for debugging.
6. **Incrementality** — file hash + dependents by CALLS/IMPORTS; if the hash did not change and there are no incoming hops → we do not re-parse. Not by signature/type (ADR-017).
7. **Bounded responses** — by default no more than 50 nodes.

## Storage

The draft below with `span_start` does not match the code. The SQLite schema is version 3 in `crates/ctxspan-core/src/store.rs`: a node has `line` (1-based), an edge has `source_path` and `source_line`. There is no `rule_version`.

```sql
CREATE TABLE nodes (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  name TEXT,
  path TEXT,
  line INTEGER
);

CREATE TABLE edges (
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  kind TEXT NOT NULL,
  confidence REAL NOT NULL,
  source_extractor TEXT,
  source_path TEXT,
  source_line INTEGER,
  PRIMARY KEY (src, dst, kind)
);
```

On `ctxspan serve` the graph is loaded into petgraph in memory.

## MCP tools

### v0.1 — code graph

| Tool | What it does |
|------|------------|
| `find` | Find a symbol by name / type / path |
| `callers` | Who calls the function |
| `callees` | Whom the function calls |
| `references` | All references to the symbol |
| `neighbors` | Neighbors within N hops |
| `stats` | How many nodes and edges |

### v0.2 — system graph

| Tool | What it does |
|------|------------|
| `blast_radius` | What may be affected by a change to a node |
| `route_to_data` | HTTP route → handler → DB |
| `env_usage` | Which code reads an env var |
| `get_context` | High-level: query → subgraph → list of files |

## Competitors

Briefly — in the table below; in detail — [LANDSCAPE.md](LANDSCAPE.md).

| Tool | Focus | graph-ai |
|------------|-------|----------|
| [GraphLens](https://github.com/Neko1313/graphlens) | Code graph, MCP | Reference; we also have a system graph |
| CodeGraphContext | Code graph, incremental | Similar to L0–L1 |
| Sourcegraph | Enterprise, SCIP | Mature, but not an OSS system graph |
| Nx / Turborepo | Package dependencies in a monorepo | Already in scope |

## MVP roadmap

### v0.1 — Rust, code graph

- `graph-ai index`, `query`, `stats`, `serve`
- Rust: tree-sitter + simple mod/use resolution
- SQLite + MCP (find, callers, callees, references, neighbors)
- Demo repo + CI on the golden graph

### v0.2 — TS/JS + PostgreSQL + MongoDB

- TypeScript/JavaScript adapter (`typescript-core`)
- Extractors: **sql-migrations**, **pg-queries** (Node `pg` / SQL strings), **mongodb-queries** (driver, mongoose), **env-vars**
- The `blast_radius` tool for the "dropped a column / collection field" scenario
- Incremental indexing

### v0.3 — React + Express + NestJS + GraphQL

- **react-components**, **express-routes**, **nestjs-routes**, **graphql** (schema + resolvers)
- **http-client** (fetch/axios → CALLS route/gql)
- Full-stack fixture + golden graph on the target stack
- Details: [V0.3.md](V0.3.md)

### v0.4 — closed

- **sequelize**, **kafkajs** (literals)
- MCP multi-root / several graph.db
- `route_to_data` incoming CALLS
- Details: [V0.4.md](V0.4.md)

### v0.5–v0.8 — closed

Prisma, TypeORM, Next.js, Fastify, RabbitMQ, ClickHouse, Redux, Apollo. v0.7 — production contract. v0.8 — large live stacks. Embeddings closed in v0.5 without code.

### Postponed by a separate decision

- A new language (Go, Python, Java), Terraform, Kubernetes, gRPC
- An OpenAPI client linked to the server
- docker-compose as a graph layer

## Stack

| Component | Choice |
|-----------|-------|
| Language | Rust |
| CLI | clap |
| Parsing | tree-sitter |
| Reference resolution | tree-sitter v0.1 → rust-analyzer if needed |
| Storage | rusqlite + petgraph |
| MCP | rmcp (official Rust SDK), stdio | [V0.1.md](V0.1.md) |
| File watch | `ctxspan watch`, crate `notify`. `rayon` is not in the dependencies |

## Success metrics

- Indexing 100k lines of Rust < 30 s (cold start)
- MCP query p95 < 100 ms
- Precision of callers ≥ 80% on the test set
- Demo blast_radius: ≥ 70% correct nodes on the vertical slice

## Risks

| Risk | What we do |
|------|------------|
| Extractors break with framework versions | Plugins, rule versioning |
| The agent trusts a wrong graph | confidence, partial, advisory-only |
| Scope creep | Strict phases v0.1 / v0.2 / v0.3 |
| Macros / dynamic dispatch | Low confidence, we document the limitations |

---

## ADR — accepted architecture decisions

### ADR-001: Staged scope (OQ-1)

**Decision:** v0.1 only the Rust code graph; system graph — v0.2; React — v0.3.  
**Reason:** without a reliable L0–L1 the system graph is useless.

### ADR-002: Target audience (OQ-2)

**Decision:** developers with Cursor/MCP; the author uses the tool on their own projects (dogfooding).  
**Reason:** fast feedback, real pain.

### ADR-003: Name — ctxspan (working) (OQ-3, N-9)

**Decision:** working name **ctxspan**; crate/CLI `ctxspan`, config `.ctxspan/ctxspan.yaml`, data `.ctxspan/graph.db`.  
Repo `graph-ai` — until finalization. **Before the release** — revise the naming per [NAMING.md](NAMING.md).  
**Tagline:** a short context for the agent — a graph of code and system relations via MCP.

### ADR-004: SQLite + petgraph (OQ-4)

**Decision:** SQLite — persistence; petgraph — in-memory for traversals during serve.

**Scaling:** full load remains the baseline. [OQ-22](OPEN_QUESTIONS.md#oq-22-scaling-serve--full-load-vs-lazy-graph--v031-19) is closed / postponed (v0.3.1 #19): thresholds A/B/C not met (graph-ai **2419** edges, serve cold **14 ms**; GeekyAnts **587** edges). Snapshot / lazy were not written. Reopen when dogfood crosses the thresholds.

### ADR-005: Resolution (OQ-5)

**Decision:** v0.1 = tree-sitter + mod/use; rust-analyzer — if precision < 80%. v0.3.1: no tsc (#17); no semantic invalidation without a compiler (#18, ADR-017).

### ADR-006: IR schema (OQ-6)

**Decision:** enum for kind + JSON metadata for frameworks.

### ADR-007: One repo — one graph (OQ-7)

**Decision:** v0.1–v0.3.2 = one repo / one graph. **v0.4 #3** revises this: several graph.db in one serve or selection by workspace root (not gluing Lola+Twenty into one graph without an id design). Details: [V0.4.md](V0.4.md).

### ADR-008: Vertical slice (OQ-8)

**Decision:** v0.2 = Axum + SQLx + PostgreSQL + env; v0.3 = React.

### ADR-009: Code ↔ DB (OQ-9)

**Decision:** SQL migrations (high confidence) + sqlx heuristics (medium).

### ADR-010: MCP format (OQ-12, OQ-13)

**Decision:** low-level tools v0.1; JSON without snippets; limit 50.

### ADR-011: Trust model (OQ-15, OQ-17)

**Decision:** confidence + partial + provenance; advisory only, without "safe to delete".

### ADR-012: License (OQ-20)

**Decision:** MIT OR Apache-2.0.

### ADR-013: Golden graph (N-4)

**Decision:** JSON files per scenario in git; SQLite — working storage; `check` compares the expected edges, not the whole graph.  
**Details:** [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).

### ADR-014: MCP library (v0.1)

**Decision:** the `rmcp` crate from [modelcontextprotocol/rust-sdk](https://github.com/modelcontextprotocol/rust-sdk); transport stdio (`transport-io`).  
**Details:** [V0.1.md](V0.1.md).

### ADR-015: Repository for v0.1 validation

**Decision:** CI — `fixtures/rust-mini/` in graph-ai; dogfooding — the open [tokio-rs/mini-redis](https://github.com/tokio-rs/mini-redis).  
**Details:** [V0.1.md](V0.1.md).

### ADR-016: Cargo workspace

**Decision:** Cargo workspace at the root; binary `crates/ctxspan`, libraries `ctxspan-core`, `ctxspan-config`, `ctxspan-extract-*`, `ctxspan-mcp`. One extractor = one crate; add new crates as the roadmap version requires, not all at once.  
**Details:** [RUST_WORKSPACE.md](RUST_WORKSPACE.md).

### ADR-017: Semantic invalidation postponed (v0.3.1 #18)

**Decision:** v0.3.1 does **not** do semantic invalidation. Incremental index — BLAKE3 hash + transitive BFS over CALLS/IMPORTS ([#15](V0.3.1.md)). A change of signature/type without a rename does **not** invalidate callers if the file hash and the CALLS/IMPORTS edges did not change.

**Reason:** without rust-analyzer / tsc there are no types and signatures in the graph — there is nothing to build signature-based invalidation from. Unique-name heuristics (#7–#8) do not replace a compiler.

**When we come back:** v0.4+, together with the language service, if hash + edge-hop is not enough on a live repo.

**Not doing in v0.3.1:** rust-analyzer, tsc, storing signatures in SQLite just for invalidation.

**Related:** [N-11](OPEN_QUESTIONS.md#n-11-semantic-invalidation---v031-18), ADR-005, [DEV.md § Testing](DEV.md#testing).

### ADR-018: Serve scale — full load, A/B/C postponed (v0.3.1 #19)

**Decision:** v0.3.1 does **not** do incremental `serve` (A), binary snapshot (B), lazy load (C). `ctxspan serve` is still a full load of SQLite → petgraph (ADR-004).

**Reason:** the OQ-22 thresholds were not met. graph-ai: **1343** nodes / **2419** edges, debug serve → MCP `initialize` **14 ms**, `GraphSession::open` **8.3 ms**, RSS **12 MiB**. GeekyAnts (2026-08-17, no clone in #19): **587** edges, cold index **0.22 s**. Everything ≪ 500k / 1M / 5M edges and ≪ 5 s cold serve / 2 GB RAM.

**When we come back:** a dogfood repo crosses any A/B/C threshold; choose **one** option, not all at once.

**Not doing in v0.3.1:** `.ctxspan/graph.snap`, on-demand hop load, incremental petgraph reload.

**Related:** [OQ-22](OPEN_QUESTIONS.md#oq-22-scaling-serve--full-load-vs-lazy-graph--v031-19), ADR-004.

### ADR-019: Sequelize → `table:`; Kafka `topic:` + PUBLISHES/CONSUMES (v0.4 #2)

**Decision:** we do not introduce the kind `model` / `sequelize_model`. `@Table` / `tableName` literal → `table:public.name` (like sql-migrations). Kafka: the already specified `topic:name`; edges `fn -[PUBLISHES|CONSUMES]-> topic`. Do not pluralize the class name. Do not emit a topic/table from a bare ident or a template with `${}`. Unique `enum` / const object `Type.member` in the index (v0.4.1) — like nestjs `ApiPath.x`.

**Why:** one `table:` for SQL and ORM — `blast_radius` / `neighbors` without gluing kinds. Gluing graphs of different repos is not this ADR (ADR-020).

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.4.md](V0.4.md), [V0.4.1.md](V0.4.1.md).

### ADR-020: Several graph.db in one serve, without merging ids (v0.4 #3)

**Decision:** `ctxspan --config a.yaml --config b.yaml serve` (and find/callers/…). Each SQLite is a separate graph. Tools search across all; on ambiguity — `partial` + candidates with a `root` field. The optional MCP `root` parameter narrows the graph. We **do not** prefix ids with the repo name and do not merge Lola+graph-ai into one `graph.db`.

**Why:** collisions of `fn:src/app.ts#main`. Cursor on graph-ai must see Lola without changing the single `--config`.

**Related:** ADR-007, [V0.4.md](V0.4.md) #3, [CONFIG.md](CONFIG.md).

### ADR-021: Prisma → `table:` / `column:`, no `model` kind (v0.5 #2)

**Decision:** like Sequelize (ADR-019). `model User { @@map("users") }` → `table:public.users`; scalar fields → `column:`; CONTAINS. Client unique camelCase `prisma.user.findMany` → READS/WRITES on the table, not on columns. Do not pluralize. Relation fields are not columns.

**Why:** `blast_radius` of a column of an SQL migration and Prisma converge on one `table:` / `column:`.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #2.

### ADR-022: TypeORM → `table:` / `column:`, no `model` kind (v0.5 #3)

**Decision:** like Sequelize (ADR-019) and Prisma (ADR-021). `@Entity({ name: 'users' })` → `table:public.users`; `@Column` / `@PrimaryGeneratedColumn` / `@JoinColumn` → `column:`; CONTAINS. Without a name — the class name, do not pluralize. Access: `getRepository(User).find()`, `User.find()`, `@InjectRepository(User)` + `this.prop.find()`/`save` → READS/WRITES on the table, not on columns. Relation fields without a column decorator are not columns. The `name` ident — skip.

**Why:** one `table:` / `column:` with SQL migrations, Sequelize and Prisma; `blast_radius` converges.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #3.

### ADR-023: Next.js → existing `route:` + HANDLES (v0.5 #4)

**Decision:** App Router `route.ts` / `page.tsx` and Pages `pages/api` / `pages/*.tsx` → `route:METHOD path` like Express/Nest (the ADR does not introduce a `page` kind). `[id]` → `:id`. HANDLES on the seed `fn` (`GET` / default / `Page`). We do not touch the React extractor.

**Why:** `route_to_data` / `find` already understand `route:`; a UI page is the same GET as REST.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #4.

### ADR-024: RabbitMQ → `exchange` / `queue` / `binding` + BINDS (v0.5 #5)

**Decision:** do not reduce to `topic:`. amqplib `assertExchange`/`assertQueue`/`bindQueue` → the kinds from NODE_IDS; `bindQueue` → BINDS exchange→queue. `publish` PUBLISHES→exchange; `sendToQueue`/`consume` → queue. Unique `Type.member` like Kafka; ident skip.

**Why:** SCENARIOS §8 "who listens to email.send" requires a binding, not a single queue node.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #5.

### ADR-025: ClickHouse → `ch_table` / `ch_mv` / `ch_column`, not PG `table:` (v0.5 #6)

**Decision:** do not mix with `table:public.` / `column:`. DDL `ENGINE = *MergeTree*` → `ch_table:db.name` + `ch_column:db.table.col` + CONTAINS; `CREATE MATERIALIZED VIEW` → `ch_mv:` + READS on the source table. Without a DB qualifier — `default` (as in ClickHouse), not `public`. Client `@clickhouse/client`: only object-form `insert({ table })` / `query({ query })` / `command` / `exec` — not `pool.query('SELECT')`. sql-migrations skips MERGE TREE so as not to emit `table:analytics.events`. Ident / `${}` skip.

**Why:** the same name `events` in PG and CH means a different impact; `blast_radius` of a PG column must not pull in an analytical MV.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #6.

### ADR-026: Fastify → existing `route:` + HANDLES (v0.5 #7)

**Decision:** we do not introduce `fastify_route`. `fastify.get/post` and `route({ method, url, handler })` → `route:METHOD path` like Express. `register(..., { prefix })` — join the path. Ident / anonymous skip.

**Why:** `route_to_data` / `find` already understand `route:`; a separate kind breaks URL matching in http-client.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #7.

### ADR-027: OpenAPI-only extractor postponed without a crate (v0.5 #8)

**Decision:** spike — YAML/JSON `paths` → `route:` is **possible without tsc**; HANDLES via a unique `operationId` → seed `fn` is also possible without tsc. **We do not write the crate** in v0.5.

**Why:** Express/Nest/Next/Fastify already emit `route:`; a spec + code produce id collisions (already Next+Fastify `GET /api/users` in graph-ai). There is no live spec-only repo. orval generated path → CALLS is already v0.3.2 when the files are in the index.

**When we come back:** a repo with `openapi.yaml` and without HTTP-extractor routes.

**Related:** [V0.5.md](V0.5.md) #8.

### ADR-028: embeddings / HTTP MCP / repo rename — not v0.5 (v0.5 #9)

**Decision:** the item is closed **without code**. Embeddings, HTTP transport for MCP, renaming `graph-ai` → ctxspan — not the stack graph (US-6.*). The v0.5 checklist is explicit: only on a separate request.

**Why:** #2–#8 close the stack outside Lola. RAG / serve-over-HTTP / rename — a separate phase, otherwise scope creep.

**Related:** [V0.5.md](V0.5.md) #9, [USER_STORIES.md](USER_STORIES.md) US-6.

### ADR-029: petgraph — cache; SQLite — source of truth (v0.6 #2)

**Decision:** `ctxspan serve` compares `MAX(file_hashes.indexed_at)` with the value at the last petgraph load before a query. If it differs — a new sqlite connection + `MemoryGraph::from_store`. `serve_started_at` is fixed on the first open of the process. This is **not** OQ-22 lazy load / snapshot: the full graph is still in memory.

**Why:** `find`/`stats` already read SQLite live, while `blast_radius` / `route_to_data` / `neighbors` walked petgraph from the `serve` start. After `index` the agent saw an empty traversal until a Restart. SQLite remains the source of truth; petgraph is a traversal cache.

**Related:** [V0.6.md](V0.6.md) #2, [OQ-22](OPEN_QUESTIONS.md#oq-22-scaling-serve--full-load-vs-lazy-graph--v031-19), ADR-004, ADR-018.

### ADR-030: node `path` — first extractor; HANDLES stay multi (v0.6 #5)

**Decision:** `upsert_graph` on an id conflict does not overwrite the `path` already written (`COALESCE(nodes.path, excluded.path)`). Kind/name are still last-write. Several HANDLES on one `route:METHOD path` are normal (different PK `src,dst,kind`).

**Why:** Next.js and Fastify (and Express) emit the same `route:` id; last-write `path` left only the file of the last extractor in the CLI. HANDLES edges do not share a PK with the node.

**Related:** [NODE_IDS.md](NODE_IDS.md), [V0.6.md](V0.6.md) #5, ADR-023, ADR-026.

### ADR-031: one yaml at home, `graph.db` in the repo, no `languages` (v0.7)

**Decision:** the `languages` field is removed (the indexer did not read it). Settings — `~/.ctxspan/ctxspan.yaml` (`CTXSPAN_HOME` in tests): `version`, `ignore`, `index.incremental`. There is no `root` in the home file. `ctxspan init` creates `<repo>/.ctxspan/` and gitignore, and does not write a yaml in the repo. `graph.db` only `<repo>/.ctxspan/graph.db` — node ids without a repo prefix, one sqlite for all projects would mix graphs. `serve` / `index` without `--config`: walk-up from cwd to the repository `.ctxspan/`; yaml from home. Walk-up **does not** take `~/.ctxspan/ctxspan.yaml` for the repo config (otherwise the root = `$HOME`). `--config` remains for the CLI, fixtures and tests; it is not in mcp.json. The old `<repo>/.ctxspan/ctxspan.yaml` (if any) is still opened by walk-up / `--config`.

**Why:** the dead `[rust]` was confusing; a yaml in every repo interfered with a single mcp.json; a shared db is unacceptable due to id collisions (ADR-020 multi-graph).

**Related:** [V0.7.md](V0.7.md), [CONFIG.md](CONFIG.md), ADR-020.

### ADR-032: workspace links — a separate artifact, not a graph.db merge (P-09)

**Decision:** `ctxspan.workspace.yaml` describes repositories; `ctxspan workspace link` matches nodes by kind (topic/env/http/data/package) and writes `.ctxspan/workspace.json` (`ctxspan.workspace.v1`). `impact --workspace` does a local pass over each selected graph, then a BFS over the artifact; `graph.db` are not merged and ids are not prefixed. The response has additive `cross_repo`/`via_links`/`workspace`; without a workspace the JSON does not change.

**Why:** one sqlite for several repositories produces id collisions (ADR-020/031), while copying the graph breaks freshness. The artifact can be rebuilt, checked and suppressed (`suppress`) without touching the indexes. `http_call` is emitted only for an unresolved literal client, so the existing goldens do not change. The links are advisory: a missing link does not prove that another service is unaffected.

**Freshness:** `indexed_at`/`commit`/`config_hash` per repo; the CLI resolves live (except `--no-refresh`), MCP is always live, `workspace link` is the only writer.

**Related:** [CONFIG.md](CONFIG.md), [NODE_IDS.md](NODE_IDS.md), [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md), ADR-020, ADR-031.

### ADR-033: parallel index — CPU in threads, one SQLite writer, no rayon/WAL (P-13)

**Decision:** `index --jobs N` (`0`/absent = `min(cores, 8)`, env `CTXSPAN_JOBS`, yaml `index.jobs`) parallelizes only reading/parsing/extraction per file; extractors remain strictly sequential (seed + frozen run order). `parallel::map_files_ordered` (std `thread::scope`, no new crates) cuts `ctx.files` into contiguous chunks, returns results in plan order, and on an error/panic — by the minimum file index. The shard adapter is enabled only for extractors with `per_file_independent() == true`; for the rest, the internal parse phases are parallelized, while cross-file maps are built sequentially. The results of all extractors accumulate in memory, then `GraphStore::write_batch` writes them in one transaction with `prepare_cached`; `last_index_at` and `meta['last_index']` — after the commit. We do not enable WAL: the lock window is ~0.1–0.3 s, `serve` already retries `SQLITE_BUSY`. Progress — TTY/stderr only ≤10 Hz, `--timings` — stderr, `--json` (`ctxspan.index.v1`) — the only object on stdout.

**Why:** `user ≈ wall` meant fully single-threaded CPU; writes to SQLite — 1.5% of the time. One writer + a deterministic merge (order = extractor order, file order) keep the graph byte-identical under any `--jobs`, and P-16 failure isolation keeps working: an extractor error → `partial`, hashes do not move, successful results are committed; a write error → rollback, exit 1.

**Not included:** a shared parse cache between extractors (the biggest next win, requires a RwLock cache of `Tree` and a memory budget), rayon, WAL, parallel extractors with each other.

**Related:** [CONFIG.md](CONFIG.md), [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md), ADR-030.

### ADR-034: GraphQL `gql` nodes are root operations; nested resolvers are attached, not promoted (P-37)

**Decision (2026-12-06, product owner):** a `gql` node is a **root operation field** of `Query` / `Mutation` / `Subscription` — id `gql:Query.order`, `gql:Mutation.account`, `gql:Subscription.job`. Nested fields of a namespaced schema are **not** `gql` nodes and do not get a second identity. Their resolvers are attached to the root with `RESOLVES` (namespace-level over-approximation): the root operation gets `RESOLVES → commonResolve` plus `RESOLVES →` every explicitly declared nested resolver (`extensions`). Generated CRUD names (`get`/`list`/`create`/…) are still skipped until a per-namespace service binding exists (P-38).

**Why:** on `dmp-backend` the graph had 140 `gql` nodes but only 34 were real root fields. `queryMixin`/`mutationsMixin` return `{<typeName>: {fields}}`, so the true roots are `order`, `account`, `user`, `providerConfig`, `me`, …; the extractor published the nested `extensions` (`list`, `accept`, `updateGlobalOrgInfo`) as roots. Result: 106 phantom ids, 91 missing roots, 0 of 12 subscriptions, and cross-repo matching with the frontend at **30 of 107** client operations. The frontend codegen produces root fields (`gql:Query.order`), so only root identity can link UI → API → data. Promoting nested fields invents a contract the client does not use; a 3-segment id (`gql:Query.order.list`) or a new `gql_field` kind would preserve field-level discovery but adds a contract, an edge and traversal changes for a precision the client documents cannot currently supply (they do not store selection paths).

**Rejected alternatives:**
- **Keep flattening `extensions` to roots.** Cheap, but false ids and broken workspace links; silently wrong answers in `impact`/`route_to_data`.
- **Nested nodes with qualified ids (`gql:Query.order.list`) or a `gql_field` kind.** Correct but premature: `find`/`impact`/coverage/visualizer must learn a second identity, and precision still needs client selection paths. Revisit only if a user asks “which resolver implements `order.list`”.
- **Root-only without nested resolver links.** Correct client link, but `route_to_data(gql:Query.order)` would stop at `commonResolve` (auth/context) and return `no_data` — it would destroy the existing “API → data” mapping that the nested resolvers carry.

**Consequences:**
- `gql` ids change on namespaced schemas; `impact`, `route_to_data`, `coverage`, saved hashes and workspace links are recomputed. Allowed because v0.10.1 is unreleased (working tree), documented in the changelog; no compatibility layer.
- `explain` on a namespace root can list several `RESOLVES` (all nested explicit resolvers). This is deliberate: it answers “which operations may this resolver serve” (advisory over-approximation), not “the single resolver”.
- Discoverability of a nested business action (`updateGlobalOrgInfo`) is via its `fn` node and the root's reverse `RESOLVES`; nested names are not separate `gql` nodes.
- Schema shapes the extractor cannot resolve statically emit **no** node (false negative over false positive); the blind spot is documented in [EXTRACTORS.md](EXTRACTORS.md).

**Same item — mandatory correctness fixes (found while auditing dmp-backend):**
- computed keys `[SUBSCRIPTIONS.ALL_NOTIFICATIONS]` → resolve enum/const values (12/12 subscriptions);
- barrel `module.exports = require('./dict')` / `export {x} from` for schema modules (`dict`, `analytics`);
- namespace from `type: new CustomGraphQLObjectType({name: 'vcs'})`;
- `subscribe` (not only `resolve`) as the subscription resolver target;
- client-side alias `result: project { … }` — `gql:` id must use the real root field, not the alias (frontend extractor).

**Acceptance (dmp-frontend + dmp-backend, measured statically 2026-12-06):**
- backend: 125 root operations = Query 61 / Mutation 52 / Subscription 12 (was 52/88/0 with 34 correct); phantom 0 (was 106); missing roots 0 (was 91);
- workspace: matched client operations **≥ 104 / 107** (was 30), subscriptions 10/10; the remaining 3 are client artifacts (2 aliases → fixed by the alias fix, 1 `gql:Query.const` false positive to investigate);
- no client-facing operation loses its data path: nested resolver data stays reachable from the root through `RESOLVES`, and `gql` coverage holes stay 0 for resolved roots;
- `cargo test --workspace` green, goldens updated deliberately, page/endpoint sizes unchanged.

**Product principles this sets:** the client-visible contract (root field, route, topic) is the node identity; implementation details are edges to it, never promoted to a fake contract. Cross-repo match rate becomes a dogfooding KPI, not an anecdote.

**Revisit trigger:** a concrete request for field-level GraphQL precision, or client extraction starts storing selection paths — then decide `gql_field` + parent edge as its own ADR.

**Related:** [NODE_IDS.md](NODE_IDS.md), [EXTRACTORS.md](EXTRACTORS.md), [PRODUCT_BACKLOG.md](PRODUCT_BACKLOG.md) P-37/P-38, ADR-009, ADR-032.

### ADR-035: field-level `gql` nodes under a root + P-38 (generated CRUD → collection)

**Decision (2026-12-06, product owner; supersedes the "no 3-segment ids" clause of ADR-034, keeps the root identity):** a nested operation field of a namespaced schema is a `gql` node again, but **below** its root: `gql:<Type>.<root>.<field>` (3 segments) and `gql:<Type>.<root>.<container>.<field>` (4). The 2-segment root ids and their edges stay **byte-identical** (`gql:Query.job`, 125 on dmp-backend). A container (a literal `mutationsMixin({namespace})` or `queryMixin({scope})` level) is a `gql` node too, so discovery can address it. Edges use existing kinds only: parent → child `CONTAINS` (0.90), declaring file → child `DEFINES` (0.85), child → explicit extension resolver `RESOLVES` (0.90 / 0.70). The root keeps its aggregate `RESOLVES` from ADR-034.

**Which fields:** only what the mixin itself builds — `pickedQueries` ∩ `{get, list, getDistinctByRegex}` (absent → `get, list`), `pickedMutations` ∩ the six mutation names (absent → all six), explicit `extensions` in source order, and a `...require('./x')` / local `...obj` spread expanded from the target module's shape. One node per name; a name that is both generated and extended keeps the generated position but the extension resolver wins. A non-literal pick set / `namespace` / `scope` emits no generated children / no container (false negative). Return-type fields are never promoted.

**P-38 — generated CRUD leaf → data:** a generated child gets a direct `READS` (query names) or `WRITES` (mutation names) edge to `collection:<Model>` **only when the type provably maps to a model**: `service: <Ident>` → a class with `super('<Lit>')` (0.85), `super(<Model>.modelName)` resolved to a model module literal (0.75), or `this._model = mongoose.model('<Lit>')` (0.85); a guarded factory type whose second argument is imported under the proved type's name (0.85) or resolves to a model module literal (0.80). Otherwise no edge: the leaf is `no_data`, which is the truth. No `collection:` node is invented (the Mongo extractor owns it); the GraphQL crate does not depend on it. A leaf also gets `RESOLVES` to the service method **only when the class declares it** (0.85) — inherited `CrudService.*` gets none (no ~90 fake edges).

**Why:** ADR-034 fixed the client contract (root field) but left the backend with no way to say `Query.job.list` → `JobService.list` → `collection:Job`: the root reaches `commonResolve` (auth/context), so CRUD namespaces stayed `no_data` (14 of 125 roots on dmp-backend). The oracle (`resolvers.map.json`) and the schema assembly both know the nested fields; the missing piece was identity plus a service→model proof. Nested ids are an implementation-level identity under the root, not a second contract: the frontend keeps 2-segment ids, so matching is untouched.

**Rejected alternatives:** a `gql_field` kind (new kind for no new information); flattening `extensions` to roots (ADR-034's phantom ids); synthesized inherited-method `fn` nodes (fake source locations, still `no_data`); `RESOLVES`-only to the service (reaches a fn, not data); name guessing for the model (false `collection:` is worse than `no_data`).

**Core adjustments (surgical):**
- `coverage` counts `gql_without_resolves` for 2-segment ids only; a nested field is not a new hole (a root without `RESOLVES` still is).
- `route_to_data` / `impact` `no_resolver` is root-only; a nested leaf falls through to `no_data` / `external` / `test_fixture`. `explain` phrases a gql→collection edge as "the operation reads/writes this collection".
- `route_to_data` on a 2-segment root follows its `gql` descendants through `CONTAINS` (identity hop, depth ≤ 3), merges their walks and keeps the `CONTAINS` edges — the client calls the root, so `Query.job` must not be `no_data` while `Query.job.list` reads `collection:Job`. The hop honours the node budget (a child skipped by the limit leaves no dangling edge; verified over all 125 roots) and an explicit `--edge-kind` filter (default walk only, or `CONTAINS` requested).
- `workspace`: a 3+ segment `gql` is always a **server** candidate (collect sites from `RESOLVES` and `READS`/`WRITES`); only a 2-segment id without `RESOLVES` is a client site.
- `span`: nested `gql` ranks below concrete nodes and is dropped from the candidate set when a root/collection/fn exists; an exact id anchor still works (404 ids must not flood a bare word).
- `/api/kinds` gets a discovery-only ceiling (`MAX_DISCOVERY_LIMIT = 2000`, independent of the 500 impact limit); the page requests `gql` with 2000 and lists roots first. 404 ids on dmp-backend are returned; 2001 is still 400.

**Acceptance (fresh `/tmp` copies, dmp-backend with the `resolvers.map.json` oracle; 2026-12-06):**
- `gql` nodes **404** = 125 (2-seg) + 274 (3-seg) + 5 (4-seg); leaf projection **325** == oracle, **missing 0 / phantom 0**; containers **79**; 2-segment subset **125 = Query 61 / Mutation 52 / Subscription 12**, ids unchanged;
- `coverage`: `gql_without_resolves 0`; `route-to-data gql:Query.job.list` → `ok` with `collection:Job` and `JobService.list`;
- P-38 reach **64 / 113** generated leaves (gate ≥ 62): 10 explicit-service (`super`/`this._model`) + 54 factory name equality; rules 2 and 5 are implemented but unexercised on dmp; extension-only names stay on their own resolvers, overridden generated names get the data edge;
- `--jobs 1` ≡ `--jobs 4` byte-identical (node/edge dump); dmp-frontend workspace match **114 / 115** fresh (≥ 104/107 reference), subscriptions **10/10**, `client_operations 114`, holes 0;
- `cargo fmt --all --check` clean; `cargo test --workspace --no-fail-fast` **956 passed / 105 suites / 0 failed**.

**Deviations from the design note:** `FileCtx.modules` was not added; the emitter takes `&ModuleIndex` explicitly. An `...identifier` spread is expanded only from a local object literal (an imported object contributes nothing — documented false negative). The `impact` root-only guard lives in `seed_unlinked` (`unlinked_reason_kind` has no `gql` branch). The `commit`/version bump is out of scope (working tree).

**Product principles this sets:** discovery precision lives *under* the contract node, never instead of it; a data edge is only as good as its proof — no proof, no edge, and the honest reason is `no_data`.

**Revisit trigger:** a need for return-type fields or selection paths (then a `gql_field`/path model is its own ADR); a service→model proof that needs ORM metadata beyond the four rules above.

**Related:** [NODE_IDS.md](NODE_IDS.md), [EXTRACTORS.md](EXTRACTORS.md), [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md), [PRODUCT_BACKLOG.md](PRODUCT_BACKLOG.md) P-38, ADR-034, ADR-033. Working notes from the design review (`ARCH.md` / `PO_DECISIONS.md`) are not part of the repository.

## Links

- [Background and landscape](BACKGROUND.md) · [Competitors](LANDSCAPE.md)
- [tree-sitter](https://tree-sitter.github.io/)
- [Model Context Protocol](https://modelcontextprotocol.io/)
- [Golden graph](GOLDEN_GRAPH.md)
- [User stories](USER_STORIES.md)
