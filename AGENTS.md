# AGENTS.md — инструкции для ИИ-агентов

> **Продукт:** ctxspan (рабочее имя). **Репозиторий:** graph-ai.  
> Этот файл — точка входа для **любой** модели и IDE (Cursor, OpenCode, Claude, GLM и т.д.).

---

## Что это за проект

**ctxspan** — CLI на Rust + MCP-сервер. Индексирует репозиторий и строит **граф знаний** (код → API → БД → …) для AI-агентов.  
Сейчас: **до MVP**, фокус **v0.1** — граф Rust-кода.

Краткий обзор: [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md).

---

## Перед любой работой — прочитать

| Порядок | Файл | Зачем |
|---------|------|-------|
| 1 | **[docs/STATUS.md](docs/STATUS.md)** | Что сделано, что дальше, блокеры |
| 2 | **[docs/V0.1.md](docs/V0.1.md)** | Scope и критерии «готово» для текущей версии |
| 3 | [docs/DEV.md](docs/DEV.md) | Как вести разработку, коммиты, обновление docs |

| По задаче (не всегда):

| Задача | Документ |
|--------|----------|
| Структура Rust / crates | [docs/RUST_WORKSPACE.md](docs/RUST_WORKSPACE.md) |
| Парсеры, extractors | [docs/EXTRACTORS.md](docs/EXTRACTORS.md) |
| Id узлов графа | [docs/NODE_IDS.md](docs/NODE_IDS.md) |
| Конфиг | [docs/CONFIG.md](docs/CONFIG.md) |
| Эталонные тесты | [docs/GOLDEN_GRAPH.md](docs/GOLDEN_GRAPH.md) |
| Архитектура, ADR | [docs/KNOWLEDGE_BASE.md](docs/KNOWLEDGE_BASE.md) |

Если **STATUS** и код расходятся — исправь оба или спроси пользователя. Не угадывай.

---

## Структура репозитория (целевая)

```
graph-ai/
  AGENTS.md
  Cargo.toml              # [workspace]
  crates/
    ctxspan/              # binary CLI
    ctxspan-core/         # IR, graph, Extractor trait
    ctxspan-config/       # ctxspan.yaml
    ctxspan-extract-rust/ # v0.1
    ctxspan-mcp/          # v0.1
  docs/
    STATUS.md
    RUST_WORKSPACE.md     # структура crates
    …
  fixtures/
```

Подробно: [docs/RUST_WORKSPACE.md](docs/RUST_WORKSPACE.md).

---

## Стек v0.1

| Компонент | Выбор |
|-----------|-------|
| Язык | Rust |
| CLI | clap |
| Парсинг | tree-sitter (Rust grammar) |
| Хранение | rusqlite + petgraph |
| MCP | rmcp, stdio |
| Лицензия | MIT OR Apache-2.0 |

---

## Команды

```bash
cargo build --workspace
cargo test --workspace
cargo run -p ctxspan -- init      # .ctxspan/ctxspan.yaml
cargo run -p ctxspan -- index .
cargo run -p ctxspan -- serve   # MCP stdio
```

---

## Правила для агента

1. **Scope** — только текущая задача из `STATUS.md` → «Дальше». Без «заодно» рефакторинга.
2. **v0.1** — только Rust code graph. Не добавлять TS, React, Express, SQL, blast_radius без явной просьбы.
3. **Минимальный diff** — простое решение, конвенции существующего кода.
4. **Коммиты** — только если пользователь явно попросил.
5. **Документация** — после сессии **обязательно** обновить [docs/STATUS.md](docs/STATUS.md).
6. **Решения** — архитектурные изменения → ADR в [docs/KNOWLEDGE_BASE.md](docs/KNOWLEDGE_BASE.md) или `docs/adr/`.
7. **Имена узлов** — строго [docs/NODE_IDS.md](docs/NODE_IDS.md) (`kind:qualifier`).
8. **Язык общения с пользователем** — русский, если он пишет по-русски.

---

## Roadmap (кратко)

| Версия | Содержание |
|--------|------------|
| **v0.1** | Rust, граф кода, MCP, CLI ← **сейчас** |
| **v0.2** | JS/TS, PostgreSQL, MongoDB, env, blast_radius |
| **v0.3** | React, Express, NestJS, GraphQL, UI → API |
| **v0.4+** | Kafka, Prisma, Next.js, Axum, … |

Подробно: [docs/PROJECT_OVERVIEW.md §8](docs/PROJECT_OVERVIEW.md#8-дорожная-карта).

---

## После каждой сессии

1. Обновить **docs/STATUS.md** (сделано / в работе / дальше / блокеры / последняя сессия).
2. Если менялся scope — **docs/V0.1.md** или roadmap.
3. Не полагаться на историю чата — только git и markdown.
