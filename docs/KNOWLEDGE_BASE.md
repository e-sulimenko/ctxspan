# База знаний — graph-ai

> Граф знаний для AI-агентов: не только «кто кого вызывает», но и «что может сломаться, если изменить X».

## Что это

**graph-ai** — CLI на Rust + MCP-сервер. Сканирует репозиторий и строит **граф знаний**: код, API, базы данных, конфиг, инфраструктура.

Агент (Cursor, Claude и т.д.) получает короткий структурированный ответ вместо цепочки «grep → открыть 20 файлов → угадать».

**GraphLens** — референс и вдохновение (идея MCP + граф), **не** цель «сделать клон».  
**Позиционирование:** не замена Cursor, а **слой системных связей поверх кода** (API ↔ БД ↔ очереди ↔ env).  
Целевой охват: Rust + JS/TS + React.

## Проблема

| Подход | Плюсы | Минусы |
|--------|-------|--------|
| grep / ripgrep | Быстро, просто | Нет смысла, много шума, много токенов |
| Vector RAG (embeddings) | Поиск по смыслу | Плохо видит цепочки зависимостей |
| Граф кода (GraphLens и др.) | callers, references | Только код; не видит БД, очереди, env |
| Ручная документация (C4, Backstage) | Богатая семантика | Быстро устаревает |

**Пробел:** мало open source инструментов, которые автоматически связывают  
`POST /users` → `create_user()` → таблица `users` → топик `user.created` → consumer.

## Целевой охват языков и фреймворков

| Приоритет | Что | Когда |
|-----------|-----|-------|
| P0 | **Rust** — модули, функции, traits, impl, вызовы (ядро инструмента) | v0.1 |
| P1 | **JavaScript / TypeScript** — импорты, функции, классы | v0.2 |
| P1 | **PostgreSQL** — migrations, таблицы/колонки, SQL в коде (`pg`, sqlx) | v0.2 |
| P1 | **MongoDB** — коллекции, запросы в коде (driver, mongoose) | v0.2 |
| P1 | **Express** — HTTP-роуты → handlers | v0.3 |
| P1 | **NestJS** — `@Controller` / декораторы → handlers | v0.3 |
| P1 | **GraphQL** — schema, resolvers, `@Query` / `@Mutation` | v0.3 |
| P1 | **React** — компоненты, imports, hooks, дерево UI | v0.3 |
| P2 | `.env`, blast_radius, route_to_data | v0.2–v0.3 |
| **v0.4** | Sequelize, kafkajs, MCP multi-root | ✅ ([V0.4.md](V0.4.md)) |
| **v0.5** | Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify | ✅ закрыта; OpenAPI/embeddings без crate |
| **v0.6** | P0 serve reload / coverage; P1 CH/Mongo/Apollo | ✅ ([V0.6.md](V0.6.md)) |
| **v0.7** | Контракт продакшена | ([V0.7.md](V0.7.md)) |

Старт с Rust (v0.1), целевой продуктовый стек — Node/TS full-stack (v0.2–v0.3). Остальное — плагинами или v0.4+.

## Слои архитектуры

Каждый слой **добавляет** данные поверх предыдущего:

```
L0  Синтаксис       tree-sitter: символы, импорты, позиции в файле
L1  Семантика       разрешение ссылок, вызовы (best effort)
L2  Фреймворки      Express, NestJS, GraphQL, React
L3  Платформа       PostgreSQL, MongoDB migrations, .env
L4  Runtime         (будущее) traces, metrics — не для MVP
```

## Типы узлов (целевой набор)

**Код:** File, Module, Function, Method, Class, Interface, Trait, Type, Const, Macro

**Фронтенд:** ReactComponent, Hook, Route (client-side)

**API:** HttpRoute, GrpcService, GraphQLOperation, OpenAPISpec

**Данные:** SqlTable, SqlColumn, Migration, MongoCollection, MongoField

**Сообщения (v0.4):** KafkaTopic (`topic:`). RabbitMQ — v0.4+.

**Конфиг:** EnvVar, FeatureFlag, ConfigKey

**Инфра:** DockerService, K8sDeployment, TerraformResource

## Типы рёбер (целевой набор)

**Код:** IMPORTS, CALLS, REFERENCES, IMPLEMENTS, EXTENDS, DEFINES, …

**Между доменами:** HANDLES (route → handler), READS, WRITES, PUBLISHES, CONSUMES, RENDERS (component → child), USES_HOOK

