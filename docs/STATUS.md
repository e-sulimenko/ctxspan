# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-07-29  
**Текущая версия:** v0.2  
**Фаза:** v0.2 — документ scope; реализация не начата

---

## Сделано

### v0.1 (закрыта)

Все критерии [V0.1.md](V0.1.md) выполнены. Сводка:

- Cargo workspace (5 crates), CLI, `.ctxspan/`, tree-sitter Rust, CALLS, SQLite, Query API, petgraph, MCP (6 tools), fixtures/rust-mini, dogfooding mini-redis, README + LICENSE.

Подробная история — в git log и таблице «История версий STATUS» ниже.

### Документация v0.2

- [x] **[V0.2.md](V0.2.md)** — scope, критерии «готово», порядок работ (стиль v0.1)

---

## В работе

_Ничего._

---

## Дальше

| # | Задача | Статус |
|---|--------|--------|
| 1 | SQLite schema v2 + incremental index (`--force`) | ⬜ |
| 2 | `ctxspan-extract-sql`: sql-migrations | ⬜ |
| 3 | `fixtures/data-slice/` (migrations) + golden subset | ⬜ |
| 4 | `ctxspan-extract-ts`: typescript-core | ⬜ |
| 5 | pg-queries + `ctxspan-extract-mongo` | ⬜ |
| 6 | `ctxspan-extract-env` | ⬜ |
| 7 | Axum HANDLES (route → fn) | ⬜ |
| 8 | `blast_radius` — core + CLI + MCP | ⬜ |
| 9 | `env_usage` + `route_to_data` — CLI + MCP | ⬜ |
| 10 | Golden `v0.2-blast-radius.json` + check | ⬜ |
| 11 | Confidence/provenance в Query API | ⬜ |
| 12 | Dogfooding OSS + README | ⬜ |

**Ближайшая задача:** #1 — SQLite schema v2 + incremental index. Scope: [V0.2.md](V0.2.md).

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| v0.1 baseline | Закрыта; v0.1 golden и CLI без регрессий в v0.2 |
| Fixture v0.2 | `fixtures/data-slice/` + `fixtures/golden/v0.2-blast-radius.json` |
| Incremental | hash содержимого файла; schema SQLite v2 |
| Extractors v0.2 | ts, sql (migrations + pg-queries), mongo, env; Axum HANDLES в rust |
| Killer question | blast_radius на column/collection — [SCENARIOS §4](SCENARIOS.md) |
| v0.1.1 backlog | N-10 drop(), methods — параллельно, не блокирует v0.2 |
| serve scale | OQ-22 A (incremental serve) — по триггерам dogfooding |

Решения v0.1 — см. предыдущие записи STATUS / [V0.1.md](V0.1.md).

---

## Последняя сессия

**Дата:** 2026-07-29

- Создан [V0.2.md](V0.2.md) — scope v0.2 в стиле v0.1
- STATUS переведён на фазу v0.2; таблица «Дальше» с задачами 1–12
- AGENTS.md, DEV.md, `.cursor/rules` — текущая версия v0.2

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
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
