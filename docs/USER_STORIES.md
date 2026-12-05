# User stories — ctxspan

> Commands in the text are `ctxspan`. The graph lives in `.ctxspan/`. The repository is still named graph-ai.
> US-6 (embeddings, `get_context`) is deferred: it is not in the code. US-7.3 — the page exists, the command is `ctxspan visualize`.

Format: **As** \<role\>, **I want** \<action\>, **so that** \<outcome\>.

Priority: **P0** (v0.1) · **P1** (v0.2) · **P2** (v0.3+) · **P3** (future)

---

## Roles (personas)

| Role | Who it is | Why ctxspan is needed |
|------|-----------|-----------------------|
| **Agent** | An LLM via MCP (Cursor, Claude Code, etc.) | The main "user": asks questions about the graph instead of grepping |
| **Developer** | A human | Runs the CLI, looks at the graph, connects MCP to Cursor |
| **Maintainer** | The one who develops ctxspan | Writes extractors, tests, CI |
| **Platform engineer** | DevOps / infra | Cares about blast radius: what breaks when the DB, an env var, or a topic changes |

---

## Epic 1: Indexing and storage

### US-1.1 Index a repository (P0)

**As** a developer, **I want** to run `ctxspan index /path/to/repo`, **so that** a graph is built from the codebase.

**Acceptance criteria:**
- Respects `.gitignore` and its own exclusion patterns
- Stores the graph in `.ctxspan/` (or the path from the config)
- Prints a summary: files, nodes, edges, time
- On a fatal error — a non-zero exit code

---

### US-1.2 Incremental re-indexing (P1)

**As** a developer, **I want** repeated `index` runs to leave unchanged files alone (by content hash), **so that** iteration is fast.

**Criteria:**
- A second run on an unchanged repo — < 5% of the first run's time
- `ctxspan index --force` — a full rebuild

On tiny fixtures (rust-mini / data-slice) **5% wall-clock is unreachable**: the skip alone is already 1–4 ms (discover+hash+sqlite), process startup ~3–4 ms. Skip without extractors. Measurement: [STATUS.md](STATUS.md) v0.3.1 #16. `--force` ✅.

---

### US-1.3 Monorepo with several roots (P2)

**As** a developer in a monorepo, **I want** to specify several roots with package boundaries, **so that** I see dependencies between packages but can filter queries.

---

## Epic 2: Querying the code graph (CLI)

### US-2.1 Find a symbol (P0)

**As** a developer, **I want** `ctxspan find create_user`, **so that** I quickly find a definition across the whole repo.

---

### US-2.2 Callers / callees (P0)

**As** a developer, **I want** `ctxspan callers process_order` and `ctxspan callees process_order`, **so that** I understand the call chain without grep.

*Callers* — who calls the function. *Callees* — whom it calls.

---

### US-2.3 References (P0)

**As** a developer, **I want** every place where a symbol is used, **so that** I can estimate the scope of a refactor.

---

### US-2.4 Graph statistics (P0)

**As** a developer, **I want** `ctxspan stats`, **so that** I can make sure indexing went fine (number of nodes by type).

---

## Epic 3: MCP server (agent integration)

### US-3.1 Start MCP (P0)

**As** a developer, **I want** `ctxspan serve`, **so that** Cursor can reach the graph via MCP.

**Criteria:**
- stdio transport
- Tools are described in the MCP schema
- JSON response, no more than 50 nodes by default

---

### US-3.2 The agent asks for callers (P0)

**As** an agent, **I want** to call `callers(symbol)` via MCP, **so that** I can answer "who calls X?" without reading thousands of lines.

---

### US-3.3 The agent expands context (P0)

**As** an agent, **I want** `neighbors(node, depth=2)`, **so that** I get the related subgraph before opening files.

---

### US-3.4 The agent sees confidence and provenance (P1)

**As** an agent, **I want** to see `confidence` and `provenance` on edges, **so that** I warn the user when a relation is unreliable.

---

## Epic 4: Language support

### US-4.1 Rust: symbols and imports (P0)

**As** a Rust developer, **I want** functions, structs, traits, impls, mods and uses indexed, **so that** Rust navigation works out of the box.

---

### US-4.2 Rust: best-effort call graph (P0)

**As** an agent, **I want** CALLS edges for direct function calls, **so that** I can build chains.

*MVP limitation:* macros, trait objects, dynamic dispatch — skipped or low confidence.

---

### US-4.3 JavaScript / TypeScript (P1)

**As** a TS developer, **I want** imports, functions and classes indexed, **so that** full-stack repos are covered.

