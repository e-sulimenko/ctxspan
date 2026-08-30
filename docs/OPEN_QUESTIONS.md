# Открытые вопросы — graph-ai

> **Статус:** OQ-1…OQ-25 закрыты (OQ-22 — отложен до порогов A/B/C). Чеклист [V0.3.2.md](V0.3.2.md) #1–#10 закрыт. Текущая фаза — [V0.4.md](V0.4.md).  
> **Обновление roadmap (2026-08):** v0.4 = Sequelize + kafkajs (стек Lola) + MCP multi-root + incoming `route_to_data`. Prisma, TypeORM, Next.js, RabbitMQ — **не** этот чеклист. Актуальная таблица — [PROJECT_OVERVIEW.md §8](PROJECT_OVERVIEW.md#8-дорожная-карта), [EXTRACTORS.md](EXTRACTORS.md).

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

**Масштабирование query path** (cold start `serve`, RAM) — см. **OQ-22** (закрыт / отложен, v0.3.1 #19).

---

### OQ-22: Масштабирование `serve` — полная загрузка vs ленивый граф ✅ v0.3.1 #19

**Контекст:** ADR-004 (OQ-4) фиксирует **полную** загрузку SQLite → petgraph при `ctxspan serve`.  
Инкрементальная **индексация** (v0.2, US-1.2) ускоряет повторный `index`, но **не** уменьшает cold start `serve` и потребление RAM на больших графах.

**Статус:** закрыт / отложен (v0.3.1 #19). Пороги A/B/C **не** выполнены на graph-ai и GeekyAnts. Код incremental serve (A), binary snapshot (B), lazy load (C) **не** писали. Full load как в ADR-004.

**Когда открыть снова:** dogfood-репо пересечёт любой порог A/B/C (cold serve **> 5 с** при **< 500k** рёбер; **≥ 1M** рёбер / serve **> 10 с**; RAM **> 2 GB** / **≥ 5M** рёбер). Не клонировать огромный OSS только ради замера.

#### Базовая линия (v0.1, без изменений)

| Операция | Поведение |
|----------|-----------|
| `index` | Запись узлов/рёбер в SQLite (batch-транзакции, индексы на `edges`) |
| `serve` | `SELECT` всего графа → petgraph в RAM |
| Запрос MCP | Обход только в petgraph; SQLite не участвует |

Целевые метрики v0.1: **100k LOC**, cold index **< 30 с**, MCP p95 **< 100 ms** после загрузки.

#### Варианты эскалации (по приоритету)

| # | Вариант | Суть | Когда включать (триггеры) | Версия (ориентир) |
|---|---------|------|---------------------------|-------------------|
| **A** | **Инкрементальный `serve`** | После `index` (или watch) — обновить в RAM только узлы/рёбра изменённых файлов, без полного reload | Повторный `index` на dev-цикле; cold start `serve` **> 5 с** при **< 500k** рёбер; пользователь часто `index` + `serve` без перезапуска процесса | v0.2–v0.3 |
| **B** | **Бинарный snapshot** | После `index` писать `.ctxspan/graph.snap` (adjacency + метаданные); `serve` читает snapshot быстрее, чем SQL | Cold start `serve` **> 10 с** или загрузка из SQLite **> 30%** времени старта; **≥ 1M** рёбер | v0.3+ |
| **C** | **Ленивая загрузка (on-demand)** | В RAM держать индексы SQLite; при запросе подгружать 1–N hop вокруг стартового узла | RAM при полной загрузке **> 2 GB** или **≥ 5M** рёбер; запросы в основном локальные (`callers`, `neighbors` depth ≤ 3) | v0.3+ (или v0.4) |

**Не рассматриваем** на текущем горизонте: Neo4j, отдельный graph server, распределённый граф — против принципа «один бинарник» (KNOWLEDGE_BASE § Принципы).

#### Критерии «пора мерить» (dogfooding)

Зафиксировать на **mini-redis** и одном «тяжёлом» OSS (например, fd или serde), после появления рабочего `serve`:

1. `ctxspan stats` — число узлов/рёбер.
2. Время `index` (cold / incremental).
3. Время от старта `serve` до первого успешного MCP-запроса.
4. RSS процесса `serve` после загрузки.
5. MCP p95 для `callers` / `neighbors(depth=2)` на 20 фиксированных узлах.

Если **любой** из порогов A/B/C выполнен на двух репо — завести задачу в STATUS и выбрать **один** вариант (не все сразу). v0.3.1 #19: пороги не выполнены — задачу на A/B/C не заводили.

#### Замер v0.3.1 #19 (2026-08-28)

MCP stdio **не** печатает ready-строку. Замер: debug `ctxspan serve` + NDJSON `initialize` до первого JSON-RPC ответа (это момент, когда процесс уже принял stdio). Параллельно: `GraphSession::open` = SQLite → petgraph, тот же путь, что `serve` до `run_stdio`. `time ctxspan stats` **не** serve — не использовали как прокси.

GeekyAnts clone на диске не было — не клонировали. Цифры #12 (2026-08-17): 516 nodes / **587** edges, cold index **0.22 с**.

| Граф | `stats` | Cold serve / load | RSS | A (>5 с, <500k) | B (≥1M / >10 с) | C (≥5M / >2 GB) |
|------|---------|-------------------|-----|-----------------|-----------------|-----------------|
| graph-ai (этот repo) | **1343** nodes / **2419** edges | serve initialize **14 ms** (медиана 5); `GraphSession::open` **8.3 ms** | **12 MiB** | нет | нет | нет |
| GeekyAnts express-typescript-postgres | 516 / **587** (index 0.22 с) | не переизмеряли (clone нет); 587 ≪ 500k, index 0.22 с ⇒ serve cold ≪ 5 с | — | нет | нет | нет |

#### Рекомендуемый порядок внедрения

```
v0.1  полная загрузка (как сейчас) — v0.3.1 #19: остаёмся здесь
  ↓   метрики dogfooding (пороги A/B/C не выполнены)
v0.2  A — инкрементальный serve (синергия с incremental index)
  ↓   если cold start всё ещё больно
v0.3  B — snapshot (прозрачно для MCP, быстрее старт)
  ↓   если RAM / размер графа не влезают
v0.3+ C — lazy load (сложнее API GraphStore, риск регрессии latency)
```

#### Отклонено пока

| Подход | Почему не сейчас |
|--------|------------------|
| Рекурсивные обходы в SQL на каждый запрос | Медленно на миллионах рёбер; против разделения ролей SQLite / petgraph |
| Neo4j / embedded graph DB | Лишняя зависимость и ops; не цель MVP |
| Все три варианта A+B+C одновременно | Два пути загрузки = два класса багов; вводить по триггерам |

**Связано:** ADR-004, [ADR-018](KNOWLEDGE_BASE.md#adr-018-serve-scale--full-load-abc-отложены-v031-19), US-1.2, [CONFIG.md](CONFIG.md) (`index.incremental`).

---

### OQ-5: Как разрешать ссылки и вызовы в коде? ✅

**Решение:** поэтапно, без «мини-компилятора» в v0.1.

| Этап | Подход |
|------|--------|
| v0.1 | **tree-sitter** + простое разрешение `mod` / `use` / импортов в пределах crate |
| v0.1.1 | Если точность вызовов < ~80% на тестовых репо — подключить **rust-analyzer** (subprocess или crate) |
| v0.2 (TS/JS) | tree-sitter: relative IMPORTS, прямые CALLS (см. `typescript-core` #4) |
| v0.3.1 (TS/JS) | эвристики **без tsc**: unique method CALLS (#8), tsconfig `paths` (#9), bare IMPORTS `pkg:name` (#10); #17 закрыт без кода |
| v0.3.1 (index) | incremental = hash + транзитивные CALLS/IMPORTS (#15); semantic invalidation без compiler **не** делаем (#18) |
| v0.4+ | **tsc** / language service — опционально, если unique-name мало на живом репо; SCIP; тогда же semantic invalidation |

Для MVP достаточно 80–90% точности; динамические вызовы и макросы помечаются низким `confidence`. v0.3.1: fixtures/goldens закрыты эвристиками #8–#10, tsc в фазе не делаем. Semantic invalidation — [N-11](#n-11-semantic-invalidation--v031-18).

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
| OQ-22 | Full load; A/B/C не писать — пороги не выполнены | 2026-08-28 | ✅ v0.3.1 #19; reopen when dogfood crosses A/B/C |
| N-9 | MCP agent UX post-v0.1 (prompts, resources, …) | 2026-07-29 | Отложено; см. раздел N-9 |
| N-10 | CALLS: `drop()` → ложный `Drop::drop` | 2026-07-29 | ✅ v0.3.1 #5; simple-name не на `impl` fn |
| N-11 | Semantic invalidation без compiler не делаем | 2026-08-28 | ✅ v0.3.1 #18; hash + #15; v0.4+ с rust-analyzer/tsc |
| OQ-23 | Nest path: A skip `/` + B same-file const; C unique enum/object в индексе | 2026-08-28 | ✅ v0.3.2 #2–#4 + follow-up unique `ApiPath.x` |
| OQ-24 | http-client orval `{url,method}` + static template; lola CALLS→route 35 | 2026-08-28 | ✅ v0.3.2 #5+#7 |
| OQ-25 | `find`: точное имя / `%#Name` / `%.name` / `%::name`; `SignIn` ≠ `SignInUp` by design | 2026-08-28 | ✅ v0.3.2 #8 без кода; substring взорвал бы короткие имена |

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

### N-6: Спецификация MCP-tools — ⏸ частично закрыто

v0.1 API зафиксирован (6 tools, JSON как CLI). Подсказки агенту — задача **10b** в [STATUS.md](STATUS.md).  
Расширения UX — [N-9](#n-9-mcp-agent-ux-post-v01).

---

### N-9: MCP agent UX (post-v0.1) — ⏸ отложено

Не входит в v0.1; не забыть перед/после dogfooding:

| Идея | Зачем |
|------|-------|
| **MCP prompts** | Готовые сценарии («impact analysis», «найди entrypoints») |
| **MCP resources** | Отдавать фрагменты графа / summary без tool call |
| **User Rules (глобально)** | Подсказка в настройках Cursor для всех репо с ctxspan |
| **`index` / `check` как MCP tools** | Индекс и golden из агента без shell |
| **Авто-discovery конфига** | Обход вверх от `cwd` или env `CTXSPAN_CONFIG` (обход бага Cursor `cwd`) |
| **`stats` возраст индекса** | ✅ v0.3.1 #22: `indexed_at` + `index_age_seconds` |
| **`callers`/`callees` + confidence** | ✅ v0.3.1 #22: `confidence` на каждом caller/callee (CALLS) |
| **`find`: Type.method vs free fn** | ✅ v0.3.1 #22: `fn_role` `method` / `free` |

Связано: [CONFIG.md](CONFIG.md) § MCP, [OQ-22](OPEN_QUESTIONS.md#oq-22-масштабирование-serve--полная-загрузка-vs-ленивый-граф--v031-19) (закрыт / отложен, v0.3.1 #19).

---

### N-10: CALLS — `drop()` ложно матчится на `Drop::drop` — ✅ v0.3.1 #5

**Обнаружено:** dogfooding [mini-redis](https://github.com/tokio-rs/mini-redis) (2026-07-29).

**Симптом:** вызов `drop(state)` (`std::mem::drop`) резолвился в `fn:…::drop` из `impl Drop for …` в том же модуле (`db::set`, `db::shutdown_purge_task`).

**Решение:** исключить `fn` из `impl_item` как targets simple-name CALLS. Узел `fn` остаётся в графе (`find drop` ок). Нет unique import → нет ребра (prelude `drop` внешний). Free `fn drop()` в том же модуле и path-вызовы (`std::mem::drop`, `crate::foo`) без изменений.

Id impl-метода: `Type.method` (#6). Method / UFCS CALLS — unique-name (#7).

Отклонено: whitelist std intrinsics; rust-analyzer ([OQ-5](#oq-5-как-разрешать-ссылки-и-вызовы-в-коде-)).

---

### N-11: Semantic invalidation — ✅ v0.3.1 #18

**Контекст:** v0.2 #1.1 — 1-hop CALLS/IMPORTS; v0.3.1 #15 — транзитивно до fixpoint. Оставался gap: смена **сигнатуры/типа без rename** не меняет id узла и может не затронуть hash callers, но CALLS unique-name / типы могли бы устареть.

**Решение:** в v0.3.1 **не делаем**. Incremental остаётся BLAKE3 hash + edge-hop CALLS/IMPORTS (#15). Без rust-analyzer / tsc сигнатур в графе нет — semantic invalidation строить не из чего.

**Отложено / не делаем без compiler.** Вернёмся в v0.4+, вместе с language service, если hash + hop мало на живом репо.

**Не делали:** rust-analyzer, tsc, хранение сигнатур в SQLite.

**Связано:** [ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-отложена-v031-18), [OQ-5](#oq-5-как-разрешать-ссылки-и-вызовы-в-коде-), [V0.3.1.md](V0.3.1.md) #18.

---

### OQ-23: Nest `@Controller` / `@Get` / `@Post` — path не строковый литерал ✅ v0.3.2 #2–#4

**Контекст:** dogfood [twentyhq/twenty](https://github.com/twentyhq/twenty) (2026-08-28). `route-to-data GET /` и один `route:POST /` с кучей HANDLES (unsubscribe + google/microsoft webhooks + SES). Это **не** «пустой `@Controller()` в runtime склеивает разные URL».

В коде Twenty path — template / импорт, extractor брал только string literal (`decorator_call` → `string_literal_text`); иначе `arg = None` → `unwrap_or_default()` → `join_http_path` даёт `/`:

```ts
import { ApiPath } from 'twenty-shared/types';
@Controller(`${ApiPath.Emailing}/unsubscribe`)
@Post(`${ApiPath.Webhooks}/google/messaging`)
@Controller(ApiPath.Webhooks)
```

Реальные URL вида `/emailing/unsubscribe` и `/webhooks/google/messaging` в граф не попадали. Несколько таких handler становились одним узлом `route:POST /` — `route_to_data` врал.

**engine/ и GraphQL на Twenty — не этот OQ.** Мало HTTP `route` на срезе: вырезали `engine/` (там REST metadata) и продукт GraphQL-first. Killer на таком репо — `route_to_data gql:Query.*` ([V0.3.2.md](V0.3.2.md) #9), не `GET /`.

**Решение:**

| Вариант | Суть | Итог |
|---------|------|------|
| **A** | Не эмитить `route`, если path не разобран (нет fallback на `/`) | ✅ v0.3.2 #2 код: `PathArg::Unresolved` → пропуск; `@Post()` без arg → `/` |
| **B** | same-file `const` / template из литералов (как #12) | ✅ v0.3.2 #3 код: `const PATH = '/foo'`, `` `${prefix}/x` ``, `` `/static` `` |
| **C** | импорт `ApiPath.Webhooks` + конкат | ✅ unique `enum` / const object **в индексируемых файлах** (follow-up после #4); без tsc |

#### C — spike 2026-08-28 (`/tmp/ctxspan-oss-twenty`)

Twenty **не** same-file const (#3). Это **пакетный** enum:

- spec: `import { ApiPath } from 'twenty-shared/types'` (`workspace:*`, не `./`);
- AST: `member_expression` `ApiPath.Webhooks` в template / как arg / в `@Controller([…, …])`;
- определение: `packages/twenty-shared/src/types/ApiPath.ts` — `export enum ApiPath { Webhooks = 'webhooks', Emailing = 'emailing', … }`;
- `package.json` `exports["./types"]` → **`dist/`**, не source;
- sparse dogfood (`twenty-server` + `twenty-front`) **не** содержит `packages/twenty-shared`.

#3 `lookup_same_file_string` видит только same-file ident со **строковым литералом**. Follow-up: unique `(Type, member)` из `export enum ApiPath { Webhooks = 'webhooks' }` и `const ApiPath = { Webhooks: 'webhooks' }` по **всему индексу** — `` `${ApiPath.Webhooks}/google` `` эмитится. Два разных литерала на тот же ключ → Unresolved (нет `/`). Sparse Twenty без `packages/twenty-shared` по-прежнему 0 REST: исходника enum нет в дереве.

**Не делали:** tsc, `node_modules` / `exports` → `dist/`, разбор import specifier.

**Не в OQ-23:** MCP multi-root, полный Twenty `engine/`, Prisma/Kafka.

**Связано:** [V0.3.2.md](V0.3.2.md) #2–#4, [EXTRACTORS.md](EXTRACTORS.md) nestjs-routes, v0.3.1 #12 / #17, Twenty в [STATUS.md](STATUS.md).

---

### OQ-24: http-client — orval / `{ url, method }` + статический template ✅ v0.3.2 #5+#7

**Контекст:** dogfood **lola-front** (2026-08-28). `route` 66, `component` 244, **CALLS → route = 0**. UI ходит в API через orval (react-query + mutator `apiClient`), не через `fetch('/path')` / `axios.get('/path')`.

В сгенерированном коде path **уже литерал** (иногда template без интерполяции):

```ts
apiClient<Dto>({ url: `/api/broadcasts/active`, method: 'GET', params, signal });
```

http-client видит только `fetch(литерал)` и `axios.get/post/…(литерал)`. Object-form и `` `/api/…` `` без `${}` — пропуск. Это не «OpenAPI-only без исходников» (v0.4): файлы лежат в репо.

Lola `fetch(\`\${baseUrl}\${PATH}\`)` (telemetry) — по-прежнему вне scope (два ident).

**Решение:** ✅ v0.3.2 #5+#7. Код: object `{ url, method }` + static template. Live lola-front: **CALLS→route = 35** (было 0). Interpolated template по-прежнему skip.

**Связано:** [V0.3.2.md](V0.3.2.md) #5/#7, v0.3 http-client.

---

### OQ-25: `find` — подстрока (`SignIn` vs `SignInUp`) ✅ v0.3.2 #8

**Контекст:** Twenty `find SignIn` → 0, узел `SignInUp`. Сейчас: точное имя / `%#Name` / `%.name` / `%::name` (v0.3.1 #2).

**Решение:** закрыт без кода (by design). `find` остаётся: точное имя / `%#Name` / `%.name` / `%::name` (v0.3.1 #2). `SignIn` не матчит `SignInUp` — намеренно: precision; substring взорвал бы выдачу на коротких именах (`id`, `User`, `get`).

**Не делали:** `LIKE %name%` / contains.

**Связано:** [V0.3.2.md](V0.3.2.md) #8, v0.3.1 #2, [NODE_IDS.md](NODE_IDS.md) § Поиск и MCP.
