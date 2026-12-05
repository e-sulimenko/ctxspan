# Open questions — graph-ai

> **Status:** OQ-1…OQ-25 closed (OQ-22 — postponed until thresholds A/B/C). **v0.7** — [V0.7.md](V0.7.md). v0.1–v0.6 closed.  
> **Roadmap update (2026-08):** v0.5 = Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify; OpenAPI spike without a crate; embeddings without code.

GraphLens was used as a **reference and starting point**, not as the goal of "doing the same thing".  
Target coverage: **Rust, JavaScript/TypeScript, frameworks like React**. Start with **Rust**.

---

## Product & positioning

### OQ-1: Where to start — code graph or system graph? ✅

**Context:** The system graph (API → DB → queues) is the main idea of the project, but without a reliable "code" layer the agent will not trust the results.

**Decision:** in stages (option C).

| Version | What we do |
|--------|------------|
| v0.1 | Code graph in Rust: symbols, imports, calls, MCP |
| v0.2 | JS/TS + one vertical slice (API → code → DB → env) |
| v0.3 | React, queues, embeddings, CI |

---

### OQ-2: Who is the primary user of v1? ✅

**Decision:** three groups, in this priority:

1. **A developer with Cursor (or another AI agent)** — connects MCP and asks questions about the code without grepping the whole repo.
2. **The tool's author (you)** — uses graph-ai on your own projects every day.  
   *Dogfooding* — jargon: "having your own dog" = applying the product to yourself, not just selling it to others.
3. **Platform engineer** (later, v0.2+) — interested in "what breaks if I change X" (blast radius).

We are not targeting in v1: enterprise sales, SDKs for agent vendors.

---

### OQ-3: Name and positioning ✅ (updated)

**Decision:**

- **Working name: ctxspan** — context + span (short context, fewer tokens).
- The GitHub repo is still **`graph-ai`**; the rename is before the release.
- **Before the release** — another pass over [NAMING.md](NAMING.md) (conflicts, fit with the product); the name may change.
- Positioning unchanged: a layer of system relations on top of the code, MCP for Cursor.

**Rejected at the moment:** graphpack, leangraph, ctxpack, ctxgraph, graft (taken — see NAMING.md).

---

## Architecture

### OQ-4: Where to store the graph — SQLite, petgraph, or both? ✅

**Decision:** **hybrid**.

- **SQLite** — persistent storage, incremental indexing, debugging via SQL.
- **petgraph in memory** — loaded on `serve` / queries for fast traversals (callers, neighbors, blast_radius).

SQLite is the source of truth, petgraph is a cache for queries.

