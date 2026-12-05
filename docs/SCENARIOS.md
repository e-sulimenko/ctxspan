# Usage scenarios — graph-ai

Concrete situations: what a person or an agent asks, what graph-ai does, what comes out.

The phase is given per the roadmap: **v0.1** (Rust code only), **v0.2** (system slice), **v0.3** (Express, NestJS, GraphQL, React), **v0.4** (Sequelize, kafkajs, MCP multi-root), **v0.4+** (RabbitMQ, Prisma, …).

---

## 1. "Who calls this function?" (v0.1)

**Context:** refactoring `process_order`, the blast radius at the code level must be understood.

**Agent request (MCP):** `callers("process_order")`

**graph-ai answer:**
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

**Next the agent:** opens 2 files instead of grepping the whole repo.

---

## 2. "Can this struct be deleted?" (v0.1)

**Request:** `references("LegacyConfig")`

**Answer:** a list of all references + the `references` count.

**If empty (with confidence ≥ 0.8):** the agent suggests deleting, but with the caveat "check macros and reflection manually".

---

## 3. "Show the context around a symbol" (v0.1)

**Request:** `neighbors("create_user", depth=2, edge_kinds=["CALLS", "IMPORTS"])`

**Answer:** a subgraph of ~15–30 nodes — the call chain and imports.

**Why:** one call instead of ten `callers`/`callees`/`read file`.

---

## 4. "What breaks if the user_id column is deleted?" (v0.2) ⭐

**Context:** a DB migration, the full trail is needed.

**Request:** `blast_radius("users.user_id")`

**Expected graph:**
```
users.user_id (SqlColumn)
  ← WRITES ← save_user() ← HANDLES ← POST /users
  ← READS  ← get_user_profile() ← HANDLES ← GET /users/{id}
  ← READS  ← analytics_worker() ← CONSUMES ← queue: user.events
```

**Answer:** an ordered list of nodes with `kind`, `confidence`, `provenance`.

**Important:** the text "7 nodes may be affected", not "safe" / "full list".

---

## 5. "Which code reads JWT_SECRET?" (v0.2)

**Request:** `env_usage("JWT_SECRET")`

**Extractors:**
- `std::env::var("JWT_SECRET")` in Rust
- `process.env.JWT_SECRET` in TS (v0.2)
- a mention in `.env.example` (EnvVar node, CONFIGURES edge)

---

## 6. "Where does POST /users go?" (v0.2+)

**Request:** `route_to_data("POST /users")`

**Chain:** HttpRoute → handler fn → WRITES → column/collection

**v0.2:** Axum. **v0.3:** the same tool for Express and NestJS; for GraphQL the origin is `gql:Query.name` / `gql:Mutation.name` (RESOLVES → fn → READS/WRITES).

---

## 7. Kafka: who writes to the user.created topic? (v0.4)

**Nodes:** `topic:user.created`

**Edges:** PUBLISHES ← functions with `producer.send({ topic: "user.created", ... })` (kafkajs literal)

**Request:** `neighbors("topic:user.created", edge_kinds=["PUBLISHES", "CONSUMES"])`

Checklist: [V0.4.md](V0.4.md) #6.

---

## 8. RabbitMQ: who listens to the email.send queue? (v0.4+)

**Difference from Kafka:** exchange, queue, binding are needed.

**Example graph:**
```
publish_email() --PUBLISHES--> Exchange:notifications
Exchange:notifications --BINDS--> Queue:email.send
Queue:email.send --CONSUMES--> send_email_handler()
```

**Request:** `neighbors("Queue:email.send", depth=3)`

**Extractors:** lapin/amqp-client strings, queue declarations in code, rabbitmq definitions JSON, docker-compose env `RABBITMQ_*`.

---

## 9. React: where is the UserCard component used? (v0.3)

**Request:** `references("UserCard")` + `neighbors(..., edge_kinds=["RENDERS"])`

**Nodes:** ReactComponent, imports, JSX `<UserCard />` in parents.

**Difficulty:** re-export, lazy `React.lazy`, dynamic component — low confidence.

---

## 10. Full-stack: from a button to the DB (v0.3)

**Question:** "What happens on Submit in the registration form?"

**Chain (v0.3 ideal):**
```
component:web/src/RegisterForm.tsx#RegisterForm
  --CALLS--> route:POST /api/register     # fetch/axios literal
  --HANDLES--> fn:…#registerUser
  --WRITES--> column:public.users.user_id
```

**Reality:** the agent opens a file by `path` and `line` from the answer. Queues `PUBLISHES` / `CONSUMES` have existed since v0.4.

---

## 11. CI: the graph did not break after an extractor change (v0.1+)

**Command:** `ctxspan check fixtures/golden/v0.3-fullstack.json` (after `index`)

**Comparison:** the current graph vs golden JSON.

**On a mismatch:** CI fails, the maintainer looks at the edge diff.

---

## 12. Monorepo: a dependency between a crate and the frontend (v0.4+)

**Context:** Rust workspace + `packages/web`.

**Request:** `boundaries("crate:api-server")` — what the crate imports / who imports the crate.

**Later:** an OpenAPI link from the api-server crate ↔ the generated client in web.

---

## Matrix: scenario × version

| # | Scenario | v0.1 | v0.2 | v0.3 |
|---|----------|------|------|------|
| 1 | callers | ✅ | ✅ | ✅ |
| 2 | references / deletion | ✅ | ✅ | ✅ |
| 3 | neighbors | ✅ | ✅ | ✅ |
| 4 | blast_radius of a column | ❌ | ✅ | ✅ |
| 5 | env_usage | ❌ | ✅ | ✅ |
| 6 | route_to_data (Axum / Express / NestJS / gql) | ❌ | Axum | ✅ |
| 7 | Kafka | ❌ | ❌ | v0.4 |
| 8 | RabbitMQ | ❌ | ❌ | ❌ (v0.4+) |
| 9 | React components | ❌ | ❌ | ✅ |
| 10 | Full-stack chain (UI → API → DB) | ❌ | partially | ✅ |
| 11 | CI golden graph | ✅ basic | ✅ | ✅ |
| 12 | Monorepo boundaries | ❌ | partially | `boundaries` exists; no OpenAPI client |

The matrix above stops at v0.3. Phases v0.4–v0.8 are closed: Sequelize, Kafka, Prisma, Next.js, TypeORM, RabbitMQ, ClickHouse, Fastify, Redux, Apollo. The live list is in [STATUS.md](STATUS.md).

---

## Demo repo (deferred)

Designing the demo repository — **after v0.1** or before v0.2.

Fixed in advance:
- Kafka — mini-demo / golden in **v0.4** ([V0.4.md](V0.4.md) #7); RabbitMQ — a separate mini-demo in **v0.4+**.
- React / Express / NestJS / GraphQL — demo and golden in **v0.3** (`fixtures/fullstack-slice/`).
- Node identifiers — see [NODE_IDS.md](NODE_IDS.md).
