# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-12-04  
**Текущая версия:** v0.8  
**Фаза:** [V0.8.md](V0.8.md) **закрыта 2026-08-31** — live крупные стеки. v0.7 [закрыта](V0.7.md): **ГОТОВО К ПРОДАКШЕНУ.**

---

## Сделано

### v0.8 — закрыта 2026-08-31 — live крупные стеки

- [x] [V0.8.md](V0.8.md) + указатели AGENTS / DEV / project.mdc
- [x] Клон `/Users/erik/projects/ctxspan-large-oss/` (SHA ниже). Swap Express: Habitica — кастомный `{ method, url, handler }` без `app.get`; запасной [NodeBB/NodeBB](https://github.com/NodeBB/NodeBB). Apollo starter: redux + apollo-client v2 + `useSelector`.
- [x] Index + ворота + precision ≥ 0.80 (goldens `fixtures/golden/v0.8-large-*.json`)
- [x] Extractors: pg-queries `prepare_typed` + impl; ClickHouse `.rs`; redux `slice:`; Apollo `.graphql` + `graphql()` HOC; Prisma UTF-8 comment
- [x] `scripts/large_stack_acceptance.sh` exit 0 (SKIP: PeerDB CH-Go, Langfuse Nest, Habitica Express DSL)

Клон 2026-08-31 (`--depth 1`):

| Стек | Каталог | Origin | SHA | Index |
|------|---------|--------|-----|-------|
| Rust+PG | `peerdb` | PeerDB-io/peerdb | `4d7b5c05c3a91ebf1a45816f6e51461e53f8ba12` | 400 files, 1966 / 4198, 6.3 s |
| Nest+PG | `vendure` | vendurehq/vendure | `6406196ac0e181ca1d18c16402001fe5d0a74344` | 2994 files, 16162 / 46365, 205 s |
| PG+CH | `langfuse` | langfuse/langfuse | `3b0a8a049aac7fdb49de4fdb27fa528e589a54d4` | 5008 files, 24675 / 67482, 407 s |
| Mongo (не Express HANDLES) | `habitica` | HabitRPG/habitica | `368bcef413e00f6c58d07dde8af14ef411282be4` | 1224 files, 4097 / 8163, 39 s |
| Express+Mongo | `nodebb` | NodeBB/NodeBB | `30b70ab4320e9430dbf65c53974c1e4613eed013` | 933 files, 3715 / 3572, 47 s |
| React+Apollo+Redux | `apollo-universal-starter-kit` | sysgears/apollo-universal-starter-kit | `ec9d80d3a8444a40ae9076d175111e5b8130fa12` | 751 files, 2902 / 4648, 7.3 s |

Grep до index: PeerDB — PG migrations + clickhouse в Go (не TS client / не `clickhouse::`); Vendure — Nest/TypeORM/GQL, CH 0; Langfuse — Prisma+CH SQL+`@clickhouse/client`, Nest 0; Habitica — mongoose, Express DSL; Apollo kit — `redux`/`useSelector`, `apollo-client` v2 / `@apollo/react-hooks`.

Ворота: PeerDB R1–R3 (497 CALLS, 17 PG RW); R4 skip. Vendure 8 HANDLES + 75 PG RW + 409 RESOLVES. Langfuse 344 PG RW + 5 ch_table RW. NodeBB 5 HANDLES + 15 collection RW. Apollo 261 component / 64 RENDERS / 6 CALLS→gql / `slice:counter`.

### v0.7 — закрыта 2026-08-31 — ГОТОВО К ПРОДАКШЕНУ

- [x] Домашний `~/.ctxspan/ctxspan.yaml`; нет `languages`; `graph.db` только в репо; `serve` без `--config`; walk-up не принимает home yaml за корень `$HOME` (ADR-031)
- [x] Live 9 слоёв на `/Users/erik/projects/ctxspan-prod-oss/` (SHA в таблице #3). Swap: Rust `programatik29` 404 → `launchbadge/realworld-axum-sqlx`; Express gothinkster anon handlers → `sahat/hackathon-starter`
- [x] Extractor: Nest `@Controller({ path })`; CJS `exports.fn` + `require` member HANDLES; unique `export const X = gql`; mongoose unique model name + `findById`; **React:** `import` из npm-пакета не unique-name RENDERS (ErrorBoundary, precision 1.00)
- [x] Precision ≥ 0.80 на срезе до 20 рёбер: `fixtures/golden/v0.7-prod-*.json`
- [x] `scripts/prod_acceptance.sh` exit 0 (включая `serve` из подпапки без `--config`)

### v0.7 — задача #2

- [x] Поле `languages` удалено; `~/.ctxspan/ctxspan.yaml` — один yaml (`version`, `ignore`, `index.incremental`); `graph.db` только в репо
- [x] `init` не пишет yaml в репо; `serve`/`index` без `--config` — walk-up к `.ctxspan/`; E2E `home_config.rs` (два репо + serve из подпапки)
- [x] ADR-031; CONFIG.md mcp.json без `--config`

### v0.7 — задача #3

Клон `/Users/erik/projects/ctxspan-prod-oss/` (вне git graph-ai), `init` без per-repo yaml. **Swap Rust:** `programatik29/realworld-axum-sqlx` → 404; аналог того же стека [launchbadge/realworld-axum-sqlx](https://github.com/launchbadge/realworld-axum-sqlx).

| Слой | Каталог | Origin | SHA |
|------|---------|--------|-----|
| Rust | `realworld-axum-sqlx` | launchbadge/realworld-axum-sqlx | `f1b25654773228297e35c292f357d33b7121a101` |
| Nest + Postgres | `nestjs-boilerplate` | brocoders/nestjs-boilerplate | `9620f159eefe38f47747d02ab162852367c5472c` |
| Express (не зачёт) | `node-express-realworld-example-app` | gothinkster/… (anon handlers, skip) | `30b68e1e881462b2f4164ea09ab4c4f5699c7b0b` |
| Express + Mongo | `hackathon-starter` | sahat/hackathon-starter | `73faf8c249d050da6d3ec6c7779fd2b6d3d88159` |
| React | `bulletproof-react` | alan2207/bulletproof-react | `9506629ed003a561c6627735480cce4994244bb4` |
| GraphQL | `nestjs-prisma-starter` | notiz-dev/nestjs-prisma-starter | `225e5a906865df237a681c1ad228a3ecf2909326` |
| Apollo | `fullstack-tutorial` | apollographql/fullstack-tutorial | `fca98dec747244a6cd08e3611f826db01617e208` |
| Mongo | *(тот же `hackathon-starter`)* | | |
| ClickHouse | `clickhouse-js` | ClickHouse/clickhouse-js | `847809e6425a18f96fa208ed4e29da7615da3f65` |

### v0.7 — задача #1

- [x] [V0.7.md](V0.7.md): бинарный контракт, out-of-scope, запрет fixture/старых репо
- [x] Указатели AGENTS / DEV / STATUS / project.mdc

### v0.6 — задача #8

- [x] unique `export const NameDocument = gql`…`` по индексируемым файлам (как `ApiPath.x` / `KafkaTopics.x`); ambiguous / `${}` / без export — skip
- [x] `useQuery` / `useMutation` / `useSubscription` / `useLazyQuery` / `useSuspenseQuery(UsersDocument)` → CALLS `gql:Query.field` (http-client seed, если нет schema)
- [x] Fixture `fixtures/v0.6-apollo/` (`users.documents.ts` + `UsersPage` + `MissingDocument`); golden `v0.6-apollo.json`; E2E `golden_v06_apollo`
- [x] Чеклист [V0.6.md](V0.6.md) #1–#8 закрыт; embeddings / HTTP MCP / tsc / OQ-22 не начинали

### v0.6 — задача #7

- [x] Live mongoose/mongodb рядом с graph-ai нет — OSS не клонировали
- [x] mongoose в `mongodb-queries` **не было** (только native `db.collection('lit')`); EXTRACTORS.md врал
- [x] `mongoose.model` / `model` + `new Schema(..., { collection })` → `collection:`; без option — имя модели as-is, не pluralize
- [x] `User.find()` / `insertOne` на unique in-file binding; ident / `collection(name)` / `${}` skip
- [x] Fixture `fixtures/v0.6-mongo/` native + mongoose, `users` + `orders`; data-slice / v0.2 goldens не трогали
- [x] Golden `v0.6-mongo.json`; E2E `golden_v06_mongo` (check + blast-radius + coverage не дыра)

### v0.6 — задача #6

- [x] Live `/Users/erik/projects/clickhouse-service` (вне git graph-ai): **45** files → **155 / 213**; `ch_table` **0** (`this._connection.query({ query: 'SELECT 1' })` без FROM; interpol `CREATE TABLE ${table}` skip; нет `.sql` MergeTree)
- [x] Fixture `v0.5-clickhouse`: `this._connection.query({ query: SELECT … FROM analytics.events })` → READS; `command({ query: CREATE TABLE … MergeTree })` → `ch_table:analytics.extra` + CONTAINS
- [x] ident / `${}` / PG `CREATE TABLE` без ENGINE — skip (E2E `find users` без `ch_table:`)
- [x] EXTRACTORS.md / NODE_IDS; golden `v0.5-clickhouse.json`; E2E `golden_v05_clickhouse` + `index_v05_clickhouse`

### v0.6 — задача #5

- [x] `upsert_graph`: `ON CONFLICT(id)` не затирает первый non-null `path` (`COALESCE(nodes.path, excluded.path)`); kind/name last-write
- [x] Несколько HANDLES на одном `route:` остаются (PK рёбер `src,dst,kind`)
- [x] E2E `crates/ctxspan/tests/route_path.rs` (`nextjs_fastify_route_keeps_first_path`): Next+Fastify в одном root; path — `app/api/users/route.ts`
- [x] ADR-030; NODE_IDS: multi HANDLES + first-writer path

### v0.6 — задача #4

- [x] Чёрный ящик: precision CALLS на rust-mini и HANDLES на fullstack-slice ≥ 80% (оба **100%**)
- [x] Ground truth из исходников: `fixtures/golden/v0.6-precision-calls.json`, `v0.6-precision-handles.json`
- [x] E2E `crates/ctxspan/tests/precision.rs` (`precision_rust_mini_calls`, `precision_fullstack_handles`)
- [x] mini-redis нет на диске — закрыто цифрами rust-mini; Lola clone present, not indexed in this item (`languages: rust` на Nest/React, нет graph.db)

### v0.6 — задача #3

- [x] `ctxspan coverage` + MCP `coverage`: route без HANDLES, `table`/`ch_table`/`collection` без incoming READS\|WRITES, `gql` без outgoing RESOLVES; summary полный, `holes` до DEFAULT_LIMIT 50
- [x] Fixture `fixtures/v0.6-coverage/` (`table:public.orphans`, `gql:Query.uncovered`); E2E CLI + MCP `serve_coverage_reports_holes`; data-slice `table:public.users` не дыра

### v0.6 — задача #2

- [x] `GraphSession::refresh_if_stale`: reopen sqlite + petgraph, если `MAX(file_hashes.indexed_at)` ≠ значение на загрузке; `serve_started_at` сохраняется
- [x] MCP `with_graphs(&mut MultiGraph)`; `stats.serve_started_at` / `memory_loaded_at`; ADR-029
- [x] E2E `serve_reloads_petgraph_after_index`; CONFIG: re-index без Restart, новый бинарь — Restart/Cmd+Q

### v0.1 (закрыта)

Все критерии [V0.1.md](V0.1.md) выполнены. Сводка:

- Cargo workspace (5 crates), CLI, `.ctxspan/`, tree-sitter Rust, CALLS, SQLite, Query API, petgraph, MCP (6 tools), fixtures/rust-mini, dogfooding mini-redis, README + LICENSE.

Подробная история — в git log и таблице «История версий STATUS» ниже.

### v0.2 (закрыта как фаза)

Все нумерованные задачи [V0.2.md](V0.2.md) #1–#12 выполнены. Сводка: incremental index, TS/JS, SQL/Mongo/env, Axum HANDLES, blast_radius / env_usage / route_to_data, provenance, golden blast-radius, dogfooding GeekyAnts, README.

Хвост US-1.2 (< 5% wall-clock) и OQ-22 incremental serve **не** блокируют v0.3. Express HANDLES — v0.3 #1. Подробности — в блоках ниже.

### Документация v0.3

- [x] **[V0.3.md](V0.3.md)** — scope, критерии «готово», порядок работ (стиль v0.2)

### v0.3 (закрыта как фаза)

Все нумерованные задачи [V0.3.md](V0.3.md) #1–#8 выполнены. Сводка: Express/NestJS HANDLES, GraphQL RESOLVES, React RENDERS, http-client CALLS, golden fullstack UI→API→data, dogfood GeekyAnts (`route` + HANDLES), README v0.3.

OSS NestJS/React и precision URL-matching **не** блокируют закрытие фазы.

### Документация v0.3.2

- [x] **[V0.3.2.md](V0.3.2.md)** — хвосты Twenty / Lola до v0.4 (OQ-23…OQ-25)

### v0.3.2 — задача #1

- [x] Документ фазы + STATUS (этот пункт)

### v0.3.2 — задача #2

- [x] `PathArg`: Missing (`@Post()` → `/`) vs Unresolved (template/ident) — не эмитить ложный `route:METHOD /`
- [x] Unit nestjs 18; golden v0.1 / v0.2 / nest / fullstack / v0.3.1-pkg

### v0.3.2 — задача #3

- [x] Same-file `const` + template из литералов в `@Controller`/`@Get`/`@Post`; cross-file `ApiPath` — Unresolved (#4)

### v0.3.2 — задача #4

- [x] Spike: `ApiPath` из пакета `twenty-shared/types`, не same-file. C без кода; v0.4 / tsc. A уже не врёт `/`

### v0.3.2 — задача #5

- [x] http-client: `identifier({ url, method })` (в т.ч. `apiClient<Dto>(…)`) + static template без `${}`; interpolated skip
- [x] Unit `http_client` (10) + golden v0.1 / v0.2 / v0.3 / v0.3-http; precision slice без новых CALLS
- [x] Live lola-front CALLS→route **35** (#7)

### v0.3.2 — задача #6

- [x] `init` дописывает `.ctxspan/` в `.gitignore` (создаёт файл / append / skip если уже есть `.ctxspan` или `.ctxspan/`)
- [x] Unit `ctxspan-config` + E2E `crates/ctxspan/tests/init.rs`; CONFIG.md

### v0.3.2 — задача #7

- [x] lola-front force index: 1871 files, 6214 / **9442**, route 66, CALLS→route **35** (было 0)
- [x] Twenty slice: 3350 files, 12495 / 19207, **route 0** (нет `POST /` коллапса), gql 16 / RESOLVES 16

### v0.3.2 — задача #8

- [x] `find` без substring: точное имя / `%#Name` / `%.name` / `%::name`; `SignIn` ≠ `SignInUp` by design (OQ-25)

### v0.3.2 — задача #9

- [x] `route-to-data gql:Query.barChartData` → `BarChartDataResolver.barChartData` → `BarChartDataService.getBarChartData`; graphql extractor не трогали

### v0.3.2 — задача #10

- [x] CONFIG.md: после rebuild Reload MCP (процесс держит старый бинарь); `indexed_at` = индекс, не версия бинарника

### Follow-up после v0.3.2 (дыры live dogfood)

- [x] unique-name CALLS: `this.logger.error/warn` не биндится на единственный `CommandLogger.error` (denylist; typed `CommandLogger.error()` остаётся)
- [x] OQ-23 C: unique `enum` / const object `ApiPath.x` в индексируемых файлах (без tsc / node_modules)
- [x] orval: hop identifier `getX`/`useGetX` → `component`/`hook` CALLS route (0.65)
- [x] клиентский GraphQL: `gql` tagged + `useQuery`/`useMutation` → seed `gql:Query.field`
- [x] E2E `crates/ctxspan/tests/v032_tails.rs`

### Документация v0.4

- [x] **[V0.4.md](V0.4.md)** — Sequelize, kafkajs, MCP multi-root, incoming `route_to_data` (стек Lola, не Prisma)

### v0.4 — задача #1

- [x] Документ фазы + STATUS (этот пункт)

### v0.4 — задача #2

- [x] NODE_IDS: `topic:` + PUBLISHES/CONSUMES; Sequelize → `table:public.name` (без kind `model`); ADR-019
- [x] Nest литералы: `kafkaClient.emit('…')`, `@EventPattern('…')`

### v0.4 — задача #3

- [x] `ctxspan --config a.yaml --config b.yaml serve` / find / stats; графы не сливаются; `NodeRef.root` / `stats.graphs` при >1; MCP `root` filter
- [x] ADR-020; E2E `crates/ctxspan/tests/multi_graph.rs`

### v0.4 — задача #4

- [x] `route_to_data`: outgoing + incoming CALLS; fullstack `RegisterForm`; live Lola `PublicModelProfilePage`

### v0.4 — задача #5

- [x] crate `ctxspan-extract-sequelize`; `@Table` / `define` / `init`; `User.findAll` и `this.fooModel` → `Foo`/`FooEntity`
- [x] Live realtime-be: **11** `table:`, READS 33 / WRITES 22

### v0.4 — задача #6

- [x] crate `ctxspan-extract-kafka`; send/subscribe + Nest emit/EventPattern
- [x] Live lola-core: **28** `topic:`, PUBLISHES 25 / CONSUMES 54; `user.created` publishers + mail/telegram/feed consumers

### v0.4 — задача #7

- [x] `fixtures/v0.4-slice/` + `fixtures/golden/v0.4-orm-kafka.json`; E2E `v04_extractors` + `golden_v04_orm_kafka`
- [x] Регрессия v0.1 / v0.2 / v0.3-fullstack

### v0.4 — задача #8

- [x] Dogfood Lola (цифры в «Последняя сессия»)

### v0.4 — задача #9

- [x] CONFIG.md: второй `--config` в mcp.json; `index`/`init`/`check` — один конфиг

### Документация v0.4.1

- [x] **[V0.4.1.md](V0.4.1.md)** — unique `KafkaTopics.x`, `@InjectModel` (хвосты Lola после v0.4)

### v0.4.1 — задача #1

- [x] Документ фазы + STATUS (этот пункт)

### v0.4.1 — задача #2

- [x] kafkajs: unique `enum` / const object `Type.member` → topic (`send` / `subscribe` / `emit` / `@EventPattern`)
- [x] Ambiguous / bare ident / `${}` — skip

### v0.4.1 — задача #3

- [x] sequelize: `@InjectModel(Class)` constructor param + class field → `this.prop` без суффикса `Model`
- [x] `this.fooModel` heuristic без регрессии

### v0.4.1 — задача #4

- [x] Fixture v0.4-slice + golden `v0.4-orm-kafka.json`; E2E `v04_extractors` / `golden_v04_orm_kafka`

### Документация v0.5

- [x] **[V0.5.md](V0.5.md)** — Prisma, Next.js, TypeORM, RabbitMQ, ClickHouse, Fastify, OpenAPI-only; код не начинать без пункта чеклиста

### v0.5 — задача #1

- [x] Документ фазы + STATUS (этот пункт)

### v0.5 — задача #2

- [x] crate `ctxspan-extract-prisma`; `schema.prisma` → `table:` / `column:` + CONTAINS
- [x] `prisma.user.findMany` / `create` / `this.prisma.user` → READS/WRITES; ADR-021
- [x] Fixture `fixtures/v0.5-prisma/` + golden `v0.5-prisma.json`; E2E `v05_prisma` / `golden_v05_prisma`

### v0.5 — задача #3

- [x] crate `ctxspan-extract-typeorm`; `@Entity` / `tableName` → `table:` / `column:` + CONTAINS
- [x] `getRepository(User).find()` / `save`; `@InjectRepository(User)` + `this.users.find()`; ADR-022
- [x] Fixture `fixtures/v0.5-typeorm/` + golden `v0.5-typeorm.json`; E2E `v05_typeorm` / `golden_v05_typeorm`

### v0.5 — задача #4

- [x] crate `ctxspan-extract-nextjs`; App `route.ts`/`page.tsx` + Pages `pages/api` → `route:` + HANDLES
- [x] `[id]` → `:id`; route groups skip; layout/private/intercept skip; ADR-023
- [x] Fixture `fixtures/v0.5-nextjs/` + golden `v0.5-nextjs.json`; E2E `v05_nextjs` / `golden_v05_nextjs`

### v0.5 — задача #5

- [x] crate `ctxspan-extract-rabbitmq`; amqplib `assertExchange`/`assertQueue`/`bindQueue` → exchange/queue/binding
- [x] `publish` / `sendToQueue` / `consume` → PUBLISHES/CONSUMES; BINDS; ADR-024
- [x] Fixture `fixtures/v0.5-rabbitmq/` + golden `v0.5-rabbitmq.json`; E2E `v05_rabbitmq` / `golden_v05_rabbitmq`

### v0.5 — задача #6

- [x] crate `ctxspan-extract-clickhouse`; MergeTree DDL → `ch_table:` / `ch_column:` + CONTAINS; MV → `ch_mv:` + READS
- [x] `@clickhouse/client` `insert({ table })` / `query({ query })` → READS/WRITES; ADR-025 (не `table:` PG)
- [x] Fixture `fixtures/v0.5-clickhouse/` + golden `v0.5-clickhouse.json`; E2E `v05_clickhouse` / `golden_v05_clickhouse`

### v0.5 — задача #7

- [x] crate `ctxspan-extract-fastify`; `get/post` + `route({ method, url })` → `route:` + HANDLES
- [x] `register(plugin, { prefix })`; ADR-026
- [x] Fixture `fixtures/v0.5-fastify/` + golden `v0.5-fastify.json`; E2E `v05_fastify` / `golden_v05_fastify`

### v0.5 — задача #8

- [x] Spike: OpenAPI YAML/JSON `paths` → `route:` **без tsc**; HANDLES unique `operationId` → seed fn — тоже без tsc
- [x] Crate **не писали** (ADR-027): коллизии с express/nest/next/fastify; нет spec-only репо; orval уже v0.3.2

### v0.5 — задача #9

- [x] embeddings / HTTP MCP / rename repo **закрыт без кода** (ADR-028): не граф стека; только по отдельной просьбе
- [x] Чеклист [V0.5.md](V0.5.md) #1–#9 закрыт

### Документация v0.3.1

- [x] **[V0.3.1.md](V0.3.1.md)** — scope хвоста до v0.4, критерии «готово», порядок #1–#22

### v0.3.1 — задача #1

- [x] Документ фазы + STATUS (этот пункт)

### v0.3.1 — задача #2

- [x] `find_nodes` + `count_matching_nodes`: общий WHERE `id`/`name`, `%::name`, `%#name`, `%.name` (id и name)
- [x] MCP description: не «Find Rust symbols»; `fn:crate::foo`, `fn:file#Name`, `component:…#Name`
- [x] Unit `find_hash_suffix_and_class_method` (Rust `b`, `UserCard` без колонки name, `getRoles` / `UserController.getRoles`)
- [x] E2E fullstack: `find RegisterForm` / `createUser` / `UserCard`

### v0.3.1 — задача #3

- [x] express-routes: `app.use` / `router.use` литерал + identifier; `Router()` / `express.Router()` + `export default`; default import `./` `../`
- [x] Префиксы транзитивно (`/v0` + `/user` + `/roles`); без mount — литерал как раньше
- [x] Unit same-file / nested GeekyAnts-мини; E2E `index_express_mount_prefix`; `skips_app_use` без регрессии
- [x] OSS: `route:GET /v0/user/roles` + `route-to-data` → `UserController.getRoles`; `GET /roles` нет

### v0.3.1 — задача #4

- [x] `process.env` на модуле → READS с `mod:` / `file:` из seed
- [x] class method → `fn:file#Class.method` (не `#handle`)
- [x] Unit + E2E `env-usage LOG_LEVEL` / `NODE_ENV`; constructor без fallback на модуль
- [x] OSS: `env` **2**, READS **2**; `env-usage LOG_LEVEL` → `mod:src/providers/logger`; `NODE_ENV` → `Schema.handle`

### v0.3.1 — задача #5

- [x] Simple-name CALLS не резолвятся на `fn` из `impl` (`drop(x)` ≠ `Drop::drop`)
- [x] Узел `fn` из impl остаётся; free `fn drop()` и `std::mem::drop` без регрессии
- [x] Unit `prelude_drop_does_not_call_impl_drop` / `free_fn_drop_still_resolves`; `v0.1-rust.json` exit 0
- [x] N-10 закрыт в OPEN_QUESTIONS

### v0.3.1 — задача #6

- [x] Impl-метод: `fn:crate::mod::Type.method`, `name` `Type.method`; kind `fn`
- [x] Free `fn drop` и `impl Drop { fn drop }` — разные id; `drop(G)` без CALLS на `G.drop`
- [x] CALLS из тела метода: src `fn:demo::S.m`; golden `fn:rust_mini::S.m`
- [x] NODE_IDS зафиксирован; trait в id нет

### v0.3.1 — задача #7

- [x] Unique `recv.m()` / `Type::method` → CALLS на `fn:…::Type.method` (confidence 0.85)
- [x] Два типа с одним именем метода → нет ребра; free path / `std::mem::drop` без регрессии
- [x] Golden `negative_method` → `S.m`; `v0.1-rust.json` exit 0

### v0.3.1 — задача #8

- [x] Unique `obj.foo()` / `this.foo()` / `obj?.foo()` → CALLS на `fn:file#Class.method` (confidence 0.85)
- [x] `User.save()`: сначала unique `#User.save`, иначе unique `.save`; два класса с `foo` → нет ребра
- [x] Free `helper()` / import без регрессии; subscript/computed — пропуск
- [x] Unit unique/optional/ambiguous; `golden_fullstack` + v0.1/v0.2 regression exit 0

### v0.3.1 — задача #9

- [x] `import` из `@/…` → IMPORTS на реальный `mod:` / `fn:` / `class:` (id файла, не alias)
- [x] Ближайший `tsconfig.json`: `paths` + `baseUrl`; JSONC; relative `extends`; `'pg'` без ребра
- [x] Unit alias / CALLS через alias / JSONC / extends / без tsconfig; golden fullstack + v0.1/v0.2 exit 0

### v0.3.1 — задача #10

- [x] Bare `'pg'` / `'@nestjs/common'` / `'lodash/fp'` → `pkg:name` + IMPORTS с `mod:`
- [x] Без `node_modules` / version / `fn` из пакета; `@/` без mapping — не пакет
- [x] Fixture `import pg from 'pg'`; golden **`v0.3.1-pkg.json`**; unit + E2E; v0.1/v0.2/fullstack exit 0

### v0.3.1 — задача #11

- [x] `class Admin extends User` → EXTENDS на unique `class:` (same-file, иначе ровно один `#Name`); confidence 0.90
- [x] `implements User` (class в seed) → IMPLEMENTS; `IFoo` без class / два `User` / `React.Component` — нет ребра
- [x] Второй проход после всех class; `neighbors` default kinds + EXTENDS; kind `interface` нет
- [x] Unit same-file / cross-file / ambiguous / implements / Component; `golden_fullstack` + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — задача #12

- [x] `setGlobalPrefix(ident)` → prefix, если в том же файле `const`/`let`/`var` со строковым литералом
- [x] Импорт из другого файла / `config.api` / `process.env` — нет prefix
- [x] Литерал `setGlobalPrefix('api')` без регрессии; unit + `golden_fullstack` / nestjs + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — задача #13

- [x] `@Subscription()` / `'custom'` → `gql:Subscription.*` RESOLVES; schema `type Subscription` → DEFINES
- [x] Apollo `resolvers: { Query: { users: fn } }` и `const resolvers = …` → unique seed `fn`; arrow / `User:` / ambiguous — пропуск
- [x] Unit + `golden_fullstack_graphql` / fullstack + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — задача #14

- [x] `component={UserCard}` PascalCase identifier → RENDERS parent → unique `component:` (0.85)
- [x] `React.lazy(() => import('./X'))` / `lazy` из `'react'` + `<Card />` или `component={Card}` → unique component в модуле
- [x] lowercase / string / html / HOC без JSX/`component={}` / missing module — пропуск
- [x] Unit + `golden_fullstack` / react + v0.1/v0.2 + `v0.3.1-pkg` exit 0

### v0.3.1 — задача #15

- [x] `dependent_paths`: BFS по CALLS/IMPORTS до fixpoint; циклы skip; kinds без EXTENDS/HANDLES
- [x] Unit: цепочка IMPORTS A←B←C, смена C → A и B
- [x] E2E TS re-export: `export { leaf } from './c'`; второй index включает A; 1-hop без регрессии
- [x] Golden v0.1-rust / v0.2-blast-radius / v0.3-fullstack / v0.3.1-pkg exit 0
- [x] #18 semantic — spike, закрыт без кода (см. ниже)

### v0.3.1 — задача #16

- [x] US-1.2: замер второго `index` на **неизменённом** `fixtures/rust-mini` и `fixtures/data-slice`
- [x] Изолированный work dir (`init` + cold + skip); 5 прогонов, медиана; CLI Instant (`as_millis`) и wall (`python` `perf_counter`; `/usr/bin/time -p` на macOS даёт 0.00/0.01 с — бесполезен)
- [x] Skip path уже без extractors (`indexed 0`); наш Instant: discover + BLAKE3 + sqlite open/schema + counts. Переписывать indexer нечего
- [x] **5% wall недостижимо** на крошечном fixture: skip CLI 1–4 ms, запуск процесса ~3–4 ms; 5% от cold было бы &lt; 1 ms

Метрики 2026-08-28 (ноутбук, изолированный dir, медиана 5 прогонов):

| Fixture | Бинарь | Cold CLI / wall | Второй `index` CLI / wall | Skip | CLI% | wall% |
|---------|--------|-----------------|---------------------------|------|------|-------|
| rust-mini (3 files, 23/32) | debug | **8 / 11.9 ms** | **3 / 7.0 ms** | 3 | 38% | 59% |
| data-slice (9 files, 35/36) | debug | **14 / 17.3 ms** | **4 / 8.1 ms** | 9 | 29% | 47% |
| rust-mini | release | 4 / 7.3 ms | 1 / 4.4 ms | 3 | 25% | 60% |
| data-slice | release | 9 / 11.6 ms | 2 / 5.4 ms | 9 | 22% | 47% |

Запуск процесса (wall − CLI) ~3–4 ms на cold и skip. v0.2 #12: data-slice debug 16→3–4 ms (~19%); сейчас 14→4 ms — тот же порядок.

### v0.3.1 — задача #17

- [x] tsc / language service **закрыт без кода**
- [x] Причина: эвристик #8–#10 хватило (unique TS method CALLS, tsconfig `paths`, bare IMPORTS `pkg:name`); fixtures и goldens проходят без tsc
- [x] Код tsc / swc / rust bindings к TypeScript compiler не добавляли; #18–#22 не начинали
- [x] [EXTRACTORS.md](EXTRACTORS.md): tsc не нужен после #8–#10; опциональный backlog v0.4

### v0.3.1 — задача #18

- [x] Semantic invalidation **закрыт без кода** (spike)
- [x] Причина: смена сигнатуры/типа без rename **не** invalidation; без rust-analyzer/tsc типов нет — строить не из чего
- [x] Incremental остаётся BLAKE3 hash + транзитивные CALLS/IMPORTS (#15); rust-analyzer / tsc не добавляли
- [x] #19–#22 не начинали; ADR-017, [N-11](OPEN_QUESTIONS.md#n-11-semantic-invalidation--v031-18)

### v0.3.1 — задача #19

- [x] OQ-22: **закрыт / отложен без кода** A/B/C (incremental serve / snapshot / lazy)
- [x] Причина: пороги не выполнены — edges ≪ 500k / 1M / 5M, serve cold ≪ 5 с
- [x] graph-ai после `index .`: **1343** nodes / **2419** edges
- [x] MCP stdio **без** ready-строки; debug `ctxspan serve` + NDJSON `initialize` → первый JSON-RPC: медиана **14 ms** (5 прогонов). `GraphSession::open` (SQLite → petgraph, путь `serve` до stdio): медиана **8.3 ms**. RSS **12 MiB**
- [x] GeekyAnts clone на диске не было — не клонировали. #12: **587** edges, cold index **0.22 с**
- [x] Код B/C не писали; reopen, когда dogfood пересечёт пороги. ADR-018, [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф--v031-19)
- [x] #20–#22 на момент закрытия #19 не начинали; #20 — см. ниже

### v0.3.1 — задача #20

- [x] OSS [boyd999/starter-react-nest](https://github.com/boyd999/starter-react-nest) (shallow clone **вне** git graph-ai: `/tmp/ctxspan-oss-nest-react-starter`; `.ctxspan/` не в graph-ai)
- [x] Критерий: `stats` **`route` 1** + **`component` 1** (оба ≥ 1)
- [x] `route-to-data GET /health` → `fn:apps/api/src/app.controller.ts#AppController.health`, provenance `nestjs-routes`
- [x] Первый клон [nestjs/typescript-starter](https://github.com/nestjs/typescript-starter) тоже ок (`route` 1, без React/`component`); для #20 записан nest+react
- [x] Follow-up (не переоткрывает #20): живой OSS [twentyhq/twenty](https://github.com/twentyhq/twenty) (CRM Nest+React), не starter — см. последнюю сессию

Метрики 2026-08-28 (debug `ctxspan`, ноутбук):

| Граф | Cold `index` | `stats` |
|------|----------------|---------|
| OSS starter-react-nest | **96 ms** (16 files → 69 nodes / 81 edges) | `route` **1**, `component` **1**, HANDLES **1**, `pkg` 21, `fn` 8 |
| OSS typescript-starter (первый клон) | **47 ms** (8 files → 33 nodes / 45 edges) | `route` **1**, HANDLES **1**; нет `component` |

`find App` → `component:apps/web/src/App.tsx#App`. `fetch('/api/health')` в App **не** CALLS `route:GET /health` (литерал `/api/health` ≠ `/health`) — prefix/proxy вне fullstack-slice; на slice URL-matching **100%** (#21).

### v0.3.1 — задача #21

- [x] Precision RENDERS / URL-matching на **изолированном** `index fixtures/fullstack-slice` (9 files → **42** nodes / **54** edges). Ground truth — исходники, не golden (subset). Extractor и fixture **не** меняли: уже ≥ 70%
- [x] `ctxspan check fixtures/golden/v0.3-fullstack.json` — **OK** (exit 0)
- [x] RENDERS **100%** precision / **100%** recall. URL-matching **100%** / **100%**. Combined **100%**

Ground truth (источники):

| Категория | Ожидаемые true edges |
|-----------|----------------------|
| RENDERS | `RegisterForm` → `UserCard` (`<UserCard />` в `RegisterForm.tsx`). `UserCard` рендерит только `<div>` — html, ребра быть не должно |
| URL-matching | `fetch('/api/users', { method: 'POST' })` → CALLS `route:POST /api/users`. Нет fetch/axios на GET / Nest `/users` / gql |

Факт (SQLite + CLI `neighbors` / `callees`):

| Категория | TP | FP | FN | Precision | Recall |
|-----------|----|----|----|-----------|--------|
| RENDERS | 1 (`RegisterForm` → `UserCard`, react-components 0.85) | 0 (нет RENDERS на `div` / html) | 0 | **100%** | **100%** |
| URL-matching (`http-client` CALLS → seed `route`/`gql`) | 1 (`RegisterForm` → `route:POST /api/users`, 0.70) | 0 (нет CALLS на `GET /api/users/:id`, `POST /users`, `GET /users/:id`, `gql:Query.users`, `gql:Mutation.createUser`) | 0 | **100%** | **100%** |
| Combined | 2 | 0 | 0 | **100%** | **100%** |

Не URL-matching: typescript-core CALLS `fn:…#RegisterForm` → `fn:…#useAuth` (вызов хука, не fetch).

### v0.3.1 — задача #22

- [x] `stats`: `indexed_at` = MAX(file_hashes.indexed_at), `index_age_seconds` = now − indexed_at; omit если hashes пусты
- [x] `callers` / `callees`: `confidence` с ребра CALLS (find без fake confidence)
- [x] `find`: `fn_role` `method` / `free` для kind `fn` (последний сегмент `#` / `::`)
- [x] MCP descriptions: возраст индекса; confidence на CALLS; short name → смотреть `fn_role`
- [x] Unit query + E2E CLI `stats` / `callers` / `find` на rust-mini; golden v0.1/v0.2/v0.3 additive

### v0.3 — задача #1

- [x] Crate **`ctxspan-extract-express`** + `ExpressRoutesExtractor` (`express-routes`)
- [x] `app.get/post/put/delete/patch(path, handler)` и `router.route(path).get(handler)` → `route:METHOD path` + HANDLES
- [x] Handler из seed `fn:*` (после typescript-core); path — строковый литерал, начинается с `/`
- [x] CLI: extractor после env-vars
- [x] Unit в crate + E2E `express_routes.rs` (indexer + CLI)

### v0.3 — задача #2

- [x] **`fixtures/fullstack-slice/`** — migrations `users`, `src/users.ts` (pg query), `src/app.ts` (Express `app.post/get`)
- [x] Golden subset **`fixtures/golden/v0.3-express.json`** (route + HANDLES)
- [x] E2E `golden_fullstack_express.rs` + `route-to-data POST /api/users` → createUser + `column:public.users.user_id` + provenance `express-routes`

### v0.3 — задача #3

- [x] Crate **`ctxspan-extract-nestjs`** + `NestJsRoutesExtractor` (`nestjs-routes`)
- [x] `@Controller` + `@Get/@Post/@Put/@Patch/@Delete` → `route` + HANDLES на `fn:file#Class.method`
- [x] `setGlobalPrefix('…')` (литерал); пропуск `@Query` / `@Mutation` / `@Resolver`
- [x] CLI после express-routes; `fixtures/fullstack-slice/src/users.controller.ts`
- [x] Golden **`v0.3-nestjs.json`** + E2E `golden_fullstack_nestjs.rs` + `route-to-data POST /users`

### v0.3 — задача #4

- [x] Crate **`ctxspan-extract-graphql`** + `GraphqlExtractor` (`graphql`)
- [x] Nest `@Query` / `@Mutation` → `gql:Query.name` / `gql:Mutation.name` + RESOLVES на `fn:file#Class.method` (0.90)
- [x] Schema-first: discover `.graphql`/`.gql`; `type User` → `gql_type:User`; поля `type Query` → `gql:Query.*` + DEFINES
- [x] `route_to_data` default kinds + RESOLVES; CLI после nestjs-routes
- [x] Fixture `users.resolver.ts` + `schema.graphql`; golden **`v0.3-graphql.json`**; `route-to-data gql:Query.users`

### v0.3 — задача #5

- [x] Crate **`ctxspan-extract-react`** + `ReactComponentsExtractor` (`react-components`)
- [x] PascalCase + JSX → `component:file#Name`; class `extends Component`; `const Name = () =>`
- [x] Custom `useXxx` → `hook:file#useXxx`; built-in `useState`/`useEffect` — пропуск
- [x] RENDERS (0.85 явный / 0.70 `&&`) и USES_HOOK (0.85); `component={…}` — пропуск
- [x] `blast_radius` default kinds + RENDERS / USES_HOOK / RESOLVES; CLI после graphql
- [x] Fixture RegisterForm / UserCard / useAuth; golden **`v0.3-react.json`**; `references` UserCard → RENDERS

### v0.3 — задача #6

- [x] **`HttpClientExtractor`** (`http-client`) в `ctxspan-extract-ts` — без нового crate
- [x] `fetch(литерал)` GET / `{ method: 'POST' }`; `axios.get/post/put/delete/patch`
- [x] CALLS на seed `route:METHOD path` (точное совпадение) или `gql:*` по имени; confidence 0.70
- [x] Caller: `component:file#Name` если в seed, иначе `fn:`
- [x] CLI после react-components; fixture `fetch('/api/users', { method: 'POST' })`
- [x] Golden **`v0.3-http.json`**; `callees` RegisterForm → `route:POST /api/users` + provenance `http-client`

### v0.3 — задача #7

- [x] Golden **`v0.3-fullstack.json`**: UI → Express/Nest/GraphQL → handler → `column:public.users.user_id`
- [x] Killer: RegisterForm CALLS `route:POST /api/users` HANDLES createUser WRITES column
- [x] E2E `golden_fullstack.rs`: `check` + `blast_radius column:…user_id` → RegisterForm / route / `gql:Query.users` + provenance
- [x] `route_to_data gql:Query.users` — уже #4, не дублировали

### v0.3 — задача #8

- [x] express-routes: last handler `wrapper(Class.method)` / `Class.method` (GeekyAnts иначе 0 HANDLES)
- [x] Dogfooding [GeekyAnts/express-typescript-postgres](https://github.com/GeekyAnts/express-typescript-postgres) (clone вне git): **11** `route` + HANDLES; `route-to-data GET /roles` → `UserController.getRoles`
- [x] README v0.3: extractors, fullstack-slice `route-to-data`, limitations (mount path)

Метрики 2026-08-17 (debug `ctxspan`, ноутбук):

| Граф | Cold `index` | Второй `index` (unchanged) | `stats` |
|------|----------------|----------------------------|---------|
| OSS express-typescript-postgres | **351 ms** (81 files → 527 nodes / 598 edges) | 24 ms (skipped 81, ~7% cold) | `route` **11**, HANDLES **11**, `column` 245, `table` 20, `migration` 28; нет `env` / `collection` |
| `fixtures/data-slice` (v0.2) | ~16–20 ms | 3–4 ms | `route` 2 (Axum) |

OSS `route-to-data GET /roles` → `fn:src/controllers/user.ts#UserController.getRoles`, provenance `express-routes`. Path — литерал `/roles`, без mount `/user` (backlog). До колонки нет: нет SQL-литералов `query("…")`.

### v0.2 — задача #1

- [x] SQLite schema **v2**: `file_hashes`, `idx_nodes_path`, миграция v1→v2
- [x] Инкрементальный `index` (BLAKE3 content hash, skip unchanged)
- [x] `index --force` — полная пересборка
- [x] Config `index.incremental` (default `true`)
- [x] `ExtractContext` seed + `RustExtractor` CallIndex из unchanged файлов
- [x] E2E `incremental.rs` + unit tests store/indexer; golden v0.1 без регрессии

### v0.2 — задача #1.1

- [x] `GraphStore::dependent_paths` — входящие CALLS/IMPORTS на changed paths (1 hop)
- [x] `to_index = hash_changed ∪ dependents`; file_hashes только для hash-changed
- [x] Тесты: `store`, `invalidation.rs` (rename callee, wrapper, CLI)

### v0.2 — задача #2

- [x] Crate **`ctxspan-extract-sql`** + `SqlMigrationsExtractor` (`sql-migrations`)
- [x] Парсинг `CREATE TABLE`, `ALTER TABLE ADD COLUMN` → `migration` / `table` / `column`, DEFINES, CONTAINS
- [x] `discover::sql_files` + mixed plan (`.rs` + `.sql`)
- [x] Multi-extractor persist (`source_extractor` per crate)
- [x] CLI: `RustExtractor` + `SqlMigrationsExtractor`; тесты `sql_migrations.rs`

### v0.2 — задача #3

- [x] **`fixtures/data-slice/`** — migrations only (`users`, `orders`, ALTER ADD COLUMN)
- [x] Golden subset **`fixtures/golden/v0.2-sql-migrations.json`** (DEFINES/CONTAINS)
- [x] E2E `golden_data_slice.rs`: `index fixtures/data-slice` + `check`

### v0.2 — задача #4

- [x] Crate **`ctxspan-extract-ts`** + `TypeScriptExtractor` (`typescript-core`)
- [x] tree-sitter TS/TSX/JS: `mod`, `fn`, `class`, `IMPORTS`, `CALLS`, `DEFINES`
- [x] `discover::typescript_files` + mixed plan (`.rs` + `.sql` + `.ts`/`.js`)
- [x] CLI: `RustExtractor` + `SqlMigrationsExtractor` + `TypeScriptExtractor`
- [x] Unit tests в crate + E2E `typescript_core.rs`

### v0.2 — задача #5

- [x] Indexer: накопление `seed_nodes`/`seed_edges` между extractors в одном прогоне
- [x] **`pg-queries`** в `ctxspan-extract-sql`: `PgQueriesExtractor`, TS/JS `pool.query('…')` → READS/WRITES на table/column (фильтр по seed)
- [x] Crate **`ctxspan-extract-mongo`** + `MongoQueriesExtractor` (`mongodb-queries`): `.collection('…')` + find/insert → READS/WRITES, узлы `collection:*`
- [x] CLI: порядок Rust → sql-migrations → typescript-core → pg-queries → mongodb-queries
- [x] `fixtures/data-slice/` + TS (`users.ts`, `getUser.ts`, `mongo.ts`) + golden **`v0.2-pg-mongo.json`**
- [x] Unit + E2E: `pg_queries.rs`, `mongo_queries.rs`, `golden_data_slice_pg_mongo.rs`

### v0.2 — задача #6

- [x] `discover::env_example_files` + включение в `indexer::plan`
- [x] Crate **`ctxspan-extract-env`** + `EnvVarsExtractor` (`env-vars`)
- [x] TS: `process.env.X` / `process.env['X']` → READS (fn→env); Rust: `std::env::var("X")` / `env::var("X")`
- [x] `.env.example` → узлы `file:*`, `env:*`, рёбра DOCUMENTS
- [x] CLI: 6 extractors (env-vars после mongodb-queries)
- [x] `fixtures/data-slice/` + `.env.example`, `src/config/auth.ts` + golden **`v0.2-env.json`**
- [x] Unit + E2E: `env_vars.rs`, `golden_data_slice_env.rs`

### v0.2 — задача #7

- [x] `AxumRoutesExtractor` (`axum-routes`) в `ctxspan-extract-rust`
- [x] `.route("/path", get|post|put|delete|patch(handler))` → узел `route:METHOD path`, ребро HANDLES → seed `fn:*`
- [x] CLI: 7 extractors (axum-routes сразу после rust-core)
- [x] `fixtures/data-slice/` + `Cargo.toml` / `src/main.rs` + golden **`v0.2-axum.json`**
- [x] Unit + E2E: `axum.rs`, `axum_routes.rs`, `golden_data_slice_axum.rs`

### v0.2 — задача #8

- [x] `MemoryGraph::blast_radius` — incoming BFS, default kinds READS/WRITES/CALLS/HANDLES
- [x] Query API + `GraphSession`: `BlastRadiusResponse` (`origin`, `summary: possibly_affected: N nodes`, `partial`)
- [x] CLI `ctxspan blast-radius NODE` + MCP tool `blast_radius`
- [x] E2E `blast_radius.rs` на data-slice: column→fn, rust fn→route, collection→fn
- [x] Полная цепочка column → rust fn → route в одном подграфе (#10)

### v0.2 — задача #9

- [x] `GraphQuery::env_usage` — incoming READS + DOCUMENTS; JSON без значений env
- [x] `MemoryGraph::route_to_data` — outgoing BFS, default HANDLES/CALLS/READS/WRITES
- [x] CLI `env-usage` / `route-to-data` + MCP tools
- [x] E2E data-slice: `JWT_SECRET` → verifyToken (без `changeme`); `POST /api/users` → create_user

### v0.2 — задача #10

- [x] `PgQueriesExtractor`: SQL-литералы в `.rs` (`query("…")` / `.query("…")`), не sqlx macros
- [x] data-slice Axum handlers: INSERT/SELECT на `users.user_id`
- [x] Golden **`v0.2-blast-radius.json`** + E2E `golden_data_slice_blast_radius.rs`
- [x] `blast_radius column:public.users.user_id` → rust fn + `route:POST /api/users`

### v0.2 — задача #11

- [x] Query API: `provenance.extractor` на рёбрах (`blast_radius`, `route_to_data`, `neighbors`, `references`)
- [x] petgraph/store читают `source_extractor` из SQLite (колонка уже была)
- [x] `BlastRadiusResponse.advisory`; `partial: true` при обрезке (US-8.2)
- [x] E2E: JSON `blast-radius` содержит `pg-queries`; `route-to-data` — `axum-routes`

### v0.2 — задача #12

- [x] Dogfooding [GeekyAnts/express-typescript-postgres](https://github.com/GeekyAnts/express-typescript-postgres) (clone вне git, `.ctxspan/` не коммитить)
- [x] README v0.2: CLI (`blast-radius`, `env-usage`, `route-to-data`, `--force`), MCP 9 tools, data-slice пример
- [x] OQ-22: пороги A/B/C **не** достигнуты — incremental `serve` не делаем

Метрики 2026-08-17 (debug `ctxspan`, ноутбук):

| Граф | Cold `index` | Второй `index` (unchanged) | `stats` |
|------|----------------|----------------------------|---------|
| OSS express-typescript-postgres | **218 ms** (81 files → 516 nodes / 587 edges) | 20 ms (skipped 81, ~9% cold) | `column` 245, `table` 20, `migration` 28; **нет** `env` / `collection` |
| `fixtures/data-slice` | 16 ms indexer / ~20 ms wall | 3–4 ms indexer (skip 9 files) | `column` 5, `collection` 1, `env` 1, `route` 2 |

OSS `blast-radius column:public.error_log.id` — только колонка (нет READS/WRITES: нет SQL-литералов `query("…")`; Express HANDLES — v0.3). `env-usage` пустой: `process.env` на уровне модуля / class method, нет `.env.example`. Полный slice `column`+`collection`+`env` — на data-slice.

OQ-22: 587 рёбер, cold index 0.22 с → триггер A (cold serve &gt; 5 с при &lt; 500k рёбер) не выполнен.

### Документация v0.2

- [x] **[V0.2.md](V0.2.md)** — scope, критерии «готово», порядок работ (стиль v0.1)

---

## В работе

[USAGE_REPORT_PLAN.md](USAGE_REPORT_PLAN.md): usage-отчёт разобран на проверяемые этапы. P0-срез честных пустых ответов начат: `find` и symbol-tools возвращают additive `status`/`next_step`; `callers`/`callees` различают `no_edges`, impact/route — `unlinked`. Следующий шаг — usage fixture/golden с object-literal resolver и ложным unique-method `CALLS`.

[GAPS.md](GAPS.md): строка записана там, где есть узел tree-sitter. Без строки остаются SQL-миграции, Prisma-схема, ClickHouse `.sql`, typedef GraphQL и `.env.example`. Узел с одним статическим ребром по-прежнему выглядит полным. OpenAPI-клиент с сервером не связан. §6 только отдельным решением.

План страницы графа: [VISUALIZE.md](VISUALIZE.md). Рекомендованные пункты списка на странице: отметка узлов, поиск по рисунку, файл ребра, глубина окрестности, цепочка импортов, общие рёбра простых циклов, модуль функции, список вызывающих, файлы правки на охвате.

---

## Дальше

Usage-отчёт: [USAGE_REPORT_PLAN.md](USAGE_REPORT_PLAN.md), следующий минимальный этап — §2, воспроизводимый JS usage fixture/golden; затем object-literal resolver и import-aware `CALLS` отдельными diff.

Не embeddings / HTTP MCP / tsc / OQ-22 / v0.9 без явной просьбы. Страница графа — [VISUALIZE.md](VISUALIZE.md), сначала срез 1. Порядок сверки с идеей — [GAPS.md](GAPS.md) § «В каком порядке». Поставка пользователю — скачанный бинарник и `ctxspan setup`, дальше `ctxspan upgrade`. Локальная сборка пяти файлов — `scripts/build-binaries.sh`.

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| v0.1 baseline | Закрыта; v0.1 golden и CLI без регрессий в v0.2 |
| Fixture v0.2 | `fixtures/data-slice/` + subset goldens; полный `v0.2-blast-radius.json` ✅ (#10) |
| Incremental | BLAKE3 hash; schema v2; invalidation **транзитивно** CALLS/IMPORTS (re-export, 2+ hop) ✅ #15 |
| Incremental US-1.2 5% | На rust-mini/data-slice **недостижимо** (процесс ~3–4 ms, skip 1–4 ms). Skip без extractors. Indexer не трогали. ✅ #16 |
| Incremental semantic | Сигнатура/тип без rename **не** invalidation. Без compiler не делаем. ✅ #18 закрыт без кода; v0.4+ с rust-analyzer/tsc |
| OQ-22 serve scale | Full load. Пороги A/B/C не выполнены (graph-ai 2419 edges / serve 14 ms; GeekyAnts 587). Snapshot/lazy не писали. ✅ #19 закрыт / отложен |
| sql-migrations | Эвристики CREATE/ALTER ADD; pg-queries ✅ (#5) |
| Extractors v0.2 | ts (#4), sql (#2–5), mongo (#5), env (#6); Axum HANDLES в rust ✅ (#7) |
| Killer question | blast_radius на column/collection — [SCENARIOS §4](SCENARIOS.md) |
| v0.1.1 backlog | N-10 drop() ✅ #5; impl fn id ✅ #6; Rust method CALLS ✅ #7 |
| typescript-core backlog v0.3+ | Method CALLS unique-name ✅ #8; path aliases (`@/…`) ✅ #9; bare `IMPORTS` `pkg:name` ✅ #10; EXTENDS/IMPLEMENTS unique class ✅ #11; tsc — #17 закрыт без кода (эвристик хватило); см. [V0.2.md](V0.2.md) |
| TS EXTENDS | потомок → предок; unique `class:` в seed; `interface` не kind; `React.Component` / member — пропуск; 0.90 |
| v0.2 закрыта как фаза | #1–#12 done; хвост 5% / OQ-22 не блокируют v0.3; Express HANDLES = v0.3 |
| Scope v0.3 | [V0.3.md](V0.3.md): Express, NestJS, GraphQL, React, fetch/axios → route/gql |
| express-routes | `app.get/post` + `router.get`; last handler identifier / `Class.method` / `wrapper(Class.method)`; mount: литерал `use` + default export Router, транзитивный join (`/v0/user/roles`) |
| nestjs-routes | `@Controller` на export class; HTTP-декораторы — соседи method в class_body; handler `Class.method`; `@Query` — graphql; `setGlobalPrefix` литерал или same-file ident |
| graphql | Nest `@Query/@Mutation/@Subscription` → RESOLVES; schema Query/Mutation/Subscription; Apollo `resolvers` map identifier → unique `fn` |
| react-components | PascalCase+JSX → component; custom useXxx → hook; RENDERS (`<Cmp />`, `component={PascalCase}`, `React.lazy`); html/lowercase/string/`HOC` без JSX — пропуск |
| http-client | fetch/axios литерал **или** static template; identifier `{ url, method }` (orval); unique `*Document` cross-file; interpolated skip; 0.70 |
| golden fullstack | `v0.3-fullstack.json` = union слоёв + READS/WRITES; `blast_radius` колонки → RegisterForm (depth 3) |
| Scope v0.3.1 | [V0.3.1.md](V0.3.1.md): хвост стека; #17–#19 без кода; Prisma/Kafka/Next.js — нет |
| Scope v0.3.2 | [V0.3.2.md](V0.3.2.md): хвосты Twenty/Lola; закрыта 2026-08-28 |
| Scope v0.4 | [V0.4.md](V0.4.md): Sequelize + kafkajs (Lola), MCP multi-root, incoming `route_to_data`; **не** Prisma/Next; чеклист закрыт 2026-08-30 |
| Scope v0.4.1 | [V0.4.1.md](V0.4.1.md): unique `KafkaTopics.x`; `@InjectModel`; чеклист закрыт 2026-08-30 |
| Scope v0.5 | [V0.5.md](V0.5.md) закрыта 2026-08-30: #2–#7 код; #8 spike без crate; #9 без кода |
| Scope v0.6 | [V0.6.md](V0.6.md) чеклист #1–#8 закрыт 2026-08-30: P0 свежесть/coverage/замер/route path; P1 CH/Mongo/Apollo; не embeddings |
| Scope v0.8 | [V0.8.md](V0.8.md) закрыта 2026-08-31: live крупные стеки; redux slice; CH в `.rs` |
| Home yaml | `~/.ctxspan/ctxspan.yaml`; нет `languages`; graph.db в репо; walk-up не берёт home yaml как `$HOME`. ADR-031 |
| watch | `ctxspan watch`: первый инкрементальный index, затем `notify` и повтор через 400 мс. Игнор `.ctxspan/`, `.git`, `target`, `node_modules`. Git hook нет |
| span | Якоря: бэктик, `METHOD /path`, `env` с `_`, относительный путь, node id. `route`/`gql` → `route_to_data`, иначе `blast_radius`; для `env` ещё `documented_in`. Нет якоря или нет узла — пустой stdout. Бюджет 40 (max 200). Строк в графе нет, в пакете только `path` |
| OpenCode plugin | `.opencode/plugins/ctxspan.ts`. v2: `prompt` + `context` + `compaction`. v1.18.29+: `server()`. Пакет только в system, текст пользователя не переписывается. Пустой stdout (код 0) — ничего не добавлять. Нет бинарника, нет графа, ненулевой код — одна строка в system и stderr |
| setup | `ctxspan setup`: копия бинарника в пользовательский bin, PATH, плагин `~/.config/opencode/plugins/ctxspan.ts` с абсолютным путём, `mcp.servers.ctxspan` в глобальном конфиге OpenCode (`protocol: legacy`, `codemode: false`). Каталог — `$XDG_CONFIG_HOME/opencode` или `~/.config/opencode`. Если есть `opencode.jsonc`, сервер пишется в него, комментарии остаются; иначе в `opencode.json`. `index` без `.ctxspan/` создаёт его |
| Хост сейчас | Пользователи запускают MCP у разных моделей и харнессов. Продуктовая обвязка пока только OpenCode (плагин до модели). Правила Cursor (`alwaysApply`) к этой поставке не относятся |
| Nest object Controller | `@Controller({ path: 'lit' })` → литерал path; `version` не в id |
| CJS Express | `exports.fn =` → `fn:`; `require('./x').method` HANDLES |
| Apollo gql const | unique `export const Name = gql` без суффикса Document; `${}` skip |
| Mongo unique model | unique `mongoose.model('User')` → `User.find*` в любом файле |
| Serve petgraph reload | SQLite — источник правды; petgraph — кэш; reload если MAX(indexed_at) ≠ на загрузке. ADR-029. Не OQ-22 lazy |
| Dual `route:` path | `path` узла — первый extractor; HANDLES multi. ADR-030 |
| Mongo mongoose | `model`/`Schema` `{ collection: 'lit' }` или имя модели as-is (не pluralize); unique in-file `User.find()`; ident / `collection(name)` / `${}` skip |
| ClickHouse | `ch_table`/`ch_column`/`ch_mv`, не `table:public.`; БД `default`; `this.member.query` + `command` DDL литерал MergeTree; ident/`${}` skip; sql-migrations skip MergeTree |
| Fastify | `route:` + HANDLES как Express; `register` prefix; ident/anon skip |
| OpenAPI-only | spike без crate: YAML→route без tsc возможен; dual `route:` с HTTP extractors |
| Sequelize | `@Table`/`tableName` → `table:public.x`; `Class.method` и `this.fooModel` → `Foo`/`FooEntity`; `@InjectModel(Class)` на param/field; не pluralize |
| TypeORM | `@Entity`/`name`/`tableName` → `table:` + `@Column` → `column:`; `getRepository(Class)` / `@InjectRepository`; без имени — имя класса; ident skip |
| Next.js | `app/**/route.ts` export GET/POST + `page.tsx` default → `route:` HANDLES; `[id]` → `:id`; Pages API default → GET; не дублировать React |
| RabbitMQ | amqplib литерал/`Type.member` → exchange/queue/binding; BINDS; publish/consume |
| Kafka | литерал send/subscribe; Nest `*kafka*.emit('…')` PUBLISHES; `@EventPattern('…')` CONSUMES; unique `Type.member` в индексе; ident / env prefix / ambiguous skip |
| MCP multi-graph | несколько `--config`; без склейки id; `root` на matches; `stats.graphs` |
| OQ-23 Nest path | ✅ #2–#4 + follow-up: unique enum/object `ApiPath.x` в индексе; без tsc |
| OQ-24 http-client | ✅ #5+#7 orval `{url,method}`; hop component→route; `gql` tagged / `useQuery`; v0.6 #8 unique `*Document` |
| Live Nest+React dogfood | Lola-front 2026-08-30: component→route **50**, CALLS→route **225**; Twenty + `twenty-shared`: route **12** (нет `POST /`), gql 16 |
| OQ-25 find substring | ✅ v0.3.2 #8 без кода: точное имя / `%#Name` / `%.name` / `%::name`; `SignIn` ≠ `SignInUp` by design |
| find MCP | `%::name` / `%#name` / `%.name` (id и name); лимит 50; без LIKE ESCAPE; description не «только Rust» |
| env module/class | `process.env` вне fn → `mod:`/`file:` seed; class method → `fn:file#Class.method`; constructor/field — не модуль |
| N-10 drop | simple-name CALLS пропускают `fn` из `impl`; узел остаётся; free `fn drop` без регрессии |
| Rust impl fn id | `fn:crate::mod::Type.method`; kind `fn`; trait не в id; `find drop` → `%.drop` |
| Rust method CALLS | unique `.m` / `Type::method` на `impl_fn_ids`; неоднозначно → нет ребра; 0.85 |
| TS method CALLS | unique `obj.foo()` / `obj?.foo()` / `User.save()` на `fn:file#Class.method`; free `#foo` не в unique `.foo`; неоднозначно → нет ребра; 0.85 |
| TS path aliases | nearest `tsconfig.json` `paths`+`baseUrl`; JSONC; relative `extends`; id = реальный файл |
| TS bare IMPORTS | `pkg:name` (`pg`, `@nestjs/common`, subpath → пакет); без node_modules/version; `@/` не пакет; 0.90 |
| MCP index в плане | После изменений графа: в плане отдельный пункт `ctxspan index .` + reload MCP + `find`/`stats`; не закрывать с «граф устарел» |
| OSS NestJS #20 | [boyd999/starter-react-nest](https://github.com/boyd999/starter-react-nest): `route` 1 + `component` 1; clone вне git; `.ctxspan/` не в graph-ai |
| MCP UX #22 | `stats` `indexed_at`+`index_age_seconds`; callers/callees `confidence` (CALLS); find `fn_role` method/free; JSON additive |
| OQ-23 Nest path | см. выше: v0.3.2 #2–#4 |

Решения v0.1 — см. предыдущие записи STATUS / [V0.1.md](V0.1.md).

---

## Последняя сессия

**Дата:** 2026-12-04

Usage-отчёт разобран в [USAGE_REPORT_PLAN.md](USAGE_REPORT_PLAN.md): отделены актуальные дефекты от уже реализованных возможностей (`incremental`, `watch`, GraphQL extractor, `confidence`). Начат P0: `find` и ответы с разрешением символа получили additive `status`/`next_step`; `callers`/`callees` помечают `no_edges`, `blast_radius`/`route_to_data` — `unlinked`. MCP instructions запрещают трактовать пустой массив как доказанное отсутствие связи. Добавлены unit и MCP E2E; `cargo test --workspace` прошёл после отдельного повтора visualize-тестов с разрешённым локальным портом.

### Dogfooding ctxspan

| Поле | Значение |
|------|----------|
| **Использован** | нет |
| **Этап** | код · проверка через CLI и MCP E2E |
| **Index** | `cargo run -p ctxspan -- index .`: 83 indexed / 129 skipped, 3057 nodes / 5913 edges |
| **Tools** | — |
| **Оценка** | частично: MCP не подключён в текущем harness; контракт проверен JSON-RPC E2E и CLI `find`/`stats` |
| **Улучшить** | нужен MCP tool в текущей сессии, чтобы проверить новый ответ тем же клиентом; reload MCP остаётся ручным шагом пользователя |
| **Рекомендации** | после P0 добавить компактный `summary`-формат с оценкой размера ответа; затем встроенный source fallback вместо внешнего grep |

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
| 2026-12-04 | Usage-отчёт: план исправлений; `status`/`next_step` для пустых и неполных graph-tool ответов |
| 2026-12-04 | `ctxspan upgrade` при HTTP 407 повторяет запрос мимо прокси и в WSL через `curl.exe` |
| 2026-12-04 | `ctxspan setup` пишет MCP-сервер в `opencode.jsonc`, если он есть, и в `$XDG_CONFIG_HOME/opencode` |
| 2026-12-04 | `ctxspan upgrade` ставит последний GitHub Release для этой ОС на место текущего бинарника |
| 2026-12-04 | Охват включает входящие IMPORTS/EXTENDS/IMPLEMENTS; кнопка «Кого заденет» остаётся нажатой |
| 2026-12-04 | Граф модулей: круг на компонент с зазором 280; на холсте −, процент и + |
| 2026-12-04 | `visualize` в WSL открывает браузер Windows через `wslview` или `cmd.exe`, не через `xdg-open` |
| 2026-12-04 | Корень `index` — cwd с новым `.ctxspan/` или родитель с уже существующим; сосед вне этого дерева не читается |
| 2026-12-04 | `.md` индексатор не читает: его нет в списке расширений `discover` |
| 2026-12-04 | GraphQL-операция после `#`-комментария индексируется; SQL/CH не режут строку по индексу `to_uppercase` |
| 2026-12-04 | Паника index: `strip_gql_keyword` режет `query` по байтам на `# Журнал` |
| 2026-12-04 | README: основной путь — скачанный бинарник и `setup`; сборка отдельно |
| 2026-12-04 | `scripts/build-binaries.sh`: macOS 11+ (две арх.), Ubuntu 22.04+ x86_64/arm64, Windows 10/11 x64 |
| 2026-12-04 | Страница графа: отметка узлов, цепочка импортов, вызывающие, общие рёбра простых циклов |
| 2026-12-04 | «На рисунке» скрывает рёбра открытого рисунка и пишет, сколько осталось |
| 2026-12-04 | Страница графа: карточка узла по клику, наборы связей, `GET /api/blast`. Список следующих фич в VISUALIZE.md |
| 2026-12-04 | `ctxspan visualize`: окрестность, циклы, хабы, путь, дыры, граница. `coverage` снова читает `line` |
| 2026-12-04 | План страницы графа: [VISUALIZE.md](VISUALIZE.md), код не начат |
| 2026-12-04 | Строка у extractors с узлом tree-sitter; force index; recall-пара SQL 1 из 2 |
| 2026-12-03 | `ctxspan watch`; release workflow на теге `v*`; обзорные документы приведены к `.ctxspan/` |
| 2026-12-03 | `boundaries`: IMPORTS через границу pkg/crate/mod |
| 2026-12-03 | `shared`: один topic/route/env id в нескольких графах, без склейки баз |
| 2026-12-03 | CI: `.github/workflows/ci.yml` — `cargo test --workspace` и тесты плагина OpenCode |
| 2026-12-03 | Ответ CLI/MCP: `stale`, если индекс старше часа или без `indexed_at` |
| 2026-12-03 | Пустой impact: `omitted_by_limit` и `unlinked` в blast_radius, route_to_data и span `limits` |
| 2026-12-03 | Узел `line`, ребро `source_path`/`source_line`, provenance в ответе; схема 3. Rust, TS, Axum |
| 2026-12-03 | [GAPS.md](GAPS.md): сверка всего сервиса с исходной идеей, без правок кода |
| 2026-12-03 | `ctxspan setup`: PATH, плагин OpenCode, MCP; `index` создаёт `.ctxspan/`; ошибка span больше не молчит |
| 2026-12-03 | Хост поставки пока OpenCode; Cursor rules не часть продукта |
| 2026-12-03 | PATH для готового бинарника: macOS, Ubuntu, Windows; `cargo install` только сборка из исходников |
| 2026-12-03 | Плагин OpenCode: `ctxspan span` в system до модели; v2 context/compaction и v1 server() |
| 2026-12-03 | `ctxspan span`: якоря → пакет; пустой stdout без узла; E2E data-slice |
| 2026-12-03 | Сверка: харнесс OpenCode всё ещё план, код `ctxspan span` не начат |
| 2026-10-11 | План харнесса контекста для OpenCode: `ctxspan span` + плагин до LLM; код не начат |
| 2026-08-31 | MCP полный рестарт: serve_started_at = memory_loaded_at 22:27; find v0.8 extractors живые |
| 2026-08-31 | v0.8 закрыта: large OSS + redux/CH-.rs/prepare_typed/Apollo .graphql; acceptance exit 0 |
| 2026-08-31 | Reload снова: граф 2269/4463 живой; serve_started_at всё ещё 30.08 23:58 |
| 2026-08-31 | React RENDERS: skip unique-name при import из npm-пакета; precision 80% → 100% |
| 2026-08-31 | Канвасы готовности: v0.7 AND + precision; история экспертных баллов 30–31.08 |
| 2026-08-31 | Аудит после reload: контракт v0.7 зелёный; mcp.json ещё `--config`; serve-процесс от 30.08 |
| 2026-08-31 | Linux musl binary `dist/ctxspan` для WSL (x86_64 static-pie, ~14 MiB) |
| 2026-08-31 | Уточнение: P0/P1 = продакшен-режим ядра, не порог 85 по 9 слоям; чеклист закрыт с fixture-escape на CH/Mongo |
| 2026-08-30 | MCP после перезапуска окна: coverage + serve_started_at живые; dual HANDLES; UsersPage→gql |
| 2026-08-30 | Reload MCP: sqlite 2191/4384 живой; serve-процесс старый (нет coverage / serve_started_at) |
| 2026-08-30 | v0.6 #8: unique *Document → gql + CALLS; чеклист #1–#8 закрыт |
| 2026-08-30 | v0.6 #7: mongoose в mongodb-queries; fixture users+orders; live app нет |
| 2026-08-30 | v0.6 #6: live CH SELECT 1 / interpol skip; fixture this._connection.query + command DDL |
| 2026-08-30 | v0.6 #5: first-writer `path` на upsert; dual HANDLES Next+Fastify; ADR-030 |
| 2026-08-30 | v0.6 #4: замер CALLS rust-mini 100% / HANDLES fullstack 100% (9+4 TP, 0 FP) |
| 2026-08-30 | v0.6 #3: coverage CLI/MCP — дыры HANDLES / READS\|WRITES / RESOLVES |
| 2026-08-30 | v0.6 #2: serve reload petgraph по indexed_at; stats.serve_started_at / memory_loaded_at |
| 2026-08-30 | v0.6 открыта: P0/P1 продакшен-режим; #1 документ |
| 2026-08-30 | План до продакшена: P0 свежесть serve + coverage + замер; P1 live CH/Mongo/Apollo; P2 не начинать |
| 2026-08-30 | Оценка продакшен-готовности стека: пилот ~71 на Nest/React/PG/GQL/Express; CH/Mongo fixture |
| 2026-08-30 | MCP после полного рестарта: blast_radius/route_to_data/neighbors живые (ch_table 4, queue BINDS, dual HANDLES) |
| 2026-08-30 | v0.5 закрыта: #9 embeddings без кода; чеклист #1–#9 |
| 2026-08-30 | v0.5 #8 OpenAPI spike без crate: YAML→route без tsc; dual route: с HTTP extractors |
| 2026-08-30 | v0.5 #7 Fastify: get/post/route + register prefix → route HANDLES |
| 2026-08-30 | v0.5 #6 ClickHouse: ch_table/ch_mv/ch_column, не table: PG; client insert/query |
| 2026-08-30 | v0.5 #4 Next.js: App/Pages file path → route + HANDLES |
| 2026-08-30 | v0.5 #3 TypeORM: @Entity table/column + getRepository/InjectRepository READS/WRITES |
| 2026-08-30 | v0.5 #2 Prisma: schema.prisma table/column + client READS/WRITES |
| 2026-08-30 | v0.4.1 unique KafkaTopics + InjectModel; V0.5.md документ Prisma/Next |
| 2026-08-30 | v0.4 #1–#9: sequelize+kafkajs, multi --config, incoming route_to_data; по коммиту на пункт |
| 2026-08-30 | Reload MCP: stats indexed_at / find fn_role / callers confidence; live Lola/Twenty цифры те же |
| 2026-08-30 | Live dogfood: lola component→route 50 / CALLS→route 225; Twenty+shared route 12, нет POST / |
| 2026-08-28 | Follow-up после v0.3.2: denylist logger.error; unique ApiPath enum; orval hop component→route; gql useQuery |
| 2026-08-28 | v0.3.2 #7+#9: lola CALLS→route 35; Twenty route 0 / gql 16; чеклист #1–#10 закрыт; v0.4 не начинать |
| 2026-08-28 | v0.3.2 #4: OQ-23 C закрыт без кода (пакетный ApiPath → v0.4/tsc) |
| 2026-08-28 | v0.3.2 #2+#3: Nest PathArg Unresolved skip; same-file const/template |
| 2026-08-28 | v0.3.2 #5: http-client orval `{url,method}` + static template; live lola → #7 |
| 2026-08-28 | v0.3.2 #6: init дописывает `.ctxspan/` в `.gitignore` |
| 2026-08-28 | v0.3.2 #8 find by design (OQ-25); #10 CONFIG reload MCP vs indexed_at |
| 2026-08-28 | v0.3.2 старт: V0.3.2.md + OQ-23…25; чеклист #1–#10 до v0.4 |
| 2026-08-28 | Dogfood все git-репо Lola: front route 66 + component 244; OQ-23 не на Lola; CALLS→route 0 |
| 2026-08-28 | OQ-23: Nest path не литерал → ложный `route:METHOD /`; v0.3.1 без кода; MCP #22 после reload ок |
| 2026-08-28 | Follow-up: MCP #22 поля в CLI да / live MCP нет (нужен reload); dogfood twentyhq/twenty — route 5, component 203 |
| 2026-08-28 | v0.3.1 #22: MCP UX stats age / callers confidence / find fn_role; чеклист #1–#22 закрыт; v0.4 не начинать |
| 2026-08-28 | v0.3.1 #21: Precision fullstack-slice RENDERS 100% / URL 100% (1+1 TP, 0 FP); ближайшая #22 MCP UX |
| 2026-08-28 | v0.3.1 #20: OSS boyd999/starter-react-nest — route 1, component 1; ближайшая #21 Precision |
| 2026-08-28 | v0.3.1 #19: OQ-22 закрыт/отложен без кода A/B/C; graph-ai 2419 edges, serve 14 ms; ближайшая #20 OSS NestJS |
| 2026-08-28 | v0.3.1 #18: semantic invalidation закрыт без кода; без compiler не делаем; ближайшая #19 OQ-22 |
| 2026-08-28 | v0.3.1 #17: tsc закрыт без кода; эвристик #8–#10 хватило; ближайшая #18 |
| 2026-08-28 | v0.3.1 #16: US-1.2 замер второго index; 5% недостижимо на крошечном fixture; indexer без правок |
| 2026-08-28 | v0.3.1 #15: transitive invalidation CALLS/IMPORTS (re-export 2+ hop) |
| 2026-08-28 | v0.3.1 #14: React.lazy / `component={Cmp}` RENDERS |
| 2026-08-28 | v0.3.1 #13: GraphQL @Subscription + Apollo resolvers map |
| 2026-08-28 | v0.3.1 #12: Nest setGlobalPrefix(ident) same-file string literal |
| 2026-08-28 | v0.3.1 #11: TS class EXTENDS/IMPLEMENTS на unique `class:`; neighbors + EXTENDS |
| 2026-08-28 | Правило: план всегда включает `index` + reload MCP, если менялся граф |
| 2026-08-28 | v0.3.1 #10: bare IMPORTS `pkg:name`; golden v0.3.1-pkg.json |
| 2026-08-28 | v0.3.1 #9: tsconfig paths aliases → IMPORTS; dogfood Рекомендации |
| 2026-08-18 | v0.3.1 #8: unique TS method CALLS + optional chaining; dogfood Рекомендации |
| 2026-08-18 | v0.3.1 #22: MCP UX stats age / callers confidence / find Type.method (dogfood) |
| 2026-08-18 | v0.3.1 #7: unique Rust method CALLS; dogfood Рекомендации |
| 2026-08-18 | v0.3.1 #6: impl fn id `Type.method`, golden `S.m` |
| 2026-08-17 | v0.3.1: #6 Rust impl fn ≠ free fn id; бывшие #6–#20 → #7–#21 |
| 2026-08-17 | v0.3.1 #5: N-10 drop() не CALLS на impl Drop |
| 2026-08-17 | v0.3.1 #4: process.env на модуле и Class.method, GeekyAnts env-usage |
| 2026-08-17 | v0.3.1 #3: Express mount prefix, GeekyAnts `GET /v0/user/roles` |
| 2026-08-17 | v0.3.1 #2: find `%#Name` / `.method`, MCP description не «только Rust» |
| 2026-08-17 | v0.3.1 #1: V0.3.1.md scope долга до v0.4 |
| 2026-08-17 | v0.3 #8: wrapper(Class.method) HANDLES, GeekyAnts 11 routes, README v0.3 |
| 2026-08-17 | v0.3 #7: v0.3-fullstack golden UI→API→data, blast_radius column→RegisterForm |
| 2026-08-17 | v0.3 #6: http-client fetch/axios CALLS seed route/gql, v0.3-http golden, callees RegisterForm |
| 2026-08-17 | v0.3 #5: react-components RENDERS/USES_HOOK, v0.3-react golden, references UserCard |
| 2026-08-17 | v0.3 #4: graphql RESOLVES, v0.3-graphql golden, route-to-data gql:Query.users |
| 2026-08-17 | v0.3 #3: nestjs-routes HANDLES, v0.3-nestjs golden, route-to-data POST /users |
| 2026-08-17 | v0.3 #2: fixtures/fullstack-slice, v0.3-express golden, route-to-data Express |
| 2026-08-17 | v0.3 #1: ctxspan-extract-express, HANDLES app.get/post |
| 2026-08-17 | #12: OSS dogfood GeekyAnts/express-typescript-postgres, README v0.2 |
| 2026-08-17 | #11: provenance.extractor в Query JSON, advisory, partial test |
| 2026-08-17 | #10: v0.2-blast-radius golden, pg-queries SQL в .rs, column→fn→route |
| 2026-08-17 | #9: env_usage + route_to_data, CLI + MCP, names-only env |
| 2026-08-17 | #8: blast_radius incoming BFS, CLI + MCP, E2E data-slice |
| 2026-08-17 | #7: axum-routes HANDLES, v0.2-axum golden, data-slice Axum stub |
| 2026-07-31 | #6: ctxspan-extract-env, v0.2-env golden, discover env_example_files |
| 2026-07-31 | Backlog v0.3+: TS path aliases, bare IMPORTS, method calls |
| 2026-07-31 | #4: ctxspan-extract-ts (typescript-core) + discover + E2E |
| 2026-07-30 | #3: fixtures/data-slice + v0.2-sql-migrations golden |
| 2026-07-30 | #1.1: invalidation callers по рёбрам (1 hop) |
| 2026-07-29 | #1.1 в план: edge invalidation; transitive/semantic → v0.3+ backlog |
| 2026-07-29 | #1: SQLite v2 + incremental index + `--force` |
| 2026-07-29 | V0.2.md + переход на фазу v0.2 |
| 2026-07-29 | 12: README + LICENSE; v0.1 criteria complete |
| 2026-07-29 | 11: dogfooding mini-redis |
| 2026-07-29 | 10b: MCP agent hints + N-9 backlog |
| 2026-07-29 | MCP serve (rmcp) + GraphSession + 6 tools |
| 2026-07-29 | petgraph + neighbors CLI |
| 2026-07-29 | fixtures/rust-mini + golden + ctxspan check |
| 2026-07-29 | Query API: find / callers / callees / references / stats |
| 2026-07-29 | CALLS + SQLite graph.db |
| 2026-07-29 | tree-sitter Rust extractor + IMPORTS |
| 2026-07-29 | OQ-22 масштабирование serve |
| 2026-07-29 | Обход файлов + index discovery |
| 2026-07-05 | Workspace migration |
| 2026-07-05 | init + `.ctxspan/` + config load |