**Scaling the query path** (cold start of `serve`, RAM) — see **OQ-22** (closed / postponed, v0.3.1 #19).

---

### OQ-22: Scaling `serve` — full load vs lazy graph ✅ v0.3.1 #19

**Context:** ADR-004 (OQ-4) fixes a **full** load of SQLite → petgraph on `ctxspan serve`.  
Incremental **indexing** (v0.2, US-1.2) speeds up a repeated `index`, but **does not** reduce the cold start of `serve` or RAM usage on large graphs.

**Status:** closed / postponed (v0.3.1 #19). Thresholds A/B/C were **not** met on graph-ai and GeekyAnts. The code for incremental serve (A), binary snapshot (B), lazy load (C) was **not** written. Full load as in ADR-004.

**When to reopen:** a dogfood repo crosses any A/B/C threshold (cold serve **> 5 s** with **< 500k** edges; **≥ 1M** edges / serve **> 10 s**; RAM **> 2 GB** / **≥ 5M** edges). Do not clone a huge OSS project just to measure.

#### Baseline (v0.1, unchanged)

| Operation | Behavior |
|----------|-----------|
| `index` | Writing nodes/edges to SQLite (batch transactions, indexes on `edges`) |
| `serve` | `SELECT` of the whole graph → petgraph in RAM |
| MCP query | Traversal only in petgraph; SQLite is not involved |

Target metrics for v0.1: **100k LOC**, cold index **< 30 s**, MCP p95 **< 100 ms** after loading.

#### Escalation options (by priority)

| # | Option | Essence | When to enable (triggers) | Version (guide) |
|---|---------|------|---------------------------|-------------------|
| **A** | **Incremental `serve`** | After `index` (or watch) — update in RAM only the nodes/edges of changed files, without a full reload | Repeated `index` in the dev loop; cold start of `serve` **> 5 s** with **< 500k** edges; the user often runs `index` + `serve` without restarting the process | v0.2–v0.3 |
| **B** | **Binary snapshot** | After `index` write `.ctxspan/graph.snap` (adjacency + metadata); `serve` reads the snapshot faster than SQL | Cold start of `serve` **> 10 s** or loading from SQLite **> 30%** of the startup time; **≥ 1M** edges | v0.3+ |
| **C** | **Lazy load (on-demand)** | Keep SQLite indexes in RAM; on a query load 1–N hops around the starting node | RAM with full load **> 2 GB** or **≥ 5M** edges; queries are mostly local (`callers`, `neighbors` depth ≤ 3) | v0.3+ (or v0.4) |

**Not considering** on the current horizon: Neo4j, a separate graph server, a distributed graph — against the "one binary" principle (KNOWLEDGE_BASE § Principles).

#### Criteria for "time to measure" (dogfooding)

Record on **mini-redis** and one "heavy" OSS project (for example, fd or serde), after a working `serve` appears:

1. `ctxspan stats` — number of nodes/edges.
2. `index` time (cold / incremental).
3. Time from `serve` start to the first successful MCP query.
4. RSS of the `serve` process after loading.
5. MCP p95 for `callers` / `neighbors(depth=2)` on 20 fixed nodes.

If **any** of the A/B/C thresholds is met on two repos — create a task in STATUS and choose **one** option (not all at once). v0.3.1 #19: thresholds not met — no task for A/B/C was created.

#### Measurement v0.3.1 #19 (2026-08-28)

MCP stdio **does not** print a ready line. Measurement: debug `ctxspan serve` + NDJSON `initialize` until the first JSON-RPC response (this is the moment when the process has already accepted stdio). In parallel: `GraphSession::open` = SQLite → petgraph, the same path as `serve` before `run_stdio`. `time ctxspan stats` is **not** serve — we did not use it as a proxy.

There was no GeekyAnts clone on disk — we did not clone it. Figures from #12 (2026-08-17): 516 nodes / **587** edges, cold index **0.22 s**.

| Graph | `stats` | Cold serve / load | RSS | A (>5 s, <500k) | B (≥1M / >10 s) | C (≥5M / >2 GB) |
|------|---------|-------------------|-----|-----------------|-----------------|-----------------|
| graph-ai (this repo) | **1343** nodes / **2419** edges | serve initialize **14 ms** (median 5); `GraphSession::open` **8.3 ms** | **12 MiB** | no | no | no |
| GeekyAnts express-typescript-postgres | 516 / **587** (index 0.22 s) | not re-measured (no clone); 587 ≪ 500k, index 0.22 s ⇒ serve cold ≪ 5 s | — | no | no | no |

#### Recommended rollout order

```
v0.1  full load (as now) — v0.3.1 #19: we stay here
  ↓   dogfooding metrics (thresholds A/B/C not met)
v0.2  A — incremental serve (synergy with incremental index)
  ↓   if cold start still hurts
v0.3  B — snapshot (transparent to MCP, faster start)
  ↓   if RAM / graph size do not fit
v0.3+ C — lazy load (more complex GraphStore API, risk of a latency regression)
```

#### Rejected for now

| Approach | Why not now |
|--------|------------------|
| Recursive SQL traversals on every query | Slow on millions of edges; against the separation of roles between SQLite / petgraph |
| Neo4j / embedded graph DB | Extra dependency and ops; not an MVP goal |
| All three options A+B+C at once | Two load paths = two classes of bugs; introduce by triggers |

**Related:** ADR-004, [ADR-018](KNOWLEDGE_BASE.md#adr-018-serve-scale--full-load-abc-postponed-v031-19), US-1.2, [CONFIG.md](CONFIG.md) (`index.incremental`).

---

### OQ-5: How to resolve references and calls in code? ✅

**Decision:** in stages, without a "mini-compiler" in v0.1.

| Stage | Approach |
|------|--------|
| v0.1 | **tree-sitter** + simple resolution of `mod` / `use` / imports within a crate |
| v0.1.1 | If call precision < ~80% on test repos — add **rust-analyzer** (subprocess or crate) |
| v0.2 (TS/JS) | tree-sitter: relative IMPORTS, direct CALLS (see `typescript-core` #4) |
| v0.3.1 (TS/JS) | heuristics **without tsc**: unique method CALLS (#8), tsconfig `paths` (#9), bare IMPORTS `pkg:name` (#10); #17 closed without code |
| v0.3.1 (index) | incremental = hash + transitive CALLS/IMPORTS (#15); we do **not** do semantic invalidation without a compiler (#18) |
| v0.4+ | **tsc** / language service — optional, if unique-name is not enough on a live repo; SCIP; semantic invalidation at the same time |

For the MVP, 80–90% precision is enough; dynamic calls and macros are marked with low `confidence`. v0.3.1: fixtures/goldens closed with heuristics #8–#10, no tsc in this phase. Semantic invalidation — [N-11](#n-11-semantic-invalidation---v031-18).

---

### OQ-6: IR schema — strict types or flexible JSON? ✅

**Decision:** **strict core + flexible metadata**.

- Node and edge types — enum in Rust (type safety, validation).
- `metadata: JSON` field — for framework specifics (React component props, Axum route path, etc.).

This makes it easier to add React/Axum without rewriting the core.

---

### OQ-7: Multiple repositories / microservices ✅

**Decision:** postpone until **v0.3+**.

- v0.1–v0.2: **one graph = one repository** (a monorepo inside — one graph).
- v0.3: `graph-ai.yaml` config with several roots and rules for links between repos (for example, a Kafka topic by name).

---

## System graph extractors

### OQ-8: First vertical slice — which stack? ✅

**Decision:** start with a **Rust backend**, the frontend is the next step.

**v0.2 vertical slice (data + TS):**
- **PostgreSQL** — migrations + pg-queries
- **MongoDB** — mongodb-queries
- **`.env` / `process.env`**

**v0.3 (full-stack):**
- **React**, **Express**, **NestJS**, **GraphQL**
- Chain UI → REST/GraphQL → code → PG/Mongo

~~Express/Prisma — not a priority~~ → **Updated:** Express + NestJS + GraphQL — v0.3; Prisma/TypeORM — **v0.4+**.

---

### OQ-9: How to link code to the DB (READS/WRITES)? ✅

**Decision:** heuristics + low confidence at the start.

1. **SQL migrations** — PostgreSQL tables and columns (high confidence).
2. **SQL strings** — `pool.query`, pg driver (medium confidence).
3. **MongoDB** — collection literals, mongoose (medium confidence).
4. ~~**Prisma/TypeORM**~~ — **v0.4+**, not in the v0.2–v0.3 scope.

Never return a "complete list" without marking `partial: true`.

---

### OQ-10: Kafka / queues ✅

**Decision:** **v0.3**.

- First: search for string literals with topic names + config files.
- Later: Avro/Protobuf schemas (you have experience with Avro).

---

### OQ-11: Terraform / Kubernetes ✅

**Decision:** **v0.3**, minimal scope.

- We parse **resource and service names** from YAML/HCL, not the full TF graph.
- Link to code — by naming conventions and labels.

---

## Agent & MCP interface

### OQ-12: Many small MCP tools or few high-level ones? ✅

**Decision:** **both levels**.

- **v0.1:** low-level — `find`, `callers`, `callees`, `references`, `neighbors`, `stats`.
- **v0.2:** high-level — `get_context(query)` or `blast_radius(node)`.

The agent composes simple tools itself; complex scenarios — in one call.

---

### OQ-13: Response format for the LLM ✅

**Decision:**

| Parameter | Value |
|----------|----------|
| Format | JSON |
| Code snippets | **No** by default — only `path`, `span`, `name`, `kind`. The agent opens the file itself. |
| Result limit | **50** nodes by default, `limit` parameter in the tool |
| GraphML | Not in the MVP |

Fewer tokens, less duplication with what the agent would read anyway.

---

### OQ-14: Embeddings — built-in or external? ✅

**Decision:** **not in the core**, postpone until v0.3.

- v0.1–v0.2: graph-ai only builds and traverses the graph.
- Semantic search — via Cursor / Continue / an external vector store.
- v0.3: optional plugin (Ollama / OpenAI API) for `semantic_find`.

---

## Quality & trust

### OQ-15: How to show uncertainty to the agent? ✅

**Decision:** three mechanisms from v0.1 (confidence — from v0.2 for the system graph):

1. **`confidence`** on every edge (0.0–1.0).
2. **`partial: true`** — if the result is truncated by `limit` or there are gaps.
3. **`provenance`** — `{ extractor, file, line, rule_version }` — where the relation came from.

A separate `verify_edge` tool — v0.2 (the agent asks to re-read the source by span).

---

### OQ-16: How to test precision? ✅

**Decision:**

1. **Synthetic demo repo** in the graph-ai repository — a golden graph with known edges, run in CI.
2. **1–2 small OSS Rust projects** — manual labeling of a subset (50–100 edges) for callers/callees.
3. Release metric: **precision ≥ 80%** on callers for the Rust adapter.

We do not measure user satisfaction formally at the start.

---

### OQ-17: Blast radius was wrong — who is to blame? ✅

**Decision:** **advisory mode only** (a "hint" mode, not a "guarantee").

- The tool **never** writes "safe to delete" / "safe to drop".
- Always: "possibly affected N nodes", confidence, `partial`.
- In the README and the MCP schema — an explicit disclaimer.
- CI mode (`--check`) — for extractor regressions, not for prod decisions.

---

## Execution

### OQ-18: Realistic timeline for a single developer? ✅

**Decision** (taking into account LLM help in Cursor, but manual work on resolution):

| Version | Timeline (main work) | Timeline (evenings/weekends) |
|--------|------------------------|-------------------------|
| v0.1 Rust + MCP | 4–6 weeks | 8–10 weeks |
| v0.2 TS/JS + vertical slice + React (basic) | +4–6 weeks | +8 weeks |
| v0.3 embeddings, Kafka, CI | +6–8 weeks | +12 weeks |

Spike (3–5 days): tree-sitter + index + find — check OQ-5 in practice.

---

### OQ-19: How to use an LLM during development? ✅

**Decision:**

| LLM does | Human does |
|------------|----------------|
| CLI scaffold, clap, SQLite schema, MCP boilerplate | IR design, resolution rules |
| Tests by golden files | Extractors for Axum/React |
| Documentation, README | Debugging false edges |
| Refactoring by patterns | Architectural decisions |

Approach: **test-first** — golden graph JSON on the demo repo, CI fails on a regression.

---

### OQ-20: License ✅

**Decision:** **MIT OR Apache-2.0** (dual license, standard for the Rust ecosystem).

rust-analyzer — Apache/MIT, no conflicts.

---

### OQ-21: How to monetize OSS? ✅

**Decision:** **not deciding now**. Until v0.1 — pure open source.

Options for later: GitHub Sponsors, paid extractors for enterprise stacks, consulting.  
We do not plan open core without traction.

---

## Decision log

| ID | Decision | Date | Why |
|----|---------|------|-------|
| OQ-1 | v0.1 code (Rust) → v0.2 system slice + TS → v0.3 React/Kafka | 2025-06-26 | Do not overload the MVP; GraphLens is a reference, not a goal |
| OQ-2 | Dev + Cursor MCP; author dogfooding; platform later | 2025-06-26 | Focus on real usage |
| OQ-3 | Working name **ctxspan**; repo graph-ai until release | 2025-06-26 | Revision before release |
| N-9 | ctxspan as codename; final naming — pre-release | 2025-06-26 | See NAMING.md |
| OQ-4 | SQLite + petgraph hybrid | 2025-06-26 | Persistence + query speed |
| OQ-5 | tree-sitter v0.1; rust-analyzer v0.1.1 if needed | 2025-06-26 | Balance of speed and quality |
| OQ-6 | Enum kinds + JSON metadata | 2025-06-26 | Extensibility for React/Axum |
| OQ-7 | One repo = one graph until v0.3 | 2025-06-26 | YAGNI |
| OQ-8 | v0.2: Axum+SQLx+PG; v0.3: React | 2025-06-26 | Rust first, React as a framework extractor |
| OQ-9 | SQL migrations + sqlx heuristics, low confidence | 2025-06-26 | No ORM magic at the start |
| OQ-10 | Kafka v0.3, string literals first | 2025-06-26 | — |
| OQ-11 | TF/K8s v0.3, names only | 2025-06-26 | — |
| OQ-12 | Low-level v0.1 + high-level v0.2 | 2025-06-26 | — |
| OQ-13 | JSON, path+span, limit 50, no snippets | 2025-06-26 | Token savings |
| OQ-14 | Embeddings external, v0.3 optional plugin | 2025-06-26 | — |
| OQ-15 | confidence + partial + provenance | 2025-06-26 | Agent trust |
| OQ-16 | Synthetic repo + manual subset benchmark | 2025-06-26 | CI regression |
| OQ-17 | Advisory only, no "safe" wording | 2025-06-26 | Legally and product-wise |
| OQ-18 | 4–6 weeks for v0.1 full-time | 2025-06-26 | More realistic than ChatGPT |
| OQ-19 | LLM boilerplate, human resolution; test-first | 2025-06-26 | — |
| OQ-20 | MIT OR Apache-2.0 | 2025-06-26 | Rust standard |
| OQ-21 | Defer monetization | 2025-06-26 | — |
| N-1 | Demo Kafka and RabbitMQ — **separately**, not in one repo | 2025-06-26 | Different node model, simpler extractors and CI |
| N-2 | React in the demo — only v0.3 | 2025-06-26 | — |
| N-3 | `graph-ai.yaml` config from the very start | 2025-06-26 | Format details — as development goes |
| N-4 | Golden graph: JSON scenario subset in git; SQLite runtime only | 2025-06-26 | Readability + CI; see GOLDEN_GRAPH.md |
| N-7 | MCP: rmcp, stdio | 2025-06-26 | Official SDK; see V0.1.md |
| N-8 | Dogfooding OSS: mini-redis; CI fixture rust-mini | 2025-06-26 | See V0.1.md |
| OQ-22 | Full load; do not write A/B/C — thresholds not met | 2026-08-28 | ✅ v0.3.1 #19; reopen when dogfood crosses A/B/C |
| N-9 | MCP agent UX post-v0.1 (prompts, resources, …) | 2026-07-29 | Postponed; see section N-9 |
| N-10 | CALLS: `drop()` → false `Drop::drop` | 2026-07-29 | ✅ v0.3.1 #5; simple-name not on `impl` fn |
| N-11 | No semantic invalidation without a compiler | 2026-08-28 | ✅ v0.3.1 #18; hash + #15; v0.4+ with rust-analyzer/tsc |
| OQ-23 | Nest path: A skip `/` + B same-file const; C unique enum/object in the index | 2026-08-28 | ✅ v0.3.2 #2–#4 + follow-up unique `ApiPath.x` |
| OQ-24 | http-client orval `{url,method}` + static template; lola CALLS→route 35 | 2026-08-28 | ✅ v0.3.2 #5+#7 |
| OQ-25 | `find`: exact name / `%#Name` / `%.name` / `%::name`; `SignIn` ≠ `SignInUp` by design | 2026-08-28 | ✅ v0.3.2 #8 without code; a substring would blow up short names |

---

## New questions (session 2)

### N-4: Golden graph format — ✅

**Decision:** **JSON in git** (a subset of nodes/edges per scenario) + **SQLite only as working storage** after `index`. We do **not** use an SQLite dump in git.

**Details:** [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)

**Briefly:**
- one JSON = one checkable scenario (20–50 edges, not the whole repo graph);
- CI: `graph-ai check golden/....json` compares SQLite with the golden graph;
- by default extra nodes/edges in the graph are **not** an error (`allow_extra_*: true`);
- the golden graph defines the minimum of "what must be there", not full equality.

**Rejected:** an SQLite dump as the golden graph — bad diff in a PR, inconvenient to edit by hand.

---

### N-5: Demo repository — ⏸ postponed

It is too early to design the demo. We will come back after v0.1 or before v0.2.

---

### N-6: MCP tools specification — ⏸ partially closed

The v0.1 API is fixed (6 tools, JSON like the CLI). Hints for the agent — task **10b** in [STATUS.md](STATUS.md).  
UX extensions — [N-9](#n-9-mcp-agent-ux-post-v01---postponed).

---

### N-9: MCP agent UX (post-v0.1) — ⏸ postponed

Not part of v0.1; do not forget before/after dogfooding:

| Idea | Why |
|------|-------|
| **MCP prompts** | Ready-made scenarios ("impact analysis", "find entrypoints") |
| **MCP resources** | Return graph fragments / summaries without a tool call |
| **User Rules (global)** | A hint in Cursor settings for all repos with ctxspan |
| **`index` / `check` as MCP tools** | Index and golden from the agent without a shell |
| **Config auto-discovery** | Walk up from `cwd` or the `CTXSPAN_CONFIG` env var (work around the Cursor `cwd` bug) |
| **`stats` index age** | ✅ v0.3.1 #22: `indexed_at` + `index_age_seconds` |
| **`callers`/`callees` + confidence** | ✅ v0.3.1 #22: `confidence` on every caller/callee (CALLS) |
| **`find`: Type.method vs free fn** | ✅ v0.3.1 #22: `fn_role` `method` / `free` |

Related: [CONFIG.md](CONFIG.md) § MCP, [OQ-22](OPEN_QUESTIONS.md#oq-22-scaling-serve--full-load-vs-lazy-graph--v031-19) (closed / postponed, v0.3.1 #19).

---

### N-10: CALLS — `drop()` falsely matches `Drop::drop` — ✅ v0.3.1 #5

**Found:** dogfooding [mini-redis](https://github.com/tokio-rs/mini-redis) (2026-07-29).

**Symptom:** the call `drop(state)` (`std::mem::drop`) resolved to `fn:…::drop` from `impl Drop for …` in the same module (`db::set`, `db::shutdown_purge_task`).

**Decision:** exclude `fn` from `impl_item` as targets of simple-name CALLS. The `fn` node stays in the graph (`find drop` is fine). No unique import → no edge (prelude `drop` is external). A free `fn drop()` in the same module and path calls (`std::mem::drop`, `crate::foo`) are unchanged.

Id of an impl method: `Type.method` (#6). Method / UFCS CALLS — unique-name (#7).

Rejected: a whitelist of std intrinsics; rust-analyzer ([OQ-5](#oq-5-how-to-resolve-references-and-calls-in-code-)).

---

### N-11: Semantic invalidation — ✅ v0.3.1 #18

**Context:** v0.2 #1.1 — 1-hop CALLS/IMPORTS; v0.3.1 #15 — transitively to a fixpoint. A gap remained: a change of **signature/type without a rename** does not change the node id and may not affect the hash of callers, but unique-name CALLS / types could become stale.

**Decision:** in v0.3.1 we **do not** do it. Incremental stays BLAKE3 hash + edge-hop CALLS/IMPORTS (#15). Without rust-analyzer / tsc there are no signatures in the graph — there is nothing to build semantic invalidation from.

**Postponed / not doing without a compiler.** We will come back in v0.4+, together with the language service, if hash + hop is not enough on a live repo.

**Did not do:** rust-analyzer, tsc, storing signatures in SQLite.

**Related:** [ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-postponed-v031-18), [OQ-5](#oq-5-how-to-resolve-references-and-calls-in-code-), [V0.3.1.md](V0.3.1.md) #18.

---

### OQ-23: Nest `@Controller` / `@Get` / `@Post` — path is not a string literal ✅ v0.3.2 #2–#4

**Context:** dogfood [twentyhq/twenty](https://github.com/twentyhq/twenty) (2026-08-28). `route-to-data GET /` and one `route:POST /` with a bunch of HANDLES (unsubscribe + google/microsoft webhooks + SES). This is **not** "an empty `@Controller()` at runtime glues different URLs".

In the Twenty code the path is a template / import, the extractor took only a string literal (`decorator_call` → `string_literal_text`); otherwise `arg = None` → `unwrap_or_default()` → `join_http_path` yields `/`:

```ts
import { ApiPath } from 'twenty-shared/types';
@Controller(`${ApiPath.Emailing}/unsubscribe`)
@Post(`${ApiPath.Webhooks}/google/messaging`)
@Controller(ApiPath.Webhooks)
```

Real URLs like `/emailing/unsubscribe` and `/webhooks/google/messaging` did not get into the graph. Several such handlers became one node `route:POST /` — `route_to_data` lied.

**engine/ and GraphQL on Twenty — not this OQ.** Few HTTP `route`s in the slice: we cut out `engine/` (REST metadata lives there) and the product is GraphQL-first. The killer on such a repo is `route_to_data gql:Query.*` ([V0.3.2.md](V0.3.2.md) #9), not `GET /`.

**Decision:**

| Option | Essence | Result |
|---------|------|------|
| **A** | Do not emit `route` if the path is not parsed (no fallback to `/`) | ✅ v0.3.2 #2 code: `PathArg::Unresolved` → skip; `@Post()` without an arg → `/` |
| **B** | same-file `const` / template from literals (like #12) | ✅ v0.3.2 #3 code: `const PATH = '/foo'`, `` `${prefix}/x` ``, `` `/static` `` |
| **C** | import `ApiPath.Webhooks` + concat | ✅ unique `enum` / const object **in indexed files** (follow-up after #4); without tsc |

#### C — spike 2026-08-28 (`/tmp/ctxspan-oss-twenty`)

Twenty is **not** a same-file const (#3). It is a **package** enum:

- spec: `import { ApiPath } from 'twenty-shared/types'` (`workspace:*`, not `./`);
- AST: `member_expression` `ApiPath.Webhooks` in a template / as an arg / in `@Controller([…, …])`;
- definition: `packages/twenty-shared/src/types/ApiPath.ts` — `export enum ApiPath { Webhooks = 'webhooks', Emailing = 'emailing', … }`;
- `package.json` `exports["./types"]` → **`dist/`**, not source;
- the sparse dogfood (`twenty-server` + `twenty-front`) **does not** contain `packages/twenty-shared`.

#3 `lookup_same_file_string` sees only a same-file ident with a **string literal**. Follow-up: unique `(Type, member)` from `export enum ApiPath { Webhooks = 'webhooks' }` and `const ApiPath = { Webhooks: 'webhooks' }` across the **whole index** — `` `${ApiPath.Webhooks}/google` `` is emitted. Two different literals for the same key → Unresolved (no `/`). Sparse Twenty without `packages/twenty-shared` is still 0 REST: the enum source is not in the tree.

**Did not do:** tsc, `node_modules` / `exports` → `dist/`, parsing the import specifier.

**Not in OQ-23:** MCP multi-root, the full Twenty `engine/`, Prisma/Kafka.

**Related:** [V0.3.2.md](V0.3.2.md) #2–#4, [EXTRACTORS.md](EXTRACTORS.md) nestjs-routes, v0.3.1 #12 / #17, Twenty in [STATUS.md](STATUS.md).

---

### OQ-24: http-client — orval / `{ url, method }` + static template ✅ v0.3.2 #5+#7

**Context:** dogfood **lola-front** (2026-08-28). `route` 66, `component` 244, **CALLS → route = 0**. The UI talks to the API through orval (react-query + `apiClient` mutator), not through `fetch('/path')` / `axios.get('/path')`.

In the generated code the path **is already a literal** (sometimes a template without interpolation):

```ts
apiClient<Dto>({ url: `/api/broadcasts/active`, method: 'GET', params, signal });
```

http-client sees only `fetch(literal)` and `axios.get/post/…(literal)`. Object-form and `` `/api/…` `` without `${}` — skipped. This is not "OpenAPI-only without sources" (v0.4): the files are in the repo.

Lola `fetch(\`\${baseUrl}\${PATH}\`)` (telemetry) — still out of scope (two idents).

**Decision:** ✅ v0.3.2 #5+#7. Code: object `{ url, method }` + static template. Live lola-front: **CALLS→route = 35** (was 0). An interpolated template is still skipped.

**Related:** [V0.3.2.md](V0.3.2.md) #5/#7, v0.3 http-client.

---

### OQ-25: `find` — substring (`SignIn` vs `SignInUp`) ✅ v0.3.2 #8

**Context:** Twenty `find SignIn` → 0, the node is `SignInUp`. Now: exact name / `%#Name` / `%.name` / `%::name` (v0.3.1 #2).

**Decision:** closed without code (by design). `find` stays: exact name / `%#Name` / `%.name` / `%::name` (v0.3.1 #2). `SignIn` does not match `SignInUp` — intentionally: precision; a substring would blow up the output on short names (`id`, `User`, `get`).

**Did not do:** `LIKE %name%` / contains.

**Related:** [V0.3.2.md](V0.3.2.md) #8, v0.3.1 #2, [NODE_IDS.md](NODE_IDS.md) § Search and MCP.
