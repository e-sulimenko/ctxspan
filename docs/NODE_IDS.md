# Идентификаторы узлов — graph-ai

Правила именования узлов в графе. Формат: **`тип:квалификатор`**, разделитель **`:`**.

Идентификатор:
- **уникален** в пределах одного индексированного репозитория;
- **стабилен** между перезапусками индексации (если код не менялся);
- **читаем** человеком и годится для MCP-ответов.

---

## Общий формат

```
<kind>:<qualifier>
```

| Часть | Значение |
|-------|----------|
| `kind` | Тип узла, lowercase, без пробелов (`fn`, `struct`, `column`, `topic`) |
| `qualifier` | Путь или имя в пространстве этого типа |

**Примеры:**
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

## Код (Rust)

### Модули и файлы

| kind | Формат | Пример |
|------|--------|--------|
| `file` | путь от корня репо | `file:server/src/main.rs` |
| `mod` | crate path | `mod:my_crate::routes::users` |
| `crate` | имя crate | `crate:server` |

### Символы Rust

| kind | Формат | Пример |
|------|--------|--------|
| `fn` | `crate::path::name` или `crate::path::Type.method` | `fn:server::create_user`, `fn:server::User.save` |
| `struct` | `crate::path::Name` | `struct:server::models::User` |
| `enum` | `crate::path::Name` | `enum:server::models::OrderStatus` |
| `trait` | `crate::path::Name` | `trait:server::storage::UserRepo` |
| `impl` | `crate::path::Type` | `impl:server::models::User` |
| `const` | `crate::path::NAME` | `const:server::config::MAX_RETRIES` |
| `macro` | `crate::path::name!` | `macro:server::utils::hash_password!` |

**Правила:**
- Разделитель сегментов пути — `::` (как в Rust).
- Для символов внутри `impl` метод хранится как `fn:...` (не отдельный kind `method`). Qualifier — `Type.method` (точка, как TS `Class.method`): `impl User { fn save }` → `fn:server::User.save`, `name`: `User.save`. Свободная `fn save` → `fn:server::save`. Trait в id нет (`impl Drop for G { fn drop }` = `fn:…::G.drop`).
- Если crate один — префикс crate всё равно указываем для стабильности в monorepo.

### TypeScript / JavaScript (v0.2+)

| kind | Формат | Пример |
|------|--------|--------|
| `fn` | `file#exportName` | `fn:web/src/api/users.ts#createUser` |
| `class` | `file#ClassName` | `class:web/src/models/User.ts#User` |
| `mod` | путь файла без расширения | `mod:web/src/components/UserCard` |
| `pkg` | имя npm-пакета | `pkg:pg`, `pkg:@nestjs/common` |

Для default export: `fn:web/src/App.tsx#default`.

Path aliases (`@/util`) резолвятся **при индексации** в реальный файл; в id остаётся путь файла, не specifier (`fn:src/util.ts#helper`, не `fn:@/util#helper`).

Bare package (`import … from 'pg'`, `'lodash/fp'`, `'@nestjs/common'`): узел `pkg:<name>` (без version, без `node_modules`). Subpath → имя пакета (`lodash/fp` → `pkg:lodash`). Specifier `@/` без mapping — не пакет.

**Heritage (v0.3.1):** `class Admin extends User` → `class:file#Admin -[EXTENDS]-> class:file#User`, если цель — unique `class:` в seed (сначала тот же файл, иначе ровно один `#User`). `implements User` при unique class → `IMPLEMENTS`. Kind `interface` нет: `implements IFoo` без class `IFoo` — нет ребра. `extends React.Component` / `foo.Bar` — пропуск. Направление: потомок → предок.

---

## React (v0.3)

| kind | Формат | Пример |
|------|--------|--------|
| `component` | `file#ComponentName` | `component:web/src/RegisterForm.tsx#RegisterForm` |
| `hook` | `file#hookName` | `hook:web/src/hooks/useAuth.ts#useAuth` |

JSX без отдельного kind: связь `RENDERS` идёт между `component:*` узлами.

Встроенные `useState` / `useEffect` **не обязаны** быть узлами в v0.3; custom hooks — да.

---

## API

| kind | Формат | Пример |
|------|--------|--------|
| `route` | `METHOD path` | `route:POST /api/users` |
| `gql` | `OperationType.name` | `gql:Query.users`, `gql:Mutation.createUser`, `gql:Subscription.userAdded` |
| `gql_type` | `TypeName` | `gql_type:User` |

REST: метод — uppercase. GraphQL (v0.3): `Query`, `Mutation`, `Subscription` + имя поля. OpenAPI-only — spike v0.5 #8 без crate (ADR-027).  
Kind типа схемы — **`gql_type`**, не `gql:Type.User`.  
Один `route:METHOD path` может иметь несколько HANDLES (Next + Fastify + Express на одном URL); `path` узла — файл первого extractor (ADR-030).