---

### US-4.4 React: components and hooks (P2)

**As** a React developer, **I want** to see components, their imports, hook usage and the "parent → child" tree in the graph, **so that** the agent understands the UI structure without reading every `.tsx`.

**Sources:** tree-sitter TSX/JSX, heuristics on `export function`, `useXxx`, JSX tags.

---

### US-4.5 A plugin per language (P2)

**As** a maintainer, **I want** a `LanguageAdapter` trait and separate crates per language, **so that** the community can add languages without editing core.

---

## Epic 5: System knowledge graph

### US-5.1 HTTP route → handler (P1)

**As** a platform engineer, **I want** the relation "POST /users → handler function", **so that** I can trace the API down to the code.

**v0.2:** Axum. **v0.3:** Express and NestJS ([V0.3.md](V0.3.md)). Fastify — v0.4+.

---

### US-5.2 SQL schema from migrations (P1)

**As** a developer, **I want** tables and columns from migration files in the graph, **so that** the data model is visible to the agent.

---

### US-5.3 Code ↔ database (P1)

**As** an agent, **I want** READS/WRITES edges between functions and tables, **so that** I can answer "which code touches users?".

Via sqlx / SQL string heuristics; confidence is mandatory.

---

### US-5.4 Environment variables (P1)

**As** a platform engineer, **I want** an env var linked to the code that reads it, **so that** I understand the consequences of a config change.

---

### US-5.5 Blast radius (P1) — the key story

**As** a developer, **I want** `ctxspan blast-radius users.user_id`, **so that** I see the endpoints, services and topics that **may** suffer from dropping the column.

**Criteria:**
- A subgraph with node kinds
- confidence on edges
- Works on the demo repo in the graph-ai repository
- Never says "safe" — only "possibly affected"

---

### US-5.6 React page → API (P2)

**As** a developer, **I want** the relation "component calls GET /api/users" with the backend route, **so that** the agent sees the full-stack chain.

**Sources:** fetch/axios URLs, OpenAPI, base URL constants.

---

### US-5.7 Kafka / queues (P2)

**As** a platform engineer, **I want** topics with producers/consumers in the code, **so that** I can trace the event flow.

---

### US-5.8 ClickHouse (P2)

**As** a developer, **I want** tables and materialized views with their dependencies, **so that** I see the impact on analytics.

---

## Epic 6: Hybrid search (graph + embeddings)

### US-6.1 Semantic search over symbols (P2)

**As** an agent, **I want** to search for "JWT authorization" without an exact function name, **so that** I find the relevant code.

*Implementation: v0.4+; in v0.1–v0.3 we rely on Cursor.*

---

### US-6.2 One tool: search → expand → files (P2)

**As** an agent, **I want** `get_context(query)`, **so that** I get a ready list of files in one call.

---

## Epic 7: Developer experience (DX)

### US-7.1 Quick start (P0)

**As** a developer, **I want** to do it in 5 minutes: install → `index .` → `serve`, **so that** I can try it with Cursor right away.

---

### US-7.2 A ready MCP config for Cursor (P0)

**As** a developer, **I want** to copy a snippet from the README into Cursor settings, **so that** the tools are picked up without a hassle.

---

### US-7.3 Viewing the graph (P3)

**As** a developer, **I want** `ctxspan visualize` (a local web page), **so that** I can debug false relations from extractors.

The page exists. The `ctxspan visualize` command opens an already built `.ctxspan/graph.db` in the browser; `--no-open` leaves only the URL.

---

### US-7.4 CI (P2)

**As** a maintainer, **I want** `ctxspan index --check` in CI, **so that** extractor regressions break the build.

---

## Epic 8: Quality and trust

### US-8.1 Benchmark (P1)

**As** a maintainer, **I want** a reference demo repo with an expected graph, **so that** I can measure precision/recall on every release.

---

### US-8.2 The partial flag (P1)

**As** an agent, **I want** `partial: true` when the result is truncated or incomplete, **so that** I do not pass off completeness as a guarantee.

---

## Implementation order

```
v0.1  US-1.1, US-2.*, US-3.1–3.3, US-4.1–4.2, US-7.1–7.2
v0.2  US-1.2, US-3.4, US-4.3, US-5.1–5.5, US-8.1–8.2
v0.3  US-4.4, US-5.1 (Express/NestJS), US-5.6
v0.4+ US-4.5, US-5.7–5.8, US-6.*, US-7.4 (the CI golden already exists as `ctxspan check`)
```
