# Golden graph — graph-ai

How to store the "expected result" of indexing for tests and CI.

**Decision (N-4):** JSON in git + SQLite only as a working store (not as the reference).

---

## The essence of the decision

| What | Format | Where |
|-----|--------|-----|
| The working graph after `index` | SQLite (`.graph-ai/graph.db`) | Locally, in `.gitignore` |
| The reference for tests | **JSON** | In git, next to the tests or the demo |
| A full SQLite dump | Not used | We do not commit it to the repository |

**Why not pure JSON of the whole graph:** on a large repo the reference would balloon to tens of thousands of nodes — not for git and not for review.

**Why not a SQLite dump:** a PR diff does not show what changed; editing by hand is inconvenient.

**Compromise:** git holds JSON with an **expected subset** of nodes and edges — only what matters for a specific scenario or version.

---

## Principle: a reference per scenario, not a snapshot of the whole repo

One JSON file = one checkable scenario (or one version of the extractors).

Name examples (when the demo appears):

```
golden/
  v0.1-rust.json                # rust-mini CALLS/IMPORTS (v0.1)
  v0.2-sql-migrations.json      # data-slice sql-migrations subset (#3)
  v0.2-pg-mongo.json            # data-slice pg-queries + mongodb-queries (#5)
  v0.2-env.json                 # data-slice env-vars (#6)
  v0.2-axum.json                # data-slice axum-routes HANDLES (#7)
  v0.2-blast-radius.json        # full vertical slice (#10)
  v0.3-express.json             # fullstack-slice express-routes HANDLES
  v0.3-nestjs.json              # nestjs-routes
  v0.3-graphql.json             # gql + RESOLVES
  v0.3-react.json               # component + RENDERS
  v0.3-http.json                # component CALLS route
  v0.3-fullstack.json           # UI → API → handler → data (full slice)
  v0.4-orm-kafka.json           # sequelize table + kafkajs topic (+ InjectModel / KafkaTopics v0.4.1)
  v0.5-prisma.json              # Prisma schema table/column + client READS/WRITES
  v0.5-typeorm.json             # TypeORM @Entity table/column + repo READS/WRITES
  v0.5-nextjs.json              # Next.js App/Pages route + HANDLES
  v0.5-rabbitmq.json            # amqplib exchange/queue/binding + PUBLISHES/CONSUMES
  v0.5-clickhouse.json          # ClickHouse ch_table/ch_mv + client READS/WRITES
  v0.5-fastify.json             # Fastify get/post/register prefix + HANDLES
  v0.6-precision-calls.json / v0.6-precision-handles.json  # precision measurement for CALLS (rust-mini) and HANDLES (fullstack-slice)
  v0.6-mongo.json               # native db.collection + mongoose model/Schema, users + orders
  v0.6-apollo.json              # unique *Document (codegen) → gql:Query.users + UsersPage CALLS
  v0.10-impact.json             # snapshot of the `impact` response (not a `check` golden)
  v0.10.1-graphql-roots.json    # graphql-js namespace root + `extensions` RESOLVES + computed subscription key (P-37)
  v0.10.1-gql-alias.json        # client alias `result: project` → `gql:Query.project` (P-37)
  v0.10.2-graphql-nested.json   # nested operation fields under a root: picks, extensions, spreads, containers (ADR-035)
  v0.10.2-gql-crud.json         # generated CRUD leaf → collection READS/WRITES + declared-method RESOLVES (P-38)
  v0.11-http-call.json          # http_call for unresolved literals (P-09)
  v0.11-workspace-links.json    # normalized workspace artifact (repo names, no timestamps)
```

CI: `graph-ai index . && graph-ai check golden/v0.1-rust.json`  
The `check` command compares SQLite after indexing with the JSON reference.