## Уверенность и источник

Каждое ребро:

```json
{
  "confidence": 0.85,
  "provenance": {
    "extractor": "axum-routes",
    "file": "src/routes/users.rs",
    "line": 42,
    "rule_version": "1"
  }
}
```

- `confidence` — насколько мы уверены (0.0–1.0).
- `provenance` — **откуда** связь взялась (важно для отладки и для агента).

## Принципы

1. **Один бинарник** — `cargo install`, без Python и Neo4j.
2. **80–90% точности хватит** — идеальный компилятор не цель MVP.
3. **SQLite + petgraph** — SQLite хранит, petgraph ускоряет запросы (см. ADR-004).
4. **Плагины** — язык или фреймворк = отдельный crate.
5. **MCP-first** — главный интерфейс для агентов; CLI — для отладки.
6. **Инкрементальность** — hash файла + dependents по CALLS/IMPORTS; не менялся hash и нет входящих hop → не перепарсиваем. Не по сигнатуре/типу (ADR-017).
7. **Ограниченные ответы** — по умолчанию не больше 50 узлов.

## Хранение

Черновик ниже со `span_start` не совпадает с кодом. Схема SQLite — version 3 в `crates/ctxspan-core/src/store.rs`: у узла `line` (1-based), у ребра `source_path` и `source_line`. `rule_version` нет.

```sql
CREATE TABLE nodes (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  name TEXT,
  path TEXT,
  line INTEGER
);

CREATE TABLE edges (
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  kind TEXT NOT NULL,
  confidence REAL NOT NULL,
  source_extractor TEXT,
  source_path TEXT,
  source_line INTEGER,
  PRIMARY KEY (src, dst, kind)
);
```

При `ctxspan serve` граф загружается в petgraph в памяти.

## MCP tools

### v0.1 — граф кода

| Tool | Что делает |
|------|------------|
| `find` | Найти символ по имени / типу / пути |
| `callers` | Кто вызывает функцию |
| `callees` | Кого вызывает функция |
| `references` | Все ссылки на символ |
| `neighbors` | Соседи на N шагов |
| `stats` | Сколько узлов и рёбер |

### v0.2 — системный граф

| Tool | Что делает |
|------|------------|
| `blast_radius` | Что может пострадать от изменения узла |
| `route_to_data` | HTTP route → handler → БД |
| `env_usage` | Какой код читает env-переменную |
| `get_context` | Высокоуровневый: запрос → подграф → список файлов |

## Конкуренты

Кратко — в таблице ниже; подробно — [LANDSCAPE.md](LANDSCAPE.md).

