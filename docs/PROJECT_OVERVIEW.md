# ctxspan project overview

> A complete description of the project for people who are not familiar with the development details but need to understand what it is, why it is needed, what advantages it offers and how it will work.
>
> **Product working name:** ctxspan. **GitHub repository:** graph-ai. **Status:** v0.10.3 + product-review fixes P-18…P-36, P-37 (GraphQL root operations), ADR-035/P-38 (field-level `gql` + CRUD→collection) and the route-extraction quality pass (working tree) — the impact vertical (`impact` CLI/MCP, `explain`, `setup` multi-host + `doctor`, demo, severity/`--fail-on`, field-level Prisma/TypeORM) per [PRODUCT_BACKLOG.md](PRODUCT_BACKLOG.md); v0.9.6 — `boundaries` pagination, v0.9.5 — usage reports v1–v6 for dmp-backend ([STATUS.md](STATUS.md)). v0.8 is closed — live large stacks ([V0.8.md](V0.8.md)). v0.7 is closed — **ready for production**.

---

## 1. Summary

**ctxspan** is a tool that automatically analyzes a software project (a source code repository) and builds a **knowledge graph**: a map of the links between functions, API endpoints, database tables, message queues, env vars and other elements of the system.

The graph is served to **AI agents** — programs like Cursor, Claude Code and similar tools — over the standard **MCP** protocol (Model Context Protocol). The agent asks a structured question ("who calls this function?", "what is affected if a database column is dropped?") and gets a short JSON answer instead of paging through dozens of files with a text search.

**Key idea:** most existing tools answer the question "who calls this function?". ctxspan also wants to answer another one: **"what may break if a database column, an env var or a Kafka topic changes?"**

**Positioning:** ctxspan is not an IDE replacement and not a Cursor competitor. It is an additional layer that gives the agent **system links** on top of the code: HTTP route → handler → table → queue → another service.

---

## 2. Context: why it is needed

### 2.1. How AI agents work with code today

When a developer asks an AI assistant to make sense of a large project, the agent usually acts like this:

1. Searches for text across the whole repository (grep, ripgrep).
2. Opens the files it finds.
3. Searches again, opens files again.
4. Tries to reconstruct the chain of links by hand.

On a repository of about **15,000 files and 3 million lines of code**, this approach:

- **burns context** — the model has a limited "memory budget" per request;
- **produces noise** — a text search finds matches but does not tell a "function call" from a "mention in a comment";
- **does not see the system as a whole** — the link between an HTTP endpoint and a PostgreSQL table is not always obvious in the code, even to a human.

### 2.2. What already exists on the market and what is missing

| Approach | Strengths | Weaknesses |
|--------|-----------------|----------------|
| **Text search** (grep) | Fast, simple | No understanding of structure, many irrelevant results |
| **Semantic search** (embeddings, RAG) | Finds code "by meaning" ("where is JWT auth?") | Poor at showing dependency chains |
| **Code graph** (GraphLens, codegraph and others) | Shows who calls whom | Sees only code; does not link to the database, queues, env |
| **Manual documentation** (C4, Backstage) | Rich business semantics | Goes stale quickly, needs manual upkeep |

**The gap ctxspan fills:** few open source tools **automatically** link elements of different system layers into one chain:

```
POST /users → create_user() function → users table → user.created topic → email service → …
```

The same chain in English: POST /users → the `create_user()` function → the `users` table → the `user.created` topic → the email service → …

### 2.3. When the graph is actually useful

| Project size | Value |
|----------------|--------|
| Less than ~30,000 lines | Low — reading the code directly is simpler |
| 100,000–500,000 lines | Noticeable — "who calls it?", "can it be deleted?", dependencies |
| Monorepo (backend + frontend + shared) | High — especially for cross-language and cross-service links |

---

## 3. What ctxspan is

### 3.1. Definition

**ctxspan** is:

- a **CLI utility** (command line) written in Rust and installed with one command;
- an **MCP server** that connects to Cursor and other agents;
- an **indexer** that scans the repository and stores the graph in a local SQLite database (`.ctxspan/graph.db`).

The name stands for **context span** — "a short span of context": the agent gets not the whole repository but only the needed fragment of the graph (dozens of nodes instead of thousands of lines of code).

### 3.2. What ctxspan is not

| | Typical code graph | ctxspan (target state) |
|---|-------------------|----------------------------|
| **Scope** | Source code only | Code + infrastructure (API, database, queues, env) |
| **Role** | A standalone indexer | A layer on top of Cursor, not an IDE replacement |
| **Storage** | Often Neo4j (a separate server) | SQLite in `.ctxspan/graph.db` |
| **Languages at the start** | Many at once | Step by step: Rust → TypeScript → React |
| **Semantic search** | Sometimes built in | Delegated to Cursor; the graph complements, does not replace |

### 3.3. Where the idea came from

