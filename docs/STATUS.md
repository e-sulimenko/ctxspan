# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-07-29  
**Текущая версия:** v0.1 (в разработке)  
**Фаза:** обход файлов готов → tree-sitter Rust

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
- [x] **`ctxspan index`** — сканирует репо, печатает количество файлов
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
| 5 | tree-sitter Rust → узлы + IMPORTS | ⬜ |
| 6 | CALLS + SQLite schema | ⬜ |
| 7 | find / callers / callees / references / stats | ⬜ |
| 8 | fixtures/rust-mini + golden + check | ⬜ |
| 9 | petgraph + neighbors | ⬜ |
| 10 | rmcp serve + MCP tools | ⬜ |
| 11 | Dogfooding mini-redis | ⬜ |
| 12 | README install, LICENSE | ⬜ |

**Ближайшая задача:** **5** — tree-sitter Rust: узлы `file:`, `mod:`, `fn:` и рёбра IMPORTS.

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| Данные + конфиг | `.ctxspan/ctxspan.yaml` + `.ctxspan/graph.db` |
| `root` в yaml | `..` = repo root относительно `.ctxspan/` |
| Поле `output` | убрано — graph всегда рядом с конфигом |
| Обход файлов | crate `ignore` (как ripgrep); config ignore + `.gitignore` |
| Масштаб `serve` | v0.1: full load; A→B→C по метрикам — [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф-) |

---

## Последняя сессия

**Дата:** 2026-07-29

- **OQ-22** в OPEN_QUESTIONS.md: три варианта эскалации (incremental serve, snapshot, lazy load), триггеры, порядок внедрения
- Ссылка из ADR-004 в KNOWLEDGE_BASE.md

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
| 2026-07-29 | OQ-22 масштабирование serve |
| 2026-07-29 | Обход файлов + index discovery |
| 2026-07-05 | Workspace migration |
| 2026-07-05 | init + `.ctxspan/` + config load |