### Next.js (v0.5)

Нового kind нет: тот же `route:METHOD path`, что Express/Nest.

| Источник | Id |
|----------|-----|
| `app/api/users/route.ts` `export async function GET` | `route:GET /api/users` HANDLES `fn:…#GET` |
| `app/api/users/[id]/route.ts` | `route:GET /api/users/:id` (`[...slug]` → `:slug*`) |
| `app/(shop)/users/page.tsx` default export | `route:GET /users` (группы `(name)` и `@slot` не в path) |
| `pages/api/health.ts` default export | `route:GET /api/health` |

`src/app/…` — тот же URL. `layout.tsx` / `_lib` / intercepting `(.)` — не эмитить. Pages UI `pages/index.tsx` → `GET /`. Pages API без явного method export — только GET. React extractor не дублируем (нет новых `component:`).

Уверенность: HANDLES 0.90. Extractor `nextjs`.

### Fastify (v0.5)

Нового kind нет: тот же `route:METHOD path` + HANDLES, что Express/Nest (ADR-026).

`fastify.get/post/…('/path', handler)` — литерал path, последний identifier. `fastify.route({ method, url, handler })`. `register(plugin, { prefix: '/api' })` — prefix на routes внутри plugin (inline function или same-file ident). Ident path / anonymous handler — skip.

Уверенность: HANDLES 0.90. Extractor `fastify`.

---

## База данных

| kind | Формат | Пример |
|------|--------|--------|
| `table` | `schema.table` | `table:public.users` |
| `column` | `schema.table.column` | `column:public.users.user_id` |
| `migration` | имя файла | `migration:server/migrations/001_users.sql` |

Схема по умолчанию `public`, если не указана в SQL.

### Sequelize (v0.4)

Нового kind нет: модель → тот же `table:schema.table`, что и sql-migrations.

| Источник | Id |
|----------|-----|
| `@Table({ tableName: 'users' })` / `@Table('users')` | `table:public.users` |
| `sequelize.define('User', …, { tableName: 'users' })` | `table:public.users` |
| `Model.init(…, { tableName: 'users' })` | `table:public.users` |

Если литерал уже содержит `.` (`analytics.events`) — qualifier как есть, без префикса `public.`. Ident / template с `${}` — не эмитить. Имя класса без `tableName` **не** угадываем (не pluralize).

READS/WRITES: seed `fn` (в т.ч. `Class.method`) → `table:…`. Не колонки: ORM не даёт литерал column.

### Prisma (v0.5)

Нового kind нет: `model User` → `table:` / `column:` как sql-migrations.

| Источник | Id |
|----------|-----|
| `model User { @@map("users") }` | `table:public.users` |
| `model User { email String }` | `column:public.users.email` (или `@map("…")`) |
| `@@schema("analytics")` + `@@map("events")` | `table:analytics.events` |

Без `@@map` таблица = **имя модели** (`User`, не pluralize). Relation-поля (`@relation`, `Post[]`) не колонки. Client: unique camelCase делегат `prisma.user.findMany` / `this.prisma.user.create` → READS/WRITES на `table:`. Ident `@@map(dynamic)` — как имя модели.

Уверенность: schema CONTAINS 0.95; READS 0.80; WRITES 0.85. Extractor `prisma`.

### TypeORM (v0.5)

Нового kind нет: `@Entity` → тот же `table:` / `column:`, что sql-migrations и Prisma.

| Источник | Id |
|----------|-----|
| `@Entity('users')` / `@Entity({ name: 'users' })` / `{ tableName: 'users' }` | `table:public.users` |
| `@Entity({ name: 'events', schema: 'analytics' })` | `table:analytics.events` |
| `@Entity()` без имени | `table:public.User` (имя класса, не pluralize) |
| `@Column()` / `@PrimaryColumn` / `@PrimaryGeneratedColumn` / `@JoinColumn` | `column:schema.table.col`; `{ name: 'email_address' }` — mapped name |

Relation-поля (`@OneToMany` / `@ManyToOne` без column-декоратора) не колонки. Ident `name: dynamicName` — не эмитить. Access: `User.find()`, `getRepository(User).find()`, `@InjectRepository(User)` + `this.users.find()` / `save` → READS/WRITES на `table:`.

Уверенность: schema CONTAINS 0.95; READS 0.80; WRITES 0.85. Extractor `typeorm`.

### MongoDB (v0.2 / mongoose v0.6)

| kind | Формат | Пример |
|------|--------|--------|
| `collection` | имя коллекции | `collection:users` |
| `mongo_field` | `collection.field` | `mongo_field:users.email` |

