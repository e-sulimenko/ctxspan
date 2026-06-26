# База знаний — graph-ai

> Граф знаний для AI-агентов: не только «кто кого вызывает», но и «что может сломаться, если изменить X».

## Что это

**graph-ai** — CLI на Rust + MCP-сервер. Сканирует репозиторий и строит **граф знаний**: код, API, базы данных, конфиг, инфраструктура.

Агент (Cursor, Claude и т.д.) получает короткий структурированный ответ вместо цепочки «grep → открыть 20 файлов → угадать».

**GraphLens** — референс и вдохновение (идея MCP + граф), **не** цель «сделать клон».  
**Позиционирование:** не замена Cursor, а **слой системных связей поверх кода** (API ↔ БД ↔ очереди ↔ env).  
Целевой охват: Rust + JS/TS + React.

## Проблема

| Подход | Плюсы | Минусы |
|--------|-------|--------|
| grep / ripgrep | Быстро, просто | Нет смысла, много шума, много токенов |
| Vector RAG (embeddings) | Поиск по смыслу | Плохо видит цепочки зависимостей |
| Граф кода (GraphLens и др.) | callers, references | Только код; не видит БД, очереди, env |
| Ручная документация (C4, Backstage) | Богатая семантика | Быстро устаревает |

**Пробел:** мало open source инструментов, которые автоматически связывают  
`POST /users` → `create_user()` → таблица `users` → топик `user.created` → consumer.

## Целевой охват языков и фреймворков

| Приоритет | Что | Когда |
|-----------|-----|-------|
| P0 | **Rust** — модули, функции, traits, impl, вызовы | v0.1 |
| P1 | **JavaScript / TypeScript** — импорты, функции, классы | v0.2 |
| P1 | **Axum** — HTTP-роуты → handlers | v0.2 |
| P2 | **React** — компоненты, импорты, hooks, дерево UI | v0.3 |
| P2 | SQL migrations, `.env`, Kafka, RabbitMQ, ClickHouse | v0.2–v0.3 |

Старт всегда с одного языка (Rust), остальное — плагинами.

## Слои архитектуры

Каждый слой **добавляет** данные поверх предыдущего:

```
L0  Синтаксис       tree-sitter: символы, импорты, позиции в файле
L1  Семантика       разрешение ссылок, вызовы (best effort)
L2  Фреймворки      Axum routes, React components, ORM models
L3  Платформа       OpenAPI, SQL migrations, docker-compose, Terraform
L4  Runtime         (будущее) traces, metrics — не для MVP
```

## Типы узлов (целевой набор)

**Код:** File, Module, Function, Method, Class, Interface, Trait, Type, Const, Macro

**Фронтенд:** ReactComponent, Hook, Route (client-side)

**API:** HttpRoute, GrpcService, GraphQLOperation, OpenAPISpec

**Данные:** SqlTable, SqlColumn, Migration, ClickHouseTable, MaterializedView

**Сообщения:** KafkaTopic, RabbitMQQueue, RabbitMQExchange, EventType

**Конфиг:** EnvVar, FeatureFlag, ConfigKey

**Инфра:** DockerService, K8sDeployment, TerraformResource

## Типы рёбер (целевой набор)

**Код:** IMPORTS, CALLS, REFERENCES, IMPLEMENTS, EXTENDS, DEFINES, …

**Между доменами:** HANDLES (route → handler), READS, WRITES, PUBLISHES, CONSUMES, RENDERS (component → child), USES_HOOK

## Уверенность и источник

Каждое ребро:

```json
{
  "confidence": 0.85,
  "provenance": {
    "extractor": "axum-routes",
    "file": "src/routes/users.rs",
    "line": 42,
    "rule_version": "1"
  }
}
```

- `confidence` — насколько мы уверены (0.0–1.0).
- `provenance` — **откуда** связь взялась (важно для отладки и для агента).

## Принципы

1. **Один бинарник** — `cargo install`, без Python и Neo4j.
2. **80–90% точности хватит** — идеальный компилятор не цель MVP.
3. **SQLite + petgraph** — SQLite хранит, petgraph ускоряет запросы (см. ADR-004).
4. **Плагины** — язык или фреймворк = отдельный crate.
5. **MCP-first** — главный интерфейс для агентов; CLI — для отладки.
6. **Инкрементальность** — hash файла; не менялся → не перепарсиваем.
7. **Ограниченные ответы** — по умолчанию не больше 50 узлов.

## Хранение (черновик схемы)

```sql
CREATE TABLE nodes (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  name TEXT,
  path TEXT,
  span_start INTEGER,
  span_end INTEGER,
  content_hash TEXT,
  metadata JSON
);

CREATE TABLE edges (
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  kind TEXT NOT NULL,
  confidence REAL DEFAULT 1.0,
  source_extractor TEXT,
  metadata JSON,
  PRIMARY KEY (src, dst, kind)
);
```

При `graph-ai serve` граф загружается в petgraph в памяти.

## MCP tools

### v0.1 — граф кода

| Tool | Что делает |
|------|------------|
| `find` | Найти символ по имени / типу / пути |
| `callers` | Кто вызывает функцию |
| `callees` | Кого вызывает функция |
| `references` | Все ссылки на символ |
| `neighbors` | Соседи на N шагов |
| `stats` | Сколько узлов и рёбер |

### v0.2 — системный граф

| Tool | Что делает |
|------|------------|
| `blast_radius` | Что может пострадать от изменения узла |
| `route_to_data` | HTTP route → handler → БД |
| `env_usage` | Какой код читает env-переменную |
| `get_context` | Высокоуровневый: запрос → подграф → список файлов |

## Конкуренты

Кратко — в таблице ниже; подробно — [LANDSCAPE.md](LANDSCAPE.md).

