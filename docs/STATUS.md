# Status — ctxspan

> **Живой документ.** Обновлять в конце каждой сессии разработки (человеком или агентом).  
> Точка входа для ИИ: [AGENTS.md](../AGENTS.md).

**Обновлено:** 2026-07-29  
**Текущая версия:** v0.1  
**Фаза:** v0.1 готова (критерии [V0.1.md](V0.1.md) выполнены)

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
- [x] **Query API:** `GraphQuery` — `find`, `callers`, `callees`, `references`, `stats` (JSON, limit 50)
- [x] **Fixtures + golden:** `fixtures/rust-mini/`, `fixtures/golden/v0.1-rust.json`, `ctxspan check`
- [x] **petgraph + neighbors:** `MemoryGraph`, CLI `ctxspan neighbors` (BFS, depth, edge-kind filter)
- [x] **MCP serve:** `GraphSession`, rmcp stdio, 6 tools (find, callers, callees, references, neighbors, stats)
- [x] **MCP agent hints (10b):** instructions, tool descriptions, `.cursor/rules`, CONFIG § MCP
- [x] **Dogfooding mini-redis (11):** index 28 файлов < 1 с; stats/find/callers/neighbors; 37 CALLS, precision ~95% на извлечённых рёбрах
- [x] **README + LICENSE (12):** install, quick start, MCP snippet; LICENSE-MIT + LICENSE-APACHE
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
| 7 | find / callers / callees / references / stats | ✅ |
| 8 | fixtures/rust-mini + golden + check | ✅ |
| 9 | petgraph + neighbors | ✅ |
| 10 | rmcp serve + MCP tools | ✅ |
| 10b | MCP: подсказки агенту (instructions, rules, CONFIG) | ✅ |
| 11 | Dogfooding mini-redis | ✅ |
| 12 | README install, LICENSE | ✅ |

**Ближайшая задача:** v0.1 закрыта. Следующий scope — v0.2 (см. [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md)).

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
| Query API | SQL read из `GraphStore`; resolve по id/name/last segment; `partial` при неоднозначности |
| `references` v0.1 | инцидентные рёбра кроме `DEFINES` (REFERENCES extractor — позже) |
| Golden graph | JSON subset в git; `check` — минимум рёбер/узлов, `allow_extra_*` default true |
| petgraph | `MemoryGraph::from_store`; BFS neighbors; default depth 2, max 5; без DEFINES по умолчанию |
| MCP serve | rmcp 3 stdio; `GraphSession`; 6 tools; JSON как CLI; agent hints в instructions + rule |
| Масштаб `serve` | v0.1: full load; A→B→C по метрикам — [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф-) |
| Dogfooding mini-redis | 237 nodes / 285 edges / 37 CALLS; index ~0.5 с; method calls не индексируются (ожидаемо v0.1) |
| Backlog CALLS v0.1.1+ | [N-10](OPEN_QUESTIONS.md#n-10-calls--drop-ложно-матчится-на-dropdrop--v011): `drop()` → `Drop::drop`; method / associated fn — см. OQ-5 |

---

## Последняя сессия

**Дата:** 2026-07-29

- **12:** README (install, quick start, MCP snippet, CLI table); LICENSE-MIT + LICENSE-APACHE (Sulimenko Erik)
- Проверено: `cargo install --path crates/ctxspan`, fixture index/stats/check, `cargo test --workspace`
- Критерии «v0.1 готова» в [V0.1.md](V0.1.md) — все чекбоксы ✅

---

## История версий STATUS

| Дата | Изменение |
|------|-----------|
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