Нового kind нет. Имя — литерал, **не** pluralize.

| Источник | Id |
|----------|-----|
| `db.collection('users')` | `collection:users` |
| `new Schema(..., { collection: 'orders' })` | `collection:orders` |
| `mongoose.model('User', schema)` / `model('User', schema)` с `{ collection: 'users' }` | `collection:users` |
| `mongoose.model('User', schema)` без option `collection` | `collection:User` (имя модели как есть) |

Ident / `${}` / `collection(name)` / env — не эмитить. `mongo_field` extractor не создаёт (опциональный kind в таблице — запас).

READS/WRITES: seed `fn` → `collection:`. Native `.collection('lit')` и mongoose `User.find()` при unique binding в файле.

### ClickHouse (v0.5)

Отдельные kind — **не** `table:public.` PostgreSQL (ADR-025).

| kind | Формат | Пример |
|------|--------|--------|
| `ch_table` | `db.table` | `ch_table:analytics.events` |
| `ch_column` | `db.table.col` | `ch_column:analytics.events.user_id` |
| `ch_mv` | `db.view_name` | `ch_mv:analytics.events_daily_mv` |

Без qualifier БД → `default` (не `public`). Schema: `CREATE TABLE … ENGINE = *MergeTree*` + колонки + CONTAINS 0.95 (`.sql` **или** `this.member.command`/`query`/`exec` `{ query: литерал }` **или** строка в `.rs` при `clickhouse::` / `use clickhouse` / `MergeTree` в файле); `CREATE MATERIALIZED VIEW` → `ch_mv` + READS source table. Client: `insert({ table: '…' })` WRITES; `this.member.query`/`command`/`exec`({ query: SQL }) READS/WRITES; Rust `client.query("SELECT … FROM db.t")` на файле clickhouse-rs. Unique `Type.member`. Ident / `${}` / PG `pool.query('SELECT')` без `clickhouse::` — skip.

Уверенность: READS 0.80; WRITES 0.85. Extractor `clickhouse`.

---

## Очереди сообщений

### Kafka (v0.4)

| kind | Формат | Пример |
|------|--------|--------|
| `topic` | имя топика как в литерале | `topic:user.created` |

Только **строковый литерал** (и static template без `${}`) **или unique** `enum` / const object `Type.member` в индексе (как nestjs `ApiPath.x`) в:
- kafkajs `send({ topic: '…' })` / `subscribe({ topic: '…' })` / `subscribe({ topics: ['a', 'b'] })`
- Nest `kafkaClient.emit('user.created', payload)` (в имени объекта есть `kafka`; иначе `emitter.emit` — пропуск)
- `@EventPattern('user.created')` на методе класса → CONSUMES

Bare ident / интерполяция / env prefix / неоднозначный `Type.member` — пропуск, не фейковый `topic:`.

Рёбра:

| kind | Направление | Когда |
|------|-------------|--------|
| `PUBLISHES` | fn → topic | `producer.send({ topic: 'user.created' })` |
| `CONSUMES` | fn → topic | `consumer.subscribe({ topic: 'user.created' })` |

Уверенность ~0.80. Kind `topic` уже был в спецификации; extractor — v0.4.

### RabbitMQ

Отдельные kind — **не** сводим к одному «queue»:

| kind | Формат | Пример |
|------|--------|--------|
| `exchange` | имя exchange | `exchange:events` |
| `queue` | имя queue | `queue:email.send` |
| `binding` | `exchange→queue@routing_key` | `binding:events→email.send@email.send` |

Формат binding: `binding:<exchange>→<queue>@<routing_key>`  
Если routing key пустой: `binding:events→email.send@`.

amqplib (литерал или unique `Type.member`): `assertExchange` / `assertQueue` / `bindQueue` → узлы; `publish` → PUBLISHES fn→exchange; `sendToQueue` → PUBLISHES fn→queue; `consume` → CONSUMES fn→queue. `bindQueue` → BINDS exchange→queue (0.90). Ident / `${}` — skip.

### Redux (v0.8)

| kind | Формат | Пример |
|------|--------|--------|
| `slice` | имя из `createSlice({ name })` / ключ `combineReducers` / `state.x` в `useSelector` | `slice:counter` |

Рёбра: `fn`/`component` -[READS]-> `slice:` из `useSelector((state) => state.counter…)`. `createSlice({ name: 'counter' })` и литеральные ключи `combineReducers` / `configureStore({ reducer })` тоже эмитят `slice:`. Ident / computed / `${}` — skip. Extractor `redux`. Не путать с `hook:`.

Уверенность PUBLISHES/CONSUMES 0.80. Extractor `rabbitmq`.

---

