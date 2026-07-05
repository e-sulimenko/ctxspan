# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-07-05  
**Текущая версия:** v0.1 (в разработке)  
**Фаза:** config + init готовы → обход файлов

---

## Сделано

### Документация продукта
- [x] Видение, архитектура, roadmap, RUST_WORKSPACE

### Процесс разработки
- [x] AGENTS.md, DEV.md, STATUS.md, rustfmt 2 spaces

### Код (v0.1)
- [x] Cargo workspace (5 crates)
- [x] CLI: index, find, callers, … + **`init`**
- [x] **`.ctxspan/`** — конфиг + graph.db ([CONFIG.md](CONFIG.md))
- [x] `ctxspan-config`: load/write YAML, `Config::init_at`, тесты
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
| 4 | Обход файлов + `.gitignore` | ⬜ |
| 5 | tree-sitter Rust → узлы + IMPORTS | ⬜ |
| 6 | CALLS + SQLite schema | ⬜ |
| 7 | find / callers / callees / references / stats | ⬜ |
| 8 | fixtures/rust-mini + golden + check | ⬜ |
| 9 | petgraph + neighbors | ⬜ |
| 10 | rmcp serve + MCP tools | ⬜ |
| 11 | Dogfooding mini-redis | ⬜ |
| 12 | README install, LICENSE | ⬜ |

**Ближайшая задача:** **4** — обход файлов с учётом `Config::repo_root` и `ignore`.

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| Данные + конфиг | `.ctxspan/ctxspan.yaml` + `.ctxspan/graph.db` |
| `root` в yaml | `..` = repo root относительно `.ctxspan/` |
| Поле `output` | убрано — graph всегда рядом с конфигом |

---

## Последняя сессия

**Дата:** 2026-07-05

- Команда `ctxspan init [--force]`
- Переход `.graph/` → `.ctxspan/`
- `Config::load` / `write` (serde_yaml)
- Обновлены CONFIG.md, V0.1.md

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
| 2026-07-05 | Workspace migration |
| 2026-07-05 | init + `.ctxspan/` + config load |
