# Извлекатели (extractors) — graph-ai

План модулей, которые достают узлы и рёбра из кода и конфигов.  
**Целевой стек v0.2–v0.3:** PostgreSQL, MongoDB, React, Express, NestJS, GraphQL.  
**v0.4+** — Prisma, TypeORM, Next.js, Kafka, Fastify, ClickHouse, …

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

**Ограничения:** `macro_rules!`, `include!`, trait objects, `dyn`, async trait.

---

### typescript-core (v0.2, P0)

**Что:** Module, Function, Class, Interface, Type, Import/Export.

**Источник:** tree-sitter typescript / javascript.

**Рёбра:** IMPORTS, CALLS, EXTENDS, IMPLEMENTS.

**Уверенность:** ниже Rust из‑за dynamic import, `require()`, barrel exports.

**Ограничения v0.2:** только relative IMPORTS; bare package imports и path aliases — без рёбер; method calls в CALLS — пропуск.

**Backlog v0.3+:** tsc / language service — path aliases (`@/components`), bare package IMPORTS (`'pg'`), TS method calls (`obj.foo()`); EXTENDS/IMPLEMENTS.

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
- Rust: `query("…")` / `.query("…")` со строковым литералом SQL (не `sqlx::query!` — v0.4+)
- SQL-строковые литералы в `.ts` / `.js` / `.rs`

**Уверенность:** 0.7–0.9 (парсинг SQL строк — эвристика)

**Не видит:** SQL через ORM (Prisma, TypeORM — v0.4+), query builder без литерала.

---

## Данные — MongoDB

### mongodb-queries (v0.2, P0)

**Узлы:** MongoCollection, MongoField (опционально)

**Рёбра:** READS, WRITES

**Источники:**
- native driver: `db.collection('users')`, `collection.insertOne`, `findOne`
- mongoose: `mongoose.model('User')`, `User.find()`, schema `collection` name
- строковые литералы имён коллекций

**Уверенность:** 0.75–0.9 для литерала `'users'`; 0.6 для переменной

**Не видит:** collection name только из env/runtime; aggregation pipelines без явного имени.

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
- `express.Router()` chains

**Уверенность:** 0.85+ для строкового литерала path + именованной функции

**Не видит:** `app.use(dynamicRouter)`, path из переменной.

---

### nestjs-routes (v0.3, P0)

**Узлы:** HttpRoute `{ method, path }` (path = prefix controller + method path)

**Рёбра:** HANDLES (route → controller method)

**Источники:**
- `@Controller('users')` + `@Get()`, `@Post(':id')`
- глобальный prefix из `main.ts` (`setGlobalPrefix`) — best effort

**Уверенность:** 0.9+ для статических декораторов

**Не видит:** динамическая регистрация модулей без AST-паттерна.

---

## GraphQL

### graphql (v0.3, P0)

**Узлы:** GraphQLOperation (`gql:Query.users`, `gql:Mutation.createUser`), GraphQLType (`gql:Type.User`)

**Рёбра:**
- RESOLVES (operation → resolver fn)
- DEFINES (schema file → type/operation)
- READS / WRITES (resolver fn → PG column / Mongo collection — через pg-queries / mongodb-queries)

**Источники:**
- `.graphql` / `.gql` schema files
- NestJS: `@Query()`, `@Mutation()`, `@Resolver()`
- Apollo Server: `resolvers: { Query: { users: ... } }`
- code-first schema builders (best effort)

**Уверенность:** 0.9+ для декораторов NestJS; 0.85+ для `.graphql` + named resolver fn

**Не видит:** schema, собранная только в runtime; stitched schemas.

---

## Фреймворки — frontend

### react-components (v0.3, P0)

**Узлы:** ReactComponent, Hook usage

**Рёбра:**
- DEFINES (export function/class component)
- IMPORTS
- RENDERS (parent JSX → child component)
- USES_HOOK (`useEffect`, custom hooks)

**Источники:** tree-sitter TSX/JSX.

**Уверенность:**
- явный `<UserCard />` — 0.85+
- `{condition && <UserCard />}` — 0.7
- `component={UserCard}` — 0.5

**Не видит:** HOC, render props без явного JSX-тега.

---

## Конфигурация

### env-vars (v0.2, P1)

**Узлы:** EnvVar

**Рёбра:** READS (code → env), DOCUMENTS (`.env.example` → env)

**Источники:**
- `process.env.X` / `process.env['X']` (TS/JS) — литерал **имени**
- `std::env::var("X")` / `env::var("X")` (Rust) — литерал **имени**
- только basename **`.env.example`** (ключи; правая часть `KEY=value` отбрасывается)

**Не индексирует:** `.env`, `.env.local`, `.env.production`, runtime `std::env::var`. В графе нет поля value — только `env:NAME`.

**Уверенность:** 0.9+ для прямого var name в коде.

---

## v0.4+ — отложенные extractors

| Extractor | Зачем v0.4+ |
|-----------|----------|
| **fastify-routes** | Альтернатива Express |
| **prisma-schema** | ORM не в scope |
| **typeorm-entities** | ORM не в scope |
| **nextjs-routes** | Meta-framework; достаточно React |
| **kafka** | Очереди не в целевом стеке |
| **rabbitmq** | Очереди не в целевом стеке |
| **clickhouse-schema** | Другая БД |
| **openapi** | REST покрывается express/nestjs; GraphQL — отдельно |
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
| 12+ | см. таблицу v0.4+ | v0.4+ |

---

## Открытые вопросы по extractors

| ID | Вопрос | Комментарий |
|----|--------|-------------|
| E-1 | Один extractor на crate или группировка? | Lean: отдельный crate на extractor |
| E-2 | Версионирование rules (`rule_version`) | Да — для CI и regression |
| E-3 | NestJS GraphQL code-first vs schema-first | Оба паттерна в v0.3, приоритет — декораторы |
| E-4 | mongoose vs native driver в mongodb-queries | Оба; общий узел `collection:name` |
