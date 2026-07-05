# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-07-05  
**Текущая версия:** v0.1 (в разработке)  
**Фаза:** workspace готов → парсинг config

---

## Сделано

### Документация продукта
- [x] Видение, архитектура, ADR — [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md)
- [x] Scope v0.1 — [V0.1.md](V0.1.md)
- [x] Полный обзор — [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md)
- [x] Roadmap, RUST_WORKSPACE, ADR-016

### Процесс разработки
- [x] AGENTS.md, DEV.md, STATUS.md, `.cursor/rules/`

### Код (v0.1)
- [x] Cargo **workspace** — 5 crates ([RUST_WORKSPACE.md](RUST_WORKSPACE.md))
- [x] `ctxspan` — binary CLI (clap, все команды)
- [x] `ctxspan-core` — Node, Edge, trait `Extractor`
- [x] `ctxspan-config` — struct `Config` + defaults (load — задача 3)
- [x] `ctxspan-extract-rust` — `RustExtractor` stub
- [x] `ctxspan-mcp` — `serve()` stub
- [x] `cargo build --workspace`, `cargo test --workspace`

---

## В работе

_Ничего._

---

## Дальше (строго по порядку, из [V0.1.md](V0.1.md))

| # | Задача | Статус |
|---|--------|--------|
| 1 | `Cargo.toml` + workspace, crate `ctxspan` | ✅ |
| 2 | Каркас CLI (clap): заглушки команд из V0.1 | ✅ |
| 2b | **Миграция в Cargo workspace** | ✅ |
| 3 | Парсинг `ctxspan.yaml` в `ctxspan-config` | ⬜ |
| 4 | Обход файлов + `.gitignore` | ⬜ |
| 5 | tree-sitter Rust → узлы + IMPORTS | ⬜ |
| 6 | CALLS (best effort) + SQLite schema | ⬜ |
| 7 | Команды find / callers / callees / references / stats | ⬜ |
| 8 | `fixtures/rust-mini/` + golden JSON + `check` | ⬜ |
| 9 | petgraph + neighbors | ⬜ |
| 10 | rmcp `serve` + MCP tools | ⬜ |
| 11 | Dogfooding на mini-redis | ⬜ |
| 12 | README (install), LICENSE | ⬜ |

**Ближайшая задача:** пункт **3** — `Config::load()` + serde_yaml в `ctxspan-config`.

---

## Критерии «v0.1 готова»

См. [V0.1.md](V0.1.md). Все пункты ⬜.

---

## Блокеры

| Блокер | Статус |
|--------|--------|
| — | нет |

---

## Решения (кратко)

| Тема | Решение |
|------|---------|
| Crate layout | Cargo workspace — [RUST_WORKSPACE.md](RUST_WORKSPACE.md) |
| Crates v0.1 | ctxspan, ctxspan-core, ctxspan-config, ctxspan-extract-rust, ctxspan-mcp |

---

## Последняя сессия

**Дата:** 2026-07-05

- Миграция single-crate → workspace `crates/*`
- Удалён корневой `src/`
- `ctxspan-core`: Node, Edge, Extractor trait
- `cargo build --workspace` / `cargo test --workspace` — OK

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
| 2026-07-05 | Docs-only |
| 2026-07-05 | Задачи 1–2: Cargo + CLI |
| 2026-07-05 | Задача 2b: workspace migration |
