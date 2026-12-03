# AGENTS.md — инструкции для ИИ-агентов

> **Продукт:** ctxspan (рабочее имя). **Репозиторий:** graph-ai.  
> Этот файл — точка входа для **любой** модели и IDE (Cursor, OpenCode, Claude, GLM и т.д.).

---

## Что это за проект

**ctxspan** — CLI на Rust + MCP-сервер. Индексирует репозиторий и строит **граф знаний** (код → API → БД → …) для AI-агентов.  
Сейчас: **v0.8 закрыта** — live крупные стеки ([V0.8.md](docs/V0.8.md)). **v0.7 закрыта** — [V0.7.md](docs/V0.7.md), готово к продакшену. Не начинать embeddings / HTTP MCP / tsc / OQ-22 без явной просьбы.

Краткий обзор: [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md).

---

## Перед любой работой — прочитать

| Порядок | Файл | Зачем |
|---------|------|-------|
| 1 | **[docs/STATUS.md](docs/STATUS.md)** | Что сделано, что дальше, блокеры |
| 2 | **[docs/V0.8.md](docs/V0.8.md)** / **[docs/STATUS.md](docs/STATUS.md)** | large-stack live; v0.7 продакшен закрыт |
| — | [docs/V0.7.md](docs/V0.7.md) | Закрытая фаза (контракт продакшена) |
| — | [docs/V0.4.md](docs/V0.4.md) | Закрытая фаза (Sequelize, kafkajs, multi-root) |
| — | [docs/V0.3.2.md](docs/V0.3.2.md) | Закрытая фаза (хвосты Twenty / Lola) |
| — | [docs/V0.3.1.md](docs/V0.3.1.md) | Закрытая фаза (долг стека #1–#22) |
| — | [docs/V0.3.md](docs/V0.3.md) | Закрытая фаза (full-stack Express/Nest/GQL/React) |
| — | [docs/V0.2.md](docs/V0.2.md) | Закрытая фаза (регрессии data-slice / blast_radius) |
| — | [docs/V0.1.md](docs/V0.1.md) | Закрытая версия (регрессии rust-mini) |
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

## Стек

| Компонент | Выбор |
|-----------|-------|
| Язык | Rust |
| CLI | clap |
| Парсинг | tree-sitter (Rust, TS/JS; SQL/Mongo эвристики) |
| Хранение | rusqlite + petgraph |
| MCP | rmcp, stdio |
| Лицензия | MIT OR Apache-2.0 |

---

## Команды

```bash
cargo build --workspace
cargo test --workspace
cargo run -p ctxspan -- init      # ~/.ctxspan/ctxspan.yaml + repo .ctxspan/
cargo run -p ctxspan -- index .
cargo run -p ctxspan -- coverage  # дыры: route без HANDLES, table без READS/WRITES, gql без RESOLVES
cargo run -p ctxspan -- serve   # MCP stdio
```

MCP (если `ctxspan` ready): `find` / `callers` / `callees` / `references` / `neighbors` / `blast_radius` / `env_usage` / `route_to_data` / **`coverage`** (дыры HANDLES/READS/RESOLVES — не гадать по пустому blast_radius) / `shared` (один `topic`/`route`/`env` в нескольких графах, базы не сливает) / `boundaries` (IMPORTS через границу `pkg`/`crate`/`mod`) / `stats`.

---

## Правила для агента

1. **Scope** — только текущая задача из `STATUS.md` → «Дальше». [V0.8.md](docs/V0.8.md). Без «заодно» рефакторинга. Не добавлять embeddings / HTTP MCP / tsc / OQ-22 без явной просьбы.
2. **Минимальный diff** — простое решение, конвенции существующего кода.
3. **Коммиты** — только если пользователь явно попросил.
4. **Документация** — после сессии **обязательно** обновить [docs/STATUS.md](docs/STATUS.md).
5. **Решения** — архитектурные изменения → ADR в [docs/KNOWLEDGE_BASE.md](docs/KNOWLEDGE_BASE.md) или `docs/adr/`.
6. **Имена узлов** — строго [docs/NODE_IDS.md](docs/NODE_IDS.md) (`kind:qualifier`).
7. **Тесты** — v0.8: unit в crate **+** E2E в `crates/ctxspan/tests/` при новых extractor. Golden JSON при новых узлах/рёбрах. См. [docs/DEV.md § Тестирование](docs/DEV.md#тестирование).
8. **Язык общения с пользователем** — русский, если он пишет по-русски.
9. **Dogfooding ctxspan** — в конце сессии отчитаться об MCP: [DEV.md § Dogfooding](docs/DEV.md#dogfooding-ctxspan-mcp). Обязательно поля **Улучшить** (эта задача) и **Рекомендации** (чего хотелось бы от продукта, чего ещё нет).
10. **MCP актуален** — если задача меняет граф (extractor, ids, index, CALLS/IMPORTS): **в плане всегда отдельный пункт** — `cargo run -p ctxspan -- index .`, затем reload MCP в Cursor, проверка `find`/`stats`. Не оставлять «граф устарел» как итог сессии, если index можно прогнать.

---

## Roadmap (кратко)

| Версия | Содержание |
|--------|------------|
| **v0.1** | Rust, граф кода, MCP, CLI ✅ |
| **v0.2** | JS/TS, PostgreSQL, MongoDB, env, blast_radius ✅ |
| **v0.3** | React, Express, NestJS, GraphQL, UI → API ✅ |
| **v0.3.1** | Долг стека до v0.4 | ✅ |
| **v0.3.2** | Хвосты живого стека (Twenty, Lola) | ✅ |
| **v0.4** | Sequelize, kafkajs, MCP multi-root, `route_to_data` incoming | ✅ |
| **v0.4.1** | unique `KafkaTopics.x`, `@InjectModel` | ✅ |
| **v0.5** | Prisma, Next.js, TypeORM, RabbitMQ, ClickHouse, Fastify, OpenAPI spike | ✅ закрыта 2026-08-30 |
| **v0.6** | P0 свежесть/coverage/замер/route path; P1 CH/Mongo/Apollo | ✅ закрыта 2026-08-30 |
| **v0.7** | Контракт продакшена: домашний yaml, live 9 слоёв | ✅ закрыта 2026-08-31 |
| **v0.8** | Live-тест крупных стеков (PeerDB, Vendure, Langfuse, Habitica/NodeBB, Apollo/Redux) | ✅ закрыта 2026-08-31 |

Подробно: [docs/PROJECT_OVERVIEW.md §8](docs/PROJECT_OVERVIEW.md#8-дорожная-карта).

---

## После каждой сессии

1. Обновить **docs/STATUS.md** (сделано / в работе / дальше / блокеры / последняя сессия / **dogfooding ctxspan**).
2. Если менялся scope — **docs/V0.8.md** (или V0.7.md / V0.6.md …) или roadmap.
3. Если менялся граф — `ctxspan index .` и напомнить пользователю reload MCP (правило 10).
4. Не полагаться на историю чата — только git и markdown.
