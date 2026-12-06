# Node identifiers — graph-ai

Rules for naming nodes in the graph. Format: **`kind:qualifier`**, separator **`:`**.

An identifier:
- is **unique** within one indexed repository;
- is **stable** across indexer restarts (if the code did not change);
- is **human-readable** and suitable for MCP answers.

---

## Common format

```
<kind>:<qualifier>
```

| Part | Meaning |
|-------|----------|
| `kind` | Node type, lowercase, no spaces (`fn`, `struct`, `column`, `topic`) |
| `qualifier` | A path or name in the namespace of this type |

**Examples:**
```
fn:my_crate::routes::users::create_user
column:public.users.user_id
topic:user.created
queue:email.send
exchange:events
component:web/src/RegisterForm.tsx#RegisterForm
env:JWT_SECRET
route:POST /api/users
```

---

## Code (Rust)

### Modules and files

| kind | Format | Example |
|------|--------|--------|
| `file` | path from the repo root | `file:server/src/main.rs` |
| `mod` | crate path | `mod:my_crate::routes::users` |
| `crate` | crate name | `crate:server` |

### Rust symbols

| kind | Format | Example |
|------|--------|--------|
| `fn` | `crate::path::name` or `crate::path::Type.method` | `fn:server::create_user`, `fn:server::User.save` |
| `struct` | `crate::path::Name` | `struct:server::models::User` |
| `enum` | `crate::path::Name` | `enum:server::models::OrderStatus` |
| `trait` | `crate::path::Name` | `trait:server::storage::UserRepo` |
| `impl` | `crate::path::Type` | `impl:server::models::User` |
| `const` | `crate::path::NAME` | `const:server::config::MAX_RETRIES` |
| `macro` | `crate::path::name!` | `macro:server::utils::hash_password!` |

**Rules:**
- The path segment separator is `::` (as in Rust).
- For symbols inside an `impl`, the method is stored as `fn:...` (not a separate `method` kind). The qualifier is `Type.method` (a dot, like TS `Class.method`): `impl User { fn save }` → `fn:server::User.save`, `name`: `User.save`. A free `fn save` → `fn:server::save`. Traits are not in the id (`impl Drop for G { fn drop }` = `fn:…::G.drop`).
- If there is a single crate, we still include the crate prefix for stability in a monorepo.

### TypeScript / JavaScript (v0.2+)

| kind | Format | Example |
|------|--------|--------|
| `fn` | `file#exportName` | `fn:web/src/api/users.ts#createUser` |
| `class` | `file#ClassName` | `class:web/src/models/User.ts#User` |
| `mod` | file path without the extension | `mod:web/src/components/UserCard` |
| `pkg` | npm package name | `pkg:pg`, `pkg:@nestjs/common` |

For a default export: `fn:web/src/App.tsx#default`.

Path aliases (`@/util`) are resolved **at indexing time** into the real file; the id keeps the file path, not the specifier (`fn:src/util.ts#helper`, not `fn:@/util#helper`).

Bare package (`import … from 'pg'`, `'lodash/fp'`, `'@nestjs/common'`): a `pkg:<name>` node (no version, no `node_modules`). Subpath → package name (`lodash/fp` → `pkg:lodash`). A specifier `@/` without a mapping is not a package.

**Heritage (v0.3.1):** `class Admin extends User` → `class:file#Admin -[EXTENDS]-> class:file#User`, if the target is a unique `class:` in the seed (same file first, otherwise exactly one `#User`). `implements User` with a unique class → `IMPLEMENTS`. There is no `interface` kind: `implements IFoo` without a class `IFoo` — no edge. `extends React.Component` / `foo.Bar` — skip. Direction: descendant → ancestor.

**Object-literal functions (v0.9):** object property functions get an id from the **top-level key** in the file, not from the container variable: `module.exports = { accessRequests: { resolve() {} } }` → `fn:file#accessRequests.resolve`; `field: () => {}` → `fn:file#field`; `export const handler = () => {}` / `exports.handler = fn` → `fn:file#handler`. A local const object of a resolver (`const accessRequestCreate = { async resolve() {} }`, exported as shorthand) gives `fn:file#accessRequestCreate.resolve`; resolvers inside `fields: () => ({...})` are named the same way. These ids are stable when the container is renamed and do not depend on whether the object is assembled in `module.exports`, `export default` or assigned to a variable.