| Инструмент | Фокус | graph-ai |
|------------|-------|----------|
| [GraphLens](https://github.com/Neko1313/graphlens) | Граф кода, MCP | Референс; у нас ещё system graph |
| CodeGraphContext | Граф кода, incremental | Похож на L0–L1 |
| Sourcegraph | Enterprise, SCIP | Зрелый, но не OSS system graph |
| Nx / Turborepo | Зависимости пакетов в monorepo | Уже scope |

## Roadmap MVP

### v0.1 — Rust, граф кода

- `graph-ai index`, `query`, `stats`, `serve`
- Rust: tree-sitter + простое разрешение mod/use
- SQLite + MCP (find, callers, callees, references, neighbors)
- Demo repo + CI на golden graph

### v0.2 — TS/JS + вертикальный срез

- Адаптер TypeScript/JavaScript
- Extractors: **Axum**, SQL migrations, **sqlx**, `.env`
- Tool `blast_radius` на demo-сценарии «удалили колонку user_id»
- Инкрементальная индексация

### v0.3 — React + расширения

- Extractor **React** (компоненты, imports, hooks)
- Связь UI → API (fetch paths, OpenAPI)
- Kafka, RabbitMQ, ClickHouse (базово)
- Опциональный semantic search plugin

## Стек

| Компонент | Выбор |
|-----------|-------|
| Язык | Rust |
| CLI | clap |
| Парсинг | tree-sitter |
| Разрешение ссылок | tree-sitter v0.1 → rust-analyzer при необходимости |
| Хранение | rusqlite + petgraph |
| MCP | rmcp (официальный Rust SDK), stdio | [V0.1.md](V0.1.md) |
| Файловый watch | notify |
| Параллелизм | rayon |

## Метрики успеха

- Индексация 100k строк Rust < 30 сек (холодный старт)
- Запрос MCP p95 < 100 ms
- Precision callers ≥ 80% на тестовом наборе
- Demo blast_radius: ≥ 70% верных узлов на vertical slice

## Риски

| Риск | Что делаем |
|------|------------|
| Extractors ломаются от версий фреймворков | Плагины, версионирование rules |
| Агент доверяет неверному графу | confidence, partial, advisory-only |
| Раздувание scope | Жёсткие фазы v0.1 / v0.2 / v0.3 |
| Макросы / dynamic dispatch | Низкий confidence, документируем ограничения |

---

## ADR — принятые архитектурные решения

### ADR-001: Поэтапный scope (OQ-1)

**Решение:** v0.1 только граф Rust-кода; system graph — v0.2; React — v0.3.  
**Причина:** без надёжного L0–L1 system graph бесполезен.

### ADR-002: Целевая аудитория (OQ-2)

**Решение:** разработчики с Cursor/MCP; автор использует tool на своих проектах (dogfooding).  
**Причина:** быстрая обратная связь, реальные боли.

### ADR-003: Имя — ctxspan (рабочее) (OQ-3, N-9)

**Решение:** рабочее имя **ctxspan**; crate/CLI `ctxspan`, конфиг `ctxspan.yaml`, данные в `.graph/`.  
Repo `graph-ai` — до финализации. **Перед релизом** — пересмотр нейминга по [NAMING.md](NAMING.md).  
**Tagline:** короткий контекст для агента — граф связей кода и системы через MCP.

### ADR-004: SQLite + petgraph (OQ-4)

**Решение:** SQLite — persistence; petgraph — in-memory для traversals при serve.

### ADR-005: Resolution (OQ-5)

**Решение:** v0.1 = tree-sitter + mod/use; rust-analyzer — если точность < 80%.

### ADR-006: IR schema (OQ-6)

**Решение:** enum для kind + JSON metadata для фреймворков.

### ADR-007: Один repo — один graph (OQ-7)

**Решение:** multi-repo откладываем до v0.3, конфиг `graph-ai.yaml`.

### ADR-008: Vertical slice (OQ-8)

**Решение:** v0.2 = Axum + SQLx + PostgreSQL + env; v0.3 = React.

### ADR-009: Code ↔ DB (OQ-9)

**Решение:** SQL migrations (high confidence) + sqlx heuristics (medium).

### ADR-010: MCP format (OQ-12, OQ-13)

**Решение:** low-level tools v0.1; JSON без snippets; limit 50.

### ADR-011: Trust model (OQ-15, OQ-17)

**Решение:** confidence + partial + provenance; только advisory, без «safe to delete».

### ADR-012: License (OQ-20)

**Решение:** MIT OR Apache-2.0.

### ADR-013: Эталонный граф (N-4)

**Решение:** JSON-файлы по сценариям в git; SQLite — рабочее хранилище; `check` сравнивает ожидаемые рёбра, не весь граф.  
**Подробно:** [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).

### ADR-014: MCP-библиотека (v0.1)

**Решение:** crate `rmcp` из [modelcontextprotocol/rust-sdk](https://github.com/modelcontextprotocol/rust-sdk); транспорт stdio (`transport-io`).  
**Подробно:** [V0.1.md](V0.1.md).

### ADR-015: Репозиторий для проверки v0.1

**Решение:** CI — `fixtures/rust-mini/` в graph-ai; dogfooding — открытый [tokio-rs/mini-redis](https://github.com/tokio-rs/mini-redis).  
**Подробно:** [V0.1.md](V0.1.md).

## Ссылки

- [Предыстория и ландшафт](BACKGROUND.md) · [Конкуренты](LANDSCAPE.md)
- [tree-sitter](https://tree-sitter.github.io/)
- [Model Context Protocol](https://modelcontextprotocol.io/)
- [Эталонный граф (golden graph)](GOLDEN_GRAPH.md)
- [User stories](USER_STORIES.md)
