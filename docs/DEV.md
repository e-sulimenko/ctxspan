# Разработка — ctxspan

> Как вести работу над репозиторием, чтобы **любой** ИИ (Cursor, OpenCode, Claude, GLM…) понимал контекст без истории чата.

См. также: [AGENTS.md](../AGENTS.md), [STATUS.md](STATUS.md).

---

## Источник правды

| Что | Где |
|-----|-----|
| Текущий статус | [STATUS.md](STATUS.md) |
| Scope версии | [V0.8.md](V0.8.md) (large-stack live; также: [V0.7.md](V0.7.md) … [V0.1.md](V0.1.md)) |
| Продукт и roadmap | [PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md) |
| Архитектура | [KNOWLEDGE_BASE.md](KNOWLEDGE_BASE.md) |
| История изменений кода | git log / PR |

**Не использовать** как статус: история чата, память модели, только `.cursor/rules` без markdown в git.

---

## Workflow сессии

```
1. Прочитать AGENTS.md → STATUS.md → V0.8.md
2. Взять задачу из STATUS «Дальше» / V0.8.md.
3. Реализовать минимальный diff
4. cargo test / ctxspan check (когда есть)
5. Если менялся граф: **`cargo run -p ctxspan -- index .`** + reload MCP в Cursor; проверить `find`/`stats`
6. Обновить STATUS.md (включая **Dogfooding ctxspan**)
7. Коммит — только по запросу пользователя
```

### Dogfooding ctxspan (MCP)

При разработке graph-ai агент **должен** фиксировать, использовал ли продукт на себе (MCP-сервер **ctxspan**). Это не блокер merge, но обязательная обратная связь для улучшения tools и графа.

**План:** если задача меняет граф (extractor / ids / index / рёбра), в плане **всегда** отдельный todo: `index .` → reload MCP → `find`/`stats` на новый узел/ребро. Не закрывать задачу с «MCP-граф устарел», если index можно прогнать в этой сессии.

**Когда пробовать MCP:** навигация по Rust-коду репозитория (кто вызывает `indexer::run`, цепочка `Extractor` → `GraphStore`), impact перед рефакторингом, проверка `stats` после `index`.

**Когда можно не использовать:** MCP не подключён / `needsAuth`; задача вне графа (только docs без кода). «Граф устарел» — не отговорка: сначала index.

В **[STATUS.md](STATUS.md)** после каждой сессии — подраздел **«Dogfooding ctxspan»** (шаблон в файле). В чате пользователю — тот же краткий отчёт, если спрашивают про план или ход работы.

| Поле | Содержание |
|------|------------|
| **Использован** | да / нет |
| **Этап** | план · код · оба · — |
| **Tools** | список вызовов MCP или «—» |
| **Оценка** | удовлетворительно / частично / не применимо |
| **Улучшить** | 1–3 пункта: чего не хватило **в этой задаче** (граф устарел, tool не нашёл символ, пришлось grep) |
| **Рекомендации** | 1–3 желания к MCP/графу **как пользователю продукта** (новый tool, поле в ответе, свежесть индекса). Не дублировать баг текущей задачи. |

### Промпт для старта (копировать в любой IDE)

```
Прочитай AGENTS.md и docs/STATUS.md. 
Выполни следующую незавершённую задачу из docs/V0.8.md / STATUS «Дальше».
Не начинать embeddings / HTTP MCP / tsc / OQ-22 без явной просьбы.
По завершении обнови docs/STATUS.md (включая блок Dogfooding ctxspan: Улучшить + Рекомендации).
```

---

## Ветки и коммиты

| Правило | Детали |
|---------|--------|
| Основная ветка | `main` |
| Фичи | `feat/краткое-описание` или работа в main до первого релиза |
| Коммиты | Только по явной просьбе пользователя |
| Сообщения | Imperative, на английском или русском — как принято в repo; 1–2 предложения, фокус на «зачем» |
| Pre-commit | Не обходить hooks без просьбы |

---

## Definition of Done

### v0.8 (текущая)

Чеклист [V0.8.md](V0.8.md). Задача выполнялась, если:

1. Соответствует пункту V0.8; не закрывать слой v0.7-клоном или fixture.
2. `cargo build` и `cargo test` проходят; golden v0.1–v0.7 без регрессии.
3. Новые extractor: unit в crate **+** E2E в `crates/ctxspan/tests/`.
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: «Последняя сессия» и **Dogfooding ctxspan**.

### v0.7 (закрыта 2026-08-31)

Чеклист [V0.7.md](V0.7.md) закрыт. Новая работа — только по явной просьбе. Задача выполнялась, если:

1. Соответствует одному пункту [V0.7.md](V0.7.md); не закрывать слой fixture.
2. `cargo build` и `cargo test` проходят; golden v0.1–v0.6 без регрессии.
3. **Новые тесты — только E2E чёрный ящик** (`crates/ctxspan/tests/`, CLI или JSON-RPC `serve`).
4. Id узлов по [NODE_IDS.md](NODE_IDS.md). JSON MCP/stats — additive.
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» и **«Dogfooding ctxspan»** заполнены.

### v0.6 (закрыта)

Чеклист [V0.6.md](V0.6.md) #1–#8 закрыт 2026-08-30.

### v0.5 (закрыта)

Релиз v0.5 — чеклист [V0.5.md](V0.5.md) #1–#9 закрыт (2026-08-30): Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, Fastify в коде; OpenAPI spike без crate; embeddings / HTTP MCP без кода.

Задача считалась выполненной, если:

1. Соответствует scope [V0.5.md](V0.5.md) (один пункт чеклиста; не тащить Prisma+Next+RabbitMQ заодно).
2. `cargo build` и `cargo test` проходят; `ctxspan check` v0.1, v0.2, v0.3-fullstack, v0.4-orm-kafka — без регрессии.
3. Для extractors / graph — **unit + E2E**; golden обновлён или добавлен.
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» и **«Dogfooding ctxspan»** заполнены.

### v0.4.1 (закрыта)

Релиз v0.4.1 — чеклист [V0.4.1.md](V0.4.1.md) #1–#4 закрыт (2026-08-30): unique `KafkaTopics.x`, `@InjectModel`.

### v0.4 (закрыта)

Задача считалась выполненной, если:

1. Соответствует scope [V0.4.md](V0.4.md) (не тянет Prisma, TypeORM, Next.js, RabbitMQ, ClickHouse, embeddings без явной просьбы).
2. `cargo build` и `cargo test` проходят; `ctxspan check` v0.1, v0.2 и v0.3-fullstack goldens — без регрессии.
3. Для extractors / graph — **unit + E2E**; golden обновлён или добавлен.
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» и **«Dogfooding ctxspan»** заполнены.

Релиз v0.4 — чеклист [V0.4.md](V0.4.md) #1–#9 закрыт (2026-08-30).

### v0.3.2 (закрыта)

Задача считалась выполненной, если:

1. Соответствует scope [V0.3.2.md](V0.3.2.md) (не тянула Kafka/Prisma/Next.js как продуктовую линейку).
2. `cargo build` и `cargo test` проходят; `ctxspan check` v0.1, v0.2 и v0.3-fullstack goldens — без регрессии.
3. Для extractors / graph — **unit + E2E**; golden обновлён или добавлен.
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» и **«Dogfooding ctxspan»** заполнены.

Релиз v0.3.2 — чеклист [V0.3.2.md](V0.3.2.md) #1–#10 закрыт (2026-08-28).

### v0.3.1 (закрыта)

Задача считалась выполненной, если:

1. Соответствует scope [V0.3.1.md](V0.3.1.md) (не тянет v0.4+: Kafka, Prisma, Next.js, embeddings).
2. `cargo build` и `cargo test` проходят; `ctxspan check` v0.1, v0.2 и v0.3-fullstack goldens — без регрессии.
3. Для extractors / graph — **unit + E2E** ([DEV.md § Тестирование](DEV.md#тестирование)); golden обновлён или добавлен ([GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)).
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» и **«Dogfooding ctxspan»** заполнены.

Релиз v0.3.1 — чеклист [V0.3.1.md](V0.3.1.md) ✅ (2026-08-28).

### v0.3 (закрыта как фаза)

Задача считалась выполненной, если:

1. Соответствует scope [V0.3.md](V0.3.md) (не тянет v0.4+: Kafka, Prisma, Next.js, embeddings).
2. `cargo build` и `cargo test` проходят; `ctxspan check` v0.1 и v0.2 goldens — без регрессии.
3. Для extractors / graph — **unit + E2E** ([DEV.md § Тестирование](DEV.md#тестирование)); golden обновлён или добавлен ([GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)).
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён: задача отмечена, «Последняя сессия» и **«Dogfooding ctxspan»** заполнены.

Релиз v0.3 — чеклист [V0.3.md § «v0.3 готова»](V0.3.md#критерии-v03-готова) ✅.

### v0.2 (закрыта как фаза)

1. Соответствует scope [V0.2.md](V0.2.md).
2. Регрессия: `ctxspan check fixtures/golden/v0.1-rust.json` и `v0.2-blast-radius.json`.
3. Хвост US-1.2 (второй index < 5% wall-clock на крошечных fixture) **не** блокирует v0.3; закрыт замером v0.3.1 #16 (5% недостижимо, indexer не трогали).

### v0.1 (закрыта)

1. Соответствует scope [V0.1.md](V0.1.md).
2. `cargo build` и `cargo test` проходят.
3. Эталон / golden по [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).
4. Id узлов по [NODE_IDS.md](NODE_IDS.md).
5. [STATUS.md](STATUS.md) обновлён.

Релиз v0.1 — чеклист [V0.1.md § «v0.1 готова»](V0.1.md#критерии-v01-готова) ✅.

---

## Когда обновлять какой документ

| Событие | Документ |
|---------|----------|
| Закончили задачу / сессию | **STATUS.md** |
| Изменился scope версии | **V0.5.md** (или V0.4.1.md / V0.4.md / V0.x.md) |
| Архитектурное решение | **KNOWLEDGE_BASE.md** (ADR) или `docs/adr/NNN-title.md` |
| Новый extractor | **EXTRACTORS.md** + код |
| Новый kind узла | **NODE_IDS.md** |
| Смена roadmap / целевого стека | **PROJECT_OVERVIEW.md**, README |
| Закрытый продуктовый вопрос | **OPEN_QUESTIONS.md** (редко) |

---

## Структура кода

> **Решение:** Cargo workspace. Подробно: [RUST_WORKSPACE.md](RUST_WORKSPACE.md).

```
graph-ai/
  Cargo.toml                 # [workspace]
  crates/
    ctxspan/                   # binary — CLI
    ctxspan-core/              # IR, SQLite, Extractor trait, queries
    ctxspan-config/            # ctxspan.yaml
    ctxspan-extract-rust/      # v0.1 rust-core + v0.2 axum-routes
    ctxspan-mcp/               # v0.1 — rmcp
    ctxspan-extract-ts/          # v0.2 typescript-core; v0.3 http-client
    ctxspan-extract-sql/         # v0.2
    ctxspan-extract-mongo/       # v0.2
    ctxspan-extract-env/         # v0.2
    ctxspan-extract-express/     # v0.3 express-routes
    ctxspan-extract-nestjs/      # v0.3 nestjs-routes
    ctxspan-extract-graphql/     # v0.3 graphql
    ctxspan-extract-react/       # v0.3 react-components
  fixtures/
```

```bash
cargo build                  # весь workspace
cargo test --workspace
cargo fmt --all              # 2 пробела (rustfmt.toml)
cargo run -p ctxspan -- --help
```

Новый extractor = новый crate `ctxspan-extract-*`, member в workspace, dep в `ctxspan` CLI.

---

## Тестирование

Изменения в **extractors**, **index/check**, **CLI** — не только unit: нужны **E2E** и при необходимости **golden**. Подробно: [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md).

| Уровень | Где | Когда добавлять |
|---------|-----|-----------------|
| **Unit** | `cargo test -p ctxspan-core`, `-p ctxspan-extract-*`, … | Логика парсера, store, golden.check, ids |
| **E2E (CLI)** | `crates/ctxspan/tests/*.rs` | Новый subcommand, index pipeline, регрессия fixture |
| **OpenCode plugin** | `node --experimental-strip-types --test plugins/opencode/ctxspan.test.ts` | `.opencode/plugins/ctxspan.ts` |
| **Golden JSON** | `fixtures/golden/*.json` | Новые узлы/рёбра в графе — обновить или новый файл |
| **Регрессия** | `regression.rs`, `golden*.rs` | Сводный smoke v0.1 + v0.2 + v0.3 subset |
| **CI** | [.github/workflows/ci.yml](../.github/workflows/ci.yml) | `cargo test --workspace` (внутри E2E уже есть `ctxspan check` на golden) и тесты плагина OpenCode |

Incremental `index`: `dependent_paths` идёт **транзитивно** по CALLS/IMPORTS (re-export, 2+ hop). Семантика (сигнатура без rename) — не invalidation; [v0.3.1 #18](V0.3.1.md) закрыт без compiler ([ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-отложена-v031-18)).

### E2E: изолированный `.ctxspan`

Тесты **не** пишут в `graph-ai/.ctxspan/graph.db`. Используй helper [`crates/ctxspan/tests/common/mod.rs`](../../crates/ctxspan/tests/common/mod.rs):

```rust
#[path = "common/mod.rs"]
mod common;

let work = common::isolated_work_dir("my-test");
// current_dir(&work) → init → index fixtures/... → check golden
common::cleanup_work_dir(&work);
```

Fixture индексируется по **абсолютному пути**; `graph.db` живёт только в temp work dir.

### Чеклист для фичи (extractor / index)

1. Unit-тесты в crate extractor или core.
2. E2E: `golden*.rs` или расширить `regression.rs` — `init` → `index` → `check`.
3. Новый сценарий → новый/обновлённый JSON в `fixtures/golden/`.
4. `cargo test -p ctxspan` (параллельно ок) и `cargo test --workspace`.
5. Workspace: `cargo run -p ctxspan -- index .` + reload MCP; `find`/`stats` на новое.

### Ручная проверка

| Сценарий | Команда |
|----------|---------|
| v0.1 regression | `ctxspan index fixtures/rust-mini --force && ctxspan check fixtures/golden/v0.1-rust.json` |
| v0.2 sql subset | `ctxspan index fixtures/data-slice && ctxspan check fixtures/golden/v0.2-sql-migrations.json` |
| v0.3 express subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-express.json` |
| v0.3 nestjs subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-nestjs.json` |
| v0.3 graphql subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-graphql.json` |
| v0.3 react subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-react.json` |
| v0.3 http-client subset | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-http.json` |
| v0.3 fullstack | `ctxspan index fixtures/fullstack-slice && ctxspan check fixtures/golden/v0.3-fullstack.json` |
| Полная регрессия в CI | `cargo test -p ctxspan regression` |
| v0.7 live gates | `scripts/prod_acceptance.sh` (клоны `ctxspan-prod-oss`) |
| v0.8 large-stack | `scripts/large_stack_acceptance.sh` (клоны `ctxspan-large-oss`) |
| Dogfooding | Локально index [mini-redis](https://github.com/tokio-rs/mini-redis), `.ctxspan/` в gitignore |
| MCP | `ctxspan serve` + конфиг Cursor ([CONFIG.md](CONFIG.md)) |

---

## Cursor (опционально)

Правило `.cursor/rules/project.mdc` (`alwaysApply: true`) дублирует только ссылку на `AGENTS.md` и `STATUS.md`.  
Вся суть — в markdown в git, не в rules.

---

## Язык

- Документация для людей и агентов в этом repo — **русский**, если не оговорено иначе.
- Идентификаторы в коде, коммиты, kind узлов — **английский**.

## Форматирование Rust

- **2 пробела** — `rustfmt.toml` в корне (`tab_spaces = 2`).
- Перед коммитом: `cargo fmt --all`.
- IDE: `.editorconfig` для согласованности с rustfmt.
