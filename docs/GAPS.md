# Product review against the original idea

> **Date:** 2026-12-03. This is an overview, not a work plan and not a new phase.  
> Reviewed: [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md), [USER_STORIES.md](USER_STORIES.md), [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md), [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md), [SCENARIOS.md](SCENARIOS.md), the closed [V0.7.md](V0.7.md) and [V0.8.md](V0.8.md), the node schema in `crates/ctxspan-core` and the set of MCP tools.  
> The v0.1–v0.9.6 checklists are closed and are not reopened here. Below is where the whole service diverges from the idea of "a short system graph for an agent".

---

## What already matches the idea

The idea was: one local binary, a code and system graph in SQLite, traversal in memory, the agent gets a short JSON and opens a few files.

This exists:

- CLI and MCP stdio. Tools: `find`, `callers`, `callees`, `references`, `neighbors`, `blast_radius`, `route_to_data`, `env_usage`, `coverage`, `stats`, `shared`, `boundaries`. The package delivered to the model is the CLI `span`, not a tool.
- System edges: `HANDLES`, `READS` / `WRITES`, `PUBLISHES` / `CONSUMES`, `RESOLVES`, `RENDERS`, `USES_HOOK`.
- `blast_radius` answers "possibly affected" and never says "safe".
- Limit 50, the `partial` flag, `confidence` on edges. `callers` / `callees` have confidence in the answer.
- Incremental `index` by file hash. After a repeated `index`, petgraph in an already running `serve` is reloaded.
- The v0.2–v0.5 roadmap stack: Rust, TS/JS, React, Express, NestJS, GraphQL, PostgreSQL, MongoDB, Prisma, TypeORM, Sequelize, Next.js, Fastify, Kafka, RabbitMQ, ClickHouse, Redux.
- The live OSS in v0.7 and v0.8 passed their gates. Precision on a slice of up to 20 edges ≥ 0.80.

---

## 1. The agent may never open the graph

The original scheme: the agent asks a structural question and gets a subgraph. MCP-first in [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) assumes the model will call the tool on its own.

In practice the model may ignore MCP. The only place where the graph reaches the prompt before the model is the OpenCode plugin: it calls `ctxspan span` on the message text. Other harnesses (Cursor, Claude Code and any that follow) still rely on a voluntary tool call.