**Automated tests:** E2E in `crates/ctxspan/tests/` (`golden*.rs`, `regression.rs`) — `init` → `index fixture` → `check golden`. Isolation via `tests/common/mod.rs` (temp `.ctxspan`, not the workspace). With a new scenario — JSON here **and** a test. See [DEV.md § Testing](DEV.md#testing).

`v0.10-impact.json` — a **snapshot of the `impact` response**, not a `check` reference: `ctxspan check` does not read it.
`v0.10.1-graphql-roots.json` — `fixtures/v0.10.1-graphql-roots`: mixin/barrel namespace roots (`gql:Query.account`, `gql:Query.dict`), `extensions` attached with `RESOLVES` 0.90, a computed `[SUBSCRIPTIONS.JOB]` → `gql:Subscription.job` with the `subscribe` filter at 0.70, and a guarded factory (`broken.js`) that must emit nothing. Test: `crates/ctxspan/tests/v0101_graphql.rs` (also asserts the **2-segment** gql subset is exactly the roots; the fixture's mixins add nested children under them since v0.10.2, and the golden stays a subset because extra nodes are allowed).
`v0.10.1-gql-alias.json` — `fixtures/v0.10.1-gql-alias`: the client alias `result: project` collapses to `gql:Query.project` (no `gql:Query.result`), with the component `CALLS` edge.
`v0.10.2-graphql-nested.json` — `fixtures/v0.10.2-graphql-nested` (ADR-035): the default picks, an explicit `pickedQueries` intersected with the names the mixin creates, an unknown pick set (extensions only), an `extensions` member, a `...require('./r/extra')` spread and a local `...obj` spread (the leaf is `DEFINES`-ed by the target module; the barrel form — `...require('./r')` resolving through `r/index.js` — is covered by the unit test `nested_extension_spread_require`), the `mutationsMixin({namespace})` container, the `queryMixin({scope})` container, the `activityLog: queries.activityLog` alias form, a non-literal `namespace` (root only), and an unreadable `...require` (nothing). Test: `crates/ctxspan/tests/v0102_graphql_nested.rs` (also asserts the exact id set).
`v0.10.2-gql-crud.json` — `fixtures/v0.10.2-gql-crud` (P-38): `JobService extends CrudService` with `super('Job')` → `READS collection:Job` 0.85 and `WRITES` for the mutation leaves, `RESOLVES` 0.85 only for the declared `list`; the factory type `Order` → `READS collection:Order` 0.85 by name equality; a second root namespace on the same model (`jobArchive`); an unprovable service → node only, no data edge. The golden also asserts `collection:Job`/`collection:Order` as nodes (the Mongo extractor owns them). Test: `crates/ctxspan/tests/v0102_graphql_nested.rs` (`route-to-data`, `impact`, `coverage`, `explain`).
`v0.11-http-call.json` — a regular `check` reference for `fixtures/v0.11-http-call`: `http_call:` nodes and CALLS.
`v0.11-workspace-links.json` — a normalized artifact: `repos[].root` replaced with names, `generated_at`/`config_hash`/`evidence` dropped. The test `crates/ctxspan/tests/workspace.rs::workspace_links_match_normalized_golden` builds it from two fixture repos.
The test `crates/ctxspan/tests/impact.rs::impact_snapshot_matches_golden` compares the projection of the response
(`changed`, `affected` with `distance`/`relation`/`severity`, `checklist` (ids of the top 10), `severity_counts`,
`worst_severity`, `confidence` (`min`/`median`/`low_edges`/`samples`, rounded to 3 digits),
`test_targets_excluded`, `summary` counters and `unmatched_files`). `stale*`, `index_age_seconds` and raw
floats (`confidence`, `min_confidence`) are not part of the projection.

---

## JSON format (draft)

```json
{
  "version": 1,
  "description": "Expected nodes and edges after indexing demo-server",
  "nodes": [
    {
      "id": "fn:server::routes::users::create_user",
      "kind": "fn",
      "name": "create_user",
      "path": "server/src/routes/users.rs"
    },
    {
      "id": "column:public.users.user_id",
      "kind": "column",
      "name": "user_id"
    }
  ],
  "edges": [
    {
      "src": "fn:server::routes::users::checkout",
      "dst": "fn:server::routes::users::create_user",
      "kind": "CALLS",
      "min_confidence": 0.8
    },
    {
      "src": "fn:server::routes::users::create_user",
      "dst": "column:public.users.user_id",
      "kind": "WRITES",
      "min_confidence": 0.6
    }
  ],
  "options": {
    "allow_extra_nodes": true,
    "allow_extra_edges": true
  }
}
```

### Fields

| Field | Required | Meaning |
|------|-------------|-------|
| `version` | yes | The JSON schema version (currently `1`) |
| `description` | no | A human-readable comment |
| `nodes` | no* | Nodes that **must** be in the graph |
| `edges` | yes | Edges that **must** be there |
| `min_confidence` | no | The minimum confidence of an edge (default 0.0) |

\* For v0.1 only `edges` is enough, if the node ids follow unambiguously from the edges. An explicit `nodes` list is convenient for blast_radius scenarios.

### `options`

| Option | Default | Meaning |
|-------|---------|-------|
| `allow_extra_nodes` | `true` | SQLite may have extra nodes — not an error |
| `allow_extra_edges` | `true` | Extra edges are not an error (extractors improve) |
| `strict_nodes` | `false` | If `true` — extra nodes from the `nodes` list = fail |

**CI logic:** the reference sets a **minimum** ("this must be there"), not a byte-for-byte equality of the whole graph. That makes extractor evolution easier without constantly rewriting the reference.

---

## How `graph-ai check` works

```
1. index the repository → SQLite
2. load golden/*.json
3. for each edge in the JSON:
     is (src, dst, kind) present in SQLite?
     confidence >= min_confidence?
4. for each node in the JSON (if strict):
     is the id present in SQLite?
5. exit 0 / 1 + a human-readable diff on stdout
```

An example of the output on an error:

```
FAIL golden/v0.1-rust-callers.json
  missing edge: fn:server::checkout -[CALLS]-> fn:server::create_user
  low confidence: fn:server::retry -[CALLS]-> fn:server::create_user (0.55 < 0.8)
```

---

## Identifiers

The format of `id`, `src`, `dst` — per [NODE_IDS.md](NODE_IDS.md): `kind:qualifier`.

---

## When to update the reference

| Situation | Action |
|----------|----------|
| Fixed an extractor bug — the graph became **more correct** | Update the JSON in the same PR |
| Added a new scenario | A new file in `golden/` |
| Refactored the demo (renamed a fn) | Update the ids in the JSON |

The `graph-ai golden update golden/foo.json` command (later) — dump the current edges from SQLite into JSON for manual editing. Not an automatic commit without review.

---

## Relation to the demo

We are **not designing** the demo repository yet (N-5).  
When it appears — JSON references live in its root, or in graph-ai under `fixtures/` / `demo/`.

Kafka and RabbitMQ — **separate** golden files (N-1).

---

## What we do not do

- We do not store `.graph-ai/graph.db` in git
- We do not use a SQL dump as the reference
- We do not require a full match of the entire repository graph

---

## ADR

**ADR-013 (N-4):** the reference is a JSON scenario-subset in git; SQLite is runtime only; `check` verifies "the expected edges are there", with a strict option.

See [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md) — N-4 is closed.
