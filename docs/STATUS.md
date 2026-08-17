# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-08-17  
**Текущая версия:** v0.2  
**Фаза:** v0.2 — реализация (#11 закрыта; следующая #12)

---

## Сделано

### v0.1 (закрыта)

Все критерии [V0.1.md](V0.1.md) выполнены. Сводка:

- Cargo workspace (5 crates), CLI, `.ctxspan/`, tree-sitter Rust, CALLS, SQLite, Query API, petgraph, MCP (6 tools), fixtures/rust-mini, dogfooding mini-redis, README + LICENSE.

Подробная история — в git log и таблице «История версий STATUS» ниже.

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

### Документация v0.2

- [x] **[V0.2.md](V0.2.md)** — scope, критерии «готово», порядок работ (стиль v0.1)

---

## В работе

_Ничего._

---

## Дальше

| # | Задача | Статус |
|---|--------|--------|
| 1 | SQLite schema v2 + incremental index (`--force`) | ✅ |
| 1.1 | Incremental: invalidation callers по рёбрам (1 hop) | ✅ |
| 2 | `ctxspan-extract-sql`: sql-migrations | ✅ |
| 3 | `fixtures/data-slice/` (migrations) + golden subset | ✅ |
| 4 | `ctxspan-extract-ts`: typescript-core | ✅ |
| 5 | pg-queries + `ctxspan-extract-mongo` | ✅ |
| 6 | `ctxspan-extract-env` | ✅ |
| 7 | Axum HANDLES (route → fn) | ✅ |
| 8 | `blast_radius` — core + CLI + MCP | ✅ |
| 9 | `env_usage` + `route_to_data` — CLI + MCP | ✅ |
| 10 | Golden `v0.2-blast-radius.json` + check | ✅ |
| 11 | Confidence/provenance в Query API | ✅ |
| 12 | Dogfooding OSS + README | ⬜ |

**Ближайшая задача:** #12 — dogfooding OSS + README. Scope: [V0.2.md](V0.2.md).

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| v0.1 baseline | Закрыта; v0.1 golden и CLI без регрессий в v0.2 |
| Fixture v0.2 | `fixtures/data-slice/` + subset goldens; полный `v0.2-blast-radius.json` ✅ (#10) |
| Incremental | BLAKE3 hash; schema v2; invalidation 1 hop (CALLS/IMPORTS → dependents) |
| Incremental backlog v0.3+ | Транзитивная invalidation (re-export chains); семантика (сигнатура без rename) |
| sql-migrations | Эвристики CREATE/ALTER ADD; pg-queries ✅ (#5) |
| Extractors v0.2 | ts (#4), sql (#2–5), mongo (#5), env (#6); Axum HANDLES в rust ✅ (#7) |
| Killer question | blast_radius на column/collection — [SCENARIOS §4](SCENARIOS.md) |
| v0.1.1 backlog | N-10 drop(), Rust method calls — параллельно, не блокирует v0.2 |
| typescript-core backlog v0.3+ | Path aliases (`@/…`), bare package `IMPORTS` (`'pg'`), TS method calls (`obj.foo()`) — через tsc / language service; см. [V0.2.md](V0.2.md) |
| serve scale | OQ-22 A (incremental serve) — по триггерам dogfooding |

Решения v0.1 — см. предыдущие записи STATUS / [V0.1.md](V0.1.md).

---

## Последняя сессия

**Дата:** 2026-08-17

- Задача #11: confidence/provenance в Query API (US-3.4, US-8.2)
  - `source_extractor` из SQLite → petgraph → JSON `provenance.extractor`
  - `advisory` на `blast_radius`; unit `partial` при limit=1
  - E2E data-slice: `pg-queries` / `axum-routes` в CLI JSON

### Dogfooding ctxspan

| Поле | Значение |
|------|----------|
| **Использован** | да |
| **Этап** | план + реализация #11 |
| **Index** | граф MCP graph-ai, без переиндекса после #11 (новые поля JSON — после Cmd+Q) |
| **Tools** | `find("blast_radius_with_memory")`, `neighbors` depth 1 |
| **Оценка** | частично: навигация по Query API ок; live JSON без `provenance` (старый serve) |
| **Улучшить** | Cmd+Q + `ctxspan index` после сборки, чтобы MCP отдал `provenance.extractor` |

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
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
