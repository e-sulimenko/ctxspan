# graph-ai → **ctxspan** (рабочее имя)

> Репозиторий пока `graph-ai`. Продукт в разработке называется **ctxspan**.  
> Перед релизом — пересмотр названия. См. [docs/NAMING.md](docs/NAMING.md).

Граф знаний о коде и системе — для AI-агентов через MCP.

> **Статус:** проектирование завершено, старт кода v0.1 — см. [docs/STATUS.md](docs/STATUS.md)  
> **Для ИИ:** [AGENTS.md](AGENTS.md) · [docs/DEV.md](docs/DEV.md)  
> Документация: [docs/](docs/)

## Идея

Большинство инструментов отвечают: *кто вызывает эту функцию?*

**ctxspan** (рабочее имя) хочет отвечать и на другое: *что может сломаться, если изменить колонку в БД, env-переменную или Kafka-топик?*

```
POST /users → create_user() → таблица users → топик user.created → email-service → …
```

GraphLens — **референс**, не клон. **Не замена Cursor** — слой системных связей поверх кода.  
Целевой стек: **React**, **Express**, **NestJS**, **GraphQL**, **PostgreSQL**, **MongoDB** (+ Rust для ядра инструмента). Старт — с Rust (v0.1).

## Документы

| Файл | О чём |
|------|-------|
| [AGENTS.md](AGENTS.md) | **Инструкции для любого ИИ** — с чего начать |
| [docs/STATUS.md](docs/STATUS.md) | **Текущий статус** — сделано / дальше / блокеры |
| [docs/DEV.md](docs/DEV.md) | Как вести разработку |
| [docs/RUST_WORKSPACE.md](docs/RUST_WORKSPACE.md) | **Cargo workspace** — crates и зависимости |
| [docs/PROJECT_OVERVIEW.md](docs/PROJECT_OVERVIEW.md) | **Полный обзор проекта** — что это, зачем, как работает |
| [docs/KNOWLEDGE_BASE.md](docs/KNOWLEDGE_BASE.md) | Видение, архитектура, roadmap, ADR |
| [docs/USER_STORIES.md](docs/USER_STORIES.md) | User stories по версиям |
| [docs/OPEN_QUESTIONS.md](docs/OPEN_QUESTIONS.md) | Решения по открытым вопросам (закрыты) |
| [docs/GLOSSARY.md](docs/GLOSSARY.md) | Словарь терминов (без лишних англицизмов) |
| [docs/SCENARIOS.md](docs/SCENARIOS.md) | Конкретные сценарии: запрос → ответ графа |
| [docs/EXTRACTORS.md](docs/EXTRACTORS.md) | План извлекателей |
| [docs/NODE_IDS.md](docs/NODE_IDS.md) | Правила имён узлов (`kind:qualifier`) |
| [docs/NAMING.md](docs/NAMING.md) | **ctxspan** — рабочее имя, пересмотр перед релизом |
| [docs/V0.1.md](docs/V0.1.md) | Scope v0.1, критерии готовности |
| [docs/CONFIG.md](docs/CONFIG.md) | Формат `ctxspan.yaml` |
| [docs/GOLDEN_GRAPH.md](docs/GOLDEN_GRAPH.md) | Формат эталонного графа для CI (JSON) |
| [docs/BACKGROUND.md](docs/BACKGROUND.md) | Предыстория, граф vs RAG, ограничения |
| [docs/LANDSCAPE.md](docs/LANDSCAPE.md) | GraphLens, конкуренты, позиция ctxspan |

## Roadmap (кратко)

| Версия | Содержание |
|--------|------------|
| **v0.1** | Rust, граф кода, MCP, CLI |
| **v0.2** | JS/TS (язык), **PostgreSQL**, **MongoDB**, env, blast_radius |
| **v0.3** | **React**, **Express**, **NestJS**, **GraphQL**, UI → API |
| **v0.4+** | Kafka, RabbitMQ, Prisma, TypeORM, Next.js, Axum, Fastify, ClickHouse, … |

## Следующие шаги

См. [docs/STATUS.md](docs/STATUS.md) → раздел «Дальше».

```bash
cargo build --workspace
cargo test --workspace
cargo run -p ctxspan -- --help
```

Следующая задача: обход файлов. Перед index: `ctxspan init`. Детали: [CONFIG.md](docs/CONFIG.md).
