# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-07-29  
**Текущая версия:** v0.1 (в разработке)  
**Фаза:** CALLS + SQLite готовы → query API (find / callers / stats)

---

## Сделано

### Документация продукта
- [x] Видение, архитектура, roadmap, RUST_WORKSPACE
- [x] **OQ-22:** масштабирование `serve` (lazy / snapshot / incremental reload) — критерии и триггеры

### Процесс разработки
- [x] AGENTS.md, DEV.md, STATUS.md, rustfmt 2 spaces

### Код (v0.1)
- [x] Cargo workspace (5 crates)
- [x] CLI: index, find, callers, … + **`init`**
- [x] **`.ctxspan/`** — конфиг + graph.db ([CONFIG.md](CONFIG.md))
- [x] `ctxspan-config`: load/write YAML, `Config::init_at`, тесты
- [x] **Обход файлов:** `discover::rust_files` + `indexer::plan` (ignore + `.gitignore`, только `.rs`)
- [x] **tree-sitter Rust:** `RustExtractor` — узлы `file`/`mod`/`fn`/… + рёбра `DEFINES`/`IMPORTS`
- [x] **CALLS:** best-effort прямые вызовы `foo()`, `crate::path::fn()` в `function_item`
- [x] **SQLite:** `GraphStore` (schema v1), `indexer::run` → `.ctxspan/graph.db`
- [x] **`ctxspan index`** — discovery + extract + persist, отчёт с путём к DB
- [x] `cargo test --workspace`

---

## В работе

_Ничего._

---

## Дальше

| # | Задача | Статус |
|---|--------|--------|
| 1–2 | Cargo + CLI | ✅ |
| 2b | Workspace migration | ✅ |
| 3 | Config: load, init, `.ctxspan/` | ✅ |
| 4 | Обход файлов + `.gitignore` | ✅ |
| 5 | tree-sitter Rust → узлы + IMPORTS | ✅ |
| 6 | CALLS + SQLite schema | ✅ |
| 7 | find / callers / callees / references / stats | ⬜ |
| 8 | fixtures/rust-mini + golden + check | ⬜ |
| 9 | petgraph + neighbors | ⬜ |
| 10 | rmcp serve + MCP tools | ⬜ |
| 11 | Dogfooding mini-redis | ⬜ |
| 12 | README install, LICENSE | ⬜ |

**Ближайшая задача:** **7** — query API: `find`, `callers`, `callees`, `references`, `stats` из SQLite.

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| Данные + конфиг | `.ctxspan/ctxspan.yaml` + `.ctxspan/graph.db` |
| `root` в yaml | `..` = repo root относительно `.ctxspan/` |
| Поле `output` | убрано — graph всегда рядом с конфигом |
| Обход файлов | crate `ignore` (как ripgrep); config ignore + `.gitignore` |
| Module path | file-based layout (`src/lib.rs` → `mod:crate`) |
| IMPORTS | `use crate::…` / `mod child;` в пределах repo; внешние crate — пропуск |
| CALLS | same-mod `0.90`, import `0.85`, explicit path `0.95`; method/macro/external — skip |
| SQLite | schema v1, full replace при index; `rusqlite` bundled |
| Масштаб `serve` | v0.1: full load; A→B→C по метрикам — [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф-) |

---

## Последняя сессия

**Дата:** 2026-07-29

- `ctxspan-core`: `GraphStore` (SQLite schema v1), `indexer::run` (extract + persist)
- `ctxspan-extract-rust`: `calls.rs`, `CallIndex`, pass 2 для CALLS
- `ctxspan index` пишет `.ctxspan/graph.db`, выводит путь к DB
- Unit-тесты: GraphStore roundtrip, 5 сценариев CALLS
- Зависимость `rusqlite` в workspace

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
| 2026-07-29 | CALLS + SQLite graph.db |
| 2026-07-29 | tree-sitter Rust extractor + IMPORTS |
| 2026-07-29 | OQ-22 масштабирование serve |
| 2026-07-29 | Обход файлов + index discovery |
| 2026-07-05 | Workspace migration |
| 2026-07-05 | init + `.ctxspan/` + config load |
