# Открытые вопросы — graph-ai

> **Статус:** все вопросы ниже закрыты (2025-06-26).  
> **Обновление roadmap (2026-07):** целевой стек — React, Express, NestJS, GraphQL, PostgreSQL, MongoDB. Prisma, TypeORM, Next.js, Kafka — **v0.4+**. Актуальная таблица версий — [PROJECT_OVERVIEW.md §8](PROJECT_OVERVIEW.md#8-дорожная-карта), [EXTRACTORS.md](EXTRACTORS.md).

GraphLens использовался как **референс и отправная точка**, а не как цель «сделать то же самое».  
Целевой охват: **Rust, JavaScript/TypeScript, фреймворки вроде React**. Старт — с **Rust**.

---

## Product & Positioning

### OQ-1: С чего начать — граф кода или системный граф? ✅

**Контекст:** Системный граф (API → БД → очереди) — главная идея проекта, но без надёжного слоя «код» агент не будет доверять результатам.

**Решение:** поэтапно (вариант C).

| Версия | Что делаем |
|--------|------------|
| v0.1 | Граф кода на Rust: символы, импорты, вызовы, MCP |
| v0.2 | JS/TS + один вертикальный срез (API → код → БД → env) |
| v0.3 | React, очереди, embeddings, CI |

---

### OQ-2: Кто основной пользователь v1? ✅

**Решение:** три группы, в таком пороритете:

1. **Разработчик с Cursor (или другим AI-агентом)** — подключает MCP и задаёт вопросы по коду без grep по всему репо.
2. **Автор инструмента (ты)** — используешь graph-ai на своих проектах каждый день.  
   *Dogfooding* — жаргон: «есть своя собака» = применяешь продукт на себе, а не только продаёшь другим.
3. **Platform-инженер** (позже, v0.2+) — интересует «что сломается, если изменить X» (blast radius).

Не целимся в v1: enterprise-продажи, SDK для вендоров агентов.

---

### OQ-3: Название и позиционирование ✅ (обновлено)

**Решение:**

- **Рабочее имя: ctxspan** — context + span (короткий контекст, меньше токенов).
- Repo на GitHub пока **`graph-ai`**; переименование — перед релизом.
- **Перед релизом** — повторный проход по [NAMING.md](NAMING.md) (конфликты, fit с продуктом); имя может измениться.
- Позиционирование без изменений: слой системных связей поверх кода, MCP для Cursor.

**Отклонено на текущий момент:** graphpack, leangraph, ctxpack, ctxgraph, graft (занято — см. NAMING.md).

---

## Architecture

### OQ-4: Где хранить граф — SQLite, petgraph или оба? ✅

**Решение:** **гибрид**.

- **SQLite** — постоянное хранение, инкрементальная индексация, отладка через SQL.
- **petgraph в памяти** — загружается при `serve` / запросах для быстрых обходов (callers, neighbors, blast_radius).

SQLite — источник правды, petgraph — кэш для запросов.

---

### OQ-5: Как разрешать ссылки и вызовы в коде? ✅

**Решение:** поэтапно, без «мини-компилятора» в v0.1.

| Этап | Подход |
|------|--------|
| v0.1 | **tree-sitter** + простое разрешение `mod` / `use` / импортов в пределах crate |
| v0.1.1 | Если точность вызовов < ~80% на тестовых репо — подключить **rust-analyzer** (subprocess или crate) |
| v0.2 (TS/JS) | tree-sitter + **tsc** или typescript language service для разрешения импортов |
| v0.3+ | Опционально **SCIP** как вход для языков, где уже есть индексатор |

Для MVP достаточно 80–90% точности; динамические вызовы и макросы помечаются низким `confidence`.

---

### OQ-6: Схема IR — жёсткие типы или гибкий JSON? ✅

**Решение:** **ядро строгое + metadata гибкий**.

- Типы узлов и рёбер — enum в Rust (типобезопасность, валидация).
- Поле `metadata: JSON` — для специфики фреймворка (React component props, Axum route path и т.д.).

Так проще добавлять React/Axum без переписывания core.

---

### OQ-7: Несколько репозиториев / микросервисы ✅

**Решение:** отложить до **v0.3+**.

- v0.1–v0.2: **один граф = один репозиторий** (monorepo внутри — один граф).
- v0.3: конфиг `graph-ai.yaml` с несколькими корнями и правилами связи между репо (например, Kafka topic по имени).

---

## System Graph Extractors

### OQ-8: Первый вертикальный срез — какой стек? ✅

**Решение:** начинаем с **Rust-бэкенда**, фронт — следующим шагом.

**v0.2 vertical slice (data + TS):**
- **PostgreSQL** — migrations + pg-queries
- **MongoDB** — mongodb-queries
- **`.env` / `process.env`**

**v0.3 (full-stack):**
- **React**, **Express**, **NestJS**, **GraphQL**
- Связка UI → REST/GraphQL → код → PG/Mongo

~~Express/Prisma — не приоритет~~ → **Обновлено:** Express + NestJS + GraphQL — v0.3; Prisma/TypeORM — **v0.4+**.

---

### OQ-9: Как связывать код с БД (READS/WRITES)? ✅

**Решение:** эвристики + низкий confidence на старте.

1. **Миграции SQL** — таблицы и колонки PostgreSQL (высокий confidence).
2. **SQL-строки** — `pool.query`, pg driver (средний confidence).
3. **MongoDB** — collection literals, mongoose (средний confidence).
4. ~~**Prisma/TypeORM**~~ — **v0.4+**, не в scope v0.2–v0.3.

Никогда не выдавать «полный список» без пометки `partial: true`.

---

### OQ-10: Kafka / очереди ✅

**Решение:** **v0.3**.

- Сначала: поиск строковых литералов с именами топиков + конфиг-файлы.
- Позже: Avro/Protobuf-схемы (у тебя есть опыт с Avro).

---

### OQ-11: Terraform / Kubernetes ✅

**Решение:** **v0.3**, минимальный scope.

- Парсим **имена ресурсов и сервисов** из YAML/HCL, не полный TF-граф.
- Связь с кодом — по naming conventions и labels.

---

## Agent & MCP Interface

### OQ-12: Много мелких MCP-tools или few high-level? ✅

**Решение:** **оба уровня**.

- **v0.1:** низкоуровневые — `find`, `callers`, `callees`, `references`, `neighbors`, `stats`.
- **v0.2:** высокоуровневый — `get_context(query)` или `blast_radius(node)`.

Агент сам комponует простые tools; сложные сценарии — одним вызовом.

---

### OQ-13: Формат ответа для LLM ✅

**Решение:**

| Параметр | Значение |
|----------|----------|
| Формат | JSON |
| Snippets кода | **Нет** по умолчанию — только `path`, `span`, `name`, `kind`. Агент сам открывает файл. |
| Лимит результатов | **50** узлов по умолчанию, параметр `limit` в tool |
| GraphML | Не в MVP |

Меньше токенов, меньше дублирования с тем, что агент и так прочитает.

---

### OQ-14: Embeddings — встроенные или снаружи? ✅

**Решение:** **не в core**, отложить до v0.3.

- v0.1–v0.2: graph-ai только строит и обходит граф.
- Семантический поиск — через Cursor / Continue / внешний vector store.
- v0.3: опциональный плагин (Ollama / OpenAI API) для `semantic_find`.

---

## Quality & Trust

### OQ-15: Как показывать неуверенность агенту? ✅

**Решение:** три механизма с v0.1 (confidence — с v0.2 для system graph):

1. **`confidence`** на каждом ребре (0.0–1.0).
2. **`partial: true`** — если результат обрезан по `limit` или есть пропуски.
3. **`provenance`** — `{ extractor, file, line, rule_version }` — откуда взялась связь.

Отдельный tool `verify_edge` — v0.2 (агент просит перечитать исходник по span).

---

### OQ-16: Как тестировать точность? ✅

**Решение:**

1. **Synthetic demo repo** в репозитории graph-ai — эталонный граф с известными рёбрами, прогон в CI.
2. **1–2 маленьких OSS Rust-проекта** — ручная разметка subset (50–100 edges) для callers/callees.
3. Метрика релиза: **precision ≥ 80%** на callers для Rust adapter.

User satisfaction не измеряем формально на старте.

---

### OQ-17: Blast radius ошибся — кто виноват? ✅

**Решение:** **только advisory mode** (режим «подсказка», не «гарантия»).

- Инструмент **никогда** не пишет «безопасно удалить» / «safe to drop».
- Всегда: «возможно затронуто N узлов», confidence, `partial`.
- В README и MCP schema — явный disclaimer.
- CI-режим (`--check`) — для регрессий extractors, не для prod-решений.

---

## Execution

### OQ-18: Реалистичные сроки для одного разработчика? ✅

**Решение** (с учётом LLM-помощи в Cursor, но ручной работы над resolution):

| Версия | Срок (основная работа) | Срок (вечера/выходные) |
|--------|------------------------|-------------------------|
| v0.1 Rust + MCP | 4–6 недель | 8–10 недель |
| v0.2 TS/JS + vertical slice + React (базово) | +4–6 недель | +8 недель |
| v0.3 embeddings, Kafka, CI | +6–8 недель | +12 недель |

Spike (3–5 дней): tree-sitter + index + find — проверить OQ-5 на практике.

---

### OQ-19: Как использовать LLM при разработке? ✅

**Решение:**

| LLM делает | Человек делает |
|------------|----------------|
| CLI scaffold, clap, SQLite schema, MCP boilerplate | Дизайн IR, resolution rules |
| Тесты по golden files | Extractors для Axum/React |
| Документация, README | Отладка ложных рёбер |
| Рефакторинг по паттернам | Архитектурные решения |

Подход: **test-first** — golden graph JSON на demo repo, CI падает при регрессии.

---

### OQ-20: Лицензия ✅

**Решение:** **MIT OR Apache-2.0** (dual license, стандарт для Rust ecosystem).

rust-analyzer — Apache/MIT, конфликтов нет.

---

### OQ-21: Как монетизировать OSS? ✅

**Решение:** **не решаем сейчас**. До v0.1 — чистый open source.

Варианты на потом: GitHub Sponsors, платные extractors для enterprise-стеков, консалтинг.  
Open core не планируем без traction.

---

## Журнал решений

| ID | Решение | Дата | Зачем |
|----|---------|------|-------|
| OQ-1 | v0.1 код (Rust) → v0.2 system slice + TS → v0.3 React/Kafka | 2025-06-26 | Не перегружать MVP; GraphLens — референс, не цель |
| OQ-2 | Dev + Cursor MCP; автор dogfooding; platform позже | 2025-06-26 | Фокус на реальном использовании |
| OQ-3 | Рабочее имя **ctxspan**; repo graph-ai до релиза | 2025-06-26 | Пересмотр перед release |
| N-9 | ctxspan как codename; финальный нейминг — pre-release | 2025-06-26 | См. NAMING.md |
| OQ-4 | SQLite + petgraph hybrid | 2025-06-26 | Persistence + скорость запросов |
| OQ-5 | tree-sitter v0.1; rust-analyzer v0.1.1 при необходимости | 2025-06-26 | Баланс скорости и качества |
| OQ-6 | Enum kinds + JSON metadata | 2025-06-26 | Расширяемость под React/Axum |
| OQ-7 | Один repo = один graph до v0.3 | 2025-06-26 | YAGNI |
| OQ-8 | v0.2: Axum+SQLx+PG; v0.3: React | 2025-06-26 | Rust first, React как framework extractor |
| OQ-9 | SQL migrations + sqlx heuristics, low confidence | 2025-06-26 | Без ORM magic на старте |
| OQ-10 | Kafka v0.3, string literals first | 2025-06-26 | — |
| OQ-11 | TF/K8s v0.3, names only | 2025-06-26 | — |
| OQ-12 | Low-level v0.1 + high-level v0.2 | 2025-06-26 | — |
| OQ-13 | JSON, path+span, limit 50, no snippets | 2025-06-26 | Экономия токенов |
| OQ-14 | Embeddings external, v0.3 optional plugin | 2025-06-26 | — |
| OQ-15 | confidence + partial + provenance | 2025-06-26 | Доверие агента |
| OQ-16 | Synthetic repo + manual subset benchmark | 2025-06-26 | CI regression |
| OQ-17 | Advisory only, no «safe» wording | 2025-06-26 | Юридически и продуктово |
| OQ-18 | 4–6 нед v0.1 full-time | 2025-06-26 | Реалистичнее ChatGPT |
| OQ-19 | LLM boilerplate, human resolution; test-first | 2025-06-26 | — |
| OQ-20 | MIT OR Apache-2.0 | 2025-06-26 | Rust standard |
| OQ-21 | Defer monetization | 2025-06-26 | — |
| N-1 | Demo Kafka и RabbitMQ — **отдельно**, не в одном репо | 2025-06-26 | Разная модель узлов, проще extractors и CI |
| N-2 | React в demo — только v0.3 | 2025-06-26 | — |
| N-3 | Конфиг `graph-ai.yaml` с самого начала | 2025-06-26 | Детали формата — по ходу разработки |
| N-4 | Golden graph: JSON scenario-subset в git; SQLite только runtime | 2025-06-26 | Читаемость + CI; см. GOLDEN_GRAPH.md |
| N-7 | MCP: rmcp, stdio | 2025-06-26 | Официальный SDK; см. V0.1.md |
| N-8 | Dogfooding OSS: mini-redis; CI fixture rust-mini | 2025-06-26 | См. V0.1.md |

---

## Новые вопросы (сессия 2)

### N-4: Формат эталонного графа (golden graph) — ✅

**Решение:** **JSON в git** (подмножество узлов/рёбер по сценарию) + **SQLite только как рабочее хранилище** после `index`. SQLite dump в git **не** используем.

**Подробно:** [GOLDEN_GRAPH.md](GOLDEN_GRAPH.md)

**Кратко:**
- один JSON = один проверяемый сценарий (20–50 рёбер, не весь граф репо);
- CI: `graph-ai check golden/....json` сравнивает SQLite с эталоном;
- по умолчанию лишние узлы/рёбра в графе **не** ошибка (`allow_extra_*: true`);
- эталон задаёт минимум «что обязано быть», а не полное равенство.

**Отклонено:** SQLite dump как эталон — плохой diff в PR, неудобно править руками.

---

### N-5: Demo-репозиторий — ⏸ отложено

Проектировать demo рано. Вернёмся после v0.1 или перед v0.2.

---

### N-6: Спецификация MCP-tools — ⏸ отложено

Черновик не пишем, пока не будет яснее v0.1 API. Библиотека выбрана: **rmcp** (см. [V0.1.md](V0.1.md)).