## Конфигурация

| kind | Формат | Пример |
|------|--------|--------|
| `env` | имя переменной | `env:JWT_SECRET` |
| `config` | ключ в конфиге | `config:server.port` |

---

## Инфраструктура (позже)

| kind | Формат | Пример |
|------|--------|--------|
| `service` | имя из docker-compose | `service:postgres` |
| `k8s` | `kind/name` | `k8s:Deployment/api-server` |

---

## Рёбра

Рёбра **не** имеют глобального строкового id в v0.1. Внутри SQLite:

```
(src_id, dst_id, edge_kind) → PRIMARY KEY
```

Для логов и CI diff рёбра можно сериализовать как:

```
fn:server::create_user -[CALLS]-> fn:server::save_user
column:public.users.user_id <-[WRITES]- fn:server::save_user
```

### Рёбра v0.3 (новые kind)

| kind | Направление | Пример |
|------|-------------|--------|
| `HANDLES` | route → fn | Express/NestJS, как Axum |
| `RESOLVES` | gql operation → fn | `gql:Query.users --RESOLVES--> fn:…#UsersResolver.users` |
| `RENDERS` | component → component | `<UserCard />` в JSX родителя |
| `USES_HOOK` | component → hook | `useAuth()` в компоненте |
| `CALLS` | fn/component/hook → route или gql | `fetch` / orval / `gql` tagged / hop от `useGetX` |

`HANDLES` и `CALLS` уже есть в v0.1–v0.2; в v0.3 те же строки, новые концы рёбер.

### Рёбра v0.4 (Kafka)

| kind | Направление | Пример |
|------|-------------|--------|
| `PUBLISHES` | fn → topic | `fn:…#publishUser -[PUBLISHES]-> topic:user.created` |
| `CONSUMES` | fn → topic | `fn:…#Worker.run -[CONSUMES]-> topic:user.created` |

`blast_radius` от `topic:` идёт incoming по этим рёбрам (и CALLS/HANDLES дальше). Sequelize использует существующие READS/WRITES на `table:`.

### Рёбра v0.5 (RabbitMQ)

| kind | Направление | Пример |
|------|-------------|--------|
| `BINDS` | exchange → queue | `exchange:events -[BINDS]-> queue:email.send` |
| `PUBLISHES` | fn → exchange или queue | `publish` / `sendToQueue` |
| `CONSUMES` | fn → queue | `consume('email.send', …)` |

`blast_radius` от `queue:` / `exchange:` включает BINDS.

### Рёбра v0.3.1 (TS class)

| kind | Направление | Пример |
|------|-------------|--------|
| `EXTENDS` | class → class | `class:src/Admin.ts#Admin -[EXTENDS]-> class:src/User.ts#User` |
| `IMPLEMENTS` | class → class | только если цель — unique `class:` в seed; `interface` не узел |

---

## Поиск и MCP

**`find("create_user")`** — ищет по:
- точному `name` / полному `id`;
- суффиксу сегмента: `%#Name` / `%.name` / `%::name` (id и name; v0.3.1 #2);
- kind + name (опционально).

**Не substring.** `find SignIn` не матчит `SignInUp` — by design (OQ-25, v0.3.2 #8): precision; `LIKE %name%` взорвал бы выдачу на коротких именах.

**`blast_radius("column:public.users.user_id")`** — принимает полный id или unambiguous short name.

Если несколько совпадений — ответ с `partial: true` и списком кандидатов, не угадываем.

---

## Monorepo (v0.3+)

При нескольких crate в одном репо префикс crate обязателен:

```
fn:server::create_user     # crate server
fn:worker::process_event   # crate worker
component:web/src/App.tsx#App
```

---

## Зарезервированные символы

| Символ | Где | Значение |
|--------|-----|----------|
| `:` | между kind и qualifier | разделитель типа |
| `::` | в Rust path | сегмент crate/module |
| `#` | TS/React | export / component в файле |
| `.` | SQL, env | schema.table.column |
| `→` | binding | exchange → queue |
| `@` | binding | routing key |

**В kind и qualifier не используем пробелы**, кроме `route:POST /api/users` (path содержит `/`, не пробелы в method).

---

## Примеры полной цепочки (blast radius)

```
column:public.users.user_id
  ← WRITES ← fn:server::routes::users::create_user
  ← HANDLES ← route:POST /api/users
  ← PUBLISHES ← topic:user.created          # demo Kafka
  ← PUBLISHES ← exchange:events             # demo RabbitMQ (отдельный сценарий)
  ← CONSUMES  ← fn:worker::handle_user_event
```

---

## Открыто

- Версионирование id при rename symbol — новый id, старый не храним (переиндексация).

См. [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md) — формат эталона для CI.