1. The [GraphLens](https://github.com/Neko1313/graphlens) project was studied — a code dependency graph + MCP for LLMs.
2. Conclusion: the idea of **graph + MCP + context savings** is right, but there is no need to clone GraphLens — about 80% of its code goes into supporting many languages, Neo4j and visualization.
3. Next step: not just a **code graph** but a **graph of the whole system** — links between code, API, database, queues and configuration.
4. The project took shape as **ctxspan**.

GraphLens is used as an **architectural reference**, not as a goal to "do the same thing".

---

## 4. Who this product is for

### 4.1. Target users (in priority order)

1. **A developer with an AI agent** (Cursor, Claude Code, etc.) — connects the MCP and asks questions about the code and the system without manual grep across the whole repository.

2. **The project author and team** — use the tool on their own projects every day (dogfooding: applying the product to themselves, not only selling it to others).

3. **A platform engineer** (since v0.2) — cares about the "blast radius": what breaks if a database schema, an env var or a queue topic changes.

**Not the target audience in the first versions:** enterprise sales, SDKs for agent vendors.

### 4.2. Typical questions the product should answer

**Code level (v0.1):**
- Who calls this function?
- What does this function call?
- Where else is this type used?
- Can this struct be safely deleted?

**System level (v0.2+):**
- What breaks if the `user_id` column is dropped from the `users` table?
- Which code reads the `JWT_SECRET` env var?
- Where does the `POST /users` request go — all the way to the database and the queue?
- Who publishes to the `user.created` Kafka topic?
- Who listens to the `email.send` RabbitMQ queue?

**Full-stack level (v0.3):**
- What happens when the Submit button is clicked on the registration form — from the React component to the database?

---

## 5. How it works

### 5.1. Overall scheme

```
Code repository
        ↓
   Indexing (ctxspan index)
        ↓
   Parsers and extractors
        ↓
   Graph (nodes + edges)
        ↓
   SQLite (.ctxspan/graph.db)
        ↓
   MCP server (ctxspan serve)
        ↓
   The AI agent in Cursor asks a question
        ↓
   A short JSON answer (up to 50 nodes)
        ↓
   The agent opens only the files it needs
```

The same flow in English: repository with code → indexing (`ctxspan index`) → parsers and extractors → graph (nodes + edges) → SQLite (`.ctxspan/graph.db`) → MCP server (`ctxspan serve`) → the AI agent in Cursor asks a question → a short JSON answer (up to 50 nodes) → the agent opens only the needed files.

### 5.2. Basic concepts

**Node** — one entity in the graph: a function, a file, a database table, an HTTP route, a Kafka topic, a React component, an env var.

**Edge** — a link between nodes: "calls", "reads from a table", "handles an HTTP request", "publishes to a queue".

**Extractor** — a module that automatically finds nodes and edges in source code or configuration files. For example, the Axum extractor finds the link between the `POST /users` route and the handler function.

**Confidence** — a number from 0.0 to 1.0 showing how reliably the link was established. If the link was found heuristically (not explicitly), confidence is lower.

**Provenance** — where the link came from: file, line, extractor name. It is needed for debugging and so the agent can verify the result.

**Advisory mode** — the tool does not guarantee completeness and never says "safe to delete". It says "possibly affected: N nodes" and shows the confidence level.

### 5.3. Architecture layers

Each layer adds data on top of the previous one:

| Layer | Name | What it adds | When |
|------|----------|----------|-------|
| L0 | Syntax | Symbols, imports, positions in the file (via tree-sitter) | v0.1 |
| L1 | Semantics | Reference resolution, call graph | v0.1 |
| L2 | Frameworks | Express, NestJS, GraphQL, React | v0.3 |
| L3 | Platform | PostgreSQL, MongoDB, env | v0.2–v0.3 |
| L4 | Runtime | Traces, metrics | future |

### 5.4. Node types (target set)

**Code:** File, Module, Function, Method, Class, Interface, Trait, Type, Const, Macro

**Frontend:** ReactComponent, Hook, Route (client-side)

**API:** HttpRoute, GrpcService, GraphQLOperation, OpenAPISpec

**Data:** SqlTable, SqlColumn, Migration, ClickHouseTable, MaterializedView

**Messaging:** KafkaTopic, RabbitMQQueue, RabbitMQExchange, EventType

**Config:** EnvVar, FeatureFlag, ConfigKey

**Infrastructure:** DockerService, K8sDeployment, TerraformResource

### 5.5. Edge types (target set)

**Inside code:** IMPORTS, CALLS, REFERENCES, IMPLEMENTS, EXTENDS, DEFINES

**Between domains:** HANDLES (route → handler), READS, WRITES, PUBLISHES, CONSUMES, RENDERS (component → child), USES_HOOK

### 5.6. Example answer to the agent

Query: "Who calls the `process_order` function?"

```json
{
  "symbol": "process_order",
  "callers": [
    { "name": "checkout", "path": "src/api/checkout.rs", "line": 88, "confidence": 0.95 },
    { "name": "retry_order", "path": "src/jobs/retry.rs", "line": 34, "confidence": 0.92 }
  ],
  "partial": false
}
```

The agent opens 2 files instead of searching the whole repository.

### 5.7. Example system query (v0.2)

The query "what may break if a database column, an env var or a Kafka topic changes?" is the key ctxspan scenario. Detailed examples of the graph, the link chains and the answer format are in sections [5.13](#513-examples-what-the-graph-looks-like), [5.14](#514-how-the-system-chain-is-built) and [5.15](#515-blast-radius-how-the-answer-is-formed).

### 5.8. Recommended pipeline for the user

ctxspan does not replace Cursor; it works alongside it:

1. **Cursor** — semantic search across the repository (embeddings in the IDE).
2. **ctxspan MCP** — callers, neighbors, blast_radius (structural links).
3. **The agent** — opens only the needed files by `path` and `line`.

For v0.1, steps 2–3 are enough on Rust code.

### 5.9. CLI commands

| Command | Purpose |
|---------|------------|
| `ctxspan index [PATH]` | Scan the repository, build the graph |
| `ctxspan find NAME` | Find a symbol by name |
| `ctxspan callers NAME` | Who calls a function |
| `ctxspan callees NAME` | What a function calls |
| `ctxspan references NAME` | All uses of a symbol |
| `ctxspan stats` | Node and edge statistics and the index age |
| `ctxspan blast-radius NODE` | What a change may touch |
| `ctxspan impact [PATH...]` | Changed files (or `--since`/`--staged`/`--working-tree`/`--stdin`) → possibly affected route/table/column/env/topic with severity; `--format text\|json\|markdown`, `--fail-on GATE` (exit 3) |
| `ctxspan route-to-data ROUTE` | Route or GraphQL operation → data |
| `ctxspan env-usage NAME` | Who reads an env var (name, not value) |
| `ctxspan coverage` | Holes: a route without HANDLES, a table without READS/WRITES |
| `ctxspan shared NAME` | One topic/route/env in several graphs |
| `ctxspan boundaries NAME` | IMPORTS across a pkg/crate/mod boundary |
| `ctxspan span --text TEXT` | Package from anchors in the text. Empty stdout if there are no anchors |
| `ctxspan watch [PATH]` | Incremental indexing when files change |
| `ctxspan visualize [PATH]` | Graph page on `127.0.0.1`; `--no-open` does not open the browser |
| `ctxspan setup` | The binary into PATH; `--host` connects the MCP to OpenCode, Cursor, Claude Code, VS Code/Copilot, Windsurf, Devin (`--project`, `--dry-run`, `--force`, `--print`) |
| `ctxspan doctor` | Read-only check: binary, PATH, home yaml, repo/graph, coverage, IDE configs; `--json`, codes `0/2/1` |
| `ctxspan serve` | MCP server, stdio |
| `ctxspan check FILE.json` | Compare the graph with a golden graph (for CI) |

Configuration is the `ctxspan.yaml` file in the root of the indexed repository.

### 5.10. MCP tools for the agent

**v0.1 — code graph:**

| Tool | What it does |
|------|------------|
| `find` | Find a symbol by name / type / path |
| `callers` | Who calls a function |
| `callees` | What a function calls |
| `references` | All references to a symbol |
| `neighbors` | Neighbors within N hops in the graph |
| `stats` | How many nodes and edges |

**v0.2 — system graph:**

| Tool | What it does |
|------|------------|
| `blast_radius` | What may be affected by a change to a node |
| `route_to_data` | HTTP route or GraphQL → handler → data |
| `env_usage` | Which code reads an env var |
| `coverage` | A route without HANDLES, a table without READS/WRITES, gql without RESOLVES |
| `shared` | One topic, route or env id in several graphs |
| `boundaries` | Who imports a pkg/crate/mod and what it imports |

`get_context` does not exist. The graph does not handle a question without a symbol name, a route, an env var or a path. In OpenCode the package for the model is assembled by the `ctxspan span` CLI, not by the MCP.

### 5.11. Technical stack

| Component | Choice | Why |
|-----------|-------|-------|
| Language | Rust | A single static binary, fast operation, no dependency on Python/Node |
| CLI | clap | The standard for Rust CLIs |
| Parsing | tree-sitter | A universal AST parser for different languages |
| Reference resolution | tree-sitter (v0.1), rust-analyzer when needed | Determining which function is actually called |
| Storage | SQLite + petgraph | SQLite — on-disk persistence; petgraph — fast in-memory traversals |
| MCP | rmcp (the official Rust SDK) | The protocol for connecting to Cursor |
| Freshness | `ctxspan watch` (crate `notify`) | Repeated incremental indexing after edits. Answers older than an hour carry `stale` |
| License | MIT OR Apache-2.0 | The open source standard in the Rust ecosystem |

### 5.12. Design principles

1. **One binary** — `cargo install`, no Python, Neo4j or other external dependencies.
2. **80–90% accuracy is enough** — a perfect compiler is not the goal; gaps are marked with confidence.
3. **MCP-first** — the main interface for agents; the CLI is for debugging.
4. **Plugins** — every language or framework = a separate crate.
5. **Incremental indexing** (v0.2) — recompute only changed files by content hash.
6. **Bounded answers** — by default no more than 50 nodes, to avoid overloading the agent's context.

### 5.13. Examples: what the graph looks like

Below is one conditional service, **user-service** (Rust + Axum + PostgreSQL + Kafka). It is not a real repository but an illustration of what ctxspan will build after indexing in v0.2–v0.3.

#### Graph nodes (fragment)

| Node ID | Type | What it is |
|---------|-----|---------|
| `route:POST /api/users` | HttpRoute | HTTP registration endpoint |
| `route:GET /api/users/{id}` | HttpRoute | Fetching the profile |
| `fn:server::routes::users::create_user` | Function | POST handler |
| `fn:server::routes::users::get_user` | Function | GET handler |
| `fn:server::db::save_user` | Function | Database write |
| `fn:server::events::publish_user_created` | Function | Sending an event |
| `fn:server::workers::analytics_worker` | Function | Background handler |
| `table:public.users` | SqlTable | The users table |
| `column:public.users.user_id` | SqlColumn | The identifier column |
| `column:public.users.email` | SqlColumn | The email column |
| `topic:user.created` | KafkaTopic | The "user created" event topic |
| `env:JWT_SECRET` | EnvVar | The secret for signing tokens |
| `fn:server::auth::verify_token` | Function | JWT verification |

#### Graph edges (fragment)

| From | Edge | To | Where it came from |
|----|-------|---|----------------|
| `route:POST /api/users` | HANDLES | `fn:...::create_user` | axum-routes: `.route("/api/users", post(create_user))` |
| `fn:...::create_user` | CALLS | `fn:...::save_user` | rust-core: function call |
| `fn:...::create_user` | CALLS | `fn:...::publish_user_created` | rust-core |
| `fn:...::save_user` | WRITES | `column:public.users.user_id` | sqlx-queries: `INSERT INTO users (user_id, ...)` |
| `fn:...::save_user` | WRITES | `column:public.users.email` | sqlx-queries |
| `fn:...::get_user` | READS | `column:public.users.user_id` | sqlx-queries: `SELECT user_id FROM users WHERE ...` |
| `fn:...::publish_user_created` | PUBLISHES | `topic:user.created` | kafka: `producer.send("user.created", ...)` |
| `fn:...::analytics_worker` | CONSUMES | `topic:user.created` | kafka: `consumer.subscribe(&["user.created"])` |
| `fn:...::analytics_worker` | READS | `column:public.users.user_id` | sqlx-queries |
| `fn:...::verify_token` | READS | `env:JWT_SECRET` | env-vars: `std::env::var("JWT_SECRET")` |
| `route:GET /api/users/{id}` | HANDLES | `fn:...::get_user` | axum-routes |
| `fn:...::get_user` | CALLS | `fn:...::verify_token` | rust-core |

#### Visualization (simplified)

```mermaid
flowchart LR
  subgraph API
    R1["route:POST /api/users"]
    R2["route:GET /api/users/{id}"]
  end

  subgraph Code
    CU["create_user"]
    GU["get_user"]
    SU["save_user"]
    PU["publish_user_created"]
    AW["analytics_worker"]
    VT["verify_token"]
  end

  subgraph Data
    CID["column:users.user_id"]
    CEM["column:users.email"]
    TBL["table:public.users"]
  end

  subgraph Messaging
    TOP["topic:user.created"]
  end

  subgraph Config
    JWT["env:JWT_SECRET"]
  end

  R1 -->|HANDLES| CU
  R2 -->|HANDLES| GU
  CU -->|CALLS| SU
  CU -->|CALLS| PU
  GU -->|CALLS| VT
  SU -->|WRITES| CID
  SU -->|WRITES| CEM
  GU -->|READS| CID
  PU -->|PUBLISHES| TOP
  AW -->|CONSUMES| TOP
  AW -->|READS| CID
  VT -->|READS| JWT
  TBL --- CID
  TBL --- CEM
```

The graph is stored as a set of "node — edge — node" pairs. Queries (callers, blast_radius, env_usage) are traversals over edges from a given point.

#### Where links come from: code fragments

**HTTP → code** (the `axum-routes` extractor, confidence ~0.95):

```rust
Router::new()
    .route("/api/users", post(create_user))
    .route("/api/users/{id}", get(get_user))
```

→ `HANDLES` edges: `route:POST /api/users` → `create_user`, etc.

**Code → database** (the `sql-migrations` + `sqlx-queries` extractors):

```sql
-- migrations/001_users.sql
CREATE TABLE users (user_id UUID PRIMARY KEY, email TEXT NOT NULL);
```

→ nodes `table:public.users`, `column:public.users.user_id`, `column:public.users.email`.

```rust
sqlx::query!("INSERT INTO users (user_id, email) VALUES ($1, $2)", id, email)
```

→ a `WRITES` edge: `save_user` → `column:public.users.user_id` (confidence ~0.85, SQL string parsing).

**Code → Kafka** (the `kafka` extractor, v0.3):

```rust
producer.send(FutureRecord::to("user.created").payload(&payload), ...);
consumer.subscribe(&["user.created"])?;
```

→ `PUBLISHES`: `publish_user_created` → `topic:user.created`;  
→ `CONSUMES`: `analytics_worker` → `topic:user.created`.

**Code → env** (the `env-vars` extractor, v0.2):

```rust
let secret = std::env::var("JWT_SECRET")?;
```

→ `READS`: `verify_token` → `env:JWT_SECRET` (confidence ~0.95).

Without these automatically found edges the blast radius is impossible: the tool does not "guess" consequences but **walks the already built graph**.

For more on **exactly how** the "route → function → table → Kafka" chain is assembled from different parts of the repository, see [5.14](#514-how-the-system-chain-is-built).

---

### 5.14. How the system chain is built

This section answers the question: *if I understand the import tree (file A imports file B), how does the same repository yield a "method → table → Kafka" link?*

#### Two different graphs in one database

ctxspan stores **one shared graph**, but its edges have different kinds and come from **different extractors**. It is not one tree but **a set of links between nodes of different domains**.

| | Import / call graph (v0.1) | System graph (v0.2+) |
|---|-------------------------------|------------------------|
| **Nodes** | file, mod, fn | + route, table, column, topic, env |
| **Edges** | IMPORTS, CALLS, REFERENCES | + HANDLES, READS, WRITES, PUBLISHES, CONSUMES |
| **How it is built** | tree-sitter + name resolution in Rust | + separate extractors for SQL, Axum, Kafka |
| **Question** | "Who calls this function?" | "Where does POST /users go — to the database and the queue?" |

The import tree is **homogeneous**: nodes of one class (modules, functions), `IMPORTS` / `CALLS` links.

The system chain is **not a tree** but a **traversal chain** over heterogeneous edges: an HTTP node is linked to a function (`HANDLES`), a function to a column (`WRITES`), another function to a topic (`PUBLISHES`). The "table → Kafka" link is **normally** **not built directly** — there is almost always code between them (or a trigger in SQL, see below).

#### What the data looks like: node and edge

In SQLite after `ctxspan index` every node and every edge is a **separate row**. It is not a nested JSON tree but a **link table** (as in a graph database).

**The `nodes` table:**

```sql
CREATE TABLE nodes (
  id TEXT PRIMARY KEY,        -- e.g. fn:server::db::save_user
  kind TEXT NOT NULL,         -- fn | route | column | topic | ...
  name TEXT,                  -- human-readable name: save_user
  path TEXT,                  -- file in the repo: server/src/db/users.rs
  span_start INTEGER,         -- byte/line where the symbol starts in the file
  span_end INTEGER,
  content_hash TEXT,          -- file hash (for incremental indexing)
  metadata JSON               -- extra fields: schema, method, line, ...
);
```

**The `edges` table:**

```sql
CREATE TABLE edges (
  src TEXT NOT NULL,          -- source node id
  dst TEXT NOT NULL,          -- target node id
  kind TEXT NOT NULL,         -- CALLS | WRITES | PUBLISHES | ...
  confidence REAL DEFAULT 1.0,
  source_extractor TEXT,      -- rust-core | sqlx-queries | kafka | ...
  metadata JSON,              -- provenance: file, line, matched_pattern
  PRIMARY KEY (src, dst, kind)
);
```

**Example rows in `nodes` (fragment):**

| id | kind | name | path | metadata |
|----|------|------|------|----------|
| `route:POST /api/users` | route | POST /api/users | `server/src/routes/mod.rs` | `{"method":"POST","path":"/api/users"}` |
| `fn:server::routes::users::create_user` | fn | create_user | `server/src/routes/users.rs` | `{"line":24,"visibility":"pub"}` |
| `fn:server::db::save_user` | fn | save_user | `server/src/db/users.rs` | `{"line":12}` |
| `fn:server::events::publish_user_created` | fn | publish_user_created | `server/src/events/kafka.rs` | `{"line":18}` |
| `table:public.users` | table | users | `server/migrations/001_users.sql` | `{"schema":"public"}` |
| `column:public.users.user_id` | column | user_id | `server/migrations/001_users.sql` | `{"schema":"public","table":"users"}` |
| `topic:user.created` | topic | user.created | `server/src/events/kafka.rs` | `{"broker_hint":"KAFKA_BOOTSTRAP"}` |

**Example rows in `edges` (fragment):**

| src | dst | kind | confidence | source_extractor | metadata |
|-----|-----|------|------------|------------------|----------|
| `route:POST /api/users` | `fn:server::routes::users::create_user` | HANDLES | 0.96 | axum-routes | `{"file":"server/src/routes/mod.rs","line":18}` |
| `fn:server::routes::users::create_user` | `fn:server::db::save_user` | CALLS | 0.94 | rust-core | `{"file":"server/src/routes/users.rs","line":31}` |
| `fn:server::routes::users::create_user` | `fn:server::events::publish_user_created` | CALLS | 0.93 | rust-core | `{"file":"server/src/routes/users.rs","line":32}` |
| `fn:server::db::save_user` | `column:public.users.user_id` | WRITES | 0.88 | sqlx-queries | `{"sql_fragment":"INSERT INTO users (user_id, ...)"}` |
| `fn:server::events::publish_user_created` | `topic:user.created` | PUBLISHES | 0.92 | kafka | `{"pattern":"FutureRecord::to(\"user.created\")"}` |
| `table:public.users` | `column:public.users.user_id` | CONTAINS | 1.0 | sql-migrations | `{"migration":"001_users.sql"}` |

**The JSON representation of the same fragment** (as in a golden graph or an MCP answer):

```json
{
  "nodes": [
    {
      "id": "route:POST /api/users",
      "kind": "route",
      "name": "POST /api/users",
      "path": "server/src/routes/mod.rs",
      "metadata": { "method": "POST", "path": "/api/users" }
    },
    {
      "id": "fn:server::routes::users::create_user",
      "kind": "fn",
      "name": "create_user",
      "path": "server/src/routes/users.rs",
      "metadata": { "line": 24 }
    },
    {
      "id": "column:public.users.user_id",
      "kind": "column",
      "name": "user_id",
      "path": "server/migrations/001_users.sql",
      "metadata": { "schema": "public", "table": "users" }
    },
    {
      "id": "topic:user.created",
      "kind": "topic",
      "name": "user.created",
      "path": "server/src/events/kafka.rs"
    }
  ],
  "edges": [
    {
      "src": "route:POST /api/users",
      "dst": "fn:server::routes::users::create_user",
      "kind": "HANDLES",
      "confidence": 0.96,
      "source_extractor": "axum-routes",
      "metadata": { "file": "server/src/routes/mod.rs", "line": 18 }
    },
    {
      "src": "fn:server::routes::users::create_user",
      "dst": "fn:server::db::save_user",
      "kind": "CALLS",
      "confidence": 0.94,
      "source_extractor": "rust-core"
    },
    {
      "src": "fn:server::db::save_user",
      "dst": "column:public.users.user_id",
      "kind": "WRITES",
      "confidence": 0.88,
      "source_extractor": "sqlx-queries",
      "metadata": { "sql_fragment": "INSERT INTO users (user_id, email)" }
    },
    {
      "src": "fn:server::routes::users::create_user",
      "dst": "fn:server::events::publish_user_created",
      "kind": "CALLS",
      "confidence": 0.93,
      "source_extractor": "rust-core"
    },
    {
      "src": "fn:server::events::publish_user_created",
      "dst": "topic:user.created",
      "kind": "PUBLISHES",
      "confidence": 0.92,
      "source_extractor": "kafka"
    }
  ]
}
```

The "POST /users → table → Kafka" chain is **not stored as one record**. It is **assembled at query time** by traversing several edges in a row.

#### Step-by-step indexing: what is added at each stage

During `ctxspan index` the extractors run **sequentially**; each one **adds** nodes and edges to the shared SQLite database without overwriting the previous ones.

```
Step 1  rust-core          → fn, mod, file + IMPORTS, CALLS, REFERENCES
Step 2  axum-routes        → route + HANDLES (route → fn)
Step 3  sql-migrations     → table, column, migration + CONTAINS, DEFINES
Step 4  sqlx-queries       → READS, WRITES (fn → column)
Step 5  kafka               → topic + PUBLISHES, CONSUMES (fn → topic)
Step 6  env-vars            → env + READS (fn → env)
```

English labels: step 1 rust-core → fn, mod, file + IMPORTS, CALLS, REFERENCES; step 2 axum-routes → route + HANDLES; step 3 sql-migrations → table, column, migration + CONTAINS, DEFINES; step 4 sqlx-queries → READS, WRITES; step 5 kafka → topic + PUBLISHES, CONSUMES; step 6 env-vars → env + READS.

**Step 1 — rust-core** (v0.1). Walks `.rs` files, tree-sitter builds the AST. Function nodes and `CALLS` edges between them appear. At this stage there are **no** tables and no Kafka — only code.

Source:

```rust
// server/src/routes/users.rs
pub async fn create_user(body: Json<CreateUser>) -> Result<...> {
    let user = save_user(&body).await?;
    publish_user_created(&user).await?;
    Ok(...)
}
```

After step 1 the graph contains:

```
fn:create_user --CALLS--> fn:save_user
fn:create_user --CALLS--> fn:publish_user_created
```

**Step 2 — axum-routes**. Parses the router registration and **matches** the path string and the handler function name to the already existing `fn:create_user` node (by symbol name).

```rust
.route("/api/users", post(create_user))
```

Added:

```
route:POST /api/users --HANDLES--> fn:create_user
```

The HTTP → code link: the extractor knows the Axum convention (`.route(path, method(handler))`), and rust-core has already created the `fn:create_user` node.

**Step 3 — sql-migrations**. Parses SQL migration files **independently of the Rust code**.

```sql
CREATE TABLE public.users (
  user_id UUID PRIMARY KEY,
  email   TEXT NOT NULL
);
```

Nodes are added:

```
table:public.users
column:public.users.user_id
column:public.users.email
```

And edges:

```
migration:001_users.sql --DEFINES--> table:public.users
table:public.users --CONTAINS--> column:public.users.user_id
```

At this step there is **still no** `save_user → column` link — migrations describe the **schema**, not which code uses it.

**Step 4 — sqlx-queries**. Walks the Rust code again, looking for SQL strings in function bodies.

```rust
// server/src/db/users.rs
pub async fn save_user(body: &CreateUser) -> Result<User> {
    sqlx::query!(
        "INSERT INTO users (user_id, email) VALUES ($1, $2)",
        id, &body.email
    ).execute(pool).await?;
    ...
}
```

The extractor parses the literal `"INSERT INTO users (user_id, email) ..."`, matches `users.user_id` to the `column:public.users.user_id` node from step 3, and adds:

```
fn:save_user --WRITES--> column:public.users.user_id
fn:save_user --WRITES--> column:public.users.email
```

**Joining the domains:** sqlx-queries **does not know** about Axum; it only links a **function name** to a **column name** from SQL. The route → fn → column chain is assembled **through two edges** (`HANDLES` + `CALLS` + `WRITES`) written by different extractors.

**Step 5 — kafka**. Similarly: looks for topic literals in the code.

```rust
pub async fn publish_user_created(user: &User) -> Result<()> {
    producer.send(
        FutureRecord::to("user.created").payload(&payload),
        ...
    ).await?;
    Ok(())
}
```

Added:

```
topic:user.created                                    (new node)
fn:publish_user_created --PUBLISHES--> topic:user.created
```

`(new node)` means `(new node)`.

#### How edges become the route → handler → table → Kafka chain

The `route_to_data("POST /api/users")` query is a **graph traversal**, not magic inference:

```
1. Start: route:POST /api/users
2. HANDLES → fn:create_user
3. CALLS   → fn:save_user
4. WRITES  → column:public.users.user_id
5. (back to fn:create_user)
6. CALLS   → fn:publish_user_created
7. PUBLISHES → topic:user.created
```

English: step 1 starts at `route:POST /api/users`; step 5 returns to `fn:create_user`.

Visually it is a **branching from one handler**, not a linear "table produces Kafka" line:

```mermaid
flowchart TD
  R["route:POST /api/users"]
  CU["fn:create_user"]
  SU["fn:save_user"]
  PU["fn:publish_user_created"]
  COL["column:public.users.user_id"]
  TOP["topic:user.created"]

  R -->|HANDLES| CU
  CU -->|CALLS| SU
  CU -->|CALLS| PU
  SU -->|WRITES| COL
  PU -->|PUBLISHES| TOP
```

**Important:** in a typical application the Kafka event is sent by **application code** (`publish_user_created`) called **from the same handler** as `save_user`. ctxspan sees two branches from `create_user`, not a `column → topic` edge.

#### What if Kafka is triggered by a PostgreSQL trigger?

A frequent question: *INSERT into a table → trigger → NOTIFY / external process → Kafka*. This is a **different architecture**, and static analysis is weaker here.

**What ctxspan can do (v0.2+, with an extension of sql-migrations):**

```sql
CREATE TRIGGER trg_user_created
  AFTER INSERT ON users
  FOR EACH ROW
  EXECUTE FUNCTION notify_user_created();
```

- the `trigger:public.users.trg_user_created` node
- the `trigger:... --FIRES_ON--> table:public.users` edge
- if the body of the `notify_user_created` function in the same migration contains an analyzable pattern (for example `pg_notify('user.created', ...)`), a `channel:user.created` node or a heuristic link to a topic is possible

**What ctxspan does not see without runtime:**

| Mechanism | Problem |
|----------|----------|
| The trigger calls PL/pgSQL that writes to an outbox table; a separate process reads it and sends to Kafka | The trigger → Kafka link is **outside the application repository** or goes through dynamic SQL |
| Debezium / logical replication | Infrastructure, not code in the repo |
| The topic is in env, not in a literal | the kafka extractor does not know the value at index time |

**Project policy:** for the MVP and v0.2 the main scenario is **explicit calls in code** (Axum → fn → sqlx → kafka). Triggers are an optional extension of sql-migrations with a low confidence mark. If the chain goes through a trigger, the MCP answer has a gap: `WRITES → table` but not `→ topic`, until the extractor finds a statically analyzable link.

#### Comparison: import tree vs system chain

**The import tree** (one extractor, one edge kind):

```
file:routes/users.rs
  └─ IMPORTS ──> mod:server::db
       └─ DEFINES ──> fn:save_user
            └─ CALLS ──> fn:query (inside sqlx)
```

The question: "which modules are linked?" — a traversal only over `IMPORTS` / `CALLS` between `fn`.

**The system chain** (several extractors, different kinds):

```
route:POST /api/users
  └─ HANDLES ──> fn:create_user          [axum-routes]
       ├─ CALLS ──> fn:save_user        [rust-core]
       │    └─ WRITES ──> column:...    [sqlx-queries]
       └─ CALLS ──> fn:publish_...       [rust-core]
            └─ PUBLISHES ──> topic:...   [kafka]
```

The question: "where does the HTTP request go?" — a traversal over **different** edge kinds; the intermediate node types (`route`, `column`, `topic`) are created by **different** indexing passes.

#### Summary: what the answer to the agent is made of

| Stage | What happens |
|------|----------------|
| **Index** | Each extractor adds nodes and edges to SQLite; joining is by id (`fn:create_user`, `column:public.users.user_id`) |
| **Serve** | The graph is loaded into in-memory petgraph |
| **Query** | The MCP tool traverses edges of the needed kinds from the start node |
| **Response** | A list of nodes + edges + confidence + paths to files |

The agent does not get an "explanation of business logic". It gets a **structured subgraph** — a set of id, kind, path, line — and opens the code at the indicated places itself (or through Cursor).

---

### 5.15. Blast radius: how the answer is formed

**Blast radius** — an MCP tool (v0.2+) that answers: *which parts of the system may be affected if the given node is changed or deleted*.

Query: `blast_radius("column:public.users.user_id")`  
Analogues: `env_usage("JWT_SECRET")` for env; `neighbors("topic:user.created", ...)` or `blast_radius("topic:user.created")` for Kafka.

#### Algorithm (simplified)

1. **Find the start node** by ID (`column:public.users.user_id`, `env:JWT_SECRET`, `topic:user.created`).
2. **Traverse the graph in reverse** — from the "change point" to the "consumers":
   - for a column: who **READS** / **WRITES** this column;
   - then: who **CALLS** these functions;
   - then: which **HttpRoute** **HANDLES** these handlers;
   - for a topic: who **PUBLISHES** / **CONSUMES**;
   - for env: who **READS** the variable, and then callers / routes.
3. **Collect the subgraph** — all reached nodes and the edges between them.
4. **Filter and cap** — by default no more than 50 nodes, sorted by "closeness" to the start node.
5. **Return JSON** with `confidence`, `provenance` on every edge and a `partial: true` flag if the result was truncated.

The tool **does not simulate runtime** and **does not guarantee completeness**. It shows statically detected links. The answer wording is "possibly affected: N nodes", not "safe" and not "exhaustive list".

#### `impact` — the same, but from a change

`blast_radius` follows only **incoming** edges, so a changed function never reaches the tables and columns it writes. `ctxspan impact` (v0.10) does two passes from the nodes of the changed files:

1. **Incoming** — a general BFS over "who depends on the changed node" (route → HANDLES, component → CALLS, importer → IMPORTS).
2. **Outgoing effects** — a short traversal of "what the changed code touches": `route`/`gql` → `HANDLES`/`RESOLVES` and data within ≤2 hops; `fn`/`class` → `READS`/`WRITES`/`PUBLISHES`/`CONSUMES` within 1 hop; `component`/`hook` → `CALLS` only into `route`/`gql`.

**Data/env/topic nodes are terminal**: they appear in the answer but are not expanded further. Otherwise a column reached via `WRITES` would pull in all the other writers of that column — that answers "who else writes it", not "what did the change affect". So `impact` is not a replacement for `blast_radius` on a single node: it is a different question and a different traversal.

**Severity (v0.10.1).** Every target gets `low|medium|high|critical`; `Ord` is `low < … < critical`:

| Class | direction | d=1 | d=2 | d=3 | d≥4 |
|---|---|---|---|---|---|
| API/data/infra (`route`, `gql`, `table`, `column`, `collection`, `ch_*`, `env`, `topic`, `queue`, `exchange`, `binding`) | dependent | critical | critical | high | medium |
| same | effect | critical | high | medium | low |
| UI (`component`, `hook`) | dependent | high | high | medium | low |
| UI | effect | medium | low | low | low |
| structural (`fn`, `class`, `mod`, …) | any | medium | medium | low | low |
| other | any | low | low | low | low |

After that there are only downgrades: a `READS`/`CONSUMES` effect one level lower; a chain made entirely of `IMPORTS` → `low`;
a test path → `low`; confidence `< 0.8` (strictly) → one level lower. `critical` means "check first",
not "will definitely break"; there is no `safe` in the output. `affected` is sorted severity-first
(`severity desc → distance → kind → confidence → id`), so `--limit` keeps the critical ones: the traversal runs
with an internal candidate limit (`MAX_IMPACT_CANDIDATES`) that does not depend on `--limit`, and the page is
already a sorted prefix. `checklist` is a self-contained top-10 (`rank`, `node`, `why`, `via`), and
`summary` adds `worst_severity`, `severity_counts`,
`min_confidence`/`median_confidence`/`low_confidence_edges`/`confidence_samples` and
`test_targets_excluded` (over the returned page; excluded test targets are counted before `--limit`).
`worst_severity`, `min_confidence`, `median_confidence` are **optional**: with an empty page or
no confidence the key is absent (not `null`). The `omitted_by_limit` invariant:
`affected.len() + omitted_by_limit` = the number of candidates found.

**`--fail-on` (CI).** Gates are OR'ed, repeatable / comma-separated: levels (`critical|high|medium|low`, a match on
`severity >= level`) and families/kinds (`api`, `data`, `infra`, `route`, `gql`, `table`, `column`,
`collection`, `ch_table`, `ch_column`, `env`, `topic`, `queue`, `exchange`, `binding`, `component`, `hook`).
Exit codes: `0` report, `1` runtime error, `2` clap/invalid value, `3` gate matched (the report is already
printed, the reason is on stderr). With `summary.partial` stderr warns that the gate only looks at the
returned page; do not lower `--limit` in CI.

**Test filter.** Excluded by default: `test/`, `tests/`, `e2e/`, `cypress/`, `testdata/`,
`__tests__/`, `__mocks__/`, `__snapshots__/`, `.spec.`, `.test.`, `.e2e-spec.`, `_test.go`, `_test.rs`;
`--include-tests` brings them back (severity `low`). Inline tests (`#[cfg(test)]`, `describe` in a prod file)
are indistinguishable by path — a known limit of the path filter.

#### Example 1: the `users.user_id` column

**Question:** what may break if the `user_id` column is dropped or its type is changed?

**Graph traversal (backwards from the column):**

```
column:public.users.user_id
  ↑ WRITES  save_user          ← create_user ← POST /api/users
  ↑ READS   get_user           ← GET /api/users/{id}
  ↑ READS   analytics_worker   ← CONSUMES ← topic:user.created
                                 ↑ PUBLISHES ← publish_user_created ← create_user
```

**MCP answer (abridged):**

```json
{
  "origin": "column:public.users.user_id",
  "summary": "possibly_affected: 9 nodes",
  "partial": false,
  "nodes": [
    {
      "id": "column:public.users.user_id",
      "kind": "column",
      "name": "public.users.user_id"
    },
    {
      "id": "fn:server::db::save_user",
      "kind": "fn",
      "path": "server/src/db/users.rs",
      "line": 12,
      "relation": "WRITES",
      "confidence": 0.88
    },
    {
      "id": "fn:server::routes::users::create_user",
      "kind": "fn",
      "path": "server/src/routes/users.rs",
      "line": 24,
      "relation": "CALLS",
      "confidence": 0.94
    },
    {
      "id": "route:POST /api/users",
      "kind": "route",
      "relation": "HANDLES",
      "confidence": 0.96,
      "provenance": { "extractor": "axum-routes", "file": "server/src/routes/mod.rs", "line": 18 }
    },
    {
      "id": "fn:server::routes::users::get_user",
      "kind": "fn",
      "path": "server/src/routes/users.rs",
      "line": 41,
      "relation": "READS via fn",
      "confidence": 0.86
    },
    {
      "id": "route:GET /api/users/{id}",
      "kind": "route",
      "relation": "HANDLES",
      "confidence": 0.96
    },
    {
      "id": "fn:server::workers::analytics_worker",
      "kind": "fn",
      "path": "server/src/workers/analytics.rs",
      "line": 8,
      "relation": "READS",
      "confidence": 0.82
    },
    {
      "id": "topic:user.created",
      "kind": "topic",
      "relation": "CONSUMES (transitive)",
      "confidence": 0.90
    }
  ],
  "advisory": "Static analysis only. Dynamic SQL, ORM magic, and runtime-only paths may be missing."
}
```

**What the developer learns from the answer:** registration (POST), profile (GET) and background analytics via Kafka are affected. Before a migration it is worth checking these three areas — without a manual search across the repository.

#### Example 2: the `JWT_SECRET` env var

**Question:** what may break if `JWT_SECRET` is changed or deleted?

**Traversal:**

```
env:JWT_SECRET
  ↑ READS  verify_token
  ↑ CALLS  get_user, middleware::auth_guard, ...
  ↑ HANDLES  GET /api/users/{id}, GET /api/admin/..., ...
```

For env a separate `env_usage("JWT_SECRET")` tool is often used — the same principle, but the start node is `env:JWT_SECRET` and the traversal goes only over `READS` and then `CALLS` / `HANDLES`.

**MCP answer (abridged):**

```json
{
  "origin": "env:JWT_SECRET",
  "summary": "possibly_affected: 6 nodes",
  "readers": [
    {
      "id": "fn:server::auth::verify_token",
      "path": "server/src/auth/jwt.rs",
      "line": 15,
      "confidence": 0.95,
      "provenance": { "extractor": "env-vars", "pattern": "std::env::var(\"JWT_SECRET\")" }
    }
  ],
  "transitive": [
    { "id": "fn:server::routes::users::get_user", "relation": "CALLS verify_token" },
    { "id": "route:GET /api/users/{id}", "relation": "HANDLES get_user" },
    { "id": "fn:server::middleware::require_admin", "relation": "CALLS verify_token" },
    { "id": "route:GET /api/admin/stats", "relation": "HANDLES require_admin" }
  ],
  "documented_in": [".env.example"],
  "advisory": "Env read via config struct or indirect lookup may be missing."
}
```

**What produces the answer:** the `env-vars` extractor finds explicit references to the variable in code; rust-core links the callers; axum-routes lifts the chain up to HTTP endpoints. Changing the secret without coordination affects every route that goes through `verify_token`.

#### Example 3: the `user.created` Kafka topic

**Question:** what may break if the `user.created` topic is renamed, deleted or its message schema changed?

**Traversal:**

```
topic:user.created
  ↑ PUBLISHES  publish_user_created  ← create_user  ← POST /api/users
  ↑ CONSUMES   analytics_worker
  ↑ READS      analytics_worker → column:users.user_id  (indirectly: the worker reads the DB)
```

`(indirectly: the worker reads the DB)` means `(indirectly: the worker reads the database)`.

**MCP answer (abridged):**

```json
{
  "origin": "topic:user.created",
  "summary": "possibly_affected: 7 nodes",
  "producers": [
    {
      "id": "fn:server::events::publish_user_created",
      "path": "server/src/events/kafka.rs",
      "line": 22,
      "confidence": 0.92,
      "provenance": { "extractor": "kafka", "pattern": "FutureRecord::to(\"user.created\")" }
    }
  ],
  "consumers": [
    {
      "id": "fn:server::workers::analytics_worker",
      "path": "server/src/workers/analytics.rs",
      "line": 5,
      "confidence": 0.90
    }
  ],
  "upstream_routes": [
    { "id": "route:POST /api/users", "chain": "create_user → publish_user_created" }
  ],
  "downstream_data": [
    { "id": "column:public.users.user_id", "via": "analytics_worker READS" }
  ],
  "advisory": "Topic name from runtime variable without string literal will not appear."
}
```

**What produces the answer:** the `kafka` extractor finds the topic string literals in the producer/consumer; rust-core and axum-routes lift the chain up to the API; sqlx-queries shows that the consumer also reads a database column. Renaming the topic affects both user registration and the analytics worker.

#### Summary: three kinds of change — one mechanism

| You change | Start node | Key traversal edges | What you will see in the answer |
|-----------|----------------|----------------------|----------------------|
| A database column | `column:schema.table.col` | READS, WRITES → CALLS → HANDLES → PUBLISHES/CONSUMES | API, functions, queues, other tables |
| An env var | `env:NAME` | READS → CALLS → HANDLES | Functions and endpoints that depend on the config |
| A Kafka topic | `topic:name` | PUBLISHES, CONSUMES → CALLS → HANDLES, READS | Producer, consumer, related API and data |

In all cases the answer is built **not from the model's reasoning** but from the **pre-indexed graph**. The agent gets a structured list of nodes with file paths and can open the code at exact points to verify.

#### What the answer will not show (important for expectations)

| Situation | Why it is not in the graph |
|----------|-------------------|
| SQL assembled via `format!()` | sqlx-queries does not see the string at index time |
| The topic is set via env without a literal in code | the kafka extractor does not know the runtime value |
| An external service reads the topic but is not in the repo | one repository is indexed |
| Business logic "breaks only for VIPs" | static analysis does not know domain rules |

Such gaps show up as low `confidence` or a missing node; the `advisory` field in the answer reminds you that manual verification is needed.

---


## 6. Advantages

### 6.1. For the developer

- **Time savings** — instead of manual grep and opening dozens of files, the agent gets a structured answer in one call.
- **Context savings** — dozens of JSON nodes instead of thousands of lines of code; the agent's context can shrink several times over.
- **A system view** — you see the links between code, API, database and queues, not just "who calls whom".
- **Simple installation** — one binary, local SQLite, no cloud services and no separate databases.
- **Transparency** — every edge has confidence and provenance; the agent and the human can check the source.

### 6.2. For the business and the team

- **Lower risk on changes** — the blast radius shows what may be affected by a database migration or a config change before the change reaches production.
- **Faster onboarding** — a new developer (or their AI assistant) understands faster how the parts of the system are linked.
- **Freshness** — the graph is built automatically from code and does not go stale like manual documentation.
- **Open source** — no vendor lock-in; you can run it on your own infrastructure.

### 6.3. Differences from competitors

| Competitor | Their focus | How ctxspan differs |
|-----------|----------|-----------------|
| GraphLens | Multi-lang code graph | ctxspan adds a system graph (API, database, queues) |
| ctxgraph | Rust, SQLite, KG for agents | ctxspan is static code analysis + system, not LLM extraction |
| codegraph | Callers, impact, 32 languages | ctxspan is cross-domain blast radius, not a race for language count |
| Sourcegraph / Cody | Enterprise, SCIP, embeddings | ctxspan is OSS, a system graph, one binary |
| skim | File/AST compression | ctxspan is a query graph (callers, route→DB), not text compression |
| graft | Read policy / outlines | ctxspan is an explicit graph + system extractors |

**Positioning in one phrase:** ctxspan is the short-context MCP layer: a graph of code **and** system links, not a Cursor replacement.

---

## 7. Limitations and risks

### 7.1. What the graph does not see

| Situation | Example |
|----------|--------|
| Reflection / eval / dynamic import | Calling a function by a string name |
| Macros | `macro_rules!`, derive macros |
| Business rules | "If VIP — a different logic branch" |
| Semantics without an explicit link in code | "Where is JWT" without a naming convention |
| Dynamically assembled routes | Routes defined at runtime |
| SQL assembled via format! | The query string is not a literal |

**Policy:** 80–90% accuracy is enough; gaps are marked with `confidence` and `partial`; the agent reads the rest of the file by `span`.

### 7.2. The graph does not replace RAG

| Approach | Strong at | Weak at |
|--------|---------|--------|
| grep | Exact text | No structure, noise |
| RAG (vectors) | "Where is JWT auth?" | Dependency chains |
| Graph (ctxspan) | callers, impact, route→DB | No "meaning" without a name/link |

**The best scheme (v0.3+):** semantic search (embeddings) → graph (neighbor expansion) → the agent opens 5–8 files, not 50.

### 7.3. Technical risks

| Risk | Mitigation |
|------|-----------|
| Extractors break on new framework versions | Plugins, rule versioning |
| The agent trusts a wrong graph | confidence, partial, advisory-only |
| Scope creep | Hard phases v0.1 / v0.2 / v0.3 |
| Macros / dynamic dispatch | Low confidence, documented limitations |

---

## 8. Roadmap

> **Target product stack:** React, Express, NestJS, GraphQL, PostgreSQL, MongoDB.  
> **v0.4** ✅: Sequelize, kafkajs, MCP multi-root, incoming `route_to_data`.  
> **v0.4.1** ✅: unique `KafkaTopics.x`, `@InjectModel`.  
> **v0.5** ✅: Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify; OpenAPI spike without a crate ([V0.5.md](V0.5.md)).  
> **v0.10.1 (working tree)** 2026-12-06: product-review fixes P-18…P-36 on dmp-frontend/dmp-backend, then P-37 — `gql` is a root operation only (`RESOLVES` to nested resolvers; dmp-backend 125 roots = 61/52/12, phantom 0, frontend match 104/107) — mod-seeds and middleware in `impact`, Apollo codegen → `gql:`, `route:UI`/route config, Next.js gate, client `coverage`, GraphQL mixins + Mongoose fields + `this._model`, `LinkKind::Gql` (FE↔BE 31 links), test policy (`test_holes_excluded`/`test_nodes_hidden`), span over candidates, `shared/find --workspace`, `doctor` for build artifacts, `impact.summary.blind_spots`; result: gql 84/140, route 30/48, collections 39/53 ([PRODUCT_REVIEW_2026-12-05.md](PRODUCT_REVIEW_2026-12-05.md) §7). After P-37 the GraphQL denominator is honest: 125 roots, 23 with a data path ≤3 hops (the old 140 contained 106 nested phantoms; 70 external, 14 CRUD-only → P-38, 12 event subscriptions, 4 deep, 2 static catalog), and client↔backend match is 104/107 instead of 30/107.
>
> **v0.10.3 (working tree)** 2026-12-06: route extraction quality — NestJS decorator stacks with a comment between decorators (pipeline-manager 11/14 → 14/14), Express emits a route even when the handler is unresolved (`no_handler` hole instead of a hidden endpoint), `router.all`, handlers resolved through named/default imports, object shorthand methods (`module.exports = { async x() {} }`, `export const c = { async x() {} }`) become `fn` nodes; dmp-backend routes 48 → 56 (55 with `HANDLES`), `gql` unchanged 404/125; «Путь» shows all route+gql ids grouped with counts instead of a 6-row sample; tests 963/105.
>
> **v0.10.2 (working tree)** 2026-12-06: ADR-035/P-38 — nested operation fields are `gql` nodes under the root (`gql:Query.job.list`, `gql:Mutation.audienceQuery.advertiser.create`; dmp-backend 404 = 125 roots + 274 + 5, leaf projection 325 = `resolvers.map.json`, phantom 0), root ids/edges byte-identical (125 = 61/52/12), generated CRUD leaves reach `collection:<Model>` via `READS`/`WRITES` (64/113 provable) with `RESOLVES` only for declared service methods, coverage/`no_resolver` root-only, `span`/`/api/kinds` (2000) guards; tests 956/105, FE↔BE 114/115, subscriptions 10/10.
>
> **v0.10.0** 2026-12-05: the impact vertical — `impact` (CLI + MCP `impact`/`context`), `explain`, `setup` for 7 hosts + `doctor`, demo/QUICKSTART, severity/`--fail-on` (exit 3), field-level Prisma/TypeORM, GitHub Action, visualize overlay/path/callers, workspace/cross-repo, parallel index, installer/Homebrew/Scoop/Docker, extractor registry; 15 MCP tools ([STATUS.md](STATUS.md)).
> **v0.9.6** 2026-12-04: `boundaries` pagination (`offset`, pages of 50, `next_step`) ([STATUS.md](STATUS.md)).
> **v0.9.5** closed 2026-12-04: usage report v6 — `unlinked_kind` in `route_to_data` ([STATUS.md](STATUS.md)).
> **v0.9.4** closed 2026-12-04: usage report v5 — `boundaries` totals, `RESOLVES` on `commonResolve` from `queryMixin` ([STATUS.md](STATUS.md)).
> **v0.9.3** closed 2026-12-04: usage report v4 — CALLS from an inline handler, route-preference, GraphQL resolver factories, span by names ([STATUS.md](STATUS.md)).
> **v0.9.2** closed 2026-12-04: usage report v3 — Fastify does not parse Express files, a synthetic fn for an inline route handler, CALLS through EXTENDS inheritance ([STATUS.md](STATUS.md)).
> **v0.9.1** closed 2026-12-04: usage report v2 — Express named/namespace mount, production handler over spec, no test CALLS targets, nested/const GraphQL resolver, Mongo discriminator+alias, `find.total` ([STATUS.md](STATUS.md)).
> **v0.9** closed 2026-12-04: usage report for dmp-backend — `find` contains, CJS `require`, CALLS arrow/object/this/new, graphql-js, Mongo `this._model`, node-config env, no-op freshness ([STATUS.md](STATUS.md)).
> **v0.8** closed 2026-08-31: live large stacks ([V0.8.md](V0.8.md)). **v0.7** closed 2026-08-31: ready for production. Not embeddings / HTTP MCP.  
> **v0.6** ✅: P0 serve freshness / coverage / measurement / route path; P1 ClickHouse / Mongo / Apollo codegen ([V0.6.md](V0.6.md)).

### Languages, frameworks and data by version

| Version | Language (L0–L1) | Frameworks (L2) | Data / system graph (L3) |
|--------|--------------|-----------------|------------------------------|
| **v0.1** | Rust | — | — |
| **v0.2** | JavaScript / TypeScript | — | **PostgreSQL**, **MongoDB**, env-vars, blast_radius |
| **v0.3** | TS/JS (refinements) | **React**, **Express**, **NestJS**, **GraphQL** | UI → API; REST + GraphQL → code → PG/Mongo |
| **v0.3.1** | the same stack | heuristic debt (mount, env, method CALLS, …) | ✅ closed |
| **v0.3.2** | the same stack | tails of live repos (Nest path, orval CALLS) | ✅ closed |
| **v0.4** | TS/JS | Sequelize, kafkajs | MCP multi-root; `route_to_data` incoming; `topic:` | ✅ closed |
| **v0.4.1** | the same stack | unique `KafkaTopics.x`; `@InjectModel` | ✅ closed |
| **v0.5** | plugins | Next.js ✅ #4, Fastify ✅ #7 | Prisma ✅ #2; TypeORM ✅ #3; RabbitMQ ✅ #5; ClickHouse ✅ #6; OpenAPI ✅ #8 without a crate | ✅ closed |
| **v0.6** | serve reload, coverage | Apollo codegen (#8) | CH/Mongo live-or-fixture (#6–#7) | ✅ closed |

#### Target stack — what each extractor adds

| Technology | Extractor | Version | What is in the graph |
|------------|-----------|--------|-------------|
| **PostgreSQL** | `sql-migrations`, `pg-queries` | v0.2 | `table`, `column`; `fn --READS/WRITES--> column` from SQL strings and migrations |
| **MongoDB** | `mongodb-queries` | v0.2 | `collection`; `fn --READS/WRITES--> collection` from driver/mongoose |
| **React** | `react-components` | v0.3 | `component`, hooks; `RENDERS`, `USES_HOOK` |
| **Express** | `express-routes` | v0.3 | `route:GET /path` `--HANDLES-->` handler |
| **NestJS** | `nestjs-routes` | v0.3 | `@Controller` + `@Get/@Post` → `route` → handler |
| **GraphQL** | `graphql` | v0.3 | `gql:Query.users`, `gql_type:User`; `RESOLVES` → fn; a link to PG/Mongo |
| **Sequelize** | `sequelize` | v0.4 | `table:` from `@Table` / `tableName`; READS/WRITES with a seed fn |
| **Prisma** | `prisma` | v0.5 | `schema.prisma` → `table:` / `column:`; `prisma.user.findMany` READS/WRITES |
| **TypeORM** | `typeorm` | v0.5 | `@Entity` → `table:` / `column:`; `getRepository` / `InjectRepository` READS/WRITES |
| **Next.js** | `nextjs` | v0.5 | App/Pages file → `route:` + HANDLES |
| **RabbitMQ** | `rabbitmq` | v0.5 | `exchange`/`queue`/`binding`; PUBLISHES/CONSUMES/BINDS |
| **ClickHouse** | `clickhouse` | v0.5 | `ch_table`/`ch_column`/`ch_mv`; client insert/query READS/WRITES |
| **Fastify** | `fastify` | v0.5 | `fastify.get/post` + `register` prefix → `route:` + HANDLES |
| **Kafka (kafkajs)** | `kafkajs` | v0.4 | a `topic:` literal; PUBLISHES / CONSUMES |

Examples of links:

```
Express:
  app.post('/api/users', createUser)
  → route:POST /api/users --HANDLES--> fn:src/routes/users.ts#createUser

NestJS:
  @Controller('users') @Post() create()
  → route:POST /api/users --HANDLES--> fn:users.controller.ts#create

GraphQL:
  @Query(() => [User]) users() { ... }
  → gql:Query.users --RESOLVES--> fn:users.resolver.ts#users

React:
  <RegisterForm /> → <UserCard />
  → component:...#RegisterForm --RENDERS--> component:...#UserCard

PostgreSQL:
  pool.query('INSERT INTO users (user_id) ...')
  → fn:saveUser --WRITES--> column:public.users.user_id

MongoDB:
  db.collection('users').insertOne(...)
  → fn:saveUser --WRITES--> collection:users
```

#### v0.5 — not on the v0.4 / v0.4.1 checklist

| Technology | Why it is not in the Lola phases |
|------------|------------------|
| **Prisma / TypeORM** | Prisma ✅ #2; TypeORM ✅ #3 |
| **Next.js** | Next.js ✅ #4 |
| **RabbitMQ** | RabbitMQ ✅ #5 |
| **ClickHouse** | ClickHouse ✅ #6 |
| **Fastify** | Fastify ✅ #7 |
| **OpenAPI-only** | spike ✅ #8 without a crate (ADR-027) |
| **Embeddings, Terraform** | RAG and infrastructure — V0.5 #9 |

---

### v0.1 — Rust, code graph

**Goal:** a working Rust code graph + CLI + MCP for Cursor. **Status:** closed ([V0.1.md](V0.1.md)).

**What is included:**
- Commands: index, find, callers, callees, references, stats, serve, check
- Indexing: files, modules, functions, struct, enum, trait, impl, use/import
- MCP tools: find, callers, callees, references, neighbors
- Storage: SQLite in `.ctxspan/graph.db`
- Testing: a golden graph + a check on [mini-redis](https://github.com/tokio-rs/mini-redis)

**What is not included:** TypeScript, React, Axum, SQL, env, Kafka, blast_radius, embeddings.

**Acceptance criteria:**
- `cargo install` builds the binary
- `ctxspan index` on the test repository takes < 1 minute
- MCP query < 100 ms
- callers are correct on ≥ 5 reference examples
- a README with installation and Cursor connection instructions

**Time estimate:** 4–6 weeks full-time.

### v0.2 — TypeScript + PostgreSQL + MongoDB

**Goal:** a language graph for TS/JS and the **data layer** of the target stack; blast_radius over columns and collections.

**What is added:**
- **typescript-core** — imports, functions, classes, CALLS
- **sql-migrations** — PostgreSQL tables and columns from migration files
- **pg-queries** — `pool.query('SELECT ...')`, SQL strings in Node/Rust code → READS/WRITES
- **mongodb-queries** — `collection('users')`, mongoose model → READS/WRITES on the collection
- **env-vars**
- **axum-routes** — HANDLES; MCP: blast_radius, env_usage, route_to_data (Axum)
- Incremental indexing

**What is not in v0.2:** React, Express, NestJS, GraphQL.

**Status:** closed as a phase — [V0.2.md](V0.2.md). Express HANDLES — v0.3.

**Killer question v0.2:** "What breaks if the `users.user_id` column or a field in the `users` collection is dropped?"

**Time estimate:** +4–6 weeks after v0.1.

### v0.3 — React + Express + NestJS + GraphQL

**Goal:** full-stack on the target stack; chains REST/GraphQL → code → PostgreSQL/MongoDB → React.  
**Status:** closed as a phase — [V0.3.md](V0.3.md).

**What is added:**
- **react-components** — components, hooks, the JSX tree
- **express-routes** — REST → handler
- **nestjs-routes** — decorators → handler
- **graphql** — `.graphql` schema, `@Query`/`@Mutation`, Apollo/NestJS GraphQL → RESOLVES → fn
- **http-client** — fetch/axios → CALLS to a seed `route` / `gql`
- Full-stack fixture + golden graph
- MCP: `route_to_data` for REST (Express/NestJS) and GraphQL

**Time estimate:** +6–10 weeks after v0.2 (four framework extractors + http-client).

### v0.4 — Sequelize, kafkajs, MCP multi-root

**Goal:** the agent sees Kafka topics and Sequelize tables on Lola; in Cursor — the graph of the open repo (not just graph-ai); `route_to_data` shows UI CALLS.  
**Status:** closed as a phase — [V0.4.md](V0.4.md).

**What is added:**
- **sequelize** — model → `table:` + READS/WRITES
- **kafkajs** — a topic literal → `topic:` + PUBLISHES / CONSUMES
- MCP: several graph.db files / selection by workspace root
- `route_to_data`: incoming CALLS (component/hook → route)

**What is not included:** Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, embeddings.

**Killer:** `blast_radius` / `neighbors` from `topic:…`; `route-to-data GET /api/broadcasts/active` includes `PublicModelProfilePage`.

### v0.4.1 — Lola tails

**Status:** closed — [V0.4.1.md](V0.4.1.md). Unique `KafkaTopics.x`; `@InjectModel(Class)` without the `Model` suffix.

### v0.5 — Prisma, Next.js and the rest of the stack outside Lola

**Status:** closed — [V0.5.md](V0.5.md) #1–#9 (2026-08-30). Embeddings / HTTP MCP / rename — only on a separate request.

- **ORM:** Prisma ✅, TypeORM ✅
- **Frontend meta:** Next.js ✅
- **Queues:** RabbitMQ ✅
- **Other databases:** ClickHouse ✅
- **Other HTTP:** Fastify ✅ (Axum HANDLES already in v0.2)
- **Other:** OpenAPI-only ✅ spike without a crate; embeddings closed without code

### Success metrics

| Metric | Target |
|---------|------|
| Indexing 100k lines of Rust | < 30 sec (cold start) |
| MCP query p95 | < 100 ms |
| Precision of callers | ≥ 80% on the test set |
| Demo blast_radius | ≥ 70% correct nodes on the vertical slice |

---

## 9. Competitive landscape

The "code graph + MCP + token savings" market is crowded. ctxspan occupies the **code + system graph** niche — links not only inside the code but also between code, API, database, queues and configuration.

```
                    code only          code + system
                         │                    │
  grep / read files      │                    │
                         │    GraphLens       │
                         │    codegraph       │    ctxspan (goal)
                         │    ctxgraph        │
                         │                    │
  RAG / embeddings  ─────┴────────────────────┴── hybrid (v0.3)
```

Diagram labels: `only code` (left column) and `ctxspan (target)` (right column).

A detailed competitor table is in [LANDSCAPE.md](LANDSCAPE.md).

---

## 10. Current status

| Aspect | Status |
|--------|--------|
| Documentation | Live status in [STATUS.md](STATUS.md). Phases v0.1–v0.9.6 are closed |
| Architectural decisions (ADR) | [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) |
| Source code | CLI, MCP and extractors v0.1–v0.9.6 in the workspace |
| v0.7 | Closed, the production contract |
| v0.8 | Closed, live large stacks |
| v0.9 … v0.9.5 | Closed, usage reports for dmp-backend |
| v0.9.6 | `boundaries` pagination |
| Next | Checking against the idea — [GAPS.md](GAPS.md). A new language and Terraform separately |

**Next:** not Express. Phases up to v0.9.6 are closed. Open tails are in [GAPS.md](GAPS.md).

---

## 11. Related documents

| Document | Contents |
|----------|------------|
| [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) | Architecture, roadmap, ADR |
| [BACKGROUND.md](BACKGROUND.md) | Background, graph vs RAG |
| [V0.1.md](V0.1.md) | v0.1 scope (closed) |
| [V0.2.md](V0.2.md) | v0.2 scope (closed as a phase) |
| [V0.3.md](V0.3.md) | v0.3 scope, acceptance criteria |
| [USER_STORIES.md](USER_STORIES.md) | User stories by version |
| [SCENARIOS.md](SCENARIOS.md) | Concrete scenarios: query → answer |
| [EXTRACTORS.md](EXTRACTORS.md) | The extractor plan |
| [LANDSCAPE.md](LANDSCAPE.md) | Competitors and positioning |
| [GLOSSARY.md](GLOSSARY.md) | Glossary of terms |
| [CONFIG.md](CONFIG.md) | Configuration format |
| [NAMING.md](NAMING.md) | Choosing the name ctxspan |

---

*Live status in [STATUS.md](STATUS.md). Overview updated 2026-12-04: the graph lives in `.ctxspan/graph.db`, phases v0.1–v0.9.6 are closed.*