| Инструмент | Фокус | graph-ai |
|------------|-------|----------|
| [GraphLens](https://github.com/Neko1313/graphlens) | Граф кода, MCP | Референс; у нас ещё system graph |
| CodeGraphContext | Граф кода, incremental | Похож на L0–L1 |
| Sourcegraph | Enterprise, SCIP | Зрелый, но не OSS system graph |
| Nx / Turborepo | Зависимости пакетов в monorepo | Уже scope |

## Roadmap MVP

### v0.1 — Rust, граф кода

- `graph-ai index`, `query`, `stats`, `serve`
- Rust: tree-sitter + простое разрешение mod/use
- SQLite + MCP (find, callers, callees, references, neighbors)
- Demo repo + CI на golden graph

### v0.2 — TS/JS + PostgreSQL + MongoDB

- Адаптер TypeScript/JavaScript (`typescript-core`)
- Extractors: **sql-migrations**, **pg-queries** (Node `pg` / SQL-строки), **mongodb-queries** (driver, mongoose), **env-vars**
- Tool `blast_radius` на сценарии «удалили колонку / поле коллекции»
- Инкрементальная индексация

### v0.3 — React + Express + NestJS + GraphQL

- **react-components**, **express-routes**, **nestjs-routes**, **graphql** (schema + resolvers)
- **http-client** (fetch/axios → CALLS route/gql)
- Full-stack fixture + golden graph на целевом стеке
- Подробно: [V0.3.md](V0.3.md)

### v0.4 — закрыта

- **sequelize**, **kafkajs** (литералы)
- MCP multi-root / несколько graph.db
- `route_to_data` incoming CALLS
- Подробно: [V0.4.md](V0.4.md)

### v0.5–v0.8 — закрыты

Prisma, TypeORM, Next.js, Fastify, RabbitMQ, ClickHouse, Redux, Apollo. v0.7 — контракт продакшена. v0.8 — live крупные стеки. Embeddings в v0.5 закрыты без кода.

### Отложено отдельным решением

- Новый язык (Go, Python, Java), Terraform, Kubernetes, gRPC
- OpenAPI-клиент, связанный с сервером
- docker-compose как слой графа

## Стек

| Компонент | Выбор |
|-----------|-------|
| Язык | Rust |
| CLI | clap |
| Парсинг | tree-sitter |
| Разрешение ссылок | tree-sitter v0.1 → rust-analyzer при необходимости |
| Хранение | rusqlite + petgraph |
| MCP | rmcp (официальный Rust SDK), stdio | [V0.1.md](V0.1.md) |
| Файловый watch | `ctxspan watch`, crate `notify`. В зависимостях нет `rayon` |

## Метрики успеха

- Индексация 100k строк Rust < 30 сек (холодный старт)
- Запрос MCP p95 < 100 ms
- Precision callers ≥ 80% на тестовом наборе
- Demo blast_radius: ≥ 70% верных узлов на vertical slice

## Риски

| Риск | Что делаем |
|------|------------|
| Extractors ломаются от версий фреймворков | Плагины, версионирование rules |
| Агент доверяет неверному графу | confidence, partial, advisory-only |
| Раздувание scope | Жёсткие фазы v0.1 / v0.2 / v0.3 |
| Макросы / dynamic dispatch | Низкий confidence, документируем ограничения |

---

## ADR — принятые архитектурные решения

### ADR-001: Поэтапный scope (OQ-1)

**Решение:** v0.1 только граф Rust-кода; system graph — v0.2; React — v0.3.  
**Причина:** без надёжного L0–L1 system graph бесполезен.

### ADR-002: Целевая аудитория (OQ-2)

**Решение:** разработчики с Cursor/MCP; автор использует tool на своих проектах (dogfooding).  
**Причина:** быстрая обратная связь, реальные боли.

### ADR-003: Имя — ctxspan (рабочее) (OQ-3, N-9)

**Решение:** рабочее имя **ctxspan**; crate/CLI `ctxspan`, конфиг `.ctxspan/ctxspan.yaml`, данные `.ctxspan/graph.db`.  
Repo `graph-ai` — до финализации. **Перед релизом** — пересмотр нейминга по [NAMING.md](NAMING.md).  
**Tagline:** короткий контекст для агента — граф связей кода и системы через MCP.

### ADR-004: SQLite + petgraph (OQ-4)

**Решение:** SQLite — persistence; petgraph — in-memory для traversals при serve.

**Масштабирование:** full load остаётся базой. [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф--v031-19) закрыт / отложен (v0.3.1 #19): пороги A/B/C не выполнены (graph-ai **2419** edges, serve cold **14 ms**; GeekyAnts **587** edges). Snapshot / lazy не писали. Reopen, когда dogfood пересечёт пороги.

### ADR-005: Resolution (OQ-5)

**Решение:** v0.1 = tree-sitter + mod/use; rust-analyzer — если точность < 80%. v0.3.1: tsc не делаем (#17); semantic invalidation без compiler не делаем (#18, ADR-017).

### ADR-006: IR schema (OQ-6)

**Решение:** enum для kind + JSON metadata для фреймворков.

### ADR-007: Один repo — один graph (OQ-7)

**Решение:** v0.1–v0.3.2 = один repo / один graph. **v0.4 #3** пересматривает: несколько graph.db в одном serve или выбор по workspace root (не склейка Lola+Twenty в один граф без дизайна id). Подробно: [V0.4.md](V0.4.md).

### ADR-008: Vertical slice (OQ-8)

**Решение:** v0.2 = Axum + SQLx + PostgreSQL + env; v0.3 = React.

### ADR-009: Code ↔ DB (OQ-9)

**Решение:** SQL migrations (high confidence) + sqlx heuristics (medium).

### ADR-010: MCP format (OQ-12, OQ-13)

**Решение:** low-level tools v0.1; JSON без snippets; limit 50.

### ADR-011: Trust model (OQ-15, OQ-17)

**Решение:** confidence + partial + provenance; только advisory, без «safe to delete».

### ADR-012: License (OQ-20)

**Решение:** MIT OR Apache-2.0.

### ADR-013: Эталонный граф (N-4)

**Решение:** JSON-файлы по сценариям в git; SQLite — рабочее хранилище; `check` сравнивает ожидаемые рёбра, не весь граф.  
**Подробно:** [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).

### ADR-014: MCP-библиотека (v0.1)

**Решение:** crate `rmcp` из [modelcontextprotocol/rust-sdk](https://github.com/modelcontextprotocol/rust-sdk); транспорт stdio (`transport-io`).  
**Подробно:** [V0.1.md](V0.1.md).

### ADR-015: Репозиторий для проверки v0.1

**Решение:** CI — `fixtures/rust-mini/` в graph-ai; dogfooding — открытый [tokio-rs/mini-redis](https://github.com/tokio-rs/mini-redis).  
**Подробно:** [V0.1.md](V0.1.md).

### ADR-016: Cargo workspace

**Решение:** Cargo workspace в корне; binary `crates/ctxspan`, библиотеки `ctxspan-core`, `ctxspan-config`, `ctxspan-extract-*`, `ctxspan-mcp`. Один extractor = один crate; новые crates добавлять по мере версии roadmap, не все сразу.  
**Подробно:** [RUST_WORKSPACE.md](RUST_WORKSPACE.md).

### ADR-017: Semantic invalidation отложена (v0.3.1 #18)

**Решение:** v0.3.1 **не** делает semantic invalidation. Incremental index — BLAKE3 hash + транзитивный BFS по CALLS/IMPORTS ([#15](V0.3.1.md)). Смена сигнатуры/типа без rename **не** инвалидирует callers, если hash файла и рёбра CALLS/IMPORTS не изменились.

**Причина:** без rust-analyzer / tsc типов и сигнатур в графе нет — signature-based invalidation строить не из чего. Эвристики unique-name (#7–#8) не заменяют compiler.

**Когда вернёмся:** v0.4+, вместе с language service, если hash + edge-hop мало на живом репо.

**Не делаем в v0.3.1:** rust-analyzer, tsc, хранение сигнатур в SQLite только ради invalidation.

**Связано:** [N-11](OPEN_QUESTIONS.md#n-11-semantic-invalidation--v031-18), ADR-005, [DEV.md § Тестирование](DEV.md#тестирование).

### ADR-018: Serve scale — full load, A/B/C отложены (v0.3.1 #19)

**Решение:** v0.3.1 **не** делает incremental `serve` (A), binary snapshot (B), lazy load (C). `ctxspan serve` по-прежнему полная загрузка SQLite → petgraph (ADR-004).

**Причина:** пороги OQ-22 не выполнены. graph-ai: **1343** nodes / **2419** edges, debug serve → MCP `initialize` **14 ms**, `GraphSession::open` **8.3 ms**, RSS **12 MiB**. GeekyAnts (2026-08-17, clone в #19 не было): **587** edges, cold index **0.22 с**. Всё ≪ 500k / 1M / 5M рёбер и ≪ 5 с cold serve / 2 GB RAM.

**Когда вернёмся:** dogfood-репо пересечёт любой порог A/B/C; выбрать **один** вариант, не все сразу.

**Не делаем в v0.3.1:** `.ctxspan/graph.snap`, on-demand hop load, incremental petgraph reload.

**Связано:** [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф--v031-19), ADR-004.

### ADR-019: Sequelize → `table:`; Kafka `topic:` + PUBLISHES/CONSUMES (v0.4 #2)

**Решение:** не вводим kind `model` / `sequelize_model`. `@Table` / `tableName` литерал → `table:public.name` (как sql-migrations). Kafka: уже специфицированный `topic:name`; рёбра `fn -[PUBLISHES|CONSUMES]-> topic`. Не pluralize имя класса. Не эмитить topic/table из bare ident или template с `${}`. Unique `enum` / const object `Type.member` в индексе (v0.4.1) — как nestjs `ApiPath.x`.

**Почему:** один `table:` для SQL и ORM — `blast_radius` / `neighbors` без склейки kind. Склейка графов разных репо — не эта ADR (ADR-020).

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.4.md](V0.4.md), [V0.4.1.md](V0.4.1.md).

### ADR-020: несколько graph.db в одном serve, без склейки id (v0.4 #3)

**Решение:** `ctxspan --config a.yaml --config b.yaml serve` (и find/callers/…). Каждый SQLite — отдельный граф. Tools ищут по всем; при неоднозначности — `partial` + кандидаты с полем `root`. Опциональный параметр MCP `root` сужает граф. **Не** префиксируем id именем репо и не мержим Lola+graph-ai в один `graph.db`.

**Почему:** коллизии `fn:src/app.ts#main`. Cursor на graph-ai должен видеть Lola без смены единственного `--config`.

**Связано:** ADR-007, [V0.4.md](V0.4.md) #3, [CONFIG.md](CONFIG.md).

### ADR-021: Prisma → `table:` / `column:`, без kind `model` (v0.5 #2)

**Решение:** как Sequelize (ADR-019). `model User { @@map("users") }` → `table:public.users`; скалярные поля → `column:`; CONTAINS. Client unique camelCase `prisma.user.findMany` → READS/WRITES на таблицу, не на колонки. Не pluralize. Relation-поля не колонки.

**Почему:** `blast_radius` колонки SQL-миграции и Prisma сходятся на одном `table:` / `column:`.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #2.

### ADR-022: TypeORM → `table:` / `column:`, без kind `model` (v0.5 #3)

**Решение:** как Sequelize (ADR-019) и Prisma (ADR-021). `@Entity({ name: 'users' })` → `table:public.users`; `@Column` / `@PrimaryGeneratedColumn` / `@JoinColumn` → `column:`; CONTAINS. Без имени — имя класса, не pluralize. Access: `getRepository(User).find()`, `User.find()`, `@InjectRepository(User)` + `this.prop.find()`/`save` → READS/WRITES на таблицу, не на колонки. Relation-поля без column-декоратора не колонки. Ident `name` — skip.

**Почему:** один `table:` / `column:` с SQL-миграциями, Sequelize и Prisma; `blast_radius` сходится.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #3.

### ADR-023: Next.js → существующий `route:` + HANDLES (v0.5 #4)

**Решение:** App Router `route.ts` / `page.tsx` и Pages `pages/api` / `pages/*.tsx` → `route:METHOD path` как Express/Nest (ADR не вводит `page` kind). `[id]` → `:id`. HANDLES на seed `fn` (`GET` / default / `Page`). React extractor не трогаем.

**Почему:** `route_to_data` / `find` уже понимают `route:`; UI page — тот же GET, что REST.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #4.

### ADR-024: RabbitMQ → `exchange` / `queue` / `binding` + BINDS (v0.5 #5)

**Решение:** не сводить к `topic:`. amqplib `assertExchange`/`assertQueue`/`bindQueue` → kinds из NODE_IDS; `bindQueue` → BINDS exchange→queue. `publish` PUBLISHES→exchange; `sendToQueue`/`consume` → queue. Unique `Type.member` как Kafka; ident skip.

**Почему:** SCENARIOS §8 «кто слушает email.send» требует binding, не один queue-узел.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #5.

### ADR-025: ClickHouse → `ch_table` / `ch_mv` / `ch_column`, не `table:` PG (v0.5 #6)

**Решение:** не смешивать с `table:public.` / `column:`. DDL `ENGINE = *MergeTree*` → `ch_table:db.name` + `ch_column:db.table.col` + CONTAINS; `CREATE MATERIALIZED VIEW` → `ch_mv:` + READS на source table. Без qualifier БД — `default` (как у ClickHouse), не `public`. Client `@clickhouse/client`: только object-form `insert({ table })` / `query({ query })` / `command` / `exec` — не `pool.query('SELECT')`. sql-migrations пропускает MERGE TREE, чтобы не эмитить `table:analytics.events`. Ident / `${}` skip.

**Почему:** одно имя `events` в PG и CH — разный impact; `blast_radius` колонки PG не должен тянуть аналитическую MV.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #6.

### ADR-026: Fastify → существующий `route:` + HANDLES (v0.5 #7)

**Решение:** не вводим `fastify_route`. `fastify.get/post` и `route({ method, url, handler })` → `route:METHOD path` как Express. `register(..., { prefix })` — join path. Ident / anonymous skip.

**Почему:** `route_to_data` / `find` уже понимают `route:`; отдельный kind ломает URL-matching http-client.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.5.md](V0.5.md) #7.

### ADR-027: OpenAPI-only extractor отложен без crate (v0.5 #8)

**Решение:** spike — YAML/JSON `paths` → `route:` **возможен без tsc**; HANDLES через unique `operationId` → seed `fn` тоже без tsc. **Crate не пишем** в v0.5.

**Почему:** Express/Nest/Next/Fastify уже эмитят `route:`; спека + код дают коллизии id (уже Next+Fastify `GET /api/users` в graph-ai). Нет живого spec-only репо. orval generated path → CALLS уже v0.3.2, когда файлы в индексе.

**Когда вернёмся:** репо с `openapi.yaml` и без HTTP-extractor routes.

**Связано:** [V0.5.md](V0.5.md) #8.

### ADR-028: embeddings / HTTP MCP / rename repo — не v0.5 (v0.5 #9)

**Решение:** пункт закрыт **без кода**. Embeddings, HTTP transport MCP, переименование `graph-ai` → ctxspan — не граф стека (US-6.*). Чеклист v0.5 явно: только по отдельной просьбе.

**Почему:** #2–#8 закрывают стек вне Lola. RAG / serve-over-HTTP / rename — отдельная фаза, иначе scope creep.

**Связано:** [V0.5.md](V0.5.md) #9, [USER_STORIES.md](USER_STORIES.md) US-6.

### ADR-029: petgraph — кэш; SQLite — источник правды (v0.6 #2)

**Решение:** `ctxspan serve` перед запросом сравнивает `MAX(file_hashes.indexed_at)` с значением на последней загрузке petgraph. Если отличается — новый sqlite-коннект + `MemoryGraph::from_store`. `serve_started_at` фиксируется при первом open процесса. Это **не** OQ-22 lazy load / snapshot: полный граф по-прежнему в памяти.

**Почему:** `find`/`stats` уже читали SQLite live, а `blast_radius` / `route_to_data` / `neighbors` ходили по petgraph со старта `serve`. После `index` агент видел пустой обход, пока не Restart. SQLite остаётся источником правды; petgraph — кэш обхода.

**Связано:** [V0.6.md](V0.6.md) #2, [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф--v031-19), ADR-004, ADR-018.

### ADR-030: `path` узла — первый extractor; HANDLES остаются multi (v0.6 #5)

**Решение:** `upsert_graph` на конфликте id не затирает уже записанный `path` (`COALESCE(nodes.path, excluded.path)`). Kind/name по-прежнему last-write. Несколько HANDLES на одном `route:METHOD path` — норма (разный PK `src,dst,kind`).

**Почему:** Next.js и Fastify (и Express) эмитят один и тот же `route:` id; last-write `path` оставлял только файл последнего extractor в CLI. Рёбра HANDLES не делят PK с узлом.

**Связано:** [NODE_IDS.md](NODE_IDS.md), [V0.6.md](V0.6.md) #5, ADR-023, ADR-026.

### ADR-031: один yaml дома, `graph.db` в репо, без `languages` (v0.7)

**Решение:** Поле `languages` удалено (indexer его не читал). Настройки — `~/.ctxspan/ctxspan.yaml` (`CTXSPAN_HOME` в тестах): `version`, `ignore`, `index.incremental`. Нет `root` в домашнем файле. `ctxspan init` создаёт `<repo>/.ctxspan/` и gitignore, yaml в репо не пишет. `graph.db` только `<repo>/.ctxspan/graph.db` — id узлов без префикса репо, один sqlite на все проекты смешает графы. `serve` / `index` без `--config`: walk-up от cwd до `.ctxspan/` репозитория; yaml из дома. Walk-up **не** принимает `~/.ctxspan/ctxspan.yaml` за конфиг репо (иначе корень = `$HOME`). `--config` остаётся для CLI, fixtures и тестов, в mcp.json его нет. Старый `<repo>/.ctxspan/ctxspan.yaml` (если есть) по-прежнему открывается walk-up / `--config`.

**Почему:** мёртвый `[rust]` путал; yaml в каждом репо мешал одному mcp.json; общий db недопустим из‑за коллизий id (ADR-020 multi-graph).

**Связано:** [V0.7.md](V0.7.md), [CONFIG.md](CONFIG.md), ADR-020.

## Ссылки

- [Предыстория и ландшафт](BACKGROUND.md) · [Конкуренты](LANDSCAPE.md)
- [tree-sitter](https://tree-sitter.github.io/)
- [Model Context Protocol](https://modelcontextprotocol.io/)
- [Эталонный граф (golden graph)](GOLDEN_GRAPH.md)
- [User stories](USER_STORIES.md)
