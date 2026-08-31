# Извлекатели (extractors) — graph-ai

План модулей, которые достают узлы и рёбра из кода и конфигов.  
**Целевой стек v0.2–v0.3:** PostgreSQL, MongoDB, React, Express, NestJS, GraphQL.  
Scope текущей версии: [V0.7.md](V0.7.md). [V0.6.md](V0.6.md) закрыта (#1–#8). [V0.5.md](V0.5.md) закрыта. **v0.4** / **v0.4.1** закрыты.

Общий trait (черновик):

```rust
trait Extractor {
    fn name(&self) -> &str;
    fn extract(&self, ctx: &ExtractContext) -> ExtractResult; // nodes + edges
}
```

---

## Языки

### rust-core (v0.1, P0)

**Что извлекает:** File, Module, Function, Struct, Enum, Trait, Impl, Const, Use/import.

**Источник:** tree-sitter (grammar rust), обход AST.

**Рёбра:** DEFINES, IMPORTS, CALLS (best effort), REFERENCES (text match + scope).

**Уверенность:**
- DEFINES, IMPORTS (явные `use`) — 0.95+
- CALLS (прямой вызов `foo()`) — 0.85–0.95
- CALLS через trait / макрос — 0.3–0.6 или пропуск

**Ограничения:** `macro_rules!`, `include!`, trait objects, `dyn`, async trait. Simple-name CALLS не на `fn` из `impl` (N-10). Impl-метод: `fn:crate::mod::Type.method`. Method / UFCS CALLS — unique-name на `Type.method` (неоднозначно → нет ребра).

---

### typescript-core (v0.2, P0)

**Что:** Module, Function, Class, Interface, Type, Import/Export.

**Источник:** tree-sitter typescript / javascript.

**Рёбра:** IMPORTS, CALLS, EXTENDS, IMPLEMENTS.

**Уверенность:** ниже Rust из‑за dynamic import, `require()`, barrel exports.

**Ограничения:** relative IMPORTS, `tsconfig` `paths` (+ `baseUrl`, JSONC, relative `extends`), bare IMPORTS → `pkg:name` (без `node_modules` / version / `fn` из пакета). Method CALLS: unique-name на `fn:file#Class.method` (`obj.foo()` / `obj?.foo()` / `User.save()`, confidence 0.85); неоднозначно → нет ребра; free `fn:file#foo` в unique `.foo` не участвует. Bare `obj.error()` / `this.logger.warn()` без type hint **не** биндятся на единственный `.error`/`.warn`/`.log`/… в графе (`CommandLogger.error`); typed `CommandLogger.error()` остаётся. Subscript / computed — пропуск. EXTENDS/IMPLEMENTS: unique `class:` в seed (same-file, иначе ровно один `#Name`), confidence 0.90; `interface` не kind; `React.Component` / member / qualified — пропуск. `tsconfig.app.json` без `extends` из `tsconfig.json` — пропуск. `require()` / dynamic `import()` — пропуск.

**tsc / language service:** не нужен после #8–#10 (unique method CALLS, tsconfig `paths`, bare IMPORTS `pkg:name`). Fixtures и goldens закрыты без tsc. Опциональный backlog **v0.4**, если unique-name окажется мало на живом репо.

---

## Данные — PostgreSQL

### sql-migrations (v0.2, P0)

**Узлы:** SqlTable, SqlColumn, Migration (file)

**Источники:** `migrations/*.sql`, `CREATE TABLE`, `ALTER TABLE`.

**Рёбра:** DEFINES (migration → table), CONTAINS (table → column)

**Уверенность:** 0.95+ для статического SQL в migration-файлах.

---

### pg-queries (v0.2, P0)

**Узлы:** связь Function → SqlTable/Column

**Рёбра:** READS, WRITES

**Источники:**
- Node: `pool.query('SELECT ... FROM users')`, `client.query(...)`
- Rust: `query("…")` / `.query("…")` / `.prepare_typed("…")` / `.prepare` / `.query_opt` / `.execute` / `.batch_execute` со строковым литералом SQL (не `sqlx::query!` — v0.4+). Методы в `impl` резолвятся по unique `Type.method`.
- SQL-строковые литералы в `.ts` / `.js` / `.rs`

**Уверенность:** 0.7–0.9 (парсинг SQL строк — эвристика)

**Не видит:** SQL через `$queryRaw` без литерала; Query builder без литерала. Sequelize — [V0.4.md](V0.4.md) #5. Prisma — extractor `prisma`. TypeORM — extractor `typeorm`.

---

## Данные — MongoDB

### mongodb-queries (v0.2, P0; mongoose v0.6)

**Узлы:** `collection:name` (MongoField не эмитим)

**Рёбра:** READS, WRITES (с seed `fn`, в т.ч. `Class.method`)

**Источники:**
- native driver: `db.collection('users')` литерал; `.find` / `findOne` / `aggregate` → READS; `insertOne` / `insertMany` / `updateOne` / `deleteOne` / `replaceOne` → WRITES
- mongoose: `mongoose.model('User', schema)` / `model('User', schema)` → `collection:` из явного `{ collection: 'users' }` на Schema (второй аргумент `new Schema`, строковый литерал) **или** из имени модели **как есть** (не pluralize, как Sequelize)
- `new Schema(..., { collection: 'orders' })` / `new mongoose.Schema(...)` литерал → `collection:orders`
- `User.find()` / `findOne` / `insertOne` и тот же набор методов, что native, на **уникальном** ident модели, привязанном в том же файле (`const User = mongoose.model(...)`)

**Уверенность:** READS 0.80, WRITES 0.85 для литерала.

**Не видит:** `db.collection(name)` / `collection(process.env.X)` / template с `${}`; ident имя модели `mongoose.model(name)`; неоднозначный ident (два model на одно имя с разными коллекциями); `User.find()` если модель не bound в файле; aggregation pipeline без имени коллекции.

---

## Фреймворки — backend HTTP

### axum-routes (v0.2, P1)

**Узлы:** HttpRoute `{ method, path }` — id `route:METHOD path`

**Рёбра:** HANDLES (route → handler function)

**Источники:**
- `.route("/api/users", post(create_user))`
- `.route("/api/users/{id}", get(get_user))`
- method: `get` / `post` / `put` / `delete` / `patch` или `axum::routing::post`
- handler: identifier или `scoped_identifier` (`handlers::create_user`)

**Уверенность:** 0.85+ (реализация 0.90) для строкового литерала path + резолва handler на seed `fn:*`

**Не видит:** path не литерал; `.nest("/api", subrouter)`; middleware; MethodRouter без `.route`.

Живёт в `ctxspan-extract-rust` (`AxumRoutesExtractor`), после rust-core.

### express-routes (v0.3, P0)

**Узлы:** HttpRoute `{ method, path }`

**Рёбра:** HANDLES (route → handler function)

**Источники:**
- `app.get('/users', getUsers)`, `router.post('/users', createUser)`
- `router.route('/users').get(handler)` — path из `.route(литерал)`
- middleware: последний handler после path (`router.get('/users/:id', auth, getUser)`; `wrapper(UserController.getRoles)` / `UserController.getRoles`)
- mount: `app.use('/prefix', router)` / `router.use('/prefix', child)` — литерал path + identifier; Router из `Router()` / `express.Router()` и `export default`; default import `./` / `../` (в т.ч. `index.ts`); префиксы транзитивно

**Уверенность:** 0.85+ (реализация 0.90) для строкового литерала path (начинается с `/`) + именованной функции в seed `fn:*`

**Не видит:** `app.use(dynamicRouter)`, path из переменной, anonymous `(req, res) => {}`, `app.use(fn)` без path, named re-export Router, второй аргумент `use` не identifier.

Живёт в `ctxspan-extract-express` (`ExpressRoutesExtractor`), после typescript-core (нужен seed fn).

---

### nestjs-routes (v0.3, P0)

**Узлы:** HttpRoute `{ method, path }` (path = prefix controller + method path)

**Рёбра:** HANDLES (route → controller method)

**Источники:**
- `@Controller('users')` + `@Get()`, `@Post(':id')`
- same-file `const PATH = '/foo'` и template из литералов / same-file const (`` `${prefix}/x` ``, `` `/static` ``)
- unique `enum ApiPath { Webhooks = 'webhooks' }` / `const ApiPath = { Webhooks: 'webhooks' }` **в индексируемых файлах** → `` `${ApiPath.Webhooks}/google` `` (без tsc / `node_modules`)
- глобальный prefix: `setGlobalPrefix('api')` или same-file `const p = 'api'; setGlobalPrefix(p)`

**Уверенность:** 0.9+ (реализация 0.90) для статических декораторов; handler seed `fn:file#Class.method`

**Не видит:** `setGlobalPrefix` из другого файла / member (`config.api`) / `process.env`; path `@Controller`/`@Get`/`@Post` — bare ident из import без unique enum/object в дереве; неоднозначный `ApiPath.x` (два разных литерала); package только в `node_modules` / `dist` — **пропуск**, без ложного `route:METHOD /` ([OQ-23](OPEN_QUESTIONS.md#oq-23-nest-controller--get--post--path-не-строковый-литерал)); динамическая регистрация модулей без AST-паттерна; `@Query` / `@Mutation` / `@Resolver` (extractor graphql).

Живёт в `ctxspan-extract-nestjs` (`NestJsRoutesExtractor`), после typescript-core и express-routes.

---

## GraphQL

### graphql (v0.3, P0)

**Узлы:** GraphQLOperation (`gql:Query.users`, `gql:Mutation.createUser`, `gql:Subscription.userAdded`), GraphQLType (`gql_type:User`)

**Рёбра:**
- RESOLVES (operation → resolver fn)
- DEFINES (schema file → type/operation)
- READS / WRITES (resolver fn → PG column / Mongo collection — через pg-queries / mongodb-queries)

**Источники:**
- `.graphql` / `.gql` schema files — эвристика: `type User` → `gql_type:User`; поля в `type Query` / `type Mutation` / `type Subscription` → `gql:Query.name`
- NestJS code-first: `@Query()`, `@Mutation()`, `@Subscription()` на методе класса → `gql` + RESOLVES на seed `fn:file#Class.method` (имя метода; строковый первый аргумент перекрывает)
- Apollo Server: `resolvers: { Query: { users: listUsers } }` / `const resolvers = …` — identifier → unique seed `fn` (0.90); arrow / spread / type map (`User:`) — пропуск

**Уверенность:** 0.90 для Nest `@Query`/`@Mutation`/`@Subscription` и Apollo identifier; 0.85 для DEFINES из `.graphql` / `.gql`

**Не видит:** schema, собранная только в runtime; stitched schemas; Apollo arrow/anonymous; `@Get`/`@Post` (это nestjs-routes).

Живёт в `ctxspan-extract-graphql` (`GraphqlExtractor`), после nestjs-routes. Нужен seed fn (typescript-core) и discover `.graphql`/`.gql`.

---

## Фреймворки — frontend

### react-components (v0.3, P0)

**Узлы:** `component:file#Name`, `hook:file#useXxx` (custom)

**Рёбра:**
- DEFINES (`file:*` → component / hook)
- RENDERS (parent JSX → child component)
- USES_HOOK (component → custom hook)

**Источники:** tree-sitter TSX/JSX (компоненты); `.ts`/`.js` тоже для хуков.

**Уверенность:**
- явный `<UserCard />` — 0.85
- `{condition && <UserCard />}` / тернарный — 0.70
- USES_HOOK custom `useXxx()` — 0.85
- `component={UserCard}` (PascalCase identifier) — 0.85
- `React.lazy(() => import('./UserCard'))` / `lazy(...)` из `'react'`, если binding используется как JSX-тег или `component={Card}` — 0.85

**Не видит:** HOC без JSX-тега и без `component={Ident}`; render props без JSX-тега; `component={userCard}` / `component="UserCard"` / html-теги (`div`); `React.lazy(() => import('./missing'))` без компонента в модуле; built-in `useState` / `useEffect` / …; JSX-имя из `import … from 'pkg'` (unique-name на чужой `component:#Name` в монорепо не эмитим).

Живёт в `ctxspan-extract-react` (`ReactComponentsExtractor`), после graphql. Компонент — PascalCase + JSX (class — `extends Component`); хук — `use` + заглавная. Резолв RENDERS: same-file, иначе relative import, иначе unique name; npm-пакет — skip.

---

### http-client (v0.3, P0)

**Узлы:** unique `export const NameDocument = gql`…`` в индексируемых файлах → `gql:Query.field` / Mutation / Subscription (как tagged helper). Иначе только рёбра на seed `route:*` / `gql:*`.

**Рёбра:** CALLS (fn или `component` → route / gql operation)

**Источники:**
- `fetch('/api/users')`, `fetch('/api/users', { method: 'POST' })`
- `axios.get/post/put/delete/patch('/api/users')`
- identifier `{ url, method }` (orval `apiClient({ url, method })`; method default GET)
- static template `` `/api/x` `` (без `${}`)
- 1–5 hop: identifier-вызов unique `getX` / `useGetX`, который уже CALLS `route`/`gql` → CALLS с caller (`component` / `hook` / `fn`), confidence 0.65
- `gql`/`graphql` tagged template и `useQuery`/`useMutation`/`useSubscription`/`useLazyQuery`/`useSuspenseQuery`/`graphql` HOC (inline или same-file const) → `gql:Query.field` по первому полю в `{ … }`
- unique-name `useQuery(UsersDocument)` и те же хуки: `export const UsersDocument = gql`…`` в другом индексируемом файле (codegen `.documents.ts` в репо), как `ApiPath.x` / `KafkaTopics.x`
- unique `export { default as NAME } from './x.graphql'` / `import NAME from './x.graphql'` — операция из файла (первое поле `query`/`mutation`/`subscription`) → `useQuery(NAME)` / `graphql(NAME)`

**Уверенность:** 0.70 если path литерал совпал с существующим `route` или именем операции `gql`; 0.65 для hop `useGetX` → route.

**Не видит:** шаблонные URL с интерполяцией (`fetch(\`${base}${path}\`)`); `gql` с `${fragment}` / без операции; два разных шаблона на одно имя `*Document` (ambiguous); ident без unique export (`useQuery(MissingDocument)`). `generated/` нет в default ignore — если codegen пишет туда, добавьте glob в `ignore`; `**/node_modules/` уже ignored. OpenAPI **без** сгенерированных файлов — spike v0.5 #8, crate нет.

Живёт в `ctxspan-extract-ts` (`HttpClientExtractor`), **после** react-components в пайплайне (нужны seed `route` / `gql` / `component` / `hook`). `fetch(литерал или static template)` — GET, если нет `{ method: 'POST' }`; `axios.get/post/…`; identifier `{ url, method }` (method default GET); path точное совпадение; caller — `component:file#Name`, иначе `hook:`, иначе `fn:`. Precision fullstack-slice (#21): RENDERS **100%** (1 TP, 0 FP на `div`), URL-matching **100%** (1 TP `fetch POST /api/users`, 0 FP на чужие route/gql).

---

## Конфигурация

### env-vars (v0.2, P1)

**Узлы:** EnvVar

**Рёбра:** READS (code → env), DOCUMENTS (`.env.example` → env)

**Источники:**
- `process.env.X` / `process.env['X']` (TS/JS) — литерал **имени**; enclosing `fn`, class method `fn:file#Class.method`, иначе `mod:` / `file:` из seed
- `std::env::var("X")` / `env::var("X")` (Rust) — литерал **имени**
- только basename **`.env.example`** (ключи; правая часть `KEY=value` отбрасывается)

**Не индексирует:** `.env`, `.env.local`, `.env.production`, runtime `std::env::var`, `process.env[var]`. Constructor / class field — не fallback на модуль. В графе нет поля value — только `env:NAME`.

**Уверенность:** 0.9+ для прямого var name в коде.

---

## v0.4 — sequelize и kafkajs ([V0.4.md](V0.4.md))

### sequelize

**Что:** `@Table({ tableName: 'users' })` / `@Table('users')` / `sequelize.define(..., { tableName })` / `Model.init(..., { tableName })` → `table:public.users`. `User.findAll` / `create` и `this.userModel.findAll` (`FooModel` → класс `Foo` или `FooEntity`). `@InjectModel(Class)` на constructor param / class field → `this.prop.findAll` без суффикса `Model`. READS/WRITES с seed fn (`Class.method`).

**Не видит:** имя класса без `tableName` (не pluralize); ident / template с `${}`; колонки ORM; `InjectModel(models.User)` (не identifier).

**Уверенность:** READS 0.80, WRITES 0.85.

### kafkajs

**Что:** `send({ topic: 'user.created' })` → PUBLISHES; `subscribe({ topic })` / `subscribe({ topics: ['a','b'] })` → CONSUMES; Nest `kafkaClient.emit('user.created', …)` → PUBLISHES; `@EventPattern('user.created')` → CONSUMES. Static template без `${}` — да. Unique `enum` / const object `KafkaTopics.x` в индексе — как nestjs `ApiPath.x`.

**Не видит:** bare ident topic; неоднозначный `Type.member`; env prefix / `${}`; `emitter.emit` без `kafka` в имени объекта.

**Уверенность:** 0.80.

## v0.4.1 — хвосты Lola ([V0.4.1.md](V0.4.1.md))

Unique `KafkaTopics.x`; `@InjectModel(Class)` без суффикса `Model`.

## v0.5 — Prisma / Next / … ([V0.5.md](V0.5.md))

### prisma

**Что:** `schema.prisma` `model` → `table:` / `column:` + CONTAINS. `prisma.user.findMany` / `create` (и `this.prisma.user`) → READS/WRITES с seed fn. Unique camelCase делегат из имени модели.

**Не видит:** `$queryRaw` / `$executeRaw` (pg-queries, если SQL-литерал); relation-поля; ident `@@map`; pluralize без `@@map`; generated client в `node_modules`.

**Уверенность:** CONTAINS 0.95, READS 0.80, WRITES 0.85.

### typeorm

**Что:** `@Entity('users')` / `{ name }` / `{ tableName }` → `table:` / `@Column` → `column:` + CONTAINS. `getRepository(User).find()`, `User.find()`, `@InjectRepository(User)` + `this.users.find()` / `save` → READS/WRITES с seed fn. Без имени — имя класса, не pluralize.

**Не видит:** ident `name`; relation-поля без column-декоратора; `query()` raw SQL (pg-queries, если литерал); `createQueryBuilder`.

**Уверенность:** CONTAINS 0.95, READS 0.80, WRITES 0.85.

### nextjs

**Что:** App Router `app/**/route.ts` export `GET`/`POST`/… и `page.tsx` default → `route:METHOD path` + HANDLES. Pages `pages/api/*.ts` default → `GET path`. `[id]` → `:id`; route groups `(shop)` не в URL.

**Не видит:** `layout.tsx` / `_lib` / intercepting `(.)`; Pages API method кроме GET; `middleware.ts`; React RENDERS (уже `react-components`).

**Уверенность:** HANDLES 0.90.

### rabbitmq

**Что:** amqplib `assertExchange` / `assertQueue` / `bindQueue` → `exchange:` / `queue:` / `binding:`; BINDS exchange→queue. `publish` PUBLISHES→exchange; `sendToQueue` PUBLISHES→queue; `consume` CONSUMES→queue. Unique `Type.member`.

**Не видит:** ident / `${}`; Nest `ClientProxy.emit` без amqplib; definitions JSON / docker-compose.

**Уверенность:** PUBLISHES/CONSUMES 0.80; BINDS 0.90.

### clickhouse

**Что:** `.sql` `CREATE TABLE … ENGINE = *MergeTree*` → `ch_table:` / `ch_column:` + CONTAINS; `CREATE MATERIALIZED VIEW` → `ch_mv:` + READS source. `@clickhouse/client` `insert({ table })` WRITES; `this.member.query`/`command`/`exec`({ query }) READS/WRITES; `command` `{ query: CREATE TABLE … MergeTree }` литерал → `ch_table`/`ch_column` как `.sql`. `.rs` с `clickhouse::` / `use clickhouse` / `MergeTree`: `client.query("SELECT … FROM db.t")` READS/WRITES; DDL MergeTree в строке. БД без qualifier — `default`. Unique `Type.member`.

**Не видит:** PostgreSQL `CREATE TABLE` без ENGINE; `pool.query('SELECT')` в файле без clickhouse crate (pg-queries); ident / `${}`. sql-migrations не эмитит MergeTree как `table:`. Go ClickHouse — вне скоупа.

**Уверенность:** CONTAINS 0.95, READS 0.80, WRITES 0.85.

### redux (v0.8)

**Что:** `createSlice({ name: 'counter' })` / литеральные ключи `combineReducers` / `configureStore({ reducer })` → `slice:counter`. `useSelector((state) => state.counter…)` → READS `slice:counter` с enclosing `fn`/`component`.

**Не видит:** ident / computed `state[name]`; `connect()` mapState без `useSelector`.

**Уверенность:** READS 0.80.

### fastify

**Что:** `fastify.get/post/put/delete/patch` литерал path + последний identifier → `route:` + HANDLES. `route({ method, url, handler })`. `register(plugin, { prefix: '/api' })` join. Same-file named plugin.

**Не видит:** ident path; anonymous handler; `fastify.all`; prefix из другого файла / env.

**Уверенность:** HANDLES 0.90.

Код остальных extractors — только по пункту чеклиста.

| Extractor | Зачем v0.5 |
|-----------|----------|
| **tsc / language service** | не нужен после #8–#10; опционально, если unique-name мало на живом репо |
| **fastify-routes** | ✅ v0.5 #7 |
| **prisma-schema** | ✅ v0.5 #2 |
| **typeorm-entities** | ✅ v0.5 #3 |
| **nextjs-routes** | ✅ v0.5 #4 |
| **rabbitmq** | ✅ v0.5 #5 |
| **clickhouse-schema** | ✅ v0.5 #6 |
| **openapi** | ✅ spike v0.5 #8 без crate (ADR-027) |
| **docker-compose** | Инфра, не core |

---

## Приоритет реализации

| Порядок | Extractor | Версия |
|---------|-----------|--------|
| 1 | rust-core | v0.1 |
| 2 | typescript-core | v0.2 |
| 3 | sql-migrations | v0.2 |
| 4 | pg-queries | v0.2 |
| 5 | mongodb-queries | v0.2 |
| 6 | env-vars | v0.2 |
| 7 | axum-routes | v0.2 |
| 8 | express-routes | v0.3 |
| 9 | nestjs-routes | v0.3 |
| 10 | graphql | v0.3 |
| 11 | react-components | v0.3 |
| 12 | http-client | v0.3 |
| 13 | sequelize | v0.4 |
| 14 | kafkajs | v0.4 |
| 15 | prisma | v0.5 |
| 16 | typeorm | v0.5 |
| 17 | nextjs | v0.5 |
| 18 | rabbitmq | v0.5 |
| 19 | clickhouse | v0.5 |
| 20 | fastify | v0.5 |
| 21 | redux | v0.8 |

---

## Открытые вопросы по extractors

| ID | Вопрос | Комментарий |
|----|--------|-------------|
| E-1 | Один extractor на crate или группировка? | Lean: отдельный crate на extractor |
| E-2 | Версионирование rules (`rule_version`) | Да — для CI и regression |
| E-3 | NestJS GraphQL code-first vs schema-first | Оба паттерна в v0.3, приоритет — декораторы |
| E-4 | mongoose vs native driver в mongodb-queries | Оба; общий узел `collection:name`; mongoose v0.6 (не pluralize) |