---

## React (v0.3)

| kind | Format | Example |
|------|--------|--------|
| `component` | `file#ComponentName` | `component:web/src/RegisterForm.tsx#RegisterForm` |
| `hook` | `file#hookName` | `hook:web/src/hooks/useAuth.ts#useAuth` |

JSX has no separate kind: the `RENDERS` relation goes between `component:*` nodes.

Built-in `useState` / `useEffect` are **not required** to be nodes in v0.3; custom hooks are.

---

## API

| kind | Format | Example |
|------|--------|--------|
| `route` | `METHOD path` | `route:POST /api/users` |
| `http_call` | `METHOD path` | `http_call:POST /api/users` |
| `gql` | `OperationType.name` | `gql:Query.users`, `gql:Mutation.createUser`, `gql:Subscription.userAdded` |
| `gql` (nested, v0.10.2) | `OperationType.root[.container].field` | `gql:Query.job.list`, `gql:Mutation.audienceQuery.advertiser.create` |
| `gql_op` | `OperationName` | `gql_op:DataLabProjects` — a named client document whose root field shares a node with other operations |
| `gql_type` | `TypeName` | `gql_type:User` |

`http_call` (P-09) is a **client** call for which this repo has no `route:`: a literal `fetch` / `axios` / `apiClient({url,method})`. One node per `METHOD path`, CALLS from the enclosing `fn`/`component`/`hook`. If a route is found, there is no node — only CALLS to `route:`. Dynamic URLs and non-URL literals do not create a node.