`span` is not the promised `get_context` yet. It fires when the text already contains a symbol, route, env var, path or node id. The question "where is authorization", without those anchors, does not touch the graph. `get_context` never appeared as a tool, neither in the overview nor in OQ-12. Embeddings, which were supposed to find an anchor by meaning, were closed without code (OQ-14, v0.5 #9).

**Done for OpenCode.** This is the only harness of the product. `ctxspan setup` installs the plugin, the plugin calls `ctxspan span` before the model and puts the package into system. An empty span adds nothing. No binary, no graph or a non-zero code — one line in system. MCP remains for targeted questions.

Other harnesses are not considered part of the product: there it is still only a voluntary tool call. A question without a symbol, route, env var, path or node id does not touch the graph. Embeddings and `get_context` were never started.

---

## 2. The answer has no location in the file

The overview, OQ-13 and the draft schema in the knowledge base promise `path` and a line. The callers example contains `"line": 88`.

**Done.** A node stores `line` (1-based). An edge stores `source_path` and `source_line`. In the answer a symbol has `line`, and `callers` / `callees` also have `call_line` (the call site). An edge has `extractor`, `file`, `line` in `provenance`. The SQLite schema is version 3; an old graph is upgraded when opened.

The line is written by extractors that have a tree-sitter node in hand: Rust, TS (symbols, CALLS, IMPORTS, inheritance, http-client), Axum, Express, Nest, Fastify, Next, React, GraphQL resolvers, SQL queries in code, Mongo, env from code, Sequelize, Kafka, Prisma client, TypeORM, RabbitMQ, ClickHouse client, Redux.

Without a line remain parses that have no syntax node: SQL migrations, Prisma models and columns, ClickHouse tables in `.sql`, GraphQL schema typedefs, `DOCUMENTS` from `.env.example`. `rule_version` was not invented. There is no separate `verify_edge` tool: the agent opens `path` and `line` itself.

**One `path` per node (P-10).** The same `column:` id can come from an SQL migration and a Prisma schema; a node stores exactly one `path`, so the last extractor becomes the owner. Consequence: `impact --files prisma/schema.prisma` sees only some of the columns in that file and may not raise the clients of the changed field (`impact --files <client>.ts` works fully). This is a limitation of node provenance, not of P-10; the follow-up is a `path` per emission site or matching `--files` against all sites.

---

## 3. A gap is easy to read as "nothing is affected"

The skip policy is deliberate: macros, `dyn`, ident, templated URLs, dynamic routes, SQL via `format!`, Go. For heuristics this is correct, and v0.7 explicitly moved this out of the "done" criterion.

The hole is elsewhere. The gates measure precision on a slice of up to 20 edges. False gaps do not fail the gate. `coverage` sees a route with no `HANDLES` at all and a table with no `READS`/`WRITES` at all. A table with one static read and five dynamic ones is not counted as a hole. An empty `blast_radius` then looks like a small radius, although the advisory line says "static analysis". `coverage` does not count columns at all (`coverage_holes` looks at route/table/ch_table/collection/gql): an untouched column is visible as `blast-radius column:…` → `status: unlinked`, `partial: true`, not as a hole in `coverage`.

**Done.** `blast_radius` and `route_to_data` write `omitted_by_limit` (how many neighbors the traversal saw and did not return because of the limit) and `unlinked`. If `unlinked` is present, `partial` becomes true, and `summary` in `blast_radius` repeats the same phrase. `ctxspan span` puts it into `limits`.

**Done in P-07.** `ctxspan explain` (CLI and MCP) shows the edges of one node with `extractor`, `path:line`, `confidence`, a fixed `why` and a list of the documented blind spots of the extractors involved. `doc: null` — the extractor has no recorded "Does not see"; an empty edge list is not proof that no relation exists.

`unlinked` is set when the start of the traversal lacks the static edges without which an empty answer cannot be read as a radius:

- `column` / `table` / `collection` / `ch_table` / `ch_column` / `ch_mv` without incoming `READS` and `WRITES`;
- `env` without incoming `READS`;
- `topic` / `queue` / `exchange` without incoming `PUBLISHES` and `CONSUMES`;
- a route without outgoing `HANDLES`, a GraphQL operation without outgoing `RESOLVES`;
- a route or operation with a handler but without `READS` / `WRITES` / `PUBLISHES` / `CONSUMES` on the path.

Since v0.9.5 the reason is machine-readable: `route_to_data` returns `unlinked_kind` = `no_handler` (no `HANDLES`), `no_resolver` (no `RESOLVES`), `no_data` (the handler exists, but there is no static data on the path), `external` (the chain ended at a client of another service / ClickHouse / blockchain / outbox) or `test_fixture` (the node is declared in a test file) — the `note` text remains for humans.

The phrase does not say that the change is safe. No counter of skipped `format!` and idents was invented: the extractor does not record such places.

**Generic model handle (v0.9.4).** A special case of the same gap: a base service holds the model at runtime (`CrudService` + `this._model`), and a subclass passes the model name to the constructor (`class JobService extends CrudService { constructor() { super('Job'); } }`). On dmp-backend this is 27 subclasses: 21 collections stay without `READS`/`WRITES`, and 37 of 47 routes do not reach the data within three hops. This is not an extractor defect: `this._model` in a base method is one node for all subclasses, and a static edge from it into every model would turn the `blast_radius` of any collection into the entire service layer. The exact solution is nodes of inherited methods per subclass (`fn:...#JobService.getById` → `collection:Job`) and selecting such a node by the receiver type in CALLS; this changes the order of extractors (TS goes before Mongo) and the shape of the graph. Deferred until a second real repository with the same pattern: in Nest `@InjectModel`/`@InjectRepository`, TypeORM, Sequelize and Prisma the model is static and already visible to the graph.

**One pair as the sample.** The test `literal_query_is_kept_and_interpolated_query_is_absent`: a `SELECT` literal gives `READS`, a template with a single interpolation does not. On these two sites the graph holds 1 of 2. This is not a gate and not a share over the repository. A node with a single static edge still looks complete.

---

## 4. The graph lies until it is rebuilt

The idea of incrementality is that the developer edits code and the graph catches up. Previously only an explicit `ctxspan index` caught up. There is still no git hook.

A repeated `index` on an unchanged repo is fast. A cold index of large repos from v0.8 takes minutes (Vendure 205 s, Langfuse 407 s). This is acceptable as a full run and bad as something a human has to remember themselves.

**Done.** Every CLI and MCP answer gets `stale: true`, `stale_reason` and `index_age_seconds` if the oldest index in the selection is more than an hour old (`STALE_INDEX_AFTER_SECONDS` = 3600) or the graph has no `indexed_at`. A fresh answer does not contain these fields. `ctxspan span` puts the same mark on the package. If there were anchors in the text, and the package is empty and the index is old, only that mark goes out instead of silence.

**Done for catching up as well.** `ctxspan watch` indexes the repository once and repeats the incremental `index` after a batch of changes (400 ms pause). Events inside `.ctxspan/`, `.git`, `target` and `node_modules` do not trigger a run. There is no git hook: a cold index of large repos takes minutes, and it cannot be attached to every commit. Watch is a separate process; it has to be started.

OQ-22 (lazy `serve`, snapshot) was not touched. On this repository's graph the thresholds are not met.

---

## 5. Several services — several unrelated graphs

OQ-7 and scenario 12 promised a link between repositories: the same Kafka topic, the same HTTP contract, a package boundary. Scenario 12 names the `boundaries` tool directly.

Right now several `--config` means several separate graphs. The same name in two graphs gives `partial` and a `root` field. There is no edge between repositories. Ids are not prefixed, graphs are not merged. Within a single monorepo there is no query "what imports this package". OpenAPI remained a spike without a crate; a generated client is not linked to the server by the specification.

**Done.** `shared` (CLI and MCP) groups nodes with the same `topic:`, `route:` or `env:` id across the loaded graphs. Every occurrence has `root`, `path` and `line`. `matched: true` when that id exists in more than one graph. Databases are not merged, there are no edges between repositories. A function with the same short name does not get into the answer.

**P-09 — cross-repo impact.** `ctxspan workspace link` builds a separate `workspace.json` from auto-links (topic/env/http/data/package) and explicit `links:`; `impact --workspace` follows them and returns `cross_repo`, `link_kind`, `via_links`, `workspace.stale`. These are static edges, not runtime traffic: an empty cross-traversal is still `advisory`, not "safe". `graph.db` files are not merged, ids are not prefixed. Freshness is per repo's `indexed_at`; `--no-refresh` leaves the old artifact with `partial: true`. An OpenAPI spec without route nodes and `route↔route` are not linked automatically.

**Done for the package as well.** `boundaries` (CLI and MCP) for `pkg`, `crate` or `mod` returns `imported_by` and `imports`: only `IMPORTS` edges that cross the boundary. Since v0.9.4, `imported_by_total`/`imports_total` sit next to them — how many there were before the cut at `limit` (for example, `pkg:mongoose` has 50 of 176). Since v0.9.6 there is pagination: `offset` in CLI and MCP, pages of 50 from the sorted id set, `next_step` hints at the next page — the cut is no longer a dead end. An internal import of a module into its own symbol is not included. There is no `crate:` node in the extractor: the query `crate:api` takes the id prefix `api` and `api::`.

The OpenAPI client is still not linked to the server.

---

## 6. A new language and a new framework change the core

The "plugin = crate" principle is half done. An extractor is a trait, languages and frameworks live in separate crates. The list that `index` actually runs is hard-coded in the CLI. A third-party extractor will not be picked up without editing that list. This is why US-4.5 (the community adds a language) is not closed.

Go, Python, Java are not read by the indexer. In v0.8 ClickHouse PeerDB in Go is explicitly out of scope: the R4 gates were removed, not passed. The target node set from the overview is wider than code: gRPC, feature flags, Docker, Kubernetes, Terraform. OQ-11 put the Terraform and Kubernetes names at v0.3. That layer does not exist. Avro and Protobuf from OQ-10 do not exist either.

**Improve only if users need this stack:** loading extractors without editing the CLI, then one language or one infrastructure source, not the whole list at once. The list from the overview is the target picture, not a debt of the closed phases.

---

## 7. Delivery and verification that the idea considered part of the product

- Scenario 11: `ctxspan check` fails CI. The command exists, and the workflow calls it via `cargo test --workspace`.
- The overview promises a one-command install and a `.graph/` directory. In fact the directory is `.ctxspan/`; publishing the binary and crates.io are deliberately outside v0.7. While there is nowhere to download the file, "one binary" only exists for whoever built it themselves.
- The repository name `graph-ai` for the product ctxspan is open decision OQ-3 until the release. It does not affect how the graph works, but it affects the documents: some texts still say `graph-ai index` and `.graph-ai/`.

**Done.** [.github/workflows/ci.yml](../.github/workflows/ci.yml) runs `cargo test --workspace` on push and pull request. The E2E inside that run invoke `ctxspan check` on the golden. The OpenCode plugin tests are included as well.

**Done for a per-OS file.** [.github/workflows/release.yml](../.github/workflows/release.yml) on a `v*` tag builds `ctxspan` for Linux x86_64, macOS aarch64 and Windows x86_64 and puts the binaries into a GitHub Release. This workflow has not been run on GitHub yet: a tag is needed. crates.io is not published. The repository name `graph-ai` has not changed.

---

## Documents that described a different product

**Fixed 2026-12-03.** The overview no longer stores the graph in `.graph/` and no longer calls Express the next step. The CLI in the overview includes `blast-radius`, `coverage`, `span`, `watch`. There is no `get_context` in MCP. Knowledge base: the roadmap after v0.8, the schema with `line` / `source_line`, `notify` only in `ctxspan watch`, `rayon` is not listed. Scenarios: the agent opens `path` and `line`, and below the matrix there are the closed v0.4–v0.8. Stories: the `ctxspan` commands, the `.ctxspan/` directory, US-6 and US-7.3 are marked as deferred in the header.

The live status is still [STATUS.md](STATUS.md). The scenario matrix still lists only the early phases — the addition below it is not a new matrix.

---

## What not to count as a hole

This is closed by a decision, not forgotten:

- embeddings and HTTP MCP;
- tsc and rust-analyzer, while unique-name is enough at the gates;
- lazy `serve` and snapshot, while the OQ-22 thresholds are not met;
- secret values in the graph;
- the phrase "can be deleted";
- one hundred percent of the repository's routes and tables;
- code snippets in an MCP answer: by OQ-13 they should not be there;
- the generic model handle in a base CRUD service (`this._model` + `super('Model')`): a known blind spot, the solution is deferred until a second repository with the same pattern (see §3).

---

## In what order it makes sense to touch this

If the goal is for the service to match the original idea, rather than to close another phase of the stack:

1. A file location is available for tree-sitter nodes: `line`, `call_line`, `provenance.file` / `line`. Without a line remain migrations, the Prisma schema, ClickHouse `.sql`, GraphQL typedefs and `.env.example`.
2. An honest incomplete result — an empty traversal no longer looks like a small radius (`omitted_by_limit`, `unlinked`, `partial`). On the "SQL literal / one interpolation" pair the graph holds 1 of 2. A node with a single static edge still looks complete.
3. Freshness is in the answer: `stale` when the index is older than an hour or has no timestamp. `ctxspan watch` catches up with edits while the process is running. There is no git hook.
4. A call before the model exists in OpenCode: the plugin calls `ctxspan span`. Other harnesses are not the product. A question without an anchor does not touch the graph.
5. CI on the golden exists: `.github/workflows/ci.yml`. Binary publishing — `.github/workflows/release.yml` on a `v*` tag. It has not been run on GitHub yet.
6. `shared` matches `topic` / `route` / `env`. `boundaries` shows who imports `pkg` / `crate` / `mod` and what it imports. `workspace` links separate repositories with static cross-repo edges and honestly marks them stale. The OpenAPI client is not linked. A new language, Terraform and embeddings — only by a separate decision.