REST: the method is uppercase. GraphQL (v0.3): `Query`, `Mutation`, `Subscription` + field name. OpenAPI-only — spike v0.5 #8 without a crate (ADR-027).  
The schema type kind is **`gql_type`**, not `gql:Type.User`.  
**`gql` is a root operation first (v0.10.1, [ADR-034](KNOWLEDGE_BASE.md#adr-034-graphql-gql-nodes-are-root-operations-nested-resolvers-are-attached-not-promoted-p-37)); nested fields are implementation-level nodes (v0.10.2, [ADR-035](KNOWLEDGE_BASE.md#adr-035-field-level-gql-nodes-under-a-root--p-38-generated-crud--collection)).** A namespaced schema (`queryMixin`/`mutationsMixin`, a barrel) yields one `gql:<Type>.<root>` (2 segments, byte-identical to v0.10.1); the fields the mixin builds are children: `gql:<Type>.<root>.<field>` and, for a literal inner container (`namespace`/`scope`), `<Type>.<root>.<container>.<field>` (at most 4 segments, i.e. 3 dots, after `gql:`). The root keeps its aggregate `RESOLVES` (`commonResolve` plus every explicit `extensions` resolver); each child gets `CONTAINS` from its parent (0.90), `DEFINES` from its own declaring file (0.85) and its precise `RESOLVES`. A container (`Mutation.audienceQuery.advertiser`) is a `gql` node too, so `404 = 125 roots + 274 three-segment + 5 four-segment` on dmp-backend. Field names are never de-capitalized (`getDistinctByRegex`). If the namespace name — or an inner `namespace`/`scope` literal — cannot be proven, that level is not emitted (false negative over false positive).  
Generated CRUD children (`get`/`list`/`getDistinctByRegex`, `create`/`replace`/…/`remove`) carry a direct `READS`/`WRITES` edge to the service's `collection:<Model>` when the type is provably bound to one (P-38); no collection node is invented. An inherited method gets no `RESOLVES` (only a class that *declares* it does). The generated-name convention is an assumption: the name comes from the shared mixin helper, the line is the mixin call (or the pick literal).  
The client `gql:` id is a **contract** `Type.rootField`; the node name is the author's operation. If several documents use the same root field (a common Relay-like `result`), each operation gets an addressable `gql_op:<OperationName>` and an `ALIASES → gql:` edge. For a single document no alias is created. An alias (`result: project`) is not part of the identity: the id uses the field after the colon, so `result: project` is `gql:Query.project`, not `gql:Query.result`. The frontend extractor keeps emitting 2-segment ids only, so client↔backend matching is unchanged by nested nodes.  
One `route:METHOD path` can have several HANDLES (Next + Fastify + Express on the same URL); the node's `path` is the first extractor's file (ADR-030).

### Express: inline handler (v0.9.2)

The final anonymous route handler (`router.post('/job/:id', mw, async (req, res) => {})`) gets a synthetic `fn` named after the route itself:

| Source | Id |
|----------|-----|
| `router.post('/job/:id', mw, async (req, res) => {})` | `fn:src/routes/index.ts#POST /job/:id` |
| `app.get('/users', (req, res) => {})` | `fn:src/app.ts#GET /users` |

The path in the name is the route **before** mounting (prefixes come from the `HANDLES` edge), `line` is the start of the inline function. This way `HANDLES` does not point at middleware. CALLS from the body of an inline handler are not extracted yet.

### Next.js (v0.5)

No new kind: the same `route:METHOD path` as Express/Nest.

| Source | Id |
|----------|-----|
| `app/api/users/route.ts` `export async function GET` | `route:GET /api/users` HANDLES `fn:…#GET` |
| `app/api/users/[id]/route.ts` | `route:GET /api/users/:id` (`[...slug]` → `:slug*`) |
| `app/(shop)/users/page.tsx` default export | `route:GET /users` (groups `(name)` and `@slot` are not in the path) |
| `pages/api/health.ts` default export | `route:GET /api/health` |

`src/app/…` — the same URL. `layout.tsx` / `_lib` / intercepting `(.)` — do not emit. Pages UI `pages/index.tsx` → `GET /`. Pages API without an explicit method export — GET only. We do not duplicate the React extractor (no new `component:`).

Confidence: HANDLES 0.90. Extractor `nextjs`.

### Fastify (v0.5)

No new kind: the same `route:METHOD path` + HANDLES as Express/Nest (ADR-026).

`fastify.get/post/…('/path', handler)` — path literal, the last identifier. `fastify.route({ method, url, handler })`. `register(plugin, { prefix: '/api' })` — the prefix applies to routes inside the plugin (inline function or same-file ident). Ident path / anonymous handler — skip.

Confidence: HANDLES 0.90. Extractor `fastify`.

---

## Database

| kind | Format | Example |
|------|--------|--------|
| `table` | `schema.table` | `table:public.users` |
| `column` | `schema.table.column` | `column:public.users.user_id` |
| `migration` | file name | `migration:server/migrations/001_users.sql` |

The default schema is `public` if not specified in the SQL.

### Sequelize (v0.4)

No new kind: the model → the same `table:schema.table` as sql-migrations.

| Source | Id |
|----------|-----|
| `@Table({ tableName: 'users' })` / `@Table('users')` | `table:public.users` |
| `sequelize.define('User', …, { tableName: 'users' })` | `table:public.users` |
| `Model.init(…, { tableName: 'users' })` | `table:public.users` |

If the literal already contains a `.` (`analytics.events`) — the qualifier is used as is, without the `public.` prefix. Ident / template with `${}` — do not emit. We do **not** guess a class name without `tableName` (no pluralize).

READS/WRITES: seed `fn` (including `Class.method`) → `table:…`. We do not emit columns: the ORM gives no column literal; field-level for Sequelize is a separate follow-up (Sequelize column edges).

### Prisma (v0.5)

No new kind: `model User` → `table:` / `column:` like sql-migrations.

| Source | Id |
|----------|-----|
| `model User { @@map("users") }` | `table:public.users` |
| `model User { email String }` | `column:public.users.email` (or `@map("…")`) |
| `@@schema("analytics")` + `@@map("events")` | `table:analytics.events` |

Without `@@map` the table = **model name** (`User`, no pluralize). Relation fields (`@relation`, `Post[]`) are not columns. Client: a unique camelCase delegate `prisma.user.findMany` / `this.prisma.user.create` → READS/WRITES on `table:`. Ident `@@map(dynamic)` — treated as the model name.

Field-level (v0.10): `select` / `include` → READS on `column:` (a nested relation-`select` — the target model's columns, 0.75); `where` / `orderBy` / `having` / `cursor` / `distinct` / `by` → READS 0.75; `data` / `create` / `update` / `upsert` → WRITES. The key must be a scalar/enum field of the model: `@map` is taken into account (`email` → `column:…email_address`); dynamic/spread/computed keys, `undefined` and an unknown field give no edges. The table edge remains.

Confidence: schema CONTAINS 0.95; READS 0.80; WRITES 0.85; field READS 0.85 (projection) / 0.75 (filter); field WRITES 0.85. Extractor `prisma`.

### TypeORM (v0.5)

No new kind: `@Entity` → the same `table:` / `column:` as sql-migrations and Prisma.

| Source | Id |
|----------|-----|
| `@Entity('users')` / `@Entity({ name: 'users' })` / `{ tableName: 'users' }` | `table:public.users` |
| `@Entity({ name: 'events', schema: 'analytics' })` | `table:analytics.events` |
| `@Entity()` without a name | `table:public.User` (class name, no pluralize) |
| `@Column()` / `@PrimaryColumn` / `@PrimaryGeneratedColumn` / `@JoinColumn` | `column:schema.table.col`; `{ name: 'email_address' }` — mapped name |

Relation fields (`@OneToMany` / `@ManyToOne` without a column decorator) are not columns. Ident `name: dynamicName` — do not emit. Access: `User.find()`, `getRepository(User).find()`, `@InjectRepository(User)` + `this.users.find()` / `save` → READS/WRITES on `table:`.

Field-level (v0.10): `select` → READS on `column:` 0.85; `where` / `order` / criteria (`findOneBy`, 1st argument of `update`/`delete`) → READS 0.75; `save` / `insert` / `update` (2nd argument) / `upsert` / `increment`/`decrement` (string path) → WRITES 0.85. The key is only a property with a column decorator (`email` → `column:…email_address`); relation properties, spread/computed keys and `select: fields` give no edges.

Confidence: schema CONTAINS 0.95; READS 0.80; WRITES 0.85; field READS 0.85 (projection) / 0.75 (filter); field WRITES 0.85. Extractor `typeorm`.

### MongoDB (v0.2 / mongoose v0.6)

| kind | Format | Example |
|------|--------|--------|
| `collection` | collection name | `collection:users` |
| `mongo_field` | `collection.field` | `mongo_field:users.email` |

No new kind. The name is a literal, **not** pluralized.

| Source | Id |
|----------|-----|
| `db.collection('users')` | `collection:users` |
| `new Schema(..., { collection: 'orders' })` | `collection:orders` |
| `mongoose.model('User', schema)` / `model('User', schema)` with `{ collection: 'users' }` | `collection:users` |
| `mongoose.model('User', schema)` without the `collection` option | `collection:User` (model name as is) |

Ident / `${}` / `collection(name)` / env — do not emit. The extractor does not create `mongo_field` (the optional kind in the table is a reserve).

READS/WRITES: seed `fn` → `collection:`. Native `.collection('lit')` and mongoose `User.find()` with a unique binding in the file.

### ClickHouse (v0.5)

Separate kinds — **not** the PostgreSQL `table:public.` (ADR-025).

| kind | Format | Example |
|------|--------|--------|
| `ch_table` | `db.table` | `ch_table:analytics.events` |
| `ch_column` | `db.table.col` | `ch_column:analytics.events.user_id` |
| `ch_mv` | `db.view_name` | `ch_mv:analytics.events_daily_mv` |

Without a DB qualifier → `default` (not `public`). Schema: `CREATE TABLE … ENGINE = *MergeTree*` + columns + CONTAINS 0.95 (`.sql` **or** `this.member.command`/`query`/`exec` `{ query: literal }` **or** a string in `.rs` when `clickhouse::` / `use clickhouse` / `MergeTree` is in the file); `CREATE MATERIALIZED VIEW` → `ch_mv` + READS of the source table. Client: `insert({ table: '…' })` WRITES; `this.member.query`/`command`/`exec`({ query: SQL }) READS/WRITES; Rust `client.query("SELECT … FROM db.t")` in a clickhouse-rs file. Unique `Type.member`. Ident / `${}` / PG `pool.query('SELECT')` without `clickhouse::` — skip.

Confidence: READS 0.80; WRITES 0.85. Extractor `clickhouse`.

---

## Message queues

### Kafka (v0.4)

| kind | Format | Example |
|------|--------|--------|
| `topic` | topic name as in the literal | `topic:user.created` |

Only a **string literal** (and a static template without `${}`) **or a unique** `enum` / const object `Type.member` in the index (like nestjs `ApiPath.x`) in:
- kafkajs `send({ topic: '…' })` / `subscribe({ topic: '…' })` / `subscribe({ topics: ['a', 'b'] })`
- Nest `kafkaClient.emit('user.created', payload)` (`kafka` is in the object name; otherwise `emitter.emit` — skip)
- `@EventPattern('user.created')` on a class method → CONSUMES

Bare ident / interpolation / env prefix / an ambiguous `Type.member` — skip, no fake `topic:`.

Edges:

| kind | Direction | When |
|------|-------------|--------|
| `PUBLISHES` | fn → topic | `producer.send({ topic: 'user.created' })` |
| `CONSUMES` | fn → topic | `consumer.subscribe({ topic: 'user.created' })` |

Confidence ~0.80. The `topic` kind was already in the specification; the extractor is v0.4.

### RabbitMQ

Separate kinds — **not** collapsed into a single "queue":

| kind | Format | Example |
|------|--------|--------|
| `exchange` | exchange name | `exchange:events` |
| `queue` | queue name | `queue:email.send` |
| `binding` | `exchange→queue@routing_key` | `binding:events→email.send@email.send` |

Binding format: `binding:<exchange>→<queue>@<routing_key>`  
If the routing key is empty: `binding:events→email.send@`.

amqplib (literal or unique `Type.member`): `assertExchange` / `assertQueue` / `bindQueue` → nodes; `publish` → PUBLISHES fn→exchange; `sendToQueue` → PUBLISHES fn→queue; `consume` → CONSUMES fn→queue. `bindQueue` → BINDS exchange→queue (0.90). Ident / `${}` — skip.

### Redux (v0.8)

| kind | Format | Example |
|------|--------|--------|
| `slice` | name from `createSlice({ name })` / `combineReducers` key / `state.x` in `useSelector` | `slice:counter` |

Edges: `fn`/`component` -[READS]-> `slice:` from `useSelector((state) => state.counter…)`. `createSlice({ name: 'counter' })` and literal `combineReducers` / `configureStore({ reducer })` keys also emit `slice:`. Ident / computed / `${}` — skip. Extractor `redux`. Do not confuse with `hook:`.

Confidence PUBLISHES/CONSUMES 0.80. Extractor `rabbitmq`.

---

## Configuration

| kind | Format | Example |
|------|--------|--------|
| `env` | variable name | `env:JWT_SECRET` |
| `config` | key in the config | `config:server.port` |

---

## Infrastructure (later)

| kind | Format | Example |
|------|--------|--------|
| `service` | name from docker-compose | `service:postgres` |
| `k8s` | `kind/name` | `k8s:Deployment/api-server` |

---

## Edges

Edges do **not** have a global string id in v0.1. Inside SQLite:

```
(src_id, dst_id, edge_kind) → PRIMARY KEY
```

For logs and CI diffs, edges can be serialized as:

```
fn:server::create_user -[CALLS]-> fn:server::save_user
column:public.users.user_id <-[WRITES]- fn:server::save_user
```

### v0.3 edges (new kinds)

| kind | Direction | Example |
|------|-------------|--------|
| `HANDLES` | route → fn | Express/NestJS, like Axum |
| `RESOLVES` | gql operation → fn | `gql:Query.users --RESOLVES--> fn:…#UsersResolver.users` |
| `ALIASES` | gql_op → gql | `gql_op:DataLabProjects --ALIASES--> gql:Query.project` |
| `RENDERS` | component → component | `<UserCard />` in the parent's JSX |
| `USES_HOOK` | component → hook | `useAuth()` in a component |
| `CALLS` | fn/component/hook → route or gql | `fetch` / orval / `gql` tagged / a hop from `useGetX` |

`HANDLES` and `CALLS` already exist in v0.1–v0.2; in v0.3 the same lines, new edge ends.

### v0.4 edges (Kafka)

| kind | Direction | Example |
|------|-------------|--------|
| `PUBLISHES` | fn → topic | `fn:…#publishUser -[PUBLISHES]-> topic:user.created` |
| `CONSUMES` | fn → topic | `fn:…#Worker.run -[CONSUMES]-> topic:user.created` |

`blast_radius` from `topic:` follows these edges incoming (and CALLS/HANDLES further on). Sequelize uses the existing READS/WRITES on `table:`.

### v0.5 edges (RabbitMQ)

| kind | Direction | Example |
|------|-------------|--------|
| `BINDS` | exchange → queue | `exchange:events -[BINDS]-> queue:email.send` |
| `PUBLISHES` | fn → exchange or queue | `publish` / `sendToQueue` |
| `CONSUMES` | fn → queue | `consume('email.send', …)` |

`blast_radius` from `queue:` / `exchange:` includes BINDS.

### v0.3.1 edges (TS class)

| kind | Direction | Example |
|------|-------------|--------|
| `EXTENDS` | class → class | `class:src/Admin.ts#Admin -[EXTENDS]-> class:src/User.ts#User` |
| `IMPLEMENTS` | class → class | only if the target is a unique `class:` in the seed; `interface` is not a node |

---

## Search and MCP

**`find("create_user")`** — searches by:
- exact `name` / full `id`;
- a segment suffix: `%#Name` / `%.name` / `%::name` (id and name; v0.3.1 #2);
- kind + name (optional).

**Not substring.** `find SignIn` does not match `SignInUp` — by design (OQ-25, v0.3.2 #8): precision; `LIKE %name%` would blow up the output on short names.

**`blast_radius("column:public.users.user_id")`** — accepts a full id or an unambiguous short name.

If there are several matches — an answer with `partial: true` and a list of candidates, we do not guess.

---

## Monorepo (v0.3+)

With several crates in one repo the crate prefix is mandatory:

```
fn:server::create_user     # crate server
fn:worker::process_event   # crate worker
component:web/src/App.tsx#App
```

---

## Workspace / cross-repo (P-09)

Links between repositories live in the `workspace.json` artifact, not in `graph.db`. One synthetic kind appears in impact:

| kind | Format | Example |
|------|--------|--------|
| `repo` | workspace repo name | `repo:worker` |

`repo:<name>` is the terminal target of a package-link: a package is imported in one repo and declared (`repos[].package`) in another. The provider's files and functions are not expanded; this is an honest repo-level signal.

---

## Reserved characters

| Character | Where | Meaning |
|--------|-----|----------|
| `:` | between kind and qualifier | type separator |
| `::` | in a Rust path | crate/module segment |
| `#` | TS/React | export / component in a file |
| `.` | SQL, env | schema.table.column |
| `→` | binding | exchange → queue |
| `@` | binding | routing key |

**We do not use spaces in kind and qualifier**, except in `route:POST /api/users` (the path contains `/`, not spaces in the method).

---

## Full chain examples (blast radius)

```
column:public.users.user_id
  ← WRITES ← fn:server::routes::users::create_user
  ← HANDLES ← route:POST /api/users
  ← PUBLISHES ← topic:user.created          # demo Kafka
  ← PUBLISHES ← exchange:events             # demo RabbitMQ (a separate scenario)
  ← CONSUMES  ← fn:worker::handle_user_event
```

---

## Open

- Id versioning on symbol rename — a new id, the old one is not kept (re-indexing).

See [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md) — the reference format for CI.
